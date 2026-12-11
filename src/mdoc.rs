//! mdoc parser: the bsd macro set (`.Sh`, `.Bl`/`.It`, `.Fl`, `.Ar`, ...).
//! takes the roff reader's lines, gives back a [`Page`].
//!
//! mdoc says what each word is (a flag, an arg, a path), so styles here are
//! semantic, not just bold/italic.

use crate::page::{
    Block, Item, List, ListKind, Page, Run, Section, Style, Text, TextBuf, append_words,
    capitalize, is_dash, plain, runs, split_name_line,
};
use crate::roff::{self, Fonts, Line};

/// true if the page is mdoc rather than man(7): it has `.Dd`/`.Dt` before any `.TH`
pub fn detect(lines: &[Line]) -> bool {
    for l in lines {
        if let Line::Request { name, .. } = l {
            match name.as_str() {
                "Dd" | "Dt" | "Sh" => return true,
                "TH" | "SH" => return false,
                _ => {}
            }
        }
    }
    false
}

pub fn parse(lines: &[Line]) -> Page {
    let mut p = Parser::default();
    for l in lines {
        match l {
            Line::Text(t) => p.text_line(t),
            Line::Request { name, args } => p.macro_line(name, args),
        }
    }
    p.finish()
}

// macros that can show up mid-line, after other macros
const CALLABLE: &[&str] = &[
    "Ac", "Ad", "An", "Ao", "Ap", "Aq", "Ar", "At", "Bc", "Bo", "Bq", "Brc", "Bro", "Brq", "Bsx",
    "Bx", "Cd", "Cm", "Dc", "Do", "Dq", "Dv", "Dx", "Ec", "Em", "En", "Eo", "Er", "Ev", "Fa", "Fc",
    "Fl", "Fn", "Fr", "Ft", "Fx", "Hf", "Ic", "Li", "Lk", "Ms", "Mt", "Nm", "No", "Ns", "Nx", "Oc",
    "Oo", "Op", "Ox", "Pa", "Pc", "Pf", "Po", "Pq", "Qc", "Ql", "Qo", "Qq", "Sc", "So", "Sq", "Sx",
    "St", "Sy", "Ta", "Tn", "Ux", "Va", "Vt", "Xc", "Xo", "Xr",
];

// not callable mid-line, but a line starting with one is inline text all the same
const LINE_ONLY: &[&str] = &["Fd", "Fo", "In"];

fn callable(tok: &str) -> bool {
    CALLABLE.contains(&tok)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Delim {
    Open,
    Close,
    Middle,
}

// only a bare one-char token counts; `\&.` is just text
fn delim(tok: &str) -> Option<Delim> {
    match tok {
        "(" | "[" => Some(Delim::Open),
        "." | "," | ":" | ";" | ")" | "]" | "?" | "!" => Some(Delim::Close),
        "|" => Some(Delim::Middle),
        _ => None,
    }
}

// `.Op` and friends: one-line enclosures
fn enclosure(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "Op" | "Bq" => ("[", "]"),
        "Aq" => ("⟨", "⟩"),
        "Brq" => ("{", "}"),
        "Dq" => ("“", "”"),
        "Pq" => ("(", ")"),
        "Qq" => ("\"", "\""),
        "Sq" | "Ql" => ("‘", "’"),
        _ => return None,
    })
}

// `.Oo` ... `.Oc` and friends: open here, close on another line
fn open_close(name: &str) -> Option<(&'static str, bool)> {
    Some(match name {
        "Oo" | "Bo" => ("[", true),
        "Oc" | "Bc" => ("]", false),
        "Ao" => ("⟨", true),
        "Ac" => ("⟩", false),
        "Bro" => ("{", true),
        "Brc" => ("}", false),
        "Do" => ("“", true),
        "Dc" => ("”", false),
        "Po" => ("(", true),
        "Pc" => (")", false),
        "Qo" => ("\"", true),
        "Qc" => ("\"", false),
        "So" => ("‘", true),
        "Sc" => ("’", false),
        _ => return None,
    })
}

fn word_style(name: &str) -> Style {
    match name {
        "Nm" | "Cm" | "Ic" => Style::Cmd,
        "Fl" => Style::Flag,
        "Ar" | "Fa" | "Va" => Style::Arg,
        "Pa" => Style::Path,
        "Ev" => Style::Env,
        "Li" | "Ql" | "Dv" | "Er" | "Ad" | "Cd" | "Fd" | "In" | "Ms" => Style::Literal,
        "Em" => Style::Emphasis,
        "Sy" => Style::Strong,
        "Xr" | "Sx" => Style::Ref,
        "Lk" | "Mt" => Style::Link,
        "Fn" | "Fo" => Style::Func,
        "Ft" | "Vt" => Style::Type,
        _ => Style::Plain,
    }
}

enum Frame {
    List {
        kind: ListKind,
        items: Vec<Item>,
        rows: Option<Vec<Vec<Text>>>,
    },
    Display {
        literal: bool,
        lines: Vec<Text>,
        blocks: Vec<Block>,
    },
}

#[derive(Default)]
struct Parser {
    page: Page,
    stack: Vec<Frame>,
    para: TextBuf,
    // the tag of an `.It ... Xo` item, built over several lines until `.Xc`
    head: Option<TextBuf>,
    xo_open: bool,
    fonts: Fonts,
    no_spacing: bool,        // `.Sm off`
    in_fo: Option<bool>,     // inside `.Fo`; true until the first `.Fa`
    refs: Option<Vec<Text>>, // `.Rs` ... `.Re`
    dt_title: String,
    nd_seen: bool, // `.Nd` came, maybe with its text on the next lines
    // `.Nm create compiled layered image stack`: a sentence where names go
    nm_phrase: Option<String>,
    // the last word of a many-word name, right after a bare `.Nm` line
    nm_tail: Option<String>,
}

impl Parser {
    // the first name in NAME, else the title from `.Dt`
    fn page_name(&self) -> String {
        self.page
            .names
            .first()
            .cloned()
            .unwrap_or_else(|| self.dt_title.clone())
    }

