//! roff reader
//!
//! `read` deals with everything that isn't formatting: comments, line
//! continuations, strings (`.ds`), macros (`.de`), number registers (`.nr`),
//! conditionals (`.if/.ie/.el`) and char remaps (`.tr`). what's left is a
//! flat list of requests (`.SH NAME`) and text lines for the mdoc/man parsers.
//!
//! `inline` turns one line's escapes (`\fB`, `\-`, `\(em`, ...) into styled spans.
//!
//! we act like nroff, i.e. a terminal: `.if n` is true, `.if t` is false.

use std::borrow::Cow;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// `.SH "SEE ALSO"` -> name `SH`, args `["SEE ALSO"]`. args still have their escapes
    Request { name: String, args: Vec<String> },
    /// a text line, escapes still in. blank lines come out as a `sp` request
    Text(String),
}

pub fn read(src: &str) -> Vec<Line> {
    let lines = physical_lines(src);
    let mut r = Reader::default();
    r.run(&lines, 0);
    r.out
}

// guards against macros that call themselves and strings that contain themselves
const MAX_DEPTH: usize = 32;

// requests the reader handles itself; they never reach the parsers
const OWN_REQUESTS: &[&str] = &[
    "ds", "ds1", "as", "as1", "de", "de1", "dei", "am", "am1", "ami", "ig", "rm", "rn", "als",
    "nr", "rr", "if", "ie", "el", "do", "tr", "tm", "tm1", "tmc", "lf", "so", "mso", "pso", "ec",
    "eo", "cc", "c2", "cp", "ab",
];

// comments go, then `\` + newline joins lines
fn physical_lines(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut pending = String::new();
    for raw in src.lines() {
        pending.push_str(strip_comment(raw));
        if ends_with_escape(&pending) {
            pending.pop();
            continue;
        }
        out.push(std::mem::take(&mut pending));
    }
    if !pending.is_empty() {
        out.push(pending);
    }
    out
}

