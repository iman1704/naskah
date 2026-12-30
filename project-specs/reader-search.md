# Reader In-Note Search

> Decisions (2026-12-30): simple literal substring search inside the open
> reader, opened with `/`. Case-insensitive, searching the rendered reader
> text. Highlights update and scroll live while typing; `Enter` confirms and
> keeps the highlight/current match; `n`/`N` cycle matches with wrap-around.
> All matches are highlighted, with the current match styled distinctly.
> Help row shows the query prompt while editing and `current/total · /query`
> once confirmed. On image-overlay notes, search temporarily switches the body
> to the highlighted text path and restores images when search clears.

## Summary

Reader search finds text in the note currently open in the reader without
leaving the reader or touching the file. Pressing `/` opens an inline query in
the reader help row. As the query is typed, every literal case-insensitive
match in the rendered text is highlighted and the reader scrolls to the match
closest to the reading position. `Enter` confirms the search; `n` and `N` step
through matches per occurrence, wrapping at the ends. `Esc` clears the search
before it closes the reader.

This is separate from vault search (`project-specs/search.md`), which runs from
the browser and searches the whole vault. Reader search only searches the
already-rendered text of the open note.

## Scope and source

- **Rendered reader text:** match against the text lines the reader displays
  (the same rendered `Text` used for scrolling and `scroll_to_line_containing`):
  headings, body, link labels, and the generated link footer. Raw markdown
  syntax is not searched separately; matches are against what is on screen.
- **Literal substring:** the query matches as a plain case-insensitive
  substring. No regex, fuzzy matching, whole-word mode, or diacritic folding.
  Comparison is per-character case-insensitive so match offsets always map back
  to valid byte ranges in the original rendered line.
- **Query text:** used verbatim, not trimmed. An empty query means no active
  search (no matches, no highlighting, no scrolling). Whitespace is a valid
  literal query.
- **Per occurrence:** matches are non-overlapping, left to right. Every
  non-overlapping occurrence on every rendered line is a match; multiple
  occurrences on one line are separate matches in document order.
- **No filesystem or index work:** the search operates only on the reader's
  in-memory rendered lines. It does not read the note again, consult the link
  index, or query the vault search snapshot.
- **No persistence:** the query is not saved to config, history, or across
  reader closes.

## Reader search state

The reader owns a small search state alongside its rendered text:

- The query string (while editing and after confirmation).
- Whether the query prompt is currently being edited.
- The ordered list of matches, each identified by rendered line index and byte
  range within that line's concatenated text.
- The index of the current match.

Match offsets are computed against the concatenated text of a line's spans.
Highlighting splits spans as needed, including matches that cross existing
span boundaries, and preserves each span's existing markdown style.

### Selection of the current match

- **Closest from current view:** the current match is the first match whose
  line is at or below the reader's current scroll line; if there is no match
  below, selection wraps to the first match in the note. A match on the current
  top line counts as at or below.
- **Live typing anchor:** each query edit recomputes matches and selects the
  closest match relative to the scroll position where the prompt was opened
  (the anchor), so refining a query does not drift to a different region of the
  note just because the previous partial query scrolled there.
- **Scrolling:** the reader scrolls the minimum amount needed to bring the
  current match's line into the viewport. If the line is above the viewport it
  becomes the top line; if below, it becomes the bottom visible line. The
  existing scroll clamp still applies.
- **Reload/resize:** reflow and note reload recompute matches for the new
  rendered lines. The current match is preserved by the same line text and
  occurrence when possible, otherwise reselected closest to the previous
  current line.

## Interactions

### In the reader

| Key | Action |
|---|---|
| `/` | Open the query prompt (clears any prior search state); while editing, `/` is typed as text |
| `Enter` | Confirm the query and leave editing; an empty query clears the search |
| `Esc` | While editing: cancel prompt and clear search. With an active confirmed search: clear search and stay in reader. Otherwise: existing reader behavior (back to browser) |
| `n` | With an active confirmed search: move to the next match, wrapping past the last to the first |
| `N` | With an active confirmed search: move to the previous match, wrapping before the first to the last |
| `Ctrl-C` | Quit Naskah |

While editing the query:

- Printable characters insert at the cursor (including `j`, `k`, `q`, `g`,
  `n`, `N`, `/`, and digits; Ctrl/Alt/Cmd chords never type).
- `Backspace`/`Delete` remove characters; `Left`/`Right`/`Home`/`End` move the
  cursor by character or to the line edges.
- Every query change immediately recomputes matches, updates highlighting, and
  scrolls to the closest match from the live anchor.
- Existing link-number entry, chooser, and create-confirmation flows take
  priority while they are open; `/` starts search only in normal reader state.
- `e` and other reader keys are typed as query characters while editing.

With a confirmed active search:

- `n`/`N` cycle occurrences with wrap-around and scroll the new current match
  into view.
- If there are no matches, `n`/`N` do nothing.
- Normal reader keys (`j`/`k`, paging, `g`/`G`, `e`, `h`/`l`, link numbers,
  `q`) keep working; `/` starts a new query prompt; `Esc` clears the search
  first instead of closing the reader.
