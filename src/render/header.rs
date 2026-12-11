//! the boxed name, what the page does, and the usage lines

use ratatui::text::Line;

use super::text::{Spans, cut, pad, str_width};
use super::{Paint, Renderer};
use crate::page::{Block, Page, Run, Text, plain};

// the usage lines for the header. only when they're all SYNOPSIS has: a list
// or table in there would be lost, so then it stays a section of its own
pub(super) fn usage(p: &Page) -> Vec<Text> {
    fn only_usage(blocks: &[Block]) -> bool {
        blocks.iter().all(|b| match b {
            Block::Para(_) | Block::Literal(_) => true,
            Block::Indented(inner) => only_usage(inner),
            _ => false,
        })
    }
    match p.section("SYNOPSIS") {
        Some(s) if only_usage(&s.blocks) => {
            let lines = p.synopsis();
            let text = lines.iter().map(|l| plain(l)).collect::<Vec<_>>().join(" ");
            if prose(p, &text) { Vec::new() } else { lines }
        }
        _ => Vec::new(),
    }
}

// `See the built-in command description in ...`: a sentence, not a usage
fn prose(p: &Page, text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let first = words.first().copied().unwrap_or("");
    let named = first == p.name || p.names.iter().any(|n| n == first);
    let flags = text.contains('[') || words.iter().any(|w| w.starts_with('-'));
    let end = text.trim_end();
    !named
        && !flags
        && end.ends_with('.')
        && !end.ends_with("...")
        && first.chars().all(char::is_alphabetic)
        && words.len() >= 4
}

fn os_name() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macOS",
        "linux" => "Linux",
        "freebsd" => "FreeBSD",
        "openbsd" => "OpenBSD",
        "netbsd" => "NetBSD",
        other => other,
    }
}

// left edge of the header
const EDGE: usize = 2;

