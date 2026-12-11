//! the full-screen pager: the page, a thin rule, a status bar.
//! scrolls, searches, jumps to the examples and the options. `?` shows the keys.

use std::borrow::Cow;
use std::io;
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use ratatui::{DefaultTerminal, Frame};

use crate::page::Page;
use crate::render::{self, Doc, line_text, width_of};
use crate::theme::{Paint, Theme};

/// widest the text gets
pub const MAX_WIDTH: usize = 100;

/// `width` pins the layout width (MANWIDTH); it still never goes past the terminal
pub fn run(page: &Page, theme: &Theme, width: Option<usize>) -> io::Result<()> {
    let mut terminal = ratatui::init();
    let result = Pager {
        fixed: width,
        ..Pager::new(page, theme)
    }
    .run(&mut terminal);
    ratatui::restore();
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hit {
    line: usize,
    start: usize,
    end: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Go,
    Quit,
}

struct Pager<'a> {
    page: &'a Page,
    theme: &'a Theme,
    doc: Doc,
    // each line's text, for searching
    text: Vec<String>,
    // what `doc` was laid out for, and how many text rows fit
    width: usize,
    fixed: Option<usize>,
    rows: usize,
    top: usize,
    // `/` pressed: the query being typed
    typing: Option<String>,
    query: String,
    hits: Vec<Hit>,
    current: usize,
    // `?` pressed: the keys box is up
    help: bool,
}

// what the help box lists
const KEYS: &[(&str, &str)] = &[
    ("j k", "line down, up"),
    ("space b", "page down, up"),
    ("d u", "half page"),
    ("< >", "top, bottom"),
    ("/ n N", "search, next, previous"),
    ("e o", "examples, options"),
    ("q", "quit"),
];

impl<'a> Pager<'a> {
    fn new(page: &'a Page, theme: &'a Theme) -> Self {
        Pager {
            page,
            theme,
            doc: Doc::default(),
            text: Vec::new(),
            width: 0,
            fixed: None,
            rows: 1,
            top: 0,
            typing: None,
            query: String::new(),
            hits: Vec::new(),
            current: 0,
            help: false,
        }
    }

