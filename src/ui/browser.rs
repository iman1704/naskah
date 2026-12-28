//! Grouped folder, note, and code list with cursor, dates, and empty state.

use std::path::Path;

use chrono::{DateTime, Local};
use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, ListRow, Section};
use crate::browser::Entry;
use crate::ui::theme::Theme;
use crate::ui::{date, text};

const PREFIX_WIDTH: usize = 4;
/// Minimum width showing note descriptions.
const SHOW_DESCRIPTIONS_MIN_WIDTH: u16 = 72;
/// Minimum width showing folder latest-note previews.
const SHOW_PREVIEWS_MIN_WIDTH: u16 = 56;
/// Minimum width showing note dates and preview dates.
const SHOW_DATES_MIN_WIDTH: u16 = 44;
/// Minimum width showing section counts and rules.
const SHOW_SECTION_META_MIN_WIDTH: u16 = 32;
/// Longest latest-note name shown in the folder preview name column.
const MAX_PREVIEW_NAME_WIDTH: usize = 16;
/// Width of the right-aligned age column; fits `10mo`.
const AGE_WIDTH: usize = 4;

/// Optional list columns for a terminal width, dropped in spec order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Columns {
    descriptions: bool,
    previews: bool,
    dates: bool,
    section_meta: bool,
}

impl Columns {
    fn for_width(width: u16) -> Self {
        Self {
            descriptions: width >= SHOW_DESCRIPTIONS_MIN_WIDTH,
            previews: width >= SHOW_PREVIEWS_MIN_WIDTH,
            dates: width >= SHOW_DATES_MIN_WIDTH,
            section_meta: width >= SHOW_SECTION_META_MIN_WIDTH,
        }
    }
}

/// Shared widths of the right-hand metadata columns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct MetaColumns {
    /// Width of the right-aligned latest-note preview name.
    preview: usize,
    /// Width of the right-aligned age column.
    age: usize,
}

impl MetaColumns {
    /// Measure the widest latest-note preview name among the visible folder
    /// rows, capped so a long name cannot push the age off the row.
    fn for_visible(rows: &[ListRow], app: &App, columns: Columns) -> Self {
        let mut preview = 0;
        if columns.previews {
            for row in rows {
                if let ListRow::Entry(index) = row
                    && let Some(entry) = app.entries.get(*index)
                    && entry.is_dir
                    && let Some(note) = entry.preview.as_ref()
                {
                    preview = preview.max(UnicodeWidthStr::width(note.title.as_str()));
                }
            }
        }
        Self {
            preview: preview.min(MAX_PREVIEW_NAME_WIDTH),
            age: if columns.dates { AGE_WIDTH } else { 0 },
        }
    }
}

/// Shared inputs for drawing the visible entry rows.
struct RowContext<'a> {
    app: &'a App,
    theme: &'a Theme,
    columns: Columns,
    meta_columns: MetaColumns,
    now: DateTime<Local>,
}

pub fn draw(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    if app.entries.is_empty() {
        draw_empty(frame, app, theme, area);
        return;
    }

    let rows = app.rows();
    let columns = Columns::for_width(area.width);
    let now = Local::now();
    let visible: Vec<ListRow> = rows
        .iter()
        .skip(app.scroll)
        .take(area.height as usize)
        .copied()
        .collect();
    let meta_columns = MetaColumns::for_visible(&visible, app, columns);
    let context = RowContext {
        app,
        theme,
        columns,
        meta_columns,
        now,
    };
    for (offset, row) in visible.iter().enumerate() {
        let row_area = Rect::new(area.x, area.y.saturating_add(offset as u16), area.width, 1);
        match row {
            ListRow::Section(section) => {
                draw_section(
                    frame,
                    *section,
                    section_count(app, *section),
                    columns,
                    theme,
                    row_area,
                );
            }
            ListRow::Gap => {}
            ListRow::Entry(index) => draw_entry(frame, &context, *index, row_area),
        }
    }
}

fn section_count(app: &App, section: Section) -> usize {
    app.entries
        .iter()
        .filter(|entry| match section {
            Section::Folders => entry.is_dir,
            Section::Notes => entry.is_note(),
            Section::Files => entry.is_note() || entry.is_code(),
        })
        .count()
}

