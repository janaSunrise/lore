use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use clap::Parser;

use lore::locate::{ManPath, Query, read_page};
use lore::render;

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
    let path = match Query::parse(&cli.page)? {
        Query::File(path) => path,
        Query::Name { name, section } => ManPath::from_system()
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
    // no pager yet, so everything prints plain. `--plain` keeps it that way later
    let _ = cli.plain;
    let page = lore::parse(&source.text);
    let lines = render::page(&page, width(), &render::Theme::default());
    emit(&render::to_plain(&lines))
}

// longest line we'll lay out on a wide terminal; past this, text gets hard to read
const MAX_WIDTH: usize = 100;

// MANWIDTH wins like in man, then the terminal, then COLUMNS, then 80
fn width() -> usize {
    let env = |v: &str| std::env::var(v).ok()?.parse::<usize>().ok();
    if let Some(w) = env("MANWIDTH") {
        return w;
    }
    if io::stdout().is_terminal()
        && let Ok((cols, _)) = crossterm::terminal::size()
    {
        return (cols as usize).min(MAX_WIDTH);
    }
    env("COLUMNS").unwrap_or(80)
}

// a closed pipe (`lore -w tar | head`) isn't an error
fn emit(text: &str) -> Result<()> {
    match io::stdout().lock().write_all(text.as_bytes()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}