    fn name_args(&mut self, args: &[String]) {
        let words: Vec<String> = args
            .iter()
            .filter(|a| delim(a).is_none())
            .map(|a| roff::plain(a).trim_end_matches(',').to_string())
            .filter(|w| !w.is_empty())
            .collect();
        // lines left over from apple's page template, in 25 pages
        if words
            .first()
            .is_some_and(|w| w == "Other_name_for_same_program()")
            || words.join(" ") == "Yet another name for the same program."
        {
            return;
        }
        // `.Nm ManagedClient -- what it does`: the description came along
        if let Some(i) = words.iter().position(|w| is_dash(w)) {
            self.page.names.extend(words[..i].iter().cloned());
            if self.page.description.is_empty() {
                self.page.description = words[i + 1..].join(" ");
            }
            return;
        }
        let commas = args.iter().any(|a| a.contains(','));
        match words.len() {
            3.. if !commas && !self.page.names.is_empty() => {
                self.nm_phrase.get_or_insert(words.join(" "));
            }
            // `.Nm cryptexctl dump-trust-cache`, `.Nm CDM/NLX Daemon`: no commas, one name
            2.. if !commas => self.page.names.push(words.join(" ")),
            _ => self.page.names.extend(words),
        }
    }

    // NAME sections that don't follow the rules: `.Nd` with its text on the
    // next lines, a `- what it does` line in place of `.Nd`, or a whole
    // description in there (taskgated's `..Sh DESCRIPTION` typo)
    fn fix_name(&mut self) {
        let Some(at) = self.page.sections.iter().position(|s| s.title == "NAME") else {
            return;
        };
        let mut rest = std::mem::take(&mut self.page.sections[at].blocks);
        if let Some(Block::Para(t)) = rest.first() {
            let text = plain(t);
            let desc = &mut self.page.description;
            let took = if !desc.is_empty() {
                // `.Nd apply a patch built with` + `.Xr bsdiff 1`: `.Nd` runs on
                let on = self.nd_seen && one_sentence(&text);
                if on {
                    append_words(desc, &text);
                }
                on
            } else if let Some((names, d)) = split_name_line(&text) {
                *desc = d;
                for n in names {
                    if !self.page.names.contains(&n) {
                        self.page.names.push(n);
                    }
                }
                true
            } else if self.nd_seen {
                *desc = text.trim().to_string();
                true
            } else {
                false
            };
            if took {
                rest.remove(0);
            }
        }
        if self.page.description.is_empty()
            && let Some(p) = self.nm_phrase.take()
        {
            self.page.description = p;
        }
        if rest.is_empty() {
            return;
        }
        match self
            .page
            .sections
            .iter()
            .position(|s| s.title == "DESCRIPTION")
        {
            Some(d) => {
                self.page.sections[d].blocks.splice(0..0, rest);
            }
            None => {
                let s = &mut self.page.sections[at];
                s.title = "DESCRIPTION".into();
                s.blocks = rest;
            }
        }
    }

    fn finish(mut self) -> Page {
        self.close_section();
        self.fix_name();
        self.page.name = self.page_name();
        let p = &mut self.page;
        p.sections.retain(|s| s.title != "NAME");
        if p.manual.is_none() {
            p.manual = manual_for(&p.section).map(String::from);
        }
        self.page
    }

    fn section_title(&self) -> &str {
        self.page.sections.last().map_or("", |s| s.title.as_str())
    }

    fn literal_display(&mut self) -> Option<&mut Vec<Text>> {
        match self.stack.last_mut() {
            Some(Frame::Display {
                literal: true,
                lines,
                ..
            }) => Some(lines),
            _ => None,
        }
    }

    // where finished blocks go: the open item, the open display, or the section
    fn target(&mut self) -> &mut Vec<Block> {
        let idx = self.stack.iter().rposition(|f| match f {
            Frame::List { items, rows, .. } => rows.is_none() && !items.is_empty(),
            Frame::Display { .. } => true,
        });
        match idx.map(|i| &mut self.stack[i]) {
            Some(Frame::List { items, .. }) => &mut items.last_mut().expect("checked").body,
            Some(Frame::Display { blocks, .. }) => blocks,
            None => {
                if self.page.sections.is_empty() {
                    self.page.sections.push(Section::default());
                }
                &mut self.page.sections.last_mut().expect("just pushed").blocks
            }
        }
    }

    fn flush_para(&mut self) {
        if !self.para.is_empty() {
            let t = self.para.take();
            self.target().push(Block::Para(t));
        }
        self.para = TextBuf::with_spacing(!self.no_spacing);
    }

    fn end_head(&mut self) {
        let Some(mut head) = self.head.take() else {
            return;
        };
        self.xo_open = false;
        if let Some(Frame::List { items, .. }) = self.stack.last_mut()
            && let Some(item) = items.last_mut()
        {
            item.tag = head.take();
        }
    }

    fn pop_frame(&mut self) {
        self.flush_para();
        self.end_head();
        let Some(frame) = self.stack.pop() else {
            return;
        };
        let block = match frame {
            Frame::List {
                rows: Some(rows), ..
            } => Block::Table(rows),
            Frame::List { kind, items, .. } => Block::List(List { kind, items }),
            Frame::Display {
                literal: true,
                lines,
                ..
            } => Block::Literal(lines),
            Frame::Display { blocks, .. } => Block::Indented(blocks),
        };
        self.target().push(block);
    }

    fn close_section(&mut self) {
        self.flush_para();
        while !self.stack.is_empty() {
            self.pop_frame();
        }
    }

    fn sink(&mut self) -> &mut TextBuf {
        match &mut self.head {
            Some(h) => h,
            None => &mut self.para,
        }
    }

    fn text_line(&mut self, t: &str) {
        // `.Nm` (`cryptexctl detach`) then `detach` again: say it once
        let t = match self.nm_tail.take() {
            Some(tail) => match t.strip_prefix(tail.as_str()) {
                Some("") => return,
                Some(r) if r.starts_with(' ') => r.trim_start(),
                _ => t,
            },
            None => t,
        };
        let (t, joined) = runs(t, &mut self.fonts);
        if let Some(lines) = self.literal_display() {
            lines.push(t);
            return;
        }
        self.sink().append_runs(t, joined);
    }

