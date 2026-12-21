//! Full-screen history view state, layout, and key handling.

use std::collections::HashSet;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::{App, Effect};
use crate::history::Commit;

/// Rows reserved for the history header, footer rule, and help row.
pub const HISTORY_CHROME_ROWS: u16 = 3;
/// Width of the timeline gutter: cursor rail, node/guide column, and spacer.
pub const TIMELINE_WIDTH: usize = 3;

/// Minimum width showing the timeline gutter.
const TIMELINE_MIN_WIDTH: u16 = 12;
/// Minimum width showing the full `YYYY-MM-DD HH:MM` date column.
const FULL_DATE_MIN_WIDTH: u16 = 46;
/// Minimum width showing the shortened `YYYY-MM-DD` date column.
const SHORT_DATE_MIN_WIDTH: u16 = 32;
/// Space between the date column and the expansion caret.
const DATE_GAP: usize = 2;
/// Space after the expansion caret before the subject.
const CARET_GAP: usize = 1;

/// Date column format for a terminal width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateMode {
    Full,
    Short,
    None,
}

impl DateMode {
    /// Pick the date column form for `width`, shortening then dropping it.
    pub fn for_width(width: u16) -> Self {
        if width >= FULL_DATE_MIN_WIDTH {
            Self::Full
        } else if width >= SHORT_DATE_MIN_WIDTH {
            Self::Short
        } else {
            Self::None
        }
    }

    /// Local date format string, or `None` when the column is dropped.
    pub fn format(self) -> Option<&'static str> {
        match self {
            Self::Full => Some("%Y-%m-%d %H:%M"),
            Self::Short => Some("%Y-%m-%d"),
            Self::None => None,
        }
    }

    /// Rendered width of the date text.
    pub fn width(self) -> usize {
        match self {
            Self::Full => 16,
            Self::Short => 10,
            Self::None => 0,
        }
    }
}

/// Whether the timeline gutter is shown at `width`.
pub fn timeline_visible(width: u16) -> bool {
    width >= TIMELINE_MIN_WIDTH
}

/// Column where commit subjects and expanded body lines start.
pub fn subject_column(width: u16) -> usize {
    let gutter = if timeline_visible(width) {
        TIMELINE_WIDTH
    } else {
        0
    };
    let date_width = DateMode::for_width(width).width();
    let date_part = if date_width == 0 {
        0
    } else {
        date_width + DATE_GAP
    };
    (gutter + date_part + 1 + CARET_GAP).min(width as usize)
}

/// Loading state of the history view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryState {
    Loading,
    Ready(Vec<Commit>),
    Empty,
    Error(String),
}

/// One rendered line in the history list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryLine {
    /// The date, caret, and subject row for commit `commit`.
    Header { commit: usize },
    /// One wrapped and sanitized body line for commit `commit`.
    Body { commit: usize, text: String },
}

impl HistoryLine {
    /// Commit index this line belongs to.
    pub fn commit(&self) -> usize {
        match self {
            Self::Header { commit } | Self::Body { commit, .. } => *commit,
        }
    }
}

/// Snapshot of the history view: loaded commits, cursor, expansion, and scroll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryView {
    pub state: HistoryState,
    /// Index into the ready commit list.
    pub cursor: usize,
    /// First rendered line shown in the body viewport.
    pub scroll: usize,
    /// Number of rendered body lines that fit on screen.
    pub viewport: usize,
    /// Terminal width used to wrap expanded bodies.
    pub width: u16,
    /// Commit indexes whose message body is expanded.
    pub expanded: HashSet<usize>,
}

