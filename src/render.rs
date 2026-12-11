//! turns a page into lines: the header, the common examples, then every
//! section. a theme says what each kind of text looks like.

use std::collections::HashMap;

use ratatui::style::{Color, Modifier, Style as Look};
use ratatui::text::{Line, Span};

use crate::page::{Block, Item, List, ListKind, Page, Run, Style, Text, capitalize, plain};

/// what a piece of text is, so a theme can colour it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Paint {
    Text(Style),
    Border,
    Title,
    Label,
    Heading,
    Muted,
    Number,
    Code,
    Name,
    // the pager's own bits
    Badge,
    Key,
    Match,
    Current,
}

/// paint -> look. anything missing is drawn plain
#[derive(Debug, Clone, Default)]
pub struct Theme {
    pub looks: HashMap<Paint, Look>,
}

impl Theme {
    pub fn look(&self, p: Paint) -> Look {
        self.looks.get(&p).copied().unwrap_or_default()
    }
}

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

/// with escape codes for the colours, for `--plain` on a terminal
pub fn to_ansi(lines: &[Line]) -> String {
    use crossterm::Command;
    use crossterm::style::{Attribute, ContentStyle, ResetColor, SetStyle};
    let mut out = String::new();
    for l in lines {
        // trailing padding draws nothing, so it goes
        let end = l
            .spans
            .iter()
            .rposition(|s| !s.content.trim().is_empty() || s.style.bg.is_some());
        for s in &l.spans[..end.map_or(0, |e| e + 1)] {
            if s.style == Look::default() {
                out.push_str(&s.content);
                continue;
            }
            let mut cs = ContentStyle::new();
            cs.foreground_color = s.style.fg.and_then(term_color);
            cs.background_color = s.style.bg.and_then(term_color);
            for (m, a) in [
                (Modifier::BOLD, Attribute::Bold),
                (Modifier::ITALIC, Attribute::Italic),
                (Modifier::UNDERLINED, Attribute::Underlined),
                (Modifier::DIM, Attribute::Dim),
            ] {
                if s.style.add_modifier.contains(m) {
                    cs.attributes.set(a);
                }
            }
            // a full reset after each styled span, not crossterm's `39`/`22`:
            // some ansi readers (freeze, older tools) don't know those, and the
            // colour then runs on to the end of the line
            let _ = SetStyle(cs).write_ansi(&mut out);
            out.push_str(&s.content);
            let _ = ResetColor.write_ansi(&mut out);
        }
        out.push('\n');
    }
    out
}

fn term_color(c: Color) -> Option<crossterm::style::Color> {
    use crossterm::style::Color as C;
    Some(match c {
        Color::Rgb(r, g, b) => C::Rgb { r, g, b },
        Color::Indexed(i) => C::AnsiValue(i),
        _ => return None,
    })
}

pub fn to_plain(lines: &[Line]) -> String {
    let mut out = String::new();
    for l in lines {
        out.push_str(line_text(l).trim_end());
        out.push('\n');
    }
    out
}

pub fn page(p: &Page, width: usize, theme: &Theme) -> Doc {
    let mut r = Renderer {
        out: Vec::new(),
        anchors: Vec::new(),
        width: width.max(40),
        tight: false,
        theme,
    };
    let (intro, examples) = examples(p);

    let usage = usage(p);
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

type Spans = Vec<Span<'static>>;

const SPACES: &str = match std::str::from_utf8(&[b' '; 256]) {
    Ok(s) => s,
    Err(_) => panic!(),
};

// borrows its spaces, so the padding all over a page costs nothing
fn pad(n: usize) -> Span<'static> {
    match SPACES.get(..n) {
        Some(s) => Span::raw(s),
        None => Span::raw(" ".repeat(n)),
    }
}

pub(crate) fn width_of(spans: &[Span]) -> usize {
    spans.iter().map(Span::width).sum()
}

// columns `s` takes on screen
fn str_width(s: &str) -> usize {
    Span::raw(s).width()
}

fn char_width(c: char) -> usize {
    str_width(c.encode_utf8(&mut [0; 4]))
}

/// a line's text without its styles
pub fn line_text(l: &Line) -> String {
    l.spans.iter().map(|s| s.content.as_ref()).collect()
}