    fn macro_line(&mut self, name: &str, args: &[String]) {
        self.nm_tail = None;
        let words = || {
            args.iter()
                .map(|a| roff::plain(a))
                .collect::<Vec<_>>()
                .join(" ")
        };
        match name {
            "Dd" => {
                let d = words();
                let d = d
                    .trim_start_matches("$Mdocdate:")
                    .trim_end_matches('$')
                    .trim();
                self.page.date = (!d.is_empty()).then(|| d.to_string());
            }
            "Dt" => {
                // `.Dt TAR 1`. the real name comes from `.Nm` in NAME; this is the fallback
                self.dt_title = args
                    .first()
                    .map(|s| roff::plain(s).to_lowercase())
                    .unwrap_or_default();
                self.page.section = args.get(1).map(|s| roff::plain(s)).unwrap_or_default();
            }
            "Os" => {
                let s = words();
                self.page.source = (!s.trim().is_empty()).then(|| s.trim().to_string());
            }
            "Sh" => {
                self.close_section();
                self.fonts.reset();
                self.page.sections.push(Section {
                    title: words(),
                    blocks: Vec::new(),
                });
            }
            "Ss" => {
                self.flush_para();
                let t = self.phrase(args);
                self.target().push(Block::Heading(t));
            }
            "Pp" | "Lp" | "sp" => {
                if let Some(lines) = self.literal_display() {
                    lines.push(Vec::new());
                } else {
                    self.flush_para();
                }
            }
            "br" => {
                if self.literal_display().is_none() {
                    self.sink().push("\n", Style::Plain);
                    self.sink().glue();
                }
            }
            "Bl" => {
                self.flush_para();
                self.end_head();
                let kind_arg = args.iter().find(|a| {
                    a.starts_with('-')
                        && a.as_str() != "-width"
                        && a.as_str() != "-offset"
                        && a.as_str() != "-compact"
                });
                let (kind, column) = match kind_arg.map(String::as_str) {
                    Some("-bullet") => (ListKind::Bullet, false),
                    Some("-dash" | "-hyphen") => (ListKind::Dash, false),
                    Some("-enum") => (ListKind::Enum, false),
                    Some("-item") => (ListKind::Plain, false),
                    Some("-column") => (ListKind::Plain, true),
                    _ => (ListKind::Tag, false), // -tag -hang -ohang -inset -diag
                };
                self.stack.push(Frame::List {
                    kind,
                    items: Vec::new(),
                    rows: column.then(Vec::new),
                });
            }
            "It" => self.item(args),
            "El" => {
                // close anything left open inside the list too
                while let Some(f) = self.stack.last() {
                    let is_list = matches!(f, Frame::List { .. });
                    self.pop_frame();
                    if is_list {
                        break;
                    }
                }
            }
            "Bd" => {
                self.flush_para();
                self.end_head();
                let literal = args.iter().any(|a| a == "-literal" || a == "-unfilled");
                self.stack.push(Frame::Display {
                    literal,
                    lines: Vec::new(),
                    blocks: Vec::new(),
                });
            }
            "Ed" => {
                if matches!(self.stack.last(), Some(Frame::Display { .. })) {
                    self.pop_frame();
                }
            }
            "D1" | "Dl" => {
                self.flush_para();
                let t = self.phrase(args);
                if let Some(lines) = self.literal_display() {
                    // inside a literal display only `.Dl` adds a line
                    if name == "Dl" {
                        lines.push(t);
                    }
                } else if name == "Dl" {
                    self.target().push(Block::Literal(vec![t]));
                } else {
                    self.target().push(Block::Indented(vec![Block::Para(t)]));
                }
            }
            "Nd" => {
                // text before `.Nd` is more name (`.Nm cryptexctl` + `generate-trust-cache`)
                if self.section_title() == "NAME" && !self.para.is_empty() {
                    let more = plain(&self.para.take());
                    match self.page.names.last_mut() {
                        Some(last) => append_words(last, &more),
                        None => self.page.names.push(more.trim().to_string()),
                    }
                }
                self.nd_seen = true;
                self.page.description = words();
            }
            "Rs" => {
                self.flush_para();
                self.refs = Some(Vec::new());
            }
            "Re" => {
                if let Some(refs) = self.refs.take() {
                    let mut b = TextBuf::default();
                    for (i, r) in refs.into_iter().enumerate() {
                        if i > 0 {
                            b.close(",", Style::Plain);
                        }
                        b.append_runs(r, false);
                    }
                    b.close(".", Style::Plain);
                    let t = b.take();
                    self.target().push(Block::Para(t));
                }
            }
            n if n.starts_with('%') => {
                let t = self.phrase(args);
                let t = match n {
                    "%T" => {
                        let mut b = TextBuf::default();
                        b.open("“", Style::Plain);
                        b.append_runs(t, false);
                        b.close("”", Style::Plain);
                        b.take()
                    }
                    "%B" | "%J" => t
                        .into_iter()
                        .map(|r| Run {
                            style: Style::Emphasis,
                            ..r
                        })
                        .collect(),
                    _ => t,
                };
                match &mut self.refs {
                    Some(refs) => refs.push(t),
                    None => self.sink().append_runs(t, false),
                }
            }
            "Ex" | "Rv" => {
                let t = self.std_text(args, name == "Ex");
                self.sink().append_runs(t, false);
            }
            "Lb" => {
                let lib = args.first().map(|a| roff::plain(a)).unwrap_or_default();
                let mut b = TextBuf::default();
                b.word(&library(&lib), Style::Plain);
                if self.section_title() == "LIBRARY" {
                    self.flush_para();
                    let t = b.take();
                    self.target().push(Block::Para(t));
                } else {
                    self.sink().append(b);
                }
            }
            "Sm" => {
                self.no_spacing = match args.first().map(String::as_str) {
                    Some("off") => true,
                    Some("on") => false,
                    _ => !self.no_spacing,
                };
                self.para.spacing = !self.no_spacing;
                self.sink().space_once = self.no_spacing;
            }
            "Xc" => {
                self.xo_open = false;
                self.end_head();
            }
            n if callable(n) || LINE_ONLY.contains(&n) => {
                if self.section_title() == "SYNOPSIS"
                    && self.head.is_none()
                    && matches!(n, "Nm" | "Fo" | "Fn" | "Ft" | "In" | "Fd" | "Cd")
                    && self.in_fo.is_none()
                {
                    self.flush_para();
                }
                // names come before `.Nd`. after it, or bare once the names are
                // known, `.Nm` is the name in text (ftmstool, taskgated)
                if n == "Nm"
                    && self.section_title() == "NAME"
                    && !self.nd_seen
                    && (!args.is_empty() || self.page.names.is_empty())
                {
                    self.name_args(args);
                    return;
                }
                let mut toks = Vec::with_capacity(args.len() + 1);
                toks.push(n.to_string());
                toks.extend(args.iter().cloned());
                let mut b = TextBuf::with_spacing(!self.no_spacing);
                // the line's own macro runs even if it isn't callable (`.Fo`)
                let next = self.call(&mut b, &toks, 1, n);
                self.tokens(&mut b, &toks[next..], Style::Plain);
                if let Some(lines) = self.literal_display() {
                    lines.push(b.take());
                } else {
                    self.sink().append(b);
                    if self.head.is_some() && !self.xo_open {
                        self.end_head();
                    }
                }
            }
            // roff requests that don't matter for us (ft, in, ne, ta, ...)
            _ => {}
        }
    }

