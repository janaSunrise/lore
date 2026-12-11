//! breaking styled text into words and filling lines with them

use ratatui::text::{Line, Span};

use super::text::{Spans, pad, split_at_width, width_of};
use super::{Paint, Renderer};
use crate::page::Run;

impl Renderer<'_> {
    // splits runs into words. a word can cross runs (`--color` `=` `when`), and
    // a non-breaking space stays inside its word. `None` is a `.br` line break
    pub(super) fn words(&self, t: &[Run], paint: Option<Paint>) -> Vec<Option<Spans>> {
        let mut out = Vec::new();
        let mut cur: Spans = Vec::new();
        let end = |cur: &mut Spans, out: &mut Vec<Option<Spans>>| {
            if !cur.is_empty() {
                out.push(Some(std::mem::take(cur)));
            }
        };
        // spaces end a word, `\n` also ends the line. nbsp is part of the word
        let breaks = |c: char| c == '\n' || (c.is_whitespace() && c != '\u{a0}');
        for r in t {
            let look = self.theme.look(paint.unwrap_or(Paint::Text(r.style)));
            let mut rest = r.text.as_str();
            while !rest.is_empty() {
                let n = rest.find(breaks).unwrap_or(rest.len());
                if n > 0 {
                    let w = rest[..n].replace('\u{a0}', " ");
                    match cur.last_mut() {
                        Some(s) if s.style == look => s.content.to_mut().push_str(&w),
                        _ => cur.push(Span::styled(w, look)),
                    }
                }
                let Some(c) = rest[n..].chars().next() else {
                    break;
                };
                end(&mut cur, &mut out);
                if c == '\n' {
                    out.push(None);
                }
                rest = &rest[n + c.len_utf8()..];
            }
        }
        end(&mut cur, &mut out);
        out
    }

    // fills lines up to `width`. the first line starts with `first`, the rest
    // with `rest` spaces
    pub(super) fn wrap(
        &self,
        t: &[Run],
        first: Spans,
        rest: usize,
        width: usize,
        paint: Option<Paint>,
    ) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        let mut len = width_of(&first);
        let mut cur = first;
        let mut empty = true;
        for w in self.words(t, paint) {
            let Some(w) = w else {
                lines.push(Line::from(std::mem::replace(&mut cur, vec![pad(rest)])));
                len = rest;
                empty = true;
                continue;
            };
            if !empty && len + 1 + width_of(&w) > width {
                lines.push(Line::from(std::mem::replace(&mut cur, vec![pad(rest)])));
                len = rest;
                empty = true;
            }
            if !empty {
                cur.push(pad(1));
                len += 1;
            }
            // longer than a whole line (a long path, a url): split it at the edge
            let mut w = w;
            while empty && len + width_of(&w) > width && width > len {
                let (mut head, mut tail) = split_at_width(w, width - len);
                if head.is_empty() && len <= rest {
                    // a wide char in the last free column. a new line wouldn't have
                    // more room, so let one char run over instead of looping forever
                    (head, tail) = split_at_width(tail, 2);
                    if tail.is_empty() {
                        w = head;
                        break;
                    }
                }
                cur.extend(head);
                lines.push(Line::from(std::mem::replace(&mut cur, vec![pad(rest)])));
                len = rest;
                w = tail;
            }
            len += width_of(&w);
            cur.extend(w);
            empty = false;
        }
        // a prefix with something in it (a marker, a label) still gets its line
        if !empty || cur.iter().any(|s| !s.content.trim().is_empty()) {
            lines.push(Line::from(cur));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::tests::{strs, text};

    use crate::page::{Run, Style};
    use crate::theme::Theme;

    #[test]
    fn wide_chars_in_one_free_column_dont_hang() {
        let t = Theme::default();
        let l = Renderer::new(&t, 40).wrap(&text(&"漢".repeat(30)), vec![], 39, 40, None);
        // 20 fill the first line, then one per line at the indent
        assert_eq!(l.len(), 11, "{:?}", strs(&l));
        assert!(strs(&l)[1..].iter().all(|s| s.trim() == "漢"));
    }

    #[test]
    fn wraps_at_words_with_hanging_indent() {
        let t = Theme::default();
        let l = Renderer::new(&t, 80).wrap(&text("aaa bbb ccc ddd"), vec![pad(2)], 4, 11, None);
        assert_eq!(strs(&l), ["  aaa bbb", "    ccc ddd"]);
    }

    #[test]
    fn glued_runs_stay_one_word_and_nbsp_holds() {
        let t = vec![
            Run {
                text: "--color".into(),
                style: Style::Flag,
            },
            Run {
                text: "=".into(),
                style: Style::Plain,
            },
            Run {
                text: "when x\u{a0}y".into(),
                style: Style::Arg,
            },
        ];
        let th = Theme::default();
        let l = Renderer::new(&th, 80).wrap(&t, vec![], 0, 14, None);
        assert_eq!(strs(&l), ["--color=when", "x y"]);
    }

    #[test]
    fn words_longer_than_a_line_split() {
        let th = Theme::default();
        let l = Renderer::new(&th, 80).wrap(&text("ab /very/long/path"), vec![pad(2)], 2, 10, None);
        assert_eq!(strs(&l), ["  ab", "  /very/lo", "  ng/path"]);
    }

    #[test]
    fn hard_breaks() {
        let th = Theme::default();
        let l = Renderer::new(&th, 80).wrap(&text("a\nb"), vec![], 0, 80, None);
        assert_eq!(strs(&l), ["a", "b"]);
    }

    #[test]
    fn wide_chars_count_double() {
        let th = Theme::default();
        // 6 + 1 + 2 fits in 10, 8 + 1 + 2 doesn't
        let l = Renderer::new(&th, 80).wrap(&text("漢字漢 ab"), vec![], 0, 10, None);
        assert_eq!(strs(&l), ["漢字漢 ab"]);
        let l = Renderer::new(&th, 80).wrap(&text("漢字漢字 ab"), vec![], 0, 10, None);
        assert_eq!(strs(&l), ["漢字漢字", "ab"]);
    }
}
