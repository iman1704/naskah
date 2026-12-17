# Browsing UI redesign

> Decisions recorded on 2026-12-17 from `ui-redesign/mockup.png`,
> `ui-redesign/mockup_footer.png`, and the follow-up Q&A. Status: agreed,
> ready to implement.

## Goal

Make the browsing screen more informative: section entry counts and rules,
each folder's latest note, a note's front-matter description, word count and
reading time, compact dates, and a one-line footer context area. Add
config-selectable color theming without changing today's default palette.

## Scope

In scope:

- The browser header summary, list (section headers, folder rows, note rows),
  and footer context line.
- Recursive folder latest-note previews.
- Note descriptions from front matter, word count, and reading time.
- The new relative and absolute date labels.
- Narrow-terminal fallbacks for the new list columns.
- Theme loading via `theme = "name"` and a `theme.toml` file.

Out of scope; keep the current design:

- The reader screen's layout and behavior.
- The `?` help overlay, prompt/confirm components' visual design, empty state,
  and the error/watcher message row (colors come from the active theme).
- Selection, multi-select, clipboard, and visual-mode markers/bands. They
  keep today's design for now and only pick up the active theme's colors.
  Restyling these is a later task.
- Key bindings and the hotkey help line. Keep today's help line exactly as
  it is; do not add the mockup's `/` search or `n` new hints.
- Shipping a Solarized Light theme file. Only the theme-loading capability
  is in this change.
- Live preview updates for changes in nested folders (deferred; see below).

Mockup details intentionally not implemented:

- The rounded outer frame, drop shadow, and inset margin are mockup
  presentation only. Content sits flush at the terminal edges.
- The lowercase badge brand, dark bold breadcrumb, and any header divider
  rule are not used. The header keeps its current look except for the
  right-hand summary text described below.
- The boxed key-cap footer row is not used; keep the current help bar.
- The mockup's `ago` suffix is superseded by the date scheme below.

## Screen layout

The browser screen is full-width and has no border or horizontal padding:

```
header           1 row   unchanged except the right-hand summary
message row      1 row   unchanged; blank or an error/watcher message
list             remaining height
footer rule      1 row   horizontal rule
footer context   1 row   cursor context, or prompt/confirm/status/visual text
hotkey help      1 row   the existing help bar, always visible
```

- Add a full-width horizontal rule row just above the footer context line.
- The footer context line is also where transient prompt, confirmation,
  status, and visual-mode text appear (see Footer).
- The message row and `ListRow::Gap` between sections stay as they are.
- Update the reserved-row accounting from 3 to 5 (header, message, footer
  rule, context, help). `layout::split` gains dedicated footer areas.
- The list gets the remaining height. Very short terminals still render
  without panicking; the list shrinks first.

## Header

Only the top-right summary text changes. Keep the current brand, breadcrumb,
styles, right alignment, and width gate.

- Replace the `N notes · 9/13` portion with `9 of 13`: the one-based cursor
  position over all entries (folders and notes), followed by the total entry
  count. This is the existing `App::position()`.
- Keep the existing state prefixes and separators in front of it:
  `VISUAL`, `copy n` / `cut n`, and `n sel` behave exactly as today. Examples:
  `9 of 13`, `copy 2 · 9 of 13`, `VISUAL · 9 of 13`.
- The note count is no longer shown in the header.
- An empty listing still has position `(0, 0)`, so it shows `0 of 0`.
- Do not add the mockup's badge, breadcrumb restyle, or header rule.

## List

### Section headers

- Format: `FOLDERS 9` and `NOTES 4` — the existing uppercase label, one
  space, then the entry count for that group.
- The count is visually muted; the label keeps the section style.
- After another space, draw `─` (U+2500) repeated to the right edge of the
  terminal. The count is the number of entries in that group in the current
  listing.
- Keep the current rule that empty groups are omitted, and keep the existing
  blank `ListRow::Gap` between the two groups.
- The count and rule are dropped according to the narrow-terminal rules
  below; the label remains.

### Rows

Every row is a single line. Folders use `▸` (U+25B8); notes use `≡` (U+2261).
The glyph comes before the title, as in the mockup.

- Folder title: the folder name, in the existing folder color. The `▸` glyph
  uses the same color.
