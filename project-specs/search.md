# Search

> Decisions (2026-12-22): vault-wide search from the browser with `/`.
> Live full-screen result list, one row per result, ranked by a weighted field
> score. Body text comes from a throwaway snapshot; the link index is
> unchanged. No in-note find in the reader in this MVP.
>
> Updated (2026-12-28): search opens immediately with a metadata-only
> snapshot cloned from the link index (or an empty snapshot while the index
> loads), while the full body scan runs in the background on a dedicated
> search thread. Queries over metadata work while body text loads; stale
> scans are ignored and the selected result is preserved when the full
> snapshot arrives.
>
> Updated (2026-12-28): search also includes the visible code files allowed
> by the browser's `code_extensions` allowlist after the
> `code_extensions_exclude` denylist, matched by filename only (no body
> text). The denylist wins over explicit allows and `"*"`; markdown notes
> are unaffected. Code results score as the title (weight 100 plus title
> quality bonuses), use the
> `</` row glyph, and `Enter` opens them in the code viewer at the top. They
> appear when the background full scan replaces the metadata snapshot.
>
> Updated (2026-12-29): the full search snapshot is now built eagerly in the
> background at startup, retained in memory as an `Arc` for the whole app
> session, and shared across search opens without cloning. Watcher and
> `apply_editor_exit` changes reconcile the retained snapshot incrementally,
> or queue a background rebuild for directory changes while the old snapshot
> stays usable. Larger scans read/parse files in parallel using standard
> threads. Still no persistent on-disk index; first search open after startup
> indexing is ready, and reopening never reindexes. The goal is that
> `searching vault…` appears for less than 0.1s even when opening `/` and
> typing immediately once the startup build has landed.
>
> Updated (2026-12-29): search result rows are refined single-line cards
> focused on readability of the target information: title (match
> highlighted), a capped title width so the matched snippet keeps the
> flexible share, and the vault-relative path muted and right-aligned (clipped
> from the left to keep the filename, redundant when it equals a code
> filename). Title, path, and snippet matches are all accent-highlighted.
> Paths drop first on narrow terminals (below 64 columns), then snippets
> (below 40 columns), then the title truncates.
>
> Updated (2026-12-29): search ranking is rebalanced so headings never
> outrank a bare title: heading score contributions are capped at one
> matching heading (50 < 100), while extra matching headings remain in the
> occurrence tie-break. Title matches also gain quality bonuses: exact title
> +50, title prefix +25, plain substring +0.
>
> Updated (2026-12-29): search ranking prefers files closer to the vault
> root: every match (notes and code files) loses 10 points per ancestor
> folder in its vault-relative path, floored at 1, so otherwise-equivalent
> files in parent directories outrank files in child directories.

## Summary

Search is a way to jump to a note by its title, path, headings, front-matter
description, or body text — or to a visible code file by its filename —
without walking folders by hand. Pressing `/` in the browser opens a
full-screen search view; results narrow live as the query is typed, best
matches first. `Enter` opens the top-ranked hit at the place it matched
(or the code viewer at the top for a code file). Closing search returns to
the browser exactly as it was. Nothing in the view changes files.

## Scope and source

- **Vault-wide:** search every `*.md` under `notes_dir` (the browser `root`),
  recursively, at any depth — not only the folder currently listed. The walk
  uses the same visibility rules as the link index (`src/links/index.rs`):
  case-insensitive `.md` extension, skip hidden entries (names starting with
  `.`, which also covers `.git/`), follow directory symlinks with a
  visited-path loop guard, skip dangling symlinks. When the combined
  `code_extensions`/`code_extensions_exclude` filter allows code files (the
  same `browser::CodeExtensions` value that drives the browser's `FILES`
  section, which falls back to `NOTES` when no code files are visible), the
  same walk also records those visible non-markdown files by
  filename only. The allowlist is empty by default and supports `"*"`; the
  denylist uses the same syntax and wins over explicit allows and `"*"`.
  Exclusions never hide markdown notes. Code files are never read: their
  bodies, headings, descriptions, and parent folders are not searched, and
  binary or non-UTF-8 code files are still listable by name.
- **Browser only:** `/` is handled in the normal browser state only. It is
  not handled in the reader (no in-note find in this MVP), while a prompt,
  confirmation, help overlay, or history view is open.
