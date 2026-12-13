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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub text: Color,    // key hints
    pub base: Color,    // text on the badge and the current hit
    pub name: Color,    // page and command names
    pub title: Color,   // section names, the badge, types
    pub heading: Color, // subheadings, option groups
    pub label: Color,   // usage label, refs, links, functions
    pub muted: Color,   // source line, counts, hints, see also
    pub border: Color,  // rules and boxes
    pub number: Color,  // example numbers, literals
    pub code: Color,    // example commands, mono text
    pub flag: Color,
    pub arg: Color,
    pub path: Color,
    pub env: Color,
    pub hit: Color,     // search hit background
    pub current: Color, // current hit background
}

impl Palette {
    pub const SLOTS: [&str; 16] = [
        "text", "base", "name", "title", "heading", "label", "muted", "border", "number", "code",
        "flag", "arg", "path", "env", "hit", "current",
    ];

    pub fn slot_mut(&mut self, slot: &str) -> Option<&mut Color> {
        Some(match slot {
            "text" => &mut self.text,
            "base" => &mut self.base,
            "name" => &mut self.name,
            "title" => &mut self.title,
            "heading" => &mut self.heading,
            "label" => &mut self.label,
            "muted" => &mut self.muted,
            "border" => &mut self.border,
            "number" => &mut self.number,
            "code" => &mut self.code,
            "flag" => &mut self.flag,
            "arg" => &mut self.arg,
            "path" => &mut self.path,
            "env" => &mut self.env,
            "hit" => &mut self.hit,
            "current" => &mut self.current,
            _ => return None,
        })
    }