- Link navigation and reader history back/forward open a different note and
  clear the search state. Closing the reader clears it.
- Saving/reloading the open note keeps the query and recomputes matches on the
  new rendered text; resizing reflows and recomputes the same way.
- `e` editing keeps the active search on return if the reader re-renders the
  same note; clearing search is still the next `Esc` when the reader regains
  focus.

### Help row and counter

- **Editing:** the reader help row is replaced by the query prompt, rendered
  like other prompt inputs: `/ ` followed by the query, a block cursor, and
  width-aware left truncation so the cursor stays visible. No match counter is
  shown while the query is empty.
- **Confirmed with matches:** the help row shows the position and query first,
  for example `2/7 · /term`, followed by concise key hints
  (`n/N next/prev · esc clear`), truncated to width.
- **Confirmed with no matches:** shows `0/0 · /query` and the same hints.
- The reader header keeps its existing path and scroll percentage; the search
  counter lives in the help row, not the header.
- Existing reader error/watcher-error help-row precedence stays: while
  editing, the prompt takes over; once confirmed, an active error still
  replaces the help row as today, and the search stays active.

## Highlighting and images

- **All matches highlighted:** every match in the rendered text is styled;
  non-current matches use the theme's existing `accent` foreground patched
  onto the span's existing style. The current match is visually distinct:
  accent foreground plus reversed/bold emphasis (no new theme tokens or config
  keys).
- Highlighting only affects the drawn view; the reader's stored `content`
  spans and the note source are unchanged. Spans are split per match range at
  draw time, preserving markdown styles for the non-matched and matched parts.
- **Image-overlay notes:** when the reader would normally draw through the
  image/math `MdcatWidget`, any active search (editing or confirmed) switches
  the body to the highlighted text paragraph path, hiding image overlays. When
  search clears, the normal image-aware draw path returns and images are shown
  again. Zellij image painting is skipped while this text-search view is
  active so images are not painted over the text. Scrolling and line counts
  stay on the text line count while search is active and refresh on the next
  image-aware draw after clearing.

## Non-goals

- No changes to vault-wide search, its ranking, or its snapshot/index.
- No regex, fuzzy, whole-word, case-sensitive toggle, or smart-case modes.
- No search history, saved queries, or persistent state.
- No search in the code viewer, browser, history view, or search view.
- No live highlighting of search terms in the browser.
- No new config keys, theme tokens, or dependencies.
- No edits or replacements of matches in the note.

## Acceptance criteria

- `/` in normal reader state opens an inline query prompt in the help row;
  typing updates match highlights and scrolls to the closest match live.
- Matching is case-insensitive literal substring over rendered reader text and
  counts each occurrence separately, including multiple matches per line.
- `Enter` confirms the search, keeps the highlight and current match, and
  shows `current/total · /query` plus `n/N` and `esc` hints in the help row.
- `n`/`N` cycle matches in document order with wrap-around, scrolling the new
  current match into view; they are no-ops when there are no matches.
- All matches are highlighted, the current match is styled distinctly, and
  existing markdown span styles are preserved across split spans.
- `Esc` cancels the prompt while editing; with a confirmed search, the first
  `Esc` clears the search and stays in the reader, and the next `Esc` returns
  to the browser.
- Closing the reader or navigating to another note clears search; reload and
  resize recompute matches on the new rendered text.
- On image/math notes, active search shows the highlighted text view without
  image overlays, and clearing search restores the image-aware view.
- Narrow and zero-size terminals render the prompt, counter, and highlighted
  lines without panics; existing reader error precedence and link flows are
  unchanged.
- Focused tests cover matching, per-occurrence ordering, closest-match
  selection and wrap-around, span splitting/highlighting, key routing and
  Esc/clear behavior, image-note switching, and help-row rendering; `reader`,
  `app`, `ui` docs and README reader keys are updated.

## Implementation map

- `src/reader.rs` (or a small `src/reader_search.rs` submodule re-exported
  from `reader`): search state, case-insensitive per-character match finder,
  match ranges per line, closest/current selection, next/previous with wrap,
  scroll-into-view, and recompute hooks called from `resize` and `reload`.
- `src/app/`: reader key routing in `handle_reader_key` for `/`, prompt
  editing, `Enter`, `Esc` precedence, `n`/`N`; clear search on reader close and
  note navigation; expose a help-row view model (prompt or confirmed counter +
  hints) for the UI.
- `src/ui/reader.rs`: apply highlight styles to the visible rendered lines
  when search is active, force the plain paragraph path instead of the image
  widget while search is active, and render the search prompt/confirmed help
  row with width-aware truncation.
- `src/main.rs` (event loop): skip Zellij image painting while the open
  reader's search view is active.
- Docs: add/update `docs/reader.md`, `docs/app.md`, `docs/ui.md`; update
  README reader keys; add a new module doc if a new top-level module is
  introduced.

## Deferred / later

- Search in the code viewer.
- Search history and recall of the previous query with an empty `Enter`/`n`.
- Whole-word, regex, smart-case, or case-sensitive modes.
- Replacing matches or jumping to matches across notes.
