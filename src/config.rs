//! the config file. every key is optional and a missing file is fine.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use ratatui::style::Color;
use serde::Deserialize;
use toml::Spanned;

use crate::theme::{self, Palette};

#[derive(Debug, Default, PartialEq)]
pub struct Config {
    pub theme: Option<String>,
    // slot -> colour, on top of the theme
    pub colors: Vec<(String, Color)>,
    pub width: Option<usize>,
    pub dirs: Vec<PathBuf>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Raw {
    theme: Option<Spanned<String>>,
    colors: BTreeMap<Spanned<String>, Spanned<String>>,
    pager: RawPager,
    pages: RawPages,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawPager {
    width: Option<Spanned<usize>>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawPages {
    dirs: Vec<String>,
}

/// reads `LORE_CONFIG`, else `$XDG_CONFIG_HOME/lore/config.toml`, else
/// `~/.config/lore/config.toml`. only a file named in `LORE_CONFIG` has to exist
pub fn load() -> Result<Config> {
    let var = |k| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let home = var("HOME");
    let (path, named) = match var("LORE_CONFIG") {
        Some(p) => (p, true),
        None => {
            let base = var("XDG_CONFIG_HOME")
                .filter(|p| p.is_absolute())
                .or_else(|| Some(home.as_ref()?.join(".config")));
            let Some(base) = base else {
                return Ok(Config::default());
            };
            (base.join("lore/config.toml"), false)
        }
    };
    let text = match fs::read_to_string(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound && !named => return Ok(Config::default()),
        r => r.with_context(|| format!("can't read {}", path.display()))?,
    };
    parse(&text, home.as_deref()).with_context(|| path.display().to_string())
}

pub fn parse(text: &str, home: Option<&Path>) -> Result<Config> {
    let at = |span: Range<usize>, msg: String| {
        let before = &text.as_bytes()[..span.start.min(text.len())];
        let line = before.iter().filter(|b| **b == b'\n').count() + 1;
        anyhow!("line {line}: {msg}")
    };
    let raw: Raw = toml::from_str(text).map_err(|e| match e.span() {
        Some(s) => at(s, e.message().to_string()),
        None => anyhow!("{}", e.message()),
    })?;

    if let Some(t) = &raw.theme
        && !theme::names().any(|n| n == t.as_ref())
    {
        let all = theme::names().collect::<Vec<_>>().join(", ");
        return Err(at(
            t.span(),
            format!("no theme {:?}, try one of {all}", t.as_ref()),
        ));
    }
    let mut colors = Vec::new();
    for (slot, value) in raw.colors {
        if !Palette::SLOTS.contains(&slot.as_ref().as_str()) {
            let all = Palette::SLOTS.join(", ");
            return Err(at(
                slot.span(),
                format!("no colour slot {:?}, try one of {all}", slot.as_ref()),
            ));
        }
        let color = value.as_ref().parse().map_err(|_| {
            at(
                value.span(),
                format!(
                    "{:?} isn't a colour, use #rrggbb or a name like yellow",
                    value.as_ref()
                ),
            )
        })?;
        colors.push((slot.into_inner(), color));
    }
    if let Some(w) = &raw.pager.width
        && *w.as_ref() == 0
    {
        return Err(at(w.span(), "width has to be more than 0".into()));
    }
    let dirs = raw
        .pages
        .dirs
        .into_iter()
        .map(|d| match (d.strip_prefix("~/"), home) {
            (Some(rest), Some(h)) => h.join(rest),
            _ => PathBuf::from(d),
        })
        .collect();
    Ok(Config {
        theme: raw.theme.map(Spanned::into_inner),
        colors,
        width: raw.pager.width.map(Spanned::into_inner),
        dirs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(text: &str) -> String {
        format!("{:#}", parse(text, None).unwrap_err())
    }

    #[test]
    fn reads_everything() {
        let text = r##"
theme = "nord"

[colors]
heading = "#7dcfff"
flag = "yellow"

[pager]
width = 90

[pages]
dirs = ["~/.local/man", "/opt/man"]
"##;
        let cfg = parse(text, Some(Path::new("/home/me"))).unwrap();
        assert_eq!(
            cfg,
            Config {
                theme: Some("nord".into()),
                colors: vec![
                    ("flag".into(), Color::Yellow),
                    ("heading".into(), Color::Rgb(0x7d, 0xcf, 0xff)),
                ],
                width: Some(90),
                dirs: vec!["/home/me/.local/man".into(), "/opt/man".into()],
            }
        );
    }

    #[test]
    fn empty_is_default() {
        assert_eq!(parse("", None).unwrap(), Config::default());
    }

    #[test]
    fn mistakes_name_the_line() {
        assert!(err("\n\nheding = 1").starts_with("line 3: unknown field `heding`"));
        assert!(err("[colors]\nheding = \"red\"").starts_with("line 2: no colour slot \"heding\""));
        assert!(err("[colors]\nflag = \"#12\"").starts_with("line 2: \"#12\" isn't a colour"));
        assert!(err("theme = \"nope\"").starts_with("line 1: no theme \"nope\""));
        assert!(err("[pager]\nwidth = 0").starts_with("line 2: width has to be"));
        assert!(err("[pager]\nwidth = \"wide\"").starts_with("line 2: "));
        assert!(err("theme = ").starts_with("line 1: "));
        assert!(err("# café\n\nthme = 1").starts_with("line 3: "));
    }
}
