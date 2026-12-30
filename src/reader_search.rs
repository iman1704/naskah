//! Shared in-file search: case-insensitive literal matching over rendered lines.
//!
//! The search owns the query, editing flag, ordered matches (rendered line
//! index plus byte range in the concatenated line text), the current match,
//! and the live-typing scroll anchor. Readers and code viewers wrap the shared
//! state, apply scrolling, and call `recompute` after reflow or reload;
//! highlighting is left to the UI.

use ratatui::text::{Line, Text};

/// One literal match in rendered text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchRange {
    /// Rendered line index.
    pub line: usize,
    /// Start byte offset in the concatenated line text.
    pub start: usize,
    /// End byte offset (exclusive) in the concatenated line text.
    pub end: usize,
}

/// A match range for one line, with whether it is the current match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighlightRange {
    pub start: usize,
    pub end: usize,
    pub current: bool,
}

/// Identity of the current match used to re-select it after a re-render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MatchIdentity {
    line_text: String,
    /// Zero-based occurrence of this match among matches on the same line.
    occurrence: usize,
}

/// Search state captured before the rendered content is replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SearchSnapshot {
    identity: Option<MatchIdentity>,
    previous_line: Option<usize>,
}

/// Shared search state over rendered lines.
///
/// Readers and code viewers wrap this state and own their scroll integration.
#[derive(Debug, Default)]
pub(crate) struct SearchState {
    query: String,
    editing: bool,
    matches: Vec<MatchRange>,
    current: Option<usize>,
    /// Scroll line captured when the query prompt opened.
    anchor: usize,
}

impl SearchState {
    pub(crate) fn query(&self) -> &str {
        &self.query
    }

    pub(crate) fn editing(&self) -> bool {
        self.editing
    }

    pub(crate) fn is_active(&self) -> bool {
        self.editing || !self.query.is_empty()
    }

    pub(crate) fn matches(&self) -> &[MatchRange] {
        &self.matches
    }

    pub(crate) fn current_index(&self) -> Option<usize> {
        self.current
    }

    pub(crate) fn current_match(&self) -> Option<MatchRange> {
        self.current
            .and_then(|index| self.matches.get(index).copied())
    }

    pub(crate) fn position(&self) -> usize {
        self.current.map_or(0, |index| index + 1)
    }

    pub(crate) fn total(&self) -> usize {
        self.matches.len()
    }

    pub(crate) fn highlights(&self, line: usize) -> Vec<HighlightRange> {
        let start = self.matches.partition_point(|range| range.line < line);
        let end = self.matches.partition_point(|range| range.line <= line);
        self.matches[start..end]
            .iter()
            .enumerate()
            .map(|(offset, range)| HighlightRange {
                start: range.start,
                end: range.end,
                current: self.current == Some(start + offset),
            })
            .collect()
    }

    pub(crate) fn begin(&mut self, anchor_line: usize) {
        self.clear();
        self.editing = true;
        self.anchor = anchor_line;
    }

    pub(crate) fn clear(&mut self) {
        self.query.clear();
        self.editing = false;
        self.matches.clear();
        self.current = None;
        self.anchor = 0;
    }

