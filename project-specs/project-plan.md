# 'Naskah' Rust Project Plan

## Summary

Rust port of Naskah, developed in `naskah-rust/`. The Go application stays untouched until the Rust version reaches parity. This first Rust milestone focuses on the browser UI, file management, live directory refresh, external editing, and the first reader iteration.

The Rust version keeps Naskah's core experience:
- Easy note navigation UI
- Live directory updates that keep the cursor and selections in place
- Internal file operations with a recoverable trash
- External editing without a built-in editor

The first reader iteration renders markdown and scrolls; live reload, reader editing, reader images, and clickable links remain deferred. The same binary name, config file, and trash directory are used so the Rust app can eventually replace the Go app without changing user setup.

## MVP features description

**Note browsing UI**

- Directory-based navigation with vim keys and arrow keys.
- Refresh the current folder's listing automatically when another application adds, removes, or renames entries, keeping the cursor and surviving selections.
- Header with the brand, a left-truncated breadcrumb, and a right-side summary of visual mode, clipboard, selection, note count, and position.
- Grouped `FOLDERS`/`NOTES` list with one blank row between sections.
- Cursor row with an inset tint and accent rail; a two-cell glyph gutter for selection and clipboard indicators.
- Note titles drop the `.md` extension and show a dim relative date (`Today`, `Yesterday`, a weekday, or a short date). Dates are omitted when the terminal is too narrow.
- Status row, help overlay, and inline error/validation row.
- Empty folders show `no markdown notes here — a new note · A new folder`.
- Layout follows the Go app closely. Exact colors and date label strings are decided during development.
- `enter`/`l`/`right` enters directories. On a note it shows a short status that reader mode is not part of this milestone.
- `e` opens the selected note in the external editor.

**File management**

- Copy (`y`), cut (`x`), paste (`p`), trash (`d`), new note (`a`), new folder (`A`), and rename (`R`).
- Multi-selection with `Space`; `v` starts and commits a Vim-style range that `j`/`k` extend.
- Selection and clipboard indicators in the list and header.
- `esc` cancels the active overlay or prompt; otherwise it clears visual mode, all selections, and the clipboard in one press.
- Internal clipboard: copy keeps entries for repeated pastes, cut removes successfully moved entries, and the clipboard survives navigation.
- External refreshes keep the clipboard as-is. Missing sources are dropped when pasting.
- `y`/`x` leave the selection intact until paste or `esc`. Paste clears the selection and puts the cursor on the last successfully pasted entry.
- Copy/cut/trash use the effective selection, falling back to the cursor entry. Rename, edit, and open use the cursor entry only.
- Name validation: trimmed names must not be empty, `.`, `..`, hidden, contain path separators or control characters, or exceed 255 bytes.
- Collision suffixes are used for create, copy, move, rename, and trash (`name.1.md`, `name.2.md`; folders `name.1`, `name.2`).
- New notes get `.md` appended when missing. Renames preserve the `.md` extension for markdown notes.
- Folder copies are recursive, symlinks are copied as symlinks, and copying a folder into itself or a descendant is rejected.
- Moves use a copy-then-remove fallback across filesystems.
- Trash is a flat directory at `$XDG_DATA_HOME/naskah/trash` or `~/.local/share/naskah/trash`, matching the Go app.
- Bulk operations attempt every entry, continue after failures, refresh after successes, and report `copied 2 of 3 items: <first error>` style summaries.
- Rename updates matching and descendant paths in the selection and clipboard. Trash filters affected entries out.
- File operations run synchronously; a large copy can pause the UI in this milestone.
- `d` confirms with `Trash "name"? (y/N)` or `Trash 3 items? (y/N)`.
- New note, new folder, and rename prompts appear in the status row; validation errors appear under the header and keep the prompt open.

**Edit mode**

- Use the configured external editor, falling back to `$EDITOR`, with the configured command split into a program and arguments (so `code --wait` works).
- Closing the editor returns to the browser and refreshes the listing and note dates.
- Editor start and exit errors appear in the UI.
- No built-in editing; all writing stays with the external editor.

**Reader mode (first iteration)**