impl Renderer<'_> {
    // the name in a box, `name · summary` and `source · section` beside
    // it, then the usage lines at full width
    pub(super) fn header(&mut self, p: &Page, synopsis: &[Text]) {
        // a very long name would push the text off the page
        let max = (self.width / 2).saturating_sub(6).max(3);
        let name = if str_width(&p.name) > max {
            format!("{}…", cut(&p.name, max - 1).0)
        } else {
            p.name.clone()
        };
        let k = str_width(&name);
        let border = |s: String| self.span(s, Paint::Border);
        let side = format!("│{}│", " ".repeat(k + 4));
        let boxed: [Spans; 5] = [
            vec![border(format!("╭{}╮", "─".repeat(k + 4)))],
            vec![border(side.clone())],
            vec![
                border("│  ".into()),
                self.span(name, Paint::Name),
                border("  │".into()),
            ],
            vec![border(side)],
            vec![border(format!("╰{}╯", "─".repeat(k + 4)))],
        ];
        let col = EDGE + k + 6 + 3;

        // the text beside the box starts a row above the name
        let mut text: Vec<Line<'static>> = Vec::new();
        let mut first = vec![self.span(p.name.clone(), Paint::Name)];
        let summary = vec![Run::plain(p.description.clone())];
        if !p.description.is_empty() {
            first.push(self.span(" · ", Paint::Muted));
        }
        text.extend(self.wrap(&summary, first, 0, self.width - col, None));
        let source = p.source.clone().unwrap_or_else(|| os_name().into());
        let meta = match p.section.as_str() {
            "" => source,
            s => format!("{source} · section {s}"),
        };
        let meta = vec![Run::plain(meta)];
        text.extend(self.wrap(&meta, vec![], 0, self.width - col, Some(Paint::Muted)));
        // the other names the page goes by
        let mut also: Vec<&str> = Vec::new();
        for n in &p.names {
            if *n != p.name && !also.contains(&n.as_str()) {
                also.push(n);
            }
        }
        if !also.is_empty() {
            // a name with a space (`cryptexctl detach`) stays on one line
            let names = also
                .iter()
                .map(|n| n.replace(' ', "\u{a0}"))
                .collect::<Vec<_>>();
            let names = vec![Run::plain(names.join(", "))];
            let label = "also ";
            let first = vec![self.span(label, Paint::Muted)];
            text.extend(self.wrap(
                &names,
                first,
                label.len(),
                self.width - col,
                Some(Paint::Muted),
            ));
        }

        for i in 0..boxed.len().max(text.len() + 1) {
            let mut l = vec![pad(EDGE)];
            match boxed.get(i) {
                Some(b) => l.extend(b.iter().cloned()),
                None => l.push(pad(k + 6)),
            }
            if let Some(t) = i.checked_sub(1).and_then(|i| text.get(i)) {
                l.push(pad(3));
                l.extend(t.spans.iter().cloned());
            }
            self.out.push(Line::from(l));
        }

        if synopsis.is_empty() {
            return;
        }
        self.out.push(Line::default());
        let at = EDGE + "usage ".len();
        for (i, line) in synopsis.iter().enumerate() {
            // literal usage lines keep their own indent; wrapped bits hang under it
            let plain_line = plain(line);
            let lead = plain_line.len() - plain_line.trim_start().len();
            let first_word = plain_line.split_whitespace().next().map_or(0, str_width);
            let hang = if lead > 0 {
                at + lead + 4
            } else {
                at + (first_word + 1).min(self.width / 3)
            };
            let mut first = vec![pad(EDGE)];
            first.push(if i == 0 {
                self.span("usage ", Paint::Label)
            } else {
                pad(6)
            });
            first.push(pad(lead));
            let lines = self.wrap(line, first, hang, self.width, None);
            self.out.extend(lines);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::Page;
    use crate::render::tests::text;
    use crate::render::{page, to_plain};
    use crate::theme::Theme;

    #[test]
    fn synopsis_with_more_than_usage_stays_a_section() {
        let src = ".TH T 1\n.SH SYNOPSIS\nfoo [options]\n.TP\n.B foo\\-bar\nthe bar variant\n";
        let out = to_plain(&page(&crate::parse(src), 80, &Theme::default()).lines);
        assert!(!out.contains("usage"), "{out}");
        for want in ["Synopsis ─", "foo [options]", "foo-bar", "the bar variant"] {
            assert!(out.contains(want), "{want}: {out}");
        }
        // only usage lines: they go up into the header
        let src = ".TH T 1\n.SH SYNOPSIS\nfoo [options]\n";
        let out = to_plain(&page(&crate::parse(src), 80, &Theme::default()).lines);
        assert!(
            out.contains("usage foo [options]") && !out.contains("Synopsis"),
            "{out}"
        );
    }

    #[test]
    fn a_sentence_in_synopsis_is_not_a_usage() {
        let render = |syn: &str| {
            let src =
                format!(".TH T 1\n.SH NAME\nt \\- x\n.SH SYNOPSIS\n{syn}\n.SH DESCRIPTION\nd\n");
            to_plain(&page(&crate::parse(&src), 80, &Theme::default()).lines)
        };
        let out = render("See the shell manual page for these.");
        assert!(!out.contains("usage"), "{out}");
        assert!(
            out.contains("Synopsis") && out.contains("See the shell manual page"),
            "{out}"
        );
        // a real one stays a usage, full stop or not
        assert!(render("t [-a] file ...").contains("usage t [-a] file ..."));
        assert!(render("t [options].").contains("usage t [options]."));
        // a two-word name said twice (cryptexctl)
        let src = ".Dd 2024\n.Dt T 1\n.Os\n.Sh NAME\n.Nm t sub\n.Nd x\n.Sh SYNOPSIS\n.Nm\nsub\n.Ar file\n";
        let out = to_plain(&page(&crate::parse(src), 80, &Theme::default()).lines);
        assert!(out.contains("usage t sub file\n"), "{out}");
        // perlrun: the command isn't the page name, but has flags
        assert!(render("perl [ -sTtuUWX ] [ programfile ] [ argument ]...").contains("usage perl"));
    }

    #[test]
    fn header_layout() {
        let p = Page {
            name: "tool".into(),
            section: "1".into(),
            description:
                "a fairly long summary that has to wrap, 漢字 included, because it keeps going on"
                    .into(),
            sections: vec![crate::page::Section {
                title: "SYNOPSIS".into(),
                blocks: vec![
                    Block::Para(text("tool [-a] file")),
                    Block::Para(text("tool -b")),
                ],
            }],
            ..Page::default()
        };
        let th = Theme::default();
        let mut r = Renderer::new(&th, 60);
        r.header(&p, &usage(&p));
        let s = to_plain(&r.out);
        let want = format!(
            "  ╭────────╮\n  │        │   tool · a fairly long summary that has to\n  │  tool  │   wrap, 漢字 included, because it keeps going\n  │        │   on\n  ╰────────╯   {} · section 1\n\n  usage tool [-a] file\n        tool -b\n",
            os_name()
        );
        assert_eq!(s, want);
        assert!(r.out.iter().all(|l| l.width() <= 60));

        // other names go under the section, wrapped under themselves, no dupes
        let p = Page {
            names: ["tool", "tl", "t2", "tool", "tl", "toolctl", "toolbox"]
                .map(String::from)
                .into(),
            description: "does things".into(),
            ..p
        };
        let mut r = Renderer::new(&th, 40);
        r.header(&p, &[]);
        let want = format!(
            "  ╭────────╮\n  │        │   tool · does things\n  │  tool  │   {} · section 1\n  │        │   also tl, t2, toolctl,\n  ╰────────╯        toolbox\n",
            os_name()
        );
        assert_eq!(to_plain(&r.out), want);
    }
}
