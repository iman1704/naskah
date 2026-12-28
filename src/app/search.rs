//! Full-screen vault search view state and key handling.

use std::path::PathBuf;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::prompt::{EditAction, edit_action, next_boundary, prev_boundary, word_left, word_right};
use super::{App, Effect};
use crate::search::{BestHit, RefreshOutcome, SearchResult, Snapshot};

/// Rows reserved for the search header, query row, footer rule, and help row.
pub const SEARCH_CHROME_ROWS: u16 = 4;

/// Snapshot and interactive state of the full-screen search view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchView {
    /// Current query text.
    pub query: String,
    /// Byte cursor into `query`, always on a character boundary.
    pub query_cursor: usize,
    /// Shared process-local snapshot of the vault, retained across opens.
    pub snapshot: Arc<Snapshot>,
    /// Ranked results for the current trimmed query.
    pub results: Vec<SearchResult>,
    /// Index into `results` for the result cursor.
    pub cursor: usize,
    /// First result row shown in the body viewport.
    pub scroll: usize,
    /// Number of result rows that fit in the body viewport.
    pub viewport: usize,
    /// Current terminal width.
    pub width: u16,
    /// Identifies the background body build that belongs to this view.
    pub request_id: u64,
    /// Whether the full-body snapshot is still loading in the background.
    pub body_pending: bool,
}

impl SearchView {
    /// Create an empty search view over `snapshot` for the terminal size.
    pub fn new(snapshot: Snapshot, width: u16, height: u16) -> Self {
        Self::new_shared(Arc::new(snapshot), width, height)
    }

    /// Create an empty search view over a shared snapshot without cloning it.
    pub fn new_shared(snapshot: Arc<Snapshot>, width: u16, height: u16) -> Self {
        Self {
            query: String::new(),
            query_cursor: 0,
            snapshot,
            results: Vec::new(),
            cursor: 0,
            scroll: 0,
            viewport: height.saturating_sub(SEARCH_CHROME_ROWS) as usize,
            width,
            request_id: 0,
            body_pending: false,
        }
    }

    /// Create a search view while the background full-body snapshot loads.
    pub fn loading(snapshot: Snapshot, width: u16, height: u16, request_id: u64) -> Self {
        Self::loading_shared(Arc::new(snapshot), width, height, request_id)
    }

    /// Create a loading search view over a shared metadata snapshot.
    pub fn loading_shared(
        snapshot: Arc<Snapshot>,
        width: u16,
        height: u16,
        request_id: u64,
    ) -> Self {
        let mut view = Self::new_shared(snapshot, width, height);
        view.request_id = request_id;
        view.body_pending = true;
        view
    }

    /// Replace the snapshot without losing the cursor's selected result.
    pub fn replace_snapshot(&mut self, snapshot: Snapshot, body_pending: bool) {
        self.replace_snapshot_shared(Arc::new(snapshot), body_pending);
    }

    /// Replace the snapshot with a shared one without cloning the vault.
    pub fn replace_snapshot_shared(&mut self, snapshot: Arc<Snapshot>, body_pending: bool) {
        let selected = self.cursor_result().map(|result| result.relative.clone());
        self.snapshot = snapshot;
        self.body_pending = body_pending;
        self.refresh_results();
        if let Some(selected) = selected
            && let Some(index) = self
                .results
                .iter()
                .position(|result| result.relative == selected)
        {
            self.cursor = index;
            self.ensure_cursor_visible();
        }
    }

