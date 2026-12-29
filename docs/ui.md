# `ui`

Source: `src/ui/mod.rs` and its submodules

## Purpose

Renders the browser, reader, or code viewer from `App` state with ratatui. Every draw is a pure function of the app state and the terminal area.

## What it handles

- Browser screen: six layout regions — header, message row, list, footer divider rule, footer context line, and hotkey help row. The footer takes the last three rows and the list takes the remaining height.
- Header brand, home-shortened left-truncated breadcrumb with the parent directories dimmed and the final segment brighter, and a dimmed right-aligned cursor position over the total entry count (`9 of 13`).
- Grouped `FOLDERS` and file-section list with section labels, a gap between non-empty groups, entry counts and a dim rule to the right edge of the section header, cursor rail, two-cell glyph gutter plus two-space entry offset (entry titles sit one cell further right than the section text), bold lifted-slate cursor tint, bold selected-row tint, folder/note/code styles, and relative dates. The file section is `FILES` when at least one code entry is visible: notes come first, followed by code files grouped by case-insensitive extension with no extra language subheaders or gaps, and the section count is the single total of notes plus code files. When no code files are visible, the section falls back to `NOTES` with the note count, so default markdown-only listings look the same as before. Folder rows start with a `▸` in the folder color, note rows with a muted `≡`, and code rows with a muted `</` (two cells, borrowing one trailing offset cell on the cursor row so titles stay aligned). Code titles keep their extension (for example `main.py`); note titles drop `.md`. The cursor row shows its rail plus glyph; a selection or clipboard marker occupies the second cell instead and drops the glyph. On other rows the marker fills the first gutter cell and drops the glyph. The cursor row's title, glyph, description, and right-hand meta use the cursor foreground and bold style. Folders use the `folder` token normally and the brighter `selected_folder` token on a selected non-cursor row.
- Note descriptions from the loaded metadata (markdown notes only; never code files) follow the title after two spaces in muted text and are clipped with `…` to the width the full title leaves; the description is dropped rather than shortening the title. Code files show only listing metadata — filename/extension and age — with no front-matter description, word count, or reading time. Right-hand metadata sits against the right edge in shared columns. The folder preview name column is as wide as the longest latest-note name among the currently visible folder rows, capped at 16 cells; longer names are truncated with `…`, and names are right-aligned so every `·` falls in the same column. The age column is a fixed four cells and right-aligned; note ages use that same column, so ages in both sections share one right edge. A folder with no preview leaves that side blank. Folder previews update live when nested notes change, because the recursive watcher refreshes the listing. Descriptions drop below 72 columns, folder previews below 56, dates below 44, and section counts/rules below 32, in that order; titles truncate with `…` only once an optional column no longer fits. The cursor row's right-hand meta uses the cursor style instead of the date style.
- Selection and clipboard indicators: a `✓` for selected entries, `⧉` for copied and `✂` for cut entries. Clipboard icons take precedence over `✓`. The cursor owns the first gutter cell, so the icon moves to the second cell on the cursor row.
- Header summary of visual mode (`VISUAL`), clipboard (`copy <n>`/`cut <n>`), and selection (`<n> sel`) before the cursor position and total entry count.
- Footer context row: normally describes the cursor entry — a folder's `▸ name/` with its direct visible child counts (`1 folder · 2 notes`) and `Enter to open` hint, a note's `≡ name.md` with its word count and reading time and an `Enter to read` hint, or a code file's `</ name.ext` with no note metadata and an `Enter to view` hint. Metadata comes from the app's loaded note metadata; counts come from the folder entry. Unavailable metadata is omitted. The hint is dropped first when both sides cannot fit, then the left text is truncated with `…`; an empty listing leaves the row blank.
- Footer context takes prompts, confirmations, visual mode, and status before falling back to the cursor context, in that priority: the `New note: `, `New folder: `, or `Rename: ` prompt with its typed value, block cursor, and placeholder; `Trash "name"? (y/N)`; `VISUAL · j/k extend · v commit · esc cancel`; and operation status. The hotkey help line stays visible underneath all of them.
- Full-width footer divider rule drawn above the context line.
- Full key reference in the `?` overlay, including a `CODE` section for the code viewer keys (enter/l open code or note, j/k scroll, PgDn/PgUp page, g/G top/bottom, e edit in `$EDITOR`, q/esc back to browser); the overlay height cap grows to fit the added rows.
- Age labels: `now` under a minute, then `{n}m` for minutes, `{n}h` for hours, `{n}d` for 1–6 days, `{n}w` for 7–29 days (`4w` at 28–29 days), `{n}mo` for 30–364 days calculated by whole 30-day months and capped at `11mo`, and `{n}y` from 365 days using whole 365-day years. Elapsed units are floored, and future timestamps clamp to `now`. Dates are omitted on narrow terminals.
- Empty state: `no markdown notes here — a new note · A new folder` in the markdown-only default, or `no notes or code files here — a new note · A new folder` when code visibility is enabled.
- Always-visible default help bar, and the error row under the header (validation, editor, and watcher errors share the row; validation takes precedence).
- Centered `?` help overlay with the current key bindings, including `i` for ignoring the selected file extension(s).
- Code viewer screen: a full-width, left-aligned read-only viewer with the same brand/path/scroll-percentage header as the reader (home-shortened path, dim parent directories, right-aligned percentage), full terminal width for source lines, a full-width footer divider rule, and a help row with only the code keys (`j/k scroll · PgUp/PgDn page · g/G top/bottom · e edit · q/esc browser`). Highlighted lines from `CodeViewer` are rendered without wrapping: long lines clip at the right edge, and tabs are already expanded by the model. There are no line numbers, link/history hints, or chooser popups. A shown `error` replaces the help row with `! <error>` in the error style, truncated to width; on narrow or tiny terminals the header/help truncate and content clips without panicking.
- Reader screen: a centered reading column capped at 100 cells, a header with the brand, home-shortened note path with the parent directories dimmed and the filename brighter, and a dimmed scroll percentage, the markdown text scrolled to the reading position (a stateful image widget with Kitty graphics when the note has image/math overlays, otherwise a plain paragraph built from only the lines in the viewport — cloned starting at the scroll offset and capped to the content height, with the text-level style and alignment preserved), and a help row with the reader keys including `e` edit, `h/l` prev/next, `q/esc` browser, and the `1-9` link-number hint. `ReaderLinkView` overrides the help row with the pending-number preview/state, the `create note? (y/N)` prompt, chooser instruction, or a transient `no link N`/`heading not found` notice; while a chooser is open, a centered modal lists its numbered candidates above the reader. The markdown body uses the `[reader]` markdown colors from the active theme and, when a `[syntax]` table is set, a generated syntect code-block theme; otherwise mdcat's built-in defaults are used. When `App::error` or `App::watcher_error` is set, the help row shows `! <error>` in the error style instead of the keys, truncated to the column width. `content_rect` exposes the column rectangle so the event loop can paint Zellij images at the same coordinates.
- Width-aware truncation that respects grapheme clusters and wide characters, and home-shortened path display.
- Color theme: the active `Theme` owned by `App` supplies every shared style token for the browser, reader chrome, help overlay, prompts, and the error row. `Theme::default()` reproduces the built-in UI palette and modifiers; a loaded theme can override any color and, optionally, set the base `background`/`foreground` used to fill the whole frame before drawing. The reader body has its own tokens: `[reader]` colors for markdown elements (defaults match mdcat's dark theme) and an optional `[syntax]` palette that builds a syntect theme for fenced code blocks (when absent, mdcat's default highlighter is kept).
- Choosing search or history when those full-screen views are open, otherwise the reader screen whenever `App::reader` is set, otherwise the code viewer whenever `App::code_view` is set, otherwise the browser.
- History screen: a full-screen replacement for the browser showing the loaded commit snapshot with the same full-screen chrome. The header has the brand, `History`, the home-shortened vault path with dimmed parent directories, and a right-aligned cursor position/count (`1 of 12`). The body lists commits newest first on a timeline: each row has a three-cell gutter (cursor rail `▌` when on the cursor row, an accent node `●`, and a spacer), a muted local author date (`YYYY-MM-DD HH:MM`), a dim expansion caret (`▸`/`▾`) when the commit has a body, and a bright subject truncated with `…`. The cursor header row uses the browser-style tinted band from after the rail with cursor foreground and bold text. Expanded body rows continue the gutter with a dim `│` guide and hang under the subject column, wrapped to the remaining width with paragraph and line breaks preserved; blank body lines keep the guide. On narrow terminals the date shortens to `YYYY-MM-DD`, then drops before the subject is truncated, and the timeline gutter hides on very narrow terminals; tiny terminals render without panics. Loading, empty, and error states show centered messages in the body. The footer has only the divider rule and a help row with the history keys. No browser prompts, context line, or overlays are drawn.
- Search screen: a full-screen replacement for the browser with the same chrome. The header shows the brand, `Search`, the home-shortened vault path with dimmed parent directories, and a right-aligned count (`<cursor> of <total> results`, one-based over matching results) for a non-empty query. The query row renders `/ `, the query with a block cursor, or the muted hint `type to search titles, paths, filenames and text` while the query is empty or whitespace-only; a long query is truncated from the left so the cursor stays visible. Empty/whitespace queries show no rows. Otherwise the body shows ranked results without a cap, scrolling like history, with a cursor rail `▌` and tinted band from after the rail on the cursor row. Note rows show the `≡` glyph, the note title with its matched substring highlighted, a one-line snippet with its match highlighted, and the muted vault-relative path right-aligned (clipped from the left to keep the filename, with any visible match highlighted); the title takes at most two-fifths of the content width when a snippet is shown so the snippet keeps the flexible space. Code rows show the two-cell `</` glyph (`▌</ ` on the cursor row, `</  ` otherwise, so titles stay aligned), the filename with extension with its match highlighted, no body snippet, and the path only when it differs from the filename. Snippets collapse whitespace to single spaces, remove control characters, clip with `…`, and window around a body/heading/description match so it stays visible (with a leading `…` when the start is cut); title/path hits show the first body line as unhighlighted context. Matches in the title, path, and snippet use the accent style. A non-empty query with no matches shows centered `no matches "<query>"`, except while the body snapshot is still pending (`SearchView::body_pending`) with no current results, when it shows `searching vault…` instead. Width gates drop the path below 64 columns, then the snippet below 40 columns, then truncate the title with `…`; tiny and zero-size terminals render without panics. The footer has the divider rule and help row `↑/↓ move · PgDn/PgUp page · Enter open · Esc back`; while `body_pending` it appends ` · indexing vault…`. No browser prompts, context line, or overlays are drawn.