    // a list item. the tag comes from the `.It` line (and the lines up to `.Xc` with `Xo`)
    fn item(&mut self, args: &[String]) {
        self.flush_para();
        self.end_head();
        // `.It` closes a display or list left open inside the previous item
        while matches!(self.stack.last(), Some(Frame::Display { .. })) {
            self.pop_frame();
        }
        // the reader passes tabs in `.It` lines as `"\t"` args. only `-column`
        // lists care: there they end a cell. everywhere else a tab is a space
        let column = matches!(self.stack.last(), Some(Frame::List { rows: Some(_), .. }));
        let words: Vec<String>;
        let args = if column {
            args
        } else {
            words = args.iter().filter(|a| *a != "\t").cloned().collect();
            &words
        };
        let Some(Frame::List { kind, items, rows }) = self.stack.last() else {
            // `.It` outside a list: treat the line as text
            let t = self.phrase(args);
            self.para.append_runs(t, false);
            return;
        };
        let (kind, n, column) = (*kind, items.len(), rows.is_some());

        if column {
            let mut cells = Vec::new();
            for cell in args.split(|a| a == "Ta" || a == "\t") {
                cells.push(self.phrase(cell));
            }
            if let Some(Frame::List {
                rows: Some(rows), ..
            }) = self.stack.last_mut()
            {
                rows.push(cells);
            }
            return;
        }

        let mut tag = TextBuf::with_spacing(!self.no_spacing);
        let mut body = None;
        if kind == ListKind::Tag {
            self.xo_open = false;
            self.tokens(&mut tag, args, Style::Plain);
        } else {
            let marker = match kind {
                ListKind::Bullet => "•".to_string(),
                ListKind::Dash => "-".to_string(),
                ListKind::Enum => format!("{}.", n + 1),
                _ => String::new(),
            };
            tag.word(&marker, Style::Plain);
            if !args.is_empty() {
                body = Some(self.phrase(args));
            }
        }

        let open_head = kind == ListKind::Tag && self.xo_open;
        let tag_text = if open_head { Vec::new() } else { tag.take() };
        if let Some(Frame::List { items, .. }) = self.stack.last_mut() {
            items.push(Item {
                tag: tag_text,
                body: Vec::new(),
            });
        }
        if open_head {
            self.head = Some(tag);
        }
        if let Some(b) = body {
            self.para.append_runs(b, false);
        }
    }

    // one macro line's worth of tokens into a fresh text
    fn phrase(&mut self, toks: &[String]) -> Text {
        let mut b = TextBuf::with_spacing(!self.no_spacing);
        self.tokens(&mut b, toks, Style::Plain);
        b.take()
    }

    // walks tokens: macros call, everything else is a word in `style`
    fn tokens(&mut self, b: &mut TextBuf, toks: &[String], style: Style) {
        let mut i = 0;
        while i < toks.len() {
            let t = &toks[i];
            if callable(t) {
                i = self.call(b, toks, i + 1, t);
            } else {
                word(b, t, style);
                i += 1;
            }
        }
    }

    // index of the first token at or after `i` that's a macro
    fn words_end(toks: &[String], i: usize) -> usize {
        toks[i..]
            .iter()
            .position(|t| callable(t))
            .map_or(toks.len(), |p| i + p)
    }

