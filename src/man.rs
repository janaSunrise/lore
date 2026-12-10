//! man(7) parser: the older macro set (`.TH`, `.SH`, `.PP`, `.TP`, `.RS`, ...).
//! used by git, gnu tools and everything pod2man made.
//!
//! man(7) only says bold/italic, not what a word is, so runs keep font styles.
//! lists aren't explicit either: an item runs until the next paragraph macro.

use crate::page::{Block, Item, List, ListKind, Page, Run, Section, Style, Text, TextBuf, plain};
use crate::roff::{self, Font, Fonts, Line};

pub fn parse(lines: &[Line]) -> Page {
    let mut p = Parser::default();
    p.levels.push(Level::default());
    for l in lines {
        match l {
            Line::Text(t) => p.text_line(t),
            Line::Request { name, args } => p.macro_line(name, args),
        }
    }
    p.finish()
}

// longest one-liner we'll still call an option name (`.PP term` + `.RS`)
const MAX_TERM: usize = 80;

fn font_style(f: Font) -> Style {
    match f {
        Font::Regular => Style::Plain,
        Font::Bold | Font::BoldItalic => Style::Bold,
        Font::Italic => Style::Italic,
        Font::Mono => Style::Mono,
    }
}

fn runs(s: &str, fonts: &mut Fonts) -> (Text, bool) {
    let inl = roff::inline(s, fonts);
    let t = inl
        .spans
        .into_iter()
        .map(|s| Run {
            text: s.text,
            style: font_style(s.font),
        })
        .collect();
    (t, inl.joined)
}

// `.B x`: the whole arg list in one font
fn in_font(font: &str, s: &str) -> Text {
    let mut f = Fonts::default();
    f.set(font);
    runs(s, &mut f).0
}

// a bullet or `1.` that docbook puts on its own `\c` line at the start of an `.RS`
fn marker(t: &str) -> Option<ListKind> {
    let t = t.trim();
    if matches!(t, "•" | "·" | "*" | "o" | "+") {
        return Some(ListKind::Bullet);
    }
    if matches!(t, "-" | "–" | "—") {
        return Some(ListKind::Dash);
    }
    let digits = t.strip_suffix(['.', ')'])?;
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())).then_some(ListKind::Enum)
}

#[derive(Default)]
struct Level {
    blocks: Vec<Block>,
    // the last block is a list whose last item is still taking blocks
    item_open: bool,
    // for `.RS` levels: what to turn into on `.RE`
    term: Option<Text>,
    marker: Option<(ListKind, String)>,
}

// what the next line of text is for
enum Pending {
    // `.TP`: the next line is the tag. `extend` for `.TQ`, which adds to the last tag
    Tag { buf: TextBuf, extend: bool },
    // `.SH` with no args takes its title from the next line
    Title { sub: bool },
    // `.B` with no args: the next line in that font
    Font(String),
}

#[derive(Default)]
struct Parser {
    page: Page,
    levels: Vec<Level>,
    para: TextBuf,
    para_lines: usize,
    // the paragraph started right after `.PP`, so it can turn out to be a term
    after_pp: bool,
    nofill: Option<Vec<Text>>,
    nofill_join: bool,
    pending: Option<Pending>,
    fonts: Fonts,
    name_text: String,
    link: Option<String>, // `.UR url` ... `.UE`
    tbl: Option<Tbl>,
    ss_is_sh: bool,
}

impl Parser {
    fn finish(mut self) -> Page {
        self.close_section();
        let p = &mut self.page;
        p.sections.retain(|s| !s.title.eq_ignore_ascii_case("NAME"));
        // `git, git-foo \- the stupid content tracker`
        let name = self.name_text.trim();
        // whichever dash comes first: ` - `, ` -- ` or ` – `
        let (names, desc) = [" - ", " -- ", " – "]
            .iter()
            .filter_map(|sep| name.find(sep).map(|i| (i, sep.len())))
            .min()
            .map_or((name, ""), |(i, n)| (&name[..i], &name[i + n..]));
        p.names = names
            .split(',')
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .collect();
        p.description = desc.trim().to_string();
        if let Some(first) = p.names.first() {
            p.name = first.clone();
        }
        self.page
    }

    fn in_name(&self) -> bool {
        self.page
            .sections
            .last()
            .is_some_and(|s| s.title.eq_ignore_ascii_case("NAME"))
    }

    fn top(&mut self) -> &mut Level {
        self.levels.last_mut().expect("root level")
    }