- **Eager, retained snapshot:** after configuring `code_extensions`, the
  binary calls `App::start_search_index()`, which queues one
  `Effect::BuildSearch { root, code, request_id }` at startup. The event
  loop runs the full `search::Snapshot::scan_with(&root, &code)` on a
  dedicated `naskah-search` thread — not the shared FIFO background worker
  — and delivers `Msg::SearchLoaded { snapshot, request_id }`. The full
  snapshot is retained in `App::search_index` as an `Arc` for the whole
  session. Scans of eight or more files read, parse, and normalise files in
  parallel on standard-library worker threads while preserving walk order.
  Each keystroke re-scores the in-memory snapshot; no file is re-read while
  typing. Nothing is stored on disk.
- **Instant open from retained memory:** `/` always opens the view
  immediately with no synchronous filesystem scan. When the retained
  snapshot exists, the view shares the same `Arc` via
  `SearchView::new_shared` without cloning vault data and emits no
  `BuildSearch` effect; full body and code results are already available.
  Closing search with `Esc` or opening a result keeps the retained
  snapshot, so reopening never reindexes.
- **Fallback while startup build is pending:** if `/` is opened before any
  snapshot exists, the view reuses the in-flight eager build (or queues one
  if none was started). It shows a metadata-only snapshot built from
  `Snapshot::from_index(&App.index)` when the link index is ready (zero
  disk I/O; empty bodies, no code entries) or `Snapshot::empty()` otherwise;
  `SearchView::body_pending` is true until `Msg::SearchLoaded` lands, and
  `Msg::IndexLoaded` refreshes that metadata fallback only while no retained
  snapshot exists. Body/code results appear when the full snapshot arrives.
- **Loading and stale requests:** `Msg::SearchLoaded` is accepted only when
  its `request_id` matches `App::search_request`; stale ids are ignored. On
  acceptance it stores the retained snapshot, replaces any open view's
  shared snapshot (`SearchView::replace_snapshot_shared`) with
  `body_pending` false, and applies any watcher/editor changes queued while
  the build was in flight. On replacement the result cursor stays on the
  same selected result by relative path when it still matches, otherwise it
  falls back to the first result or empty as normal.
