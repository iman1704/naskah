//! Full-screen read-only commit history screen.

use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::{
    App, DateMode, HistoryLine, HistoryState, HistoryView, TIMELINE_WIDTH, subject_column,
    timeline_visible,
};
use crate::history::Commit;
use crate::ui::layout;
use crate::ui::text;
use crate::ui::theme::Theme;

const BRAND: &str = "Naskah";
const TITLE: &str = "History";
const MIN_SUMMARY_WIDTH: u16 = 40;

/// Draw the full-screen history view over the terminal area.
pub fn draw(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    let Some(history) = app.history.as_ref() else {
        return;
    };
    if area.width == 0 || area.height == 0 {
        return;
    }

    let areas = layout::split_history(area);
    draw_header(frame, app, history, theme, areas.header);
    draw_body(frame, history, theme, areas.body);
    draw_rule(frame, theme, areas.rule);
    draw_help(frame, theme, areas.help);
}

fn draw_header(frame: &mut Frame, app: &App, history: &HistoryView, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let (position, total) = history.position();
    let summary = format!("{position} of {total}");
    let summary_width = UnicodeWidthStr::width(summary.as_str()) as u16;
    let show_summary = area.width >= MIN_SUMMARY_WIDTH && summary_width < area.width;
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

    if show_summary {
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

fn draw_body(frame: &mut Frame, history: &HistoryView, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    match &history.state {
        HistoryState::Loading => draw_message(frame, "loading history…", theme.empty(), area),
        HistoryState::Empty => {
            draw_message(frame, "no commits touch this vault", theme.empty(), area)
        }
        HistoryState::Error(error) => {
            draw_message(frame, &format!("! {error}"), theme.error(), area)
        }
        HistoryState::Ready(commits) if commits.is_empty() => {
            draw_message(frame, "no commits touch this vault", theme.empty(), area)
        }
        HistoryState::Ready(commits) => draw_commits(frame, history, commits, theme, area),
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

fn draw_commits(
    frame: &mut Frame,
    history: &HistoryView,
    commits: &[Commit],
    theme: &Theme,
    area: Rect,
) {
    let lines = history.lines();
    for (offset, line) in lines
        .iter()
        .skip(history.scroll)
        .take(area.height as usize)
        .enumerate()
    {
        let row = Rect {
            x: area.x,
            y: area.y.saturating_add(offset as u16),
            width: area.width,
            height: 1,
        };
        match line {
            HistoryLine::Header { commit } => {
                if let Some(entry) = commits.get(*commit) {
                    draw_commit_row(frame, history, *commit, entry, theme, row);
                }
            }
            HistoryLine::Body { text, .. } => draw_body_line(frame, text, theme, row),
        }
    }
}

fn draw_commit_row(
    frame: &mut Frame,
    history: &HistoryView,
    index: usize,
    commit: &Commit,
    theme: &Theme,
    area: Rect,
) {
    let is_cursor = index == history.cursor;
    let width = area.width as usize;
    let timeline = timeline_visible(area.width);
    let base = if is_cursor {
        theme.cursor_row()
    } else {
        Style::default()
    };
    if is_cursor {
        let tint = if timeline {
            Rect {
                x: area.x.saturating_add(1),
                width: area.width.saturating_sub(1),
                ..area
            }
        } else {
            area
        };
        frame.render_widget(Block::default().style(base), tint);
    }

    let mode = DateMode::for_width(area.width);
    let rail_style = base.patch(theme.rail());
    let node_style = if is_cursor {
        base
    } else {
        Style::default().fg(theme.accent)
    };
    let date_style = if is_cursor { base } else { theme.date() };
    let caret_style = if is_cursor { base } else { theme.date() };
    let subject_style = if is_cursor { base } else { theme.breadcrumb() };

    let mut spans = Vec::new();
    let mut used = 0usize;
    if timeline {
        if is_cursor {
            spans.push(Span::styled("▌", rail_style));
        } else {
            spans.push(Span::styled(" ", base));
        }
        spans.push(Span::styled("●", node_style));
        spans.push(Span::styled(" ", base));
        used += TIMELINE_WIDTH;
    }
    if let Some(format) = mode.format() {
        let date = commit.date.format(format).to_string();
        spans.push(Span::styled(date, date_style));
        used += mode.width();
        let gap = 2.min(width.saturating_sub(used));
        if gap > 0 {
            spans.push(Span::styled(" ".repeat(gap), base));
            used += gap;
        }
    }

    let caret = if !commit.has_body() {
        " "
    } else if history.expanded.contains(&index) {
        "▾"
    } else {
        "▸"
    };
    if used < width {
        spans.push(Span::styled(caret, caret_style));
        used += 1;
    }
    if used < width {
        spans.push(Span::styled(" ", base));
        used += 1;
    }

    let remaining = width.saturating_sub(used);
    let subject = text::truncate_right(&commit.subject, remaining);
    spans.push(Span::styled(subject, subject_style));

    frame.render_widget(Line::from(spans), area);
}

fn draw_body_line(frame: &mut Frame, text: &str, theme: &Theme, area: Rect) {
    let width = area.width as usize;
    let column = subject_column(area.width);
    if column >= width {
        return;
    }

    let mut spans = Vec::new();
    let mut used = 0usize;
    if timeline_visible(area.width) {
        spans.push(Span::raw(" "));
        spans.push(Span::styled("│", theme.date()));
        spans.push(Span::raw(" "));
        used = TIMELINE_WIDTH;
    }
    if column > used {
        spans.push(Span::raw(" ".repeat(column - used)));
    }
    if !text.is_empty() {
        spans.push(Span::styled(text.to_owned(), theme.help_text()));
    }
    frame.render_widget(Line::from(spans), area);
}

fn draw_rule(frame: &mut Frame, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let rule = "─".repeat(area.width as usize);
    frame.render_widget(Paragraph::new(Span::styled(rule, theme.summary())), area);
}

fn draw_help(frame: &mut Frame, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let line = Line::from(vec![
        Span::styled("j/k", theme.help_key()),
        Span::styled(" move", theme.help_text()),
        Span::styled("  PgUp/PgDn", theme.help_key()),
        Span::styled(" page", theme.help_text()),
        Span::styled("  enter", theme.help_key()),
        Span::styled(" toggle", theme.help_text()),
        Span::styled("  h/l", theme.help_key()),
        Span::styled(" fold", theme.help_text()),
        Span::styled("  g/G", theme.help_key()),
        Span::styled(" top/bottom", theme.help_text()),
        Span::styled("  t/esc/q", theme.help_key()),
        Span::styled(" close", theme.help_text()),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}
