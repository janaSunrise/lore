//! find and read man pages.
//!
//! search path, same order as macos `man`:
//!   1. MANPATH. an empty entry (leading/trailing/double `:`) means default path
//!   2. defaults: PATH-derived dirs, xcode, /usr/share/man + /usr/local/share/man, man.conf
//!
//! only dirs that exist are kept, deduped, first one wins.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use flate2::read::MultiGzDecoder;

/// section search order when nothing else sets one.
///
/// only a fallback. `MANSECT` wins, then the man config (`MANSECT` in
/// /etc/man.conf, `SECTION` in man-db's file), then this. on macos the
/// config always sets it, so this mostly kicks in on bare linux boxes.
///
/// first section with a match wins, so the order decides what a bare name
/// opens: `lore printf` is the command (1), not the libc function (3), and
/// `lore crontab` is the command, not the file format (5). name a section
/// to get the other one: `lore 3 printf`, `lore crontab(5)`.
///
/// it's macos' MANSECT minus the rare `tcl`, `p` and `o`:
///
/// | section | what's in it                                 |
/// |---------|----------------------------------------------|
/// | 1       | user commands (`tar`, `ls`)                  |
/// | 1p      | posix versions of commands (linux, optional) |
/// | 8       | admin commands (`mount`, `sshd`)             |
/// | 2       | system calls (`open`, `fork`)                |
/// | 3       | c library (`printf`, `malloc`)               |
/// | 3p      | posix versions of library functions          |
/// | 4       | devices and special files                    |
/// | 5       | file formats (`crontab`, `passwd`)           |
/// | 6       | games                                        |
/// | 7       | overviews and conventions (`regex`, `ascii`) |
/// | 9       | kernel internals                             |
/// | 0p      | posix headers                                |
/// | n       | tcl/tk                                       |
/// | l       | local pages                                  |
const DEFAULT_SECTIONS: &str = "1:1p:8:2:3:3p:4:5:6:7:9:0p:n:l";

// man config locations
// /etc/man.conf (macos, bsd, mandoc), /etc/manpath.config (man-db on debian/ubuntu),
// /etc/man_db.conf (man-db on fedora/arch)
const CONFIG_FILES: &[&str] = &["/etc/man.conf", "/etc/manpath.config", "/etc/man_db.conf"];

// where xcode-select keeps the active developer dir
const XCODE_SELECT_LINK: &str = "/var/db/xcode_select_link";

// stops .so loops
const MAX_SO_DEPTH: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManPath {
    pub dirs: Vec<PathBuf>,
    pub sections: Vec<String>,
}

/// everything the search path is built from
#[derive(Debug, Default)]
pub struct Env {
    pub manpath: Option<String>,
    pub path: Option<String>,
    pub mansect: Option<String>,
    pub config: Option<String>,
    pub xcode_dev: Option<PathBuf>,
}

