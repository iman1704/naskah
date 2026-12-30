//! Code viewer screen: left-aligned source with an optional line-number
//! gutter and reader-style chrome (header, footer rule, and help row).

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::CodeSearchView;
use crate::code::CodeViewer;
use crate::ui::reader::{
    draw_header_bar_with_detail, draw_search_confirmed, draw_search_prompt, highlight_line,
};
use crate::ui::text;
use crate::ui::theme::Theme;

/// Line-number gutter, target highlight, and pending line-entry state.
#[derive(Debug, Clone, Copy, Default)]
pub struct LineNavigation<'a> {
    pub line_numbers: bool,
    pub highlighted_line: Option<usize>,
    pub line_entry: Option<&'a str>,
}

/// Draw the code viewer over the whole terminal area.
///
/// `error` is the browser `error` or `watcher_error`; when set it replaces
/// the help keys in the help row, just like the reader. `search` supplies the
/// inline query prompt or confirmed counter/hints. `navigation` controls the
/// line-number gutter, its resolved target highlight, and pending line-entry
/// help row.
pub fn draw(
    frame: &mut Frame,
    viewer: &CodeViewer,
    theme: &Theme,
    error: Option<&str>,
    search: Option<&CodeSearchView>,
    navigation: LineNavigation<'_>,
    area: Rect,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let [header, content, rule, help] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);

    let range = viewer
        .visible_line_range()
        .map(|(first, last)| format!("{first}-{last}/{}", viewer.line_count()));
    draw_header_bar_with_detail(
        frame,
        viewer.path(),
        viewer.percent(),
        range.as_deref(),
        theme,
        header,
    );
    draw_content(
        frame,
        viewer,
        theme,
        navigation.line_numbers,
        navigation.highlighted_line,
        content,
    );
    draw_rule(frame, theme, rule);
    draw_help(frame, theme, error, search, navigation.line_entry, help);
}

