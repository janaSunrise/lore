//! built-in colours. catppuccin mocha is the default.

use std::collections::HashMap;

use ratatui::style::{Color, Modifier, Style as Look};

use crate::page::Style;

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

// https://catppuccin.com/palette, mocha
const PINK: Color = Color::Rgb(0xf5, 0xc2, 0xe7);
const MAUVE: Color = Color::Rgb(0xcb, 0xa6, 0xf7);
const PEACH: Color = Color::Rgb(0xfa, 0xb3, 0x87);
const YELLOW: Color = Color::Rgb(0xf9, 0xe2, 0xaf);
const GREEN: Color = Color::Rgb(0xa6, 0xe3, 0xa1);
const TEAL: Color = Color::Rgb(0x94, 0xe2, 0xd5);
const SKY: Color = Color::Rgb(0x89, 0xdc, 0xeb);
const BLUE: Color = Color::Rgb(0x89, 0xb4, 0xfa);
const LAVENDER: Color = Color::Rgb(0xb4, 0xbe, 0xfe);
const ROSEWATER: Color = Color::Rgb(0xf5, 0xe0, 0xdc);
const TEXT: Color = Color::Rgb(0xcd, 0xd6, 0xf4);
const OVERLAY1: Color = Color::Rgb(0x7f, 0x84, 0x9c);
const SURFACE2: Color = Color::Rgb(0x58, 0x5b, 0x70);
const SURFACE1: Color = Color::Rgb(0x45, 0x47, 0x5a);
const BASE: Color = Color::Rgb(0x1e, 0x1e, 0x2e);

pub fn mocha() -> Theme {
    let fg = |c| Look::new().fg(c);
    let bold = Look::new().add_modifier(Modifier::BOLD);
    let italic = Look::new().add_modifier(Modifier::ITALIC);
    let looks = [
        (Paint::Name, fg(PINK).add_modifier(Modifier::BOLD)),
        (Paint::Title, fg(MAUVE).add_modifier(Modifier::BOLD)),
        (Paint::Heading, fg(LAVENDER).add_modifier(Modifier::BOLD)),
        (Paint::Border, fg(SURFACE1)),
        (Paint::Label, fg(BLUE)),
        (Paint::Muted, fg(OVERLAY1)),
        (Paint::Number, fg(PEACH)),
        (Paint::Code, fg(GREEN)),
        (
            Paint::Badge,
            Look::new().fg(BASE).bg(MAUVE).add_modifier(Modifier::BOLD),
        ),
        (Paint::Key, fg(TEXT).add_modifier(Modifier::BOLD)),
        (Paint::Match, Look::new().bg(SURFACE2)),
        (Paint::Current, Look::new().fg(BASE).bg(YELLOW)),
        (Paint::Text(Style::Bold), bold),
        (Paint::Text(Style::Italic), italic),
        (Paint::Text(Style::Mono), fg(GREEN)),
        (Paint::Text(Style::Cmd), fg(PINK)),
        (Paint::Text(Style::Flag), fg(YELLOW)),
        (Paint::Text(Style::Arg), fg(TEAL)),
        (Paint::Text(Style::Path), fg(ROSEWATER)),
        (Paint::Text(Style::Env), fg(SKY)),
        (Paint::Text(Style::Literal), fg(PEACH)),
        (Paint::Text(Style::Emphasis), italic),
        (Paint::Text(Style::Strong), bold),
        (Paint::Text(Style::Ref), fg(BLUE)),
        (
            Paint::Text(Style::Link),
            fg(BLUE).add_modifier(Modifier::UNDERLINED),
        ),
        (Paint::Text(Style::Func), fg(BLUE)),
        (Paint::Text(Style::Type), fg(MAUVE)),
    ];
    Theme {
        looks: looks.into_iter().collect(),
    }
}

/// no colours at all. the pager still needs its search hits and badge to
/// show, so those get reverse video and underline, which NO_COLOR allows
pub fn no_color() -> Theme {
    let reversed = Look::new().add_modifier(Modifier::REVERSED);
    let looks = [
        (Paint::Badge, reversed.add_modifier(Modifier::BOLD)),
        (Paint::Match, Look::new().add_modifier(Modifier::UNDERLINED)),
        (Paint::Current, reversed),
    ];
    Theme {
        looks: looks.into_iter().collect(),
    }
}

/// `NO_COLOR` set (and not empty) means no colours, see https://no-color.org
pub fn pick() -> Theme {
    match std::env::var_os("NO_COLOR") {
        Some(v) if !v.is_empty() => no_color(),
        _ => mocha(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_color_has_no_colours_but_shows_search_hits() {
        let t = no_color();
        assert!(t.looks.values().all(|l| l.fg.is_none() && l.bg.is_none()));
        for p in [Paint::Match, Paint::Current, Paint::Badge] {
            assert_ne!(t.look(p), Look::default(), "{p:?}");
        }
        assert_ne!(t.look(Paint::Match), t.look(Paint::Current));
    }
}
