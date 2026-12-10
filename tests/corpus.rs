// runs the roff reader over every man page on this machine. slow and depends
// on what's installed, so it's opt-in:
//   cargo test --release --test corpus -- --ignored --nocapture

use std::collections::BTreeMap;
use std::panic;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use lore::locate::{ManPath, read_page};
use lore::roff::{self, Fonts, Line};
use lore::{man, mdoc};

// escapes `inline` knows. anything else after a `\` gets tallied
const KNOWN: &str = "\\eE-.'` ~0ta&|^)%:/,{}rudpzc\"#!?f([CNobZshvwlLDxXRHSABFgkmMnVY*$O";

// unknown escape letters and unknown `\(xx`/`\[name]` chars in one emitted line
fn problems(s: &str) -> (Vec<char>, Vec<String>) {
    let c: Vec<char> = s.chars().collect();
    let (mut escapes, mut specials) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i + 1 < c.len() {
        if c[i] != '\\' {
            i += 1;
            continue;
        }
        let e = c[i + 1];
        if !KNOWN.contains(e) {
            escapes.push(e);
        }
        let name = match e {
            '(' => Some(c[i + 2..(i + 4).min(c.len())].iter().collect::<String>()),
            '[' => c[i + 2..]
                .iter()
                .position(|&x| x == ']')
                .map(|p| c[i + 2..i + 2 + p].iter().collect()),
            _ => None,
        };
        if let Some(n) = name {
            let shown = if e == '(' {
                format!("\\({n}")
            } else {
                format!("\\[{n}]")
            };
            if roff::plain(&shown).contains('\u{FFFD}') {
                specials.push(shown);
            }
        }
        i += 2;
    }
    (escapes, specials)
}

fn pages() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in ManPath::from_system().dirs {
        let Ok(subs) = std::fs::read_dir(&dir) else {
            continue;
        };
        for sub in subs.flatten() {
            let name = sub.file_name();
            if !name.to_string_lossy().starts_with("man") {
                continue;
            }
            let Ok(files) = std::fs::read_dir(sub.path()) else {
                continue;
            };
            out.extend(files.flatten().map(|f| f.path()).filter(|p| p.is_file()));
        }
    }
    out.sort();
    out.dedup();
    out
}

#[test]
#[ignore]
fn every_page_on_this_machine() {
    let pages = pages();
    let (mut read_errors, mut panics) = (Vec::new(), Vec::new());
    // escape letter / char name -> (pages, first page)
    let mut unknown_escapes: BTreeMap<char, (usize, String)> = BTreeMap::new();
    let mut unknown_specials: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut slowest = (Duration::ZERO, PathBuf::new());
    let (mut mdoc_pages, mut empty_mdoc) = (0, Vec::new());
    let (mut man_pages, mut empty_man) = (0, Vec::new());
    let start = Instant::now();

    panic::set_hook(Box::new(|_| {}));
    for path in &pages {
        let src = match read_page(path) {
            Ok(s) => s.text,
            Err(e) => {
                read_errors.push(format!("{e:#}"));
                continue;
            }
        };
        let t = Instant::now();
        let result = panic::catch_unwind(|| {
            let lines = roff::read(&src);
            let is_mdoc = mdoc::detect(&lines);
            let page = if is_mdoc {
                mdoc::parse(&lines)
            } else {
                man::parse(&lines)
            };
            let mut fonts = Fonts::default();
            let mut emitted = Vec::new();
            for line in &lines {
                match line {
                    Line::Text(t) => {
                        roff::inline(t, &mut fonts);
                        emitted.push(t.clone());
                    }
                    Line::Request { args, .. } => {
                        for a in args {
                            roff::plain(a);
                            emitted.push(a.clone());
                        }
                    }
                }
            }
            (emitted, page, is_mdoc)
        });
        let took = t.elapsed();
        if took > slowest.0 {
            slowest = (took, path.clone());
        }
        let Ok((emitted, p, is_mdoc)) = result else {
            panics.push(path.display().to_string());
            continue;
        };
        // parsed, but nothing came out: a sign the parser lost the plot
        let empty = p.name.is_empty() || p.sections.iter().all(|s| s.blocks.is_empty());
        let (count, bad) = if is_mdoc {
            (&mut mdoc_pages, &mut empty_mdoc)
        } else {
            (&mut man_pages, &mut empty_man)
        };
        *count += 1;
        if empty {
            bad.push(path.display().to_string());
        }

        let (mut esc, mut spec) = (Vec::new(), Vec::new());
        for line in &emitted {
            let (e, s) = problems(line);
            esc.extend(e);
            spec.extend(s);
        }
        esc.sort();
        esc.dedup();
        spec.sort();
        spec.dedup();
        for e in esc {
            let entry = unknown_escapes.entry(e).or_insert((0, String::new()));
            entry.0 += 1;
            if entry.1.is_empty() {
                entry.1 = path.display().to_string();
            }
        }
        for s in spec {
            let entry = unknown_specials.entry(s).or_insert((0, String::new()));
            entry.0 += 1;
            if entry.1.is_empty() {
                entry.1 = path.display().to_string();
            }
        }
    }
    let _ = panic::take_hook();

    println!("\n{} pages in {:.1?}", pages.len(), start.elapsed());
    println!("slowest: {:.1?} {}", slowest.0, slowest.1.display());
    println!("read errors: {}", read_errors.len());
    for e in read_errors.iter().take(5) {
        println!("  {e}");
    }
    println!(
        "mdoc pages: {mdoc_pages}, parsed to nothing: {}",
        empty_mdoc.len()
    );
    for p in empty_mdoc.iter().take(10) {
        println!("  {p}");
    }
    println!(
        "man(7) pages: {man_pages}, parsed to nothing: {}",
        empty_man.len()
    );
    for p in empty_man.iter().take(15) {
        println!("  {p}");
    }
    println!("panics: {}", panics.len());
    for p in panics.iter().take(10) {
        println!("  {p}");
    }
    println!("unknown escapes: {}", unknown_escapes.len());
    for (e, (n, page)) in &unknown_escapes {
        println!("  \\{e}  {n} pages, e.g. {page}");
    }
    println!("unknown special chars: {}", unknown_specials.len());
    for (s, (n, page)) in &unknown_specials {
        println!("  {s}  {n} pages, e.g. {page}");
    }
    assert!(
        panics.is_empty(),
        "the reader panicked on {} pages",
        panics.len()
    );
}
