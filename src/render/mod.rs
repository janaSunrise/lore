//! turns a page into lines: the header, the common examples, then every
//! section. a theme says what each kind of text looks like.

mod blocks;
mod examples;
mod header;
mod modes;
mod output;
mod see_also;
mod text;
mod wrap;

use ratatui::text::{Line, Span};

use crate::page::{Block, ListKind, Page, capitalize};
use crate::theme::{Paint, Theme};

pub use output::{to_ansi, to_plain};
pub use text::line_text;
pub(crate) use text::width_of;
use text::{cut, pad, str_width};

/// a rendered page, plus where each section starts so the pager can jump
#[derive(Default)]
pub struct Doc {
    pub lines: Vec<Line<'static>>,
    pub anchors: Vec<Anchor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub title: String,
    pub line: usize,
    // tag items in the section, to find the options when there's no OPTIONS
    pub tags: usize,
}

pub fn page(p: &Page, width: usize, theme: &Theme) -> Doc {
    let mut r = Renderer::new(theme, width.max(40));
    let (intro, examples) = examples::examples(p);

    let usage = header::usage(p);
    r.header(p, &usage);
    if !examples.is_empty() {
        r.common(&intro, &examples);
    }
    for s in &p.sections {
        let is = |t: &str| s.title.eq_ignore_ascii_case(t);
        if (is("SYNOPSIS") && !usage.is_empty()) || (is("EXAMPLES") && !examples.is_empty()) {
            continue;
        }
        if is("SEE ALSO") && r.see_also(p, &s.blocks) {
            continue;
        }
        let tags = tags_in(&s.blocks);
        r.section(&section_title(&s.title), &count_label(&s.title, tags), tags);
        r.blocks(&s.blocks, IND);
    }
    Doc {
        lines: r.out,
        anchors: r.anchors,
    }
}

// where section content starts
const IND: usize = 3;
// how far a list body sits under its tag
const BODY: usize = 4;

struct Renderer<'t> {
    out: Vec<Line<'static>>,
    anchors: Vec<Anchor>,
    width: usize,
    // the next block sits right under a tag, no blank line before it
    tight: bool,
    theme: &'t Theme,
}

impl<'t> Renderer<'t> {
    fn new(theme: &'t Theme, width: usize) -> Self {
        Renderer {
            out: Vec::new(),
            anchors: Vec::new(),
            width,
            tight: false,
            theme,
        }
    }

    fn span(&self, text: impl Into<String>, paint: Paint) -> Span<'static> {
        Span::styled(text.into(), self.theme.look(paint))
    }

    // ` Options ────────── 121 options `
    fn rule(&self, title: &str, right: &str) -> Line<'static> {
        // at least ` T ──`. a title too long even for that gets cut
        let room = self.width.saturating_sub(4);
        let title = if str_width(title) > room {
            format!("{}…", cut(title, room.saturating_sub(1)).0.trim_end())
        } else {
            title.to_string()
        };
        let used = str_width(&title) + 2;
        // the count goes first when space runs out
        let right_w = str_width(right) + 1;
        let right = if !right.is_empty() && used + 2 + right_w <= self.width {
            right
        } else {
            ""
        };
        let right_w = if right.is_empty() { 0 } else { right_w };

        let mut l = vec![pad(1), self.span(title, Paint::Title), pad(1)];
        l.push(self.span(
            "─".repeat(self.width.saturating_sub(used + right_w)),
            Paint::Border,
        ));
        if !right.is_empty() {
            l.push(pad(1));
            l.push(self.span(right, Paint::Muted));
        }
        Line::from(l)
    }

    // one blank line between blocks, never two
    fn gap(&mut self) {
        if std::mem::take(&mut self.tight) {
            return;
        }
        if self.out.last().is_some_and(|l| !text::blank(l)) {
            self.out.push(Line::default());
        }
    }

    // a section rule; what follows sits right under it
    fn section(&mut self, title: &str, right: &str, tags: usize) {
        self.gap();
        self.anchors.push(Anchor {
            title: title.to_string(),
            line: self.out.len(),
            tags,
        });
        let rule = self.rule(title, right);
        self.out.push(rule);
        self.tight = true;
    }
}

fn tags_in(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|b| match b {
            Block::List(l) => {
                let own = if l.kind == ListKind::Tag {
                    l.items.len()
                } else {
                    0
                };
                own + l.items.iter().map(|i| tags_in(&i.body)).sum::<usize>()
            }
            Block::Indented(bs) => tags_in(bs),
            _ => 0,
        })
        .sum()
}

// `EXIT STATUS` -> `Exit status`. titles already in mixed case stay as they are
fn section_title(t: &str) -> String {
    if t.chars().any(char::is_lowercase) {
        return t.to_string();
    }
    capitalize(&t.to_lowercase())
}

fn count_label(title: &str, n: usize) -> String {
    if n < 2 {
        return String::new();
    }
    let t = title.to_uppercase();
    let noun = if t.contains("OPTION") {
        "options"
    } else if t.contains("ENVIRONMENT") {
        "variables"
    } else if t.contains("COMMAND") {
        "commands"
    } else if t.contains("PRIMAR") {
        "primaries"
    } else {
        "entries"
    };
    format!("{n} {noun}")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::page::{Run, Text};

    pub fn text(s: &str) -> Text {
        vec![Run::plain(s)]
    }

    pub fn strs(lines: &[Line]) -> Vec<String> {
        to_plain(lines).lines().map(String::from).collect()
    }

    #[test]
    fn titles_and_rules() {
        assert_eq!(section_title("EXIT STATUS"), "Exit status");
        assert_eq!(section_title("Synopsis"), "Synopsis");
        let th = Theme::default();
        let r = Renderer::new(&th, 30);
        assert_eq!(
            strs(&[r.rule("Options", "3 options")]),
            [" Options ─────────── 3 options"]
        );
        // no room for the count, then no room for the whole title
        assert_eq!(
            strs(&[r.rule("A fairly long title here", "11 entries")]),
            [" A fairly long title here ────"]
        );
        assert_eq!(
            strs(&[r.rule("A title much too long for thirty", "")]),
            [" A title much too long for… ──"]
        );
        // wide chars get cut by columns, so the rule still fits
        let l = strs(&[r.rule(&"漢".repeat(20), "")]);
        assert_eq!(Span::raw(l[0].as_str()).width(), 30, "{l:?}");
    }
}