fn draw_content(
    frame: &mut Frame,
    viewer: &CodeViewer,
    theme: &Theme,
    line_numbers: bool,
    highlighted_line: Option<usize>,
    area: Rect,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let lines = viewer.lines();
    let scroll = viewer.scroll().min(lines.len());
    let searching = viewer.is_search_active();
    let digits = viewer.line_count().max(1).to_string().len();
    let visible: Vec<Line<'static>> = lines
        .iter()
        .enumerate()
        .skip(scroll)
        .take(area.height as usize)
        .map(|(index, line)| {
            let rendered = if searching {
                highlight_line(line, &viewer.search_highlights(index), theme)
            } else {
                line.clone()
            };
            if line_numbers {
                prepend_line_number(
                    rendered,
                    index + 1,
                    digits,
                    highlighted_line,
                    theme,
                    area.width as usize,
                )
            } else {
                rendered
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(visible), area);
}

/// Prepend a right-aligned gutter span and dim gap after search highlighting.
/// For the `highlighted_line` target row, the number keeps the full
/// `theme.cursor_row()` style and every other span (gap, source, trailing
/// padding) only has its background overridden to the cursor background,
/// preserving existing foregrounds/modifiers (syntax and search styling).
/// Trailing padding fills the row to `content_width` display cells; a row
/// already at/over that width gets no padding (Paragraph clips the excess).
fn prepend_line_number(
    line: Line<'static>,
    number: usize,
    digits: usize,
    highlighted_line: Option<usize>,
    theme: &Theme,
    content_width: usize,
) -> Line<'static> {
    let is_target = highlighted_line == Some(number);
    let cursor_bg = theme.cursor_row().bg;
    let number_style = if is_target {
        theme.cursor_row()
    } else {
        theme.summary()
    };
    let gap_style = theme.summary();
    let gap_style = if is_target {
        match cursor_bg {
            Some(bg) => gap_style.bg(bg),
            None => gap_style,
        }
    } else {
        gap_style
    };
    let mut spans = Vec::with_capacity(line.spans.len() + 3);
    spans.push(Span::styled(format!("{number:>digits$}"), number_style));
    spans.push(Span::styled("  ", gap_style));
    let mut width = digits + 2;
    if is_target {
        for span in line.spans {
            width += UnicodeWidthStr::width(span.content.as_ref());
            let style = match cursor_bg {
                Some(bg) => span.style.bg(bg),
                None => span.style,
            };
            spans.push(Span::styled(span.content, style));
        }
        let padding = content_width.saturating_sub(width);
        if padding > 0 {
            let padding_style = match cursor_bg {
                Some(bg) => Style::default().bg(bg),
                None => Style::default(),
            };
            spans.push(Span::styled(" ".repeat(padding), padding_style));
        }
        let line_style = match cursor_bg {
            Some(bg) => line.style.bg(bg),
            None => line.style,
        };
        Line {
            spans,
            alignment: line.alignment,
            style: line_style,
        }
    } else {
        spans.extend(line.spans);
        Line {
            spans,
            alignment: line.alignment,
            style: line.style,
        }
    }
}

fn draw_rule(frame: &mut Frame, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let rule = "─".repeat(area.width as usize);
    frame.render_widget(Paragraph::new(Span::styled(rule, theme.summary())), area);
}

fn draw_help(
    frame: &mut Frame,
    theme: &Theme,
    error: Option<&str>,
    search: Option<&CodeSearchView>,
    line_entry: Option<&str>,
    area: Rect,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    if let Some(CodeSearchView::Editing { query, cursor }) = search {
        draw_search_prompt(frame, query, *cursor, theme, area);
        return;
    }

    if let Some(entry) = line_entry {
        draw_line_entry(frame, entry, theme, area);
        return;
    }

    if let Some(error) = error {
        let message = text::truncate_right(&format!("! {error}"), area.width as usize);
        frame.render_widget(Paragraph::new(Span::styled(message, theme.error())), area);
        return;
    }

    if let Some(CodeSearchView::Confirmed {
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
        Span::styled("  <n>g", theme.help_key()),
        Span::styled(" line", theme.help_text()),
        Span::styled("  e", theme.help_key()),
        Span::styled(" edit", theme.help_text()),
        Span::styled("  q/esc", theme.help_key()),
        Span::styled(" browser", theme.help_text()),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_line_entry(frame: &mut Frame, entry: &str, theme: &Theme, area: Rect) {
    let spans = vec![
        Span::styled(entry.to_owned(), theme.help_key()),
        Span::styled(" ", theme.help_key()),
        Span::styled("g", theme.help_key()),
        Span::styled(" line · ", theme.help_text()),
        Span::styled("G", theme.help_key()),
        Span::styled(" bottom · ", theme.help_text()),
        Span::styled("esc", theme.help_key()),
        Span::styled(" cancel", theme.help_text()),
    ];
    frame.render_widget(
        Paragraph::new(Line::from(truncate_spans(spans, area.width as usize))),
        area,
    );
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader_search::HighlightRange;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::{Color, Modifier, Style};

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
    fn highlight_line_splits_code_spans_and_preserves_syntax_styles() {
        let theme = Theme::default();
        let keyword = Style::default()
            .fg(Color::Magenta)
            .add_modifier(Modifier::BOLD);
        let plain = Style::default().fg(Color::Gray);
        let line = Line::from(vec![
            Span::styled("let ", keyword),
            Span::styled("value = other", plain),
        ]);
        // 3..7 crosses the syntax span boundary between "let " and "value".
        let ranges = [highlight(3, 7, true), highlight(12, 17, false)];

        let highlighted = highlight_line(&line, &ranges, &theme);

        let text: String = highlighted
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text, "let value = other");
        assert_eq!(style_of(&highlighted.spans, "let"), keyword);

        let current_keyword = style_of(&highlighted.spans, " ");
        assert_eq!(current_keyword.fg, Some(theme.accent));
        assert!(current_keyword.add_modifier.contains(Modifier::BOLD));
        assert!(current_keyword.add_modifier.contains(Modifier::REVERSED));

        let current_plain = style_of(&highlighted.spans, "val");
        assert_eq!(current_plain.fg, Some(theme.accent));
        assert!(current_plain.add_modifier.contains(Modifier::BOLD));
        assert!(current_plain.add_modifier.contains(Modifier::REVERSED));

        let non_current = style_of(&highlighted.spans, "other");
        assert_eq!(non_current.fg, Some(theme.accent));
        assert!(!non_current.add_modifier.contains(Modifier::REVERSED));

        // The source line is untouched.
        assert_eq!(line.spans[1].style, plain);
    }

    #[test]
    fn highlight_line_handles_utf8_and_empty_spans_without_panicking() {
        let theme = Theme::default();
        let line = Line::from(vec![
            Span::raw(""),
            Span::raw("aé日"),
            Span::styled("", Style::default().fg(Color::Red)),
        ]);
        let ranges = [highlight(1, 3, true), highlight(3, 6, false)];

        let highlighted = highlight_line(&line, &ranges, &theme);

        let text: String = highlighted
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text, "aé日");
        let current = style_of(&highlighted.spans, "é");
        assert_eq!(current.fg, Some(theme.accent));
        assert!(current.add_modifier.contains(Modifier::BOLD));
        assert!(current.add_modifier.contains(Modifier::REVERSED));
        let other = style_of(&highlighted.spans, "日");
        assert_eq!(other.fg, Some(theme.accent));
        assert!(!other.add_modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn search_help_rendering_handles_zero_and_narrow_widths() {
        let theme = Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(8, 1)).expect("terminal");
        terminal
            .draw(|frame| {
                draw_help(
                    frame,
                    &theme,
                    Some("failure"),
                    Some(&CodeSearchView::Editing {
                        query: "long query".to_owned(),
                        cursor: 10,
                    }),
                    None,
                    Rect::new(0, 0, 0, 0),
                );
                draw_help(
                    frame,
                    &theme,
                    Some("failure"),
                    Some(&CodeSearchView::Editing {
                        query: "long query".to_owned(),
                        cursor: 10,
                    }),
                    None,
                    frame.area(),
                );
            })
            .expect("draw");

        let buffer = terminal.backend().buffer();
        let row: String = buffer.content()[..8]
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(row.contains('…'), "{row:?}");
        assert!(row.starts_with("/ "), "{row:?}");
        assert!(
            buffer.content()[7].modifier.contains(Modifier::REVERSED),
            "block cursor stays visible at the right edge"
        );

        let mut confirmed = Terminal::new(TestBackend::new(4, 1)).expect("terminal");
        confirmed
            .draw(|frame| {
                draw_help(
                    frame,
                    &theme,
                    None,
                    Some(&CodeSearchView::Confirmed {
                        query: "long query".to_owned(),
                        position: 1,
                        total: 2,
                    }),
                    None,
                    frame.area(),
                );
            })
            .expect("draw");
        let row: String = confirmed
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert_eq!(row, "1/2…");
    }

    #[test]
    fn confirmed_search_truncates_to_zero_and_narrow_widths() {
        let theme = Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(4, 1)).expect("terminal");
        terminal
            .draw(|frame| {
                draw_search_confirmed(frame, "query", 0, 0, &theme, Rect::new(0, 0, 0, 1));
                draw_search_confirmed(frame, "query", 1, 3, &theme, Rect::new(0, 0, 4, 1));
            })
            .expect("draw");

        let buffer = terminal.backend().buffer();
        let row: String = buffer.content()[..4]
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert_eq!(row, "1/3…");
    }

    #[test]
    fn confirmed_search_renders_zero_matches() {
        let theme = Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(12, 1)).expect("terminal");
        terminal
            .draw(|frame| {
                draw_search_confirmed(frame, "query", 0, 0, &theme, frame.area());
            })
            .expect("draw");
        let row: String = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(row.starts_with("0/0 · /query"), "{row:?}");
    }

    #[test]
    fn line_number_gutter_full_row_highlight_preserves_source_styles() {
        let theme = Theme::default();
        let cursor_bg = theme.cursor_row().bg;
        let keyword = Style::default()
            .fg(Color::Magenta)
            .add_modifier(Modifier::BOLD);
        let plain = Style::default().fg(Color::Gray);
        let line = Line::from(vec![
            Span::styled("let ", keyword),
            Span::styled("value", plain),
        ])
        .alignment(ratatui::layout::Alignment::Left)
        .style(Style::default().bg(Color::Black));
        let ranges = [highlight(4, 9, true)];

        let highlighted = highlight_line(&line, &ranges, &theme);
        let source_styles: Vec<Style> = highlighted.spans.iter().map(|span| span.style).collect();
        // Content width 20: gutter(3) + gap(2) + source "let value"(9) = 14,
        // so 6 trailing pad cells fill the row.
        let with_gutter = prepend_line_number(highlighted, 7, 3, Some(7), &theme, 20);

        // Target number keeps the full cursor-row style.
        assert_eq!(with_gutter.spans[0].content.as_ref(), "  7");
        assert_eq!(with_gutter.spans[0].style, theme.cursor_row());
        // Gap: background overridden, fg/modifiers preserved.
        assert_eq!(with_gutter.spans[1].content.as_ref(), "  ");
        assert_eq!(with_gutter.spans[1].style.bg, cursor_bg);
        assert_eq!(with_gutter.spans[1].style.fg, theme.summary().fg);
        assert_eq!(
            with_gutter.spans[1].style.add_modifier,
            theme.summary().add_modifier
        );
        // Source spans: only bg changes; fg/modifiers preserved verbatim.
        assert_eq!(with_gutter.spans.len(), 2 + source_styles.len() + 1);
        for (actual, original) in with_gutter.spans[2..2 + source_styles.len()]
            .iter()
            .zip(&source_styles)
        {
            assert_eq!(actual.style.bg, cursor_bg);
            assert_eq!(actual.style.fg, original.fg);
            assert_eq!(actual.style.add_modifier, original.add_modifier);
            assert_eq!(actual.style.sub_modifier, original.sub_modifier);
        }
        let text: String = with_gutter.spans[2..2 + source_styles.len()]
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(text, "let value");
        assert_eq!(
            style_of(&with_gutter.spans, "let ").fg,
            Some(Color::Magenta)
        );
        assert_eq!(style_of(&with_gutter.spans, "let ").bg, cursor_bg);
        assert!(
            style_of(&with_gutter.spans, "let ")
                .add_modifier
                .contains(Modifier::BOLD)
        );
        assert!(
            style_of(&with_gutter.spans, "value")
                .add_modifier
                .contains(Modifier::REVERSED)
        );
        // Line base style background overridden; alignment preserved.
        assert_eq!(with_gutter.style.bg, cursor_bg);
        assert_eq!(with_gutter.alignment, line.alignment);
        // Trailing padding fills to exactly the content display width.
        let padding = &with_gutter.spans[with_gutter.spans.len() - 1];
        assert_eq!(padding.content.as_ref(), "      ");
        assert_eq!(padding.style.bg, cursor_bg);
        let total_width: usize = with_gutter
            .spans
            .iter()
            .map(|span| UnicodeWidthStr::width(span.content.as_ref()))
            .sum();
        assert_eq!(total_width, 20);

        // Row at/over content width gets no padding.
        let long = prepend_line_number(Line::from("abcdefghij"), 7, 3, Some(7), &theme, 5);
        let long_width: usize = long
            .spans
            .iter()
            .map(|span| UnicodeWidthStr::width(span.content.as_ref()))
            .sum();
        assert_eq!(long_width, 3 + 2 + 10);
        assert!(long.spans.iter().all(|span| span.style.bg == cursor_bg));

        // Tiny width does not panic.
        let _tiny = prepend_line_number(Line::from("x"), 7, 3, Some(7), &theme, 0);

        // Non-target / no-target rows are unchanged (no padding, summary styles).
        let non_target = prepend_line_number(Line::from("x"), 7, 3, Some(8), &theme, 20);
        assert_eq!(non_target.spans.len(), 3);
        assert_eq!(non_target.spans[0].style, theme.summary());
        assert_eq!(non_target.spans[1].style, theme.summary());
        assert_eq!(non_target.spans[2].style, Style::default());
        let no_target = prepend_line_number(Line::from("x"), 7, 3, None, &theme, 20);
        assert_eq!(no_target.spans.len(), 3);
        assert_eq!(no_target.spans[0].style, theme.summary());
        assert_eq!(no_target.spans[1].style, theme.summary());

        let three = prepend_line_number(Line::from("x"), 123, 3, None, &theme, 20);
        assert_eq!(three.spans[0].content.as_ref(), "123");

        // Wide characters count by display width, not char count: 日 is 2 cells.
        let wide = prepend_line_number(Line::from("a日"), 7, 1, Some(7), &theme, 10);
        let wide_width: usize = wide
            .spans
            .iter()
            .map(|span| UnicodeWidthStr::width(span.content.as_ref()))
            .sum();
        assert_eq!(wide_width, 10);
        let wide_padding = &wide.spans[wide.spans.len() - 1];
        // 1 + 2 + (1+2) = 6 cells used, so 4 pad cells (not 5 by char count).
        assert_eq!(wide_padding.content.as_ref(), "    ");
    }

    fn render_content(
        viewer: &CodeViewer,
        theme: &Theme,
        line_numbers: bool,
        highlighted_line: Option<usize>,
    ) -> ratatui::buffer::Buffer {
        let mut terminal = Terminal::new(TestBackend::new(12, 2)).expect("terminal");
        terminal
            .draw(|frame| {
                draw_content(
                    frame,
                    viewer,
                    theme,
                    line_numbers,
                    highlighted_line,
                    frame.area(),
                );
            })
            .expect("draw content");
        terminal.backend().buffer().clone()
    }

    #[test]
    fn content_highlight_requires_an_enabled_visible_target() {
        let defaults = LineNavigation::default();
        assert!(!defaults.line_numbers);
        assert_eq!(defaults.highlighted_line, None);
        assert_eq!(defaults.line_entry, None);

        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("lines.unknownext");
        std::fs::write(&path, "zero\none\ntwo\nthree\n").expect("write lines");
        let theme = Theme::default();
        let viewer = CodeViewer::open(&path, 2, &theme).expect("open lines");
        let without_target = render_content(&viewer, &theme, true, None);
        let targeted = render_content(&viewer, &theme, true, Some(2));
        let width = 12;

        assert_eq!(targeted.content()[width].symbol(), "2");
        let target_style = targeted.content()[width].style();
        assert_eq!(target_style.fg, theme.cursor_row().fg);
        assert_eq!(target_style.bg, theme.cursor_row().bg);
        assert!(target_style.add_modifier.contains(Modifier::BOLD));
        let other_style = targeted.content()[0].style();
        assert_eq!(other_style.fg, theme.summary().fg);
        assert!(!other_style.add_modifier.contains(Modifier::BOLD));
        // The whole target row (gap, source, trailing padding) carries the
        // cursor background; symbols match the baseline and foregrounds /
        // modifiers on gap+source are preserved.
        for x in 0..width {
            let cell = &targeted.content()[width + x];
            let baseline = &without_target.content()[width + x];
            assert_eq!(cell.style().bg, theme.cursor_row().bg, "bg at x {x}");
            assert_eq!(cell.symbol(), baseline.symbol(), "symbol at x {x}");
            if x != 0 {
                assert_eq!(cell.style().fg, baseline.style().fg, "fg at x {x}");
                // Only the number cell gets bold cursor fg; gap/source keep theirs.
                assert!(
                    !cell.style().add_modifier.contains(Modifier::BOLD)
                        || baseline.style().add_modifier.contains(Modifier::BOLD),
                    "bold unexpectedly added at x {x}"
                );
            }
        }
        // Gap cells keep the summary foreground, without bold.
        for x in 1..=2 {
            let gap_style = targeted.content()[width + x].style();
            assert_eq!(gap_style.fg, theme.summary().fg);
            assert!(!gap_style.add_modifier.contains(Modifier::BOLD));
        }
        // Non-target row is byte-for-byte identical to the baseline.
        for x in 0..width {
            assert_eq!(
                targeted.content()[x].symbol(),
                without_target.content()[x].symbol(),
                "non-target symbol at x {x}"
            );
            assert_eq!(
                targeted.content()[x].style(),
                without_target.content()[x].style(),
                "non-target style at x {x}"
            );
        }

        let offscreen = render_content(&viewer, &theme, true, Some(4));
        assert_eq!(offscreen, without_target);

        let disabled = render_content(&viewer, &theme, false, Some(2));
        let disabled_without_target = render_content(&viewer, &theme, false, None);
        assert_eq!(disabled, disabled_without_target);
        let first_row: String = disabled.content()[..width]
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(first_row.starts_with("zero"), "{first_row:?}");
    }

    fn render_help_row(
        error: Option<&str>,
        search: Option<&CodeSearchView>,
        line_entry: Option<&str>,
        width: u16,
    ) -> (String, Vec<Style>, Theme) {
        let theme = Theme::default();
        let mut terminal = Terminal::new(TestBackend::new(width, 1)).expect("terminal");
        terminal
            .draw(|frame| {
                draw_help(frame, &theme, error, search, line_entry, frame.area());
            })
            .expect("draw");
        let buffer = terminal.backend().buffer();
        let text = buffer.content().iter().map(|cell| cell.symbol()).collect();
        let styles = buffer.content().iter().map(|cell| cell.style()).collect();
        (text, styles, theme)
    }

    #[test]
    fn line_entry_help_has_expected_precedence_and_narrow_clipping() {
        let editing = CodeSearchView::Editing {
            query: "120abc".to_owned(),
            cursor: 6,
        };
        let confirmed = CodeSearchView::Confirmed {
            query: "fn".to_owned(),
            position: 1,
            total: 3,
        };

        let (editing_row, _, _) = render_help_row(Some("failure"), Some(&editing), Some("120"), 40);
        assert!(editing_row.starts_with("/ 120abc"), "{editing_row:?}");

        let (pending, styles, theme) =
            render_help_row(Some("failure"), Some(&confirmed), Some("120"), 60);
        assert!(
            pending.starts_with("120 g line · G bottom · esc cancel"),
            "{pending:?}"
        );
        assert!(!pending.contains('!'), "{pending:?}");
        assert!(!pending.contains("1/3"), "{pending:?}");
        assert_eq!(styles[0].fg, theme.help_key().fg);

        let (cleared_confirmed, _, _) = render_help_row(None, Some(&confirmed), None, 60);
        assert!(
            cleared_confirmed.starts_with("1/3"),
            "{cleared_confirmed:?}"
        );
        let (cleared_error, _, _) = render_help_row(Some("failure"), Some(&confirmed), None, 60);
        assert!(cleared_error.starts_with("! failure"), "{cleared_error:?}");
        let (normal, _, _) = render_help_row(None, None, None, 100);
        assert!(normal.contains("g/G top/bottom"), "{normal}");
        assert!(normal.contains("<n>g line"), "{normal}");

        let mut narrow = Terminal::new(TestBackend::new(16, 1)).expect("terminal");
        narrow
            .draw(|frame| {
                for width in 0..16 {
                    draw_help(
                        frame,
                        &theme,
                        Some("failure"),
                        Some(&confirmed),
                        Some("12345"),
                        Rect::new(0, 0, width, 1),
                    );
                }
            })
            .expect("draw narrow widths");
        let last_row: String = narrow.backend().buffer().content()[..16]
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert_eq!(last_row.chars().count(), 16);
    }

    #[test]
    fn header_detail_preserves_plain_header_and_adapts_to_width() {
        let theme = Theme::default();
        let path = std::path::Path::new("/tmp/notes/topic/file.md");
        for width in 1..=40u16 {
            let mut plain = Terminal::new(TestBackend::new(width, 1)).expect("terminal");
            let mut wrapped = Terminal::new(TestBackend::new(width, 1)).expect("terminal");
            plain
                .draw(|frame| {
                    crate::ui::reader::draw_header_bar(frame, path, 42, &theme, frame.area());
                })
                .expect("plain header");
            wrapped
                .draw(|frame| {
                    draw_header_bar_with_detail(frame, path, 42, None, &theme, frame.area());
                })
                .expect("wrapped header");
            assert_eq!(plain.backend().buffer(), wrapped.backend().buffer());
        }

        let mut wide = Terminal::new(TestBackend::new(60, 1)).expect("terminal");
        wide.draw(|frame| {
            draw_header_bar_with_detail(frame, path, 0, Some("1-7/40"), &theme, frame.area());
        })
        .expect("wide header");
        let row: String = wide.backend().buffer().content()[..60]
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        assert!(row.trim_end().ends_with("1-7/40 · 0%"), "{row:?}");

        for width in 1..=25u16 {
            let mut tiny = Terminal::new(TestBackend::new(width, 1)).expect("terminal");
            tiny.draw(|frame| {
                draw_header_bar_with_detail(
                    frame,
                    path,
                    0,
                    Some("123-456/9999"),
                    &theme,
                    frame.area(),
                );
            })
            .expect("tiny header");
            if width == 18 {
                let row: String = tiny.backend().buffer().content()[..width as usize]
                    .iter()
                    .map(|cell| cell.symbol())
                    .collect();
                assert!(row.contains("0%"), "{row:?}");
                assert!(!row.contains("9999"), "{row:?}");
            }
        }
    }
}