impl HistoryView {
    /// Create a new view in the loading state for the given terminal size.
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            state: HistoryState::Loading,
            cursor: 0,
            scroll: 0,
            viewport: height.saturating_sub(HISTORY_CHROME_ROWS) as usize,
            width,
            expanded: HashSet::new(),
        }
    }

    /// Update the layout for a new terminal size and keep the cursor visible.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.width = width;
        self.viewport = height.saturating_sub(HISTORY_CHROME_ROWS) as usize;
        self.ensure_cursor_visible();
    }

    /// Store the loaded commits, starting collapsed at the newest commit.
    pub fn set_loaded(&mut self, commits: Vec<Commit>) {
        self.state = if commits.is_empty() {
            HistoryState::Empty
        } else {
            HistoryState::Ready(commits)
        };
        self.cursor = 0;
        self.scroll = 0;
        self.expanded.clear();
        self.ensure_cursor_visible();
    }

    /// Show a load failure.
    pub fn set_error(&mut self, error: String) {
        self.state = HistoryState::Error(error);
        self.cursor = 0;
        self.scroll = 0;
        self.expanded.clear();
    }

    /// Whether a history load is currently in progress.
    pub fn is_loading(&self) -> bool {
        matches!(self.state, HistoryState::Loading)
    }

    /// One-based cursor position and total commit count.
    pub fn position(&self) -> (usize, usize) {
        match &self.state {
            HistoryState::Ready(commits) if !commits.is_empty() && self.cursor < commits.len() => {
                (self.cursor + 1, commits.len())
            }
            _ => (0, 0),
        }
    }

    /// Commit at the cursor, when history is ready.
    pub fn cursor_commit(&self) -> Option<&Commit> {
        match &self.state {
            HistoryState::Ready(commits) => commits.get(self.cursor),
            _ => None,
        }
    }

    /// Rendered lines for the ready commit list at the current width.
    pub fn lines(&self) -> Vec<HistoryLine> {
        let HistoryState::Ready(commits) = &self.state else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        for (index, commit) in commits.iter().enumerate() {
            lines.push(HistoryLine::Header { commit: index });
            if self.expanded.contains(&index)
                && let Some(body) = commit.body.as_deref()
                && commit.has_body()
            {
                for text in wrap_body(body, self.width) {
                    lines.push(HistoryLine::Body {
                        commit: index,
                        text,
                    });
                }
            }
        }
        lines
    }

    /// Move the cursor down (`delta > 0`) or up by commits.
    pub fn move_cursor_by(&mut self, delta: isize) {
        let count = self.commit_count();
        if count == 0 {
            self.cursor = 0;
            self.scroll = 0;
            return;
        }
        let last = count - 1;
        self.cursor = (self.cursor as isize + delta).clamp(0, last as isize) as usize;
        self.ensure_cursor_visible();
    }

    /// Move down one viewport of rendered lines.
    pub fn page_down(&mut self) {
        if self.viewport == 0 || self.commit_count() == 0 {
            return;
        }
        let (lines, ranges) = self.layout();
        let total = lines.len();
        if total == 0 {
            return;
        }
        let max_scroll = total.saturating_sub(self.viewport);
        let base = ranges[self.cursor].0.max(self.scroll);
        let target = base
            .saturating_add(self.viewport)
            .min(total.saturating_sub(1));
        let target_commit = commit_at_line(&ranges, target);
        if target_commit == self.cursor {
            self.scroll = (self.scroll.saturating_add(self.viewport)).min(max_scroll);
        } else {
            self.cursor = target_commit;
            self.ensure_cursor_visible();
        }
    }

    /// Move up one viewport of rendered lines.
    pub fn page_up(&mut self) {
        if self.viewport == 0 || self.commit_count() == 0 {
            return;
        }
        let (_lines, ranges) = self.layout();
        if ranges.is_empty() {
            return;
        }
        let start = ranges[self.cursor].0;
        let target = start.saturating_sub(self.viewport);
        let target_commit = commit_at_line(&ranges, target);
        if target_commit == self.cursor {
            self.scroll = self.scroll.saturating_sub(self.viewport);
        } else {
            self.cursor = target_commit;
            self.ensure_cursor_visible();
        }
    }

    /// Jump to the newest commit.
    pub fn top(&mut self) {
        self.cursor = 0;
        self.scroll = 0;
        self.ensure_cursor_visible();
    }

    /// Jump to the oldest commit.
    pub fn bottom(&mut self) {
        let count = self.commit_count();
        if count == 0 {
            self.cursor = 0;
            self.scroll = 0;
            return;
        }
        self.cursor = count - 1;
        self.ensure_cursor_visible();
    }

    /// Toggle the cursor commit's message body.
    pub fn toggle_cursor(&mut self) {
        let Some(index) = self.cursor_with_body() else {
            return;
        };
        if !self.expanded.remove(&index) {
            self.expanded.insert(index);
        }
        self.ensure_cursor_visible();
    }

    /// Expand the cursor commit's message body.
    pub fn expand_cursor(&mut self) {
        let Some(index) = self.cursor_with_body() else {
            return;
        };
        self.expanded.insert(index);
        self.ensure_cursor_visible();
    }

    /// Collapse the cursor commit's message body.
    pub fn collapse_cursor(&mut self) {
        let Some(index) = self.cursor_with_body() else {
            return;
        };
        self.expanded.remove(&index);
        self.ensure_cursor_visible();
    }

    fn commit_count(&self) -> usize {
        match &self.state {
            HistoryState::Ready(commits) => commits.len(),
            _ => 0,
        }
    }

    fn cursor_with_body(&self) -> Option<usize> {
        let HistoryState::Ready(commits) = &self.state else {
            return None;
        };
        let commit = commits.get(self.cursor)?;
        commit.has_body().then_some(self.cursor)
    }

    fn layout(&self) -> (Vec<HistoryLine>, Vec<(usize, usize)>) {
        let lines = self.lines();
        let mut ranges = vec![(0, 0); self.commit_count()];
        let mut index = 0;
        while index < lines.len() {
            let commit = lines[index].commit();
            let start = index;
            index += 1;
            while index < lines.len() && lines[index].commit() == commit {
                index += 1;
            }
            if commit < ranges.len() {
                ranges[commit] = (start, index);
            }
        }
        (lines, ranges)
    }

    fn ensure_cursor_visible(&mut self) {
        let count = self.commit_count();
        if count == 0 {
            self.cursor = 0;
            self.scroll = 0;
            return;
        }
        self.cursor = self.cursor.min(count - 1);
        if self.viewport == 0 {
            self.scroll = 0;
            return;
        }
        let (lines, ranges) = self.layout();
        let start = ranges[self.cursor].0;
        let max_scroll = lines.len().saturating_sub(self.viewport);
        if start < self.scroll {
            self.scroll = start;
        } else if start >= self.scroll + self.viewport {
            self.scroll = start + 1 - self.viewport;
        }
        self.scroll = self.scroll.min(max_scroll);
    }
}

