// the mdoc parser against real bsd pages. expected strings were checked
// against mandoc's own rendering of the same files

use lore::page::{Block, ListKind, Page, Style, plain};
use lore::{mdoc, roff};

fn parse(name: &str) -> Page {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let lines = roff::read(&src);
    assert!(mdoc::detect(&lines), "{name} should be mdoc");
    mdoc::parse(&lines)
}

// tags of every list item in a section, nested ones included
fn tags(p: &Page, section: &str) -> Vec<String> {
    fn walk(blocks: &[Block], out: &mut Vec<String>) {
        for b in blocks {
            match b {
                Block::List(l) => {
                    for it in &l.items {
                        out.push(plain(&it.tag));
                        walk(&it.body, out);
                    }
                }
                Block::Indented(bs) => walk(bs, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(
        &p.section(section)
            .unwrap_or_else(|| panic!("no {section}"))
            .blocks,
        &mut out,
    );
    out
}

fn section_text(p: &Page, section: &str) -> String {
    fn walk(blocks: &[Block], out: &mut String) {
        for b in blocks {
            match b {
                Block::Para(t) | Block::Heading(t) => out.push_str(&format!("{}\n", plain(t))),
                Block::Literal(ls) => ls
                    .iter()
                    .for_each(|l| out.push_str(&format!("{}\n", plain(l)))),
                Block::Indented(bs) => walk(bs, out),
                Block::List(l) => l.items.iter().for_each(|it| {
                    out.push_str(&format!("{}\n", plain(&it.tag)));
                    walk(&it.body, out);
                }),
                Block::Table(rows) => rows
                    .iter()
                    .flatten()
                    .for_each(|c| out.push_str(&format!("{}\n", plain(c)))),
            }
        }
    }
    let mut out = String::new();
    walk(&p.section(section).unwrap().blocks, &mut out);
    out
}

fn synopsis(p: &Page) -> Vec<String> {
    p.synopsis().iter().map(|t| plain(t)).collect()
}

#[test]
fn header() {
    let p = parse("tar.1");
    assert_eq!(p.name, "tar");
    assert_eq!(p.names, ["tar"]);
    assert_eq!(p.section, "1");
    assert_eq!(p.description, "manipulate tape archives");
    assert_eq!(p.date.as_deref(), Some("April 23, 2024"));
    assert_eq!(p.source, None); // bare `.Os`: the renderer fills in the os
    assert_eq!(p.manual.as_deref(), Some("General Commands Manual"));

    assert_eq!(parse("ls.1").description, "list directory contents");
    assert_eq!(parse("find.1").description, "walk a file hierarchy");
}

#[test]
fn synopsis_matches_mandoc() {
    assert_eq!(
        synopsis(&parse("tar.1")),
        [
            "tar [bundled-flags ⟨args⟩] [⟨file⟩ | ⟨pattern⟩ ...]",
            "tar {-c} [options] [files | directories]",
            "tar {-r | -u} -f archive-file [options] [files | directories]",
            "tar {-t | -x} [options] [patterns]",
        ]
    );
    assert_eq!(
        synopsis(&parse("ls.1")),
        ["ls [-@ABCFGHILOPRSTUWabcdefghiklmnopqrstuvwxy1%,] [--color=when] [-D format] [file ...]"]
    );
    assert_eq!(
        synopsis(&parse("find.1")),
        [
            "find [-H | -L | -P] [-EXdsx] [-f path] path ... [expression]",
            "find [-H | -L | -P] [-EXdsx] -f path [path ...] [expression]",
        ]
    );
}

#[test]
fn sections_in_order() {
    let p = parse("tar.1");
    let titles: Vec<&str> = p.sections.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "SYNOPSIS",
            "DESCRIPTION",
            "OPTIONS",
            "ENVIRONMENT",
            "EXIT STATUS",
            "EXAMPLES",
            "COMPATIBILITY",
            "SECURITY",
            "SEE ALSO",
            "STANDARDS",
            "HISTORY",
            "BUGS",
        ]
    );
}

#[test]
fn tar_modes_and_options() {
    let p = parse("tar.1");
    assert_eq!(tags(&p, "DESCRIPTION"), ["-c", "-r", "-t", "-u", "-x"]);

    let opts = tags(&p, "OPTIONS");
    for want in [
        "@archive",
        "-a, --auto-compress",
        "-b blocksize, --block-size blocksize",
        "-C directory, --cd directory, --directory directory",
        "-f file, --file file",
        "--format format",
    ] {
        assert!(opts.iter().any(|t| t == want), "missing option {want:?}");
    }
}

#[test]
fn find_primaries() {
    let t = tags(&parse("find.1"), "PRIMARIES");
    for want in [
        "-exec utility [argument ...] ;",
        "-exec utility [argument ...] {} +",
        "-name pattern",
        "-perm [-|+]mode",
        "-size n[ckMGTP]",
    ] {
        assert!(t.iter().any(|x| x == want), "missing {want:?}");
    }
}

#[test]
fn semantic_styles() {
    let p = parse("find.1");
    let syn = &p.synopsis()[0];
    assert_eq!((syn[0].style, syn[0].text.as_str()), (Style::Cmd, "find"));

    // `-name pattern`: find writes primaries with `.Ic` (a keyword), not `.Fl`
    let item = p
        .section("PRIMARIES")
        .unwrap()
        .blocks
        .iter()
        .find_map(|b| match b {
            Block::List(l) if l.kind == ListKind::Tag => {
                l.items.iter().find(|i| plain(&i.tag) == "-name pattern")
            }
            _ => None,
        })
        .expect("-name item");
    let styles: Vec<Style> = item.tag.iter().map(|r| r.style).collect();
    assert_eq!(styles, [Style::Cmd, Style::Plain, Style::Arg]);
}

#[test]
fn examples_pair_prose_with_commands() {
    let p = parse("tar.1");
    let ex = &p.section("EXAMPLES").unwrap().blocks;
    let Block::Para(first) = &ex[0] else {
        panic!("{:?}", ex[0])
    };
    assert_eq!(
        plain(first),
        "The following creates a new archive called file.tar.gz that contains two files source.c and source.h:"
    );
    let Block::Literal(cmd) = &ex[1] else {
        panic!("{:?}", ex[1])
    };
    assert_eq!(plain(&cmd[0]), "tar -czf file.tar.gz source.c source.h");
}

#[test]
fn generated_text() {
    assert!(
        section_text(&parse("tar.1"), "EXIT STATUS")
            .contains("The tar utility exits 0 on success, and >0 if an error occurs.")
    );
    assert!(section_text(&parse("ls.1"), "STANDARDS").contains("IEEE Std 1003.1-2008 (“POSIX.1”)"));
}

#[test]
fn quotes_from_strings_are_text() {
    // `\*q*.c\*q` is a `"` from a string, not argument quoting
    let t = tags(&parse("find.1"), "EXAMPLES");
    assert!(
        t.iter().any(|x| x == "find / \\! -name \"*.c\" -print"),
        "{t:#?}"
    );
}