    // where finished blocks go: the open item of the innermost level, or the level itself
    fn target(&mut self) -> &mut Vec<Block> {
        let lvl = self.levels.last_mut().expect("root level");
        let in_item = lvl.item_open
            && matches!(lvl.blocks.last(), Some(Block::List(l)) if !l.items.is_empty());
        if !in_item {
            return &mut lvl.blocks;
        }
        match lvl.blocks.last_mut() {
            Some(Block::List(l)) => &mut l.items.last_mut().expect("checked").body,
            _ => unreachable!("checked"),
        }
    }

    fn flush_para(&mut self) {
        if !self.para.is_empty() {
            let t = self.para.take();
            if self.in_name() {
                self.name_text.push_str(&plain(&t));
                self.name_text.push(' ');
            } else {
                self.target().push(Block::Para(t));
            }
        }
        self.para_lines = 0;
        self.after_pp = false;
    }

    fn end_nofill(&mut self) {
        if let Some(mut lines) = self.nofill.take() {
            while lines.last().is_some_and(|l| plain(l).trim().is_empty()) {
                lines.pop();
            }
            if !lines.is_empty() {
                self.target().push(Block::Literal(lines));
            }
        }
        self.nofill_join = false;
    }

    // adds an item to the list at the end of the current level, or starts one
    fn add_item(&mut self, kind: ListKind, tag: Text, body: Vec<Block>) {
        let lvl = self.top();
        match lvl.blocks.last_mut() {
            Some(Block::List(l)) if l.kind == kind => l.items.push(Item { tag, body }),
            _ => lvl.blocks.push(Block::List(List {
                kind,
                items: vec![Item { tag, body }],
            })),
        }
        lvl.item_open = true;
    }

    fn break_block(&mut self) {
        self.flush_para();
        self.end_nofill();
        self.finish_tbl();
    }

    // `.PP` and friends end the open item
    fn new_paragraph(&mut self) {
        self.break_block();
        self.pending = None;
        self.top().item_open = false;
        self.after_pp = true;
    }

    fn pop_level(&mut self) {
        self.break_block();
        if self.levels.len() < 2 {
            return;
        }
        let lvl = self.levels.pop().expect("checked");
        if let Some(term) = lvl.term {
            self.add_item(ListKind::Tag, term, lvl.blocks);
            // the docbook pattern ends the item at `.RE`; the next `.PP` term starts another
            self.top().item_open = false;
        } else if let Some((kind, tag)) = lvl.marker {
            let tag = vec![Run {
                text: tag,
                style: Style::Plain,
            }];
            self.add_item(kind, tag, lvl.blocks);
            self.top().item_open = false;
        } else if !lvl.blocks.is_empty() {
            self.target().push(Block::Indented(lvl.blocks));
        }
    }

    fn close_section(&mut self) {
        self.break_block();
        self.pending = None;
        while self.levels.len() > 1 {
            self.pop_level();
        }
        let root = std::mem::take(&mut self.levels[0]);
        if let Some(s) = self.page.sections.last_mut() {
            s.blocks.extend(root.blocks);
        } else if !root.blocks.is_empty() {
            self.page.sections.push(Section {
                title: String::new(),
                blocks: root.blocks,
            });
        }
        self.fonts.reset();
    }

    fn start_section(&mut self, title: String, sub: bool) {
        // npm writes NAME, then everything else as `.SS` under it. from then on
        // `.SS` is this page's section heading
        if sub && self.in_name() {
            self.ss_is_sh = true;
        }
        if !sub {
            self.ss_is_sh = false;
        }
        if sub && !self.ss_is_sh {
            // `.SS` stays inside the section, but ends any lists or indents
            self.break_block();
            self.pending = None;
            while self.levels.len() > 1 {
                self.pop_level();
            }
            self.top().item_open = false;
            let t = vec![Run {
                text: title,
                style: Style::Plain,
            }];
            self.target().push(Block::Heading(t));
        } else {
            self.close_section();
            self.page.sections.push(Section {
                title,
                blocks: Vec::new(),
            });
        }
    }

