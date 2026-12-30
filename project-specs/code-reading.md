# Code Reading

> Decisions (2026-12-27): read-only code reading alongside notes. Editing
> stays with the external editor (`e`); no plans to go beyond this scope.
> Code files share the browser's `FILES` section with notes: Markdown notes
> first, then code files grouped by extension; when no code files are visible,
> the section falls back to `NOTES`.
> Programming languages, config formats, and plain text are all in scope.
> Binary/non-UTF-8 files are not opened (an error is shown instead).

## Summary

Code reading lets the browser list and open text code/config files next to
the notes in the vault — `main.rs`, `script.py`, `config.toml`, a shell
script, a plain-text file — and read them with syntax highlighting, without
leaving Naskah. It is a read-only viewer: `e` still shells out to the
configured external editor, exactly as it does for notes.

The feature is a **parallel viewer beside the markdown reader**, not an
extension of it. The markdown rendering pipeline (`Reader`, mdcat, link
rewriting, images, wikilinks) is untouched. A separate code viewer reuses
the pieces that are already extension-agnostic: the `[syntax]` theme and
`syntect`, the watcher/live-reload plumbing, and the external editor.

## Rationale

- **Why it is cheap here:** the expensive parts already exist.
  `syntect` is already a dependency (used today only for fenced code blocks
  inside markdown), and `SyntaxTheme` already defines the 12 `[syntax]`
  tokens that a code viewer needs. The viewer itself is the easy half; the
  rest of the work is the spread of `*.md` assumptions in the browser/app/UI
  layers (listing filter, sectioning, titles, metadata footers, open
  dispatch).
- **Why a parallel viewer, not a `Reader` branch:** `Reader` is deeply
  markdown-specific — link footers and number entry, image overlays, the
  Zellij painter, wikilink rewriting, a centered wrapped column. None of
  that applies to code, and branching inside it would put the markdown
  pipeline at risk for no benefit.
- **Why not a bigger highlighter:** tree-sitter (per-language grammars) is
  more accurate but is the opposite of this project's simple, readable
  modules; `bat` as a library would fight the existing `[syntax]` theme.
  `syntect`'s Sublime syntaxes cover the in-scope languages out of the box.

## Scope and source

- **Same vault, same root:** code files are files under `notes_dir` (the
  browser `root`), listed per-directory like notes. There is no second
  root and no change to the link index, which stays markdown-only.
- **Read-only:** the viewer never writes. Editing is the existing external
  editor flow (`e` suspends the terminal, runs the editor, returns and
  reloads). No built-in editor, no in-viewer editing keys, and no plans to
  add them.
- **Configurable visibility:** `code_extensions` is an allowlist for files
  beyond the notes, and `code_extensions_exclude` is a denylist with
  precedence over it. Both use case-insensitive extensions with an optional
  leading dot; `"*"` is supported on either side. An empty allowlist keeps
  the default markdown-only behaviour even when the denylist is non-empty,
  and excluding `"*"` hides every code file. Markdown notes always remain
  visible, and the denylist applies only to code files.
- **In scope by category** (when visibility allows them):
  - Programming languages: `.rs`, `.py`, `.go`, `.c`/`.h`, `.js`/`.ts`, etc.
  - Config formats: `.toml`, `.yaml`/`.yml`, `.json`, `.ini`, shell scripts.
  - Plain text: `.txt` and extensionless/other text files the user shows.
- **Hidden files stay hidden:** names starting with `.` are skipped
  everywhere, as today — which already keeps `.env` and `.git/` out of the
  listing. Dangling symlinks and unreadable entries are skipped, as today.
