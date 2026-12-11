//! the parsed page. both parsers (mdoc, man) produce this and the renderer draws it

use crate::roff::{self, Font, Fonts};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Style {
    Plain,
    Bold,
    Italic,
    Mono,
    // the rest come from mdoc, which says what a word is
    Cmd,      // Nm Cm Ic
    Flag,     // Fl
    Arg,      // Ar Fa Va
    Path,     // Pa
    Env,      // Ev
    Literal,  // Li Ql Dv Er Ad Cd Fd In Ms
    Emphasis, // Em
    Strong,   // Sy
    Ref,      // Xr Sx
    Link,     // Lk Mt
    Func,     // Fn Fo
    Type,     // Ft Vt
}

// plain roff text only knows fonts
impl From<Font> for Style {
    fn from(f: Font) -> Self {
        match f {
            Font::Regular => Style::Plain,
            Font::Bold | Font::BoldItalic => Style::Bold,
            Font::Italic => Style::Italic,
            Font::Mono => Style::Mono,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub style: Style,
}

impl Run {
    pub fn plain(text: impl Into<String>) -> Self {
        Run {
            text: text.into(),
            style: Style::Plain,
        }
    }
}

/// styled text. `\n` in a run is a forced line break, `\u{a0}` a non-breaking space
pub type Text = Vec<Run>;

pub fn plain(t: &[Run]) -> String {
    t.iter().map(|r| r.text.as_str()).collect()
}

/// a roff line as runs in its fonts, and whether it ended in `\c`
pub fn runs(s: &str, fonts: &mut Fonts) -> (Text, bool) {
    let inl = roff::inline(s, fonts);
    let t = inl
        .spans
        .into_iter()
        .map(|s| Run {
            text: s.text,
            style: s.font.into(),
        })
        .collect();
    (t, inl.joined)
}

pub fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

// the dashes between a page's names and what it does
pub fn is_dash(w: &str) -> bool {
    matches!(w, "-" | "--" | "\u{2013}" | "\u{2014}")
}

/// `grep, egrep` -> `["grep", "egrep"]`
pub fn split_names(s: &str) -> Vec<String> {
    s.split(',')
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect()
}

/// `grep, egrep - search` or `- search`: the names, then what it does,
/// split at the first dash that stands alone
pub fn split_name_line(s: &str) -> Option<(Vec<String>, String)> {
    let s = s.trim();
    let mut at = 0;
    for w in s.split(' ') {
        if is_dash(w) {
            return Some((split_names(&s[..at]), s[at + w.len()..].trim().to_string()));
        }
        at += w.len() + 1;
    }
    None
}

/// adds words to the end of `s`, a space between
pub fn append_words(s: &mut String, more: &str) {
    let more = more.trim();
    if !more.is_empty() {
        if !s.is_empty() {
            s.push(' ');
        }
        s.push_str(more);
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    /// first name in NAME, e.g. `tar`
    pub name: String,
    /// every name in NAME (`ls`, or `bzip2, bunzip2, bzcat`)
    pub names: Vec<String>,
    pub section: String,
    /// the one-liner after the dash in NAME
    pub description: String,
    pub date: Option<String>,
    /// where it's from: `macOS 15`, `Git 2.56.1`. none when the page doesn't say
    pub source: Option<String>,
    /// `General Commands Manual`, `Git Manual`
    pub manual: Option<String>,
    /// every section but NAME, in order
    pub sections: Vec<Section>,
}

impl Page {
    pub fn section(&self, title: &str) -> Option<&Section> {
        self.sections
            .iter()
            .find(|s| s.title.eq_ignore_ascii_case(title))
    }

    /// usage lines from SYNOPSIS, one per paragraph or literal line
    pub fn synopsis(&self) -> Vec<Text> {
        // usage lines: paragraphs and literal lines, also inside indents (npm, many gnu pages)
        fn walk(blocks: &[Block], out: &mut Vec<Text>) {
            for b in blocks {
                match b {
                    Block::Para(t) => out.push(t.clone()),
                    Block::Literal(lines) => out.extend(lines.iter().cloned()),
                    Block::Indented(inner) => walk(inner, out),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        if let Some(s) = self.section("SYNOPSIS") {
            walk(&s.blocks, &mut out);
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Para(Text),
    /// keep line breaks and spacing: code, examples
    Literal(Vec<Text>),
    Indented(Vec<Block>),
    List(List),
    /// rows of cells
    Table(Vec<Vec<Text>>),
    /// a subsection title (`.Ss`, `.SS`)
    Heading(Text),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    pub kind: ListKind,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    /// a term and its description: options, flags, keys
    Tag,
    Bullet,
    Dash,
    Enum,
    /// no marker at all
    Plain,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// the term for tag lists, the marker (`•`, `1.`) otherwise
    pub tag: Text,
    pub body: Vec<Block>,
}

/// builds a [`Text`] word by word, with roff-ish spacing: a space between
/// words unless told to glue them, no space before closing punctuation.
#[derive(Debug, Clone)]
pub(crate) struct TextBuf {
    text: Text,
    glue: bool,
    /// the first thing in here attaches to whatever comes before it (`.Ac` -> `⟩`)
    lead_glue: bool,
    /// `.Sm off` turns spacing off
    pub spacing: bool,
    // `.Sm off` still spaces the first thing after it from what came before
    pub space_once: bool,
}

impl Default for TextBuf {
    fn default() -> Self {
        TextBuf {
            text: Vec::new(),
            glue: false,
            lead_glue: false,
            spacing: true,
            space_once: false,
        }
    }
}

impl TextBuf {
    pub fn with_spacing(spacing: bool) -> Self {
        TextBuf {
            spacing,
            ..TextBuf::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn text(&self) -> &[Run] {
        &self.text
    }

    pub fn take(&mut self) -> Text {
        self.glue = false;
        self.lead_glue = false;
        std::mem::take(&mut self.text)
    }

    /// appends as-is, no spacing logic
    pub fn push(&mut self, s: &str, style: Style) {
        if s.is_empty() {
            return;
        }
        match self.text.last_mut() {
            Some(last) if last.style == style => last.text.push_str(s),
            _ => self.text.push(Run {
                text: s.into(),
                style,
            }),
        }
    }

    fn space(&mut self) {
        if self.text.is_empty() {
            return;
        }
        if !self.glue && (self.spacing || self.space_once) {
            self.push(" ", Style::Plain);
        }
    }

    /// a word, spaced from the one before
    pub fn word(&mut self, s: &str, style: Style) {
        if s.is_empty() {
            return;
        }
        self.space();
        self.push(s, style);
        self.glue = false;
        self.space_once = false;
    }

    /// closing punctuation: `.` `,` `)` — no space before
    pub fn close(&mut self, s: &str, style: Style) {
        if self.text.is_empty() {
            self.lead_glue = true;
        }
        self.push(s, style);
        self.glue = false;
    }

    /// opening punctuation: `(` `[` — no space after
    pub fn open(&mut self, s: &str, style: Style) {
        self.word(s, style);
        self.glue = true;
    }

    /// the next word attaches without a space
    pub fn glue(&mut self) {
        self.glue = true;
    }

    /// adds a whole line's worth of text (another buffer or a text line)
    pub fn append(&mut self, other: TextBuf) {
        if other.is_empty() {
            self.glue |= other.glue;
            return;
        }
        if !other.lead_glue {
            self.space();
        }
        self.space_once = false;
        // moves each run in; only same-style neighbours get joined
        for r in other.text {
            match self.text.last_mut() {
                _ if r.text.is_empty() => {}
                Some(last) if last.style == r.style => last.text.push_str(&r.text),
                _ => self.text.push(r),
            }
        }
        self.glue = other.glue;
    }

    pub fn append_runs(&mut self, runs: Text, then_glue: bool) {
        let mut b = TextBuf::with_spacing(self.spacing);
        b.text = runs;
        b.glue = then_glue;
        self.append(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_rules() {
        let mut b = TextBuf::default();
        b.word("a", Style::Flag);
        b.word("b", Style::Arg);
        b.close(",", Style::Plain);
        b.open("[", Style::Plain);
        b.word("c", Style::Plain);
        b.close("]", Style::Plain);
        b.glue();
        b.word("d", Style::Plain);
        assert_eq!(plain(&b.take()), "a b, [c]d");
    }

    #[test]
    fn same_style_runs_merge() {
        let mut b = TextBuf::default();
        b.word("x", Style::Plain);
        b.word("y", Style::Plain);
        b.word("-z", Style::Flag);
        let t = b.take();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].text, "x y ");
    }

    #[test]
    fn append_keeps_glue_and_lead_glue() {
        let mut a = TextBuf::default();
        a.word("[", Style::Plain);
        a.glue();
        let mut line = TextBuf::default();
        line.word("x", Style::Plain);
        a.append(line);
        let mut close = TextBuf::default();
        close.close("]", Style::Plain);
        a.append(close);
        assert_eq!(plain(&a.take()), "[x]");
    }
}