    // a line's worth of runs, from text or from a font macro
    fn add(&mut self, mut t: Text, joined: bool) {
        match self.pending.take() {
            Some(Pending::Tag { mut buf, extend }) => {
                buf.append_runs(t, joined);
                if joined {
                    self.pending = Some(Pending::Tag { buf, extend });
                    return;
                }
                let tag = buf.take();
                if extend
                    && let Some(Block::List(l)) = self.top().blocks.last_mut()
                    && let Some(item) = l.items.last_mut()
                {
                    let mut b = TextBuf::default();
                    b.append_runs(std::mem::take(&mut item.tag), false);
                    b.close(",", Style::Plain);
                    b.append_runs(tag, false);
                    item.tag = b.take();
                } else {
                    self.add_item(ListKind::Tag, tag, Vec::new());
                }
                return;
            }
            Some(Pending::Title { sub }) => {
                let title = plain(&t).trim().to_string();
                self.start_section(title, sub);
                return;
            }
            Some(Pending::Font(f)) => {
                let s = plain(&t);
                t = in_font(&f, &s);
            }
            None => {}
        }

        if let Some(lines) = &mut self.nofill {
            match lines.last_mut() {
                Some(last) if self.nofill_join => last.extend(t),
                _ => lines.push(t),
            }
            self.nofill_join = joined;
            return;
        }

        // docbook's `\h'-04'\(bu\h'+03'\c` at the top of an `.RS`: a list item marker
        let lvl = self.levels.last().expect("root level");
        if joined
            && self.levels.len() > 1
            && lvl.blocks.is_empty()
            && lvl.marker.is_none()
            && self.para.is_empty()
            && let Some(kind) = marker(&plain(&t))
        {
            let tag = plain(&t).trim().to_string();
            self.top().marker = Some((kind, tag));
            return;
        }

        let fresh = self.para.is_empty();
        self.para.append_runs(t, joined);
        if fresh || !joined {
            self.para_lines += 1;
        }
    }

    fn text_line(&mut self, s: &str) {
        if self.tbl.is_some() {
            self.tbl_line(s);
            return;
        }
        let (t, joined) = runs(s, &mut self.fonts);
        self.add(t, joined);
    }

