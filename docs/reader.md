# `reader`

Source: `src/reader.rs`

## Purpose

Reads a note and renders its markdown into Ratatui text for the embedded reader, then tracks the scroll position of that rendered text. Rendering uses `pulldown-cmark-mdcat`'s Ratatui `Renderer`, so reader output follows mdcat's markdown support. On terminals with the Kitty graphics protocol (Kitty and Ghostty) block images render inline as terminal graphics through mdcat's `MdcatWidget`; under Zellij block images are painted by `src/zellij_images.rs` without unicode placeholders; everywhere else images fall back to their alt text. Images load asynchronously through `src/images`, so opening a note returns immediately and the first frame shows alt text for images that are still loading.

## What it handles

- Reads a note from disk as UTF-8 and renders it with mdcat's markdown extensions, using the active reader theme's markdown and syntax colors. Wikilinks are parsed according to the `wikilinks` switch.
- Link-aware rendering: `links::render_links` supplies each link's display, marker (`↗` external, `↴` same-note anchor), footer target, and one-based number. Before mdcat runs, the note text is rewritten in memory so link labels and `[N]` are visible; the note file is untouched. `finish_content` removes mdcat's own reference rows/inline numbers (including the numbers mdcat adds for images) and appends the note footer `[N]: target`. On the image-overlay widget path, labels are emitted as plain text and the footer is appended to the render source so mdcat's widget carries them; loaded image overlays remove their own reference rows. A source that contains no link syntax at all (none of `[`, `<`, or `http(s)://`) cannot hold a link, so the extraction and rewrite parses are skipped and it is passed to mdcat unchanged.
- Heading scrolling for link targets: `scroll_to_heading(text, occurrence)` finds the matching rendered line, and `scroll_to(scroll)` restores a saved history position. Search body hits use `scroll_to_line_containing(text)`: after trimming `text`, it scrolls to the first rendered line containing it, returning `false` without moving for empty or missing text. With the default `Theme`, the markdown colors equal mdcat's `Theme::dark()` and code blocks keep mdcat's built-in syntax highlighter.
- Wraps rendered markdown to a caller-supplied column width and resolves relative links against the note's directory.
- Stores the rendered `Text` plus the note source, column width, viewport height, and scroll offset.
- Scrolling by lines and pages, jumping to the top or bottom, and clamping at both ends.
- A scroll percentage for the reader header. Notes that fit in the viewport read as `100%`.
- Reflowing on width changes and keeping the reading position on viewport changes. In Zellij painter mode the first visible text line is used as an anchor; a width change or a missing anchor falls back to the scroll ratio.
- Re-reading the note from disk and re-rendering it at the current width (`reload`), restoring the text-line anchor in painter mode so saves preserve the reading position; other modes keep the scroll ratio. `reload_if_changed` skips the re-read and re-render when the file's size and modification time match the stamp of the last load, so duplicate watcher reports are no-ops; a missing file still falls through to `reload` and reports the read error.
- Keeping the same reader theme through reflow, reloads, and image refreshes: the `ReaderRenderTheme` built from `Theme` at open time supplies both the mdcat `Theme` and the optional syntect syntax theme on every re-render and image-aware draw.
- Block images as terminal graphics when opened with a Kitty image picker (`open` takes `Option<ImagePicker>`): image targets are resolved against the note's base URL and prefetched on the `ImageStore` worker, then decoded by mdcat into overlays drawn by `MdcatWidgetState`. Targets within the viewport and one page beyond are queued before the rest of the note, so offscreen images do not compete with visible ones. SVG images are rasterized to PNG by the store, so they render the same as raster images. Missing or unloadable images fall back to their alt text.
- Cache-first drawing: the renderer reads images through `ImageStore`, which only returns cached bytes or `WouldBlock`, so a draw never reads a file or the network. Uncached images keep their alt text on the first frame.
- `refresh_images`: after background loads finish, Kitty's render cache is cleared so the next draw rebuilds the overlays; in Zellij painter mode the note is rendered again and the painter reflowed, which reuses already transmitted variants and restores the first visible text line.
- Scroll offsets measured against the image-adjusted line count while overlays are active, so tall images scroll fully into view. The count is established by the first draw, which builds the live widget cache; until then offsets use the text line count, so opening, resizing, and reloading stay at a single render. `has_images()` reports whether the image-overlay widget path is active (a picker is set *and* the note has image/math overlays); a picker with a text-only note keeps the finished text path so link styling is preserved.
- Making duplicate image alt texts distinct with invisible zero-width prefixes before rendering. mdcat locates an image's fallback line by its alt text, so without this a failed image can make a later image render in the wrong place. The pass is skipped, with no extra parse, when the source contains no `![`.
- Reloading also prefetches the new source's images, so a newly referenced image appears once the worker finishes.
- In-note search state (`ReaderSearch` from `src/reader_search.rs`): `start_search` opens the prompt anchored at the current scroll line; `update_search_query` recomputes case-insensitive literal matches over the rendered lines, selects the closest match at/after the anchor (wrapping to the first), and scrolls the minimum amount to keep it visible; `confirm_search` leaves editing (empty clears); `cancel_search`/`clear_search` reset state without scrolling; `next_match`/`previous_match` cycle with wrap-around; `search_highlights` supplies per-line byte ranges marked current. Reload, width-changing resize, and Zellij re-render recompute matches and preserve the current match by line text/occurrence or closest previous line. While search is active, `max_scroll` measures text lines rather than image-overlay lines.
- Read errors that include the note path, and render errors that report the renderer failure.