    fn run(mut self, terminal: &mut DefaultTerminal) -> io::Result<()> {
        loop {
            let size = terminal.size()?;
            self.layout(size.width, size.height);
            terminal.draw(|f| self.draw(f))?;
            // take everything already queued before drawing again, so a
            // drag-resize lays the page out once, not once per step
            loop {
                if let Event::Key(k) = event::read()?
                    && k.kind == KeyEventKind::Press
                    && self.key(k) == Step::Quit
                {
                    return Ok(());
                }
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
    }

    // lays the page out again when the width changes, keeping the spot
    fn layout(&mut self, cols: u16, height: u16) {
        self.rows = (height as usize).saturating_sub(2).max(1);
        let width = self.fixed.unwrap_or(MAX_WIDTH).min(cols as usize);
        if width != self.width {
            let at = self.top as f64 / self.doc.lines.len().max(1) as f64;
            self.doc = render::page(self.page, width, self.theme);
            self.text = self.doc.lines.iter().map(line_text).collect();
            self.width = width;
            self.top = (at * self.doc.lines.len() as f64) as usize;
            self.find();
        }
        self.top = self.top.min(self.max_top());
    }

    fn max_top(&self) -> usize {
        self.doc.lines.len().saturating_sub(self.rows)
    }

    fn scroll(&mut self, by: isize) {
        self.top = self.top.saturating_add_signed(by).min(self.max_top());
    }

    fn jump(&mut self, line: usize) {
        self.top = line.min(self.max_top());
    }

    fn examples_at(&self) -> Option<usize> {
        self.doc
            .anchors
            .iter()
            .find(|a| a.title == "Common")
            .map(|a| a.line)
    }

    // the options section, or failing that the section with the most tags (ls)
    fn options_at(&self) -> Option<usize> {
        let a = &self.doc.anchors;
        a.iter()
            .find(|a| a.title.eq_ignore_ascii_case("Options"))
            .or_else(|| a.iter().filter(|a| a.tags > 0).max_by_key(|a| a.tags))
            .map(|a| a.line)
    }

    fn key(&mut self, k: KeyEvent) -> Step {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(buf) = &mut self.typing {
            match k.code {
                KeyCode::Enter => {
                    let q = std::mem::take(buf);
                    self.typing = None;
                    self.search(q);
                }
                KeyCode::Esc => self.typing = None,
                // ctrl-c drops the search like in less
                KeyCode::Char('c') if ctrl => self.typing = None,
                KeyCode::Backspace => {
                    if buf.pop().is_none() {
                        self.typing = None;
                    }
                }
                KeyCode::Char(c) if !ctrl => buf.push(c),
                _ => {}
            }
            return Step::Go;
        }

        if self.help {
            match k.code {
                KeyCode::Char('c') if ctrl => return Step::Quit,
                KeyCode::Char('q') => return Step::Quit,
                KeyCode::Char('?') | KeyCode::Esc => self.help = false,
                _ => {}
            }
            return Step::Go;
        }

        let page = self.rows as isize;
        let half = (page / 2).max(1);
        match k.code {
            KeyCode::Char('c') if ctrl => return Step::Quit,
            KeyCode::Char('q') => return Step::Quit,
            KeyCode::Esc if self.query.is_empty() => return Step::Quit,
            KeyCode::Esc => self.search(String::new()),
            KeyCode::Char('f' | 'v') if ctrl => self.scroll(page),
            KeyCode::Char('b') if ctrl => self.scroll(-page),
            KeyCode::Char('d') if ctrl => self.scroll(half),
            KeyCode::Char('u') if ctrl => self.scroll(-half),
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Enter => self.scroll(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll(-1),
            KeyCode::Char(' ' | 'f') | KeyCode::PageDown => self.scroll(page),
            KeyCode::Char('b') | KeyCode::PageUp => self.scroll(-page),
            KeyCode::Char('d') => self.scroll(half),
            KeyCode::Char('u') => self.scroll(-half),
            KeyCode::Home | KeyCode::Char('<') => self.top = 0,
            KeyCode::End | KeyCode::Char('>' | 'G') => self.top = self.max_top(),
            KeyCode::Char('/') => self.typing = Some(String::new()),
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char('n') => self.step(1),
            KeyCode::Char('N') => self.step(-1),
            KeyCode::Char('e') => {
                if let Some(l) = self.examples_at() {
                    self.jump(l);
                }
            }
            KeyCode::Char('o') => {
                if let Some(l) = self.options_at() {
                    self.jump(l);
                }
            }
            _ => {}
        }
        Step::Go
    }

    fn search(&mut self, q: String) {
        self.query = q;
        self.find();
        // first hit from where we are, else wrap to the top
        self.current = self
            .hits
            .iter()
            .position(|h| h.line >= self.top)
            .unwrap_or(0);
        self.show();
    }

    // lowercase queries ignore case; one with a capital letter doesn't (smart case)
    fn find(&mut self) {
        self.hits.clear();
        if self.query.is_empty() {
            return;
        }
        let exact = self.query.chars().any(char::is_uppercase);
        let needle = fold(&self.query, exact).into_owned();
        for (i, t) in self.text.iter().enumerate() {
            for (start, m) in fold(t, exact).match_indices(&needle) {
                self.hits.push(Hit {
                    line: i,
                    start,
                    end: start + m.len(),
                });
            }
        }
        self.current = self.current.min(self.hits.len().saturating_sub(1));
    }

    fn step(&mut self, dir: isize) {
        if self.hits.is_empty() {
            return;
        }
        let n = self.hits.len() as isize;
        self.current = (self.current as isize + dir).rem_euclid(n) as usize;
        self.show();
    }

    // scrolls the current hit into view, a third of the way down
    fn show(&mut self) {
        let Some(h) = self.hits.get(self.current) else {
            return;
        };
        if h.line < self.top || h.line >= self.top + self.rows {
            self.jump(h.line.saturating_sub(self.rows / 3));
        }
    }

    fn look(&self, p: Paint) -> ratatui::style::Style {
        self.theme.look(p)
    }

    fn draw(&self, f: &mut Frame) {
        let area = f.area();
        let end = (self.top + self.rows).min(self.doc.lines.len());
        let lines: Vec<Line> = (self.top..end).map(|i| self.highlighted(i)).collect();
        f.render_widget(
            Paragraph::new(lines),
            Rect {
                height: self.rows as u16,
                ..area
            },
        );

        let y = area.bottom().saturating_sub(2);
        let rule = Span::styled("─".repeat(area.width as usize), self.look(Paint::Border));
        f.render_widget(
            Paragraph::new(Line::from(rule)),
            Rect {
                y,
                height: 1,
                ..area
            },
        );
        let (status, cursor) = self.status(area.width as usize);
        f.render_widget(
            Paragraph::new(status),
            Rect {
                y: y + 1,
                height: 1,
                ..area
            },
        );
        if let Some(x) = cursor {
            f.set_cursor_position(Position::new(area.x + x as u16, y + 1));
        }
        if self.help {
            self.draw_help(
                f,
                Rect {
                    height: self.rows as u16,
                    ..area
                },
            );
        }
    }

    // the keys in a rounded box, in the middle of the page
    fn draw_help(&self, f: &mut Frame, area: Rect) {
        let kw = KEYS.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
        let close = "? or Esc to close";
        let mut lines: Vec<Line> = KEYS
            .iter()
            .map(|(k, label)| {
                Line::from(vec![
                    Span::raw("  "),
                    Span::styled(format!("{k:<kw$}"), self.look(Paint::Key)),
                    Span::styled(format!("  {label}"), self.look(Paint::Muted)),
                ])
            })
            .collect();
        lines.push(Line::default());
        lines.push(Line::styled(close, self.look(Paint::Muted)).centered());

        let inner = lines.iter().map(Line::width).max().unwrap_or(0) + 2;
        let w = (inner + 2).min(area.width as usize) as u16;
        let h = (lines.len() + 2).min(area.height as usize) as u16;
        let r = Rect {
            x: area.x + (area.width - w) / 2,
            y: area.y + (area.height - h) / 2,
            width: w,
            height: h,
        };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(self.look(Paint::Border))
            .title(Line::styled(" keys ", self.look(Paint::Title)).centered());
        f.render_widget(Clear, r);
        f.render_widget(Paragraph::new(lines).block(block), r);
    }

    // a line with its search hits marked
    fn highlighted(&self, i: usize) -> Line<'static> {
        let line = &self.doc.lines[i];
        // hits are in line order: just this line's slice of them
        let from = self.hits.partition_point(|h| h.line < i);
        let to = self.hits.partition_point(|h| h.line <= i);
        let marks: Vec<(usize, usize, ratatui::style::Style)> = (from..to)
            .zip(&self.hits[from..to])
            .map(|(n, h)| {
                let p = if n == self.current {
                    Paint::Current
                } else {
                    Paint::Match
                };
                (h.start, h.end, self.look(p))
            })
            .collect();
        if marks.is_empty() {
            return line.clone();
        }
        let mut out = Vec::new();
        let mut pos = 0;
        for s in &line.spans {
            let (a, b) = (pos, pos + s.content.len());
            let mut cuts = vec![a, b];
            for &(ms, me, _) in &marks {
                cuts.extend([ms, me].into_iter().filter(|&c| c > a && c < b));
            }
            cuts.sort_unstable();
            cuts.dedup();
            for w in cuts.windows(2) {
                let piece = &s.content[w[0] - a..w[1] - a];
                let mark = marks.iter().find(|(ms, me, _)| w[0] >= *ms && w[1] <= *me);
                let style = mark.map_or(s.style, |(_, _, look)| s.style.patch(*look));
                out.push(Span::styled(piece.to_string(), style));
            }
            pos = b;
        }
        Line::from(out)
    }

    // the status bar, and where the cursor goes while typing a search
    fn status(&self, width: usize) -> (Line<'static>, Option<usize>) {
        let muted = self.look(Paint::Muted);
        let key = self.look(Paint::Key);
        let mut left = vec![
            Span::raw(" "),
            Span::styled(" LORE ", self.look(Paint::Badge)),
            Span::raw(" "),
        ];
        let mut cursor = None;
        if let Some(buf) = &self.typing {
            left.push(Span::styled(format!("/{buf}"), key));
            cursor = Some(width_of(&left));
        } else if !self.query.is_empty() {
            left.push(Span::styled(format!("/{}", self.query), muted));
            left.push(Span::raw(" "));
            left.push(match self.hits.len() {
                0 => Span::styled("no matches", muted),
                n => Span::styled(format!("{} of {n}", self.current + 1), key),
            });
        } else {
            let p = self.page;
            let name = if p.section.is_empty() {
                p.name.clone()
            } else {
                format!("{}({})", p.name, p.section)
            };
            left.push(Span::styled(name, key));
            if let Some(a) = self.doc.anchors.iter().rev().find(|a| a.line <= self.top) {
                left.push(Span::styled(format!(" › {}", a.title), muted));
            }
        }

        let len = self.doc.lines.len();
        let percent = if len <= self.rows {
            "all".to_string()
        } else {
            format!("{}%", (self.top + self.rows).min(len) * 100 / len)
        };
        let mut hints: Vec<(&str, &str)> = Vec::new();
        if self.help {
            hints.push(("?", "close"));
        } else {
            hints.push(("?", "help"));
            if self.examples_at().is_some() {
                hints.push(("e", "examples"));
            }
            if self.options_at().is_some() {
                hints.push(("o", "options"));
            }
            hints.push(("/", "search"));
        }
        hints.push(("q", "quit"));

        let left_w = width_of(&left);
        // hints go, first one first, until it fits
        loop {
            let mut right = Vec::new();
            for (k, label) in &hints {
                right.push(Span::styled(*k, key));
                right.push(Span::styled(format!(" {label}  "), muted));
            }
            right.push(Span::styled(format!("{percent} "), muted));
            let right_w = width_of(&right);
            if left_w + right_w < width || hints.is_empty() {
                left.push(Span::raw(
                    " ".repeat(width.saturating_sub(left_w + right_w)),
                ));
                left.extend(right);
                return (Line::from(left), cursor);
            }
            hints.remove(0);
        }
    }
}

// ascii lowercasing keeps byte offsets, so hits map back onto the line
fn fold(s: &str, exact: bool) -> Cow<'_, str> {
    if exact {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(s.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn tar() -> Page {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tar.1");
        crate::parse(&std::fs::read_to_string(path).unwrap())
    }

    fn press(p: &mut Pager, keys: &str) -> Step {
        let mut last = Step::Go;
        for c in keys.chars() {
            let code = if c == '\n' {
                KeyCode::Enter
            } else {
                KeyCode::Char(c)
            };
            last = p.key(KeyEvent::new(code, KeyModifiers::NONE));
        }
        last
    }

    fn screen(p: &Pager) -> Vec<String> {
        let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
        t.draw(|f| p.draw(f)).unwrap();
        let buf = t.backend().buffer().clone();
        (0..24)
            .map(|y| (0..80).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    #[test]
    fn scrolling_stays_in_bounds() {
        let (page, theme) = (tar(), Theme::default());
        let mut p = Pager::new(&page, &theme);
        p.layout(80, 24);
        assert_eq!(p.rows, 22);
        press(&mut p, "kkk");
        assert_eq!(p.top, 0);
        press(&mut p, "jj");
        assert_eq!(p.top, 2);
        press(&mut p, "G");
        assert_eq!(p.top, p.doc.lines.len() - 22);
        press(&mut p, "j ");
        assert_eq!(p.top, p.doc.lines.len() - 22);
        press(&mut p, "<");
        assert_eq!(p.top, 0);
    }

    #[test]
    fn ctrl_c_drops_the_search_being_typed() {
        let (page, theme) = (tar(), Theme::default());
        let mut p = Pager::new(&page, &theme);
        p.layout(80, 24);
        press(&mut p, "/cpio");
        let step = p.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(step, Step::Go);
        assert_eq!(p.typing, None);
        assert!(p.hits.is_empty());
    }

    #[test]
    fn manwidth_sets_the_width_up_to_the_terminal() {
        let (page, theme) = (tar(), Theme::default());
        let mut p = Pager::new(&page, &theme);
        p.fixed = Some(60);
        p.layout(100, 24);
        assert_eq!(p.width, 60);
        p.layout(50, 24);
        assert_eq!(p.width, 50);
    }

    #[test]
    fn search_counts_and_cycles() {
        let (page, theme) = (tar(), Theme::default());
        let mut p = Pager::new(&page, &theme);
        p.layout(80, 24);
        press(&mut p, "/cpio\n");
        let n = p.hits.len();
        assert!(n > 2, "{n}");
        assert_eq!(p.current, 0);
        let h = p.hits[0];
        assert!(h.line >= p.top && h.line < p.top + p.rows);
        assert_eq!(&p.text[h.line][h.start..h.end].to_lowercase(), "cpio");
        assert!(screen(&p)[23].contains(&format!("/cpio 1 of {n}")));
        press(&mut p, "N");
        assert_eq!(p.current, n - 1);
        press(&mut p, "n");
        assert_eq!(p.current, 0);
        // a capital letter makes it exact
        press(&mut p, "/CPIO\n");
        assert!(p.hits.len() < n);
    }

    #[test]
    fn esc_clears_search_then_quits() {
        let (page, theme) = (tar(), Theme::default());
        let mut p = Pager::new(&page, &theme);
        p.layout(80, 24);
        press(&mut p, "/zzzz\n");
        assert!(screen(&p)[23].contains("/zzzz no matches"));
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(p.key(esc), Step::Go);
        assert!(p.query.is_empty());
        assert_eq!(p.key(esc), Step::Quit);
    }

    #[test]
    fn jumps_and_status() {
        let (page, theme) = (tar(), Theme::default());
        let mut p = Pager::new(&page, &theme);
        p.layout(80, 24);
        let s = screen(&p);
        assert!(s[22].chars().all(|c| c == '─'), "{}", s[22]);
        assert!(s[23].starts_with("  LORE  tar(1)"), "{}", s[23]);
        assert!(
            s[23].trim_end().ends_with(&format!(
                "e examples  o options  / search  q quit  {}%",
                22 * 100 / p.doc.lines.len()
            )),
            "{}",
            s[23]
        );

        press(&mut p, "o");
        assert!(p.text[p.top].starts_with(" Options ─"));
        assert!(screen(&p)[23].contains("tar(1) › Options"));
        press(&mut p, "e");
        assert!(p.text[p.top].starts_with(" Common ─"));
    }

    #[test]
    fn narrow_terminals_drop_hints_first() {
        let (page, theme) = (tar(), Theme::default());
        let mut p = Pager::new(&page, &theme);
        p.layout(40, 10);
        let (line, _) = p.status(40);
        let s = line_text(&line);
        assert_eq!(Span::raw(s.as_str()).width(), 40, "{s}");
        assert!(!s.contains("examples") && s.contains("q quit"), "{s}");
    }

    #[test]
    fn help_box_opens_and_closes() {
        let (page, theme) = (tar(), Theme::default());
        let mut p = Pager::new(&page, &theme);
        p.layout(80, 24);
        assert!(screen(&p)[23].contains("? help"));
        press(&mut p, "?");
        let s = screen(&p);
        assert!(
            s.iter().any(|l| l.contains("╭") && l.contains(" keys ")),
            "{s:#?}"
        );
        assert!(s.iter().any(|l| l.contains("space b  page down, up")));
        assert!(s.iter().any(|l| l.contains("? or Esc to close")));
        assert!(s[23].contains("? close  q quit"), "{}", s[23]);
        // keys under it don't scroll the page
        press(&mut p, "jj");
        assert_eq!(p.top, 0);
        press(&mut p, "?");
        assert!(!p.help);
        press(&mut p, "?");
        assert_eq!(
            p.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Step::Go
        );
        assert!(!p.help);
        press(&mut p, "?");
        assert_eq!(press(&mut p, "q"), Step::Quit);
    }

    #[test]
    fn help_box_fits_a_tiny_terminal() {
        let (page, theme) = (tar(), Theme::default());
        let mut p = Pager::new(&page, &theme);
        p.layout(20, 6);
        press(&mut p, "?");
        let mut t = Terminal::new(TestBackend::new(20, 6)).unwrap();
        t.draw(|f| p.draw(f)).unwrap();
    }

    #[test]
    fn resize_keeps_the_spot() {
        let (page, theme) = (tar(), Theme::default());
        let mut p = Pager::new(&page, &theme);
        p.layout(80, 24);
        press(&mut p, "o");
        let before = p.top as f64 / p.doc.lines.len() as f64;
        p.layout(60, 24);
        let after = p.top as f64 / p.doc.lines.len() as f64;
        assert!((before - after).abs() < 0.01, "{before} {after}");
    }
}