    fn macro_line(&mut self, name: &str, args: &[String]) {
        if self.tbl.is_some() && name != "TE" {
            return;
        }
        let joined = || args.join(" ");
        match name {
            "TH" => {
                let a = |i: usize| {
                    args.get(i)
                        .map(|s| roff::plain(s).trim().to_string())
                        .filter(|s| !s.is_empty())
                };
                self.page.name = a(0).unwrap_or_default().to_lowercase();
                self.page.section = a(1).unwrap_or_default();
                self.page.date = a(2);
                self.page.source = a(3);
                self.page.manual = a(4);
            }
            "SH" | "SS" => {
                let sub = name == "SS";
                if args.is_empty() {
                    self.break_block();
                    self.pending = Some(Pending::Title { sub });
                } else {
                    self.start_section(roff::plain(&joined()).trim().to_string(), sub);
                }
            }
            "PP" | "LP" | "P" | "HP" => self.new_paragraph(),
            "sp" | "ns" => {
                if let Some(lines) = &mut self.nofill {
                    lines.push(Vec::new());
                    self.nofill_join = false;
                } else {
                    let after_pp = self.after_pp && self.para.is_empty();
                    self.flush_para();
                    self.after_pp = after_pp;
                }
            }
            "br" => {
                if self.nofill.is_none() && !self.para.is_empty() {
                    self.para.push("\n", Style::Plain);
                    self.para.glue();
                }
            }
            "IP" => {
                self.break_block();
                self.pending = None;
                let tag = args.first().map(|a| roff::plain(a)).unwrap_or_default();
                let tag = tag.trim();
                if tag.is_empty() {
                    // untagged `.IP` inside an item is just its next paragraph
                    if !self.top().item_open {
                        self.add_item(ListKind::Plain, Vec::new(), Vec::new());
                    }
                    return;
                }
                let kind = marker(tag).unwrap_or(ListKind::Tag);
                let t = if kind == ListKind::Tag {
                    runs(&args[0], &mut Fonts::default()).0
                } else {
                    vec![Run {
                        text: tag.to_string(),
                        style: Style::Plain,
                    }]
                };
                self.add_item(kind, t, Vec::new());
            }
            "TP" | "TQ" => {
                self.break_block();
                if name == "TP" {
                    self.top().item_open = false;
                }
                self.pending = Some(Pending::Tag {
                    buf: TextBuf::default(),
                    extend: name == "TQ",
                });
            }
            "RS" => {
                let lines = self.para_lines;
                let term_ok = self.after_pp
                    && lines == 1
                    && self.nofill.is_none()
                    && !self.para.is_empty()
                    && {
                        let p = plain(&self.para.clone().take());
                        let p = p.trim_end();
                        p.chars().count() <= MAX_TERM && !p.ends_with(['.', ':'])
                    };
                let term = if term_ok {
                    self.para_lines = 0;
                    self.after_pp = false;
                    Some(self.para.take())
                } else {
                    self.flush_para();
                    None
                };
                self.end_nofill();
                self.levels.push(Level {
                    term,
                    ..Level::default()
                });
            }
            "RE" => self.pop_level(),
            "nf" | "EX" | "Vb" => {
                self.flush_para();
                if self.nofill.is_none() {
                    self.nofill = Some(Vec::new());
                }
            }
            "fi" | "EE" | "Ve" => self.end_nofill(),
            "ft" => self.fonts.set(args.first().map_or("", String::as_str)),
            "B" | "I" | "SB" | "SM" | "CW" => {
                let font = match name {
                    "B" | "SB" => "B",
                    "I" => "I",
                    "CW" => "CW",
                    _ => "R",
                };
                if args.is_empty() {
                    self.pending.get_or_insert(Pending::Font(font.into()));
                } else {
                    let t = in_font(font, &joined());
                    self.add(t, false);
                }
            }
            "BR" | "BI" | "IB" | "IR" | "RB" | "RI" => {
                let fonts: Vec<String> = name.chars().map(String::from).collect();
                let mut t = Text::new();
                for (i, a) in args.iter().enumerate() {
                    t.extend(in_font(&fonts[i % 2], a));
                }
                self.add(t, false);
            }
            "UR" | "MT" => {
                self.link = Some(args.first().map(|a| roff::plain(a)).unwrap_or_default())
            }
            "UE" | "ME" => {
                if let Some(url) = self.link.take() {
                    let mut b = TextBuf::default();
                    if self.para.is_empty() {
                        b.word(&url, Style::Link);
                    } else {
                        b.word("⟨", Style::Plain);
                        b.glue();
                        b.word(&url, Style::Link);
                        b.close("⟩", Style::Plain);
                    }
                    for a in args {
                        b.close(&roff::plain(a), Style::Plain);
                    }
                    let t = b.take();
                    self.add(t, false);
                }
            }
            "SY" => {
                self.break_block();
                let t = in_font("B", &joined());
                self.add(t, false);
            }
            "YS" => self.break_block(),
            "OP" => {
                let mut b = TextBuf::default();
                b.open("[", Style::Plain);
                if let Some(a) = args.first() {
                    b.append_runs(in_font("B", a), false);
                }
                if let Some(a) = args.get(1) {
                    b.append_runs(in_font("I", a), false);
                }
                b.close("]", Style::Plain);
                let t = b.take();
                self.add(t, false);
            }
            "TS" => {
                self.break_block();
                self.tbl = Some(Tbl::default());
            }
            "TE" => self.finish_tbl(),
            // layout-only requests (in, ti, ne, ad, nh, PD, IX, ...)
            _ => {}
        }
    }
}

// `.TS` ... `.TE`, just enough of tbl(1) to get rows and cells out
#[derive(Default)]
struct Tbl {
    tab: Option<char>,
    // still reading the options and format lines
    in_format: bool,
    started: bool,
    rows: Vec<Vec<Text>>,
    // inside a `T{` ... `T}` cell
    cell: Option<(Vec<Text>, String)>,
}

impl Parser {
    fn tbl_line(&mut self, s: &str) {
        let Some(tbl) = &mut self.tbl else { return };
        if !tbl.started {
            tbl.started = true;
            tbl.in_format = true;
            // `tab(:) center;`: the options line
            if s.trim_end().ends_with(';') {
                if let Some(i) = s.find("tab(") {
                    tbl.tab = s[i + 4..].chars().next();
                }
                return;
            }
        }
        if tbl.in_format {
            if s.trim_end().ends_with('.') {
                tbl.in_format = false;
            }
            return;
        }
        // `T{` ... `T}` spans lines
        if let Some((cells, text)) = &mut tbl.cell {
            if let Some(rest) = s.strip_prefix("T}") {
                let cell = std::mem::take(text);
                let mut cells = std::mem::take(cells);
                cells.push(runs(cell.trim(), &mut Fonts::default()).0);
                tbl.cell = None;
                let tab = tbl.tab.unwrap_or('\t');
                let rest = rest.strip_prefix(tab).unwrap_or(rest);
                if rest.is_empty() {
                    tbl.rows.push(cells);
                } else {
                    let line = rest.to_string();
                    self.tbl_cells(cells, &line);
                }
            } else {
                text.push_str(s);
                text.push(' ');
            }
            return;
        }
        if matches!(s.trim(), "_" | "=" | "") {
            return;
        }
        self.tbl_cells(Vec::new(), s);
    }

