# Naskah

A TUI markdown note browser.

## Install

```sh
brew tap iman1704/tap
brew install iman1704/tap/naskah
```

The binary is not notarized by Apple. Homebrew clears the quarantine attribute
after installation; if you built or downloaded a binary manually and macOS
still blocks it, clear the attribute:

```sh
xattr -dr com.apple.quarantine "$(brew --prefix)/Cellar/naskah"
```

### Build from source

```sh
cargo install --locked --path .
```

Requires Rust 1.95 or newer.

## Getting started

Run Naskah from your notes directory, or point it at one via config:

```sh
naskah
```

On first run Naskah creates `~/.config/naskah/naskah.toml` (honours
`XDG_CONFIG_HOME`) with defaults:

```toml
# Directory Naskah opens on startup. Empty means the current working directory.
notes_dir = ""
# Editor used to open notes. Empty falls back to $EDITOR.
editor = ""
# Set to false to skip fetching remote images in the reader.
fetch_remote_images = true
# Treat [[wikilinks]] as followable links.
wikilinks = true
# External-link opener. Empty uses the platform default (open on macOS,
# xdg-open elsewhere).
link_opener = ""
# Theme name. Loads themes/<name>/theme.toml next to this file.
# Empty or "default" uses the built-in palette.
theme = ""
# Hide files and folders matched by .gitignore files under notes_dir.
respect_gitignore = false
```

Naskah also writes a commented reference theme to
`themes/example/theme.toml` beside the config file on startup. Copy it to
`themes/<name>/theme.toml`, edit the copy, and set `theme = "<name>"` in
`naskah.toml`. The example file is refreshed on every startup to match the
installed version, so don't edit it in place.

Set `notes_dir` to your notes folder (e.g. `~/notes`) and `editor` to your
preferred editor (e.g. `nvim`). If `editor` is empty, `$EDITOR` is used.

Core keys (`?` shows the full reference in-app):

- `j` / `k` or arrow keys — move
- `enter` / `l` — open directory or read note
- `h` — back to parent directory, `q` — quit (or back from the reader)
- `e` — edit note in external editor
- `space` / `v` — select one / select range, `esc` — clear selection
- `a` / `A` — new note / new folder, `R` — rename, `y` / `x` / `p` — copy / cut / paste, `d` — move to trash
- In the reader, `/` searches the open note (`enter` confirms, `n`/`N` step through matches, `esc` clears); type a link number then `enter` to follow it; `h`/`l` (or ←/→) move back/forward through reader history, `q`/`esc` return to the browser
- In the code viewer, `/` searches the open file (`enter` confirms, `n`/`N` step through matches, `esc` clears before closing), `e` edits, and `q`/`esc` return to the browser

## Features

- Directory-based browser for folders and `*.md` files, with vim-style navigation.
- Embedded markdown reader powered by [pulldown-cmark-mdcat](https://crates.io/crates/pulldown-cmark-mdcat), with a centered reading column and images on Kitty/Ghostty with Zellij compatibility.
- Numbered internal, wikilink, and external links in the reader, with anchor scrolling, follow history, an ambiguous-target chooser, external opening, and create-from-unresolved.
- Live refresh when notes or folders change on disk, keeping the cursor and selections in place.
- Edit notes in your own editor.
- File management: create, rename, copy, cut/paste, and trash (soft-delete, recoverable).
- Multi-select with `space` and `v` for bulk operations.
- Configurable UI and reader colour theme via `theme = "<name>"` and `themes/<name>/theme.toml`.

## Development

Run from source:

```sh
cargo run
```

Run the tests:

```sh
cargo test
```

Build the binary:

```sh
cargo build --locked --release
```

The binary is written to `target/release/naskah`.

## Roadmap

- Remap hotkeys
- Filter
- Search
- And more
