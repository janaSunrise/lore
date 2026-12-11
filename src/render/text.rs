//! measuring and cutting text by terminal columns

use ratatui::text::{Line, Span};

pub(super) type Spans = Vec<Span<'static>>;

const SPACES: &str = match std::str::from_utf8(&[b' '; 256]) {
    Ok(s) => s,
    Err(_) => panic!(),
};

// borrows its spaces, so the padding all over a page costs nothing
pub(super) fn pad(n: usize) -> Span<'static> {
    match SPACES.get(..n) {
        Some(s) => Span::raw(s),
        None => Span::raw(" ".repeat(n)),
    }
}

pub(crate) fn width_of(spans: &[Span]) -> usize {
    spans.iter().map(Span::width).sum()
}

// columns `s` takes on screen
pub(super) fn str_width(s: &str) -> usize {
    Span::raw(s).width()
}

pub(super) fn char_width(c: char) -> usize {
    str_width(c.encode_utf8(&mut [0; 4]))
}

/// a line's text without its styles
pub fn line_text(l: &Line) -> String {
    l.spans.iter().map(|s| s.content.as_ref()).collect()
}

// the longest start of `s` that fits in `n` columns, and the columns left.
// counts columns, not chars, so wide (cjk) text gets cut short enough too
pub(super) fn cut(s: &str, n: usize) -> (&str, usize) {
    let mut left = n;
    for (i, c) in s.char_indices() {
        match left.checked_sub(char_width(c)) {
            Some(l) => left = l,
            None => return (&s[..i], left),
        }
    }
    (s, left)
}

// the first `n` columns of a word, and the rest
pub(super) fn split_at_width(w: Spans, n: usize) -> (Spans, Spans) {
    let (mut head, mut tail) = (Vec::new(), Vec::new());
    let mut left = n;
    for s in w {
        if left == 0 {
            tail.push(s);
            continue;
        }
        let (a, rest) = cut(&s.content, left);
        let b = &s.content[a.len()..];
        left = if b.is_empty() { rest } else { 0 };
        if !a.is_empty() {
            head.push(Span::styled(a.to_string(), s.style));
        }
        if !b.is_empty() {
            tail.push(Span::styled(b.to_string(), s.style));
        }
    }
    (head, tail)
}

pub(super) fn blank(l: &Line) -> bool {
    l.spans.iter().all(|s| s.content.trim().is_empty())
}

// code as it shows: nbsp is a space, and tabs go to the next stop (every 8
// columns from the start of the line, as nroff has them). terminals and the
// pager don't draw tabs themselves. `col` carries on across a line's runs
pub(super) fn code_text(s: &str, col: &mut usize) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\t' => {
                let n = 8 - *col % 8;
                out.push_str(&SPACES[..n]);
                *col += n;
            }
            '\u{a0}' => {
                out.push(' ');
                *col += 1;
            }
            c => {
                out.push(c);
                *col += char_width(c);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_tabs_become_spaces_at_stops() {
        let mut col = 0;
        assert_eq!(code_text("BEGIN\t{", &mut col), "BEGIN   {");
        assert_eq!(col, 9);
        // the stop counts from the line start, across runs
        assert_eq!(code_text("\tx", &mut col), "       x");
        assert_eq!(code_text("\u{a0}a", &mut 0), " a");
    }
}