    pub(crate) fn update_query(&mut self, query: &str, lines: &[Line<'_>]) {
        self.query = query.to_owned();
        if query.is_empty() {
            self.matches.clear();
            self.current = None;
            return;
        }
        self.matches = find_matches_in_lines(lines, query);
        self.current = select_closest_from(&self.matches, self.anchor);
    }

    pub(crate) fn confirm(&mut self) {
        if self.query.is_empty() {
            self.clear();
        } else {
            self.editing = false;
        }
    }

    pub(crate) fn cancel(&mut self) {
        self.clear();
    }

    pub(crate) fn next(&mut self) -> bool {
        let Some(current) = next_index(&self.matches, self.current, true) else {
            return false;
        };
        self.current = Some(current);
        true
    }

    pub(crate) fn previous(&mut self) -> bool {
        let Some(current) = next_index(&self.matches, self.current, false) else {
            return false;
        };
        self.current = Some(current);
        true
    }

    pub(crate) fn snapshot(&self, lines: &[Line<'_>]) -> SearchSnapshot {
        let identity = self.current_identity(lines);
        SearchSnapshot {
            identity,
            previous_line: self.current_match().map(|range| range.line),
        }
    }

    pub(crate) fn recompute(&mut self, lines: &[Line<'_>], snapshot: SearchSnapshot) {
        if self.query.is_empty() {
            self.matches.clear();
            self.current = None;
            return;
        }
        self.matches = find_matches_in_lines(lines, &self.query);
        if self.matches.is_empty() {
            self.current = None;
            return;
        }
        if let Some(identity) = snapshot.identity.as_ref()
            && let Some(index) = find_identity(&self.matches, lines, identity)
        {
            self.current = Some(index);
            return;
        }
        let anchor = snapshot.previous_line.unwrap_or(self.anchor);
        self.current = select_closest_from(&self.matches, anchor);
    }

    fn current_identity(&self, lines: &[Line<'_>]) -> Option<MatchIdentity> {
        let index = self.current?;
        let range = self.matches.get(index)?;
        let line = lines.get(range.line)?;
        let occurrence = self.matches[..index]
            .iter()
            .filter(|candidate| candidate.line == range.line)
            .count();
        Some(MatchIdentity {
            line_text: line_string(line),
            occurrence,
        })
    }
}

/// Search state for the open reader.
#[derive(Debug, Default)]
pub struct ReaderSearch {
    state: SearchState,
}

impl ReaderSearch {
    /// Query text, verbatim (not trimmed).
    pub fn query(&self) -> &str {
        self.state.query()
    }

    /// Whether the query prompt is currently being edited.
    pub fn editing(&self) -> bool {
        self.state.editing()
    }

    /// Whether a search is editing or has a non-empty confirmed query.
    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }

    /// All matches in document order.
    pub fn matches(&self) -> &[MatchRange] {
        self.state.matches()
    }

    /// Zero-based index of the current match, if any.
    pub fn current_index(&self) -> Option<usize> {
        self.state.current_index()
    }

    /// Current match, if any.
    pub fn current_match(&self) -> Option<MatchRange> {
        self.state.current_match()
    }

    /// One-based position of the current match, or zero when there is none.
    pub fn position(&self) -> usize {
        self.state.position()
    }

    /// Total number of matches.
    pub fn total(&self) -> usize {
        self.state.total()
    }

    /// Highlight ranges on `line`, each marked if it is the current match.
    pub fn highlights(&self, line: usize) -> Vec<HighlightRange> {
        self.state.highlights(line)
    }

    /// Open the query prompt, clearing any prior search state.
    pub(crate) fn begin(&mut self, anchor_line: usize) {
        self.state.begin(anchor_line);
    }

    /// Reset all search state.
    pub(crate) fn clear(&mut self) {
        self.state.clear();
    }

    /// Replace the query and recompute matches, selecting closest to the anchor.
    pub(crate) fn update_query(&mut self, query: &str, content: &Text<'_>) {
        self.state.update_query(query, &content.lines);
    }

    /// Confirm the query; an empty query clears the search.
    pub(crate) fn confirm(&mut self) {
        self.state.confirm();
    }

    /// Cancel editing and clear the search.
    pub(crate) fn cancel(&mut self) {
        self.state.cancel();
    }

    /// Advance to the next match with wrap-around.
    pub(crate) fn next(&mut self) -> bool {
        self.state.next()
    }

    /// Move to the previous match with wrap-around.
    pub(crate) fn previous(&mut self) -> bool {
        self.state.previous()
    }

    /// Capture what is needed to re-select the current match before the
    /// rendered content is replaced.
    pub(crate) fn snapshot(&self, content: &Text<'_>) -> SearchSnapshot {
        self.state.snapshot(&content.lines)
    }

    /// Recompute matches for new content, preserving the current match when
    /// possible or reselecting closest to its previous line.
    pub(crate) fn recompute(&mut self, content: &Text<'_>, snapshot: SearchSnapshot) {
        self.state.recompute(&content.lines, snapshot);
    }
}

/// Find all non-overlapping literal matches in document order.
pub fn find_matches(content: &Text<'_>, query: &str) -> Vec<MatchRange> {
    find_matches_in_lines(&content.lines, query)
}

/// Find matches over any rendered line slice, including syntax-highlighted code.
pub(crate) fn find_matches_in_lines(lines: &[Line<'_>], query: &str) -> Vec<MatchRange> {
    let query_chars: Vec<char> = query.chars().collect();
    if query_chars.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    for (line_index, line) in lines.iter().enumerate() {
        let text = line_string(line);
        for (start, end) in find_in_line(&text, &query_chars) {
            matches.push(MatchRange {
                line: line_index,
                start,
                end,
            });
        }
    }
    matches
}

fn line_string(line: &Line<'_>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect()
}

fn find_in_line(line: &str, query: &[char]) -> Vec<(usize, usize)> {
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut found = Vec::new();
    let mut index = 0;
    while index + query.len() <= chars.len() {
        let matches = query
            .iter()
            .enumerate()
            .all(|(offset, &query_char)| char_eq_ignore_case(chars[index + offset].1, query_char));
        if matches {
            let end_index = index + query.len();
            let start = chars[index].0;
            let end = chars.get(end_index).map_or(line.len(), |(byte, _)| *byte);
            found.push((start, end));
            index = end_index;
        } else {
            index += 1;
        }
    }
    found
}

fn char_eq_ignore_case(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// First match whose line is at or after `anchor`, wrapping to the first.
fn select_closest_from(matches: &[MatchRange], anchor: usize) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    Some(
        matches
            .iter()
            .position(|range| range.line >= anchor)
            .unwrap_or(0),
    )
}

fn next_index(matches: &[MatchRange], current: Option<usize>, forward: bool) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let len = matches.len();
    Some(match (current, forward) {
        (Some(index), true) => (index + 1) % len,
        (Some(index), false) => (index + len - 1) % len,
        (None, _) => 0,
    })
}

fn find_identity(
    matches: &[MatchRange],
    lines: &[Line<'_>],
    identity: &MatchIdentity,
) -> Option<usize> {
    for (line_index, line) in lines.iter().enumerate() {
        if line_string(line) != identity.line_text {
            continue;
        }
        if let Some(index) = matches
            .iter()
            .enumerate()
            .filter(|(_, range)| range.line == line_index)
            .nth(identity.occurrence)
            .map(|(index, _)| index)
        {
            return Some(index);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::text::Span;

    fn text(lines: &[&str]) -> Text<'static> {
        Text::from(
            lines
                .iter()
                .map(|line| Line::from(Span::raw((*line).to_owned())))
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn matches_are_case_insensitive_and_per_occurrence() {
        let content = text(&["Banana bananA", "banana"]);
        let matches = find_matches(&content, "bAnAnA");

        assert_eq!(
            matches,
            vec![
                MatchRange {
                    line: 0,
                    start: 0,
                    end: 6
                },
                MatchRange {
                    line: 0,
                    start: 7,
                    end: 13
                },
                MatchRange {
                    line: 1,
                    start: 0,
                    end: 6
                },
            ]
        );
    }

    #[test]
    fn matches_multiple_occurrences_across_span_boundaries() {
        let content = Text::from(vec![Line::from(vec![
            Span::raw("ab"),
            Span::raw("aba"),
            Span::raw("ba"),
        ])]);

        let matches = find_matches(&content, "aba");

        assert_eq!(
            matches,
            vec![
                MatchRange {
                    line: 0,
                    start: 0,
                    end: 3
                },
                MatchRange {
                    line: 0,
                    start: 4,
                    end: 7
                },
            ]
        );
    }

    #[test]
    fn unicode_matches_return_valid_byte_ranges() {
        let content = text(&["İstanbul café CAFÉ"]);
        let matches = find_matches(&content, "café");

        assert_eq!(matches.len(), 2);
        for range in &matches {
            let line = "İstanbul café CAFÉ";
            assert!(line.is_char_boundary(range.start));
            assert!(line.is_char_boundary(range.end));
            assert_eq!(line[range.start..range.end].to_lowercase(), "café");
        }
    }

    #[test]
    fn empty_query_has_no_matches() {
        let content = text(&["anything"]);
        assert!(find_matches(&content, "").is_empty());
    }

    #[test]
    fn selection_prefers_at_or_after_anchor_and_wraps() {
        let matches = vec![
            MatchRange {
                line: 2,
                start: 0,
                end: 1,
            },
            MatchRange {
                line: 7,
                start: 0,
                end: 1,
            },
            MatchRange {
                line: 7,
                start: 4,
                end: 5,
            },
        ];

        assert_eq!(select_closest_from(&matches, 0), Some(0));
        assert_eq!(select_closest_from(&matches, 2), Some(0));
        assert_eq!(select_closest_from(&matches, 3), Some(1));
        assert_eq!(select_closest_from(&matches, 7), Some(1));
        assert_eq!(select_closest_from(&matches, 8), Some(0));
        assert_eq!(select_closest_from(&[], 0), None);
    }

    #[test]
    fn next_and_previous_wrap_and_noop_without_matches() {
        let content = text(&["foo foo foo"]);
        let mut search = ReaderSearch::default();
        search.begin(0);
        search.update_query("foo", &content);

        assert_eq!(search.position(), 1);
        assert!(search.next());
        assert_eq!(search.position(), 2);
        assert!(search.next());
        assert_eq!(search.position(), 3);
        assert!(search.next());
        assert_eq!(search.position(), 1);
        assert!(search.previous());
        assert_eq!(search.position(), 3);

        let mut empty = ReaderSearch::default();
        empty.begin(0);
        empty.update_query("missing", &content);
        assert!(!empty.next());
        assert!(!empty.previous());
        assert_eq!(empty.position(), 0);
        assert_eq!(empty.total(), 0);
    }

    #[test]
    fn highlights_mark_only_the_current_match() {
        let content = text(&["foo foo", "foo"]);
        let mut search = ReaderSearch::default();
        search.begin(0);
        search.update_query("foo", &content);
        search.next();

        assert_eq!(
            search.highlights(0),
            vec![
                HighlightRange {
                    start: 0,
                    end: 3,
                    current: false
                },
                HighlightRange {
                    start: 4,
                    end: 7,
                    current: true
                },
            ]
        );
        assert_eq!(
            search.highlights(1),
            vec![HighlightRange {
                start: 0,
                end: 3,
                current: false
            }]
        );
    }

    #[test]
    fn recompute_preserves_match_by_line_text_and_occurrence() {
        let old = text(&["alpha foo foo", "beta foo"]);
        let mut search = ReaderSearch::default();
        search.begin(0);
        search.update_query("foo", &old);
        search.next();
        let snapshot = search.snapshot(&old);

        let new = text(&["inserted", "alpha foo foo", "beta foo"]);
        search.recompute(&new, snapshot);

        assert_eq!(
            search.current_match(),
            Some(MatchRange {
                line: 1,
                start: 10,
                end: 13
            })
        );
    }

    #[test]
    fn recompute_falls_back_to_closest_from_previous_line() {
        let old = text(&["line zero", "line one foo"]);
        let mut search = ReaderSearch::default();
        search.begin(0);
        search.update_query("foo", &old);
        let snapshot = search.snapshot(&old);

        let new = text(&["foo first", "foo second"]);
        search.recompute(&new, snapshot);

        assert_eq!(
            search.current_match(),
            Some(MatchRange {
                line: 1,
                start: 0,
                end: 3
            })
        );
    }

    #[test]
    fn confirm_and_cancel_handle_empty_and_non_empty_queries() {
        let content = text(&["foo"]);
        let mut search = ReaderSearch::default();
        search.begin(0);
        search.update_query("foo", &content);
        search.confirm();

        assert!(!search.editing());
        assert!(search.is_active());
        assert_eq!(search.total(), 1);
        assert_eq!(search.current_match().map(|range| range.line), Some(0));

        search.begin(0);
        search.confirm();
        assert!(!search.is_active());
        assert_eq!(search.query(), "");

        search.begin(0);
        search.update_query("foo", &content);
        search.cancel();
        assert!(!search.is_active());
        assert!(search.matches().is_empty());
        assert!(search.current_match().is_none());
    }
}
