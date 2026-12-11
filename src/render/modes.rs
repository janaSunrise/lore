//! tar's "(c mode only)": options split up by the mode they work in

use crate::page::{Block, Item, Run, Text, plain};

// `(c, r, u and x modes only) ...` -> (['c','r','u','x'], chars to cut)
fn mode_prefix(t: &str) -> Option<(Vec<char>, usize)> {
    let inner = t.strip_prefix('(')?;
    let close = inner.find(')')?;
    let list = inner[..close]
        .strip_suffix(" modes only")
        .or_else(|| inner[..close].strip_suffix(" mode only"))?;
    let mut modes = Vec::new();
    for part in list.split(',').flat_map(|p| p.split(" and ")) {
        let mut cs = part.trim().chars();
        match (cs.next(), cs.next()) {
            (Some(c), None) if c.is_ascii_lowercase() => modes.push(c),
            _ => return None,
        }
    }
    modes.sort_unstable();
    modes.dedup();
    let cut = 1 + close + 1;
    let cut = cut + t[cut..].len() - t[cut..].trim_start().len();
    Some((modes, t[..cut].chars().count()))
}

fn item_modes(item: &Item) -> Option<(Vec<char>, usize)> {
    match item.body.first() {
        // a mode note starts with `(`: check that before building the whole text
        Some(Block::Para(t))
            if t.iter()
                .find(|r| !r.text.is_empty())
                .is_some_and(|r| r.text.starts_with('(')) =>
        {
            mode_prefix(&plain(t))
        }
        _ => None,
    }
}

// splits a list by mode, "Any mode" first. fewer than two groups back means
// there's nothing to split
pub(super) fn mode_groups(items: &[Item]) -> Vec<(String, Vec<Item>)> {
    // most lists have no modes: skip cloning every item
    if !items.iter().any(|i| item_modes(i).is_some()) {
        return Vec::new();
    }
    let mut groups: Vec<(Vec<char>, Vec<Item>)> = vec![(Vec::new(), Vec::new())];
    for item in items {
        let (modes, item) = match item_modes(item) {
            Some((m, cut)) => {
                let mut it = item.clone();
                if let Some(Block::Para(t)) = it.body.first_mut() {
                    *t = drop_chars(t, cut);
                }
                (m, it)
            }
            None => (Vec::new(), item.clone()),
        };
        match groups.iter_mut().find(|(m, _)| *m == modes) {
            Some((_, list)) => list.push(item),
            None => groups.push((modes, vec![item])),
        }
    }
    if groups[0].1.is_empty() {
        groups.remove(0);
    }
    groups
        .into_iter()
        .map(|(m, items)| {
            let label = match m.len() {
                0 => "Any mode".to_string(),
                1 => format!("-{} mode", m[0]),
                _ => format!(
                    "{} modes",
                    m.iter()
                        .map(|c| format!("-{c}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            };
            (label, items)
        })
        .collect()
}

// drops the first `n` chars of a text, across runs
fn drop_chars(t: &[Run], mut n: usize) -> Text {
    let mut out = Text::new();
    for r in t {
        let len = r.text.chars().count();
        if n >= len {
            n -= len;
            continue;
        }
        let text: String = r.text.chars().skip(n).collect();
        n = 0;
        out.push(Run {
            text,
            style: r.style,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_prefixes() {
        assert_eq!(mode_prefix("(c mode only) Use it"), Some((vec!['c'], 14)));
        assert_eq!(
            mode_prefix("(c, r, u and x mode only) x").unwrap().0,
            ['c', 'r', 'u', 'x']
        );
        assert_eq!(mode_prefix("(x and t mode only) x").unwrap().0, ['t', 'x']);
        assert_eq!(mode_prefix("(see below) x"), None);
        assert_eq!(mode_prefix("(c and r modes only)").unwrap().0, ['c', 'r']);
    }
}
