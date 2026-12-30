//! Reader screen: a centered markdown column with a header and help row.

use std::path::Path;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::{ReaderLinkView, ReaderSearchView};
use crate::reader::{self, Reader};
use crate::reader_search::HighlightRange;
use crate::ui::text;
use crate::ui::theme::Theme;

const BRAND: &str = "Naskah";
const PERCENT_GAP: u16 = 2;

/// Content column rectangle for a fullscreen area: the centered reading
/// column below the header. Single source of truth for drawing and painting.
pub fn content_rect(area: Rect) -> Rect {
    let width = area.width.min(reader::MAX_WIDTH);
    let x = area.x + (area.width - width) / 2;
    Rect {
        x,
        y: area.y + 1,
        width,
        height: area.height.saturating_sub(reader::CHROME_ROWS),
    }
}

/// Draw the reader over the whole terminal area.
///
/// `error` is the browser `error` or `watcher_error` to show in the help row
/// while the reader is open; the browser message row is hidden behind the
/// reader, so without this watch and editor failures would be invisible.
pub fn draw(
    frame: &mut Frame,
    reader: &mut Reader,
    theme: &Theme,
    error: Option<&str>,
    link_view: &ReaderLinkView,
    search: Option<&ReaderSearchView>,
    area: Rect,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let [header, _, help] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);

    let column = content_rect(area);

    draw_header(
        frame,
        reader,
        theme,
        Rect {
            x: column.x,
            width: column.width,
            ..header
        },
    );
    draw_content(frame, reader, theme, column);
    draw_help(
        frame,
        error,
        link_view,
        search,
        theme,
        Rect {
            x: column.x,
            width: column.width,
            ..help
        },
    );
    if let Some(chooser) = &link_view.chooser {
        draw_chooser(frame, chooser, theme, area);
    }
}

/// Draw the shared reader chrome header: the brand, a home-shortened
/// left-truncated path, and the right-aligned scroll percentage.
pub(crate) fn draw_header_bar(
    frame: &mut Frame,
    file_path: &Path,
    scroll_percent: u16,
    theme: &Theme,
    area: Rect,
) {
    draw_header_bar_with_detail(frame, file_path, scroll_percent, None, theme, area);
}

/// Draw the shared header with an optional right-hand detail (`detail · percent`),
/// falling back to the percentage alone or hiding it when space is tight.
pub(crate) fn draw_header_bar_with_detail(
    frame: &mut Frame,
    file_path: &Path,
    scroll_percent: u16,
    right_detail: Option<&str>,
    theme: &Theme,
    area: Rect,
) {
    if area.width == 0 {
        return;
    }

    let percent = format!("{scroll_percent}%");
    let right = match right_detail.filter(|detail| !detail.is_empty()) {
        Some(detail) => {
            let detailed = format!("{detail} · {percent}");
            let detailed_width = UnicodeWidthStr::width(detailed.as_str()) as u16;
            if area.width > detailed_width + PERCENT_GAP {
                detailed
            } else {
                percent.clone()
            }
        }
        None => percent,
    };
    let right_width = UnicodeWidthStr::width(right.as_str()) as u16;
    let show_right = area.width > right_width + PERCENT_GAP;
    let left_width = if show_right {
        area.width.saturating_sub(right_width + PERCENT_GAP)
    } else {
        area.width
    };

    let brand_width = UnicodeWidthStr::width(BRAND) as u16;
    let gap = if left_width > brand_width + 2 { 2 } else { 0 };
    let path_width = left_width.saturating_sub(brand_width + gap) as usize;
    let path = text::truncate_left(&text::display_path(file_path), path_width);

    let mut spans = vec![Span::styled(BRAND, theme.brand())];
    if !path.is_empty() {
        spans.push(Span::raw("  "));
        let (head, tail) = text::split_last_segment(&path);
        if !head.is_empty() {
            spans.push(Span::styled(head.to_owned(), theme.breadcrumb_dim()));
        }
        spans.push(Span::styled(tail.to_owned(), theme.breadcrumb()));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect {
            width: left_width,
            ..area
        },
    );

    if show_right {
        let right_area = Rect {
            x: area.right().saturating_sub(right_width),
            width: right_width,
            ..area
        };
        frame.render_widget(
            Paragraph::new(Span::styled(right, theme.summary())).alignment(Alignment::Right),
            right_area,
        );
    }
}

fn draw_header(frame: &mut Frame, reader: &Reader, theme: &Theme, area: Rect) {
    draw_header_bar(frame, reader.path(), reader.percent(), theme, area);
}

