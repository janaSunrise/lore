<h1 align="center">lore</h1>

<p align="center">Beautiful man pages in the terminal.</p>

<p align="center">
  <img src="assets/lore.png" alt="lore showing the tar man page" width="760">
</p>

## Features

- **Section jumps**: `o` opens the options, `e` the examples. The status bar
  shows the current section.
- **Examples first**: the page's EXAMPLES are numbered and placed after the
  usage.
- **Options by mode**: on tar-style pages, options are grouped by the mode they
  apply to (`-c`, `-x`, …).
- **Search**: smart-case, with a match count (`3 of 68`).
- **Layout**: at most 100 columns wide by default, with aligned tables and hanging indents.
- **Page lookup**: uses the same search path as `man` (`MANPATH`, `PATH`,
  Xcode, `man.conf`). Accepts `3 printf`, `printf(3)` or a file path. Reads
  gzipped pages and follows `.so` links.
- **No runtime dependencies**: parses mdoc and man(7) itself, without `man`,
  `groff` or `mandoc`.
- **Pipes**: prints plain text when piped. Respects `NO_COLOR` and `MANWIDTH`.

## Installation

From source, with Rust 1.91 or later:

```sh
git clone https://github.com/janaSunrise/lore
cd lore
cargo install --path .
```

## Usage

```sh
lore tar               # open a page
lore 3 printf          # from a section
lore 'printf(3)'       # same thing
lore ./tool.1          # a file
lore --plain tar       # print the whole page
lore -w tar            # where the page lives
lore --theme nord tar  # other colours
```

| Key                   | Does                    |
| --------------------- | ----------------------- |
| `j` `k` `↓` `↑`       | line down, up           |
| `space` `b`           | page down, up           |
| `d` `u`               | half a page down, up    |
| `<` `>` `Home` `End`  | top, bottom             |
| `/` `n` `N`           | search, next, previous  |
| `e` `o`               | examples, options       |
| `?`                   | show the keys           |
| `q`                   | quit                    |

## Themes

`--theme` picks the colours. `catppuccin-mocha` is the default.

| Theme              | For                                 |
| ------------------ | ----------------------------------- |
| `catppuccin-mocha` | dark terminals                      |
| `catppuccin-latte` | light terminals                     |
| `rose-pine`        | dark terminals                      |
| `rose-pine-dawn`   | light terminals                     |
| `tokyo-night`      | dark terminals                      |
| `gruvbox`          | dark terminals                      |
| `nord`             | dark terminals                      |
| `ansi`             | your terminal's own 16 colours      |
| `none`             | no colours, same as `NO_COLOR`      |

## Config

lore reads `~/.config/lore/config.toml` (or `$XDG_CONFIG_HOME/lore/config.toml`,
or the file `LORE_CONFIG` names). Every key is optional.

```toml
theme = "tokyo-night"

# change any colour of the theme, as #rrggbb or a name like yellow
[colors]
heading = "#7dcfff"
flag = "yellow"

[pager]
width = 100                # widest the text gets in the terminal

[pages]
dirs = ["~/.local/man"]    # extra man folders, searched first
```

Flags win over the environment (`NO_COLOR`, `MANWIDTH`), which wins over the
file. A mistake in the file stops lore with the line it's on. Every key is
explained in [docs/config.md](docs/config.md).

## License

Apache-2.0 © 2026 Sunrit Jana. See [LICENSE](LICENSE).