    /// Update the layout for a new terminal size and keep the cursor visible.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.width = width;
        self.viewport = height.saturating_sub(SEARCH_CHROME_ROWS) as usize;
        self.ensure_cursor_visible();
    }

    /// Whether the query is empty or whitespace-only (hint state).
    pub fn is_hint(&self) -> bool {
        self.query.trim().is_empty()
    }

    /// One-based result cursor position and total result count.
    pub fn position(&self) -> (usize, usize) {
        if self.results.is_empty() || self.cursor >= self.results.len() {
            (0, 0)
        } else {
            (self.cursor + 1, self.results.len())
        }
    }

    /// Result under the cursor, when any.
    pub fn cursor_result(&self) -> Option<&SearchResult> {
        self.results.get(self.cursor)
    }

    /// Insert a character at the query cursor and re-score.
    pub fn insert_char(&mut self, character: char) {
        self.query.insert(self.query_cursor, character);
        self.query_cursor += character.len_utf8();
        self.refresh_results();
    }

    /// Delete the character before the query cursor and re-score.
    pub fn backspace(&mut self) {
        let previous = prev_boundary(&self.query, self.query_cursor);
        if previous == self.query_cursor {
            return;
        }
        self.query.drain(previous..self.query_cursor);
        self.query_cursor = previous;
        self.refresh_results();
    }

    /// Delete the character at the query cursor and re-score.
    pub fn delete(&mut self) {
        let next = next_boundary(&self.query, self.query_cursor);
        if next == self.query_cursor {
            return;
        }
        self.query.drain(self.query_cursor..next);
        self.refresh_results();
    }

    /// Delete the word before the query cursor and re-score.
    pub fn delete_word_backward(&mut self) {
        let previous = word_left(&self.query, self.query_cursor);
        if previous == self.query_cursor {
            return;
        }
        self.query.drain(previous..self.query_cursor);
        self.query_cursor = previous;
        self.refresh_results();
    }

    /// Delete the word after the query cursor and re-score.
    pub fn delete_word_forward(&mut self) {
        let next = word_right(&self.query, self.query_cursor);
        if next == self.query_cursor {
            return;
        }
        self.query.drain(self.query_cursor..next);
        self.refresh_results();
    }

    /// Delete from the query cursor to the start of the query and re-score.
    pub fn delete_to_start(&mut self) {
        if self.query_cursor == 0 {
            return;
        }
        self.query.drain(..self.query_cursor);
        self.query_cursor = 0;
        self.refresh_results();
    }

    /// Delete from the query cursor to the end of the query and re-score.
    pub fn delete_to_end(&mut self) {
        if self.query_cursor == self.query.len() {
            return;
        }
        self.query.truncate(self.query_cursor);
        self.refresh_results();
    }

    /// Move the query cursor one character left.
    pub fn move_query_left(&mut self) {
        if self.query_cursor > 0 {
            self.query_cursor = prev_boundary(&self.query, self.query_cursor);
        }
    }

    /// Move the query cursor one character right.
    pub fn move_query_right(&mut self) {
        if self.query_cursor < self.query.len() {
            self.query_cursor = next_boundary(&self.query, self.query_cursor);
        }
    }

    /// Move the query cursor to the start of the previous word.
    pub fn move_query_word_left(&mut self) {
        self.query_cursor = word_left(&self.query, self.query_cursor);
    }

    /// Move the query cursor to the end of the next word.
    pub fn move_query_word_right(&mut self) {
        self.query_cursor = word_right(&self.query, self.query_cursor);
    }

    /// Apply one shared text-editing action to the query, re-scoring when the
    /// text changed.
    fn apply_edit_action(&mut self, action: EditAction) {
        match action {
            EditAction::Insert(character) => self.insert_char(character),
            EditAction::Backspace => self.backspace(),
            EditAction::Delete => self.delete(),
            EditAction::DeleteWordBackward => self.delete_word_backward(),
            EditAction::DeleteWordForward => self.delete_word_forward(),
            EditAction::DeleteToStart => self.delete_to_start(),
            EditAction::DeleteToEnd => self.delete_to_end(),
            EditAction::MoveLeft => self.move_query_left(),
            EditAction::MoveRight => self.move_query_right(),
            EditAction::MoveWordLeft => self.move_query_word_left(),
            EditAction::MoveWordRight => self.move_query_word_right(),
            EditAction::MoveStart => self.query_home(),
            EditAction::MoveEnd => self.query_end(),
        }
    }

    /// Move the query cursor to the start of the query.
    pub fn query_home(&mut self) {
        self.query_cursor = 0;
    }

    /// Move the query cursor to the end of the query.
    pub fn query_end(&mut self) {
        self.query_cursor = self.query.len();
    }

    /// Re-score the snapshot after a query change, resetting the result cursor.
    fn refresh_results(&mut self) {
        self.results = if self.is_hint() {
            Vec::new()
        } else {
            self.snapshot.search(&self.query)
        };
        self.cursor = 0;
        self.scroll = 0;
        self.ensure_cursor_visible();
    }

    /// Move the result cursor down (`delta > 0`) or up by results.
    pub fn move_cursor_by(&mut self, delta: isize) {
        if self.results.is_empty() {
            self.cursor = 0;
            self.scroll = 0;
            return;
        }
        let last = self.results.len() - 1;
        self.cursor = (self.cursor as isize + delta).clamp(0, last as isize) as usize;
        self.ensure_cursor_visible();
    }

    /// Move the result cursor down one viewport of results.
    pub fn page_down(&mut self) {
        if self.results.is_empty() || self.viewport == 0 {
            return;
        }
        self.cursor = (self.cursor + self.viewport).min(self.results.len() - 1);
        self.ensure_cursor_visible();
    }

    /// Move the result cursor up one viewport of results.
    pub fn page_up(&mut self) {
        if self.results.is_empty() || self.viewport == 0 {
            return;
        }
        self.cursor = self.cursor.saturating_sub(self.viewport);
        self.ensure_cursor_visible();
    }

    /// Keep the result cursor inside the visible window, including on resize.
    pub fn ensure_cursor_visible(&mut self) {
        let count = self.results.len();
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
        if self.cursor < self.scroll {
            self.scroll = self.cursor;
        } else if self.cursor >= self.scroll + self.viewport {
            self.scroll = self.cursor + 1 - self.viewport;
        }
        let max_scroll = count.saturating_sub(self.viewport);
        self.scroll = self.scroll.min(max_scroll);
    }
}

