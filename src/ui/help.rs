//! Centered help overlay with the current key bindings.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

use crate::ui::theme::Theme;

pub fn draw(frame: &mut Frame, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let width = area.width.saturating_sub(4).min(54);
    let height = area.height.saturating_sub(2).min(28);
    if width < 8 || height < 4 {
        return;
    }

    let popup = Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.help_border())
        .title(Line::from(Span::styled(" Help ", theme.help_title())));

    frame.render_widget(Clear, popup);
    frame.buffer_mut().set_style(popup, theme.base());
    frame.render_widget(Paragraph::new(help_lines(theme)).block(block), popup);
}

fn help_lines(theme: &Theme) -> Vec<Line<'static>> {
    vec![
        line("j / ↓", "move down", theme),
        line("k / ↑", "move up", theme),
        line("PgDn / PgUp", "page down / up", theme),
        line("g / G", "top / bottom", theme),
        line("h / ← / ⌫", "parent folder", theme),
        line("l / → / enter", "open folder", theme),
        line("space", "select entry", theme),
        line("v", "visual range", theme),
        line("y / x", "copy / cut", theme),
        line("p", "paste", theme),
        line("d", "trash", theme),
        line("i", "ignore file extension", theme),
        line("a / A", "new note / folder", theme),
        line("R", "rename", theme),
        line("/", "search", theme),
        line("t", "history", theme),
        line("esc", "clear selection", theme),
        line("?", "close help", theme),
        line("q", "quit", theme),
        line("CODE", "", theme),
        line("enter / l / →", "read code or note", theme),
        line("j / k", "scroll code", theme),
        line("PgDn / PgUp", "page code", theme),
        line("g / G / <n>g", "top / bottom / line", theme),
        line("e", "edit in $EDITOR", theme),
        line("q / esc", "back to browser", theme),
    ]
}

fn line(key: &str, description: &str, theme: &Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{key:<15}"), theme.help_key()),
        Span::styled(description.to_owned(), theme.help_text()),
    ])
}
