// parses and renders every man page on this machine. slow and depends on what's
// installed, so it's opt-in:
//   cargo test --release --test corpus -- --ignored --nocapture

use std::panic;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use lore::locate::{ManPath, read_page};

fn pages() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in ManPath::from_system(Vec::new()).dirs {
        let Ok(subs) = std::fs::read_dir(&dir) else {
            continue;
        };
        for sub in subs.flatten() {
            if !sub.file_name().to_string_lossy().starts_with("man") {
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
    let (mut read_errors, mut panics, mut empty) = (0, Vec::new(), Vec::new());
    let mut slowest = (Duration::ZERO, PathBuf::new());
    let start = Instant::now();

    panic::set_hook(Box::new(|_| {}));
    for path in &pages {
        let Ok(src) = read_page(path) else {
            read_errors += 1;
            continue;
        };
        let t = Instant::now();
        let result = panic::catch_unwind(|| {
            let page = lore::parse(&src.text);
            lore::render::page(&page, 80, &lore::theme::Theme::default());
            page
        });
        if t.elapsed() > slowest.0 {
            slowest = (t.elapsed(), path.clone());
        }
        match result {
            Err(_) => panics.push(path.display().to_string()),
            // parsed, but nothing came out: a sign the parser lost the plot
            Ok(p) if p.name.is_empty() || p.sections.iter().all(|s| s.blocks.is_empty()) => {
                empty.push(path.display().to_string())
            }
            Ok(_) => {}
        }
    }
    let _ = panic::take_hook();

    println!("{} pages in {:.1?}", pages.len(), start.elapsed());
    println!("slowest: {:.1?} {}", slowest.0, slowest.1.display());
    println!("unreadable: {read_errors}");
    println!("parsed to nothing: {}", empty.len());
    for p in empty.iter().take(30) {
        println!("  {p}");
    }
    println!("panics: {}", panics.len());
    for p in &panics {
        println!("  {p}");
    }
    assert!(panics.is_empty());
}
