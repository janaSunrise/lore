//! turns a page into lines: the header, the common examples, then every
//! section. a theme says what each kind of text looks like.

use std::collections::HashMap;
use std::fmt::Write;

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
    use crossterm::style::{Attribute, ContentStyle, StyledContent};
    let mut out = String::new();
    for l in lines {
        // trailing padding draws nothing, so it goes
        let end = l
            .spans
            .iter()
            .rposition(|s| !s.content.trim().is_empty() || s.style.bg.is_some());
        for s in &l.spans[..end.map_or(0, |e| e + 1)] {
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
            let _ = write!(out, "{}", StyledContent::new(cs, s.content.as_ref()));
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

    r.header(p);
    if !examples.is_empty() {
        r.common(&intro, &examples);
    }
    let has_synopsis = !p.synopsis().is_empty();
    for s in &p.sections {
        let is = |t: &str| s.title.eq_ignore_ascii_case(t);
        if (is("SYNOPSIS") && has_synopsis) || (is("EXAMPLES") && !examples.is_empty()) {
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
                let (head, tail) = split_at_width(w, width - len);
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

// ---- the header ----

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
    fn header(&mut self, p: &Page) {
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

        // the text beside the box starts on the name's row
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

        for i in 0..boxed.len().max(text.len() + 2) {
            let mut l = vec![pad(EDGE)];
            match boxed.get(i) {
                Some(b) => l.extend(b.iter().cloned()),
                None => l.push(pad(k + 6)),
            }
            if let Some(t) = i.checked_sub(2).and_then(|i| text.get(i)) {
                l.push(pad(3));
                l.extend(t.spans.iter().cloned());
            }
            self.out.push(Line::from(l));
        }

        let synopsis = p.synopsis();
        if synopsis.is_empty() {
            return;
        }
        self.out.push(Line::default());
        let at = EDGE + "usage ".len();
        for (i, line) in synopsis.iter().enumerate() {
            // literal usage lines keep their own indent; wrapped bits hang under it
            let plain_line = plain(line);
            let lead = plain_line.len() - plain_line.trim_start().len();
            let first_word = plain_line
                .split_whitespace()
                .next()
                .map_or(0, str_width);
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
            for item in plain(t).split(',') {
                let item = item.trim().trim_end_matches('.').trim();
                if item.is_empty() {
                    continue;
                }
                if item.chars().count() > 40 {
                    return false;
                }
                items.push(item.to_string());
            }
        }
        if items.is_empty() {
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
            out.extend(
                l.iter()
                    .map(|r| self.span(r.text.replace('\u{a0}', " "), Paint::Code)),
            );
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
        let mut widths = vec![0; cols];
        for r in rows {
            for (i, c) in r.iter().enumerate() {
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
            let lines = self.wrap(tail, first, ind + fixed, self.width, None);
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
    let (mut intro, mut out): (Vec<Block>, Vec<Example>) = (Vec::new(), Vec::new());
    let mut it = s.blocks.iter().peekable();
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
            other => match out.last_mut() {
                Some(e) => e.notes.push(other.clone()),
                None => intro.push(other.clone()),
            },
        }
    }
    (intro, out)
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
                line.push(self.span(text.replace('\u{a0}', " "), Paint::Code));
                self.out.push(Line::from(line));
            }
            self.blocks(&e.notes, at);
        }
    }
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
        r.header(&p);
        let s = to_plain(&r.out);
        let want = format!(
            "  ╭────────╮\n  │        │\n  │  tool  │   tool · a fairly long summary that has to\n  │        │   wrap, 漢字 included, because it keeps going\n  ╰────────╯   on\n               {} · section 1\n\n  usage tool [-a] file\n        tool -b\n",
            os_name()
        );
        assert_eq!(s, want);
        assert!(r.out.iter().all(|l| l.width() <= 60));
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
    }
}