// cuts at `\"` or `\#`, skipping `\\` so an escaped backslash doesn't count
fn strip_comment(line: &str) -> &str {
    let b = line.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'\\' {
            if b[i + 1] == b'"' || b[i + 1] == b'#' {
                return &line[..i];
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    line
}

fn ends_with_escape(s: &str) -> bool {
    s.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
}

#[derive(Default)]
struct Reader {
    strings: HashMap<String, String>,
    macros: HashMap<String, Vec<String>>,
    regs: HashMap<String, f64>,
    tr: Vec<(String, String)>,
    // results of `.ie`, popped by `.el`
    ie: Vec<bool>,
    // args of the macros currently running, for `\$1`
    frames: Vec<Frame>,
    out: Vec<Line>,
}

struct Frame {
    name: String,
    args: Vec<String>,
}

impl Reader {
    fn run(&mut self, lines: &[String], depth: usize) {
        let mut i = 0;
        while i < lines.len() {
            i = self.exec(&lines[i], lines, i + 1, depth);
        }
    }

    // runs one line. `next` is the index after it; returns where to carry on,
    // since `.de`, `.ig` and skipped `\{ ... \}` blocks eat the lines after them
    fn exec(&mut self, line: &str, lines: &[String], next: usize, depth: usize) -> usize {
        let Some(rest) = line.strip_prefix(['.', '\'']) else {
            // `\}` closes a block we're running in: nothing to do. a line that
            // was only that isn't a blank line
            let stripped = strip_close(line);
            if stripped.trim().is_empty() {
                if stripped.len() == line.len() {
                    self.request("sp", Vec::new());
                }
            } else {
                let text = self.finish(&stripped);
                self.out.push(Line::Text(text));
            }
            return next;
        };

        // name ends at whitespace or an escape (`.el\{`)
        let rest = rest.trim_start_matches([' ', '\t']);
        let end = rest.find([' ', '\t', '\\']).unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        let after = after.trim_start_matches([' ', '\t']);
        if name.is_empty() {
            return next;
        }

        match name {
            "ds" | "ds1" => self.def_string(after, false),
            "as" | "as1" => self.def_string(after, true),
            "de" | "de1" | "dei" | "am" | "am1" | "ami" => {
                return self.def_macro(name, after, lines, next);
            }
            "ig" => {
                let end = after.split_whitespace().next().unwrap_or(".");
                return skip_past_end(lines, next, end);
            }
            "rm" => {
                for n in after.split_whitespace() {
                    self.strings.remove(n);
                    self.macros.remove(n);
                }
            }
            "rn" | "als" => {
                let mut w = after.split_whitespace();
                if let (Some(a), Some(b)) = (w.next(), w.next()) {
                    // `.rn old new`, `.als new old`
                    let (from, to) = if name == "rn" { (a, b) } else { (b, a) };
                    if let Some(m) = self.macros.get(from).cloned() {
                        self.macros.insert(to.into(), m);
                    }
                    if let Some(s) = self.strings.get(from).cloned() {
                        self.strings.insert(to.into(), s);
                    }
                    if name == "rn" {
                        self.macros.remove(from);
                        self.strings.remove(from);
                    }
                }
            }
            "nr" => self.set_reg(after),
            "rr" => {
                for n in after.split_whitespace() {
                    self.regs.remove(n);
                }
            }
            "if" | "ie" => {
                let (take, body) = self.condition(after);
                if name == "ie" {
                    self.ie.push(take);
                }
                return self.body(take, body, lines, next, depth);
            }
            "el" => {
                let take = self.ie.pop().is_some_and(|b| !b);
                return self.body(take, after, lines, next, depth);
            }
            "do" => return self.exec(&format!(".{after}"), lines, next, depth),
            "tr" => self.set_tr(after),
            n if OWN_REQUESTS.contains(&n) => {}
            n => {
                // `'br\}`: the `\}` closes a running block, it's not an arg
                // `.It` in a `-column` list: a tab ends a cell like `Ta` does
                let args = self.args(&strip_close(after), n == "It");
                match self.macros.get(n) {
                    Some(body) if depth < MAX_DEPTH => {
                        let body = body.clone();
                        self.frames.push(Frame {
                            name: n.into(),
                            args,
                        });
                        self.run(&body, depth + 1);
                        self.frames.pop();
                    }
                    Some(_) => {} // too deep, give up on this call
                    None => self.request(n, args),
                }
            }
        }
        next
    }

    // split first, then fill in strings: a `"` that comes out of `\*q` is a
    // plain char, not quoting. `\$*`/`\$@` stand for several args, so those get re-split
    fn args(&self, raw: &str, tabs: bool) -> Vec<String> {
        let mut out = Vec::new();
        for a in split_args(raw, tabs) {
            let v = self.finish(&a);
            if a.contains("\\$*") || a.contains("\\$@") {
                out.extend(split_args(&v, false));
            } else {
                out.push(v);
            }
        }
        out
    }

    fn request(&mut self, name: &str, args: Vec<String>) {
        self.out.push(Line::Request {
            name: name.into(),
            args,
        });
    }

    // what every emitted line goes through: strings/registers/args filled in, then `.tr`
    fn finish(&self, s: &str) -> String {
        let mut s = self.interp(s, false, 0);
        for (from, to) in &self.tr {
            if s.contains(from.as_str()) {
                s = s.replace(from.as_str(), to);
            }
        }
        s
    }

    // fills in `\*x` strings, `\nx` registers and `\$1` macro args ("copy mode").
    // `unescape` turns `\\` into `\`, which is what happens to `.ds`/`.de` bodies
    // when they're defined; everywhere else `\\` is left for `inline`.
    fn interp(&self, s: &str, unescape: bool, depth: usize) -> String {
        // most lines have no escapes at all
        if !s.contains('\\') {
            return s.to_string();
        }
        let c: Vec<char> = s.chars().collect();
        let mut out = String::with_capacity(s.len());
        let mut i = 0;
        while i < c.len() {
            if c[i] != '\\' || i + 1 >= c.len() {
                out.push(c[i]);
                i += 1;
                continue;
            }
            match c[i + 1] {
                '\\' => {
                    out.push_str(if unescape { "\\" } else { "\\\\" });
                    i += 2;
                }
                '*' => {
                    let (name, j) = read_name(&c, i + 2);
                    // `\*[name args]`: args aren't supported, just the name
                    let name = name.split_whitespace().next().unwrap_or("");
                    if depth < MAX_DEPTH {
                        out.push_str(&self.interp(&self.string(name), false, depth + 1));
                    }
                    i = j;
                }
                'n' => {
                    let mut j = i + 2;
                    if matches!(c.get(j), Some('+' | '-')) {
                        j += 1; // auto-increment, ignored
                    }
                    let (name, j) = read_name(&c, j);
                    out.push_str(&(self.reg(&name) as i64).to_string());
                    i = j;
                }
                '$' => {
                    let (arg, j) = read_name(&c, i + 2);
                    out.push_str(&self.macro_arg(&arg));
                    i = j;
                }
                '"' | '#' => break,
                e => {
                    out.push('\\');
                    out.push(e);
                    i += 2;
                }
            }
        }
        out
    }

    fn string(&self, name: &str) -> String {
        match self.strings.get(name) {
            Some(s) => s.clone(),
            None => predefined_string(name).unwrap_or("").into(),
        }
    }

    fn reg(&self, name: &str) -> f64 {
        if let Some(v) = self.regs.get(name) {
            return *v;
        }
        match name {
            ".$" => self.frames.last().map_or(0, |f| f.args.len()) as f64,
            ".g" | ".u" | ".A" | ".f" | "%" => 1.0, // groff-ish, filling, ascii, font 1, page 1
            ".H" | ".w" => 24.0,                    // nroff: a char is 24 units wide
            ".V" => 40.0,                           // and a line 40 tall
            ".l" => 78.0 * 24.0,                    // 78 columns
            _ => 0.0,
        }
    }

    fn macro_arg(&self, which: &str) -> String {
        let Some(f) = self.frames.last() else {
            return String::new();
        };
        match which {
            "0" => f.name.clone(),
            "*" => f.args.join(" "),
            "@" => f
                .args
                .iter()
                .map(|a| format!("\"{a}\""))
                .collect::<Vec<_>>()
                .join(" "),
            n => n
                .parse::<usize>()
                .ok()
                .and_then(|n| f.args.get(n.wrapping_sub(1)))
                .cloned()
                .unwrap_or_default(),
        }
    }

    fn def_string(&mut self, after: &str, append: bool) {
        let end = after.find([' ', '\t']).unwrap_or(after.len());
        let (name, value) = after.split_at(end);
        let value = value.trim_start_matches([' ', '\t']);
        // a leading `"` lets a value start with spaces; it's not part of the value
        let value = value.strip_prefix('"').unwrap_or(value);
        let value = self.interp(value, true, 0);
        if name.is_empty() {
            return;
        }
        if append {
            self.strings
                .entry(name.into())
                .or_default()
                .push_str(&value);
        } else {
            self.strings.insert(name.into(), value);
        }
    }

    fn def_macro(&mut self, kind: &str, after: &str, lines: &[String], next: usize) -> usize {
        let mut words = after.split_whitespace();
        let Some(mut name) = words.next().map(str::to_string) else {
            return next;
        };
        let end = words.next().unwrap_or(".");
        // `dei`/`ami`: the name is in a string
        if kind.ends_with('i') {
            name = self.string(&name);
        }

        let e = find_end(lines, next, end);
        let body: Vec<String> = lines[next..e]
            .iter()
            .map(|l| self.interp(l, true, 0))
            .collect();
        if kind.starts_with("am") {
            self.macros.entry(name).or_default().extend(body);
        } else {
            self.macros.insert(name, body);
        }
        (e + 1).min(lines.len())
    }

    fn set_reg(&mut self, after: &str) {
        let mut words = after.split_whitespace();
        let (Some(name), Some(expr)) = (words.next(), words.next()) else {
            return;
        };
        let expr = self.interp(expr, false, 0);
        let cur = self.reg(name);
        // `.nr x +1` / `.nr x -1` are relative
        let v = match expr.chars().next() {
            Some('+') => cur + eval_num(&expr[1..]),
            Some('-') => cur - eval_num(&expr[1..]),
            _ => eval_num(&expr),
        };
        self.regs.insert(name.into(), v);
    }

    // `.tr abcd` maps a->b, c->d. chars can be escapes like `\(*W`.
    // applied as plain text replacement on every line from here on
    fn set_tr(&mut self, after: &str) {
        let s = self.interp(after.trim(), false, 0);
        let c: Vec<char> = s.chars().collect();
        let mut glyphs = Vec::new();
        let mut i = 0;
        while i < c.len() {
            let start = i;
            if c[i] == '\\' && i + 1 < c.len() {
                i = match c[i + 1] {
                    '(' | '[' => read_name(&c, i + 1).1,
                    _ => i + 2,
                };
            } else {
                i += 1;
            }
            glyphs.push(c[start..i].iter().collect::<String>());
        }
        for pair in glyphs.chunks(2) {
            let to = pair.get(1).cloned().unwrap_or_else(|| " ".into());
            if pair[0] != to {
                self.tr.push((pair[0].clone(), to));
            }
        }
    }

    // `.if` condition. returns whether it holds and the rest of the line (the body)
    fn condition<'a>(&self, after: &'a str) -> (bool, &'a str) {
        let mut s = after.trim_start();
        let mut negate = false;
        while let Some(r) = s.strip_prefix('!') {
            negate = !negate;
            s = r;
        }
        let word = |s: &'a str| {
            let s = s.trim_start_matches([' ', '\t']);
            let end = s.find([' ', '\t']).unwrap_or(s.len());
            (&s[..end], &s[end..])
        };

        let (holds, rest) = match s.chars().next() {
            Some('n' | 'o') => (true, &s[1..]),
            Some('t' | 'e' | 'v') => (false, &s[1..]),
            Some('d') => {
                let (name, rest) = word(&s[1..]);
                let known = self.strings.contains_key(name)
                    || self.macros.contains_key(name)
                    || predefined_string(name).is_some();
                (known, rest)
            }
            Some('r') => {
                let (name, rest) = word(&s[1..]);
                (self.regs.contains_key(name), rest)
            }
            // "does this char / font exist": sure
            Some('c' | 'F') => (true, word(&s[1..]).1),
            Some('m' | 'S') => (false, word(&s[1..]).1), // color / style
            // `'a'b'`: string compare
            Some(d) if !d.is_alphanumeric() && !"(+-.\\|".contains(d) => {
                let body = &s[d.len_utf8()..];
                match body
                    .split_once(d)
                    .and_then(|(a, r)| r.split_once(d).map(|(b, r)| (a, b, r)))
                {
                    Some((a, b, rest)) => {
                        let a = plain(&self.interp(a, false, 0));
                        let b = plain(&self.interp(b, false, 0));
                        (a == b, rest)
                    }
                    None => (false, ""),
                }
            }
            _ => {
                let (expr, rest) = word(s);
                (eval_num(&self.interp(expr, false, 0)) > 0.0, rest)
            }
        };
        (holds != negate, rest)
    }

    // runs or skips a conditional body. `\{` makes it run until the matching `\}`
    fn body(
        &mut self,
        take: bool,
        body: &str,
        lines: &[String],
        next: usize,
        depth: usize,
    ) -> usize {
        let body = body.trim_start_matches([' ', '\t']);
        let (braced, body) = match body.strip_prefix("\\{") {
            Some(b) => (true, b.trim_start_matches([' ', '\t'])),
            None => (false, body),
        };
        if take {
            // a taken block's lines just run as normal; its `\}` is a no-op
            if body.is_empty() {
                return next;
            }
            return self.exec(body, lines, next, depth);
        }
        if !braced {
            return next;
        }
        let mut open = 1 + brace_delta(body);
        let mut i = next;
        while open > 0 && i < lines.len() {
            open += brace_delta(&lines[i]);
            i += 1;
        }
        i
    }
}