fn draw_content(frame: &mut Frame, reader: &mut Reader, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    if reader.is_search_active() {
        let visible = visible_search_content(reader, theme, area.height);
        frame.render_widget(Paragraph::new(visible), area);
        return;
    }

    if reader.has_images() {
        reader.draw(frame, area);
        return;
    }

    let visible = visible_content(reader.content(), reader.scroll(), area.height);
    frame.render_widget(Paragraph::new(visible), area);
}

/// Clone only the lines that fit the viewport, keeping the text-level style
/// and alignment so rendering matches the full text at the same scroll offset.
fn visible_content(content: &Text<'static>, scroll: usize, height: u16) -> Text<'static> {
    Text {
        alignment: content.alignment,
        style: content.style,
        lines: content
            .lines
            .iter()
            .skip(scroll)
            .take(usize::from(height))
            .cloned()
            .collect(),
    }
}

/// Visible lines with search highlight ranges split across spans. The reader's
/// stored content is never mutated; only this viewport copy is restyled.
fn visible_search_content(reader: &Reader, theme: &Theme, height: u16) -> Text<'static> {
    let content = reader.content();
    let scroll = reader.scroll();
    let lines = content
        .lines
        .iter()
        .enumerate()
        .skip(scroll)
        .take(usize::from(height))
        .map(|(index, line)| highlight_line(line, &reader.search_highlights(index), theme))
        .collect();
    Text {
        alignment: content.alignment,
        style: content.style,
        lines,
    }
}

/// Split a rendered line's spans at search match boundaries and patch highlight
/// styles onto the split pieces while preserving each span's markdown style.
pub(super) fn highlight_line(
    line: &Line<'static>,
    highlights: &[HighlightRange],
    theme: &Theme,
) -> Line<'static> {
    if highlights.is_empty() {
        return line.clone();
    }

    let mut spans = Vec::new();
    let mut offset = 0usize;
    for span in &line.spans {
        let content = span.content.as_ref();
        let span_start = offset;
        let span_end = span_start + content.len();
        offset = span_end;
        if content.is_empty() {
            continue;
        }

        let mut cuts = vec![0usize, content.len()];
        for range in highlights {
            let start = range.start.max(span_start);
            let end = range.end.min(span_end);
            if start >= end {
                continue;
            }
            cuts.push(start - span_start);
            cuts.push(end - span_start);
        }
        cuts.sort_unstable();
        cuts.dedup();

        let local_cuts: Vec<usize> = cuts
            .into_iter()
            .filter(|cut| *cut <= content.len() && content.is_char_boundary(*cut))
            .collect();

        for pair in local_cuts.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            if start >= end {
                continue;
            }
            let global_start = span_start + start;
            let global_end = span_start + end;
            let active = highlights
                .iter()
                .filter(|range| range.start <= global_start && global_end <= range.end)
                .max_by_key(|range| range.current);
            let style = match active {
                Some(range) => span
                    .style
                    .patch(match_highlight_style(theme, range.current)),
                None => span.style,
            };
            spans.push(Span::styled(content[start..end].to_owned(), style));
        }
    }

    Line {
        spans,
        alignment: line.alignment,
        style: line.style,
    }
}

fn match_highlight_style(theme: &Theme, current: bool) -> Style {
    let style = Style::default().fg(theme.accent);
    if current {
        style.add_modifier(Modifier::BOLD | Modifier::REVERSED)
    } else {
        style
    }
}