fn draw_section(
    frame: &mut Frame,
    section: Section,
    count: usize,
    columns: Columns,
    theme: &Theme,
    area: Rect,
) {
    let label = format!(" {}", section.label());
    let mut spans = vec![Span::styled(label, theme.section())];

    if columns.section_meta {
        let count = count.to_string();
        let prefix_width = 1 + UnicodeWidthStr::width(section.label()) + 1 + count.len() + 1;
        let rule_width = (area.width as usize).saturating_sub(prefix_width);
        spans.push(Span::styled(format!(" {count} "), theme.summary()));
        spans.push(Span::styled("─".repeat(rule_width), theme.summary()));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn draw_entry(frame: &mut Frame, context: &RowContext<'_>, index: usize, area: Rect) {
    let app = context.app;
    let theme = context.theme;
    let columns = context.columns;
    let meta_columns = context.meta_columns;
    let now = context.now;

    let Some(entry) = app.entries.get(index) else {
        return;
    };
    let is_cursor = index == app.cursor;
    let selected = app.entry_selected(index);
    let state = entry_state(app, index, entry);
    let base = if is_cursor {
        theme.cursor_row()
    } else if selected {
        theme.multi_row()
    } else {
        Style::default()
    };

    let rail_style = base.patch(theme.rail());
    let marker_style = base.patch(theme.marker());
    let muted_style = base.patch(theme.date());
    let glyph = if entry.is_dir { "▸" } else { "≡" };

    let title_style = if entry.is_dir && !is_cursor {
        if selected {
            base.patch(theme.selected_folder())
        } else {
            base.patch(Style::default().fg(theme.folder))
        }
    } else {
        base
    };
    let glyph_style = if entry.is_dir {
        title_style
    } else if is_cursor {
        base
    } else {
        muted_style
    };
    let is_code = entry.is_code();

    // The cursor owns the first gutter cell. Its glyph fills the second cell
    // unless a selection or clipboard marker is there. A marker also keeps a
    // non-cursor row's first cell, dropping that row's glyph. Code rows use a
    // two-cell `</` glyph: the cursor row borrows one of the two trailing
    // offset cells so titles stay in the same column.
    let mut spans: Vec<Span<'_>> = Vec::with_capacity(10);
    match (is_cursor, state, is_code) {
        (true, Some(marker), _) => {
            spans.push(Span::styled("▌", rail_style));
            spans.push(Span::styled(marker, rail_style));
            spans.push(Span::styled("  ", base));
        }
        (true, None, true) => {
            spans.push(Span::styled("▌", rail_style));
            spans.push(Span::styled("<", glyph_style));
            spans.push(Span::styled("/", glyph_style));
            spans.push(Span::styled(" ", base));
        }
        (true, None, false) => {
            spans.push(Span::styled("▌", rail_style));
            spans.push(Span::styled(glyph, glyph_style));
            spans.push(Span::styled("  ", base));
        }
        (false, Some(marker), _) => {
            spans.push(Span::styled(marker, marker_style));
            spans.push(Span::styled(" ", marker_style));
            spans.push(Span::styled("  ", base));
        }
        (false, None, true) => {
            spans.push(Span::styled("<", glyph_style));
            spans.push(Span::styled("/", glyph_style));
            spans.push(Span::styled("  ", base));
        }
        (false, None, false) => {
            spans.push(Span::styled(glyph, glyph_style));
            spans.push(Span::styled(" ", base));
            spans.push(Span::styled("  ", base));
        }
    }

    if is_cursor {
        let tint = Rect {
            x: area.x.saturating_add(1),
            y: area.y,
            width: area.width.saturating_sub(1),
            height: 1,
        };
        frame.render_widget(Block::default().style(base), tint);
    }

    let meta = row_meta(entry, columns, meta_columns, now);
    let meta_width = meta.as_deref().map_or(0, UnicodeWidthStr::width);
    let meta_gap = if meta.is_some() { 2 } else { 0 };
    let left_width = (area.width as usize).saturating_sub(PREFIX_WIDTH + meta_width + meta_gap);

    let full_title = entry_title(entry);
    let title = text::truncate_right(&full_title, left_width);
    let title_width = UnicodeWidthStr::width(title.as_str());

    let description = if columns.descriptions && entry.is_note() {
        app.note_meta
            .cached(&entry.path)
            .and_then(|meta| meta.description.as_deref())
    } else {
        None
    };
    // A description only gets the space the full title leaves over; it is
    // dropped instead of shortening the title.
    let description = description.and_then(|description| {
        let remaining = left_width.saturating_sub(title_width);
        (title_width == UnicodeWidthStr::width(full_title.as_str()) && remaining > 2)
            .then(|| text::truncate_right(description, remaining - 2))
    });
    let description_gap = if description.is_some() { 2 } else { 0 };
    let description_width = description.as_deref().map_or(0, UnicodeWidthStr::width);
    let used =
        PREFIX_WIDTH + title_width + description_gap + description_width + meta_width + meta_gap;
    let padding = (area.width as usize).saturating_sub(used);
    let secondary_style = if is_cursor { base } else { muted_style };

    spans.push(Span::styled(title, title_style));
    if let Some(description) = description {
        spans.push(Span::styled("  ", base));
        spans.push(Span::styled(description, secondary_style));
    }
    spans.push(Span::styled(" ".repeat(padding + meta_gap), base));
    if let Some(meta) = meta {
        spans.push(Span::styled(meta, secondary_style));
    }

    frame.render_widget(Line::from(spans), area);
}

fn draw_empty(frame: &mut Frame, app: &App, theme: &Theme, area: Rect) {
    let message = if app.code_extensions.is_markdown_only() {
        "no markdown notes here — "
    } else {
        "no notes or code files here — "
    };
    let line = Line::from(vec![
        Span::styled(message, theme.empty()),
        Span::styled("a new note", theme.empty_key()),
        Span::styled(" · ", theme.empty()),
        Span::styled("A new folder", theme.empty_key()),
    ]);
    let row = Rect::new(area.x, area.y + area.height / 2, area.width, 1);
    frame.render_widget(Paragraph::new(line).alignment(Alignment::Center), row);
}

fn entry_state(app: &App, index: usize, entry: &Entry) -> Option<&'static str> {
    if app.clipboard.has(&entry.path) {
        Some(if app.clipboard.cut { "✂" } else { "⧉" })
    } else if app.entry_selected(index) {
        Some("✓")
    } else {
        None
    }
}

fn entry_title(entry: &Entry) -> String {
    if !entry.is_note() {
        return entry.name.clone();
    }

    Path::new(&entry.name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(&entry.name)
        .to_owned()
}

fn row_meta(
    entry: &Entry,
    columns: Columns,
    widths: MetaColumns,
    now: DateTime<Local>,
) -> Option<String> {
    if entry.is_dir {
        if !columns.previews {
            return None;
        }
        let preview = entry.preview.as_ref()?;
        let name = text::truncate_right(&preview.title, widths.preview);
        let name_width = UnicodeWidthStr::width(name.as_str());
        let age = date::label_at(preview.modified, now);
        Some(format!(
            "{}{} · {}",
            " ".repeat(widths.preview.saturating_sub(name_width)),
            name,
            right_aligned(&age, widths.age),
        ))
    } else {
        if !columns.dates {
            return None;
        }
        let age = date::label_at(entry.modified?, now);
        Some(right_aligned(&age, widths.age))
    }
}

fn right_aligned(text: &str, width: usize) -> String {
    let text_width = UnicodeWidthStr::width(text);
    format!("{}{text}", " ".repeat(width.saturating_sub(text_width)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_gates_drop_columns_in_order() {
        let all = Columns::for_width(72);
        assert!(all.descriptions && all.previews && all.dates && all.section_meta);

        let no_descriptions = Columns::for_width(71);
        assert!(!no_descriptions.descriptions);
        assert!(no_descriptions.previews && no_descriptions.dates && no_descriptions.section_meta);

        let no_previews = Columns::for_width(55);
        assert!(!no_previews.descriptions && !no_previews.previews);
        assert!(no_previews.dates && no_previews.section_meta);

        let no_dates = Columns::for_width(43);
        assert!(!no_dates.descriptions && !no_dates.previews && !no_dates.dates);
        assert!(no_dates.section_meta);

        let labels_only = Columns::for_width(31);
        assert!(
            !labels_only.descriptions
                && !labels_only.previews
                && !labels_only.dates
                && !labels_only.section_meta
        );
    }
}