fn commit_at_line(ranges: &[(usize, usize)], line: usize) -> usize {
    ranges
        .iter()
        .position(|&(start, end)| line >= start && line < end)
        .unwrap_or_else(|| ranges.len().saturating_sub(1))
}

fn wrap_body(body: &str, width: u16) -> Vec<String> {
    let available = (width as usize).saturating_sub(subject_column(width));
    if available == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for line in body.split('\n') {
        if line.is_empty() {
            lines.push(String::new());
        } else {
            lines.extend(wrap_line(line, available));
        }
    }
    lines
}

/// Wrap one logical line at spaces while preserving long unbroken words.
fn wrap_line(line: &str, max_width: usize) -> Vec<String> {
    if max_width == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_width = 0usize;
    let mut last_space = None;

    for grapheme in line.graphemes(true) {
        let grapheme_width = grapheme.width();
        if grapheme == " " {
            if current_width == 0 && !lines.is_empty() {
                continue;
            }
            if current_width + grapheme_width > max_width {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                current_width = 0;
                last_space = None;
                continue;
            }
            current.push(' ');
            current_width += grapheme_width;
            last_space = Some(current.len() - 1);
            continue;
        }

        if current_width + grapheme_width > max_width && current_width > 0 {
            if let Some(position) = last_space {
                let tail = current[position + 1..].to_owned();
                let head = current[..position].trim_end_matches(' ').to_owned();
                if !head.is_empty() {
                    lines.push(head);
                }
                current = tail;
                current_width = UnicodeWidthStr::width(current.as_str());
                last_space = None;
            }
            if current_width + grapheme_width > max_width && current_width > 0 {
                lines.push(std::mem::take(&mut current));
                current_width = 0;
            }
        }

        current.push_str(grapheme);
        current_width += grapheme_width;
    }

    let current = current.trim_end_matches(' ').to_owned();
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}

