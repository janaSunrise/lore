// the roff reader against real pages from tests/fixtures

use lore::roff::{self, Fonts, Line};

const FIXTURES: &[&str] = &["tar.1", "ls.1", "find.1", "git.1", "config_data.1"];

// requests the reader is supposed to eat
const READER_ONLY: &[&str] = &[
    "ds", "as", "de", "am", "ig", "rm", "rn", "als", "nr", "rr", "if", "ie", "el", "tr", "so",
];

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

// `\e` prints a real backslash (find's examples, git's windows pipe path).
// swap it for a marker so any backslash left in the output is an escape we missed
fn mark_literal_backslashes(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut chars = src.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('e') => out.push('⧵'),
            Some(n) => {
                out.push('\\');
                out.push(n);
            }
            None => out.push('\\'),
        }
    }
    out
}

// what a reader would see: text lines and request args with escapes resolved
fn shown(lines: &[Line]) -> Vec<String> {
    let mut fonts = Fonts::default();
    let mut out = Vec::new();
    for line in lines {
        match line {
            Line::Text(t) => out.push(roff::inline(t, &mut fonts).text()),
            Line::Request { args, .. } => out.extend(args.iter().map(|a| roff::plain(a))),
        }
    }
    out
}

fn read(name: &str) -> Vec<Line> {
    roff::read(&mark_literal_backslashes(&fixture(name)))
}

// all the text in one string, whitespace collapsed, for phrase checks
fn joined(lines: &[Line]) -> String {
    shown(lines)
        .join(" ")
        .replace('\u{a0}', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn request_names(lines: &[Line]) -> Vec<&str> {
    lines
        .iter()
        .filter_map(|l| match l {
            Line::Request { name, .. } => Some(name.as_str()),
            Line::Text(_) => None,
        })
        .collect()
}

#[test]
fn no_escape_or_reader_request_leaks_through() {
    for name in FIXTURES {
        let lines = read(name);
        assert!(lines.len() > 50, "{name}: only {} lines", lines.len());

        for req in request_names(&lines) {
            assert!(
                !READER_ONLY.contains(&req),
                "{name}: .{req} reached the output"
            );
        }
        for text in shown(&lines) {
            assert!(!text.contains('\\'), "{name}: leftover escape in {text:?}");
            assert!(
                !text.contains('\u{FFFD}'),
                "{name}: unknown special char in {text:?}"
            );
        }
    }
}

#[test]
fn known_text_survives() {
    let cases: &[(&str, &[&str])] = &[
        (
            "tar.1",
            &[
                "manipulate tape archives",
                "Create a new archive containing the specified items.",
            ],
        ),
        ("ls.1", &["list directory contents"]),
        (
            "find.1",
            &[
                "walk a file hierarchy",
                "find / ⧵! ⧵( -newer ttt -user wnj ⧵) -print",
            ],
        ),
        (
            "git.1",
            &[
                "git - the stupid content tracker",
                "Prints the Git suite version that the git program came from.",
                "⧵⧵.⧵pipe⧵my-git-stdin-123",
            ],
        ),
        (
            "config_data.1",
            &[
                "config_data - Query or change configuration of Perl modules",
                // pod2man's `\*(C`` is `"` in nroff (mandoc shows the same)
                "Sets the given \"config\" entry to the given value.",
            ],
        ),
    ];
    for (name, phrases) in cases {
        let text = joined(&read(name));
        for p in *phrases {
            assert!(text.contains(p), "{name}: missing {p:?}");
        }
    }
}

#[test]
fn pod2man_macros_expand() {
    let lines = read("config_data.1");
    let names = request_names(&lines);
    // its own macros (.Vb verbatim, .IX index, .Sp space) are expanded away
    for gone in ["Vb", "Ve", "IX", "Sp"] {
        assert!(!names.contains(&gone), ".{gone} wasn't expanded");
    }
    // ...into the requests they're made of
    for kept in ["nf", "fi", "ft", "SH"] {
        assert!(names.contains(&kept), ".{kept} missing");
    }
}

#[test]
fn reading_is_fast() {
    let src = fixture("git.1");
    let start = std::time::Instant::now();
    for _ in 0..20 {
        std::hint::black_box(roff::read(&src));
    }
    let each = start.elapsed() / 20;
    // generous: debug builds are slow. release is what the 20ms budget is about
    assert!(each.as_millis() < 50, "git.1 took {each:?} to read");
}