// `\{` opens, `\}` closes
fn brace_delta(s: &str) -> i32 {
    let b = s.as_bytes();
    let (mut d, mut i) = (0, 0);
    while i + 1 < b.len() {
        if b[i] == b'\\' {
            match b[i + 1] {
                b'{' => d += 1,
                b'}' => d -= 1,
                _ => {}
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    d
}

// drops each `\}`, but not the `}` of an escaped backslash (`\\}`).
// steps over escapes two chars at a time like brace_delta
fn strip_close(s: &str) -> Cow<'_, str> {
    if !s.contains("\\}") {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '\\' {
            match chars.next() {
                Some('}') => _ = out.pop(),
                Some(n) => out.push(n),
                None => {}
            }
        }
    }
    Cow::Owned(out)
}

// `..` ends `.de` and `.ig` by default; `.de X end` ends at `.end`
fn is_end(line: &str, end: &str) -> bool {
    line.strip_prefix(['.', '\''])
        .map(|r| r.trim_start_matches([' ', '\t']))
        .is_some_and(|r| r.split([' ', '\t', '\\']).next() == Some(end))
}

// the line that ends a `.de` or `.ig` body, or the end of the file
fn find_end(lines: &[String], from: usize, end: &str) -> usize {
    (from..lines.len())
        .find(|&i| is_end(&lines[i], end))
        .unwrap_or(lines.len())
}

fn skip_past_end(lines: &[String], from: usize, end: &str) -> usize {
    (find_end(lines, from, end) + 1).min(lines.len())
}

// roff args: split on spaces, `"..."` groups, `""` inside quotes is a literal `"`
// `tabs`: a tab between args (or inside a quoted one) comes out as an arg of
// its own, `"\t"`
fn split_args(s: &str, tabs: bool) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let mut args = Vec::new();
    let mut i = 0;
    loop {
        let mut tab = false;
        while i < c.len() && (c[i] == ' ' || c[i] == '\t') {
            tab |= c[i] == '\t';
            i += 1;
        }
        if i >= c.len() {
            break;
        }
        if tabs && tab && !args.is_empty() {
            args.push("\t".to_string());
        }
        let mut a = String::new();
        let quoted = c[i] == '"';
        if quoted {
            i += 1;
        }
        while i < c.len() {
            match c[i] {
                '"' if quoted && c.get(i + 1) == Some(&'"') => {
                    a.push('"');
                    i += 2;
                }
                '"' if quoted => {
                    i += 1;
                    break;
                }
                // `.It "NUL<tab>\e0"`: a tab ends a cell even inside quotes.
                // a run of them is one break, like between args
                '\t' if quoted && tabs => {
                    if !a.is_empty() || args.last().is_none_or(|l| l != "\t") {
                        args.push(std::mem::take(&mut a));
                        args.push("\t".to_string());
                    }
                    i += 1;
                }
                ' ' | '\t' if !quoted => break,
                '\\' if i + 1 < c.len() => {
                    a.push('\\');
                    a.push(c[i + 1]);
                    i += 2;
                }
                ch => {
                    a.push(ch);
                    i += 1;
                }
            }
        }
        // mdoc treats a bare `(` `.` `|` ... arg as punctuation, but a quoted one
        // is just text. `\&` keeps it text without changing how it looks
        if quoted && a.chars().count() == 1 && "([.,:;)]?!|".contains(a.as_str()) {
            a.insert_str(0, "\\&");
        }
        args.push(a);
    }
    args
}

// roff numbers: strictly left to right, no precedence. units are scaled to
// nroff basic units (1 char = 24u, 1 line = 40u), so `1m=24u` is true like in nroff
pub fn eval_num(s: &str) -> f64 {
    let mut p = Num {
        c: s.as_bytes(),
        i: 0,
    };
    p.expr()
}

struct Num<'a> {
    c: &'a [u8],
    i: usize,
}

