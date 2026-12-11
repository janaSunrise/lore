//! `see also gzip · zstd · cpio` on one line

use super::text::pad;
use super::{Anchor, Paint, Renderer};
use crate::page::{Block, Page, Run, Style, Text, plain};

// one comma-separated piece of SEE ALSO: a name (`gzip(1)`, `cpio`) or a
// title (`The Git User's Manual[1]`). a piece of a sentence (`see the
// handbook`) starts lowercase, which means the section is prose
fn list_item(item: &str) -> bool {
    !item.contains(char::is_whitespace) || item.starts_with(char::is_uppercase)
}

// `gzip(1)`, `curses(3X)`
fn is_ref(w: &str) -> bool {
    w.strip_suffix(')')
        .and_then(|w| w.split_once('('))
        .is_some_and(|(name, sect)| {
            !name.is_empty()
                && sect.starts_with(|c: char| c.is_ascii_digit())
                && sect.chars().all(|c| c.is_ascii_alphanumeric())
        })
}

impl Renderer<'_> {
    // `see also gzip · zstd · cpio`: a plain list of references on one line.
    // false when the section is more than that, so it renders as usual
    pub(super) fn see_also(&mut self, p: &Page, blocks: &[Block]) -> bool {
        let mut items = Vec::new();
        for b in blocks {
            let Block::Para(t) = b else { return false };
            for piece in plain(t).split(',') {
                let piece = piece.trim().trim_end_matches('.').trim();
                // `, and cpio(1)`
                let piece = ["and ", "or "]
                    .iter()
                    .find_map(|w| piece.strip_prefix(w))
                    .unwrap_or(piece);
                if piece.is_empty() {
                    continue;
                }
                // `launchd(8) launchd.conf(5)`: references with no commas between
                if piece.split_whitespace().all(is_ref) {
                    items.extend(piece.split_whitespace().map(String::from));
                    continue;
                }
                if piece.chars().count() > 40 || !list_item(piece) {
                    return false;
                }
                items.push(piece.to_string());
            }
        }
        // a list has at least one plain reference, not only titles
        if !items.iter().any(|i| !i.contains(char::is_whitespace)) {
            return false;
        }
        let mut text = Text::new();
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                text.push(Run::plain(" · "));
            }
            // `gzip(1)` on a section 1 page is just `gzip`
            let (name, style) = match item.strip_suffix(')').and_then(|i| i.split_once('(')) {
                Some((n, sect)) if !n.contains(' ') && sect == p.section => {
                    (n.to_string(), Style::Ref)
                }
                Some((n, _)) if !n.contains(' ') => (item.clone(), Style::Ref),
                _ => (item.clone(), Style::Plain),
            };
            // keeps a multi-word item from breaking across lines
            text.push(Run {
                text: name.replace(' ', "\u{a0}"),
                style,
            });
        }
        self.gap();
        self.anchors.push(Anchor {
            title: "See also".into(),
            line: self.out.len(),
            tags: 0,
        });
        let first = vec![pad(2), self.span("see also ", Paint::Muted)];
        let dot = self.theme.look(Paint::Border);
        let lines = self.wrap(&text, first, 11, self.width, None);
        for mut l in lines {
            for s in &mut l.spans {
                if s.content == "·" {
                    s.style = dot;
                }
            }
            self.out.push(l);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::Page;
    use crate::render::tests::{strs, text};
    use crate::render::to_plain;
    use crate::theme::Theme;

    #[test]
    fn see_also_is_one_line() {
        let p = Page {
            section: "1".into(),
            ..Page::default()
        };
        let th = Theme::default();
        let mut r = Renderer::new(&th, 60);
        let refs = Block::Para(text(
            "bzip2(1), cpio(1), libarchive(3), The Git User’s Manual[1].",
        ));
        assert!(r.see_also(&p, &[refs]));
        // multi-word items don't break inside; the section number goes when it's the page's own
        assert_eq!(
            strs(&r.out),
            [
                "  see also bzip2 · cpio · libarchive(3) ·",
                "           The Git User’s Manual[1]"
            ]
        );
        assert!(to_plain(&r.out).starts_with("  see also bzip2 · cpio · libarchive(3)"));
        // a section with more than references renders as usual
        let mut r = Renderer::new(&th, 60);
        assert!(!r.see_also(&p, &[Block::Literal(vec![])]));
        // and so does a sentence, even one with commas in it
        let prose = Block::Para(text("For details, see the handbook, or ask on the list."));
        assert!(!r.see_also(&p, &[prose]));
        let titles = Block::Para(text("The Handbook, The FAQ"));
        assert!(!r.see_also(&p, &[titles]));
        // references with only spaces between, and a trailing `and`
        let mut r = Renderer::new(&th, 60);
        let refs = Block::Para(text("launchd(8) launchd.conf(5), cpio, and tar(5)."));
        assert!(r.see_also(&p, &[refs]));
        assert_eq!(
            strs(&r.out),
            ["  see also launchd(8) · launchd.conf(5) · cpio · tar(5)"]
        );
    }
}
