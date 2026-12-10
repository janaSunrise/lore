// the man(7) parser against real pages: git (docbook) and config_data (pod2man).
// expected strings were checked against mandoc's rendering of the same files

use lore::page::{Block, ListKind, Page, plain};

fn parse(name: &str) -> Page {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert!(
        !lore::mdoc::detect(&lore::roff::read(&src)),
        "{name} should be man(7)"
    );
    lore::parse(&src)
}

fn first_list<'a>(p: &'a Page, section: &str) -> &'a lore::page::List {
    p.section(section)
        .unwrap_or_else(|| panic!("no {section}"))
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::List(l) => Some(l),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no list in {section}"))
}

#[test]
fn git_header() {
    let p = parse("git.1");
    assert_eq!(p.name, "git");
    assert_eq!(p.section, "1");
    assert_eq!(p.description, "the stupid content tracker");
    assert_eq!(p.date.as_deref(), Some("2026-10-17"));
    assert_eq!(p.source.as_deref(), Some("Git 2.56.1"));
    assert_eq!(p.manual.as_deref(), Some("Git Manual"));
}

#[test]
fn git_synopsis() {
    let syn: Vec<String> = parse("git.1").synopsis().iter().map(|t| plain(t)).collect();
    assert_eq!(syn.len(), 6);
    assert_eq!(
        syn[0],
        "git [-v | --version] [-h | --help] [-C <path>] [-c <name>=<value>]"
    );
    assert_eq!(syn[5], "    <command> [<args>]");
}

#[test]
fn git_options_become_a_list() {
    let p = parse("git.1");
    let l = first_list(&p, "OPTIONS");
    assert_eq!(l.kind, ListKind::Tag);
    let tags: Vec<String> = l.items.iter().map(|i| plain(&i.tag)).collect();
    assert_eq!(
        &tags[..4],
        [
            "-v, --version",
            "-h, --help",
            "-C <path>",
            "-c <name>=<value>"
        ]
    );
    assert!(tags.iter().any(|t| t == "--exec-path[=<path>]"));
    let Block::Para(body) = &l.items[0].body[0] else {
        panic!()
    };
    assert_eq!(
        plain(body),
        "Prints the Git suite version that the git program came from."
    );
}

#[test]
fn git_commands_and_subsections() {
    let p = parse("git.1");
    let s = p
        .section("HIGH-LEVEL COMMANDS (PORCELAIN)")
        .expect("section");
    assert!(
        s.blocks
            .iter()
            .any(|b| matches!(b, Block::Heading(t) if plain(t) == "Main porcelain commands"))
    );
    let l = first_list(&p, "HIGH-LEVEL COMMANDS (PORCELAIN)");
    assert_eq!(plain(&l.items[0].tag), "git-add(1)");
}

#[test]
fn git_bullets_and_notes() {
    let p = parse("git.1");
    let bullets = p
        .sections
        .iter()
        .flat_map(|s| &s.blocks)
        .find_map(|b| match b {
            Block::List(l) if l.kind == ListKind::Bullet => Some(l),
            _ => None,
        })
        .expect("a bullet list");
    assert_eq!(bullets.items.len(), 3);
    let Block::Para(t) = &bullets.items[0].body[0] else {
        panic!()
    };
    assert!(plain(t).starts_with("git-revert(1) is about making a new commit"));

    let notes = first_list(&p, "NOTES");
    assert_eq!(notes.kind, ListKind::Enum);
    assert_eq!(plain(&notes.items[0].tag), "1.");
}

#[test]
fn pod2man_page() {
    let p = parse("config_data.1");
    assert_eq!(p.name, "config_data");
    assert_eq!(
        p.description,
        "Query or change configuration of Perl modules"
    );
    assert_eq!(p.source.as_deref(), Some("perl v5.34.0"));
    let syn: Vec<String> = p.synopsis().iter().map(|t| plain(t)).collect();
    assert_eq!(syn[1], "  config_data --module Foo::Bar --feature bazzable");

    let l = first_list(&p, "USAGE");
    let tags: Vec<String> = l.items.iter().map(|i| plain(&i.tag)).collect();
    assert_eq!(
        tags,
        [
            "module",
            "feature",
            "config",
            "set_feature",
            "set_config",
            "eval",
            "help"
        ]
    );
}

#[test]
fn parsing_is_fast() {
    let src = std::fs::read_to_string(format!(
        "{}/tests/fixtures/git.1",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let t = std::time::Instant::now();
    lore::parse(&src);
    // debug build; release is far quicker
    assert!(t.elapsed().as_millis() < 50, "{:?}", t.elapsed());
}