## What it does not handle

- App state, key handling, scroll calculation, markdown parsing, filesystem access, or image fetching.
- Reader images on protocols other than Kitty.

## Dependencies

- `ratatui` — layout, widgets, styles, and the frame.
- `crate::reader` — rendered markdown and scroll state for the reader screen.
- `crate::code` — highlighted lines and scroll state for the code viewer screen.
- `crate::history` — commit dates, subjects, and bodies shown by the history screen.
- `crate::note_meta` — word count and reading-time labels for the footer.
- `chrono` — local calendar dates for the date labels.
- `unicode-width` — display widths for truncation and padding.
- `unicode-segmentation` — grapheme-aware truncation.
- `serde` / `toml` — parse a `theme.toml` color file.
- `thiserror` — typed theme-loading errors.
- `anstyle` — build mdcat's markdown theme styles.
- `syntect` — build the code-block syntax theme.

## Public API

```rust
pub fn draw(frame: &mut Frame, app: &mut App);
```

The submodules are also public for focused testing and reuse:

```rust
pub mod browser;
pub mod code;
pub mod date;
pub mod footer;
pub mod header;
pub mod help;
pub mod history;
pub mod layout;
pub mod prompt;
pub mod reader;
pub mod search;
pub mod text;
pub mod theme;
```