    fn tbl_cells(&mut self, mut cells: Vec<Text>, s: &str) {
        let Some(tbl) = &mut self.tbl else { return };
        let tab = tbl.tab.unwrap_or('\t');
        let parts: Vec<&str> = s.split(tab).collect();
        for (i, part) in parts.iter().enumerate() {
            if *part == "T{" && i == parts.len() - 1 {
                tbl.cell = Some((cells, String::new()));
                return;
            }
            cells.push(runs(part.trim(), &mut Fonts::default()).0);
        }
        tbl.rows.push(cells);
    }

    fn finish_tbl(&mut self) {
        if let Some(tbl) = self.tbl.take()
            && !tbl.rows.is_empty()
        {
            self.target().push(Block::Table(tbl.rows));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(body: &str) -> Page {
        let src = format!(
            ".TH TOOL 1 2024-05-01 \"tool 1.0\" \"Tool Manual\"\n.SH NAME\ntool, tl \\- does things\n.SH S\n{body}"
        );
        parse(&roff::read(&src))
    }

    fn blocks(body: &str) -> Vec<Block> {
        doc(body).sections.pop().unwrap().blocks
    }

    fn tags(b: &Block) -> Vec<String> {
        let Block::List(l) = b else {
            panic!("not a list: {b:?}")
        };
        l.items.iter().map(|i| plain(&i.tag)).collect()
    }

    #[test]
    fn header_and_name() {
        let p = doc("");
        assert_eq!((p.name.as_str(), p.section.as_str()), ("tool", "1"));
        assert_eq!(p.names, ["tool", "tl"]);
        assert_eq!(p.description, "does things");
        assert_eq!(p.date.as_deref(), Some("2024-05-01"));
        assert_eq!(p.source.as_deref(), Some("tool 1.0"));
        assert_eq!(p.manual.as_deref(), Some("Tool Manual"));
        assert!(p.section("NAME").is_none());
    }

    #[test]
    fn fonts_and_alternation() {
        let b = blocks(".B \\-a\n.BR ls (1),\n\\fIfile\\fR here\n");
        let Block::Para(t) = &b[0] else { panic!() };
        assert_eq!(plain(t), "-a ls(1), file here");
        let styles: Vec<(Style, &str)> = t.iter().map(|r| (r.style, r.text.as_str())).collect();
        assert_eq!(styles[0], (Style::Bold, "-a"));
        assert!(styles.contains(&(Style::Italic, "file")));
    }

    #[test]
    fn tp_items() {
        let b = blocks(
            ".TP\n.B \\-a\nall of it.\n.TP\n\\fB\\-v\\fR, \\fB\\-\\-verbose\\fR\nsay more.\n.PP\nafter.\n",
        );
        assert_eq!(tags(&b[0]), ["-a", "-v, --verbose"]);
        assert!(matches!(&b[1], Block::Para(t) if plain(t) == "after."));
    }

    #[test]
    fn tq_adds_to_the_tag() {
        let b = blocks(".TP\n.B \\-a\n.TQ\n.B \\-\\-all\nboth.\n");
        assert_eq!(tags(&b[0]), ["-a, --all"]);
    }

    #[test]
    fn ip_items_and_markers() {
        let b = blocks(".IP \"module\" 4\nname.\n.IP feature 4\nflag.\n");
        assert_eq!(tags(&b[0]), ["module", "feature"]);
        let b = blocks(".IP \\(bu 2\none\n.IP \\(bu 2\ntwo\n");
        let Block::List(l) = &b[0] else { panic!() };
        assert_eq!(l.kind, ListKind::Bullet);
        assert_eq!(l.items.len(), 2);
        let b = blocks(".IP \" 1.\" 4\nfirst\n.IP \" 2.\" 4\nsecond\n");
        assert_eq!(tags(&b[0]), ["1.", "2."]);
    }

    #[test]
    fn docbook_term_then_rs() {
        let b = blocks(
            ".PP\n\\-v, \\-\\-version\n.RS 4\nPrints it\\&.\n.sp\nMore\\&.\n.RE\n.PP\n\\-h\n.RS 4\nHelp\\&.\n.RE\n",
        );
        assert_eq!(tags(&b[0]), ["-v, --version", "-h"]);
        let Block::List(l) = &b[0] else { panic!() };
        assert_eq!(l.items[0].body.len(), 2);
    }

    #[test]
    fn sentence_before_rs_is_not_a_term() {
        let b = blocks(".PP\nRun this:\n.RS 4\n.nf\ngit status\n.fi\n.RE\n");
        assert!(matches!(&b[0], Block::Para(_)));
        assert!(matches!(&b[1], Block::Indented(inner) if matches!(inner[0], Block::Literal(_))));
    }

    #[test]
    fn docbook_bullets() {
        let item = ".sp\n.RS 4\n.ie n \\{\\\n\\h'-04'\\(bu\\h'+03'\\c\n.\\}\n.el \\{\\\n.sp -1\n.IP \\(bu 2.3\n.\\}\nTEXT\n.RE\n";
        let b = blocks(&format!(
            "Intro.\n{}{}",
            item.replace("TEXT", "one"),
            item.replace("TEXT", "two")
        ));
        let Block::List(l) = &b[1] else {
            panic!("{b:?}")
        };
        assert_eq!(l.kind, ListKind::Bullet);
        let bodies: Vec<&Block> = l.items.iter().map(|i| &i.body[0]).collect();
        assert!(
            matches!(bodies[..], [Block::Para(a), Block::Para(b)] if plain(a) == "one" && plain(b) == "two")
        );
    }

    #[test]
    fn nofill_keeps_lines() {
        let b = blocks(".nf\n  a  b\n\\fBc\\fR\n\n.fi\n");
        let Block::Literal(lines) = &b[0] else {
            panic!("{b:?}")
        };
        assert_eq!(
            lines.iter().map(|l| plain(l)).collect::<Vec<_>>(),
            ["  a  b", "c"]
        );
    }

    #[test]
    fn subsections_and_bare_sh() {
        let p = doc(".SS Sub\ntext\n.SH\nNEXT\nmore\n");
        let s = p.section("S").unwrap();
        assert!(matches!(&s.blocks[0], Block::Heading(t) if plain(t) == "Sub"));
        assert!(p.section("NEXT").is_some());
    }

    #[test]
    fn subsections_under_name_become_sections() {
        let src = ".TH NPM-LS 1\n.SH NAME\n\\fBnpm-ls\\fR \\- list installed packages\n.SS Synopsis\n.P\n.RS 2\n.nf\nnpm ls\n.fi\n.RE\n.SS Description\n.P\nLists.\n";
        let p = parse(&roff::read(src));
        assert_eq!(p.description, "list installed packages");
        assert_eq!(
            p.sections
                .iter()
                .map(|s| s.title.as_str())
                .collect::<Vec<_>>(),
            ["Synopsis", "Description"]
        );
        assert_eq!(
            p.synopsis().iter().map(|t| plain(t)).collect::<Vec<_>>(),
            ["npm ls"]
        );
        assert!(p.section("synopsis").is_some());
    }

    #[test]
    fn name_with_double_dash() {
        let p = parse(&roff::read(
            ".TH X 3pm\n.SH NAME\nEncode::Config \\-\\- internally used\n",
        ));
        assert_eq!(
            (p.name.as_str(), p.description.as_str()),
            ("Encode::Config", "internally used")
        );
    }

    #[test]
    fn links() {
        let b = blocks("See\n.UR https://example.com\nthe site\n.UE .\n");
        let Block::Para(t) = &b[0] else { panic!() };
        assert_eq!(plain(t), "See the site ⟨https://example.com⟩.");
    }

    #[test]
    fn tables() {
        let b = blocks(".TS\ntab(:);\nl l.\nKey:Value\n_\na:T{\nlong\ntext\nT}\n.TE\n");
        let Block::Table(rows) = &b[0] else {
            panic!("{b:?}")
        };
        let rows: Vec<Vec<String>> = rows
            .iter()
            .map(|r| r.iter().map(|c| plain(c)).collect())
            .collect();
        assert_eq!(rows, [["Key", "Value"], ["a", "long text"]]);
    }

    #[test]
    fn synopsis_from_sy() {
        let src = ".TH T 1\n.SH SYNOPSIS\n.SY t\n.OP \\-a n\nfile\n.YS\n";
        let p = parse(&roff::read(src));
        assert_eq!(
            p.synopsis().iter().map(|t| plain(t)).collect::<Vec<_>>(),
            ["t [-a n] file"]
        );
    }
}