// the longest start of `s` that fits in `n` columns, and the columns left.
// counts columns, not chars, so wide (cjk) text gets cut short enough too
fn cut(s: &str, n: usize) -> (&str, usize) {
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
fn split_at_width(w: Spans, n: usize) -> (Spans, Spans) {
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

fn blank(l: &Line) -> bool {
    l.spans.iter().all(|s| s.content.trim().is_empty())
}

struct Renderer<'t> {
    out: Vec<Line<'static>>,
    anchors: Vec<Anchor>,
    width: usize,
    // the next block sits right under a tag, no blank line before it
    tight: bool,
    theme: &'t Theme,
}

impl Renderer<'_> {
    fn span(&self, text: impl Into<String>, paint: Paint) -> Span<'static> {
        Span::styled(text.into(), self.theme.look(paint))
    }

    // ---- words and wrapping ----

    // splits runs into words. a word can cross runs (`--color` `=` `when`), and
    // a non-breaking space stays inside its word. `None` is a `.br` line break
    fn words(&self, t: &[Run], paint: Option<Paint>) -> Vec<Option<Spans>> {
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
    fn wrap(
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
        if self.out.last().is_some_and(|l| !blank(l)) {
            self.out.push(Line::default());
        }
    }
}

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

// ---- the header ----