    // runs macro `name` whose args start at `i`; returns the index after what it used
    fn call(&mut self, b: &mut TextBuf, toks: &[String], i: usize, name: &str) -> usize {
        let end = Self::words_end(toks, i);
        let args = &toks[i..end];
        let has_words = args.iter().any(|a| delim(a).is_none());

        if let Some((open, close)) = enclosure(name) {
            // punctuation at either end stays outside: `.Dq ( Li x ,` -> `(“x”,`
            let mut start = i;
            while start < toks.len() && delim(&toks[start]) == Some(Delim::Open) {
                word(b, &toks[start], Style::Plain);
                start += 1;
            }
            let mut stop = toks.len();
            while stop > start && delim(&toks[stop - 1]) == Some(Delim::Close) {
                stop -= 1;
            }
            b.open(open, Style::Plain);
            let inner = if name == "Ql" {
                Style::Literal
            } else {
                Style::Plain
            };
            self.tokens(b, &toks[start..stop], inner);
            b.close(close, Style::Plain);
            return stop;
        }
        if let Some((s, opening)) = open_close(name) {
            if opening {
                b.open(s, Style::Plain)
            } else {
                b.close(s, Style::Plain)
            }
            return i;
        }

        match name {
            "Fl" => {
                if !has_words {
                    b.word("-", Style::Flag);
                    // `.Fl Fl foo` -> `--foo`
                    if end < toks.len() && args.is_empty() {
                        b.glue();
                    }
                }
                for a in args {
                    if delim(a).is_some() {
                        word(b, a, Style::Plain);
                    } else {
                        b.word(&format!("-{}", roff::plain(a)), Style::Flag);
                    }
                }
                end
            }
            "Ar" | "Pa" | "Nm" if !has_words => {
                let default = match name {
                    "Ar" => "file ...".to_string(),
                    "Pa" => "~".to_string(),
                    _ => self.page_name(),
                };
                if name == "Nm" && args.is_empty() {
                    self.nm_tail = default.rsplit_once(' ').map(|(_, w)| w.to_string());
                }
                b.word(&default, word_style(name));
                for a in args {
                    word(b, a, Style::Plain);
                }
                end
            }
            "Xr" => {
                let mut j = i;
                let page = toks
                    .get(j)
                    .filter(|t| !callable(t) && delim(t).is_none())
                    .map(|t| roff::plain(t));
                if page.is_some() {
                    j += 1;
                }
                let sect = toks
                    .get(j)
                    .filter(|t| !callable(t) && delim(t).is_none())
                    .map(|t| roff::plain(t));
                if sect.is_some() {
                    j += 1;
                }
                match (page, sect) {
                    (Some(p), Some(s)) => b.word(&format!("{p}({s})"), Style::Ref),
                    (Some(p), None) => b.word(&p, Style::Ref),
                    _ => {}
                }
                j
            }
            "Ns" => {
                b.glue();
                i
            }
            "Ap" => {
                b.close("'", Style::Plain);
                b.glue();
                i
            }
            "Pf" => {
                if let Some(t) = toks.get(i).filter(|t| !callable(t)) {
                    b.word(&roff::plain(t), Style::Plain);
                    b.glue();
                    return i + 1;
                }
                i
            }
            "Sm" => {
                let (on, used) = match toks.get(i).map(String::as_str) {
                    Some("on") => (true, 1),
                    Some("off") => (false, 1),
                    _ => (self.no_spacing, 0),
                };
                self.no_spacing = !on;
                b.spacing = on;
                i + used
            }
            "Xo" => {
                self.xo_open = true;
                i
            }
            "Xc" => {
                self.xo_open = false;
                i
            }
            "Ta" => {
                b.word("\t", Style::Plain);
                i
            }
            "An" => {
                for a in args
                    .iter()
                    .filter(|a| !matches!(a.as_str(), "-split" | "-nosplit"))
                {
                    word(b, a, Style::Plain);
                }
                end
            }
            "Bx" | "Bsx" | "Fx" | "Nx" | "Ox" | "Dx" | "Ux" | "At" => {
                let vers: Vec<String> = args
                    .iter()
                    .filter(|a| delim(a).is_none())
                    .map(|a| roff::plain(a))
                    .collect();
                b.word(&os_name(name, &vers), Style::Plain);
                for a in args.iter().filter(|a| delim(a).is_some()) {
                    word(b, a, Style::Plain);
                }
                end
            }
            "St" => {
                if let Some(s) = toks.get(i).filter(|t| !callable(t)) {
                    b.word(&standard(s), Style::Plain);
                    return i + 1;
                }
                i
            }
            "Lk" => {
                let url = args.first().map(|a| roff::plain(a)).unwrap_or_default();
                let text: Vec<&String> =
                    args.iter().skip(1).filter(|a| delim(a).is_none()).collect();
                if text.is_empty() {
                    b.word(&url, Style::Link);
                } else {
                    for t in text {
                        b.word(&roff::plain(t), Style::Plain);
                    }
                    b.close(":", Style::Plain);
                    b.word(&url, Style::Link);
                }
                for a in args.iter().skip(1).filter(|a| delim(a).is_some()) {
                    word(b, a, Style::Plain);
                }
                end
            }
            "Fn" => {
                let mut it = args.iter();
                if let Some(f) = it.next() {
                    b.word(&roff::plain(f), Style::Func);
                    b.glue();
                    b.open("(", Style::Plain);
                    let mut first = true;
                    for a in it {
                        if delim(a) == Some(Delim::Close) {
                            b.close(")", Style::Plain);
                            word(b, a, Style::Plain);
                            first = true; // closed
                            continue;
                        }
                        if !first {
                            b.close(",", Style::Plain);
                        }
                        b.word(&roff::plain(a), Style::Arg);
                        first = false;
                    }
                    if !args[1..].iter().any(|a| delim(a) == Some(Delim::Close)) {
                        b.close(")", Style::Plain);
                    }
                }
                end
            }
            "Fo" => {
                if let Some(f) = args.first() {
                    b.word(&roff::plain(f), Style::Func);
                    b.glue();
                    b.open("(", Style::Plain);
                    self.in_fo = Some(true);
                }
                end
            }
            "Fa" if self.in_fo.is_some() => {
                for a in args.iter().filter(|a| delim(a).is_none()) {
                    if self.in_fo == Some(false) {
                        b.close(",", Style::Plain);
                    }
                    b.word(&roff::plain(a), Style::Arg);
                    self.in_fo = Some(false);
                }
                end
            }
            "Fc" => {
                b.close(")", Style::Plain);
                self.in_fo = None;
                for a in args {
                    word(b, a, Style::Plain);
                }
                end
            }
            "In" => {
                let file = args.first().map(|a| roff::plain(a)).unwrap_or_default();
                let s = if self.section_title() == "SYNOPSIS" {
                    format!("#include <{file}>")
                } else {
                    format!("<{file}>")
                };
                b.word(&s, Style::Literal);
                for a in args.iter().skip(1) {
                    word(b, a, Style::Plain);
                }
                end
            }
            _ => {
                let style = word_style(name);
                for a in args {
                    word(b, a, style);
                }
                end
            }
        }
    }

