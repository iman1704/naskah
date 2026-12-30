# `reader_search`

Source: `src/reader_search.rs`

## Purpose

Provides the in-note reader search engine and state: case-insensitive literal substring matching over the rendered reader text lines, current-match selection, and highlight ranges for the UI.

## What it handles

- Finds every non-overlapping literal match in the concatenated text of each rendered line (span boundaries are ignored), in document order per occurrence. Multiple matches on one line are separate matches.
- Matching compares characters case-insensitively one character at a time, so byte ranges always map back to valid ranges in the original line, including Unicode text.
- The query is used verbatim (not trimmed). An empty query produces no matches.
- Owns search state: query, editing flag, ordered `MatchRange` list (line index and byte range), current match index, and the live-typing scroll anchor captured in `Reader::start_search`.
- Live query updates select the first match whose line is at or after the anchor line, wrapping to the first match when none is at or after it.
- `next`/`previous` cycle matches with wrap-around and are no-ops when there are no matches.
- Computes per-line `HighlightRange`s marked `current` for the current match.
- Recomputes matches after reflow or reload, preserving the current match by the same line text and occurrence within that line when possible, otherwise selecting closest to its previous line.

## What it does not handle

- Scrolling the reader, changing the rendered content, or applying highlight styles. `src/reader.rs` owns scroll-into-view; `src/ui/reader.rs` draws highlights.
- Key routing, prompt editing, or help-row rendering. Those live in `src/app` and `src/ui`.
- Raw markdown syntax, regex, fuzzy matching, whole-word mode, or diacritic folding.

## Dependencies

- `ratatui` — `Text`/`Line` access for rendered lines.

## Public API

```rust
pub struct MatchRange { pub line: usize, pub start: usize, pub end: usize }

pub struct HighlightRange { pub start: usize, pub end: usize, pub current: bool }

pub struct ReaderSearch { /* private */ }

impl ReaderSearch {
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

pub fn find_matches(content: &Text<'_>, query: &str) -> Vec<MatchRange>;
```

- `position` is one-based and returns `0` when there is no current match.
- State-changing methods (`begin`, `update_query`, `confirm`, `cancel`, `next`, `previous`, `recompute`) are crate-visible and driven through `Reader` so scrolling stays consistent.
- `Reader` exposes the same search surface (`start_search`, `update_search_query`, `confirm_search`, `cancel_search`, `clear_search`, `search()`, `search_query`, `search_matches`, `search_current_position`, `search_total`, `search_highlights`, `is_search_active`, `is_search_editing`, `next_match`, `previous_match`).

## Example

```rust
// Given an open `reader: &naskah::reader::Reader`:
let matches = naskah::reader_search::find_matches(reader.content(), "term");
for m in &matches {
    let highlights = reader.search_highlights(m.line);
    // split span text at highlight.start..highlight.end and style it
}
```