- `enter` on a note opens it in an embedded reader; `e` remains the way to change a note.
- Render markdown in-process with mdcat's Ratatui renderer and wrap it to a centered column capped at 100 cells.
- Header shows the note path and scroll percentage; the help row shows the reader keys.
- Scroll line by line with `j`/`k` or `↑`/`↓`, page with `PgUp`/`PgDn`, jump to the top or bottom with `g`/`G`, and return to the browser with `q`/`h`/`Esc` without moving the cursor.
- Resizing reflows the note at the new column width and keeps the approximate reading position.
- Read and render errors stay in the browser message row.
- Live note reload, reader editing, reader images on Kitty/Ghostty, and clickable links remain deferred.

**Configuration**

- Same file as the Go app: `$XDG_CONFIG_HOME/naskah/naskah.toml`, falling back to `~/.config/naskah/naskah.toml`.
- Minimal configuration: `notes_dir` and `editor`.
- Empty `notes_dir` means the current working directory; a leading `~` or `~/` expands to home.
- Create the config file with defaults on first run.
- Unknown keys, including the legacy `pager` entry, are ignored and the file is left untouched.
- No markdown renderer binary or pager is configured.

**Deployment**

- macOS and Linux only.
- CI runs formatting, clippy, and tests for the Rust project.
- Ship as a single binary per platform.
- Homebrew deployment follows after the Rust version reaches parity, including the reader.

## Dev notes

- Focus on making development as simple as possible.
- Prefer small, readable Rust modules with one responsibility. Split a file when it stops being comfortable to read.
- Focused test suites, don't test for every possible case.
- Tech stack: Rust, ratatui for the TUI, crossterm for input/terminal control, notify for folder watching, other libraries to be decided during development.
- The event loop is single-threaded with a periodic crossterm poll. The folder watcher runs on its own thread and sends events over a channel. No Tokio or async runtime is used.
- Filesystem operations are synchronous. Background file operations are not part of this milestone.
- The Go application remains in the repository and untouched while the Rust version is developed.
- No logging subsystem is added in this milestone. Startup errors go to stderr; runtime errors go to the UI.
- Use the same `naskah` binary name, config path, and trash directory as the Go app.
- Match the existing layout closely, but do not block the Rust work on final color values or date label strings. Decide those during development.
- Prefer `PathBuf`/`OsString` for filesystem paths and display non-UTF-8 names lossily; keep file operations byte-exact.

## Proposed tech stack

| Area | Choice | Why |
| --- | --- | --- |
| Language | Rust stable, edition 2024 | Single native binary per platform; macOS and Linux targets only |
| TUI runtime | `ratatui` | Custom row rendering, scrolling, overlays, and a testable renderer |
| Terminal backend | `crossterm` | Raw mode, alternate screen, key/resize events, terminal suspend |
| State model | `Msg`/`Effect` state machine in `app` | Keeps behavior testable without a terminal |
| CLI | `clap` with `--help`/`--version` | No positional arguments; minimal command surface |
| Config | `serde` + `toml` with manual XDG resolution | Matches `~/.config` and `~/.local/share` on macOS, unlike platform-dir crates |
| File watching | `notify` + watcher thread and `std::sync::mpsc` | Native watchers without an async runtime |
| File operations and trash | standard library `std::fs` + internal `files` module | Recursive copy, symlink handling, and XDG flat trash without extra runtime dependencies |
| External editor | `std::process::Command` with terminal suspend/resume | Keeps the browser state while the editor owns the terminal |
| Markdown rendering | `pulldown-cmark-mdcat` with its `ratatui` feature | In-process mdcat renderer producing Ratatui text; no external renderer or pager |
| Text width | `unicode-width`, `unicode-segmentation` | Correct truncation, padding, and prompt cursor movement |
| Time | `chrono` | Local-time relative date labels |
| Errors | `thiserror` | Typed module errors and clear UI messages |
| Tests | `tempfile`, ratatui `TestBackend` | Filesystem tests and render smoke tests without a real terminal |