    // `.Ex -std` / `.Rv -std`
    fn std_text(&self, args: &[String], exit: bool) -> Text {
        let mut names: Vec<String> = args
            .iter()
            .filter(|a| a.as_str() != "-std")
            .map(|a| roff::plain(a))
            .collect();
        if names.is_empty() {
            names.push(self.page_name());
        }
        let mut b = TextBuf::default();
        b.word("The", Style::Plain);
        let n = names.len();
        for (k, name) in names.iter().enumerate() {
            if k > 0 && n > 2 {
                b.close(",", Style::Plain);
            }
            if k > 0 && k == n - 1 {
                b.word("and", Style::Plain);
            }
            if exit {
                b.word(name, Style::Cmd);
            } else {
                b.word(name, Style::Func);
                b.glue();
                b.word("()", Style::Plain);
            }
        }
        let rest = match (exit, n > 1) {
            (true, false) => "utility exits 0 on success, and >0 if an error occurs.",
            (true, true) => "utilities exit 0 on success, and >0 if an error occurs.",
            (false, false) => {
                "function returns the value 0 if successful; otherwise the value -1 is returned and the global variable errno is set to indicate the error."
            }
            (false, true) => {
                "functions return the value 0 if successful; otherwise the value -1 is returned and the global variable errno is set to indicate the error."
            }
        };
        b.word(rest, Style::Plain);
        b.take()
    }
}

// a plain word, punctuation spaced the mdoc way
fn word(b: &mut TextBuf, tok: &str, style: Style) {
    match delim(tok) {
        Some(Delim::Close) => b.close(tok, Style::Plain),
        Some(Delim::Open) => b.open(tok, Style::Plain),
        Some(Delim::Middle) => b.word(tok, Style::Plain),
        None => b.word(&roff::plain(tok), style),
    }
}

fn manual_for(section: &str) -> Option<&'static str> {
    Some(match section.chars().next()? {
        '1' => "General Commands Manual",
        '2' => "System Calls Manual",
        '3' => "Library Functions Manual",
        '4' => "Device Drivers Manual",
        '5' => "File Formats Manual",
        '6' => "Games Manual",
        '7' => "Miscellaneous Information Manual",
        '8' => "System Manager's Manual",
        '9' => "Kernel Developer's Manual",
        _ => return None,
    })
}

fn os_name(macro_name: &str, v: &[String]) -> String {
    let first = v.first().map(String::as_str).unwrap_or("");
    let base = match macro_name {
        "Bx" => {
            return match v {
                [] => "BSD".into(),
                [ver] => format!("{ver}BSD"),
                [ver, rel, ..] => format!("{ver}BSD-{}", capitalize(rel)),
            };
        }
        "At" => {
            return match first {
                "" => "AT&T UNIX".into(),
                "32v" => "Version 32V AT&T UNIX".into(),
                "III" => "AT&T System III UNIX".into(),
                "V" => "AT&T System V UNIX".into(),
                f if f.starts_with('v') => format!("Version {} AT&T UNIX", &f[1..]),
                f if f.starts_with("V.") => format!("AT&T System V Release {} UNIX", &f[2..]),
                f => format!("AT&T UNIX {f}"),
            };
        }
        "Bsx" => "BSD/OS",
        "Fx" => "FreeBSD",
        "Nx" => "NetBSD",
        "Ox" => "OpenBSD",
        "Dx" => "DragonFly",
        _ => "UNIX",
    };
    if first.is_empty() {
        base.into()
    } else {
        format!("{base} {first}")
    }
}

// `... string names to uids or gids.` but not `... service. When the kernel`
fn one_sentence(s: &str) -> bool {
    !s.trim_end().trim_end_matches('.').contains(". ")
}

fn library(name: &str) -> String {
    match name {
        "libc" => "Standard C Library (libc, -lc)".into(),
        "libm" => "Math Library (libm, -lm)".into(),
        "libpthread" => "POSIX Threads Library (libpthread, -lpthread)".into(),
        "libutil" => "System Utilities Library (libutil, -lutil)".into(),
        n => format!("library “{n}”"),
    }
}

