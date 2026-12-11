//! the Common block: EXAMPLES pulled up top and numbered

use ratatui::text::Line;

use super::text::{code_text, pad};
use super::{IND, Paint, Renderer};
use crate::page::{Block, Item, ListKind, Page, Run, Text, plain};

pub(super) struct Example {
    desc: Option<Text>,
    cmd: Vec<Text>,
    notes: Vec<Block>,
}

impl Example {
    fn new(desc: Option<&Text>, cmd: &[Text], notes: &[Block]) -> Self {
        Example {
            desc: desc.cloned(),
            cmd: cmd.to_vec(),
            notes: notes.to_vec(),
        }
    }
}

// pairs "what it does" with "the command". tar and ls write a sentence then a
// literal; find writes a tag list of command -> explanation
pub(super) fn examples(p: &Page) -> (Vec<Block>, Vec<Example>) {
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
                out.push(Example::new(Some(t), cmd, &[]));
            }
            Block::Literal(cmd) => out.push(Example::new(None, cmd, &[])),
            Block::List(l) if l.kind == ListKind::Tag => {
                for i in &l.items {
                    let (desc, notes) = match i.body.split_first() {
                        Some((Block::Para(t), rest)) => (Some(t), rest),
                        _ => (None, &i.body[..]),
                    };
                    out.push(Example::new(desc, std::slice::from_ref(&i.tag), notes));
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
            (Block::Literal(cmd), _) => out.push(Example::new(None, cmd, &[])),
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
        [Block::Para(t), Block::Literal(cmd), rest @ ..] => Some(Example::new(Some(t), cmd, rest)),
        [Block::Literal(cmd), rest @ ..] => Some(Example::new(None, cmd, rest)),
        _ => None,
    }
}

impl Renderer<'_> {
    pub(super) fn common(&mut self, intro: &[Block], examples: &[Example]) {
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
    use crate::render::{page, to_plain};
    use crate::theme::Theme;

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
}
