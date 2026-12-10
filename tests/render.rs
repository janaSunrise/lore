// the plain renderer on every fixture: nothing but code runs past the width,
// and the parts land where they should

use lore::render::{self, Paint, Theme};
use ratatui::style::Style;
use ratatui::text::Line;

const FIXTURES: [&str; 5] = ["tar.1", "ls.1", "find.1", "git.1", "config_data.1"];

// code gets a look of its own, so the checks can tell it apart
fn theme() -> Theme {
    let mut t = Theme::default();
    t.looks.insert(Paint::Code, Style::new().italic());
    t
}

fn render(name: &str, width: usize) -> Vec<Line<'static>> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    render::page(&lore::parse(&src), width, &theme()).lines
}

fn text(l: &Line) -> String {
    l.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn only_code_runs_past_the_width() {
    let code = theme().look(Paint::Code);
    for name in FIXTURES {
        for width in [80, 60] {
            for l in render(name, width) {
                if l.width() > width {
                    assert!(
                        l.spans.iter().any(|s| s.style == code),
                        "{name} at {width}: {:?}",
                        text(&l)
                    );
                }
            }
        }
    }
}

#[test]
fn tar_layout() {
    let out = render::to_plain(&render("tar.1", 80));
    let head: Vec<&str> = out.lines().take(10).collect();
    assert_eq!(
        head,
        [
            "  ╭───────╮",
            "  │       │   tar · manipulate tape archives",
            "  │  tar  │   macOS · section 1",
            "  │       │",
            "  ╰───────╯",
            "",
            "  usage tar [bundled-flags ⟨args⟩] [⟨file⟩ | ⟨pattern⟩ ...]",
            "        tar {-c} [options] [files | directories]",
            "        tar {-r | -u} -f archive-file [options] [files | directories]",
            "        tar {-t | -x} [options] [patterns]",
        ]
    );

    // examples first, right under their rule, alternatives folded into the one before
    assert!(
        out.contains("── 8 examples\n  1  The following creates a new archive called file.tar.gz")
    );
    assert!(out.contains("\n     tar -czf file.tar.gz source.c source.h"));
    assert!(out.contains("\n     or more traditionally"));

    // options grouped by mode, prefix gone
    assert!(out.contains("   Any mode\n"));
    assert!(out.contains("   -c mode\n"));
    assert!(out.contains("     -J, --xz\n         Compress the resulting archive with xz(1)."));
    assert!(!out.contains("(c mode only)"));

    // synopsis shows once, as usage, and no counts in the header
    assert!(!out.contains(" Synopsis ─"));
}

#[test]
fn git_layout() {
    let out = render::to_plain(&render("git.1", 80));
    assert!(out.contains("  │  git  │   Git 2.56.1 · section 1\n"));
    assert!(out.contains("\n  usage git [-v | --version]"));
    assert!(out.contains("\n            <command> [<args>]\n"));
    assert!(out.contains(" Options ───"));
    assert!(out.contains(
        "   -v, --version\n       Prints the Git suite version that the git program came from."
    ));
    assert!(out.contains("   • git-revert(1) is about making a new commit"));
    assert!(!out.contains(" Common ─")); // git has no EXAMPLES
}

#[test]
fn find_examples_come_from_its_tag_list() {
    let out = render::to_plain(&render("find.1", 80));
    assert!(out.contains("Print out a list of all the files whose names do not end in .c."));
    assert!(out.contains("find / \\! -name \"*.c\" -print"));
}
