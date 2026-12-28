//! Code viewer screen: full-width, left-aligned source with reader-style
//! chrome (header, footer rule, and help row).

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::code::CodeViewer;
use crate::ui::reader::draw_header_bar;
use crate::ui::text;
use crate::ui::theme::Theme;

/// Draw the code viewer over the whole terminal area.
///
/// `error` is the browser `error` or `watcher_error`; when set it replaces
/// the help keys in the help row, just like the reader.
pub fn draw(
    frame: &mut Frame,
    viewer: &CodeViewer,
    theme: &Theme,
    error: Option<&str>,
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
    draw_content(frame, viewer, content);
    draw_rule(frame, theme, rule);
    draw_help(frame, theme, error, help);
}

fn draw_content(frame: &mut Frame, viewer: &CodeViewer, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let lines = viewer.lines();
    let scroll = viewer.scroll().min(lines.len());
    let visible: Vec<Line<'static>> = lines
        .iter()
        .skip(scroll)
        .take(area.height as usize)
        .cloned()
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

fn draw_help(frame: &mut Frame, theme: &Theme, error: Option<&str>, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    if let Some(error) = error {
        let message = text::truncate_right(&format!("! {error}"), area.width as usize);
        frame.render_widget(Paragraph::new(Span::styled(message, theme.error())), area);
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
