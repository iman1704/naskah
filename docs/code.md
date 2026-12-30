# `code`

Source: `src/code.rs`

## Purpose

Read-only viewer state for non-markdown code and text files. Reads one file synchronously, highlights it with syntect using the active theme's `[syntax]` palette, and exposes the highlighted lines plus scroll and in-file search state for rendering. Editing stays in the external editor.

## What it handles

- Reading a file as UTF-8 text with hard caps: files over 2 MiB (`MAX_BYTES`) or over 100,000 lines (`MAX_LINES`) are rejected, as are binary files (any NUL byte), invalid UTF-8, missing/unreadable files, and non-regular files.
- Expanding tabs to 4-column tab stops (`TAB_WIDTH`) before highlighting and rendering.
- Syntax lookup lazily on first open: a process-wide `SyntaxSet::load_defaults_newlines()` is loaded once and queried with `find_syntax_for_file(path)`. Files with no matching syntax (for example `.txt` or unknown extensions) render as plain text in the syntax theme's text colour; they never error.
- Highlighting each line with syntect's `HighlightLines`, converting foreground colours and bold/italic/underline font styles into ratatui `Line`/`Span` values. Colours come from `Theme::code_syntax_theme()`: the theme's `[syntax]` table when set, otherwise the built-in `SyntaxTheme::default()` palette. Highlighting failures fall back to plain text for that line.
- Scroll state: `scroll_by`, `page_by` by the viewport height, `top`, `bottom`, `scroll_to`, with clamping to `max_scroll()` and a rounded `percent()` (100 when everything fits).
- One-based line navigation: `line_count`, `visible_line_range` (inclusive first/last visible source lines, `None` for an empty file or zero-height viewport, computed from the clamped scroll offset), and `go_to_line`. `go_to_line` takes a 1-based source line — unlike the zero-based scroll offset of `scroll_to` — where `0` goes to the top, a line past `line_count()` (including a saturated `usize::MAX`) goes to the bottom, an already-visible line leaves the viewport put, and an offscreen line is centered where possible then clamped to the file. Empty files stay clamped at the top.
- Resize updates only the viewport height and clamps the scroll offset; lines are clipped at draw time and never reflowed, so search matches and the current selection stay valid.
- In-file search uses the shared rendered-line engine from `reader_search`: literal case-insensitive matches, live anchor selection, wrap-around next/previous, per-line highlight ranges, and minimal scroll-into-view. Clearing or cancelling search does not scroll.
- Live reload: `reload_if_changed()` compares a file stamp (length + modification time) and reloads/highlights only when it differs. `reload()` always re-reads. A failed reload returns an error and keeps the last good lines, stamp, and search state unchanged so the viewer can stay open. Scroll position is preserved across reloads and clamped to the new content. Successful reloads recompute search matches and preserve the current match by line text and within-line occurrence when possible (otherwise closest to its previous line) without moving the viewport; scroll-into-view happens for live query updates and `n`/`N`.

## What it does not handle

- No drawing, layout, or clipping to terminal width; that belongs to `src/ui/code.rs`.
- No key handling, opening dispatch, or watcher wiring; that lives in `src/app`.
- No built-in editing or writing; external editing runs through `src/editor.rs`.
- No markdown rendering, link extraction, note metadata, rendered line-number gutter, wrapping toggle, horizontal scrolling, or syntax diagnostics.
- No theme parsing or new theme keys; it consumes `Theme::code_syntax_theme()` from `src/ui/theme.rs`.

## Dependencies

- `std::fs`, `std::io`, `std::time` — file reads, metadata, and modification stamps.
- `std::sync::OnceLock` — lazily loaded process-wide syntax set.
- `syntect` — syntax lookup, line highlighting, and theme colours (`default-syntaxes`, `parsing`, `regex-fancy` features).
- `ratatui` — `Line`, `Span`, `Style`, and `Color` values produced by highlighting.
- `unicode-width` — display-width-aware tab stop expansion.
- `crate::ui::theme` — the active `Theme` and its syntect palette.
- `crate::reader_search` — shared matching, selection, identity, and highlight-range engine.
- `thiserror` — typed open/reload errors.

## Public API