impl Env {
    pub fn from_system() -> Self {
        let var = |k| std::env::var(k).ok().filter(|v: &String| !v.is_empty());
        Env {
            manpath: std::env::var("MANPATH").ok(),
            path: var("PATH"),
            mansect: var("MANSECT"),
            config: CONFIG_FILES.iter().find_map(|f| fs::read_to_string(f).ok()),
            xcode_dev: fs::read_link(XCODE_SELECT_LINK).ok(),
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Config {
    // `MANPATH dir` (bsd), `manpath dir` (mandoc), `MANDATORY_MANPATH dir` (man-db)
    dirs: Vec<PathBuf>,
    // `MANPATH_MAP bindir mandir` (man-db)
    map: Vec<(PathBuf, PathBuf)>,
    // `MANSECT a:b:c` (bsd) or `SECTION a b c` (man-db)
    sections: Option<Vec<String>>,
}

impl Config {
    fn parse(text: &str) -> Self {
        let mut cfg = Config::default();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let mut words = line.split_whitespace();
            let (Some(key), rest) = (words.next(), words.collect::<Vec<_>>()) else {
                continue;
            };
            match (key.to_ascii_uppercase().as_str(), rest.as_slice()) {
                ("MANPATH" | "MANDATORY_MANPATH", [dir, ..]) => cfg.dirs.push(dir.into()),
                ("MANPATH_MAP", [bin, man, ..]) => cfg.map.push((bin.into(), man.into())),
                ("MANSECT", [list, ..]) => cfg.sections = Some(split_sections(list)),
                ("SECTION" | "SECTIONS", list) if !list.is_empty() => {
                    cfg.sections = Some(list.iter().map(|s| s.to_string()).collect())
                }
                _ => {}
            }
        }
        cfg
    }
}

fn split_sections(list: &str) -> Vec<String> {
    list.split([':', ',', ' '])
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

impl ManPath {
    pub fn from_system() -> Self {
        Self::build(&Env::from_system(), &|p| p.is_dir())
    }

    // `is_dir` is injected so tests can fake a filesystem
    pub fn build(env: &Env, is_dir: &dyn Fn(&Path) -> bool) -> Self {
        let cfg = env.config.as_deref().map(Config::parse).unwrap_or_default();

        let mut dirs = Vec::new();
        match env.manpath.as_deref() {
            Some(mp) if !mp.is_empty() => {
                for part in mp.split(':') {
                    if part.is_empty() {
                        dirs.extend(default_dirs(env, &cfg, is_dir));
                    } else {
                        dirs.push(PathBuf::from(part));
                    }
                }
            }
            _ => dirs.extend(default_dirs(env, &cfg, is_dir)),
        }

        let mut seen = HashSet::new();
        dirs.retain(|d| is_dir(d) && seen.insert(d.clone()));

        let sections = env
            .mansect
            .as_deref()
            .map(split_sections)
            .or(cfg.sections)
            .unwrap_or_else(|| split_sections(DEFAULT_SECTIONS));

        ManPath { dirs, sections }
    }

    /// section by section, every dir per section. first match wins.
    pub fn find(&self, name: &str, section: Option<&str>) -> Option<PathBuf> {
        let sections: Vec<&str> = match section {
            Some(s) => vec![s],
            None => self.sections.iter().map(String::as_str).collect(),
        };

        // fast path: just stat the usual names
        for sect in &sections {
            for dir in &self.dirs {
                let sub = dir.join(format!("man{sect}"));
                for file in [format!("{name}.{sect}"), format!("{name}.{sect}.gz")] {
                    let p = sub.join(file);
                    if p.is_file() && exact_case(&p) {
                        return Some(p);
                    }
                }
            }
        }

        // slow path: suffixed sections like `openssl.1ssl` or `Foo.3pm.gz`
        for (i, sect) in sections.iter().enumerate() {
            // `tar.1` already covered `tar.1p`, don't list man1 again
            if sections[..i].iter().any(|s| sect.starts_with(s)) {
                continue;
            }
            let Some(c) = sect.chars().next() else {
                continue;
            };
            let prefix = format!("{name}.{sect}");
            for dir in &self.dirs {
                let Ok(entries) = fs::read_dir(dir.join(format!("man{c}"))) else {
                    continue;
                };
                let mut hits: Vec<PathBuf> = entries
                    .flatten()
                    .filter(|e| {
                        e.file_name()
                            .to_str()
                            .is_some_and(|f| f.starts_with(&prefix))
                    })
                    .map(|e| e.path())
                    .collect();
                hits.sort();
                if let Some(p) = hits.into_iter().next() {
                    return Some(p);
                }
            }
        }
        None
    }
}

// macos disks ignore case, so `Errno.2` "exists" when only `errno.2` does.
// realpath gives back the on-disk name; if it differs it's either a case
// mismatch or a symlink to another name, so check the dir listing to be sure.
fn exact_case(p: &Path) -> bool {
    let Ok(real) = fs::canonicalize(p) else {
        return false;
    };
    if real.file_name() == p.file_name() {
        return true;
    }
    let (Some(dir), Some(name)) = (p.parent(), p.file_name()) else {
        return false;
    };
    fs::read_dir(dir).is_ok_and(|es| es.flatten().any(|e| e.file_name() == name))
}

fn default_dirs(env: &Env, cfg: &Config, is_dir: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut dirs = Vec::new();

    // PATH: `<dir>/man` if it's there, else `<dir>/../share/man` and `<dir>/../man` for */bin
    for bin in env.path.iter().flat_map(|p| p.split(':')).map(Path::new) {
        if let Some((_, man)) = cfg.map.iter().find(|(b, _)| b == bin) {
            dirs.push(man.clone());
        }
        let own = bin.join("man");
        if is_dir(&own) {
            dirs.push(own);
        } else if bin.ends_with("bin")
            && let Some(parent) = bin.parent()
        {
            dirs.push(parent.join("share/man"));
            dirs.push(parent.join("man"));
        }
    }

    // stand-in for `xcselect --show-manpaths`
    if let Some(dev) = &env.xcode_dev {
        dirs.extend([
            dev.join("Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk/usr/share/man"),
            dev.join("SDKs/MacOSX.sdk/usr/share/man"), // command line tools layout
            dev.join("usr/share/man"),
            dev.join("Toolchains/XcodeDefault.xctoolchain/usr/share/man"),
        ]);
    }

    dirs.push("/usr/share/man".into());
    dirs.push("/usr/local/share/man".into());
    dirs.extend(cfg.dirs.iter().cloned());
    dirs
}

/// `tar`, `3 printf`, `printf(3)` or a file path
#[derive(Debug, PartialEq, Eq)]
pub enum Query {
    Name {
        name: String,
        section: Option<String>,
    },
    File(PathBuf),
}

impl Query {
    pub fn parse(args: &[String]) -> Result<Self> {
        match args {
            [one] => Ok(Self::parse_one(one)),
            [sect, name] if looks_like_section(sect) => Ok(Query::Name {
                name: name.clone(),
                section: Some(sect.clone()),
            }),
            [] => bail!("what manual page do you want?"),
            _ => bail!("expected `lore <name>` or `lore <section> <name>`"),
        }
    }

    fn parse_one(arg: &str) -> Self {
        if arg.contains('/') {
            return Query::File(arg.into());
        }
        if let Some((name, rest)) = arg.split_once('(')
            && let Some(sect) = rest.strip_suffix(')')
            && !name.is_empty()
            && looks_like_section(sect)
        {
            return Query::Name {
                name: name.into(),
                section: Some(sect.into()),
            };
        }
        Query::Name {
            name: arg.into(),
            section: None,
        }
    }
}

// `1`, `3p`, `3pm`, or one of the letter sections
fn looks_like_section(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_digit() => chars.all(|c| c.is_ascii_alphanumeric()),
        Some('n' | 'l' | 'o' | 'p') => chars.as_str().is_empty(),
        _ => false,
    }
}

#[derive(Debug)]
pub struct Source {
    /// the file the text actually came from, after .so redirects
    pub path: PathBuf,
    pub text: String,
}

/// reads a page: un-gzips, falls back to latin-1, follows .so redirects
pub fn read_page(path: &Path) -> Result<Source> {
    let mut path = path.to_path_buf();
    for _ in 0..MAX_SO_DEPTH {
        let text = read_text(&path)?;
        match so_target(&text) {
            Some(target) => path = resolve_so(&path, target)?,
            None => return Ok(Source { path, text }),
        }
    }
    bail!("too many .so redirects starting at {}", path.display())
}

fn read_text(path: &Path) -> Result<String> {
    let raw = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let bytes = if raw.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        MultiGzDecoder::new(&raw[..])
            .read_to_end(&mut out)
            .with_context(|| format!("cannot decompress {}", path.display()))?;
        out
    } else {
        raw
    };
    Ok(match String::from_utf8(bytes) {
        Ok(s) => s,
        // old pages are often latin-1: one byte, one char
        Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
    })
}

// only counts if the page is just a .so line (comments/blank lines aside)
fn so_target(text: &str) -> Option<&str> {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with(".\\\"") && !l.starts_with("'\\\""));
    let target = lines.next()?.strip_prefix(".so")?;
    if !target.starts_with([' ', '\t']) || lines.next().is_some() {
        return None;
    }
    Some(target.trim())
}