fn standard(flag: &str) -> String {
    match flag {
        "-p1003.1" => "IEEE Std 1003.1 (“POSIX.1”)",
        "-p1003.1-88" => "IEEE Std 1003.1-1988 (“POSIX.1”)",
        "-p1003.1-90" => "IEEE Std 1003.1-1990 (“POSIX.1”)",
        "-p1003.1-96" => "ISO/IEC 9945-1:1996 (“POSIX.1”)",
        "-p1003.1-2001" => "IEEE Std 1003.1-2001 (“POSIX.1”)",
        "-p1003.1-2004" => "IEEE Std 1003.1-2004 (“POSIX.1”)",
        "-p1003.1-2008" => "IEEE Std 1003.1-2008 (“POSIX.1”)",
        "-p1003.1b-93" => "IEEE Std 1003.1b-1993 (“POSIX.1b”)",
        "-p1003.1c-95" => "IEEE Std 1003.1c-1995 (“POSIX.1c”)",
        "-p1003.1g-2000" => "IEEE Std 1003.1g-2000 (“POSIX.1g”)",
        "-p1003.2" => "IEEE Std 1003.2 (“POSIX.2”)",
        "-p1003.2-92" => "IEEE Std 1003.2-1992 (“POSIX.2”)",
        "-p1003.2a-92" => "IEEE Std 1003.2a-1992 (“POSIX.2”)",
        "-ansiC" | "-ansiC-89" => "ANSI X3.159-1989 (“ANSI C89”)",
        "-isoC" | "-isoC-90" => "ISO/IEC 9899:1990 (“ISO C90”)",
        "-isoC-99" => "ISO/IEC 9899:1999 (“ISO C99”)",
        "-isoC-2011" => "ISO/IEC 9899:2011 (“ISO C11”)",
        "-xpg3" => "X/Open Portability Guide Issue 3 (“XPG3”)",
        "-xpg4" => "X/Open Portability Guide Issue 4 (“XPG4”)",
        "-xpg4.2" => "X/Open Portability Guide Issue 4, Version 2 (“XPG4.2”)",
        "-susv1" => "Version 1 of the Single UNIX Specification (“SUSv1”)",
        "-susv2" => "Version 2 of the Single UNIX Specification (“SUSv2”)",
        "-susv3" => "Version 3 of the Single UNIX Specification (“SUSv3”)",
        "-susv4" => "Version 4 of the Single UNIX Specification (“SUSv4”)",
        "-svid4" => "System V Interface Definition, Fourth Edition (“SVID4”)",
        "-ieee754" => "IEEE Std 754-1985",
        "-iso8802-3" => "ISO 8802-3: 1989",
        "-ieee1275-94" => "IEEE Std 1275-1994 (“Open Firmware”)",
        other => return roff::plain(other),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    // a page with the usual preamble, then `body` in a section called S
    fn doc(body: &str) -> Page {
        let src = format!(
            ".Dd May 1, 2024\n.Dt TOOL 1\n.Os\n.Sh NAME\n.Nm tool\n.Nd does things\n.Sh S\n{body}"
        );
        parse(&roff::read(&src))
    }

    fn blocks(body: &str) -> Vec<Block> {
        doc(body).sections.pop().unwrap().blocks
    }

    fn para(body: &str) -> String {
        match &blocks(body)[..] {
            [Block::Para(t)] => plain(t),
            other => panic!("expected one paragraph, got {other:?}"),
        }
    }

    // a page whose NAME section is `name`, then a DESCRIPTION
    fn named(name: &str) -> Page {
        let src = format!(".Dd 2024\n.Dt TOOL 1\n.Os\n.Sh NAME\n{name}.Sh DESCRIPTION\nbody\n");
        parse(&roff::read(&src))
    }

    #[test]
    fn sm_off_still_spaces_its_first_word() {
        // what mandoc prints: a space before the first thing after `.Sm off`,
        // none between the lines after that, and spacing back after `.Sm on`
        let p = doc("AAA\n.Sm off\n.Oo Ar bind : Oc\n.Ar port\nbbb ccc\n.Sm on\nfff\n");
        let blocks = &p.section("S").unwrap().blocks;
        assert!(
            matches!(&blocks[0], Block::Para(t) if plain(t) == "AAA [bind:]portbbb ccc fff"),
            "{blocks:?}"
        );
    }

    #[test]
    fn irregular_name_sections() {
        let d = |n: &str| named(n).description;
        // `.Nd` with its text on the next lines (auto_master, big5)
        assert_eq!(
            d(".Nm a\n.Nd\nautomounter master map\n"),
            "automounter master map"
        );
        // `.Nd` running on through a macro (bspatch)
        assert_eq!(
            d(".Nm a\n.Nd apply a patch built with\n.Xr bsdiff 1\n"),
            "apply a patch built with bsdiff(1)"
        );
        // no `.Nd`: a dash line (tbtdiagnose, tiffutil) or a dash in `.Nm` (ManagedClient)
        assert_eq!(d(".Nm a\n- collects info.\n"), "collects info.");
        assert_eq!(
            d("a \\- manipulates tiff files\n"),
            "manipulates tiff files"
        );
        assert_eq!(
            d(".Nm a -- Managed preferences daemon\n"),
            "Managed preferences daemon"
        );
        assert_eq!(named(".Nm a -- Managed preferences daemon\n").names, ["a"]);
        // a sentence in a second `.Nm` (layerutil)
        let p = named(".Nm a\n.Nm create compiled layered image stack\n");
        assert_eq!(
            (p.names, p.description.as_str()),
            (vec!["a".to_string()], "create compiled layered image stack")
        );
        // a whole description left in NAME (taskgated) moves to DESCRIPTION
        let p = named(".Nm a\n.Nd a daemon\n.Nm\nis a daemon. It does things.\n");
        assert_eq!(p.description, "a daemon");
        let desc = &p.section("DESCRIPTION").unwrap().blocks;
        assert!(
            matches!(&desc[0], Block::Para(t) if plain(t) == "a is a daemon. It does things."),
            "{desc:?}"
        );
        // a command and its subcommand are one name (cryptexctl)
        assert_eq!(named(".Nm a sub\n.Nd x\n").names, ["a sub"]);
        assert_eq!(named(".Nm a\nsub\n.Nd x\n").names, ["a sub"]);
        // apple's template placeholders aren't names
        let p = named(
            ".Nm a\n.Nm Other_name_for_same_program(),\n.Nm Yet another name for the same program.\n.Nd x\n",
        );
        assert_eq!(
            (p.names, p.description.as_str()),
            (vec!["a".to_string()], "x")
        );
        // the usual case is untouched
        assert_eq!(d(".Nm a ,\n.Nm b\n.Nd does things\n"), "does things");
        assert_eq!(named(".Nm a ,\n.Nm b\n.Nd does things\n").names, ["a", "b"]);
    }

    #[test]
    fn header_fields() {
        let p = doc("");
        assert_eq!(
            (p.name.as_str(), p.section.as_str(), p.description.as_str()),
            ("tool", "1", "does things")
        );
        assert_eq!(p.date.as_deref(), Some("May 1, 2024"));
        assert_eq!(p.source, None);
        assert_eq!(p.manual.as_deref(), Some("General Commands Manual"));
        assert!(p.section("NAME").is_none());
    }

    #[test]
    fn mdocdate_is_unwrapped() {
        let p = parse(&roff::read(
            ".Dd $Mdocdate: March 3 2021 $\n.Dt X 8\n.Os OpenBSD\n",
        ));
        assert_eq!(p.date.as_deref(), Some("March 3 2021"));
        assert_eq!(p.source.as_deref(), Some("OpenBSD"));
        assert_eq!(p.name, "x"); // no NAME: falls back to .Dt, lowercased
        assert_eq!(p.manual.as_deref(), Some("System Manager's Manual"));
    }

    #[test]
    fn flags_and_args() {
        assert_eq!(para(".Fl a Ar file\n"), "-a file");
        assert_eq!(para(".Fl Fl verbose\n"), "--verbose");
        assert_eq!(para(".Fl a , Fl Fl all\n"), "-a, --all");
        assert_eq!(para(".Ar\n"), "file ...");
        assert_eq!(para(".Nm\n"), "tool");
        assert_eq!(para(".Fl -color Ns = Ns Ar when\n"), "--color=when");
    }

    #[test]
    fn enclosures() {
        assert_eq!(para(".Op Fl a Ar b .\n"), "[-a b].");
        assert_eq!(para(".Op Fl c Ar file Op Fl x\n"), "[-c file [-x]]");
        assert_eq!(para(".Brq Fl r | Fl u\n"), "{-r | -u}");
        assert_eq!(para(".Dq ( Li \\&[ ,\n"), "(“[”,");
        assert_eq!(para(".Dq Li \"!\" ,\n"), "“!”,");
        assert_eq!(para(".Oo\n.Fl x\n.Oc\n"), "[-x]");
        assert_eq!(para(".Ao Ar args Ac\n"), "⟨args⟩");
    }

    #[test]
    fn references_and_spacing() {
        assert_eq!(para("See\n.Xr ls 1 .\n"), "See ls(1).");
        assert_eq!(para(".Pf ( Ar x )\n"), "(x)");
        assert_eq!(para("don\n.Ap t\n"), "don't");
        assert_eq!(para(".Sm off\n.Ar a : Ar b\n.Sm on\n"), "a:b");
        assert_eq!(
            para(".St -p1003.1-2008\n"),
            "IEEE Std 1003.1-2008 (“POSIX.1”)"
        );
        assert_eq!(
            para(".Ex -std\n"),
            "The tool utility exits 0 on success, and >0 if an error occurs."
        );
        assert_eq!(
            para(".Fn open \"const char *path\" \"int flags\"\n"),
            "open(const char *path, int flags)"
        );
        assert_eq!(para(".Fo f\n.Fa int\n.Fa char\n.Fc\n"), "f(int, char)");
    }

    #[test]
    fn styles_say_what_words_are() {
        let b = blocks(".Fl f Ar file Pa /tmp Ev HOME Xr ls 1\n");
        let Block::Para(t) = &b[0] else { panic!() };
        let styled: Vec<(Style, &str)> = t
            .iter()
            .filter(|r| r.style != Style::Plain)
            .map(|r| (r.style, r.text.as_str()))
            .collect();
        assert_eq!(
            styled,
            [
                (Style::Flag, "-f"),
                (Style::Arg, "file"),
                (Style::Path, "/tmp"),
                (Style::Env, "HOME"),
                (Style::Ref, "ls(1)")
            ]
        );
    }

    #[test]
    fn tag_list_with_xo() {
        let b = blocks(
            ".Bl -tag -width Ds\n.It Fl a\nall of it.\n.It Xo\n.Fl exec Ar cmd\n.No ;\n.Xc\nruns it.\n.El\n",
        );
        let Block::List(l) = &b[0] else {
            panic!("{b:?}")
        };
        assert_eq!(l.kind, ListKind::Tag);
        let tags: Vec<String> = l.items.iter().map(|i| plain(&i.tag)).collect();
        assert_eq!(tags, ["-a", "-exec cmd;"]); // a bare `;` is punctuation
        assert_eq!(
            l.items[1].body,
            [Block::Para(vec![Run {
                text: "runs it.".into(),
                style: Style::Plain
            }])]
        );
    }

    #[test]
    fn other_lists() {
        let b = blocks(".Bl -enum\n.It\none\n.It\ntwo\n.El\n.Bl -bullet\n.It\nx\n.El\n");
        let (Block::List(e), Block::List(u)) = (&b[0], &b[1]) else {
            panic!("{b:?}")
        };
        assert_eq!(
            e.items.iter().map(|i| plain(&i.tag)).collect::<Vec<_>>(),
            ["1.", "2."]
        );
        assert_eq!(u.kind, ListKind::Bullet);

        let b = blocks(".Bl -column x y\n.It Sy Key Ta Sy Value\n.It a Ta b\n.El\n");
        let Block::Table(rows) = &b[0] else {
            panic!("{b:?}")
        };
        assert_eq!(
            rows.iter()
                .map(|r| r.iter().map(|c| plain(c)).collect::<Vec<_>>())
                .collect::<Vec<_>>(),
            [["Key", "Value"], ["a", "b"]]
        );

        // a tab ends a cell too, bare or inside quotes (hexdump, nl, od).
        // in other lists it's just a space
        let b = blocks(
            ".Bl -column x y\n.It alpha\tone two\n.It \"NUL\t\t\\e0\"\n.El\n.Bl -tag\n.It a\tb\n.El\n",
        );
        let Block::Table(rows) = &b[0] else {
            panic!("{b:?}")
        };
        assert_eq!(
            rows.iter()
                .map(|r| r.iter().map(|c| plain(c)).collect::<Vec<_>>())
                .collect::<Vec<_>>(),
            [["alpha", "one two"], ["NUL", "\\0"]]
        );
        let Block::List(l) = &b[1] else {
            panic!("{b:?}")
        };
        assert_eq!(plain(&l.items[0].tag), "a b");
    }

    #[test]
    fn nested_list_and_display_in_item() {
        let b = blocks(
            ".Bl -tag\n.It a\n.Bl -bullet\n.It\ninner\n.El\n.It b\n.Bd -literal\n  code  here\n.Ed\n.El\n",
        );
        let Block::List(l) = &b[0] else { panic!() };
        assert!(matches!(l.items[0].body[0], Block::List(_)));
        let Block::Literal(lines) = &l.items[1].body[0] else {
            panic!("{:?}", l.items[1].body)
        };
        assert_eq!(plain(&lines[0]), "  code  here");
    }

    #[test]
    fn displays() {
        assert!(matches!(&blocks(".Dl tool -x\n")[..], [Block::Literal(_)]));
        assert!(matches!(
            &blocks(".D1 indented\n")[..],
            [Block::Indented(_)]
        ));
        assert!(matches!(
            &blocks(".Bd -ragged -offset indent\ntext\n.Ed\n")[..],
            [Block::Indented(_)]
        ));
    }

    #[test]
    fn synopsis_lines_split_at_nm() {
        let src =
            ".Dd x\n.Dt T 1\n.Sh NAME\n.Nm t\n.Nd d\n.Sh SYNOPSIS\n.Nm\n.Op Fl a\n.Nm\n.Fl b\n";
        let p = parse(&roff::read(src));
        let syn: Vec<String> = p.synopsis().iter().map(|t| plain(t)).collect();
        assert_eq!(syn, ["t [-a]", "t -b"]);
    }

    #[test]
    fn detects_mdoc_vs_man() {
        assert!(detect(&roff::read(".Dd x\n.Dt X 1\n")));
        assert!(!detect(&roff::read(".TH X 1\n.SH NAME\n")));
    }
}