impl App {
    /// Open the history view over the browser and request a fresh load.
    pub(super) fn open_history(&mut self) -> Vec<Effect> {
        self.history = Some(HistoryView::new(self.terminal_width, self.terminal_height));
        vec![Effect::LoadHistory {
            path: self.root.clone(),
        }]
    }

    /// Route keys while the history view is open.
    pub(super) fn handle_history_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return Vec::new();
        }

        match key.code {
            KeyCode::Char('t') | KeyCode::Esc | KeyCode::Char('q') => {
                self.history = None;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if let Some(history) = self.history.as_mut() {
                    history.move_cursor_by(1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if let Some(history) = self.history.as_mut() {
                    history.move_cursor_by(-1);
                }
            }
            KeyCode::PageDown => {
                if let Some(history) = self.history.as_mut() {
                    history.page_down();
                }
            }
            KeyCode::PageUp => {
                if let Some(history) = self.history.as_mut() {
                    history.page_up();
                }
            }
            KeyCode::Char('g') | KeyCode::Home => {
                if let Some(history) = self.history.as_mut() {
                    history.top();
                }
            }
            KeyCode::Char('G') | KeyCode::End => {
                if let Some(history) = self.history.as_mut() {
                    history.bottom();
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(history) = self.history.as_mut() {
                    history.toggle_cursor();
                }
            }
            KeyCode::Char('l') | KeyCode::Right => {
                if let Some(history) = self.history.as_mut() {
                    history.expand_cursor();
                }
            }
            KeyCode::Char('h') | KeyCode::Left => {
                if let Some(history) = self.history.as_mut() {
                    history.collapse_cursor();
                }
            }
            _ => {}
        }
        Vec::new()
    }

    pub(super) fn apply_history_loaded(&mut self, commits: Vec<Commit>) {
        if let Some(history) = self.history.as_mut() {
            history.set_loaded(commits);
        }
    }

    pub(super) fn apply_history_failed(&mut self, error: String) {
        if let Some(history) = self.history.as_mut() {
            history.set_error(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_text_at_spaces_and_splits_long_words() {
        assert_eq!(wrap_line("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap_line("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(wrap_line("short", 10), ["short"]);
        assert_eq!(wrap_line("", 10), [""]);
        assert!(wrap_line("anything", 0).is_empty());
    }

    #[test]
    fn subject_column_accounts_for_timeline_and_date_columns() {
        assert!(!timeline_visible(11));
        assert!(timeline_visible(12));
        assert_eq!(DateMode::for_width(80), DateMode::Full);
        assert_eq!(DateMode::for_width(45), DateMode::Short);
        assert_eq!(DateMode::for_width(31), DateMode::None);
        assert_eq!(subject_column(80), TIMELINE_WIDTH + 16 + DATE_GAP + 2);
        assert_eq!(subject_column(40), TIMELINE_WIDTH + 10 + DATE_GAP + 2);
        assert_eq!(subject_column(24), TIMELINE_WIDTH + 2);
        assert_eq!(subject_column(11), 2);
    }

    #[test]
    fn body_wrapping_preserves_blank_lines_and_indent_width() {
        let lines = wrap_body("one two\n\nthree", 15);

        assert_eq!(lines, ["one two", "", "three"]);
        assert!(wrap_body("text", 2).is_empty());
    }
}