- `layout::split(area)` divides the browser frame into `Areas { header, message, list, footer }`, where `footer` is `FooterAreas { rule, context, help }`. `layout::split_history(area)` divides the history frame into `HistoryAreas { header, body, rule, help }`. `layout::split_search(area)` divides the search frame into `SearchAreas { header, query, body, rule, help }`.
- `browser::draw(frame, app, theme, area)`, `header::draw(frame, app, theme, area)`, and `footer::draw(frame, app, theme, footer_areas)` draw the browser with the active `Theme`; `help::draw(frame, theme, area)` draws the overlay.
- `history::draw(frame, app, theme, area)` draws the full-screen history screen from `App::history`, including its loading, empty, and error states.
- `search::draw(frame, app, theme, area)` draws the full-screen search screen from `App::search`, including the pending-body no-results message and help-row suffix. `search::SNIPPET_MIN_WIDTH` (40) and `search::PATH_MIN_WIDTH` (64) are the named width gates for the snippet and path columns.
- `reader::draw(frame, reader, theme, error, link_view, area)` draws the reader screen; the reader text, scroll state, and image widget come from `crate::reader::Reader` (mutable for the stateful image widget), `error` is the browser `error` or `watcher_error`, and `link_view: &crate::app::ReaderLinkView` supplies the link help override and chooser overlay. `code::draw(frame, viewer, theme, error, area)` draws the full-width code viewer from `crate::code::CodeViewer` with its header, clipped source lines, footer rule, and help/error row; both screens share the reader header bar.
- `prompt::draw_prompt(frame, prompt, theme, area)` renders the context-row input; `prompt::draw_confirm(frame, confirm, theme, area)` renders the trash question.
- `date::label(modified)` formats a `SystemTime` against the current local time; `date::label_at(modified, now)` accepts an explicit local `now` for tests.
- `text::truncate_right(text, max_width)` and `text::truncate_left(text, max_width)` return strings that fit the given cell width and end or start with `…` when shortened. `text::window_around_match(text, matched, max_width)` clips a snippet around a byte range (adding `…` on clipped sides) and returns the adjusted range for accent styling.
- `text::display_path(path)` shortens a path under the home directory to `~` form.
- `text::split_last_segment(display)` splits a display path into its parent head (including the trailing `/`) and its final segment for two-tone breadcrumb rendering.
- `theme::Theme` holds the semantic UI color tokens (`accent`, `folder`, `date`, `section`, `summary`, `breadcrumb`, `breadcrumb_dim`, `status`, `error`, `empty`, `empty_key`, `help_text`, `help_key`, `help_border`, `cursor_bg`, `cursor_fg`, `multi_bg`, `selected_folder`, `marker`, `warning`, `placeholder`, and optional `background`/`foreground`), the markdown colors in `reader: ReaderTheme`, and optional `syntax: Option<SyntaxTheme>` code colors, plus style helpers such as `brand()`, `section()`, `cursor_row()`, and `date()`. `Theme::default()` is the built-in Tokyo Night // WOPR palette (`wargames-tokyonight-color-palette.md`) with the same modifiers as before: `breadcrumb` is the editor foreground, `breadcrumb_dim`/`summary`/`section`/`date` use the dim comment slate, `cursor_row` is bold terminal-white on terminal-black navy (`#1e2742`), `multi_row` is bold on editor-background night (`#0a0f1e`), `selected_folder`/`brand`/`help_key` use terminal cyan (`#5ac8ff`), `marker`/`status`/`empty_key` use terminal green (`#5cffc6`), and `warning` uses terminal yellow (`#ffcc66`). `ReaderTheme`'s ANSI defaults reproduce mdcat's `Theme::dark()`; `SyntaxTheme` holds the Solarized-derived defaults used when `[syntax]` is present. `Theme::load(config_dir, name)` reads `themes/<name>/theme.toml`; an empty name or `"default"` selects the built-in theme without reading a file, other names must be a single directory name, missing tokens fall back to the defaults, unknown keys are ignored, and colors must be `#rrggbb`. `Theme::base()` returns the optional frame colors, `Theme::reader_render_theme()` builds the `ReaderRenderTheme { mdcat, syntax, link_style }` value for `crate::reader` (the ratatui `link_style` colors link labels and footer rows), and `Theme::code_syntax_theme()` returns the syntect theme for the code viewer: the `[syntax]` palette when set, otherwise the built-in `SyntaxTheme::default()` colours. Theme errors (`ThemeError`) name the theme file.

## Example

```rust
let mut terminal = Terminal::new(TestBackend::new(80, 24))?;
terminal.draw(|frame| ui::draw(frame, &app))?;
```