// the usage lines for the header. only when they're all SYNOPSIS has: a list
// or table in there would be lost, so then it stays a section of its own
fn usage(p: &Page) -> Vec<Text> {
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
    fn header(&mut self, p: &Page, synopsis: &[Text]) {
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

    // `see also gzip · zstd · cpio`: a plain list of references on one line.
    // false when the section is more than that, so it renders as usual
    fn see_also(&mut self, p: &Page, blocks: &[Block]) -> bool {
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

// ---- sections ----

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

impl Renderer<'_> {
    fn para(&mut self, t: &[Run], ind: usize) {
        self.gap();
        let lines = self.wrap(t, vec![pad(ind)], ind, self.width, None);
        self.out.extend(lines);
    }

    fn literal(&mut self, lines: &[Text], ind: usize) {
        self.gap();
        for l in lines {
            let mut out = vec![pad(ind)];
            let mut col = 0;
            for r in l {
                out.push(self.span(code_text(&r.text, &mut col), Paint::Code));
            }
            self.out.push(Line::from(out));
        }
    }

    fn blocks(&mut self, blocks: &[Block], ind: usize) {
        for b in blocks {
            self.block(b, ind);
        }
    }

    fn block(&mut self, b: &Block, ind: usize) {
        match b {
            Block::Para(t) => self.para(t, ind),
            Block::Literal(lines) => self.literal(lines, ind + 2),
            Block::Indented(bs) => self.blocks(bs, ind + BODY),
            Block::Heading(t) => {
                self.gap();
                let lines = self.wrap(t, vec![pad(ind)], ind, self.width, Some(Paint::Heading));
                self.out.extend(lines);
            }
            Block::List(l) => self.list(l, ind),
            Block::Table(rows) => self.table(rows, ind),
        }
    }

    fn list(&mut self, l: &List, ind: usize) {
        if l.kind == ListKind::Tag {
            let groups = mode_groups(&l.items);
            if groups.len() > 1 {
                for (label, items) in groups {
                    self.gap();
                    let heading = Line::from(vec![pad(ind), self.span(label, Paint::Heading)]);
                    self.out.push(heading);
                    for item in &items {
                        self.tag_item(item, ind + 2);
                    }
                }
            } else {
                for item in &l.items {
                    self.tag_item(item, ind);
                }
            }
            return;
        }

        // bullets, numbers: marker, then the body beside it
        let mw = l
            .items
            .iter()
            .map(|i| str_width(&plain(&i.tag)))
            .max()
            .unwrap_or(0);
        let mw = if mw == 0 { 0 } else { mw + 1 };
        let loose = l.items.iter().any(|i| i.body.len() > 1);
        for (n, item) in l.items.iter().enumerate() {
            if n == 0 || loose {
                self.gap();
            }
            let marker = plain(&item.tag);
            let mut body = &item.body[..];
            match body.first() {
                Some(Block::Para(t)) => {
                    let first = vec![pad(ind), self.span(format!("{marker:<mw$}"), Paint::Muted)];
                    let lines = self.wrap(t, first, ind + mw, self.width, None);
                    self.out.extend(lines);
                    body = &body[1..];
                }
                _ if mw > 0 => {
                    let l = Line::from(vec![pad(ind), self.span(marker, Paint::Muted)]);
                    self.out.push(l);
                }
                _ => {}
            }
            self.blocks(body, ind + mw);
        }
    }

    // the tag on its own line, the body indented under it
    fn tag_item(&mut self, item: &Item, ind: usize) {
        self.gap();
        let lines = self.wrap(&item.tag, vec![pad(ind)], ind + BODY, self.width, None);
        self.out.extend(lines);
        self.tight = true;
        self.blocks(&item.body, ind + BODY);
        self.tight = false;
    }

    fn table(&mut self, rows: &[Vec<Text>], ind: usize) {
        self.gap();
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        // a row's last cell runs on over the columns it doesn't fill, so it
        // doesn't make its column wider (ps has one row with spaces, not a tab)
        let mut widths = vec![0; cols];
        for r in rows {
            for (i, c) in r.iter().enumerate().take(r.len().saturating_sub(1)) {
                widths[i] = widths[i].max(str_width(&plain(c)));
            }
        }
        let fixed: usize = widths
            .iter()
            .take(cols.saturating_sub(1))
            .map(|w| w + 2)
            .sum();
        // too wide to line up: one wrapped line per row instead
        let aligned = cols > 1 && ind + fixed < self.width * 2 / 3;
        for r in rows {
            if !aligned {
                let mut joined = Text::new();
                for (i, c) in r.iter().enumerate() {
                    if i > 0 {
                        joined.push(Run::plain("  "));
                    }
                    joined.extend(c.iter().cloned());
                }
                let lines = self.wrap(&joined, vec![pad(ind)], ind + BODY, self.width, None);
                self.out.extend(lines);
                continue;
            }
            let mut first = vec![pad(ind)];
            let last = r.len().saturating_sub(1);
            for (i, c) in r.iter().enumerate().take(last) {
                first.extend(
                    c.iter()
                        .map(|run| self.span(run.text.clone(), Paint::Text(run.style))),
                );
                first.push(pad(widths[i] - str_width(&plain(c)) + 2));
            }
            let tail = r.last().map_or(&[][..], Vec::as_slice);
            let hang = ind + widths[..last].iter().map(|w| w + 2).sum::<usize>();
            let lines = self.wrap(tail, first, hang, self.width, None);
            self.out.extend(lines);
        }
    }
}

// ---- modes: tar's "(c mode only)" ----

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
fn mode_groups(items: &[Item]) -> Vec<(String, Vec<Item>)> {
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

// ---- common examples, from EXAMPLES ----

struct Example {
    desc: Option<Text>,
    cmd: Vec<Text>,
    notes: Vec<Block>,
}

// pairs "what it does" with "the command". tar and ls write a sentence then a
// literal; find writes a tag list of command -> explanation
fn examples(p: &Page) -> (Vec<Block>, Vec<Example>) {
    let Some(s) = p.section("EXAMPLES") else {
        return (Vec::new(), Vec::new());
    };
    let blocks = unwrap_indents(&s.blocks);
    if code_first(&blocks) {
        return (Vec::new(), code_then_text(&blocks));
    }
    let (mut intro, mut out): (Vec<Block>, Vec<Example>) = (Vec::new(), Vec::new());
    let mut it = blocks.iter().peekable();
    while let Some(b) = it.next() {
        match b {
            Block::Para(t) if matches!(it.peek(), Some(Block::Literal(_))) => {
                let Some(Block::Literal(cmd)) = it.next() else {
                    unreachable!()
                };
                // "or more traditionally" + a command: another way to do the last one
                let lower = plain(t).starts_with(|c: char| c.is_lowercase());
                if lower && let Some(last) = out.last_mut() {
                    last.notes.push(b.clone());
                    last.notes.push(Block::Literal(cmd.clone()));
                    continue;
                }
                out.push(Example {
                    desc: Some(t.clone()),
                    cmd: cmd.clone(),
                    notes: Vec::new(),
                });
            }
            Block::Literal(cmd) => out.push(Example {
                desc: None,
                cmd: cmd.clone(),
                notes: Vec::new(),
            }),
            Block::List(l) if l.kind == ListKind::Tag => {
                for i in &l.items {
                    let (desc, notes) = match i.body.split_first() {
                        Some((Block::Para(t), rest)) => (Some(t.clone()), rest.to_vec()),
                        _ => (None, i.body.clone()),
                    };
                    out.push(Example {
                        desc,
                        cmd: vec![i.tag.clone()],
                        notes,
                    });
                }
            }
            // `- find a word:` + its command in each item (grep, many bsd pages)
            Block::List(l) if l.items.iter().all(|i| list_example(i).is_some()) => {
                out.extend(l.items.iter().filter_map(list_example));
            }
            other => match out.last_mut() {
                Some(e) => e.notes.push(other.clone()),
                None => intro.push(other.clone()),
            },
        }
    }
    (intro, out)
}

// an untagged `.IP` on its own only indents: take what's inside. kmutil puts
// its commands in one, awk its descriptions
fn unwrap_indents(blocks: &[Block]) -> Vec<Block> {
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::List(l) if l.kind == ListKind::Plain && l.items.len() == 1 => {
                match &l.items[0] {
                    i if i.tag.is_empty() => out.extend(i.body.iter().cloned()),
                    _ => out.push(b.clone()),
                }
            }
            _ => out.push(b.clone()),
        }
    }
    out
}

// awk writes each command first and says what it does after. text that points
// ahead (`... like this:`, `the following example`) means the usual order, and
// text starting lowercase (`are all equivalent.`) goes on from the command
fn code_first(blocks: &[Block]) -> bool {
    let ahead = |t: &Text| {
        let s = plain(t);
        s.trim_end().ends_with(':') || s.to_lowercase().contains("the following")
    };
    matches!(blocks, [Block::Literal(_), Block::Para(t), ..] if starts_upper(t))
        && !blocks
            .iter()
            .any(|b| matches!(b, Block::Para(t) if ahead(t)))
}

// `"JSON Lint" - ...` counts: quotes and brackets in front don't
fn starts_upper(t: &[Run]) -> bool {
    plain(t)
        .chars()
        .find(|c| c.is_alphanumeric())
        .is_some_and(char::is_uppercase)
}

// each command, with the first paragraph after it as its description and the
// rest as notes
fn code_then_text(blocks: &[Block]) -> Vec<Example> {
    let mut out: Vec<Example> = Vec::new();
    for b in blocks {
        match (b, out.last_mut()) {
            (Block::Literal(cmd), _) => out.push(Example {
                desc: None,
                cmd: cmd.clone(),
                notes: Vec::new(),
            }),
            (Block::Para(t), Some(e))
                if e.desc.is_none() && e.notes.is_empty() && starts_upper(t) =>
            {
                e.desc = Some(t.clone());
            }
            (other, Some(e)) => e.notes.push(other.clone()),
            (_, None) => {}
        }
    }
    out
}

// a bullet, dash or numbered item that's a description and a command
fn list_example(i: &Item) -> Option<Example> {
    match &i.body[..] {
        [Block::Para(t), Block::Literal(cmd), rest @ ..] => Some(Example {
            desc: Some(t.clone()),
            cmd: cmd.clone(),
            notes: rest.to_vec(),
        }),
        [Block::Literal(cmd), rest @ ..] => Some(Example {
            desc: None,
            cmd: cmd.clone(),
            notes: rest.to_vec(),
        }),
        _ => None,
    }
}

impl Renderer<'_> {
    fn common(&mut self, intro: &[Block], examples: &[Example]) {
        let n = examples.len();
        self.section(
            "Common",
            &format!("{n} example{}", if n == 1 { "" } else { "s" }),
            0,
        );
        self.blocks(intro, IND);

        let nw = n.to_string().len();
        let at = 2 + nw + 2;
        for (i, e) in examples.iter().enumerate() {
            self.gap();
            let number = vec![
                pad(2),
                self.span(format!("{:>nw$}", i + 1), Paint::Number),
                pad(2),
            ];
            let mut cmd_first = Some(number.clone());
            if let Some(d) = &e.desc {
                let lines = self.wrap(&trim_colon(d), number, at, self.width, None);
                self.out.extend(lines);
                cmd_first = None;
            }
            // a lone `$ cmd` loses its prompt
            let single = e.cmd.len() == 1;
            for l in &e.cmd {
                let text = plain(l);
                let text = if single {
                    text.strip_prefix("$ ").unwrap_or(&text).to_string()
                } else {
                    text
                };
                let mut line = cmd_first.take().unwrap_or_else(|| vec![pad(at)]);
                line.push(self.span(code_text(&text, &mut 0), Paint::Code));
                self.out.push(Line::from(line));
            }
            self.blocks(&e.notes, at);
        }
    }
}

