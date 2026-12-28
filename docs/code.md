# `code`

Source: `src/code.rs`

## Purpose

Read-only viewer state for non-markdown code and text files. Reads one file synchronously, highlights it with syntect using the active theme's `[syntax]` palette, and exposes the highlighted lines plus scroll state for rendering. Editing stays in the external editor.

## What it handles

- Reading a file as UTF-8 text with hard caps: files over 2 MiB (`MAX_BYTES`) or over 100,000 lines (`MAX_LINES`) are rejected, as are binary files (any NUL byte), invalid UTF-8, missing/unreadable files, and non-regular files.
- Expanding tabs to 4-column tab stops (`TAB_WIDTH`) before highlighting and rendering.
- Syntax lookup lazily on first open: a process-wide `SyntaxSet::load_defaults_newlines()` is loaded once and queried with `find_syntax_for_file(path)`. Files with no matching syntax (for example `.txt` or unknown extensions) render as plain text in the syntax theme's text colour; they never error.
- Highlighting each line with syntect's `HighlightLines`, converting foreground colours and bold/italic/underline font styles into ratatui `Line`/`Span` values. Colours come from `Theme::code_syntax_theme()`: the theme's `[syntax]` table when set, otherwise the built-in `SyntaxTheme::default()` palette. Highlighting failures fall back to plain text for that line.
- Scroll state: `scroll_by`, `page_by` by the viewport height, `top`, `bottom`, `scroll_to`, with clamping to `max_scroll()` and a rounded `percent()` (100 when everything fits).
- Resize updates only the viewport height and clamps the scroll offset; lines are clipped at draw time and never reflowed.
- Live reload: `reload_if_changed()` compares a file stamp (length + modification time) and reloads/highlights only when it differs. `reload()` always re-reads. A failed reload returns an error and keeps the last good lines and stamp unchanged so the viewer can stay open. Scroll position is preserved across reloads and clamped to the new content.

## What it does not handle

- No drawing, layout, or clipping to terminal width; that belongs to `src/ui/code.rs`.
- No key handling, opening dispatch, or watcher wiring; that lives in `src/app`.
- No built-in editing or writing; external editing runs through `src/editor.rs`.
- No markdown rendering, link extraction, note metadata, line numbers, wrapping toggle, horizontal scrolling, go-to-line, find-in-file, or syntax diagnostics.
- No theme parsing or new theme keys; it consumes `Theme::code_syntax_theme()` from `src/ui/theme.rs`.

## Dependencies

- `std::fs`, `std::io`, `std::time` — file reads, metadata, and modification stamps.
- `std::sync::OnceLock` — lazily loaded process-wide syntax set.
- `syntect` — syntax lookup, line highlighting, and theme colours (`default-syntaxes`, `parsing`, `regex-fancy` features).
- `ratatui` — `Line`, `Span`, `Style`, and `Color` values produced by highlighting.
- `unicode-width` — display-width-aware tab stop expansion.
- `crate::ui::theme` — the active `Theme` and its syntect palette.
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

pub struct CodeViewer { /* private */ }

impl CodeViewer {
    pub fn open(path: &Path, viewport: usize, theme: &Theme) -> Result<Self, CodeError>;
    pub fn path(&self) -> &Path;
    pub fn lines(&self) -> &[ratatui::text::Line<'static>];
    pub fn scroll(&self) -> usize;
    pub fn max_scroll(&self) -> usize;
    pub fn percent(&self) -> u16;
    pub fn resize(&mut self, width: u16, viewport: usize);
    pub fn reload_if_changed(&mut self) -> Result<bool, CodeError>;
    pub fn reload(&mut self) -> Result<(), CodeError>;
    pub fn scroll_by(&mut self, delta: isize);
    pub fn page_by(&mut self, pages: isize);
    pub fn top(&mut self);
    pub fn bottom(&mut self);
    pub fn scroll_to(&mut self, scroll: usize);
}
```

- `CodeError` messages include the path; `NotText` covers invalid UTF-8 and binary (NUL-containing) files, while `TooLarge` and `TooManyLines` enforce the caps before highlighting.
- `open` starts with scroll 0 and the viewport passed by the app (`content_height(terminal_height)`). It is synchronous.
- `percent()` returns 100 when `max_scroll()` is 0, otherwise `(scroll * 100 + max / 2) / max`, rounded to the nearest percent.
- `reload_if_changed()` returns `Ok(true)` when it reloaded and `Ok(false)` when the stamp matched; on error the previous lines and scroll remain in place.
- `resize` ignores width (clipping happens in the renderer) and clamps scroll to the new content height.

## Example

```rust
let theme = Theme::default();
let mut viewer = CodeViewer::open(Path::new("/notes/main.py"), 20, &theme)?;
viewer.page_by(1);
if viewer.reload_if_changed()? {
    // new lines and highlights are ready; scroll was preserved
}
```
