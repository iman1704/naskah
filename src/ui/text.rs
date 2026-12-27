//! Width-aware text truncation and path display.

use std::env;
use std::ops::Range;
use std::path::{Path, PathBuf};

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Show `path` relative to the home directory when it is inside it.
pub fn display_path(path: &Path) -> String {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty());

    match home
        .as_deref()
        .and_then(|home| path.strip_prefix(home).ok())
    {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Split a display path into its parent head (including the trailing `/`)
/// and its final segment. Returns an empty head when there is no `/`.
pub fn split_last_segment(display: &str) -> (&str, &str) {
    match display.rfind('/') {
        Some(index) => display.split_at(index + 1),
        None => ("", display),
    }
}

/// Truncate `text` to `max_width` cells, ending with `…` when shortened.
pub fn truncate_right(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if text.width() <= max_width {
        return text.to_owned();
    }
    if max_width == 1 {
        return "…".to_owned();
    }

    let mut shortened = String::new();
    let mut width = 0;
    for grapheme in text.graphemes(true) {
        let grapheme_width = grapheme.width();
        if width + grapheme_width > max_width - 1 {
            break;
        }
        shortened.push_str(grapheme);
        width += grapheme_width;
    }
    shortened.push('…');
    shortened
}

/// Truncate `text` to `max_width` cells from the left, starting with `…`.
pub fn truncate_left(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if text.width() <= max_width {
        return text.to_owned();
    }
    if max_width == 1 {
        return "…".to_owned();
    }

    let mut tail = Vec::new();
    let mut width = 0;
    for grapheme in text.graphemes(true).rev() {
        let grapheme_width = grapheme.width();
        if width + grapheme_width > max_width - 1 {
            break;
        }
        tail.push(grapheme);
        width += grapheme_width;
    }

    let mut shortened = String::from("…");
    for grapheme in tail.into_iter().rev() {
        shortened.push_str(grapheme);
    }
    shortened
}

/// Window `text` to `max_width` cells, keeping `matched` visible when clipped.
///
/// Returns the windowed string with `…` on clipped sides and the matched byte
/// range adjusted to the returned string. `matched` must be a byte range on
/// character boundaries inside `text`.
pub fn window_around_match(
    text: &str,
    matched: Range<usize>,
    max_width: usize,
) -> (String, Range<usize>) {
    if max_width == 0 {
        return (String::new(), 0..0);
    }
    if text.width() <= max_width {
        return (text.to_owned(), matched);
    }
    if matched.start >= matched.end || matched.end > text.len() {
        return (truncate_right(text, max_width), 0..0);
    }

    let graphemes: Vec<(&str, usize, usize, usize)> = text
        .grapheme_indices(true)
        .map(|(start, grapheme)| (grapheme, start, start + grapheme.len(), grapheme.width()))
        .collect();
    if graphemes.is_empty() {
        return (String::new(), 0..0);
    }

    let match_first = graphemes
        .iter()
        .position(|(_, _, end, _)| *end > matched.start)
        .unwrap_or(graphemes.len() - 1);
    let match_last = graphemes
        .iter()
        .rposition(|(_, start, _, _)| *start < matched.end)
        .map(|index| index + 1)
        .unwrap_or(match_first + 1)
        .max(match_first + 1)
        .min(graphemes.len());
    let match_width: usize = graphemes[match_first..match_last]
        .iter()
        .map(|grapheme| grapheme.3)
        .sum();

    // The match itself is wider than the row: show from the match start,
    // prefixed with an ellipsis when the start was cut.
    if match_width >= max_width {
        let lead = match_first > 0;
        let lead_width = usize::from(lead);
        if max_width <= lead_width {
            return (
                if lead {
                    "…".to_owned()
                } else {
                    graphemes[0].0.to_owned()
                },
                0..0,
            );
        }
        let budget = max_width - lead_width;
        let (end, _) = fit_graphemes(&graphemes, match_first, budget);
        return build_window(text, &graphemes, match_first, end, lead, false, &matched);
    }

    let extra = max_width.saturating_sub(match_width);
    let mut before_budget = extra.saturating_sub(2) / 2;
    let mut start = match_first;
    while start > 0 && graphemes[start - 1].3 <= before_budget {
        start -= 1;
        before_budget -= graphemes[start].3;
    }

    loop {
        let lead = start > 0;
        let lead_width = usize::from(lead);
        if lead_width >= max_width {
            if start < match_first {
                start += 1;
                continue;
            }
            return build_window(text, &graphemes, start, start, lead, false, &matched);
        }
        let budget = max_width - lead_width;
        let (end_full, _) = fit_graphemes(&graphemes, start, budget);
        let (end, trail) = if end_full >= graphemes.len() {
            (end_full, false)
        } else {
            let (end_reserved, _) = fit_graphemes(&graphemes, start, budget.saturating_sub(1));
            if end_reserved >= match_last {
                (end_reserved, true)
            } else if end_full >= match_last {
                (end_full, false)
            } else if start < match_first {
                start += 1;
                continue;
            } else {
                // The full match cannot fit with a leading ellipsis; clip it
                // while keeping its first part visible.
                let (end_clipped, _) = fit_graphemes(&graphemes, match_first, budget);
                return build_window(
                    text,
                    &graphemes,
                    match_first,
                    end_clipped,
                    lead,
                    false,
                    &matched,
                );
            }
        };
        return build_window(text, &graphemes, start, end, lead, trail, &matched);
    }
}

fn fit_graphemes(
    graphemes: &[(&str, usize, usize, usize)],
    start: usize,
    limit: usize,
) -> (usize, usize) {
    let mut end = start;
    let mut width = 0usize;
    while end < graphemes.len() && width + graphemes[end].3 <= limit {
        width += graphemes[end].3;
        end += 1;
    }
    (end, width)
}

fn build_window(
    text: &str,
    graphemes: &[(&str, usize, usize, usize)],
    start: usize,
    end: usize,
    lead: bool,
    trail: bool,
    matched: &Range<usize>,
) -> (String, Range<usize>) {
    let content_start = graphemes
        .get(start)
        .map(|grapheme| grapheme.1)
        .unwrap_or(text.len());
    let content_end = if end > start {
        graphemes[end - 1].2
    } else {
        content_start
    };
    let lead_text = if lead { "…" } else { "" };
    let content = if content_end > content_start {
        &text[content_start..content_end]
    } else {
        ""
    };
    let trail_text = if trail { "…" } else { "" };
    let output = format!("{lead_text}{content}{trail_text}");

    let lead_bytes = lead_text.len();
    let start_byte = matched.start.clamp(content_start, content_end) - content_start;
    let end_byte = matched.end.clamp(content_start, content_end) - content_start;
    let range = (lead_bytes + start_byte)..(lead_bytes + end_byte);
    (output, range)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_is_unchanged() {
        assert_eq!(truncate_right("hello", 8), "hello");
        assert_eq!(truncate_left("hello", 8), "hello");
    }

    #[test]
    fn truncates_from_the_right() {
        assert_eq!(truncate_right("hello", 4), "hel…");
        assert_eq!(truncate_right("hello", 1), "…");
        assert_eq!(truncate_right("hello", 0), "");
    }

    #[test]
    fn truncates_from_the_left() {
        assert_eq!(truncate_left("abcdef", 4), "…def");
        assert_eq!(truncate_left("abcdef", 1), "…");
        assert_eq!(truncate_left("abcdef", 0), "");
    }

    #[test]
    fn respects_wide_graphemes() {
        assert_eq!(truncate_right("日本語", 4), "日…");
        assert_eq!(truncate_left("日本語", 4), "…語");
    }

    #[test]
    fn windows_around_a_match_with_leading_ellipsis() {
        let text = "the old witchcraft trial and more words";
        let matched =
            text.find("witchcraft").expect("match")..text.find("witchcraft").expect("match") + 10;
        let (windowed, range) = window_around_match(text, matched, 24);
        assert!(windowed.starts_with('…'));
        assert!(windowed.width() <= 24);
        assert_eq!(&windowed[range], "witchcraft");

        let (windowed, range) = window_around_match(text, 0..3, 10);
        assert!(windowed.ends_with('…'));
        assert_eq!(&windowed[range], "the");
    }

    #[test]
    fn windows_keep_a_match_visible_even_when_tight() {
        let text = "abcdefghij target klmnopqrst";
        let start = text.find("target").expect("match");
        let (windowed, range) = window_around_match(text, start..start + 6, 10);
        assert_eq!(&windowed[range], "target");
        assert!(windowed.width() <= 10);
        let (windowed, range) = window_around_match(text, start..start + 6, 3);
        assert!(windowed.width() <= 3);
        assert!(windowed.starts_with('…'));
        assert!(range.end <= windowed.len());
    }

    #[test]
    fn splits_off_the_final_path_segment() {
        assert_eq!(
            split_last_segment("~/Documents/naskah-rust/note.md"),
            ("~/Documents/naskah-rust/", "note.md")
        );
        assert_eq!(split_last_segment("note.md"), ("", "note.md"));
    }
}