- Note title: the filename stem without `.md` (today's behavior); the `≡`
  glyph is muted.
- After a note title, when a description exists, add two spaces and the
  description in the muted text color. It is not aligned to a fixed column.
- Right-aligned at the far edge: a note's date, or a folder's
  `latest-note · date` preview. If a folder has no preview, leave the whole
  right-hand side empty (no placeholder).
- Dates use the formatter described in [Dates](#dates).
- The cursor row keeps its full-width band and accent left rail. Its title,
  glyph, description, and right-hand meta use the cursor foreground and bold
  style. Other folder titles stay in the folder color.
- Keep the current cursor rail and selection/clipboard gutter
  (`✓`, `⧉`, `✂`), including their precedence and band styles. The new row
  glyph fills the spare gutter cell: a normal row starts with its glyph;
  the cursor row shows rail + glyph; a state marker still occupies its
  existing cell and takes precedence over the glyph when there is no spare
  cell. Titles stay at the existing starting column so scrolling and
  alignment remain stable.
- Titles are truncated right with `…` using the current width-aware text
  helpers. Do not truncate the title to make room for a description until
  the description has been dropped (see Narrow terminals).
- Sorting, filtering, scrolling, and the empty state are unchanged.

### Folder latest-note preview

- The preview is the most recently modified markdown note anywhere below
  that folder, at any depth (not just direct children).
- Walk the subtree with the same visibility rules as `browser::list`:
  case-insensitive `.md` extension, skip hidden names (any segment starting
  with `.`), and ignore unreadable entries/subtrees. Follow directory
  symlinks only with a visited-directory guard so loops are impossible.
- Pick the note with the greatest modification time. Break ties
  deterministically by path order. Notes without a reported modification
  time are skipped.
- Display the note's title (filename stem, no `.md`), then ` · `, then the
  date label of its modification time. This matches `architecture · 2d`.
- If the subtree contains no note, the preview is `None` and the right-hand
  side is blank.
- Compute previews whenever `browser::list` runs (initial listing and each
  refresh). The watcher stays non-recursive, so a change to a deeply nested
  note becomes visible only after a listing refresh or navigation.

### Note description

- Source: the `description` string in the note's YAML front matter, for
  example:

  ```markdown
  ---
  description: Guidelines for agents working in this repo
  ---
  ```

- Front matter starts at a `---` line at the top of the file and ends at the
  next `---` (or `...`) line. Parse the block as YAML and take a top-level
  string `description`.
- A missing key, a non-string value, malformed front matter, or a missing
  front-matter block means "no description". Do not use a first heading or
  first paragraph as a fallback. Do not fail the listing.
- Render it as plain text (not Markdown), on one line only: trim, collapse
  internal whitespace/newlines to single spaces, and clip to the remaining
  row width with `…`.
- If there is no description, the title is followed directly by the remaining
  gap and the right-hand column; do not add empty separator text.

### Word count and reading time

- Word count is a simple whitespace-separated token count of the note body
  after removing the front-matter block. Markdown syntax is not parsed out.
- Reading time is `ceil(words / 200)` minutes (the mockup's 1.2k words / 6 min
  fits 200 wpm). Zero words gives `0 min`; otherwise the minimum is `1 min`.
- Format the count as `< 1000` exact, and `>= 1000` with one decimal and a
  lowercase `k` (`1.2k`), dropping a trailing `.0`. Use `1 word` / `1 min`
  singular and `N words` / `N min` otherwise. An empty note shows
  `0 words · 0 min`.
- These values feed the note footer context line; they are not shown in the
  list rows (only the description is).

### Lazy metadata and caching

Reading every note during listing is not acceptable. Use a lazy, in-memory
cache:

- Only notes currently visible in the list viewport are loaded (the cursor is
  visible, so its footer metadata is covered too). Do not read off-screen
  notes.
- The cache is keyed by path and stores the parsed metadata (description,
  word count) alongside the file stamp it was read from (modification time
  and length). Reuse an entry while the stamp is unchanged. A changed stamp,
  a new path, or a missing path is a miss. Prune removed paths after a listing
  refresh.
- The UI draw must remain a pure read of `App` state: file reads happen while
  `App` processes updates (after navigation, scroll, resize, listing load,
  and refresh), not inside `ui::draw`. Compute the visible note indices from
  `rows()`, `scroll`, and `viewport`.
- Loading is synchronous on a miss (a few visible files), as with the rest of
  the app's file I/O. No background thread is added.
- A note that cannot be read/missed simply displays no description and no
  stats (title and filename/action remain); try again on a later refresh.
- The cache is process-local and is not persisted.

## Dates

Use local time and the elapsed duration between the timestamp and now:

| Elapsed | Label | Example |
|---|---|---|
| < 1 min | `Now` | `Now` |
| 1–59 min | `{n}m` | `14m` |
| 1–23 h | `{n}h` | `5h` |
| 1–6 d | `{n}d` | `3d` |
| 7–27 d | `{n}w` (floor of days / 7) | `2w` |
| 28+ d, current calendar year | short month + day | `Nov 9` |
| 28+ d, previous year(s) | short month + day + year | `Nov 9, 2025` |

- The labels are exactly as shown: no trailing `ago` (this supersedes the
  first mockup's `2d ago`).
- Use whole elapsed units and floor within the displayed unit (for example
  1h 59m is `1h`). Negative/future durations clamp to `Now`.
- Current year is compared with today's local year. Format the absolute form
  as English `Mon D` (no zero padding), with `, YYYY` for earlier years.
- The same formatter feeds note row dates, folder preview dates, and the
  footer's `modified <date>` value.

## Footer

The footer is three rows: a full-width divider rule, the context line, then
the existing hotkey help line. The help line is always rendered — including
while a prompt, confirmation, status message, or visual-mode line is shown.

### Context line

Normally the context line describes the cursor entry.

**Folder cursor:**

```
▸ tests/   3 folders · 2 notes                              Enter to open
```

- `▸`, the folder name, and a trailing `/`. Then two spaces and the counts
  of the folder's direct, visible children: folders first and markdown notes
  second, joined by ` · `. Counts are not recursive. Use singular/plural
  correctly (`1 folder`, `0 notes`).
- Right-aligned hint: `Enter to open`.

**Note cursor:**

```
≡ README.md   1.2k words · 6 min · modified Nov 10        Enter to read
```

- `≡`, then the filename with its `.md` extension. Then two spaces and the
  word count, reading time, and `modified <date>` joined by ` · `.
- Right-aligned hint: `Enter to read`.
- If metadata is unavailable, omit the metadata segments and keep the
  filename and hint.

**No cursor (empty listing):** leave the context line and its right-hand
hint empty.

Style the footer glyph, name, metadata, and hint with existing semantic
theme tokens (muted metadata, accented name, muted hint). The footer has no
new box, border, or padding.

### Prompts, confirmation, status, and visual mode

- Render prompt, confirmation, visual-mode text, and operation status in
  the footer context line instead of a separate status row.
- Keep today's priority: prompt, then confirm, then visual mode, then
  status, otherwise the normal context line.
- Their content, labels, placeholders, cursors, and styles are unchanged;
  only their row changes. The hotkey help line stays visible underneath.
- Validation errors and `error` / `watcher_error` messages stay in the
  existing message row below the header.

## Narrow terminals

Content sits flush left and uses the full width. Drop optional columns in
this order as the terminal narrows, before truncating titles:

1. Note descriptions
2. Folder latest-note previews
3. Dates
4. Section counts and rules
5. Finally truncate titles with `…`

Use named width gates in `ui::browser`. Initial values:

| Width | Visible |
|---|---|
| >= 72 | everything |
| 56–71 | no descriptions |
| 44–55 | no descriptions, no folder previews |
| 32–43 | no descriptions, previews, or dates; keep section counts/rules |
| < 32 | section counts/rules also hidden; glyph + title only |

The exact gates can be tuned during implementation; the order above is
required. Keep today's existing threshold for the header summary. In the
footer, drop the right-aligned hint first if both sides cannot fit, then
truncate the left text with the existing width-aware helper. No wrapping and
no panics at tiny widths or heights.

## Theme loading

Theming changes colors only, never layout, structure, or modifiers (bold
etc.).

- Add a top-level optional config key: `theme = "theme-name"`.
- Resolve it relative to the directory containing `naskah.toml`:
  `themes/<theme-name>/theme.toml` (so under
  `$XDG_CONFIG_HOME/naskah/themes/<name>/theme.toml`, or the same path below
  `~/.config/naskah`). Omitted, empty, or `theme = "default"` means the
  built-in default and needs no file. Reject names containing a path
  separator or `.`/`..`.
- Missing theme file, invalid TOML, or an invalid color is a startup error
  naming the file (the same path as other config startup errors). Unknown
  keys are ignored. A missing token falls back to the built-in default.
- Theme file shape:

  ```toml
  [colors]
  accent = "#5ac8ff"
  folder = "#3da9ff"
  date = "#3a4a6d"
  section = "#3a4a6d"
  summary = "#3a4a6d"
  breadcrumb = "#a8b6d4"
  breadcrumb_dim = "#3a4a6d"
  status = "#5cffc6"
  error = "#ff5c6c"
  empty = "#8a9abf"
  empty_key = "#5cffc6"
  help_text = "#8a9abf"
  help_key = "#5ac8ff"
  help_border = "#3a4a6d"
  cursor_bg = "#1e2742"
  cursor_fg = "#d6e2ff"
  multi_bg = "#0a0f1e"
  selected_folder = "#5ac8ff"
  marker = "#5cffc6"
  warning = "#ffcc66"
  placeholder = "#3a4a6d"
  ```

- Color values are `#rrggbb` strings. All tokens are optional. Add two
  optional tokens, `background` and `foreground`: when set, fill the whole
  terminal frame with `background` and use `foreground` as the base text
  color. When absent, keep today's terminal defaults.
- The token names are the semantic tokens already in `ui/theme.rs`; new UI
  pieces reuse them (descriptions use the muted/date color, rules and
  counts use the section/summary colors, and so on). Do not add new raw
  colors in widgets.
- Replace the current static `theme::*` color functions with a `Theme`
  value owned by `App` and passed to render functions. `Theme::default()`
  must reproduce today's exact default palette and modifiers. Themes apply
  to all UI that already uses the shared tokens (browser, reader chrome,
  help overlay, prompts, errors) with no layout changes.
- Load the theme once at startup. There is no theme picker or live reload.
- Do not include a Solarized Light theme file yet; it can be added later as
  a normal theme directory once the mechanism exists.

## Implementation map

| Area | Where | Change |
|---|---|---|
| Folder preview data | `src/browser.rs` | Add `NotePreview` to `Entry`; recursive newest-note lookup; tests |
| Note metadata | new `src/note_meta.rs`, new `docs/note_meta.md` | YAML front matter `description`, word count, reading time, note-metadata cache |
| App state | `src/app/` | Cache field, visible-note prefetch, cache invalidation on refresh, `CHROME_ROWS` 3 → 5, active theme |
| Layout | `src/ui/layout.rs` | Footer rule, context, and help areas instead of one status row |
| Footer drawing | new `src/ui/footer.rs` | Divider, cursor context, footer-hosted prompts/confirms/status, unchanged help line |
| List drawing | `src/ui/browser.rs` | Section counts/rules, row glyphs, descriptions, previews, new dates, width gates |
| Header | `src/ui/header.rs` | `9 of 13` summary replacing note count + slash position |
| Theme | `src/ui/theme.rs`, `src/config.rs`, `src/main.rs` | `Theme` value + loader, `theme` config key, path resolution, startup errors |
| Date helper | shared UI helper | New relative/absolute formatter used by rows, previews, and footer |
| Docs | `docs/ui.md`, `docs/browser.md`, `docs/config.md`, `docs/app.md`, new `docs/note_meta.md` | Update in the same change as the code |

If a YAML crate is added for front matter, record it in
`THIRD-PARTY-NOTICES.md`. Do not change `browser::list`'s top-level error
behavior for unreadable subtrees (skip them for previews).

## Tests

Focused tests (per `AGENTS.md`; no full-suite runs unless asked):

- Date formatter at every boundary: 59 s → `Now`, 60 s → `1m`, 59 m, 1 h,
  23 h, 1 d, 6 d, 7 d → `1w`, 27 d → `3w`, 28 d → `Nov 9`, previous year →
  `Nov 9, 2025`, future clamp.
- Front matter: description present, absent, missing key, malformed, quoted
  value, whitespace/newline collapsing; word counts and reading time;
  number formatting (`999`, `1.2k`, `1 word`, zero).
- Note metadata cache: hit does not re-read, invalidates on stamp change,
  prunes missing paths, unreadable note falls back to no metadata.
- Folder previews: nested note wins, hidden entries skipped, unreadable
  subtree skipped, empty subtree yields no preview, symlink loop guard and
  deterministic tie-break.
- Rendering: section count/rule, `▸`/`≡` glyphs, description placement,
  right-aligned preview/date, the new date labels, and header summary with
  state prefixes.
- Footer: folder and note context text, counts, singular/plural, hints;
  prompt, confirm, status, and visual mode replace the context line while
  the help line stays visible; errors remain in the message row.
- Narrow widths hide in the required order without panics; viewport
  accounting uses five fixed chrome rows.
- Theme: default palette unchanged; valid theme file overrides colors;
  missing theme file, invalid TOML, invalid color, and bad name error;
  missing tokens fall back; optional background/foreground fills.
- Update existing UI tests whose expected header/date/footer text changes.

## Deferred / later

- Live folder preview updates: extend the watcher to recursively watch the
  current directory's subtree so nested-note changes refresh previews
  without navigation. Added to `TODO.md`.
- Restyle the selection/clipboard/visual-mode bands for the redesigned
  look.
- Add the Solarized Light theme file (the palette shown in the mockups).
- Search and new-note/new-folder key hints from the mockup (`/`, `n`).
