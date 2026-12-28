//! Full-screen vault search screen.

use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, SearchView};
use crate::search::{SearchResult, Snippet};
use crate::ui::layout;
use crate::ui::text;
use crate::ui::theme::Theme;

const BRAND: &str = "Naskah";
const TITLE: &str = "Search";
const MIN_SUMMARY_WIDTH: u16 = 40;
const PREFIX_WIDTH: usize = 4;
const COLUMN_GAP: usize = 2;
const MIN_SNIPPET_WIDTH: usize = 8;
const HINT: &str = "type to search titles, paths, filenames and text";

/// Minimum width showing result snippets (dropped first on narrow terminals).
pub const SNIPPET_MIN_WIDTH: u16 = 56;
/// Minimum width showing vault-relative result paths (dropped after snippets).
pub const PATH_MIN_WIDTH: u16 = 32;

/// Draw the full-screen search view over the terminal area.
pub fn draw(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    let Some(search) = app.search.as_ref() else {
        return;
    };
    if area.width == 0 || area.height == 0 {
        return;
    }

    let areas = layout::split_search(area);
    draw_header(frame, app, search, theme, areas.header);
    draw_query(frame, search, theme, areas.query);
    draw_body(frame, search, theme, areas.body);
    draw_rule(frame, theme, areas.rule);
    draw_help(frame, search, theme, areas.help);
}

fn draw_header(frame: &mut Frame, app: &App, search: &SearchView, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let summary = if search.is_hint() {
        None
    } else {
        let (position, total) = search.position();
        Some(format!("{position} of {total} results"))
    };
    let summary_width = summary
        .as_deref()
        .map(UnicodeWidthStr::width)
        .unwrap_or_default() as u16;
    let show_summary =
        summary.is_some() && area.width >= MIN_SUMMARY_WIDTH && summary_width < area.width;
    let left_width = if show_summary {
        area.width.saturating_sub(summary_width + 2)
    } else {
        area.width
    };

    let spans = header_left(left_width, &app.root, theme);
    frame.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect {
            width: left_width,
            ..area
        },
    );

    if show_summary && let Some(summary) = summary {
        let summary_area = Rect {
            x: area.right().saturating_sub(summary_width),
            width: summary_width,
            ..area
        };
        frame.render_widget(
            Paragraph::new(Span::styled(summary, theme.summary())).alignment(Alignment::Right),
            summary_area,
        );
    }
}

fn header_left(width: u16, root: &std::path::Path, theme: &Theme) -> Vec<Span<'static>> {
    let mut remaining = width as usize;
    if remaining == 0 {
        return Vec::new();
    }

    let brand = text::truncate_right(BRAND, remaining);
    remaining = remaining.saturating_sub(UnicodeWidthStr::width(brand.as_str()));
    let mut spans = vec![Span::styled(brand, theme.brand())];
    if remaining == 0 {
        return spans;
    }

    let gap = remaining.min(2);
    spans.push(Span::raw(" ".repeat(gap)));
    remaining -= gap;
    if remaining == 0 {
        return spans;
    }

    let title = text::truncate_right(TITLE, remaining);
    remaining = remaining.saturating_sub(UnicodeWidthStr::width(title.as_str()));
    spans.push(Span::styled(title, theme.breadcrumb()));
    if remaining <= 2 {
        return spans;
    }

    spans.push(Span::raw("  "));
    remaining -= 2;
    let path = text::truncate_left(&text::display_path(root), remaining);
    if !path.is_empty() {
        let (head, tail) = text::split_last_segment(&path);
        if !head.is_empty() {
            spans.push(Span::styled(head.to_owned(), theme.breadcrumb_dim()));
        }
        spans.push(Span::styled(tail.to_owned(), theme.breadcrumb()));
    }
    spans
}

