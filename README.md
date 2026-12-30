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
# Show line numbers in the standalone code viewer (not the Markdown reader).
code_line_numbers = true
```

`code_line_numbers` is optional and defaults to `true` when omitted. Set it to
`false` to hide the code viewer's dim, right-aligned gutter; it never changes
the Markdown reader. Existing config files are not rewritten on load. In the
code viewer, the header also shows the visible inclusive 1-based source-line
range and total line count alongside the scroll percentage, adapting on
narrow terminals.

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
- In the code viewer, `/` searches the open file (`enter` confirms, `n`/`N` step through matches, `esc` clears before closing), `e` edits, and `q`/`esc` return to the browser. Its line navigation is independent of Markdown reader numbered links:
  - `g` / `Home` go to the top and `G` / `End` go to the bottom. `<n>g` (lowercase `g` confirms; `enter` does not) goes to 1-based source line `n` (`0g` goes to the top; leading zeros are accepted; out-of-range targets and numeric overflow go to the bottom). A target already on screen leaves the scroll position unchanged; an offscreen target is centered where possible and clamped at the boundaries.
  - After lowercase `<n>g`, the resolved target's entire visible row uses the theme cursor background for 3 seconds: the gutter number keeps the full cursor foreground/background + bold, gap/source/trailing cells to the edge get the cursor background, and syntax/search foregrounds and modifiers are preserved (only the background changes). `0g` targets line 1, valid lines target themselves (even when visible), out-of-range/overflow targets the last line, and empty files show no highlight. A new `<n>g` replaces it; closing or opening/attempting another code file clears it. With `code_line_numbers = false`, jumps work without a highlight. The event loop caps its normal poll timeout by the remaining deadline and expires the highlight before redrawing, with no extra keypress or separate timer thread.
  - Typing digits outside search editing shows the pending entry in the help row. `backspace` removes the last digit, `esc` cancels only the pending entry, `<n>G` clears the entry and goes to the bottom, and any unrelated key cancels the entry without performing its normal action (`Ctrl-C` still quits).
  - While editing a `/` query, digits stay query text and search keys keep precedence. Pending entry resets when the viewer closes or another file is opened. Markdown reader numbered-link digit entry is unchanged.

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
