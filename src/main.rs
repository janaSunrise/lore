mod locate;

use std::io::{self, Write};
use std::process::ExitCode;

use anyhow::{Result, anyhow, bail};
use clap::Parser;

use locate::{ManPath, Query, read_page};

#[derive(Parser)]
#[command(version)]
struct Cli {
    /// page to show: `tar`, `3 printf`, `printf(3)` or a file path
    #[arg(value_name = "PAGE", num_args = 1..=2, required = true)]
    page: Vec<String>,

    /// print where the page lives instead of showing it
    #[arg(short = 'w', long = "where")]
    where_: bool,

    /// print the raw roff source
    #[arg(long)]
    source: bool,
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
    if cli.source {
        return emit(&source.text);
    }
    bail!("rendering isn't built yet. use -w to print where the page is, or --source to print it")
}

// a closed pipe (`lore --source tar | head`) isn't an error
fn emit(text: &str) -> Result<()> {
    match io::stdout().lock().write_all(text.as_bytes()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}
