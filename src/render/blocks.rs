//! paragraphs, code, lists and tables

use ratatui::text::Line;

use super::modes::mode_groups;
use super::text::{code_text, pad, str_width};
use super::{BODY, Paint, Renderer};
use crate::page::{Block, Item, List, ListKind, Run, Text, plain};

impl Renderer<'_> {
    pub(super) fn para(&mut self, t: &[Run], ind: usize) {
        self.gap();
        let lines = self.wrap(t, vec![pad(ind)], ind, self.width, None);
        self.out.extend(lines);
    }

    pub(super) fn literal(&mut self, lines: &[Text], ind: usize) {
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

    pub(super) fn blocks(&mut self, blocks: &[Block], ind: usize) {
        for b in blocks {
            self.block(b, ind);
        }
    }

    pub(super) fn block(&mut self, b: &Block, ind: usize) {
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

    pub(super) fn list(&mut self, l: &List, ind: usize) {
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
    pub(super) fn tag_item(&mut self, item: &Item, ind: usize) {
        self.gap();
        let lines = self.wrap(&item.tag, vec![pad(ind)], ind + BODY, self.width, None);
        self.out.extend(lines);
        self.tight = true;
        self.blocks(&item.body, ind + BODY);
        self.tight = false;
    }

    pub(super) fn table(&mut self, rows: &[Vec<Text>], ind: usize) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::tests::{strs, text};
    use crate::theme::Theme;

    #[test]
    fn a_short_rows_last_cell_runs_on() {
        let t = Theme::default();
        let mut r = Renderer::new(&t, 60);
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
}
