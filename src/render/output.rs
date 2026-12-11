//! a rendered page out to a string: with colour codes, or plain

use ratatui::style::{Color, Modifier, Style as Look};
use ratatui::text::Line;

use super::text::line_text;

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
