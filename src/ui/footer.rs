//! Footer divider, cursor context line, and always-visible hotkey help.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use crate::app::App;
use crate::browser::Entry;
use crate::note_meta::{reading_time_label, word_count_label};
use crate::ui::layout::FooterAreas;
use crate::ui::prompt;
use crate::ui::text;
use crate::ui::theme::Theme;

const FOLDER_HINT: &str = "Enter to open";
const NOTE_HINT: &str = "Enter to read";
const CODE_HINT: &str = "Enter to view";

pub fn draw(frame: &mut Frame, app: &App, theme: &Theme, areas: FooterAreas) {
    draw_rule(frame, theme, areas.rule);
    draw_context(frame, app, theme, areas.context);
    draw_help(frame, theme, areas.help);
}

fn draw_rule(frame: &mut Frame, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let rule = "─".repeat(area.width as usize);
    frame.render_widget(Paragraph::new(Span::styled(rule, theme.summary())), area);
}

/// Draw the context row: prompt, confirmation, visual mode, or status take
/// precedence; otherwise it describes the cursor entry.
fn draw_context(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    if let Some(prompt) = &app.prompt {
        prompt::draw_prompt(frame, prompt, theme, area);
        return;
    }
    if let Some(confirm) = &app.confirm {
        prompt::draw_confirm(frame, confirm, theme, area);
        return;
    }
    if app.visual {
        frame.render_widget(
            Paragraph::new(Span::styled(
                " VISUAL · j/k extend · v commit · esc cancel",
                theme.warning(),
            )),
            area,
        );
        return;
    }
    if let Some(status) = &app.status {
        frame.render_widget(
            Paragraph::new(Span::styled(status.clone(), theme.status())),
            area,
        );
        return;
    }

    draw_cursor_context(frame, app, theme, area);
}

fn draw_cursor_context(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    let Some(entry) = app.entries.get(app.cursor) else {
        return;
    };
    let (mut spans, hint, hint_style) = if entry.is_dir {
        folder_context(theme, entry)
    } else if entry.is_code() {
        code_context(theme, entry)
    } else {
        note_context(app, theme, entry)
    };

    let width = area.width as usize;
    let left_width = spans_width(&spans);
    let hint_width = UnicodeWidthStr::width(hint);
    if left_width + hint_width <= width {
        let padding = width - left_width - hint_width;
        spans.push(Span::styled(" ".repeat(padding), Style::default()));
        spans.push(Span::styled(hint.to_owned(), hint_style));
    } else {
        spans = truncate_spans(spans, width);
    }

    frame.render_widget(Line::from(spans), area);
}

fn folder_context(theme: &Theme, entry: &Entry) -> (Vec<Span<'static>>, &'static str, Style) {
    let accent = Style::default().fg(theme.accent);
    let muted = theme.date();
    let children = entry.children.unwrap_or_default();
    let folders = plural(children.folders, "folder", "folders");
    let notes = plural(children.notes, "note", "notes");

    let spans = vec![
        Span::styled("▸", accent),
        Span::styled(" ", accent),
        Span::styled(format!("{}/", entry.name), accent),
        Span::styled("  ", Style::default()),
        Span::styled(format!("{folders} · {notes}"), muted),
    ];
    (spans, FOLDER_HINT, muted)
}

fn code_context(theme: &Theme, entry: &Entry) -> (Vec<Span<'static>>, &'static str, Style) {
    let accent = Style::default().fg(theme.accent);
    let muted = theme.date();
    let spans = vec![
        Span::styled("</", accent),
        Span::styled(" ", accent),
        Span::styled(entry.name.clone(), accent),
    ];
    (spans, CODE_HINT, muted)
}

fn note_context(
    app: &App,
    theme: &Theme,
    entry: &Entry,
) -> (Vec<Span<'static>>, &'static str, Style) {
    let accent = Style::default().fg(theme.accent);
    let muted = theme.date();
    let mut spans = vec![
        Span::styled("≡", accent),
        Span::styled(" ", accent),
        Span::styled(entry.name.clone(), accent),
    ];

    if let Some(meta) = app.note_meta.cached(&entry.path) {
        let segments = [
            word_count_label(meta.words),
            reading_time_label(meta.reading_minutes()),
        ];
        spans.push(Span::styled("  ", Style::default()));
        spans.push(Span::styled(segments.join(" · "), muted));
    }

    (spans, NOTE_HINT, muted)
}

fn plural(count: usize, singular: &str, plural: &str) -> String {
    format!("{count} {}", if count == 1 { singular } else { plural })
}

fn spans_width(spans: &[Span<'_>]) -> usize {
    spans
        .iter()
        .map(|span| UnicodeWidthStr::width(span.content.as_ref()))
        .sum()
}

/// Clip styled spans to `max_width` cells, ending the last kept span with `…`.
fn truncate_spans(spans: Vec<Span<'static>>, max_width: usize) -> Vec<Span<'static>> {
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

fn draw_help(frame: &mut Frame, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    frame.render_widget(Paragraph::new(help_bar(theme)), area);
}

fn help_bar(theme: &Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled("? help", theme.help_key()),
        Span::styled("  j/k move", theme.help_text()),
        Span::styled("  h/l parent/open", theme.help_text()),
        Span::styled("  g/G top/bottom", theme.help_text()),
        Span::styled("  q quit", theme.help_text()),
    ])
}
