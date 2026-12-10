// shared by the test files. each one uses only some of it
#![allow(dead_code)]

use lore::page::{Page, plain};

/// every page in tests/fixtures
pub const FIXTURES: &[&str] = &["tar.1", "ls.1", "find.1", "git.1", "config_data.1"];

pub fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

pub fn synopsis(p: &Page) -> Vec<String> {
    p.synopsis().iter().map(|t| plain(t)).collect()
}
