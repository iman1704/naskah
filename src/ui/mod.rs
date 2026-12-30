//! Rendering for the browser and reader.

pub mod browser;
pub mod code;
pub mod date;
pub mod footer;
pub mod header;
pub mod help;
pub mod history;
pub mod layout;
pub mod prompt;
pub mod reader;
pub mod search;
pub mod text;
pub mod theme;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::App;
use crate::ui::theme::Theme;

/// Draw one frame: search or history when open, otherwise the reader or browser.
pub fn draw(frame: &mut Frame, app: &mut App) {
    let frame_area = frame.area();
    frame.buffer_mut().set_style(frame_area, app.theme.base());

    if app.search.is_some() {
        search::draw(frame, app, &app.theme, frame.area());
        return;
    }

    if app.history.is_some() {
        history::draw(frame, app, &app.theme, frame.area());
        return;
    }

    let link_view = app.reader_link_view();
    let search_view = app.reader_search_view();
    let error = app.error.clone().or_else(|| app.watcher_error.clone());
    if let Some(reader) = app.reader.as_mut() {
        reader::draw(
            frame,
            reader,
            &app.theme,
            error.as_deref(),
            &link_view,
            search_view.as_ref(),
            frame.area(),
        );
        return;
    }

    if let Some(viewer) = app.code_view.as_ref() {
        let search_view = app.code_search_view();
        code::draw(
            frame,
            viewer,
            &app.theme,
            error.as_deref(),
            search_view.as_ref(),
            code::LineNavigation {
                line_numbers: app.code_line_numbers,
                highlighted_line: app.code_line_highlight(),
                line_entry: app.code_line_entry.as_deref(),
            },
            frame.area(),
        );
        return;
    }

    let areas = layout::split(frame.area());

    header::draw(frame, app, &app.theme, areas.header);
    draw_message(frame, app, &app.theme, areas.message);
    browser::draw(frame, app, &app.theme, areas.list);
    footer::draw(frame, app, &app.theme, areas.footer);

    if app.help_visible {
        help::draw(frame, &app.theme, frame.area());
    }
}

fn draw_message(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    let message = app.error.as_ref().or(app.watcher_error.as_ref());
    let Some(message) = message else {
        return;
    };
    let line = Line::from(vec![
        Span::styled("! ", theme.error()),
        Span::styled(message.clone(), theme.error()),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}