fn draw_help(
    frame: &mut Frame,
    error: Option<&str>,
    link_view: &ReaderLinkView,
    search: Option<&ReaderSearchView>,
    theme: &Theme,
    area: Rect,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    if let Some(ReaderSearchView::Editing { query, cursor }) = search {
        draw_search_prompt(frame, query, *cursor, theme, area);
        return;
    }

    if let Some(help) = &link_view.help {
        let help = text::truncate_right(help, area.width as usize);
        frame.render_widget(Paragraph::new(Span::styled(help, theme.help_text())), area);
        return;
    }

    if let Some(error) = error {
        let message = text::truncate_right(&format!("! {error}"), area.width as usize);
        frame.render_widget(Paragraph::new(Span::styled(message, theme.error())), area);
        return;
    }

    if let Some(ReaderSearchView::Confirmed {
        query,
        position,
        total,
    }) = search
    {
        draw_search_confirmed(frame, query, *position, *total, theme, area);
        return;
    }

    let line = Line::from(vec![
        Span::styled("j/k", theme.help_key()),
        Span::styled(" scroll", theme.help_text()),
        Span::styled("  PgUp/PgDn", theme.help_key()),
        Span::styled(" page", theme.help_text()),
        Span::styled("  g/G", theme.help_key()),
        Span::styled(" top/bottom", theme.help_text()),
        Span::styled("  e", theme.help_key()),
        Span::styled(" edit", theme.help_text()),
        Span::styled("  h/l", theme.help_key()),
        Span::styled(" prev/next", theme.help_text()),
        Span::styled("  q/esc", theme.help_key()),
        Span::styled(" browser", theme.help_text()),
        Span::styled("  1-9", theme.help_key()),
        Span::styled(" link", theme.help_text()),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

/// Render the inline reader search query prompt with a block cursor, keeping
/// the cursor visible by truncating the query from the left.
pub(super) fn draw_search_prompt(
    frame: &mut Frame,
    query: &str,
    cursor: usize,
    theme: &Theme,
    area: Rect,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let prefix = text::truncate_right("/ ", area.width as usize);
    let mut spans = vec![Span::styled(prefix, theme.brand())];
    let avail = (area.width as usize).saturating_sub(2);
    if avail > 0 {
        spans.extend(search_value_spans(query, cursor, avail, theme));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn search_value_spans(
    query: &str,
    cursor: usize,
    avail: usize,
    theme: &Theme,
) -> Vec<Span<'static>> {
    if avail == 0 {
        return Vec::new();
    }
    let mut cursor = cursor.min(query.len());
    while cursor > 0 && !query.is_char_boundary(cursor) {
        cursor -= 1;
    }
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

/// Render the confirmed search counter and query followed by concise hints,
/// truncated from the right to the available width.
pub(super) fn draw_search_confirmed(
    frame: &mut Frame,
    query: &str,
    position: usize,
    total: usize,
    theme: &Theme,
    area: Rect,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let spans = vec![
        Span::styled(format!("{position}/{total}"), theme.help_key()),
        Span::styled(" · ", theme.help_text()),
        Span::styled(format!("/{query}"), theme.help_text()),
        Span::styled("  ", theme.help_text()),
        Span::styled("n/N", theme.help_key()),
        Span::styled(" next/prev", theme.help_text()),
        Span::styled(" · ", theme.help_text()),
        Span::styled("esc", theme.help_key()),
        Span::styled(" clear", theme.help_text()),
    ];
    let spans = truncate_spans(spans, area.width as usize);
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Clip styled spans to `max_width` cells, ending the last kept span with `…`.
fn truncate_spans(spans: Vec<Span<'static>>, max_width: usize) -> Vec<Span<'static>> {
    if max_width == 0 {
        return Vec::new();
    }
    let mut kept = Vec::new();
    let mut used = 0;
    for span in spans {
        let width = UnicodeWidthStr::width(span.content.as_ref());
        if used + width <= max_width {
            used += width;
            kept.push(span);
        } else {
            let clipped = text::truncate_right(span.content.as_ref(), max_width - used);
            if !clipped.is_empty() {
                kept.push(Span::styled(clipped, span.style));
            }
            break;
        }
    }
    kept
}

fn draw_chooser(
    frame: &mut Frame,
    chooser: &crate::app::LinkChooserView,
    theme: &Theme,
    area: Rect,
) {
    if area.width < 12 || area.height < 5 {
        return;
    }
    let width = area.width.saturating_sub(4).min(72);
    let height = u16::try_from(chooser.choices.len())
        .unwrap_or(u16::MAX)
        .saturating_add(3)
        .min(area.height.saturating_sub(2))
        .max(4);
    let popup = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.help_border())
        .title(Line::from(Span::styled(
            format!(" {} ", chooser.title),
            theme.help_title(),
        )));
    let lines: Vec<Line<'static>> = chooser
        .choices
        .iter()
        .take(height.saturating_sub(2) as usize)
        .map(|choice| {
            Span::styled(
                text::truncate_right(choice, width.saturating_sub(2) as usize),
                theme.help_text(),
            )
        })
        .map(Line::from)
        .collect();

    frame.render_widget(Clear, popup);
    frame.buffer_mut().set_style(popup, theme.base());
    frame.render_widget(Paragraph::new(lines).block(block), popup);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::{Color, Modifier, Style};

    #[test]
    fn visible_content_slices_lines_and_keeps_text_style_and_alignment() {
        let style = Style::default().fg(Color::Red).add_modifier(Modifier::BOLD);
        let content = Text {
            alignment: Some(Alignment::Center),
            style,
            lines: (0..5).map(|n| Line::from(format!("line {n}"))).collect(),
        };

        let visible = visible_content(&content, 1, 2);

        assert_eq!(visible.alignment, Some(Alignment::Center));
        assert_eq!(visible.style, style);
        assert_eq!(visible.lines, content.lines[1..3]);
    }

    #[test]
    fn visible_content_clamps_past_the_end_and_handles_empty_text() {
        let content = Text::from(vec![Line::from("only line")]);

        assert_eq!(visible_content(&content, 0, 3).lines.len(), 1);
        assert!(visible_content(&content, 5, 3).lines.is_empty());
        assert!(visible_content(&Text::default(), 0, 3).lines.is_empty());
    }

    fn highlight(start: usize, end: usize, current: bool) -> HighlightRange {
        HighlightRange {
            start,
            end,
            current,
        }
    }

    fn style_of(spans: &[Span<'static>], text: &str) -> Style {
        spans
            .iter()
            .find(|span| span.content.as_ref() == text)
            .map(|span| span.style)
            .unwrap_or_else(|| panic!("missing span {text:?} in {spans:?}"))
    }

    #[test]
    fn highlight_line_splits_spans_across_boundaries_and_preserves_styles() {
        let theme = Theme::default();
        let red = Style::default().fg(Color::Red);
        let blue = Style::default()
            .fg(Color::Blue)
            .add_modifier(Modifier::ITALIC);
        let line = Line::from(vec![
            Span::styled("hello ", red),
            Span::styled("world", blue),
        ]);
        let ranges = [highlight(3, 8, false), highlight(8, 11, true)];

        let highlighted = highlight_line(&line, &ranges, &theme);

        let text: String = highlighted
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text, "hello world");
        assert_eq!(highlighted.spans.len(), 4);

        let untouched = style_of(&highlighted.spans, "hel");
        assert_eq!(untouched, red);

        let non_current = style_of(&highlighted.spans, "lo ");
        assert_eq!(non_current.fg, Some(theme.accent));
        assert!(!non_current.add_modifier.contains(Modifier::REVERSED));

        let non_current_second = style_of(&highlighted.spans, "wo");
        assert_eq!(non_current_second.fg, Some(theme.accent));
        assert!(non_current_second.add_modifier.contains(Modifier::ITALIC));
        assert!(!non_current_second.add_modifier.contains(Modifier::BOLD));

        let current = style_of(&highlighted.spans, "rld");
        assert_eq!(current.fg, Some(theme.accent));
        assert!(current.add_modifier.contains(Modifier::ITALIC));
        assert!(current.add_modifier.contains(Modifier::BOLD));
        assert!(current.add_modifier.contains(Modifier::REVERSED));

        // The source line is untouched.
        assert_eq!(line.spans[0].style, red);
        assert_eq!(line.spans[1].style, blue);
    }

    #[test]
    fn highlight_line_handles_utf8_empty_spans_and_invalid_ranges() {
        let theme = Theme::default();
        let line = Line::from(vec![
            Span::raw(""),
            Span::raw("aé日"),
            Span::styled("", Style::default().fg(Color::Red)),
        ]);
        let ranges = [highlight(1, 6, false)];

        let highlighted = highlight_line(&line, &ranges, &theme);

        let text: String = highlighted
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text, "aé日");
        assert_eq!(style_of(&highlighted.spans, "é日").fg, Some(theme.accent));

        // Out-of-bounds and mid-character ranges do not panic or drop text.
        let ranges = [highlight(0, 99, false), highlight(1, 2, true)];
        let highlighted = highlight_line(&line, &ranges, &theme);
        let text: String = highlighted
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text, "aé日");
    }

    #[test]
    fn search_help_rendering_handles_zero_and_narrow_widths() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let theme = Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(8, 1)).expect("terminal");
        terminal
            .draw(|frame| {
                let area = frame.area();
                draw_help(
                    frame,
                    Some("failure"),
                    &ReaderLinkView::default(),
                    Some(&ReaderSearchView::Editing {
                        query: "long query".to_owned(),
                        cursor: 10,
                    }),
                    &theme,
                    Rect::new(0, 0, 0, 0),
                );
                draw_help(
                    frame,
                    None,
                    &ReaderLinkView::default(),
                    Some(&ReaderSearchView::Confirmed {
                        query: "long query".to_owned(),
                        position: 1,
                        total: 2,
                    }),
                    &theme,
                    Rect::new(0, 0, 3, 1),
                );
                draw_search_prompt(
                    frame,
                    "long query",
                    10,
                    &theme,
                    Rect::new(0, 0, area.width, 1),
                );
            })
            .expect("draw");

        let buffer = terminal.backend().buffer();
        let row: String = buffer.content()[..8]
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(row.contains('…'), "{row:?}");
        assert!(
            buffer.content()[7].modifier.contains(Modifier::REVERSED),
            "block cursor stays visible at the right edge"
        );
    }
}
