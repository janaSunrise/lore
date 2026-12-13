use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use clap::Parser;
use clap::builder::PossibleValuesParser;

use lore::locate::{ManPath, Query, read_page};
use lore::{config, pager, render, theme};

#[derive(Parser)]
#[command(version)]
struct Cli {
    /// page to show: `tar`, `3 printf`, `printf(3)` or a file path
    #[arg(value_name = "PAGE", num_args = 1..=2, required = true)]
    page: Vec<String>,

    /// print where the page lives instead of showing it
    #[arg(short = 'w', long = "where")]
    where_: bool,

    /// print the whole page instead of opening the pager
    #[arg(long)]
    plain: bool,

    /// colours to use
    #[arg(long, value_name = "NAME", value_parser = PossibleValuesParser::new(theme::names()))]
    theme: Option<String>,
}

fn main() -> ExitCode {
    match run(&Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lore: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<()> {
    let cfg = config::load()?;
    let path = match Query::parse(&cli.page)? {
        Query::File(path) => path,
        Query::Name { name, section } => ManPath::from_system(cfg.dirs)
            .find(&name, section.as_deref())
            .ok_or_else(|| match &section {
                Some(s) => anyhow!("no manual entry for {name} in section {s}"),
                None => anyhow!("no manual entry for {name}"),
            })?,
    };

    let source = read_page(&path)?;
    if cli.where_ {
        // like `man -w`: print the real page, not the .so stub pointing at it
        return emit(&format!("{}\n", source.path.display()));
    }
    let page = lore::parse(&source.text);
    // the theme already said whether there are colours. crossterm would
    // drop them on NO_COLOR even when --theme asks for them
    crossterm::style::force_color_output(true);
    let theme = theme::pick(
        cli.theme.as_deref(),
        theme::no_color_env(),
        cfg.theme.as_deref(),
        &cfg.colors,
    );
    let max = cfg.width.unwrap_or(pager::MAX_WIDTH);
    let tty = io::stdout().is_terminal();
    if tty && !cli.plain {
        let want = env_width("MANWIDTH").unwrap_or(max);
        return Ok(pager::run(&page, &theme, want)?);
    }
    let doc = render::page(&page, width(max), &theme);

    // colours only when a person is looking. a pipe gets plain text
    emit(&if tty {
        render::to_ansi(&doc.lines)
    } else {
        render::to_plain(&doc.lines)
    })
}

fn env_width(v: &str) -> Option<usize> {
    std::env::var(v).ok()?.parse().ok()
}

// MANWIDTH wins like in man, then the terminal up to `max`, then COLUMNS,
// then 80
fn width(max: usize) -> usize {
    if let Some(w) = env_width("MANWIDTH") {
        return w;
    }
    if io::stdout().is_terminal()
        && let Ok((cols, _)) = crossterm::terminal::size()
    {
        return (cols as usize).min(max);
    }
    env_width("COLUMNS").unwrap_or(80)
}

// a closed pipe (`lore -w tar | head`) isn't an error
fn emit(text: &str) -> Result<()> {
    match io::stdout().lock().write_all(text.as_bytes()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}