- **Text only:** before opening, the file must be readable UTF-8 text.
  Binary or non-UTF-8 files are never rendered; opening one (only possible
  if the user's visibility settings match it) shows an error in the browser
  message row and stays in the browser, like a reader open failure.
- **Size/line cap:** very large or minified/generated files must not be
  loaded unbounded. A size (and/or line) cap is enforced with a clear
  "too large to read" style error; the exact limit is set during
  development. Synchronous load on the event loop, like notes — no worker
  thread in this MVP.
- **No new theme keys and no new dependencies:** highlighting reuses the
  existing `[syntax]` theme tokens and the existing `syntect` dependency
  (enabling its default-syntaxes feature on the same crate, if needed, is
  not a new dependency). See Highlighting and theme.

## Browser integration

- **Unified `FILES` section:** when at least one code file is visible, the
  browser shows `FOLDERS` followed by one `FILES` section with a single total
  count. Markdown notes come first, then code files grouped by case-insensitive
  extension in ascending extension order; extensionless/unknown files come
  last. Filenames sort case-insensitively within each kind or extension group.
  Language groups have no visible subheaders or extra gaps. When no code files
  are visible, the browser falls back to the original `NOTES` section and note
  count, so the default markdown-only list is exactly as before.
- **Code-file icon (TBD):** code files will have their own icon/glyph in
  the browser list, distinct from the note glyph (`≡`) and the folder glyph
  (`▸`). The exact glyph is **to be decided during development** — this spec
  deliberately does not choose one.
- **Titles:** note titles drop the `.md` extension (unchanged). Code files
  keep their extension — `main.py` must not display as `main`, since the
  extension carries the language information.
- **Metadata is notes-only:** front-matter descriptions, word counts, and
  reading times are never computed for code files. The browser row for a
  code file shows no note metadata; folder previews and child counts keep
  their current markdown-only meaning.
- **Navigation:** `enter` on a code file opens the code viewer; on a note
  it opens the markdown reader; on a folder it descends — as today.
  Open dispatch is by file kind (markdown vs. code), decided in the app
  layer, not by trying one viewer and falling back to the other.
- **File operations stay generic:** copy/cut/paste/trash already work on
  any entry. Rename of a code file must preserve its extension (the `.md`
  preservation rule for notes is unchanged). New-note (`a`) still creates
  markdown only; there is no "new code file" prompt in this MVP.
- **Empty state:** wording for a folder with no visible entries may need
  adjusting when code visibility is enabled; the markdown-only wording
  (`no markdown notes here — …`) stays correct when it is not. Exact text
  is set during development.

## Viewer screen

The code viewer is a full-screen view with the same chrome as the reader
(header with the file path, source-line summary, and scroll percentage,
footer rule, help row), minus everything markdown/link-specific:

```
Naskah  ~/notes/project/main.rs             1-24/120 · 42%
 1  fn main() {
 2      ...
─────────────────────────────────────────────────────────────────────
↑/↓ scroll · g/G top/bottom · <n>g line · e edit · Esc back
```

- **Full width, no wrap:** code is shown in a left-aligned block across the
  width available beside the optional gutter — not the reader's centered
  100-cell column. Lines are not wrapped; a line longer than the width is
  clipped at the right edge (horizontal scrolling is deferred, see below).
  Tabs are rendered expanded; the exact tab width is set during development.
- **Line-number gutter (implemented):** `code_line_numbers` is a boolean
  config key that defaults to `true` when omitted. Newly created config files
  include `code_line_numbers = true` with a concise comment; existing config
  files are not rewritten. When enabled, the standalone code viewer shows a
  dim, right-aligned gutter of 1-based source line numbers; when false, the
  gutter is hidden. A confirmed `<n>g` jump briefly highlights the resolved
  target's whole visible row (detailed below); a hidden gutter draws no
  highlight. It never changes the Markdown reader.
- **Header:** brand, the file path (home-shortened like the reader), the
  visible inclusive 1-based source-line range and total source-line count,
  and the scroll percentage, rendered responsively on narrow terminals
  without overflowing the row.
- **Help row:** the code-viewer keys — scroll/page keys, `g`/`G` and
  `<n>g`/`<n>G` navigation, `e` edit, and the back keys. While a line number
  is pending, the help row shows the pending numeric entry instead (search
  editing keeps precedence below). No link hints (`1-9 link`), no history
  hints. The `?` overlay's reader section is unchanged; its existing CODE
  section documents code-viewer keys, including `<n>g`.
- **Live reload:** the viewer watches the open file like the reader does
  and reloads on save, preserving the scroll position, using the same
  size + modification-time stamp approach. If the file becomes unreadable
  or too large on reload, the viewer keeps showing the last good content
  and surfaces the error in the usual row rather than going blank.
- **Resize:** re-clips lines to the new width and keeps the cursor/scroll
  position visible; there is no reflow (unlike markdown).

## Interactions

| Key | Action |
|---|---|
| `j` / `Down` | Scroll down one line |
| `k` / `Up` | Scroll up one line |
| `PageDown` / `PageUp` | Scroll one page |
| `g` / `Home` | Jump to the top (standalone `g`, or `Home`) |
| `G` / `End` | Jump to the bottom |
| `<n>g` | Clear pending entry, go to 1-based source line `n` (`0g` goes to the top), and highlight the resolved number for 3s when the gutter is shown |
| `<n>G` | Clear pending entry and go to the bottom |
| `e` | Open in the external editor; on return, reload and keep position |
| `q` / `h` / `Left` | Back to the browser, cursor unchanged |
| `Esc` | Cancel only a pending line entry if present; otherwise apply the staged search `Esc` behavior before closing |
| `Ctrl-C` | Quit Naskah |

- Movement keys mirror the reader's so the two viewers feel the same.
- `h`/`l` reader history (back/forward through followed links) does **not**
  apply: code files are not in the link history, and following a link from
  a note to a code file is out of scope (below). In the code viewer, `h`
  simply goes back to the browser, like `q`.
- **Go-to-line and pending numeric entry (implemented, code viewer only):**
  - In normal code-viewer state (not search editing), typing ASCII digits
    starts or extends a pending numeric entry and shows it in the help row.
    Leading zeros are accepted (`007g` goes to line 7).
  - `Backspace` removes the last digit; removing the last remaining digit
    leaves no pending entry. `Esc` cancels only the pending entry and stays
    in the viewer (including when a confirmed search remains active).
  - `<n>g` consumes the entry and goes to that 1-based source line. Target
    `0` (`0g`) goes to the top. Targets beyond the last line and numeric
    overflow go to the bottom. A valid target already inside the visible
    inclusive line range leaves the viewport unchanged; a valid offscreen
    target is centered where possible, clamped to the scroll boundaries.
  - `<n>G` clears the pending entry and goes to the bottom, regardless of
    `n`. Standalone `g` and `Home` still go to the top; standalone `G` and
    `End` still go to the bottom.
  - An unrelated key cancels the pending entry without performing that
    key's normal viewer action: for example, after `12`, `j` only cancels
    (no scroll), `/` only cancels (does not open search), and `q` only
    cancels (does not close). Global `Ctrl-C` still quits.
  - Search editing takes precedence: while the `/` prompt is being edited,
    digits (including digits typed immediately after `/`) are ordinary query
    text and never start or modify a pending line entry, and `Backspace` and
    `Esc` edit/cancel the search prompt as specified in
    `code-reader-search.md`.
  - Pending entry resets on viewer close and when another file is opened;
    `<n>g` and `<n>G` also consume/clear it. It never triggers numbered-link
    following, and the Markdown reader's numbered-link digit entry is
    completely unchanged.
- **Target-row highlight after `<n>g` (code viewer only):**
  - Lowercase `g` (`<n>g`) is the confirmation key; `Enter` does not confirm
    numeric go-to-line (with pending digits it is an unrelated key that only
    cancels the entry, so it jumps nowhere and creates no highlight).
  - For 3 seconds from confirmation, the resolved target line's entire
    visible row (gutter, gap, source spans, line base style, and trailing
    cells padded to the content width) uses the existing cursor
    background (`Theme::cursor_row().bg`). The target gutter number keeps
    the full `Theme::cursor_row()` style (cursor foreground/background plus
    bold); every other span keeps its foreground/modifiers (syntax and
    search styling preserved) with only the background overridden. Rows at
    or over the content width get no padding (Paragraph clips the excess);
    padding is computed by display width, not character count, and is safe
    at tiny widths. Non-target rows are unchanged.
  - The resolved target is line 1 for `0g`, the requested valid 1-based line
    otherwise (including an already-visible target that causes no scroll),
    and the last line for an out-of-range target or numeric overflow. An
    empty file has no highlight.
  - A new `<n>g` replaces the previous highlight target and its deadline.
    Closing the viewer or opening/attempting to open another code file
    (whether the open succeeds or fails) clears the highlight.
    `<n>G`, standalone navigation (`g`/`Home`/`G`/`End`, etc.), and ordinary
    scrolling do not create a highlight.
  - With `code_line_numbers = false`, the `<n>g` jump behaves identically
    and no highlight is drawn. Expiry is deadline-based: the event loop caps
    its existing poll timeout by the App highlight's remaining deadline,
    expires the highlight before drawing, and redraws without requiring
    another keypress; there is no separate timer thread and no continuous
    redraw loop. The Markdown reader is unchanged.
- `t` (history) is not handled in the code viewer, matching the reader.
- Prompt/confirmation/help overlays behave as they do over the reader; the
  viewer keeps its position underneath.

## Highlighting and theme

- **Engine:** `syntect` via `SyntaxSet` + per-line highlighting, converted
  to ratatui `Span`s. Syntax lookup is by file path/extension
  (`find_syntax_for_file`); when no syntax matches, the file renders as
  plain text in the syntax theme's `text` colour — never an error.
- **Theme:** the existing `[syntax]` table drives the colours through the
  same conversion the markdown reader already uses
  (`Theme::reader_render_theme` → `syntect_theme`). When no `[syntax]`
  token is set, the built-in `SyntaxTheme::default()` palette is used, so
  language defaults match what mdcat shows for code blocks today.
  **No new theme keys.** The 3-second `<n>g` target highlight reuses the
  existing cursor-row style rather than adding theme keys: the target number
  keeps the full cursor foreground/background + bold, and the rest of the
  row gets only the cursor background (foregrounds/modifiers preserved).
- **Load cost:** the `SyntaxSet` is loaded lazily on first code-file open,
  not at startup, so markdown-only users never pay for it.
- **Plain-text files** (`.txt`, unknown extensions the user chooses to
  show) render unhighlighted in the `text` colour.

## Non-goals

- No built-in editing, no code writing of any kind in the viewer; `e` to
  the external editor only. No plans to add an editor later.
- No touching the markdown rendering pipeline: `Reader`, mdcat rendering,
  link extraction/indexing/resolution, images, and wikilinks are unchanged
  except for the open-dispatch seam.
- No line-number gutter in the Markdown reader and no change to its
  numbered-link digit entry. In the code viewer, line numbers and
  go-to-line are implemented as above; no wrap toggle or horizontal
  scrolling. In-file search is specified in `code-reader-search.md`.
- No following links to code files from notes, and no code files in the
  `h`/`l` reader history or the link index.
- No body search over code files (vault search lists allowed code files by
  filename only per its spec), and no note metadata (description/word
  count/front matter) for code files.
- No "new code file" prompt; `a` creates markdown notes only.
- No `.gitignore` semantics and no `ignore`-crate walker; visibility is the
  config filter plus the existing hidden-file rule.
- No binary rendering, no syntax-error diagnostics, no tree-sitter.

## Acceptance criteria

- With visibility at its default, the browser behaves exactly as today:
  markdown notes only under `NOTES`.
- With code visibility enabled, programming-language, config-format, and
  plain-text files appear after the notes in a unified `FILES` section with a
  single total count. Code files are grouped by extension without language
  subheaders, keep their own glyph and shown extensions, and have no note
  metadata. With no visible code files, the original `NOTES` section remains.
- `enter` on a code file opens the read-only highlighted viewer at full
  width; scroll/page/top/bottom keys work; `q`/`Esc` return to the browser
  with the cursor unchanged.
- Highlighting follows the theme's `[syntax]` tokens with no new theme
  keys; with no `[syntax]` table set, the built-in syntax palette applies.
- Editing from the viewer (`e`) uses the external editor and returns to
  the reloaded file at the same scroll position; external saves while the
  viewer is open also reload in place.
- Opening a binary, non-UTF-8, unreadable, or over-cap file fails in the
  browser message row without leaving the browser or corrupting the list.
- The markdown reader and link index behave exactly as before; search may
  additionally include allowed code files by filename only (per the search
  spec), and no code file enters the link index, note-metadata cache, or
  reader history.
- Narrow/small terminals render without panicking (lines clip; chrome
  truncates/adapts as the reader's does, including a responsive source-line
  range/total and percentage header).
- `code_line_numbers` defaults to `true` both when omitted and in newly
  written config files (with a comment and `code_line_numbers = true`).
  When true, only the standalone code viewer shows a dim, right-aligned
  1-based gutter; when false, it does not. The Markdown reader never gains
  this gutter.
- The code-viewer header shows the visible inclusive 1-based source-line
  range and total line count alongside scroll percentage, adapting on narrow
  terminals.
- Normal code-viewer digit entry supports `<n>g` (including `0g` → top,
  leading zeros, out-of-range/overflow → bottom, no movement for visible
  targets, centered/clamped offscreen jumps), `<n>G` → clear and bottom,
  standalone `g`/`G` and `Home`/`End` aliases, help-row pending display,
  `Backspace` last-digit removal, `Esc` cancelling only the entry, and
  unrelated keys cancelling without acting. Search editing keeps digit,
  `Backspace`, and `Esc` precedence; close/file change resets entry; Markdown
  reader numbered-link entry is unchanged.
- Lowercase `g` (`<n>g`), never `Enter`, confirms numeric go-to-line and sets
  a 3-second whole-row highlight on the resolved target: cursor background
  across gutter, gap, source, and trailing cells to the content edge; the
  number keeps cursor foreground/background + bold, and gap/source keep
  their foregrounds/modifiers (only background overridden). Resolved
  line is 1 for `0g`, requested valid line (including visible/no-scroll
  targets) otherwise, last line for out-of-range/overflow, and none for an
  empty file. A new `<n>g` replaces target/deadline; viewer close or
  opening/attempting another code file clears it. `<n>G`, standalone
  navigation, and ordinary scrolling create none; a hidden gutter draws none
  while jumps still work. Expiry is deadline-driven, redraws without another
  keypress, and uses no continuous redraw loop; Markdown reader is unchanged.

## Implementation map

Implementation map for code reading and its finalized line-number and
go-to-line extension:

| Area | Where | Change |
|---|---|---|
| Config | `src/config.rs`, `docs/config.md` | `code_extensions` allowlist and `code_extensions_exclude` denylist with markdown-only default; `code_line_numbers` default `true` documented in `DEFAULT_CONTENT`; tests for parse/defaults/precedence and omitted `code_line_numbers` default |
| Listing | `src/browser.rs`, `docs/browser.md` | `list()` visibility filter beside the existing `.md` rule; entry kind distinguishes note vs. code; folder previews/counts stay markdown-only |
| Viewer | `src/code.rs`, `docs/code.md` | UTF-8 read + size cap, `syntect` highlighting into ratatui text, scroll/page/top/bottom, `reload_if_changed`, visible inclusive 1-based line range, and `go_to_line` scrolling only (CodeViewer returns no resolved-target result and owns no highlight target/deadline state or expiry) |
| App state/routing | `src/app/mod.rs`, `src/app/update.rs`, `src/app/refresh.rs`, `docs/app.md` | `code_view` beside `reader`; unified `FILES` section with `NOTES` fallback; open dispatch by kind; watcher reload for the open code file; `e` return-to-viewer; pending line-entry routing, App-owned resolved target and `Instant` deadline state for the 3-second highlight (`<n>g` `g`-only creation, replacement, close/another-file-open-attempt clearing, and expiry handling), and search-editing precedence |
| Event loop | `src/main.rs` | Caps its existing 25ms/250ms poll timeout by the App highlight's remaining deadline, expires the highlight before drawing, and redraws on expiry without another keypress, a separate timer thread, or a continuous redraw loop |
| Rendering | `src/ui/browser.rs`, `src/ui/code.rs`, `docs/ui.md` | `FILES` rows with a single total count and no language subheaders, original `NOTES` fallback, code glyph, full-width viewer draw with optional dim right-aligned gutter, whole-row cursor-background target highlight (number keeps full `cursor_row()`), responsive range/total header, and pending-entry help row |
| Theme reuse | `src/ui/theme.rs`, `docs/ui.md` | Reuse `reader_render_theme()`/`syntect_theme()` and existing cursor foreground/background + bold (`cursor_row`): full style on the target number, cursor background only on the rest of the target row; `None` syntax → `SyntaxTheme::default()` for the code viewer; no new keys |

Focused tests (per the project workflow): visibility filtering (default
off, allowlist/denylist behaviour, hidden files, extension case); unified
`FILES` listing, `NOTES` fallback, extension grouping and code titles; open
dispatch (markdown → reader, code → viewer, binary → error); highlighting
smoke tests (known token colours, plain-text fallback, theme on/off); reload
on save preserving position; size-cap and non-UTF-8 errors; `code_line_numbers`
default/parse/gutter toggle; visible range and `go_to_line` edge cases;
pending-entry editing, help-row display, search-editing precedence, unrelated
keys, and close/file-change resets; deterministic `<n>g` target-row
highlight tests covering lowercase-`g` confirmation (`Enter` does not confirm),
target mapping (`0g` → 1, valid/visible target, out-of-range/overflow → last,
empty file → none), new `<n>g` target/deadline replacement, clear on viewer
close and on successful or failed attempts to open another code file, no
creation by `<n>G`/standalone navigation/scrolling, and no highlight when
`code_line_numbers = false` while the jump still works; deadline-boundary
expiry via injected/fake time without sleeps, scheduled expiry redraw with no
keypress and no continuous redraw loop; span-level rendering checks that
the whole target row gets the cursor background while the number keeps
cursor foreground/background + bold and gap/source foregrounds/modifiers are
preserved, trailing cells fill to exact display width (wide-character and
tiny-width cases included), and non-target rows match baseline;
narrow-terminal rendering without panics; regression
checks that Markdown reader links/numbered digits and code search are
unchanged and search matches its spec.

## Open decisions (during development)

- The code-file glyph/icon in the browser list.
- The size/line cap values and their error wording.
- Tab width, long-line clipping, and empty-state wording with code visibility on.

## Deferred / later

- Horizontal scrolling for long lines; optional soft-wrap toggle.
- Following a note link to a code file (opens the viewer) and including
  code files in reader history.
- Tree-sitter highlighting, if `syntect` quality proves insufficient.
- Search over code file bodies, if the search spec is ever extended beyond
  filenames.