// code as it shows: nbsp is a space, and tabs go to the next stop (every 8
// columns from the start of the line, as nroff has them). terminals and the
// pager don't draw tabs themselves. `col` carries on across a line's runs
fn code_text(s: &str, col: &mut usize) -> String {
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

// "in long format:" -> "in long format"
fn trim_colon(t: &[Run]) -> Text {
    let mut t = t.to_vec();
    if let Some(last) = t.last_mut() {
        last.text = last.text.trim_end().trim_end_matches(':').to_string();
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Text {
        vec![Run::plain(s)]
    }

    fn strs(lines: &[Line]) -> Vec<String> {
        to_plain(lines).lines().map(String::from).collect()
    }

    fn renderer(theme: &Theme, width: usize) -> Renderer<'_> {
        Renderer {
            out: Vec::new(),
            anchors: Vec::new(),
            width,
            tight: false,
            theme,
        }
    }

    #[test]
    fn wide_chars_in_one_free_column_dont_hang() {
        let t = Theme::default();
        let l = renderer(&t, 40).wrap(&text(&"漢".repeat(30)), vec![], 39, 40, None);
        // 20 fill the first line, then one per line at the indent
        assert_eq!(l.len(), 11, "{:?}", strs(&l));
        assert!(strs(&l)[1..].iter().all(|s| s.trim() == "漢"));
    }

    #[test]
    fn wraps_at_words_with_hanging_indent() {
        let t = Theme::default();
        let l = renderer(&t, 80).wrap(&text("aaa bbb ccc ddd"), vec![pad(2)], 4, 11, None);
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
        let l = renderer(&th, 80).wrap(&t, vec![], 0, 14, None);
        assert_eq!(strs(&l), ["--color=when", "x y"]);
    }

    #[test]
    fn words_longer_than_a_line_split() {
        let th = Theme::default();
        let l = renderer(&th, 80).wrap(&text("ab /very/long/path"), vec![pad(2)], 2, 10, None);
        assert_eq!(strs(&l), ["  ab", "  /very/lo", "  ng/path"]);
    }

    #[test]
    fn hard_breaks() {
        let th = Theme::default();
        let l = renderer(&th, 80).wrap(&text("a\nb"), vec![], 0, 80, None);
        assert_eq!(strs(&l), ["a", "b"]);
    }

    #[test]
    fn wide_chars_count_double() {
        let th = Theme::default();
        // 6 + 1 + 2 fits in 10, 8 + 1 + 2 doesn't
        let l = renderer(&th, 80).wrap(&text("漢字漢 ab"), vec![], 0, 10, None);
        assert_eq!(strs(&l), ["漢字漢 ab"]);
        let l = renderer(&th, 80).wrap(&text("漢字漢字 ab"), vec![], 0, 10, None);
        assert_eq!(strs(&l), ["漢字漢字", "ab"]);
    }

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

    #[test]
    fn titles_and_rules() {
        assert_eq!(section_title("EXIT STATUS"), "Exit status");
        assert_eq!(section_title("Synopsis"), "Synopsis");
        let th = Theme::default();
        let r = renderer(&th, 30);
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
    fn a_short_rows_last_cell_runs_on() {
        let t = Theme::default();
        let mut r = renderer(&t, 60);
        let rows = vec![
            vec![text("P_LP64"), text("0x4"), text("is LP64")],
            vec![
                text("P_KDEBUG"),
                text("0x8      kdebug tracing on for this process"),
            ],
        ];
        r.table(&rows, 2);
        assert_eq!(
            strs(&r.out),
            [
                "  P_LP64    0x4  is LP64",
                "  P_KDEBUG  0x8 kdebug tracing on for this process"
            ]
        );
    }

    #[test]
    fn examples_in_a_dash_list_go_up_top() {
        let src = ".Dd 2024\n.Dt T 1\n.Os\n.Sh NAME\n.Nm t\n.Nd test\n.Sh EXAMPLES\n\
                   .Bl -dash\n.It\nFind a word:\n.Bd -literal\n$ t -w word\n.Ed\n\
                   .It\nCount it:\n.Bd -literal\n$ t -c word\n.Ed\n.El\n";
        let out = to_plain(&page(&crate::parse(src), 80, &Theme::default()).lines);
        assert!(out.contains("Common ─"), "{out}");
        assert!(
            out.contains("1  Find a word\n") && out.contains("2  Count it\n"),
            "{out}"
        );
        assert!(!out.contains("Examples ─"), "{out}");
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
    fn command_first_examples_pair_with_the_text_after() {
        // awk: command, then what it does, sometimes in an `.IP`
        let src = ".TH T 1\n.SH EXAMPLES\n.EX\nlength($0) > 72\n.EE\nPrint long lines.\n\
                   .EX\n{ print $2 }\n.EE\n.IP\nPrint the second field.\n";
        let out = to_plain(&page(&crate::parse(src), 80, &Theme::default()).lines);
        assert!(
            out.contains("1  Print long lines.\n     length($0) > 72"),
            "{out}"
        );
        assert!(
            out.contains("2  Print the second field.\n     { print $2 }"),
            "{out}"
        );
        // snmpdelta: text pointing ahead means the usual order
        let src = ".TH T 1\n.SH EXAMPLES\n.EX\n$ t a\n.EE\nThe following one is longer.\n\
                   .EX\n$ t a b\n.EE\n";
        let out = to_plain(&page(&crate::parse(src), 80, &Theme::default()).lines);
        assert!(
            out.contains("2  The following one is longer.\n     t a b"),
            "{out}"
        );
        // ldapcompare: text going on from the command stays with it
        let src = ".TH T 1\n.SH EXAMPLES\n.EX\n$ t a\n$ t b\n.EE\nare the same.\n";
        let out = to_plain(&page(&crate::parse(src), 80, &Theme::default()).lines);
        assert!(
            out.contains("1  $ t a\n     $ t b\n\n     are the same."),
            "{out}"
        );
        // kmutil: the description first, the command alone in an `.IP`
        let src = ".TH T 1\n.SH EXAMPLES\nLoad a kext:\n.IP\n.EX\n$ t load x\n.EE\n";
        let out = to_plain(&page(&crate::parse(src), 80, &Theme::default()).lines);
        assert!(out.contains("1  Load a kext\n     t load x"), "{out}");
    }

    #[test]
    fn code_tabs_become_spaces_at_stops() {
        let mut col = 0;
        assert_eq!(code_text("BEGIN\t{", &mut col), "BEGIN   {");
        assert_eq!(col, 9);
        // the stop counts from the line start, across runs
        assert_eq!(code_text("\tx", &mut col), "       x");
        assert_eq!(code_text("\u{a0}a", &mut 0), " a");
    }

    #[test]
    fn header_is_b3() {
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
        let mut r = renderer(&th, 60);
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
        let mut r = renderer(&th, 40);
        r.header(&p, &[]);
        let want = format!(
            "  ╭────────╮\n  │        │   tool · does things\n  │  tool  │   {} · section 1\n  │        │   also tl, t2, toolctl,\n  ╰────────╯        toolbox\n",
            os_name()
        );
        assert_eq!(to_plain(&r.out), want);
    }

    #[test]
    fn see_also_is_one_line() {
        let p = Page {
            section: "1".into(),
            ..Page::default()
        };
        let th = Theme::default();
        let mut r = renderer(&th, 60);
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
        let mut r = renderer(&th, 60);
        assert!(!r.see_also(&p, &[Block::Literal(vec![])]));
        // and so does a sentence, even one with commas in it
        let prose = Block::Para(text("For details, see the handbook, or ask on the list."));
        assert!(!r.see_also(&p, &[prose]));
        let titles = Block::Para(text("The Handbook, The FAQ"));
        assert!(!r.see_also(&p, &[titles]));
        // references with only spaces between, and a trailing `and`
        let mut r = renderer(&th, 60);
        let refs = Block::Para(text("launchd(8) launchd.conf(5), cpio, and tar(5)."));
        assert!(r.see_also(&p, &[refs]));
        assert_eq!(
            strs(&r.out),
            ["  see also launchd(8) · launchd.conf(5) · cpio · tar(5)"]
        );
    }
}
