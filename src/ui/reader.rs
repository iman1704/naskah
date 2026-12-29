//! Reader screen: a centered markdown column with a header and help row.

use std::path::Path;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::ReaderLinkView;
use crate::reader::{self, Reader};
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
    draw_content(frame, reader, column);
    draw_help(
        frame,
        error,
        link_view,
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
    if area.width == 0 {
        return;
    }

    let percent = format!("{scroll_percent}%");
    let percent_width = UnicodeWidthStr::width(percent.as_str()) as u16;
    let show_percent = area.width > percent_width + PERCENT_GAP;
    let left_width = if show_percent {
        area.width.saturating_sub(percent_width + PERCENT_GAP)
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

    if show_percent {
        let percent_area = Rect {
            x: area.right().saturating_sub(percent_width),
            width: percent_width,
            ..area
        };
        frame.render_widget(
            Paragraph::new(Span::styled(percent, theme.summary())).alignment(Alignment::Right),
            percent_area,
        );
    }
}

fn draw_header(frame: &mut Frame, reader: &Reader, theme: &Theme, area: Rect) {
    draw_header_bar(frame, reader.path(), reader.percent(), theme, area);
}

fn draw_content(frame: &mut Frame, reader: &mut Reader, area: Rect) {
    if area.width == 0 || area.height == 0 {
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

fn draw_help(
    frame: &mut Frame,
    error: Option<&str>,
    link_view: &ReaderLinkView,
    theme: &Theme,
    area: Rect,
) {
    if area.width == 0 || area.height == 0 {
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
}