    pub fn theme(&self) -> Theme {
        let fg = |c| Look::new().fg(c);
        let bold = Look::new().add_modifier(Modifier::BOLD);
        let italic = Look::new().add_modifier(Modifier::ITALIC);
        let looks = [
            (Paint::Name, fg(self.name).add_modifier(Modifier::BOLD)),
            (Paint::Title, fg(self.title).add_modifier(Modifier::BOLD)),
            (
                Paint::Heading,
                fg(self.heading).add_modifier(Modifier::BOLD),
            ),
            (Paint::Border, fg(self.border)),
            (Paint::Label, fg(self.label)),
            (Paint::Muted, fg(self.muted)),
            (Paint::Number, fg(self.number)),
            (Paint::Code, fg(self.code)),
            (
                Paint::Badge,
                Look::new()
                    .fg(self.base)
                    .bg(self.title)
                    .add_modifier(Modifier::BOLD),
            ),
            (Paint::Key, fg(self.text).add_modifier(Modifier::BOLD)),
            (Paint::Match, Look::new().bg(self.hit)),
            (Paint::Current, Look::new().fg(self.base).bg(self.current)),
            (Paint::Text(Style::Bold), bold),
            (Paint::Text(Style::Italic), italic),
            (Paint::Text(Style::Mono), fg(self.code)),
            (Paint::Text(Style::Cmd), fg(self.name)),
            (Paint::Text(Style::Flag), fg(self.flag)),
            (Paint::Text(Style::Arg), fg(self.arg)),
            (Paint::Text(Style::Path), fg(self.path)),
            (Paint::Text(Style::Env), fg(self.env)),
            (Paint::Text(Style::Literal), fg(self.number)),
            (Paint::Text(Style::Emphasis), italic),
            (Paint::Text(Style::Strong), bold),
            (Paint::Text(Style::Ref), fg(self.label)),
            (
                Paint::Text(Style::Link),
                fg(self.label).add_modifier(Modifier::UNDERLINED),
            ),
            (Paint::Text(Style::Func), fg(self.label)),
            (Paint::Text(Style::Type), fg(self.title)),
        ];
        Theme {
            looks: looks.into_iter().collect(),
        }
    }
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

// https://catppuccin.com/palette
pub const CATPPUCCIN_MOCHA: Palette = Palette {
    text: rgb(0xcdd6f4),
    base: rgb(0x1e1e2e),
    name: rgb(0xf5c2e7),    // pink
    title: rgb(0xcba6f7),   // mauve
    heading: rgb(0xb4befe), // lavender
    label: rgb(0x89b4fa),   // blue
    muted: rgb(0x7f849c),   // overlay1
    border: rgb(0x45475a),  // surface1
    number: rgb(0xfab387),  // peach
    code: rgb(0xa6e3a1),    // green
    flag: rgb(0xf9e2af),    // yellow
    arg: rgb(0x94e2d5),     // teal
    path: rgb(0xf5e0dc),    // rosewater
    env: rgb(0x89dceb),     // sky
    hit: rgb(0x585b70),     // surface2
    current: rgb(0xf9e2af), // yellow
};

pub const CATPPUCCIN_LATTE: Palette = Palette {
    text: rgb(0x4c4f69),
    base: rgb(0xeff1f5),
    name: rgb(0xea76cb),
    title: rgb(0x8839ef),
    heading: rgb(0x7287fd),
    label: rgb(0x1e66f5),
    muted: rgb(0x8c8fa1),
    border: rgb(0xbcc0cc),
    number: rgb(0xfe640b),
    code: rgb(0x40a02b),
    flag: rgb(0xdf8e1d),
    arg: rgb(0x179299),
    path: rgb(0xdc8a78),
    env: rgb(0x04a5e5),
    hit: rgb(0xacb0be),
    current: rgb(0xdf8e1d),
};

// https://rosepinetheme.com/palette
pub const ROSE_PINE: Palette = Palette {
    text: rgb(0xe0def4),
    base: rgb(0x191724),
    name: rgb(0xebbcba),    // rose
    title: rgb(0xc4a7e7),   // iris
    heading: rgb(0xc4a7e7), // iris
    label: rgb(0x9ccfd8),   // foam
    muted: rgb(0x6e6a86),
    border: rgb(0x403d52),  // highlight med
    number: rgb(0xeb6f92),  // love
    code: rgb(0x9ccfd8),    // foam
    flag: rgb(0xf6c177),    // gold
    arg: rgb(0xc4a7e7),     // iris
    path: rgb(0x908caa),    // subtle
    env: rgb(0x31748f),     // pine
    hit: rgb(0x524f67),     // highlight high
    current: rgb(0xf6c177), // gold
};

pub const ROSE_PINE_DAWN: Palette = Palette {
    text: rgb(0x575279),
    base: rgb(0xfaf4ed),
    name: rgb(0xd7827e),
    title: rgb(0x907aa9),
    heading: rgb(0x907aa9),
    label: rgb(0x56949f),
    muted: rgb(0x9893a5),
    border: rgb(0xdfdad9),
    number: rgb(0xb4637a),
    code: rgb(0x56949f),
    flag: rgb(0xea9d34),
    arg: rgb(0x907aa9),
    path: rgb(0x797593),
    env: rgb(0x286983),
    hit: rgb(0xcecacd),
    current: rgb(0xea9d34),
};

// https://github.com/folke/tokyonight.nvim, night
pub const TOKYO_NIGHT: Palette = Palette {
    text: rgb(0xc0caf5),
    base: rgb(0x1a1b26),
    name: rgb(0xbb9af7),    // magenta
    title: rgb(0x7aa2f7),   // blue
    heading: rgb(0x7dcfff), // cyan
    label: rgb(0x7aa2f7),   // blue
    muted: rgb(0x565f89),   // comment
    border: rgb(0x3b4261),  // fg gutter
    number: rgb(0xff9e64),  // orange
    code: rgb(0x9ece6a),    // green
    flag: rgb(0xe0af68),    // yellow
    arg: rgb(0x73daca),     // green1
    path: rgb(0x2ac3de),    // blue1
    env: rgb(0x7dcfff),     // cyan
    hit: rgb(0x414868),     // terminal black
    current: rgb(0xe0af68), // yellow
};

// https://github.com/morhetz/gruvbox, dark
pub const GRUVBOX: Palette = Palette {
    text: rgb(0xebdbb2),
    base: rgb(0x282828),
    name: rgb(0xfb4934),    // red
    title: rgb(0xd3869b),   // purple
    heading: rgb(0xfabd2f), // yellow
    label: rgb(0x83a598),   // blue
    muted: rgb(0x928374),   // gray
    border: rgb(0x504945),  // bg2
    number: rgb(0xfe8019),  // orange
    code: rgb(0xb8bb26),    // green
    flag: rgb(0xfabd2f),    // yellow
    arg: rgb(0x8ec07c),     // aqua
    path: rgb(0xd5c4a1),    // fg2
    env: rgb(0x83a598),     // blue
    hit: rgb(0x665c54),     // bg3
    current: rgb(0xfabd2f), // yellow
};

// https://www.nordtheme.com/docs/colors-and-palettes
pub const NORD: Palette = Palette {
    text: rgb(0xeceff4),    // nord6
    base: rgb(0x2e3440),    // nord0
    name: rgb(0x88c0d0),    // nord8
    title: rgb(0xb48ead),   // nord15
    heading: rgb(0x81a1c1), // nord9
    label: rgb(0x81a1c1),   // nord9
    muted: rgb(0x7b88a1),
    border: rgb(0x434c5e),  // nord2
    number: rgb(0xd08770),  // nord12
    code: rgb(0xa3be8c),    // nord14
    flag: rgb(0xebcb8b),    // nord13
    arg: rgb(0x8fbcbb),     // nord7
    path: rgb(0xd8dee9),    // nord4
    env: rgb(0x5e81ac),     // nord10
    hit: rgb(0x4c566a),     // nord3
    current: rgb(0xebcb8b), // nord13
};

// the terminal's own 16 colours, so its theme shows through
pub const ANSI: Palette = Palette {
    text: Color::Reset,
    base: Color::Black,
    name: Color::Magenta,
    title: Color::Magenta,
    heading: Color::Blue,
    label: Color::Blue,
    muted: Color::DarkGray,
    border: Color::DarkGray,
    number: Color::Red,
    code: Color::Green,
    flag: Color::Yellow,
    arg: Color::Cyan,
    path: Color::Reset,
    env: Color::Cyan,
    hit: Color::DarkGray,
    current: Color::Yellow,
};

const THEMES: &[(&str, Option<Palette>)] = &[
    ("catppuccin-mocha", Some(CATPPUCCIN_MOCHA)),
    ("catppuccin-latte", Some(CATPPUCCIN_LATTE)),
    ("rose-pine", Some(ROSE_PINE)),
    ("rose-pine-dawn", Some(ROSE_PINE_DAWN)),
    ("tokyo-night", Some(TOKYO_NIGHT)),
    ("gruvbox", Some(GRUVBOX)),
    ("nord", Some(NORD)),
    ("ansi", Some(ANSI)),
    ("none", None),
];

pub fn names() -> impl Iterator<Item = &'static str> {
    THEMES.iter().map(|(n, _)| *n)
}