impl Num<'_> {
    fn expr(&mut self) -> f64 {
        let mut v = self.term();
        while let Some(op) = self.op() {
            let r = self.term();
            let t = |b: bool| if b { 1.0 } else { 0.0 };
            v = match op {
                "+" => v + r,
                "-" => v - r,
                "*" => v * r,
                "/" if r != 0.0 => (v / r).trunc(),
                "%" if r != 0.0 => v % r,
                "/" | "%" => 0.0,
                "<" => t(v < r),
                ">" => t(v > r),
                "<=" => t(v <= r),
                ">=" => t(v >= r),
                "=" | "==" => t(v == r),
                "&" => t(v > 0.0 && r > 0.0),
                ":" => t(v > 0.0 || r > 0.0),
                "<?" => v.min(r),
                ">?" => v.max(r),
                _ => v,
            };
        }
        v
    }

    fn op(&mut self) -> Option<&'static str> {
        let rest = &self.c[self.i..];
        for op in [
            "<=", ">=", "==", "<?", ">?", "+", "-", "*", "/", "%", "<", ">", "=", "&", ":",
        ] {
            if rest.starts_with(op.as_bytes()) {
                self.i += op.len();
                return Some(op);
            }
        }
        None
    }

    fn term(&mut self) -> f64 {
        match self.c.get(self.i) {
            Some(b'(') => {
                self.i += 1;
                let v = self.expr();
                if self.c.get(self.i) == Some(&b')') {
                    self.i += 1;
                }
                v
            }
            Some(b'-') => {
                self.i += 1;
                -self.term()
            }
            Some(b'+') => {
                self.i += 1;
                self.term()
            }
            _ => {
                let start = self.i;
                while self
                    .c
                    .get(self.i)
                    .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
                {
                    self.i += 1;
                }
                let n: f64 = std::str::from_utf8(&self.c[start..self.i])
                    .ok()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0.0);
                let scale = match self.c.get(self.i) {
                    Some(b'm' | b'n' | b'M') => 24.0,
                    Some(b'v' | b'P') => 40.0,
                    Some(b'i') => 240.0,
                    Some(b'c') => 94.0,
                    Some(b'p') => 240.0 / 72.0,
                    Some(b'u' | b's' | b'z' | b'f') => 1.0,
                    _ => return n,
                };
                self.i += 1;
                n * scale
            }
        }
    }
}

// strings the man and mdoc macro packages define for you
fn predefined_string(name: &str) -> Option<&'static str> {
    Some(match name {
        "q" => "\"",
        "lq" | "Lq" => "“",
        "rq" | "Rq" => "”",
        "R" => "®",
        "Tm" => "™",
        "Ba" => "|",
        "Ne" => "≠",
        "Ge" => "≥",
        "Le" => "≤",
        "Gt" => ">",
        "Lt" => "<",
        "Pm" => "±",
        "If" => "∞",
        "Pi" => "π",
        "Na" => "NaN",
        "Am" => "&",
        "Br" => "[",
        "Ket" => "]",
        "Ua" => "↑",
        "Aa" => "´",
        "Ga" => "`",
        "S" => "",
        ".T" => "utf8",
        _ => return None,
    })
}

// ---- inline escapes ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Font {
    #[default]
    Regular,
    Bold,
    Italic,
    BoldItalic,
    Mono,
}

impl Font {
    fn from_name(name: &str) -> Font {
        match name {
            "B" | "3" | "CB" | "HB" | "TB" => Font::Bold,
            "I" | "2" | "CI" | "HI" | "TI" => Font::Italic,
            "BI" | "4" | "CBI" | "HBI" | "TBI" => Font::BoldItalic,
            "C" | "CW" | "CR" | "L" => Font::Mono,
            _ => Font::Regular,
        }
    }
}

/// current + previous font. roff fonts carry over from line to line, so the
/// parsers keep one of these around and reset it where the macros would
#[derive(Debug, Clone, Copy, Default)]
pub struct Fonts {
    cur: Font,
    prev: Font,
}

impl Fonts {
    pub fn current(&self) -> Font {
        self.cur
    }

    /// `B`, `I`, `CW`, ... or `P`/empty for "back to the previous one"
    pub fn set(&mut self, name: &str) {
        let next = match name {
            "" | "P" => self.prev,
            n => Font::from_name(n),
        };
        self.prev = self.cur;
        self.cur = next;
    }