Explicit non-goals for this milestone: no reader live reload, reader editing, reader images/Kitty graphics, clickable links, search, tags, link navigation, tabs, themes, mouse support, OS clipboard, undo, trash browser/restore, built-in editor, external pager, Windows support, or background file operations.

## Proposed project directory structure

Single crate with a thin binary and a library surface for tests. `app` owns UI state; `ui` renders it; `browser`, `files`, `config`, `editor`, `reader`, and `watch` contain no TUI code.

```text
naskah-rust/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── project-plan.md
├── TODO.md
├── AGENTS.md
├── src/
│   ├── main.rs          # terminal lifecycle, event loop, effect execution
│   ├── lib.rs           # exposes modules for integration tests
│   ├── config.rs        # load ~/.config/naskah/naskah.toml, defaults, path/editor resolution
│   ├── browser.rs       # list dirs + *.md, sorting, note metadata
│   ├── reader.rs        # read, render, reflow, and scroll the open note
│   ├── files/
│   │   ├── mod.rs       # validate names, create, rename, copy, move
│   │   └── trash.rs     # XDG trash resolution, collision handling, move-to-trash
│   ├── editor.rs        # editor argv building and terminal suspend/resume
│   ├── watch.rs         # folder watcher and event filtering
│   ├── app/
│   │   ├── mod.rs       # App state
│   │   ├── message.rs   # Msg and Effect types
│   │   ├── update.rs    # key and event routing
│   │   ├── selection.rs # multi-selection and visual range
│   │   ├── clipboard.rs # copy/cut state and path updates
│   │   ├── prompt.rs    # new/rename prompt state
│   │   └── refresh.rs   # listing reconciliation
│   └── ui/
│       ├── mod.rs       # draw()
│       ├── theme.rs     # style tokens; final colors decided during development
│       ├── layout.rs    # header, message row, list, status
│       ├── reader.rs    # centered markdown column, reader header, help row
│       ├── browser.rs   # grouped list, cursor, glyphs, dates
│       ├── help.rs      # key reference overlay
│       ├── prompt.rs    # prompt and trash confirmation rendering
│       └── text.rs      # width-aware truncation and padding
├── tests/
│   ├── browser.rs
│   ├── files.rs
│   ├── config.rs
│   ├── ui.rs
│   └── app_flow.rs
└── docs/
    ├── app.md
    ├── browser.md
    ├── config.md
    ├── editor.md
    ├── files.md
    ├── reader.md
    ├── ui.md
    └── watch.md
```

Notes:

- `src/main.rs` stays thin: parse the CLI, load config, start the TUI, and map startup errors to stderr.
- `src/lib.rs` exposes modules so integration tests can exercise the app without launching a terminal.
- `app` owns all UI state, including selection, clipboard, prompts, and watcher reconciliation.
- `browser` and `files` own no UI state, so file behavior stays testable on its own.
- `editor` owns only process construction and terminal suspend/resume; `watch` owns only watcher setup and event filtering.
- Use the same `naskah` binary name, config path, and trash directory as the Go app.
- Colors and date label strings are placeholders until the polish pass.

## Deferred Rust parity

- Reader live reload of the open note while preserving the reading position.
- Reader edit hotkey returning to the reader after the external editor exits.
- Reader images on Kitty/Ghostty.
- Clickable links and a reader error row.
- Homebrew packaging after the Rust app reaches feature parity.
- Windows support, if it is ever wanted.

## Post MVP features

List of ideas. Not in any order of importance.

- UI redesign

- Full linking support, see [linking](linking.md) for the full spec (Tier 0 MVP first):
  - Tier 0: followable `[...](...)` / `[[...]]` / bare URLs, numbered from the note footer's link references in document order; type a number and press Enter to follow it, with a help-row target preview, create-from-unresolved and an ambiguous-link chooser. In-memory synchronous index over the `notes_dir` vault; plain folders plus Obsidian basics only.
  - Tier 1 (deferred): embeds/transclusion, backlinks panel, fuzzy insert, frontmatter/tag/footnote indexes, peek, mailto/local-file opener.
  - Tier 2 (deferred): rename/move rewriting with preview, citations, typed links, health views, Denote/ID presets.

- Color themes