Links render as numbered labels (for example `text[1]`, an external `↗` marker, or a same-note-anchor `↴`) followed by a note footer of `[N]: target` rows. Images render as alt text when no image picker is available; their mdcat reference numbers are removed so only followable Tier 0 links are numbered.

## What it does not handle

- Reader screen layout, header, or help row. That lives in `src/ui/reader.rs`.
- Key handling or app state. `src/app` owns the open reader and routes keys to it.
- Watching the note file for saves. `src/watch` reports the change and `src/app` calls `reload_if_changed`.
- Terminal graphics detection. The binary probes once at startup on a background thread (short 150 ms timeout, `detect_image_picker_fast`) and shares the picker through `App` once it lands; a probe that saw the Kitty capability but fell back is upgraded back to Kitty. Inside Zellij (`ZELLIJ`/`ZELLIJ_SESSION_NAME` set) no widget picker is kept: Zellij's Kitty support does not resolve the unicode placeholders `ratatui-image` displays through, so the reader opens in painter mode instead (see `docs/zellij_images.md`). Only the Kitty protocol is kept otherwise.
- Reader editing (the `e` key emits an editor effect from `src/app`), image protocols other than Kitty, or clickable links.
- Background image loading, caching, or the decision to redraw. Those live in `src/images` and the event loop.
- Choosing or loading theme tokens. That belongs to `src/ui/theme.rs` and `src/config.rs`; the reader consumes the prebuilt `ReaderRenderTheme`.

## Dependencies

- `pulldown-cmark-mdcat` with the `ratatui` feature — markdown parsing, terminal rendering, Ratatui `Text` conversion, and the image-aware `MdcatWidget`.
- `pulldown-cmark` — locating image tokens so each alt text can be given a unique invisible prefix, and detecting image/math overlay assets.
- `crate::links` — Tier 0 link extraction, render labels, footer text, and heading slugs.
- `crate::reader_search` — in-note search matching, state, selection, and highlight ranges.
- `crate::images` — process-wide image cache, background prefetch, and the cache-first resource handler.
- `crate::zellij_images` — placeholder-free image painting for the Zellij reader mode.
- `crate::ui::theme` — the UI `Theme` and the prebuilt `ReaderRenderTheme` (`mdcat` theme plus optional `syntect` theme).
- `ratatui` — `Text` output, the stateful image widget, and drawing in `Reader::draw`.
- `url` — the note's base URL for resolving and prefetching image targets.
- `thiserror` — typed read and render errors.

## Public API

