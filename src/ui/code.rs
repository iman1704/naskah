//! Code viewer screen: full-width, left-aligned source with reader-style
//! chrome (header, footer rule, and help row).

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::CodeSearchView;
use crate::code::CodeViewer;
use crate::ui::reader::{
    draw_header_bar, draw_search_confirmed, draw_search_prompt, highlight_line,
};
use crate::ui::text;
use crate::ui::theme::Theme;

/// Draw the code viewer over the whole terminal area.
///
/// `error` is the browser `error` or `watcher_error`; when set it replaces
/// the help keys in the help row, just like the reader. `search` supplies the
/// inline query prompt or confirmed counter/hints.
pub fn draw(
    frame: &mut Frame,
    viewer: &CodeViewer,
    theme: &Theme,
    error: Option<&str>,
    search: Option<&CodeSearchView>,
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

    draw_header_bar(frame, viewer.path(), viewer.percent(), theme, header);
    draw_content(frame, viewer, theme, content);
    draw_rule(frame, theme, rule);
    draw_help(frame, theme, error, search, help);
}

fn draw_content(frame: &mut Frame, viewer: &CodeViewer, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let lines = viewer.lines();
    let scroll = viewer.scroll().min(lines.len());
    let searching = viewer.is_search_active();
    let visible: Vec<Line<'static>> = lines
        .iter()
        .enumerate()
        .skip(scroll)
        .take(area.height as usize)
        .map(|(index, line)| {
            if searching {
                highlight_line(line, &viewer.search_highlights(index), theme)
            } else {
                line.clone()
            }
        })
        .collect();
    frame.render_widget(Paragraph::new(visible), area);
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
    area: Rect,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    if let Some(CodeSearchView::Editing { query, cursor }) = search {
        draw_search_prompt(frame, query, *cursor, theme, area);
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
        Span::styled("  e", theme.help_key()),
        Span::styled(" edit", theme.help_text()),
        Span::styled("  q/esc", theme.help_key()),
        Span::styled(" browser", theme.help_text()),
    ]);
    frame.render_widget(Paragraph::new(line), area);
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
}