- Configs:
  - Scrolling speed
  - Delete immediately/with confirmation
  - Remap hotkeys
  - Text width
  - Alignment (left, centre(default), right)

- Search, see [search](search.md) for the full spec:
  - `/` from the browser opens a live, full-screen, vault-wide search (titles, paths, headings, front-matter `description`, body text, plus filenames of allowed code files), one row per result, ranked by a weighted field score. Snapshot scanned on open; no reader find in the MVP.
  - Inline (in-note) find in the reader, see [reader-search](reader-search.md): `/` opens a live case-insensitive substring search over the rendered reader text with highlighted matches, `Enter` confirms, `n`/`N` cycle matches, and `Esc` clears before closing.
  - Inline (in-file) find in the code viewer, see [code-reader-search](code-reader-search.md): mirrors reader search over the rendered code lines, sharing the matching/state engine; literal, case-insensitive, non-overlapping, with no LSP or regex.

- Code reading, see [code-reading](code-reading.md) for the full spec:
  - Read-only viewer for programming-language, config-format, and plain-text files listed beside Markdown notes in the browser's `FILES` section; when no code files are visible, the section is `NOTES`. The code-file glyph/icon is to be decided during development, and editing stays with the external editor (`e`). Parallel viewer beside the markdown reader — the markdown rendering pipeline and link index stay markdown-only, while search additionally lists allowed code files by filename only (no body text). Highlighting reuses the existing `syntect` dependency and `[syntax]` theme tokens (no new theme keys or dependencies); file visibility is configurable and markdown-only by default.

- Tabs to open multiple notes in reader view at the same time

- Background file operations for large folders

- HTML parsing (see `1. HTML Parsing` below)

- Table of contents

### 1. HTML Parsing

Goal: let Newsboat use Naskah as its `html-renderer`, as a drop-in
replacement for `html-renderer "pandoc -f html -t markdown"`.

Scope decision (agreed): filter only, full conversion. No URL fetching,
no Readability extraction, no TUI changes.

- Newsboat already downloads the article and pipes article HTML to the
  renderer's stdin, then displays stdout. So Naskah only needs a
  stdin-HTML to stdout-Markdown filter. `naskah <link>` fetching is out
  of scope for this slice.
- Full-page conversion only. No article-content extraction; if the HTML
  is a full feed page with nav/chrome, it converts as-is.

UX:

- `echo "<h1>hi</h1>" | naskah --to-markdown` reads HTML from stdin,
  writes Markdown to stdout.
- `naskah article.html --to-markdown` reads one HTML file, writes
  Markdown to stdout (same conversion; useful for testing).
- `naskah` with no flag keeps the existing TUI browser behavior.
- Newsboat config: `html-renderer "naskah --to-markdown"`.
- Filter mode must not require a TTY and must not init ratatui; branch
  in `main.rs` before `ensure_terminal()`.

Behavior:

- New `src/convert.rs` with `pub fn html_to_markdown(html: &str)`
  backed by `htmd` (turndown-style, tables, `skip_tags` for
  `script`/`style`). Empty input yields empty output.
- New `docs/convert.md` per module-doc rule; export from `src/lib.rs`.
- Conversion errors go to stderr with non-zero exit; broken-pipe on
  stdout exits quietly (Newsboat closed the pager).
- No config keys, no watcher/editor/reader changes.

Tech:

- Add `htmd` crates.io dependency (HTML to Markdown, `html5ever`
  backend). Record it in `THIRD-PARTY-NOTICES.md`.
- CLI via existing `clap` derive in `src/main.rs`: optional positional
  HTML file path plus `--to-markdown` flag.

Tests (focused, no full-suite runs beyond `cargo test` at the end):

- Unit tests in `src/convert.rs`: headings, links, tables, skipped
  `script`/`style`, empty input.
- Integration test `tests/convert.rs` with real feed fixtures:
  stdin path and file path produce the same Markdown.
- `cargo fmt` and `cargo clippy -- -D warnings` stay clean.

Explicit non-goals: no `http(s)` fetching, no Readability
(`dom_smoothie`), no TUI reader launch from Newsboat, no caching,
no `--stdout <url>`.