```rust
pub const MAX_WIDTH: u16 = 100;
pub const CHROME_ROWS: u16 = 2;

pub struct Reader { /* path, source, rendered text, width, viewport, scroll, line count */ }

impl Reader {
    pub fn open(path: &Path, width: u16, viewport: usize, picker: Option<ImagePicker>, images: ImageStore) -> Result<Self, ReaderError>;
    pub fn open_zellij(path: &Path, width: u16, viewport: usize, cell: (u16, u16), images: ImageStore) -> Result<Self, ReaderError>;
    pub fn open_with_theme(path: &Path, width: u16, viewport: usize, picker: Option<ImagePicker>, images: ImageStore, theme: &Theme) -> Result<Self, ReaderError>;
    pub fn open_with_theme_and_wikilinks(path: &Path, width: u16, viewport: usize, picker: Option<ImagePicker>, images: ImageStore, theme: &Theme, wikilinks: bool) -> Result<Self, ReaderError>;
    pub fn open_zellij_with_theme(path: &Path, width: u16, viewport: usize, cell: (u16, u16), images: ImageStore, theme: &Theme) -> Result<Self, ReaderError>;
    pub fn open_zellij_with_theme_and_wikilinks(path: &Path, width: u16, viewport: usize, cell: (u16, u16), images: ImageStore, theme: &Theme, wikilinks: bool) -> Result<Self, ReaderError>;
    pub fn path(&self) -> &Path;
    pub fn content(&self) -> &Text<'static>;
    pub fn has_images(&self) -> bool;
    pub fn zellij_images(&mut self) -> Option<&mut ZellijImages>;
    pub fn draw(&mut self, frame: &mut Frame, area: Rect);
    pub fn scroll(&self) -> usize;
    pub fn max_scroll(&self) -> usize;
    pub fn percent(&self) -> u16;
    pub fn resize(&mut self, width: u16, viewport: usize) -> Result<(), ReaderError>;
    pub fn reload(&mut self) -> Result<(), ReaderError>;
    pub fn reload_if_changed(&mut self) -> Result<(), ReaderError>;
    pub fn refresh_images(&mut self) -> Result<(), ReaderError>;
    pub fn scroll_by(&mut self, delta: isize);
    pub fn page_by(&mut self, pages: isize);
    pub fn top(&mut self);
    pub fn bottom(&mut self);
    pub fn scroll_to(&mut self, scroll: usize);
    pub fn scroll_to_heading(&mut self, heading: &str, occurrence: usize) -> bool;
    pub fn scroll_to_line_containing(&mut self, text: &str) -> bool;
    pub fn search(&self) -> &ReaderSearch;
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

pub use pulldown_cmark_mdcat::ratatui::{ImageCapability, ImagePicker, ImageProtocol, detect_image_picker};

pub enum ReaderError {
    Read { path: PathBuf, source: std::io::Error },
    Render(std::io::Error),
}
```

- `MAX_WIDTH` caps the centered reading column; `CHROME_ROWS` is the header plus help row count used by the app.
- `open` reads and renders in one step using `Theme::default()`, so a note either opens fully or reports an error before the reader screen is shown. The optional picker enables image overlays; `None` keeps the text fallback. When a picker is set, the note's images are prefetched on `images` after rendering, ordered by their rendered position. The image-adjusted line count is not measured here; the first draw builds the live widget cache and records it. `open_with_theme` is the same with the active `Theme`'s markdown and syntax colors.
- `open_zellij` / `open_zellij_with_theme` read and render the same way and always prefetch in viewport order, then swap cached raster image markers for blank spacers and attach the painter from `src/zellij_images.rs`, which emits the images around each frame. Images that are still loading, unresolvable images, SVG, and math keep the text treatment.
- `scroll_to_line_containing` trims its argument and lands on the first rendered line containing that text (clamped to the scroll range); empty text or a source line that did not survive markdown rendering leaves the reader at its current scroll position, so a fresh search open stays at the top.
- In-note search methods mirror `ReaderSearch`: `search_current_position` is one-based or `0` with no match; `update_search_query` treats the query verbatim, scrolls the current match into view, and does not scroll for an empty query; `next_match`/`previous_match` return `false` without moving when there are no matches. `max_scroll` uses the text line count while search is active even on image-overlay notes.
- `content` is re-rendered by `resize` when the column width changes. The next draw refreshes the image-adjusted line count, so `max_scroll` counts overlay rows after the first frame. In painter mode `resize` reflows the spacers without refetching images.
- `reload` re-reads the file, prefetches any new image targets, and re-renders at the current width, then restores the text anchor; the next draw refreshes the image-adjusted line count. In painter mode `reload` rebuilds the painter from the cache. `reload_if_changed` compares the file's current size and modification time with the stamp stored by the last successful load or reload and only calls `reload` when they differ (or metadata is unavailable).
- `refresh_images` is called by the event loop after image completions arrive. It clears the Kitty widget cache so the next draw sees the new images; in painter mode it renders the note again and reflows the painter, keeping the first visible text line. It never prefetches, so a failed image cannot loop into another completion.
- `zellij_images` exposes the painter for the event loop, which paints after each frame and deletes the last frame on reader close.
- `draw` renders the markdown area with image overlays; the caller keeps the header, help row, and centering. It also records the image-adjusted line count, which is what makes `max_scroll` image-aware after the first frame.

## Example

```rust
let width = 100;
let viewport = 30;
let images = naskah::images::ImageStore::shared();
let mut reader = reader::Reader::open(Path::new("/notes/note.md"), width, viewport, None, images)?;

reader.scroll_by(3);
reader.page_by(1);
reader.bottom();

for line in &reader.content().lines {
    // render with a ratatui Paragraph scrolled to reader.scroll(),
    // or call reader.draw(frame, area) for image overlays
}
```
