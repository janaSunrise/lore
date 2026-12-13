# Configuration

lore reads `~/.config/lore/config.toml`, or `$XDG_CONFIG_HOME/lore/config.toml`
when that variable holds an absolute path. Set `LORE_CONFIG` to use another
file. Without a file, lore uses its defaults.

Every key, set to its default:

```toml
# catppuccin-mocha, catppuccin-latte, rose-pine, rose-pine-dawn,
# tokyo-night, gruvbox, nord, ansi or none
theme = "catppuccin-mocha"

# colours that replace the theme's, see below
[colors]

[pager]
# widest the text gets in the terminal
width = 100

[pages]
# man folders searched before MANPATH and the system ones
dirs = []
```

## Colours

Each key in `[colors]` is a slot, and its value is a colour: `#rrggbb`, a
terminal colour name such as `yellow` or `bright blue`, a 256-colour index such
as `"238"`, or `reset` for the terminal's default. The colours apply to
whichever theme is in use, including one picked with `--theme`.

```toml
[colors]
flag = "#ff5555"
hit = "238"
```

| Slot      | Paints                                                 |
| --------- | ------------------------------------------------------ |
| `text`    | key names in the status bar and the keys box           |
| `base`    | text on the badge and on the current search match      |
| `name`    | page and command names                                 |
| `title`   | section names, the badge, C types                      |
| `heading` | subheadings, option groups such as `Create -c`         |
| `label`   | `usage`, references such as `ls(1)`, links, functions  |
| `muted`   | the source line, counts, `see also`, list markers      |
| `border`  | the header box and the rules                           |
| `number`  | example numbers, literals                              |
| `code`    | example commands, monospace text                       |
| `flag`    | flags                                                  |
| `arg`     | arguments                                              |
| `path`    | file paths                                             |
| `env`     | environment variables                                  |
| `hit`     | the background of search matches                       |
| `current` | the background of the current match                    |

## Width

`width` only caps the text. A narrower terminal still wins, and `MANWIDTH`
overrides it. Output to a pipe ignores it and uses `COLUMNS`, or 80.

## Man folders

Each folder in `dirs` is laid out like a `MANPATH` entry, with `man1`, `man3`
and so on inside. A leading `~/` is your home folder. Folders that don't exist
are skipped.

## Precedence

Flags beat environment variables, which beat the config file. So `NO_COLOR`
turns off the colours of a theme set in the file, and `--theme` turns them back
on.

A mistake in the file stops lore with the line it's on:

```
lore: /home/you/.config/lore/config.toml: line 3: no colour slot "heding", try one of text, base, …
```
