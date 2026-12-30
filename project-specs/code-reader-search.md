# Code viewer in-file search

Status: implemented

## Goal

Mirror the reader in-note search (`reader-search.md`) in the read-only code
viewer: `/` opens a live literal query prompt over the displayed code, matches
are highlighted with the existing theme, `Enter` confirms, `n`/`N` cycle
matches, and `Esc` clears before closing the viewer.

This is plain text search over one open file. It is not a semantic code
search, does not use LSP, and does not search other files.

## Scope

### Included

- `/` in the code viewer opens an inline query prompt on the help row.
- Live case-insensitive literal substring matching while typing.
- All matches highlighted; the current match styled distinctly.
- `Enter` confirms the search; `n`/`N` cycle matches with wrap-around.
- `Esc` cancels while editing, clears a confirmed search, then closes the
  viewer on the next press.
- Search survives same-file reloads (including `e` editor round-trips) and
  viewport resizes; it clears when the viewer closes or another file opens.
- Existing theme tokens only (`accent` plus text modifiers).

### Not included

- Regex, fuzzy matching, whole-word mode, smart-case, or case-sensitive mode.
- LSP, symbol lookup, go-to-definition, references, diagnostics, or rename.
- Vault-wide code-body search (vault search stays filename-only for code).
- Match replacement, persistence, config keys, new theme tokens, or new
  dependencies.
- Horizontal scrolling or line wrapping; the code viewer stays no-wrap.

## Matching semantics

- Search runs over the rendered code lines: the tab-expanded, syntax-highlighted
  lines held by `CodeViewer`. Matching is against the concatenated span text of
  each rendered line, so matches map directly to on-screen characters and valid
  byte ranges in the original rendered line.
- Query text is used verbatim, not trimmed. An empty query means no active
  search (no matches, no highlighting, no scrolling). Whitespace is a valid
  literal query.
- Comparison is per-character case-insensitive, like the reader search.
- Matches are non-overlapping, left to right, per occurrence in document order.
  Multiple matches on one line are separate matches.

## Search state and selection

The code viewer owns the same search state shape as the reader:

- Query string, editing flag, ordered matches (line index + byte range), current
  match index, and a live-typing scroll anchor captured when the prompt opens.

Behavior mirrors the reader search:

- While typing, the current match is the first match whose line is at or below
  the anchor scroll line, wrapping to the first match when none is at or below.
  Refining the query does not drift the anchor.
- Selecting a match scrolls the minimum amount to bring its line into view,
  clamped to `max_scroll()`.
- `Enter` confirms and keeps the current match and highlight; confirming an
  empty query clears the search.
- `n` cycles to the next match and `N` to the previous match, in document order
  with wrap-around; both are no-ops when there are no matches. `n`/`N` accept
  terminals that report `SHIFT` with uppercase `N` (reject Ctrl/Alt/Super).
- `Esc` while editing cancels the prompt and clears the search. With a confirmed
  search, `Esc` clears it and stays in the viewer; only with no active search
  does `Esc` close the viewer.
- Closing the viewer, opening another file, or navigating away clears the
  search and prompt state. Reloading the same file (`reload_if_changed`, `e`
  editor round-trip) recomputes matches and preserves the current match by line
  text plus within-line occurrence, falling back to the closest match from its
  previous line, without moving the viewport (scroll-into-view applies to live
  query updates and `n`/`N`). Resize does not reflow code lines, so matches stay
  valid.
- Normal viewer keys (`j`/`k`, paging, `g`/`G`, `e`, `q`, `h`) keep working
  while a confirmed search is active.

## Key routing

In `handle_code_key`:

- Ctrl-C still quits everywhere, including while editing.
- While editing, every key edits the query using the shared prompt editing
  helpers (printable characters insert, Backspace/Delete, arrows/Home/End, word
  and line shortcuts; Ctrl/Alt/Cmd chords never type). `/` is a normal typed
  character while editing. Each change updates the live search.
- `Enter` confirms; `Esc` cancels/clears while editing.
- `/` in normal viewer state starts a fresh prompt, clearing any prior search.
- `n`/`N` with a confirmed search cycle matches and clear a shown error like
  other non-quit viewer keys. With no confirmed search they remain ignored.
- A shown `error` clears on the next non-quit key as today.

## Highlighting and help row

- All matches patch the existing `theme.accent` foreground on top of the
  existing syntax styles; the current match uses `accent` plus `BOLD` and
  `REVERSED`, matching reader search.
- Spans are split at highlight byte ranges while preserving each original
  syntax span's style. Source lines are never mutated.
- Help row while editing: `/ ` + query with a block cursor, left-truncated with
  an ellipsis so the cursor stays visible.
- Help row once confirmed: `{position}/{total} · /{query}` (0/0 when no
  matches) plus `n/N next/prev · esc clear`, right-truncated to width.
- Precedence: editing prompt takes over; once confirmed, an active error still
  replaces the help row as today while the search stays active; otherwise the
  confirmed search row replaces the normal viewer keys.
- Header is unchanged.

## Implementation shape

- Keep the matching, selection, identity-preservation, and highlight-range
  logic shared with `reader_search` rather than copy-pasting the engine: make
  the core operate on rendered `Line` slices (or an equivalent small shared
  abstraction) and let both reader and code search own their thin state wrappers.
  Preserve the existing reader search public API and behavior.
- `src/code.rs` (`CodeViewer`) owns the code search state and the scroll-into-
  view integration, with hooks on `reload`/`reload_if_changed`; add
  `docs/code.md` updates.
- `src/app/` owns prompt input, key routing, Esc precedence, error clearing, and
  a help-row view model (`CodeSearchView`, mirroring `ReaderSearchView`); update
  `docs/app.md`.
- `src/ui/code.rs` renders highlighted visible lines and the search help row;
  update `docs/ui.md` and `README.md` code viewer keys.
- No Zellij/image interaction is involved.

## Acceptance criteria

- `/`, live typing, `Enter`, `n`/`N`, and staged `Esc` behave in the code viewer
  exactly as in the reader, including wrap-around and no-match behavior.
- Matching is case-insensitive, literal, non-overlapping, and correct for
  Unicode and matches spanning syntax-highlight spans.
- Current match selection starts from the scroll line at prompt open and scrolls
  minimally into view.
- Highlights use existing theme tokens and preserve syntax styles; current match
  is distinct.
- Search survives same-file reload/resize/editor round-trip, preserves the
  current match where possible, and clears on close/file change.
- Help row matches the reader search layout with existing error precedence.
- Focused unit/integration tests cover matching/state, key routing and Esc
  precedence, span splitting/highlighting, reload/resize preservation, and
  narrow-width help rendering.