// .so paths are relative to the man root (parent of man1/), some pages
// point next to themselves instead
fn resolve_so(from: &Path, target: &str) -> Result<PathBuf> {
    let target = Path::new(target);
    let here = from.parent();
    let root = here.and_then(Path::parent);
    let found = [root, here]
        .into_iter()
        .flatten()
        .map(|base| base.join(target))
        .flat_map(|p| {
            [PathBuf::from(format!("{}.gz", p.display())), p]
                .into_iter()
                .rev()
        })
        .find(|p| p.is_file());
    match found {
        Some(p) => Ok(p),
        None => bail!(
            "{} redirects to {}, which isn't there",
            from.display(),
            target.display()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;

    fn fake_fs(dirs: &[&str]) -> impl Fn(&Path) -> bool {
        let dirs: HashSet<PathBuf> = dirs.iter().map(PathBuf::from).collect();
        move |p| dirs.contains(p)
    }

    fn paths(ps: &[&str]) -> Vec<PathBuf> {
        ps.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn default_order_is_path_then_xcode_then_system_then_config() {
        let env = Env {
            path: Some("/opt/homebrew/bin:/usr/bin:/bin:/Applications/X.app/Contents/MacOS".into()),
            config: Some("MANPATH /usr/share/man\nMANPATH /usr/X11/man\n".into()),
            xcode_dev: Some("/Xcode/Developer".into()),
            ..Env::default()
        };
        let fs = fake_fs(&[
            "/opt/homebrew/share/man",
            "/usr/share/man",
            "/usr/X11/man",
            "/Xcode/Developer/usr/share/man",
        ]);
        assert_eq!(
            ManPath::build(&env, &fs).dirs,
            paths(&[
                "/opt/homebrew/share/man",
                "/usr/share/man",
                "/Xcode/Developer/usr/share/man",
                "/usr/X11/man",
            ])
        );
    }

    #[test]
    fn bin_dir_with_its_own_man_dir_skips_the_share_guess() {
        let env = Env {
            path: Some("/opt/tool/bin".into()),
            ..Env::default()
        };
        let fs = fake_fs(&["/opt/tool/bin/man", "/opt/share/man"]);
        assert_eq!(
            ManPath::build(&env, &fs).dirs,
            paths(&["/opt/tool/bin/man"])
        );
    }

    #[test]
    fn empty_manpath_entry_means_defaults_here() {
        let fs = fake_fs(&["/usr/share/man", "/opt/homebrew/share/man", "/extra/man"]);
        let dirs = |mp: &str| {
            let env = Env {
                manpath: Some(mp.into()),
                path: Some("/opt/homebrew/bin".into()),
                ..Env::default()
            };
            ManPath::build(&env, &fs).dirs
        };

        assert_eq!(
            dirs(":/extra/man"),
            paths(&["/opt/homebrew/share/man", "/usr/share/man", "/extra/man"])
        );
        assert_eq!(
            dirs("/extra/man:"),
            paths(&["/extra/man", "/opt/homebrew/share/man", "/usr/share/man"])
        );
        assert_eq!(dirs("/extra/man"), paths(&["/extra/man"]));
        assert_eq!(
            dirs(""),
            paths(&["/opt/homebrew/share/man", "/usr/share/man"])
        );
    }

    #[test]
    fn sections_from_mansect_then_config_then_default() {
        let no_fs = |_: &Path| false;
        let cfg = Some("MANSECT 1:8:2\n".to_string());

        let env = Env {
            config: cfg.clone(),
            ..Env::default()
        };
        assert_eq!(ManPath::build(&env, &no_fs).sections, ["1", "8", "2"]);

        let env = Env {
            config: cfg,
            mansect: Some("3:1".into()),
            ..Env::default()
        };
        assert_eq!(ManPath::build(&env, &no_fs).sections, ["3", "1"]);

        assert_eq!(
            ManPath::build(&Env::default(), &no_fs).sections[..3],
            ["1", "1p", "8"]
        );
    }

    #[test]
    fn parses_man_db_config() {
        let cfg = Config::parse(
            "# comment\nMANDATORY_MANPATH /usr/man\nMANPATH_MAP /bin /usr/share/man # trailing\nSECTION 1 n l 8\n",
        );
        assert_eq!(cfg.dirs, paths(&["/usr/man"]));
        assert_eq!(
            cfg.map,
            [(PathBuf::from("/bin"), PathBuf::from("/usr/share/man"))]
        );
        assert_eq!(cfg.sections.unwrap(), ["1", "n", "l", "8"]);
    }

    #[test]
    fn parses_queries() {
        let q = |a: &[&str]| Query::parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let name = |n: &str, s: Option<&str>| Query::Name {
            name: n.into(),
            section: s.map(Into::into),
        };

        assert_eq!(q(&["tar"]).unwrap(), name("tar", None));
        assert_eq!(q(&["3", "printf"]).unwrap(), name("printf", Some("3")));
        assert_eq!(q(&["3p", "printf"]).unwrap(), name("printf", Some("3p")));
        assert_eq!(q(&["printf(3)"]).unwrap(), name("printf", Some("3")));
        assert_eq!(q(&["./tar.1"]).unwrap(), Query::File("./tar.1".into()));
        assert!(q(&[]).is_err());
        assert!(q(&["tar", "git"]).is_err());
    }

    // throwaway man tree in the temp dir, cleaned up on drop
    struct Tree(PathBuf);

    impl Tree {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir().join(format!("lore-test-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Tree(root)
        }
        fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, bytes).unwrap();
            p
        }
        fn manpath(&self, dirs: &[&str]) -> ManPath {
            ManPath {
                dirs: dirs.iter().map(|d| self.0.join(d)).collect(),
                sections: split_sections(DEFAULT_SECTIONS),
            }
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn gz(text: &str) -> Vec<u8> {
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(text.as_bytes()).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn section_order_beats_dir_order() {
        let t = Tree::new("order");
        t.file("a/man8/tool.8", b"");
        t.file("b/man1/tool.1.gz", &gz(""));
        t.file("b/man3/tool.3", b"");
        let mp = t.manpath(&["a", "b"]);

        assert_eq!(mp.find("tool", None).unwrap(), t.0.join("b/man1/tool.1.gz"));
        assert_eq!(
            mp.find("tool", Some("3")).unwrap(),
            t.0.join("b/man3/tool.3")
        );
        assert_eq!(mp.find("tool", Some("5")), None);
        assert_eq!(mp.find("missing", None), None);
    }

    #[test]
    fn finds_suffixed_sections() {
        let t = Tree::new("suffix");
        t.file("m/man1/openssl.1ssl", b"");
        t.file("m/man3/Foo.3pm.gz", &gz(""));
        let mp = t.manpath(&["m"]);
        assert_eq!(
            mp.find("openssl", None).unwrap(),
            t.0.join("m/man1/openssl.1ssl")
        );
        assert_eq!(
            mp.find("Foo", Some("3")).unwrap(),
            t.0.join("m/man3/Foo.3pm.gz")
        );
    }

    // only bites on case-insensitive disks (macos), passes trivially elsewhere
    #[test]
    fn name_case_must_match() {
        let t = Tree::new("case");
        t.file("m/man2/errno.2", b"");
        t.file("m/man3/Errno.3pm", b"");
        let mp = t.manpath(&["m"]);
        assert_eq!(
            mp.find("Errno", None).unwrap(),
            t.0.join("m/man3/Errno.3pm")
        );
        assert_eq!(mp.find("errno", None).unwrap(), t.0.join("m/man2/errno.2"));
    }

    #[test]
    fn reads_gzip_latin1_and_follows_so() {
        let t = Tree::new("read");
        let real = t.file("m/man1/test.1.gz", &gz(".TH TEST 1\n"));
        let link = t.file("m/man1/[.1", b".\\\" redirect\n.so man1/test.1\n");
        let latin = t.file("m/man1/old.1", b".TH OLD 1\nCaf\xe9\n");

        let src = read_page(&link).unwrap();
        assert_eq!(src.path, real);
        assert_eq!(src.text, ".TH TEST 1\n");
        assert_eq!(read_page(&latin).unwrap().text, ".TH OLD 1\nCafé\n");
    }

    #[test]
    fn so_inside_real_content_is_not_a_redirect() {
        assert_eq!(so_target(".so man1/a.1\n"), Some("man1/a.1"));
        assert_eq!(so_target(".TH A 1\n.so man1/a.1\n"), None);
        assert_eq!(so_target(".sp\n"), None);
    }

    #[test]
    fn so_loops_and_dangling_targets_fail() {
        let t = Tree::new("loop");
        let a = t.file("m/man1/a.1", b".so man1/b.1\n");
        t.file("m/man1/b.1", b".so man1/a.1\n");
        let d = t.file("m/man1/d.1", b".so man1/nope.1\n");
        assert!(read_page(&a).unwrap_err().to_string().contains("too many"));
        assert!(
            read_page(&d)
                .unwrap_err()
                .to_string()
                .contains("isn't there")
        );
    }
}
