pub mod config;
pub mod locate;
pub mod man;
pub mod mdoc;
pub mod page;
pub mod pager;
pub mod render;
pub mod roff;
pub mod theme;

/// roff source to a page, picking mdoc or man(7)
pub fn parse(src: &str) -> page::Page {
    let lines = roff::read(src);
    if mdoc::detect(&lines) {
        mdoc::parse(&lines)
    } else {
        man::parse(&lines)
    }
}