- **Incremental freshness:** `Msg::VaultChanged` and `apply_editor_exit`
  reconcile the retained snapshot with `Snapshot::refresh_paths`: changed
  markdown files are re-read and replaced by relative path, allowed code
  files rebuild their filename-only record, removed paths drop matching
  entries (including a removed directory's subtree), and non-indexed paths
  are ignored. An existing directory (or a `rescan` watcher batch) returns
  `RefreshOutcome::NeedsRescan`, which queues a background `BuildSearch`
  while the old snapshot stays usable; the new snapshot replaces it on
  arrival. Paths reported while search is open (or while a build is in
  flight) are queued and applied when the view closes / the build lands
  (changes while open appear on the next open; there are no live result
  updates inside the open view). Edits made while search is closed appear
  on the next open without a full scan for file-level changes.
- **Unreadable files:** a note that cannot be read or is not valid UTF-8 is
  skipped silently. A code file is listed by filename without being read;
  opening it still reports the code viewer's error in the browser message
  row. Search stays usable; there is no error screen.
- **No search-specific configuration:** reuses the existing
  `code_extensions` allowlist and `code_extensions_exclude` denylist, with
  no new theme tokens or dependencies. (`unicode-normalization` and
  `pulldown-cmark` are already used by the link index.)
- **Scoring is synchronous; scanning is not:** query scoring on each
  keystroke runs on the single-threaded event loop against the in-memory
  snapshot. The full vault body scan runs once eagerly off the event loop on
  the dedicated search thread, fans out file processing over standard
  threads, and is retained for the session; directory-change rebuilds reuse
  that thread. There is no debouncing, no persistent index, no SQLite, and
  no shared background worker for search. Linear scans are the design; a
  few-thousand-note vault is the assumed scale.

### What each snapshot note holds

One read of the file produces all of it:

- Vault-relative path and its filename stem.
- Title and headings, from the link extraction (`links::extract`) run on
  the same source — first H1 else stem, headings in document order.
- The front-matter `description` string, parsed the same way the browser
  list parses it (`note_meta`); `None` when absent or malformed.
- Body text: the source with the front-matter block removed, stored as one
  owned string (and matched line by line). Body text is plain source text,
  markdown syntax included — search is grep-like, so code blocks, code
  spans, link syntax, and raw URLs are all searchable text. The
  front-matter block itself is not body text; only its `description` is
  searched, as its own field, parsed from front matter by
  `note_meta::parse_description` without a body word count. Other
  front-matter keys and tags are not searched in this MVP.
- Metadata-only snapshots built from the link index carry the same fields
  above with body text empty until the full scan replaces them.
- Modification time, for the recency tie-break.

A code-file snapshot record is deliberately filename-only: it stores the
vault-relative path, `is_code = true`, the filename with extension as the
title, and the modification time, with empty headings, description, body,
and snippet. No file contents are read.

## Screen

Search replaces the browser for the duration of the view, using the same
full-screen chrome as history (header, body, footer rule, help row). Closing
it returns to the browser with its directory, cursor, scroll position,
selections, clipboard, and visual state unchanged.

```
Naskah  Search  ~/notes                       3 of 12 results
/ witchcraft▌
▌≡  Witchcraft notes  …the old witchcraft trial…  archive/witchcraft.md
─────────────────────────────────────────────────────────────────────
↑/↓ move · PgDn/PgUp page · Enter open · Esc back
```

- **Header:** brand, `Search`, the home-shortened vault path, and a
  right-aligned result count. With a non-empty query it reads
  `<cursor> of <total> results` (one-based cursor over matching notes);
  with an empty query it is absorbed into the hint state below.
- **Query row:** `/ ` followed by the query text and a block cursor. While
  the query is empty, a muted hint is shown instead:
  `type to search titles, paths, filenames and text`.
- **Result rows:** one row per matching note or code file — cursor rail
  (`▌`) and tinted band on the cursor row (browser/history style). Note
  rows show the `≡` note glyph, the note **title** with its matched
  substring highlighted, a one-line snippet (below) with its match
  highlighted, and the vault-relative path muted and right-aligned (clipped
  from the left with `…` to keep the filename, and with any visible match
  highlighted). The title takes at most two-fifths of the content width
  when a snippet is shown so the snippet keeps the flexible share; when no
  snippet is shown the title can use the full width. Code rows show the
  two-cell `</` glyph (`▌</ ` on the cursor row, `</  ` otherwise, keeping
  titles aligned), the filename with extension with its matched substring
  highlighted, no body snippet, and the vault-relative path only when it
  differs from the filename. There is no result cap; the list scrolls like
  history.
- **Snippet:** the best hit's text (see Ranking), on one line: whitespace
  collapsed to single spaces, control characters removed so note text
  cannot emit terminal control sequences (history precedent), and clipped
  with `…` to its share of the row width. When the snippet is clipped
  around a match, keep the match visible with a leading `…` when the start
  is cut. The matched substring in the title, path, and snippet is drawn in
  the accent style; the snippet text itself shows the match, so colour is
  never the only cue. A title/path-only hit shows the note's first body
  line as unhighlighted context, or no snippet when the note has no body
  lines.
- **States:**
  - *Hint:* empty or whitespace-only query — no rows, the query-row hint.
  - *Ready:* the ranked rows for the current query.
  - *Loading body text:* while `SearchView::body_pending` is true, metadata
    queries still show results immediately; a non-empty query with no
    current results shows `searching vault…` instead of a false no-results
    message, and the help row appends ` · indexing vault…`.
  - *No results:* `no matches "<query>"` in the body once the full snapshot
    is loaded.
  - *Empty vault:* the no-results line for any query once loading finishes;
    the hint line before typing. (No separate state is needed.)
- **Narrow terminals:** drop columns before truncating, in this order:
  path (below 64 columns), then snippet (below 40 columns), then the title
  (truncated with `…`). The query row truncates the query from the left so
  the cursor stays visible. The layout must not panic at zero or very small
  sizes. Exact width gates are set during implementation, following
  history's named-gate style; the drop order is the requirement.

## Interactions

The view is opened with `/` while browsing. Everywhere else the view is
open, printable keys type into the query — this view has no single-letter
commands of its own.

| Key | Action |
|---|---|
| Printable character | Insert at the query cursor (including `j`, `k`, `g`, `G`, `q`, `t`) |
| `Backspace` / `Delete` | Delete before / at the query cursor |
| `Option/Ctrl+Backspace`, `Ctrl+W`, `Cmd+Backspace`, `Ctrl+U` | Delete word backward / to line start |
| `Option/Ctrl+Delete`, `Alt+d`, `Cmd+Delete`, `Ctrl+K` | Delete word forward / to line end |
| `Left` / `Right` | Move the query cursor by character |
| `Option/Ctrl+Left/Right`, `Alt+b`/`Alt+f` | Move the query cursor by word |
| `Home` / `End`, `Cmd+Left/Right/Up/Down`, `Ctrl+A`/`Ctrl+E` | Query cursor to start / end |
| `Down` / `Up` | Move the result cursor |
| `PageDown` / `PageUp` | Move one page through the results |
| `Enter` | Open the cursor result (no-op when there are no results) |
| `Esc` | Close search, back to the untouched browser |
| `Ctrl-C` | Quit Naskah |

- Query editing reuses the footer prompt's model (`src/app/prompt.rs`):
  a byte cursor kept on character boundaries, the same insert/delete/move
  behaviour. Typing, deleting, or moving the cursor can change the query;
  any query change resets the result cursor to the first result and
  re-scores the snapshot synchronously.
- `j`/`k` therefore type letters rather than move — unlike history, there
  are no vim motion keys in this view; `Down`/`Up` and the page keys move.
  `q` types `q`; only `Esc` (or opening a result) leaves the view.
- Opening a note result closes search and opens the note in the reader
  with a fresh reader history (the same as `Enter` in the browser),
  scrolled to the best hit. Opening a code result closes search and opens
  the code in the read-only code viewer at the top (as `Enter` on a code
  entry does); an unreadable, binary/non-UTF-8, or over-cap code file stays
  in the browser with the error in the message row. Leaving the reader or
  code viewer returns to the browser listing as it was — search does not
  navigate the browser to the result's folder, and the browser cursor does
  not move.
- `/` while a visual range is active commits the range first (the existing
  browser behaviour for non-visual keys); selections themselves are
  preserved and visible again on return.
- Scrolling is by result row; movement, paging, query changes, and terminal
  resize keep the cursor result visible (history's scrolling guarantee).

## Matching and ranking

### Matching

- The query is trimmed. The whole trimmed query — spaces included — must
  appear as **one substring** of a field. `getting started` finds that
  phrase, in that order, with nothing in between.
- Comparison is case-insensitive and Unicode-normalised: NFC-normalise,
  then lowercase, applied to both the query and each field (the same
  approach as `normalize_key` in `src/links/resolve.rs`). Percent-encoding,
  path separators, and markdown syntax are matched literally as written.
- No fuzzy subsequence matching, no tokenised AND, no regex, and no
  diacritic folding (`cafe` does not match `café`) in this MVP.
- Occurrences of the query in a field are counted non-overlapping.
  An entry matches when its total score (below) is greater than zero.
- A code file matches its filename only — the basename including its
  extension (for example `main.rs`) — and scores as the title field (base
  weight 100 plus exact/prefix title bonus). Its parent folders (path),
  headings, description, and body are not searched; no body text is read
  for code files.

### Ranking metrics

Score is the sum over fields, minus a depth penalty. Weights express field
priority: a title hit carries as much weight as the largest body contribution
the cap allows, anything beyond a bare title hit wins outright, and heading
contributions are capped below a bare title hit so headings never outrank
titles. Title matches also earn a quality bonus for exact or prefix matches.
After the field sum, every match (notes and code files) loses 10 points per
ancestor folder in its vault-relative path, floored at 1, so files in parent
directories outrank otherwise-equivalent files in child directories.

| Field | Weight | How counted |
|---|---|---|
| Title (first H1, else filename stem; code filename with extension) | 100 base + 50 exact / 25 prefix | Boolean substring, plus bonus when the normalized title equals the query (+50) or starts with it (+25) |
| Vault-relative path (notes only) | 80 | Boolean; the path as written with `/` separators |
| Headings (notes only) | 50 | Per heading containing the query, capped at 1 heading for the score (extra matching headings still count in tie-break 1) |
| Front-matter `description` (notes only) | 30 | Boolean |
| Body (notes only) | 10 | Per occurrence across all body lines, capped at 10 occurrences |
| Depth penalty (all results) | −10 per ancestor folder | Floored at 1; root files pay 0, files one folder deep pay 10, etc. |

Tie-breaks, applied in order when scores are equal:

1. More total occurrences, counted uncapped (title/path/description count
   as one each; headings and body as counted).
2. Shorter `title + vault-relative path` length (the more specific name wins).
3. Most recently modified first; a missing modification time sorts last.
4. Vault-relative path ascending, so ordering is fully deterministic.

Worked consequences of the caps (the intended behaviour, not coincidences):

- A bare substring title hit (100) ties a note with 10+ body occurrences at
  the cap (10 × 10), then wins on tie-break 1 only if its occurrence count
  is higher — a bare title hit has 1, so 10 body occurrences beat it. That
  is deliberate: ten substantive mentions are stronger evidence than a
  passing title. Exact (+50) and prefix (+25) title hits win outright, and
  a title hit plus anything else wins outright.
- Heading score contributions cap at one heading (50), so even many
  matching headings stay below a bare title hit (100); extra matching
  headings still count as evidence in tie-break 1.
- One heading hit (50) beats up to four body occurrences, ties five, and
  loses to six or more (subject to the same tie-breaks).
- A description hit (30) sits between three and four body occurrences.
- Identical matches in different folders rank shallower first: a root note
  outranks the same note one folder deep by 10 points (one body occurrence),
  and every additional ancestor folder costs another 10 (floored at 1). This
  applies to all match fields and to code files too.

The caps bound the score, not the evidence: tie-break 1 uses the uncapped
occurrence counts. State this in code tests.

### Best hit (snippet and landing)

The best hit is the highest-weight field the query matched in; within a
field, the earliest match in document order wins.

| Best-hit field | Snippet | `Enter` lands |
|---|---|---|
| Title or path (note) | First body line (context only) | Top of the note |
| Heading | The heading text | That heading (`Reader::scroll_to_heading` with the matching occurrence index, so duplicate headings land on the right one) |
| Description | The description text | Top of the note |
| Body | The matching line, windowed around the match | The matching line |
| Title (code file) | None (code bodies are never read) | Top of the code viewer |

Landing on a body line: the snapshot stores the source line number of the
first body occurrence. The reader is rendered from markdown, so line
numbers do not map exactly onto rendered rows; landing scrolls to the
first rendered line containing that source line's text (trimmed), the same
contains-matching the heading scroll already uses. This is approximate
under wrapping and reflow — the spec accepts that rather than building a
source-to-rendered line map in this MVP. If no rendered line contains the
text (e.g. the line is inside a code block the snippet still searched),
the note opens at the top.

## Non-goals

- No in-note find (`/` in the reader), and no find-next/previous.
- No current-folder-only filter mode; vault-wide only.
- No fuzzy, tokenised, regex, or case-sensitive query modes; no query
  syntax of any kind.
- No search over tags, other front-matter keys, link targets, or code file
  bodies/paths; markdown notes keep the full field set and allowed code
  files match their filename only.
- No actions on results beyond opening (no edit, trash, copy, or rename
  from search), and no result preview/peek pane.
- No live updates while the view is open (queued changes appear on the next
  open), no persisted index, no long-lived file-watcher indexer beyond the
  app's startup scan plus on-demand rebuilds, no shared FIFO background
  worker for search, and no search-specific configuration keys.

## Acceptance criteria

- `/` in the browser opens search immediately over every visible note in
  the vault; opening performs no synchronous disk scan. `/` does nothing in
  the reader, history, help overlay, prompt, or confirm.
- Startup queues one background full-scan request carrying the configured
  `CodeExtensions` filter (allowlist minus denylist); stale results for
  older request ids are ignored. The full snapshot is retained in memory
  across search opens and replaces the metadata snapshot without losing the
  selected result by relative path when it still matches. Once ready,
  opening `/` and reopening after `Esc`/Enter emit no scan, show no
  `searching vault…`, and expose full body/code results immediately.
  File-level watcher/editor changes update the retained snapshot without a
  full scan; directory changes queue a background rebuild while the old
  snapshot remains usable.
- While body text is loading (only before the first eager build lands),
  metadata queries return results immediately, a query with no current
  results shows `searching vault…` (not the no-results message), and the
  help row includes the indexing suffix. Code filename results appear only
  once the background full scan arrives.
- With code visibility at its default (empty `code_extensions`), search
  stays markdown-only even when `code_extensions_exclude` is non-empty. With
  allowed extensions or `"*"`, visible code files allowed after exclusions
  join the results; denied extensions stay out even when explicitly allowed
  or covered by `"*"`, while markdown notes remain searchable. Code results
  match by filename with extension as a title match (weight 100 plus title
  quality bonuses), never by body or
  parent path, and show the `</` glyph with no snippet.
- Typing narrows results live, one row per matching note or code file, in
  the weighted order above with deterministic tie-breaks; the header count
  matches the rows.
- `Enter` opens the cursor note at its best hit: heading hits land on the
  heading (including duplicates), body hits land on the matching line
  where the rendered text allows it, title/path/description hits open at
  the top. A code result opens in the code viewer at the top; open errors
  stay in the browser message row.
- `Esc` closes search and restores the browser — directory, cursor, scroll,
  selection, clipboard, visual state — exactly as it was; the retained
  snapshot stays in memory for the next open.
- Empty query shows the hint and no rows; a query with no matches shows
  the no-results line once loading completes; narrow terminals drop path,
  then snippet, then truncate the title, without panicking.
- Search performs no filesystem writes, creates no persistent index, and
  makes no config changes.

## Implementation map

Implemented layout:

| Area | Where | Change |
|---|---|---|
| Snapshot + scoring | `src/search.rs`, `docs/search.md` | Walk, parallel read-once snapshot with one owned body string (reuse `links::extract` and `note_meta::parse_description`), filename-only code records for files allowed by `CodeExtensions` after exclusions via `Snapshot::scan_with`, metadata-only `Snapshot::from_index` and `Snapshot::empty`, incremental `refresh_path`/`refresh_paths` returning `RefreshOutcome` (`Updated`/`Unchanged`/`NeedsRescan`), ASCII-fast normalisation, weighted scoring, best-hit selection; unit tests |
| View state + keys | `src/app/search.rs` | `SearchView` (query + cursor into `Prompt`-style editing, shared `Arc<Snapshot>`, results, cursor/scroll, `request_id`, `body_pending`), `new`/`new_shared`/`loading`/`loading_shared`/`replace_snapshot`/`replace_snapshot_shared`, cursor preservation by relative path, Enter routing to `open_code` for code results and `open_reader` for notes; app tests |
| Routing + retention | `src/app/update.rs`, `src/app/mod.rs`, `src/app/search.rs`, `src/app/refresh.rs`, `src/app/message.rs` | `App::start_search_index` queues one eager `BuildSearch`; `App::search_index` retains the full snapshot as `Arc`, `search_index_pending` tracks builds, dirty path/rescan queues defer changes reported while open or pending; `/` shares the retained snapshot (no scan) or falls back to metadata/empty while pending; `Msg::SearchLoaded` accepted only for current `App::search_request`, stores/updates shared snapshot and applies queued changes; `Msg::VaultChanged` and `apply_editor_exit` call `refresh_search_paths` for incremental updates or a background rebuild on directory reports; closing search retains the snapshot; `Msg::IndexLoaded` refreshes metadata only while no retained snapshot exists; search keys checked beside history (before prompt/confirm); resize forwarding like history |
| Background scan | `src/main.rs` | `run()` calls `app.start_search_index()` after configuring code extensions; `Effect::BuildSearch` runs `Snapshot::scan_with(&root, &code)` on a dedicated `naskah-search` thread directly (not the shared FIFO worker) and sends `Msg::SearchLoaded` |
| Rendering | `src/ui/search.rs`, `src/ui/mod.rs` | Full-screen draw branch like history; `</` code rows with no snippet; `searching vault…` while pending with no results; help suffix ` · indexing vault…`; snippet windowing in `src/ui/text.rs` if needed; theme tokens only |
| Landing | `src/reader.rs` | `scroll_to_line_containing(text)` beside `scroll_to_heading` |
| Help | `src/ui/help.rs` | Add `/ search` (the `?` overlay; the one-line help bar is already full) |
| Docs | `docs/search.md`, `docs/app.md`, `docs/ui.md`, `docs/reader.md` | Per the module-doc rule, in the same change |

Tests (focused, per the project workflow): scoring tiers, caps, and every
tie-break; normalisation (case, NFC/NFD input, spaces in the query);
snapshot skip rules (hidden, non-UTF-8, symlink loop); metadata-only
snapshot behavior; best-hit choice per field including duplicate headings;
code visibility defaults, allowed extensions, `"*"`, denylist precedence and
markdown immunity, filename-with-extension title matching, no
body/path matching, code results absent
until the full scan, code-viewer dispatch and open errors; key routing
(typing `j`/`k`/`q`, `Esc` restore, `Enter` landing) via app tests and
`TestBackend`; pending-body loading state, stale `request_id` rejection,
and cursor preservation across snapshot replacement; narrow-width rendering
without panics including `</` rows.

## Deferred / later

- In-note find in the reader (`/` while reading): next/previous match and
  in-page highlighting, reusing this spec's matching rules.
- A current-folder filter mode, if vault-wide search proves too broad for
  day-to-day jumps.
- Fuzzy subsequence matching as an automatic fallback when a substring
  query finds nothing.
- Search over tags and other front-matter fields once those are indexed
  (linking Tier 1), and live result refresh while the search view is already
  open (today changes are applied when the view closes).