// none for `none`
fn palette(name: &str) -> Option<Palette> {
    THEMES
        .iter()
        .find(|(n, _)| *n == name)
        .and_then(|(_, p)| *p)
}

/// no colours at all. the pager still needs its search hits and badge to
/// show, so those get reverse video and underline, which NO_COLOR allows
fn no_color() -> Theme {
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

/// `NO_COLOR` set and not empty, see https://no-color.org
pub fn no_color_env() -> bool {
    std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
}

/// `--theme` wins, then `NO_COLOR`, then the config file's theme.
/// `colors` changes slots of whichever theme that gives
pub fn pick(
    flag: Option<&str>,
    no_color_env: bool,
    config: Option<&str>,
    colors: &[(String, Color)],
) -> Theme {
    let name = flag
        .or(no_color_env.then_some("none"))
        .or(config)
        .unwrap_or(THEMES[0].0);
    let Some(mut p) = palette(name) else {
        return no_color();
    };
    for (slot, c) in colors {
        if let Some(s) = p.slot_mut(slot) {
            *s = *c;
        }
    }
    p.theme()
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

    #[test]
    fn every_theme_tells_hits_apart() {
        for name in names() {
            let t = pick(Some(name), false, None, &[]);
            assert_ne!(t.look(Paint::Match), t.look(Paint::Current), "{name}");
            assert_ne!(t.look(Paint::Badge), Look::default(), "{name}");
        }
    }

    // the struct literal won't build if a field is missing, so a field left
    // out of SLOTS or slot_mut stays mocha's and the compare fails
    #[test]
    fn every_slot_has_a_place() {
        let r = Color::Red;
        let mut p = CATPPUCCIN_MOCHA;
        for slot in Palette::SLOTS {
            *p.slot_mut(slot).unwrap() = r;
        }
        let all_red = Palette {
            text: r,
            base: r,
            name: r,
            title: r,
            heading: r,
            label: r,
            muted: r,
            border: r,
            number: r,
            code: r,
            flag: r,
            arg: r,
            path: r,
            env: r,
            hit: r,
            current: r,
        };
        assert_eq!(p, all_red);
        assert_eq!(p.slot_mut("nope"), None);
    }

    #[test]
    fn flag_then_no_color_then_config() {
        let mocha = CATPPUCCIN_MOCHA.theme();
        let nord = NORD.theme();
        assert_eq!(pick(None, false, None, &[]).looks, mocha.looks);
        assert_eq!(pick(None, false, Some("nord"), &[]).looks, nord.looks);
        assert_eq!(pick(None, true, Some("nord"), &[]).looks, no_color().looks);
        assert_eq!(
            pick(Some("nord"), true, Some("gruvbox"), &[]).looks,
            nord.looks
        );
    }

    #[test]
    fn colors_change_slots() {
        let t = pick(None, false, Some("nord"), &[("flag".into(), Color::Red)]);
        assert_eq!(t.look(Paint::Text(Style::Flag)).fg, Some(Color::Red));
        assert_eq!(t.look(Paint::Name), NORD.theme().look(Paint::Name));
        // no colours stays no colours
        let t = pick(Some("none"), false, None, &[("flag".into(), Color::Red)]);
        assert_eq!(t.looks, no_color().looks);
    }

    #[test]
    fn mocha_is_first() {
        assert_eq!(names().next(), Some("catppuccin-mocha"));
        assert_eq!(THEMES[0].1, Some(CATPPUCCIN_MOCHA));
    }
}