impl App {
    /// Eagerly start building the retained search snapshot in the background.
    ///
    /// The binary calls this after configuring code extensions so the first
    /// search open finds the snapshot ready instead of waiting for a scan.
    pub fn start_search_index(&mut self) {
        if self.search_index.is_some() || self.search_index_pending {
            return;
        }
        self.request_search_rebuild();
    }

    pub(super) fn request_search_rebuild(&mut self) {
        self.search_request = self.search_request.wrapping_add(1);
        self.search_index_pending = true;
        self.pending_effects.push(Effect::BuildSearch {
            root: self.root.clone(),
            code: self.code_extensions.clone(),
            respect_gitignore: self.respect_gitignore,
            request_id: self.search_request,
        });
    }

    /// Queue or apply a watcher/editor change to the retained search snapshot.
    pub(super) fn refresh_search_paths(&mut self, paths: &[PathBuf], rescan: bool) {
        if self.search.is_some() || (self.search_index_pending && self.search_index.is_none()) {
            if rescan {
                self.search_index_dirty_rescan = true;
            } else {
                self.search_index_dirty_paths.extend(paths.iter().cloned());
            }
            return;
        }
        self.apply_search_refresh(paths, rescan);
    }

    fn apply_search_refresh(&mut self, paths: &[PathBuf], rescan: bool) {
        if self.search_index.is_none() && self.search_index_pending {
            if rescan {
                self.search_index_dirty_rescan = true;
            } else {
                self.search_index_dirty_paths.extend(paths.iter().cloned());
            }
            return;
        }
        if rescan {
            if self.search_index.is_some() {
                self.request_search_rebuild();
            }
            return;
        }
        let Some(index) = self.search_index.as_mut() else {
            return;
        };
        let Some(snapshot) = Arc::get_mut(index) else {
            self.search_index_dirty_paths.extend(paths.iter().cloned());
            return;
        };
        if snapshot.refresh_paths_filtered(
            &self.root,
            paths,
            &self.code_extensions,
            self.respect_gitignore,
        ) == RefreshOutcome::NeedsRescan
        {
            self.request_search_rebuild();
        }
    }

    fn flush_search_dirty(&mut self) {
        if !self.search_index_dirty_rescan && self.search_index_dirty_paths.is_empty() {
            return;
        }
        let rescan = std::mem::take(&mut self.search_index_dirty_rescan);
        let paths = std::mem::take(&mut self.search_index_dirty_paths);
        self.apply_search_refresh(&paths, rescan);
    }

    fn close_search(&mut self) {
        self.search = None;
        self.flush_search_dirty();
    }

    /// Open search instantly from the retained snapshot, or show metadata while
    /// the background full scan finishes when no snapshot is ready yet.
    pub(super) fn open_search(&mut self) -> Vec<Effect> {
        self.flush_search_dirty();
        if let Some(snapshot) = &self.search_index {
            self.search = Some(SearchView::new_shared(
                Arc::clone(snapshot),
                self.terminal_width,
                self.terminal_height,
            ));
            return Vec::new();
        }
        if !self.search_index_pending {
            self.request_search_rebuild();
        }
        let snapshot = if self.index_ready {
            Snapshot::from_index(&self.index)
        } else {
            Snapshot::empty()
        };
        self.search = Some(SearchView::loading_shared(
            Arc::new(snapshot),
            self.terminal_width,
            self.terminal_height,
            self.search_request,
        ));
        Vec::new()
    }