fn draw_query(frame: &mut Frame, search: &SearchView, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let prefix = text::truncate_right("/ ", area.width as usize);
    let mut spans = vec![Span::styled(prefix, theme.brand())];
    let avail = (area.width as usize).saturating_sub(2);
    if avail == 0 {
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
        return;
    }

    if search.is_hint() {
        let hint = text::truncate_right(HINT, avail);
        spans.push(Span::styled(hint, theme.placeholder()));
    } else {
        spans.extend(query_value_spans(
            &search.query,
            search.query_cursor,
            avail,
            theme,
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn query_value_spans(
    query: &str,
    cursor: usize,
    avail: usize,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let before = &query[..cursor];
    let mut after = query[cursor..].chars();
    let at = after.next().unwrap_or(' ');
    let rest: String = after.collect();

    let before_width = UnicodeWidthStr::width(before);
    let at_width = UnicodeWidthStr::width(at.to_string().as_str());
    if before_width + at_width + UnicodeWidthStr::width(rest.as_str()) <= avail {
        return vec![
            Span::raw(before.to_owned()),
            Span::styled(at.to_string(), theme.prompt_cursor()),
            Span::raw(rest),
        ];
    }

    let visible = text::truncate_left(before, avail.saturating_sub(1));
    vec![
        Span::raw(visible),
        Span::styled(at.to_string(), theme.prompt_cursor()),
    ]
}

fn draw_body(frame: &mut Frame, search: &SearchView, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 || search.is_hint() {
        return;
    }
    if search.results.is_empty() {
        let message = if search.body_pending {
            "searching vault…".to_owned()
        } else {
            format!("no matches \"{}\"", search.query.trim())
        };
        draw_message(frame, &message, theme.empty(), area);
        return;
    }

    for (offset, result) in search
        .results
        .iter()
        .skip(search.scroll)
        .take(area.height as usize)
        .enumerate()
    {
        let index = search.scroll + offset;
        let row = Rect {
            x: area.x,
            y: area.y.saturating_add(offset as u16),
            width: area.width,
            height: 1,
        };
        draw_result_row(frame, index == search.cursor, result, theme, row);
    }
}

fn draw_message(frame: &mut Frame, message: &str, style: Style, area: Rect) {
    let message = text::truncate_right(message, area.width as usize);
    let row = Rect {
        x: area.x,
        y: area.y + area.height / 2,
        width: area.width,
        height: 1,
    };
    frame.render_widget(
        Paragraph::new(Span::styled(message, style)).alignment(Alignment::Center),
        row,
    );
}

fn draw_result_row(
    frame: &mut Frame,
    is_cursor: bool,
    result: &SearchResult,
    theme: &Theme,
    area: Rect,
) {
    let width = area.width as usize;
    let base = if is_cursor {
        theme.cursor_row()
    } else {
        Style::default()
    };
    if is_cursor && area.width > 1 {
        let tint = Rect {
            x: area.x.saturating_add(1),
            width: area.width.saturating_sub(1),
            ..area
        };
        frame.render_widget(Block::default().style(base), tint);
    }

    let rail_style = base.patch(theme.rail());
    let glyph_style = if is_cursor { base } else { theme.date() };
    let title_style = if is_cursor { base } else { theme.breadcrumb() };
    let path_style = if is_cursor { base } else { theme.date() };
    let snippet_style = if is_cursor { base } else { theme.help_text() };
    let match_style = base.patch(Style::default().fg(theme.accent));

    let mut spans = Vec::new();
    let mut used = 0usize;
    if result.is_code {
        // Code rows show the two-cell `</` glyph. Like the browser list, the
        // cursor row borrows one of the trailing offset cells for its rail so
        // titles stay in the same column.
        let cells: [(&str, Style); 4] = if is_cursor {
            [
                ("▌", rail_style),
                ("<", glyph_style),
                ("/", glyph_style),
                (" ", base),
            ]
        } else {
            [
                ("<", glyph_style),
                ("/", glyph_style),
                ("  ", base),
                ("", base),
            ]
        };
        for (text, style) in cells {
            if used >= width || text.is_empty() {
                continue;
            }
            let text = text::truncate_right(text, width - used);
            used += UnicodeWidthStr::width(text.as_str());
            spans.push(Span::styled(text, style));
        }
    } else {
        if used < width {
            spans.push(Span::styled(if is_cursor { "▌" } else { " " }, rail_style));
            used += 1;
        }
        if used < width {
            spans.push(Span::styled("≡", glyph_style));
            used += 1;
        }
        let gap = 2.min(width.saturating_sub(used));
        if gap > 0 {
            spans.push(Span::styled(" ".repeat(gap), base));
            used += gap;
        }
    }
    debug_assert_eq!(used.min(width), PREFIX_WIDTH.min(width));

    let remaining = width.saturating_sub(used);
    if remaining > 0 {
        push_columns(
            &mut spans,
            result,
            area.width,
            remaining,
            base,
            title_style,
            path_style,
            snippet_style,
            match_style,
        );
    }

    frame.render_widget(Line::from(spans), area);
}

#[allow(clippy::too_many_arguments)]
fn push_columns(
    spans: &mut Vec<Span<'static>>,
    result: &SearchResult,
    width: u16,
    remaining: usize,
    base: Style,
    title_style: Style,
    path_style: Style,
    snippet_style: Style,
    match_style: Style,
) {
    let show_path = width >= PATH_MIN_WIDTH;
    // Code files have no body snippet: they are matched by filename only.
    let show_snippet = width >= SNIPPET_MIN_WIDTH && !result.is_code;

    let path_full_width = UnicodeWidthStr::width(result.path.as_str());
    let path_budget = if show_path {
        let cap = if show_snippet {
            remaining / 3
        } else {
            remaining / 2
        };
        path_full_width.min(cap.max(1))
    } else {
        0
    };
    let reserved = if path_budget > 0 {
        COLUMN_GAP + path_budget
    } else {
        0
    } + if show_snippet {
        COLUMN_GAP + MIN_SNIPPET_WIDTH
    } else {
        0
    };
    let title_budget = remaining.saturating_sub(reserved).max(1).min(remaining);
    let title = text::truncate_right(&result.title, title_budget);
    let title_width = UnicodeWidthStr::width(title.as_str());
    spans.push(Span::styled(title, title_style));
    let mut left = remaining.saturating_sub(title_width);

    if show_path && path_budget > 0 && left > COLUMN_GAP {
        spans.push(Span::styled(" ".repeat(COLUMN_GAP), base));
        left -= COLUMN_GAP;
        let path_text = text::truncate_right(&result.path, path_budget.min(left));
        let path_width = UnicodeWidthStr::width(path_text.as_str());
        spans.push(Span::styled(path_text, path_style));
        left = left.saturating_sub(path_width);
    }

    if show_snippet && left > COLUMN_GAP {
        spans.push(Span::styled(" ".repeat(COLUMN_GAP), base));
        left -= COLUMN_GAP;
        if left > 0 {
            push_snippet_spans(spans, &result.snippet, snippet_style, match_style, left);
        }
    }
}

fn push_snippet_spans(
    spans: &mut Vec<Span<'static>>,
    snippet: &Snippet,
    style: Style,
    match_style: Style,
    max_width: usize,
) {
    if snippet.text.is_empty() || max_width == 0 {
        return;
    }
    let Some(range) = snippet
        .matched
        .as_ref()
        .filter(|range| {
            range.start < range.end
                && range.end <= snippet.text.len()
                && snippet.text.is_char_boundary(range.start)
                && snippet.text.is_char_boundary(range.end)
        })
        .cloned()
    else {
        spans.push(Span::styled(
            text::truncate_right(&snippet.text, max_width),
            style,
        ));
        return;
    };

    let (windowed, range) = text::window_around_match(&snippet.text, range, max_width);
    if range.start < range.end
        && range.end <= windowed.len()
        && windowed.is_char_boundary(range.start)
        && windowed.is_char_boundary(range.end)
    {
        let before = &windowed[..range.start];
        if !before.is_empty() {
            spans.push(Span::styled(before.to_owned(), style));
        }
        let matched = &windowed[range.clone()];
        if !matched.is_empty() {
            spans.push(Span::styled(matched.to_owned(), match_style));
        }
        let after = &windowed[range.end..];
        if !after.is_empty() {
            spans.push(Span::styled(after.to_owned(), style));
        }
    } else if !windowed.is_empty() {
        spans.push(Span::styled(windowed, style));
    }
}

fn draw_rule(frame: &mut Frame, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let rule = "─".repeat(area.width as usize);
    frame.render_widget(Paragraph::new(Span::styled(rule, theme.summary())), area);
}

fn draw_help(frame: &mut Frame, search: &SearchView, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let mut spans = vec![
        Span::styled("↑/↓", theme.help_key()),
        Span::styled(" move", theme.help_text()),
        Span::styled(" · ", theme.help_text()),
        Span::styled("PgDn/PgUp", theme.help_key()),
        Span::styled(" page", theme.help_text()),
        Span::styled(" · ", theme.help_text()),
        Span::styled("Enter", theme.help_key()),
        Span::styled(" open", theme.help_text()),
        Span::styled(" · ", theme.help_text()),
        Span::styled("Esc", theme.help_key()),
        Span::styled(" back", theme.help_text()),
    ];
    if search.body_pending {
        spans.push(Span::styled(" · indexing vault…", theme.help_text()));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}