```rust
pub const CHROME_ROWS: u16 = 3;
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_LINES: usize = 100_000;
pub const TAB_WIDTH: usize = 4;

pub fn content_height(height: u16) -> usize;

pub enum CodeError {
    Read { path: PathBuf, source: std::io::Error },
    TooLarge { path: PathBuf },
    TooManyLines { path: PathBuf },
    NotText { path: PathBuf },
}

pub struct CodeSearch { /* private */ }

impl CodeSearch {
    pub fn query(&self) -> &str;
    pub fn editing(&self) -> bool;
    pub fn is_active(&self) -> bool;
    pub fn matches(&self) -> &[MatchRange];
    pub fn current_index(&self) -> Option<usize>;
    pub fn current_match(&self) -> Option<MatchRange>;
    pub fn position(&self) -> usize;
    pub fn total(&self) -> usize;
    pub fn highlights(&self, line: usize) -> Vec<HighlightRange>;
}

pub struct CodeViewer { /* private */ }

impl CodeViewer {
    pub fn open(path: &Path, viewport: usize, theme: &Theme) -> Result<Self, CodeError>;
    pub fn path(&self) -> &Path;
    pub fn lines(&self) -> &[ratatui::text::Line<'static>];
    pub fn line_count(&self) -> usize;
    pub fn scroll(&self) -> usize;
    pub fn max_scroll(&self) -> usize;
    pub fn visible_line_range(&self) -> Option<(usize, usize)>;
    pub fn percent(&self) -> u16;
    pub fn resize(&mut self, width: u16, viewport: usize);
    pub fn reload_if_changed(&mut self) -> Result<bool, CodeError>;
    pub fn reload(&mut self) -> Result<(), CodeError>;
    pub fn scroll_by(&mut self, delta: isize);
    pub fn page_by(&mut self, pages: isize);
    pub fn top(&mut self);
    pub fn bottom(&mut self);
    pub fn scroll_to(&mut self, scroll: usize);
    pub fn go_to_line(&mut self, line: usize);
    pub fn search(&self) -> &CodeSearch;
    pub fn start_search(&mut self);
    pub fn clear_search(&mut self);
    pub fn update_search_query(&mut self, query: &str);
    pub fn confirm_search(&mut self);
    pub fn cancel_search(&mut self);
    pub fn is_search_active(&self) -> bool;
    pub fn is_search_editing(&self) -> bool;
    pub fn search_query(&self) -> &str;
    pub fn search_matches(&self) -> &[MatchRange];
    pub fn search_current_position(&self) -> usize;
    pub fn search_total(&self) -> usize;
    pub fn search_highlights(&self, line: usize) -> Vec<HighlightRange>;
    pub fn next_match(&mut self) -> bool;
    pub fn previous_match(&mut self) -> bool;
}
```

- `CodeError` messages include the path; `NotText` covers invalid UTF-8 and binary (NUL-containing) files, while `TooLarge` and `TooManyLines` enforce the caps before highlighting.
- `open` starts with scroll 0 and the viewport passed by the app (`content_height(terminal_height)`). It is synchronous.
- `scroll_to` and `scroll()` use a zero-based scroll offset, while `line_count`, `visible_line_range`, and `go_to_line` use one-based source lines. `visible_line_range` clamps the scroll offset to `max_scroll()` and returns an inclusive `(first, last)` pair, or `None` for an empty file or zero-height viewport. `go_to_line(0)` goes to the top; a line past `line_count()` (including `usize::MAX`) goes to the bottom; an already-visible line does not move the viewport; an offscreen line is centered (`target - viewport / 2` in zero-based terms) and then clamped.
- `percent()` returns 100 when `max_scroll()` is 0, otherwise `(scroll * 100 + max / 2) / max`, rounded to the nearest percent.
- `reload_if_changed()` returns `Ok(true)` when it reloaded and `Ok(false)` when the stamp matched; on error the previous lines, scroll, and search remain in place.
- `resize` ignores width (clipping happens in the renderer) and clamps scroll to the new content height without recomputing search.
- `start_search` anchors at the current scroll line. Query updates select the first match at/after that anchor with wrap-around; `next_match` and `previous_match` return `false` when there are no matches. Positions are one-based, with `0` meaning no current match.
- `MatchRange` and `HighlightRange` are shared with `reader_search`; byte offsets address the concatenated text of a rendered line. The UI can split spans at these offsets while preserving syntax styles.

## Example

```rust
let theme = Theme::default();
let mut viewer = CodeViewer::open(Path::new("/notes/main.py"), 20, &theme)?;
viewer.page_by(1);
viewer.start_search();
viewer.update_search_query("needle");
viewer.confirm_search();
if let Some(current) = viewer.search().current_match() {
    for range in viewer.search_highlights(current.line) {
        // split the rendered spans at range.start..range.end and style them
    }
}
if viewer.reload_if_changed()? {
    // new lines and highlights are ready; search was recomputed
}
```