    /// Route keys while the search view is open.
    pub(super) fn handle_search_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return Vec::new();
        }

        if let Some(action) = edit_action(&key) {
            if let Some(search) = self.search.as_mut() {
                search.apply_edit_action(action);
            }
            return Vec::new();
        }

        match key.code {
            KeyCode::Esc => {
                self.close_search();
            }
            KeyCode::Enter => {
                self.open_search_result();
            }
            KeyCode::Down => {
                if let Some(search) = self.search.as_mut() {
                    search.move_cursor_by(1);
                }
            }
            KeyCode::Up => {
                if let Some(search) = self.search.as_mut() {
                    search.move_cursor_by(-1);
                }
            }
            KeyCode::PageDown => {
                if let Some(search) = self.search.as_mut() {
                    search.page_down();
                }
            }
            KeyCode::PageUp => {
                if let Some(search) = self.search.as_mut() {
                    search.page_up();
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Close search and open the cursor result: code files in the code
    /// viewer at the top, notes in the reader at their best hit.
    fn open_search_result(&mut self) {
        let Some(result) = self
            .search
            .as_ref()
            .and_then(|search| search.cursor_result().cloned())
        else {
            return;
        };
        self.close_search();
        let path = self.root.join(&result.relative);
        if result.is_code {
            self.open_code(&path);
            return;
        }
        self.open_reader(&path);
        let Some(reader) = self.reader.as_mut() else {
            return;
        };
        match result.best_hit {
            BestHit::Title | BestHit::Path | BestHit::Description => reader.top(),
            BestHit::Heading { text, occurrence } => {
                let _ = reader.scroll_to_heading(&text, occurrence);
            }
            BestHit::Body { text, .. } => {
                let _ = reader.scroll_to_line_containing(&text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_editing_keeps_char_boundaries_and_handles_unicode() {
        let mut view =
            SearchView::new(Snapshot::scan(std::path::Path::new("/nonexistent")), 80, 24);
        view.insert_char('é');
        view.insert_char('x');
        assert_eq!(view.query, "éx");
        assert_eq!(view.query_cursor, "éx".len());
        view.move_query_left();
        assert_eq!(view.query_cursor, "é".len());
        view.insert_char('a');
        assert_eq!(view.query, "éax");
        view.backspace();
        assert_eq!(view.query, "éx");
        view.query_home();
        view.delete();
        assert_eq!(view.query, "x");
        assert_eq!(view.query_cursor, 0);
        view.query_end();
        assert_eq!(view.query_cursor, 1);
    }

    #[test]
    fn word_and_line_editing_handles_unicode_whitespace() {
        let mut view =
            SearchView::new(Snapshot::scan(std::path::Path::new("/nonexistent")), 80, 24);
        for character in "café naïve  two".chars() {
            view.insert_char(character);
        }
        view.delete_word_backward();
        assert_eq!(view.query, "café naïve  ");
        assert_eq!(view.query_cursor, "café naïve  ".len());
        view.move_query_word_left();
        assert_eq!(view.query_cursor, "café ".len());
        view.delete_word_backward();
        assert_eq!(view.query, "naïve  ");
        assert_eq!(view.query_cursor, 0);
        view.delete_word_forward();
        assert_eq!(view.query, "  ");
        view.insert_char('x');
        view.delete_to_start();
        assert_eq!(view.query, "  ");
        view.insert_char('y');
        view.delete_to_end();
        assert_eq!(view.query, "y");
    }

    #[test]
    fn cursor_scroll_stays_visible() {
        let mut view = SearchView::new(Snapshot::scan(std::path::Path::new("/nonexistent")), 80, 8);
        // SEARCH_CHROME_ROWS = 4 gives a 4-row viewport.
        assert_eq!(view.viewport, 4);
        view.results = (0..10)
            .map(|index| SearchResult {
                relative: std::path::PathBuf::from(format!("{index}.md")),
                path: format!("{index}.md"),
                title: format!("{index}"),
                title_match: None,
                path_match: None,
                is_code: false,
                snippet: Default::default(),
                best_hit: BestHit::Title,
                score: 1,
            })
            .collect();
        view.ensure_cursor_visible();
        view.page_down();
        assert_eq!(view.cursor, 4);
        assert_eq!(view.scroll, 1);
        view.page_down();
        assert_eq!(view.cursor, 8);
        assert_eq!(view.scroll, 5);
        view.page_up();
        assert_eq!(view.cursor, 4);
        assert_eq!(view.scroll, 4);
        view.resize(80, 6);
        assert_eq!(view.viewport, 2);
        assert_eq!(view.scroll, 4);
        view.move_cursor_by(-10);
        assert_eq!(view.cursor, 0);
        assert_eq!(view.scroll, 0);
    }
}