    pub fn reset(&mut self) {
        *self = Fonts::default();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub font: Font,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inline {
    pub spans: Vec<Span>,
    /// line ended in `\c`: the next line carries on without a space
    pub joined: bool,
}

impl Inline {
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

/// text with escapes resolved, styling dropped
pub fn plain(s: &str) -> String {
    inline(s, &mut Fonts::default()).text()
}

// escapes that take a `'delimited'` arg, and ones that take a name (`x`, `(xx`, `[xxx]`)
const DELIMITED: &str = "hvwlLDxXRHSABbCNoZ";
const NAMED: &str = "fFgkmMnVY*$O";

/// one line's escapes -> spans. `\fB` etc change `fonts`, which carries over
pub fn inline(s: &str, fonts: &mut Fonts) -> Inline {
    let mut out = Inline::default();
    // most lines have no escapes: one span in the current font
    if !s.contains('\\') {
        if !s.is_empty() {
            out.spans.push(Span {
                text: s.to_string(),
                font: fonts.cur,
            });
        }
        return out;
    }
    let c: Vec<char> = s.chars().collect();
    let mut buf = String::new();

    let flush = |buf: &mut String, out: &mut Inline, font: Font| {
        if buf.is_empty() {
            return;
        }
        match out.spans.last_mut() {
            Some(last) if last.font == font => last.text.push_str(buf),
            _ => out.spans.push(Span {
                text: buf.clone(),
                font,
            }),
        }
        buf.clear();
    };

    let mut i = 0;
    while i < c.len() {
        if c[i] != '\\' || i + 1 >= c.len() {
            buf.push(c[i]);
            i += 1;
            continue;
        }
        let e = c[i + 1];
        i += 2;
        match e {
            '\\' | 'e' | 'E' => buf.push('\\'),
            '-' | '.' | '\'' | '`' => buf.push(e),
            ' ' | '~' => buf.push('\u{a0}'), // non-breaking space
            '0' => buf.push(' '),
            't' | 'a' => buf.push('\t'),
            // zero-width / spacing / motion bits that print nothing
            '&' | '|' | '^' | ')' | '%' | ':' | '/' | ',' | '{' | '}' | 'r' | 'u' | 'd' | 'p'
            | 'z' => {}
            'c' => {
                out.joined = true;
                break;
            }
            '"' | '#' | '!' | '?' => break,
            'f' => {
                let (name, j) = read_name(&c, i);
                i = j;
                flush(&mut buf, &mut out, fonts.cur);
                fonts.set(&name);
            }
            '(' | '[' => {
                let (name, j) = read_name(&c, i - 1);
                i = j;
                buf.push_str(&special(&name));
            }
            'C' => {
                let (name, j) = read_delimited(&c, i);
                i = j;
                buf.push_str(&special(&name));
            }
            'N' => {
                let (n, j) = read_delimited(&c, i);
                i = j;
                buf.extend(n.trim().parse::<u32>().ok().and_then(char::from_u32));
            }
            'o' => {
                // overstrike: show the first char
                let (s, j) = read_delimited(&c, i);
                i = j;
                buf.extend(plain(&s).chars().next());
            }
            'b' | 'Z' => {
                let (s, j) = read_delimited(&c, i);
                i = j;
                buf.push_str(&plain(&s));
            }
            's' => i = skip_size(&c, i),
            e if DELIMITED.contains(e) => i = read_delimited(&c, i).1,
            e if NAMED.contains(e) => {
                if e == 'n' && matches!(c.get(i), Some('+' | '-')) {
                    i += 1;
                }
                i = read_name(&c, i).1;
            }
            // unknown escape: roff prints the char
            other => buf.push(other),
        }
    }
    flush(&mut buf, &mut out, fonts.cur);
    out
}

// a name after an escape: `x`, `(xx` or `[anything]`. `i` points at the start
fn read_name(c: &[char], i: usize) -> (String, usize) {
    match c.get(i) {
        None => (String::new(), i),
        Some('(') => {
            let end = (i + 3).min(c.len());
            (c[i + 1..end].iter().collect(), end)
        }
        Some('[') => match c[i + 1..].iter().position(|&ch| ch == ']') {
            Some(p) => (c[i + 1..i + 1 + p].iter().collect(), i + 2 + p),
            None => (c[i + 1..].iter().collect(), c.len()),
        },
        Some(ch) => (ch.to_string(), i + 1),
    }
}

// `'...'` with any delimiter. nested escapes are skipped whole, since they
// can use the same delimiter (`\h'-\w'x'u'`)
fn read_delimited(c: &[char], i: usize) -> (String, usize) {
    let Some(&delim) = c.get(i) else {
        return (String::new(), i);
    };
    let start = i + 1;
    let mut j = start;
    while j < c.len() {
        if c[j] == '\\' && j + 1 < c.len() {
            let e = c[j + 1];
            j += 2;
            if DELIMITED.contains(e) {
                j = read_delimited(c, j).1;
            } else if e == '(' || e == '[' {
                j = read_name(c, j - 1).1;
            } else if NAMED.contains(e) {
                j = read_name(c, j).1;
            } else if e == 's' {
                j = skip_size(c, j);
            }
            continue;
        }
        if c[j] == delim {
            return (c[start..j].iter().collect(), j + 1);
        }
        j += 1;
    }
    (c[start..].iter().collect(), c.len())
}

// `\s+2`, `\s-1`, `\s0`, `\s12`, `\s(12`, `\s[12]`, `\s'12'`
fn skip_size(c: &[char], mut i: usize) -> usize {
    if matches!(c.get(i), Some('+' | '-')) {
        i += 1;
    }
    match c.get(i) {
        Some('(') => (i + 3).min(c.len()),
        Some('[') => read_name(c, i).1,
        Some('\'') => read_delimited(c, i).1,
        Some(d) if d.is_ascii_digit() => {
            let two = ('1'..='3').contains(d) && c.get(i + 1).is_some_and(|x| x.is_ascii_digit());
            i + if two { 2 } else { 1 }
        }
        _ => i,
    }
}

// `\(xx` / `\[name]` -> the char. unknown ones come out as U+FFFD so they're easy to spot
fn special(name: &str) -> String {
    if let Some(s) = special_char(name) {
        return s.into();
    }
    if let Some(s) = lookup(GREEK_AND_ACCENTS, name) {
        return s.into();
    }
    // `\[u00E9]`, `\[u0065_0301]` (only the base char is kept), `\[char233]`
    let code = if let Some(hex) = name.strip_prefix('u') {
        u32::from_str_radix(hex.split('_').next().unwrap_or(""), 16).ok()
    } else if let Some(dec) = name.strip_prefix("char") {
        dec.parse().ok()
    } else {
        None
    };
    if let Some(ch) = code.and_then(char::from_u32) {
        return ch.to_string();
    }
    if name.chars().count() == 1 {
        return name.into();
    }
    "\u{FFFD}".into()
}

fn lookup(table: &'static str, key: &str) -> Option<&'static str> {
    let mut w = table.split_whitespace();
    while let (Some(k), Some(v)) = (w.next(), w.next()) {
        if k == key {
            return Some(v);
        }
    }
    None
}

const GREEK_AND_ACCENTS: &str = "
    *a α *b β *g γ *d δ *e ε *z ζ *y η *h θ *i ι *k κ *l λ *m μ *n ν *c ξ *o ο *p π
    *r ρ *s σ ts ς *t τ *u υ *f φ *x χ *q ψ *w ω *A Α *B Β *G Γ *D Δ *E Ε *Z Ζ *Y Η
    *H Θ *I Ι *K Κ *L Λ *M Μ *N Ν *C Ξ *O Ο *P Π *R Ρ *S Σ *T Τ *U Υ *F Φ *X Χ *Q Ψ
    *W Ω 'a á 'e é 'i í 'o ó 'u ú 'y ý 'A Á 'E É 'I Í 'O Ó 'U Ú 'Y Ý `a à `e è `i ì
    `o ò `u ù `A À `E È `I Ì `O Ò `U Ù ^a â ^e ê ^i î ^o ô ^u û ^A Â ^E Ê ^I Î ^O Ô
    ^U Û :a ä :e ë :i ï :o ö :u ü :y ÿ :A Ä :E Ë :I Ï :O Ö :U Ü ~a ã ~n ñ ~o õ ~A Ã
    ~N Ñ ~O Õ ,c ç ,C Ç oa å oA Å /o ø /O Ø ss ß ae æ AE Æ oe œ OE Œ -D Ð Sd ð TP Þ
    Tp þ
";

fn special_char(name: &str) -> Option<&'static str> {
    Some(match name {
        // dashes and hyphens stay ascii so copied flags still work
        "hy" | "mi" | "\\-" => "-",
        "em" => "—",
        "en" => "–",
        "lq" | "Lq" => "“",
        "rq" | "Rq" => "”",
        "oq" => "‘",
        "cq" => "’",
        "aq" => "'",
        "dq" => "\"",
        "Bq" => "„",
        "bq" => "‚",
        "Fo" => "«",
        "Fc" => "»",
        "fo" => "‹",
        "fc" => "›",
        "bu" => "•",
        "ci" => "○",
        "sq" => "□",
        "lz" => "◊",
        "co" => "©",
        "rg" => "®",
        "tm" => "™",
        "de" => "°",
        "+-" => "±",
        "mu" => "×",
        "di" => "÷",
        ">=" => "≥",
        "<=" => "≤",
        "!=" => "≠",
        "==" => "≡",
        "~=" => "≅",
        "~~" => "≈",
        "ap" => "∼",
        "->" | "rh" => "→",
        "<-" | "lh" => "←",
        "<>" => "↔",
        "ua" => "↑",
        "da" => "↓",
        "rA" => "⇒",
        "lA" => "⇐",
        "hA" => "⇔",
        "uA" => "⇑",
        "dA" => "⇓",
        "la" => "⟨",
        "ra" => "⟩",
        "lB" => "[",
        "rB" => "]",
        "lC" => "{",
        "rC" => "}",
        "ti" | "a~" => "~",
        "ha" | "a^" => "^",
        "ga" => "`",
        "aa" => "´",
        "sl" => "/",
        "rs" => "\\",
        "ba" | "bv" | "or" => "|",
        "br" => "│",
        "ul" | "ru" => "_",
        "rn" => "‾",
        "sc" => "§",
        "ps" => "¶",
        "dg" => "†",
        "dd" => "‡",
        "pc" => "·",
        "md" => "⋅",
        "if" => "∞",
        "pd" => "∂",
        "gr" => "∇",
        "is" => "∫",
        "sr" => "√",
        "es" => "∅",
        "mo" => "∈",
        "nm" => "∉",
        "st" => "∋",
        "sb" => "⊂",
        "sp" => "⊃",
        "ib" => "⊆",
        "ip" => "⊇",
        "ca" => "∩",
        "cu" => "∪",
        "AN" => "∧",
        "OR" => "∨",
        "no" => "¬",
        "tf" => "∴",
        "pt" => "∝",
        "fa" => "∀",
        "te" => "∃",
        "lf" => "⌊",
        "rf" => "⌋",
        "lc" => "⌈",
        "rc" => "⌉",
        "pl" => "+",
        "eq" => "=",
        "**" => "∗",
        "at" => "@",
        "sh" => "#",
        "Do" => "$",
        "Eu" | "eu" => "€",
        "ct" => "¢",
        "Po" => "£",
        "Ye" => "¥",
        "Cs" => "¤",
        "fm" => "′",
        "sd" => "″",
        "12" => "½",
        "14" => "¼",
        "34" => "¾",
        "S1" => "¹",
        "S2" => "²",
        "S3" => "³",
        "r!" => "¡",
        "r?" => "¿",
        "OK" => "✓",
        "cr" | "CR" => "↵",
        "Ah" => "ℵ",
        "Im" => "ℑ",
        "Re" => "ℜ",
        "wp" => "℘",
        // the rest of mandoc_char(7)
        "%0" => "‰",
        "+e" => "ϵ",
        "+f" => "ϕ",
        "+h" => "ϑ",
        "+p" => "ϖ",
        "-+" => "∓",
        "-h" | "hbar" => "ℏ",
        "/L" => "Ł",
        "/l" => "ł",
        "/_" => "∠",
        "18" => "⅛",
        "38" => "⅜",
        "58" => "⅝",
        "78" => "⅞",
        "3d" => "∴",
        "<<" => "≪",
        ">>" => "≫",
        "=~" => "≅",
        "|=" => "≃",
        "ne" => "≢",
        "CL" => "♣",
        "DI" => "♦",
        "HE" => "♥",
        "SP" => "♠",
        "ff" => "ff",
        "fi" => "fi",
        "fl" => "fl",
        "Fi" => "ffi",
        "Fl" => "ffl",
        "Fn" => "ƒ",
        "IJ" => "Ĳ",
        "ij" => "ĳ",
        "Of" => "ª",
        "Om" => "º",
        "mc" => "µ",
        "a\"" => "˝",
        "a-" => "¯",
        "a." => "˙",
        "ab" => "˘",
        "ac" => "¸",
        "ad" => "¨",
        "ah" => "ˇ",
        "ao" => "˚",
        "ho" => "˛",
        "an" => "⎯",
        "bb" => "¦",
        "c*" => "⊗",
        "c+" => "⊕",
        "f/" => "⁄",
        "nb" => "⊄",
        "nc" => "⊅",
        "pp" => "⊥",
        "va" => "↕",
        "vA" => "⇕",
        "t+-" => "±",
        "tmu" => "×",
        "tdi" => "÷",
        "tno" => "¬",
        "sum" => "∑",
        "product" => "∏",
        "coproduct" => "∐",
        "integral" => "∫",
        "sqrt" => "√",
        // pieces of tall brackets
        "lt" | "bracelefttp" => "⎧",
        "lk" | "braceleftmid" => "⎨",
        "lb" | "braceleftbt" => "⎩",
        "rt" | "bracerighttp" => "⎫",
        "rk" | "bracerightmid" => "⎬",
        "rb" | "bracerightbt" => "⎭",
        "braceex" | "braceleftex" | "bracerightex" => "⎪",
        "bracketlefttp" => "⎡",
        "bracketleftex" => "⎢",
        "bracketleftbt" => "⎣",
        "bracketrighttp" => "⎤",
        "bracketrightex" => "⎥",
        "bracketrightbt" => "⎦",
        "parenlefttp" => "⎛",
        "parenleftex" => "⎜",
        "parenleftbt" => "⎝",
        "parenrighttp" => "⎞",
        "parenrightex" => "⎟",
        "parenrightbt" => "⎠",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(name: &str, args: &[&str]) -> Line {
        Line::Request {
            name: name.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
        }
    }
    fn text(s: &str) -> Line {
        Line::Text(s.into())
    }
    // read, then resolve escapes in text lines, for checking what a reader would see
    fn shown(src: &str) -> Vec<String> {
        read(src)
            .iter()
            .map(|l| match l {
                Line::Text(t) => plain(t),
                Line::Request { name, args } => format!(".{name} {}", args.join("|")),
            })
            .collect()
    }

    #[test]
    fn comments_and_continuations() {
        assert_eq!(
            read(".\\\" a comment\n'\\\" another\nkeep \\\" gone\n"),
            [text("keep ")]
        );
        assert_eq!(read("foo\\\nbar\n"), [text("foobar")]);
        // an escaped backslash at the end isn't a continuation
        assert_eq!(read("a\\\\\nb\n"), [text("a\\\\"), text("b")]);
        // a comment eats the trailing backslash too
        assert_eq!(read("a \\\" c \\\nb\n"), [text("a "), text("b")]);
    }

    #[test]
    fn blank_lines_are_sp() {
        assert_eq!(
            read("a\n\n  \nb\n"),
            [text("a"), req("sp", &[]), req("sp", &[]), text("b")]
        );
    }

    #[test]
    fn request_args() {
        assert_eq!(
            read(".TH \"GIT\" 1 \"a \"\"b\"\" c\"\n"),
            [req("TH", &["GIT", "1", "a \"b\" c"])]
        );
        assert_eq!(read(".  SH  NAME\n"), [req("SH", &["NAME"])]);
        assert_eq!(read(".Fl a\\ b c\n"), [req("Fl", &["a\\ b", "c"])]);
        assert_eq!(read(".\n'\n"), []);
    }

    #[test]
    fn strings() {
        assert_eq!(shown(".ds Aq '\nIt\\*(Aqs\n"), ["It's"]);
        assert_eq!(shown(".ds x \"  padded\n[\\*x]\n"), ["[  padded]"]);
        assert_eq!(shown(".ds a A\n.as a B\n\\*a \\*[a]\n"), ["AB AB"]);
        assert_eq!(shown("\\*(lqhi\\*(rq \\*(Tm\n"), ["“hi” ™"]);
        assert_eq!(shown("[\\*[nope]]\n"), ["[]"]);
        // `\*(` always takes exactly two chars
        assert_eq!(shown("[\\*(nope]\n"), ["[pe]"]);
        // `\\` in a definition is copy mode: stored as a single backslash
        assert_eq!(shown(".ds b \\\\fBx\\\\fR\n\\*b\n"), ["x"]);
        // strings that contain themselves don't hang
        assert_eq!(shown(".ds r \\*r\n[\\*r]\n"), ["[]"]);
    }

    #[test]
    fn macros_with_args() {
        let src = ".de Vb \\\" begin verbatim\n.ft CW\n.nf\n.ne \\\\$1\n..\n.Vb 3\ncode\n";
        assert_eq!(
            read(src),
            [
                req("ft", &["CW"]),
                req("nf", &[]),
                req("ne", &["3"]),
                text("code")
            ]
        );

        let src = ".de Q\n\\\\$2-\\\\$1 (\\\\n(.$ args, \\\\$0)\n..\n.Q a \"b c\"\n";
        assert_eq!(shown(src), ["b c-a (2 args, Q)"]);

        // empty macro swallows the call (pod2man's .IX)
        assert_eq!(
            read(".de IX\n..\n.IX Title \"X\"\nafter\n"),
            [text("after")]
        );
        // .am appends, custom end marker
        assert_eq!(
            read(".de M END\nx\n.END\n.am M\ny\n..\n.M\n"),
            [text("x"), text("y")]
        );
    }

    #[test]
    fn recursive_macro_terminates() {
        assert_eq!(read(".de a\n.a\n..\n.a\nok\n"), [text("ok")]);
    }

    #[test]
    fn rename_alias_remove() {
        assert_eq!(shown(".ds a 1\n.als b a\n.rm a\n[\\*a\\*b]\n"), ["[1]"]);
        assert_eq!(
            read(".de X\nx\n..\n.rn X Y\n.X\n.Y\n"),
            [req("X", &[]), text("x")]
        );
    }

    #[test]
    fn if_ie_el() {
        assert_eq!(
            shown(".ie n .ds x nroff\n.el .ds x troff\n\\*x\n"),
            ["nroff"]
        );
        assert_eq!(
            shown(".ie t .ds x troff\n.el .ds x nroff\n\\*x\n"),
            ["nroff"]
        );
        assert_eq!(shown(".if !t .ds y yes\n\\*y\n"), ["yes"]);
        assert_eq!(read(".if n text body\n"), [text("text body")]);
        assert_eq!(read(".if t text body\nafter\n"), [text("after")]);
    }

    #[test]
    fn braced_blocks() {
        // skipped, including nested blocks and `..` inside
        let src =
            ".if t \\{\\\n.ds z bad\n.if n \\{\\\nnested\n.\\}\n.de X\n..\nskipped\n.\\}\nkept\n";
        assert_eq!(read(src), [text("kept")]);
        // taken: lines run, the `\}` lines vanish
        let src = ".if n \\{\\\n.ds z good\n'br\\}\n\\*z\n";
        assert_eq!(shown(src), [".br ", "good"]);
        // `.el\{` with no space
        let src = ".ie n \\{\\\n.ds w a\n.\\}\n.el\\{\\\n.ds w b\n.\\}\n\\*w\n";
        assert_eq!(shown(src), ["a"]);
        // one-line block
        assert_eq!(shown(".if t \\{ hidden \\}\nshown\n"), ["shown"]);
        // an escaped backslash keeps the brace after it
        assert_eq!(shown("a\\\\}b\n"), ["a\\}b"]);
    }

    #[test]
    fn numeric_conditions_act_like_nroff() {
        assert_eq!(shown(".if \\n(.g .ds g yes\n\\*g\n"), ["yes"]);
        assert_eq!(
            shown(".if (\\n(.H=4u)&(1m=24u) .ds h bad\n[\\*h]\n"),
            ["[]"]
        );
        assert_eq!(
            shown(".if \\n(.H>23 .if \\n(.V>19 .ds h ok\n\\*h\n"),
            ["ok"]
        );
        assert_eq!(
            shown(".nr x 3\n.nr x +2\n.if \\nx>4 .ds a ok\n\\*a \\nx\n"),
            ["ok 5"]
        );
        assert_eq!(
            shown(".if dfoo .ds a bad\n.ds foo 1\n.if dfoo .ds a ok\n\\*a\n"),
            ["ok"]
        );
        assert_eq!(
            shown(".nr F 0\n.if rF .ds a ok\n.if rG .ds a bad\n\\*a\n"),
            ["ok"]
        );
    }

    #[test]
    fn string_compare() {
        assert_eq!(shown(".if '\\*(.T'utf8' .ds u ok\n\\*u\n"), ["ok"]);
        assert_eq!(shown(".if \"a\"b\" .ds u bad\n[\\*u]\n"), ["[]"]);
    }

    #[test]
    fn eval_left_to_right() {
        assert_eq!(eval_num("1+2*3"), 9.0); // no precedence in roff
        assert_eq!(eval_num("1+(2*3)"), 7.0);
        assert_eq!(eval_num("2>1&3<1"), 0.0);
        assert_eq!(eval_num("0:1"), 1.0);
        assert_eq!(eval_num("-3+5"), 2.0);
        assert_eq!(eval_num(".5v"), 20.0);
        assert_eq!(eval_num("7/0"), 0.0);
    }

    #[test]
    fn tr_and_ig() {
        assert_eq!(shown(".tr \\(*W-\n\\(*W\\(*W\n"), ["--"]);
        assert_eq!(shown(".tr ab\nabc\n"), ["bbc"]);
        assert_eq!(read(".ig\nhidden\n.SH no\n..\nshown\n"), [text("shown")]);
    }

    #[test]
    fn own_requests_never_leak() {
        let lines = read(".so man1/x.1\n.tm hello\n.lf 3\n.do SH x\n");
        assert_eq!(lines, [req("SH", &["x"])]);
    }

    fn spans(s: &str) -> Vec<(Font, String)> {
        inline(s, &mut Fonts::default())
            .spans
            .into_iter()
            .map(|s| (s.font, s.text))
            .collect()
    }

    #[test]
    fn fonts() {
        use Font::*;
        assert_eq!(
            spans("\\fBbold\\fR and \\fIit\\fP x \\f(CWmono\\f[] \\f[BI]bi\\f1"),
            [
                (Bold, "bold".into()),
                (Regular, " and ".into()),
                (Italic, "it".into()),
                (Regular, " x ".into()),
                (Mono, "mono".into()),
                (Regular, " ".into()),
                (BoldItalic, "bi".into()),
            ]
        );
        // fonts carry over to the next line
        let mut f = Fonts::default();
        inline("\\fBstart", &mut f);
        assert_eq!(inline("still bold\\fR", &mut f).spans[0].font, Bold);
        assert_eq!(f.current(), Regular);
    }

    #[test]
    fn special_chars() {
        assert_eq!(
            plain("\\(em \\[u00E9] \\(:a \\(*a \\[char65] \\N'66' \\C'bu' \\(aq"),
            "— é ä α A B • '"
        );
        assert_eq!(plain("\\-\\-help \\(mi1 \\e \\\\"), "--help -1 \\ \\");
        assert_eq!(plain("\\[nosuch]"), "\u{FFFD}");
    }

    #[test]
    fn invisible_escapes() {
        assert_eq!(
            plain("a\\h'-\\w'x'u'b\\s-2c\\s0\\s(12d\\m[blue]e\\m[]\\v'.5v'f"),
            "abcdef"
        );
        assert_eq!(plain("x\\&.\\|y\\^z\\%w\\:v"), "x.yzwv");
        assert_eq!(plain("\\kxa\\o'e\\''\\z_b\\X'tty: link'"), "ae_b");
        assert_eq!(plain("a\\ b\\~c\\0d"), "a\u{a0}b\u{a0}c d");
    }

    #[test]
    fn joined_lines() {
        let i = inline("foo\\cignored", &mut Fonts::default());
        assert!(i.joined);
        assert_eq!(i.text(), "foo");
    }
}
