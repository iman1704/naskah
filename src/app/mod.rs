//! Application state and the `Msg`/`Effect` update loop.

pub mod clipboard;
mod code_search;
mod history;
mod links;
pub mod message;
mod prompt;
mod reader_search;
pub mod refresh;
mod search;
mod selection;

mod update;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::browser::{CodeExtensions, Entry};
use crate::code::{self, CodeViewer};
use crate::images::ImageStore;
use crate::links::NoteIndex;
use crate::note_meta::NoteMetaCache;
use crate::reader::{self, ImagePicker, Reader};
use crate::search::Snapshot;
use crate::ui::theme::Theme;
use crate::zellij_images::DEFAULT_CELL;

pub use clipboard::Clipboard;
pub use history::{
    DateMode, HISTORY_CHROME_ROWS, HistoryLine, HistoryState, HistoryView, TIMELINE_WIDTH,
    subject_column, timeline_visible,
};
pub use links::{LinkChooser, LinkChooserView, PendingLinkCreate, ReaderLinkView, ReaderPosition};
pub use message::{Effect, Msg};
pub use prompt::{Confirm, Prompt, PromptKind};
pub use search::{SEARCH_CHROME_ROWS, SearchView};

/// Help-row state for the inline search prompts in the reader and code
/// viewer: the query prompt while editing, or the confirmed position counter
/// once the query is confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSearchView {
    /// Query prompt being edited. `cursor` is a byte index into `query`,
    /// always on a character boundary, for block-cursor rendering.
    Editing { query: String, cursor: usize },
    /// Confirmed search. `position` is the one-based current match (0 when
    /// there are no matches) out of `total` matches.
    Confirmed {
        query: String,
        position: usize,
        total: usize,
    },
}

/// Reader-facing name for [`InlineSearchView`].
pub type ReaderSearchView = InlineSearchView;
/// Code-viewer-facing name for [`InlineSearchView`].
pub type CodeSearchView = InlineSearchView;

/// Rows reserved for the header, message line, footer rule, context line, and help line.
pub const CHROME_ROWS: u16 = 5;

/// A labeled group in the browser list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Folders,
    Notes,
    Files,
}

impl Section {
    /// Uppercase label shown above the section.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Folders => "FOLDERS",
            Self::Notes => "NOTES",
            Self::Files => "FILES",
        }
    }
}

/// One rendered row of the browser list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListRow {
    Section(Section),
    Gap,
    Entry(usize),
}

/// A go-to-line gutter highlight for the code viewer: the resolved
/// one-based target line and the instant it expires. Kept private in `App`;
/// the UI reads the line through `App::code_line_highlight`.
#[derive(Debug, Clone, Copy)]
struct CodeLineHighlight {
    /// Resolved one-based target line of the confirmed `<n>g` jump.
    line: usize,
    /// When the highlight stops showing and the normal gutter returns.
    deadline: Instant,
}

/// The browser and reader UI state.
#[derive(Debug)]
pub struct App {
    /// Root directory the browser is confined to.
    pub root: PathBuf,
    /// Directory currently being browsed (always `root` or one of its descendants).
    pub notes_dir: PathBuf,
    /// Sorted entries for the current directory.
    pub entries: Vec<Entry>,
    /// Metadata loaded for notes that have been visible in the list viewport.
    pub note_meta: NoteMetaCache,
    /// Index into `entries`.
    pub cursor: usize,
    /// First rendered list row shown in the viewport.
    pub scroll: usize,
    /// Number of list rows the viewport can show.
    pub viewport: usize,
    /// Current terminal width, used to reflow the reader.
    pub terminal_width: u16,
    /// Current terminal height, used to size the reader.
    pub terminal_height: u16,
    /// The note open in the reader, or `None` while browsing.
    pub reader: Option<Reader>,
    /// The code or text file open in the read-only code viewer.
    pub code_view: Option<CodeViewer>,
    /// Non-markdown extensions listed in `FILES`; empty is markdown-only.
    pub code_extensions: CodeExtensions,
    /// Whether the code viewer shows line numbers for code/text files; the
    /// Markdown reader is unaffected. Defaults to `true` in `App::new`; the
    /// binary assigns it from `Config::code_line_numbers`.
    pub code_line_numbers: bool,
    /// Config file used to persist browser filter changes, when known.
    pub config_path: Option<PathBuf>,
    /// Whether `.gitignore` files under `root` hide entries from the browser,
    /// folder scans, and search.
    pub respect_gitignore: bool,
    /// The full-screen commit history view, when open.
    pub history: Option<HistoryView>,
    /// The full-screen vault search view, when open.
    pub search: Option<SearchView>,
    /// In-memory link index for the vault root.
    pub index: NoteIndex,
    /// Whether `[[wikilinks]]` are indexed and rendered.
    pub wikilinks: bool,
    /// Notes visited before the current reader position.
    pub reader_history: Vec<ReaderPosition>,
    /// Notes visited after the current reader position (the `l` stack).
    pub reader_forward_history: Vec<ReaderPosition>,
    /// Digits typed in the reader for numbered link navigation.
    pub link_entry: Option<String>,
    /// Ambiguous-link chooser, when open.
    pub link_chooser: Option<LinkChooser>,
    /// Unresolved-link creation confirmation, when open.
    pub link_create: Option<PendingLinkCreate>,
    /// Transient reader link message, such as `no link 4`.
    pub link_notice: Option<String>,
    /// Byte cursor into the reader search query while its prompt is being
    /// edited, always on a character boundary. Reset when a search starts,
    /// confirms, cancels, clears, or the reader closes or opens a note; the
    /// query and matches themselves live in the open `Reader`.
    pub reader_search_cursor: usize,
    /// Byte cursor into the code viewer search query while its prompt is being
    /// edited, always on a character boundary. Reset when a search starts,
    /// confirms, cancels, clears, or the viewer closes or opens a file; the
    /// query and matches themselves live in the open `CodeViewer`.
    pub code_search_cursor: usize,
    /// Digits typed in the code viewer for go-to-line navigation (`<n>g`);
    /// `None` when no number is pending. Separate from the reader's
    /// `link_entry`; reset whenever the viewer closes or another file opens.
    pub code_line_entry: Option<String>,
    /// Transient gutter highlight set by a confirmed lowercase `<n>g`
    /// go-to-line jump: its resolved target line and 3-second deadline.
    /// Private behind `code_line_highlight()`; set only by `<n>g` (never by
    /// `<n>G`, standalone `g`/`G`/Home/End, or scrolling) and cleared when
    /// the viewer closes or another code file opens or fails to open.
    code_line_highlight_state: Option<CodeLineHighlight>,
    /// Process-wide image store the reader prefetches through. The event loop
    /// drains its completions and refreshes the open reader.
    pub images: ImageStore,
    /// Shared Kitty image picker for the reader, detected once at startup.
    /// `None` keeps the text fallback (unsupported terminals).
    pub image_picker: Option<ImagePicker>,
    /// Whether the reader paints images itself for Zellij, whose Kitty
    /// support does not resolve unicode placeholders.
    pub zellij_painter: bool,
    /// Terminal cell size in pixels for the Zellij painter.
    pub zellij_cell: (u16, u16),
    /// Image ids transmitted by the last Zellij paint, deleted before the
    /// next paint or when the reader closes.
    pub zellij_ids: Vec<u32>,
    /// Transient operation status shown in the footer context row.
    pub status: Option<String>,
    /// Error shown in the row under the header.
    pub error: Option<String>,
    /// Selected entry paths (`Space` or a committed visual range).
    pub selection: HashSet<PathBuf>,
    /// Whether a `v` visual range is active.
    pub visual: bool,
    /// Cursor index where the visual range started.
    pub anchor: usize,
    /// Entries queued by copy (`y`) or cut (`x`).
    pub clipboard: Clipboard,
    /// Active status-row input for new notes, folders, and renames.
    pub prompt: Option<Prompt>,
    /// Entries waiting for a trash confirmation.
    pub confirm: Option<Confirm>,
    /// Whether the help overlay is open.
    pub help_visible: bool,
    /// Active color theme for the browser, reader chrome, and overlays.
    pub theme: Theme,
    /// The last watcher or refresh failure, shown in the message row while
    /// the last good listing stays on screen. Cleared by the next successful
    /// refresh or navigation.
    pub watcher_error: Option<String>,
    /// Set when the event loop should exit.
    pub should_quit: bool,
    /// Whether the link index has been fully scanned at least once.
    pub index_ready: bool,
    /// Paths with a background metadata load in flight.
    pub meta_pending: HashSet<PathBuf>,
    /// Directory whose folder scans are in flight; scans are tokened by it.
    pub pending_scan_dir: Option<PathBuf>,
    /// Folders of the current listing still awaiting a background scan.
    pub pending_folders: HashSet<PathBuf>,
    /// Effects queued while no update was running (deferred loads).
    pub pending_effects: Vec<crate::app::Effect>,
    /// Whether a background index build is in flight.
    pub index_pending: bool,
    /// Whether the terminal image probe has completed (picker may still be
    /// `None` for text-fallback terminals). Readers opened before this show
    /// alt text only; the event loop re-opens them once the probe lands.
    pub picker_ready: bool,
    /// Last search request id; background snapshots for older ids are ignored.
    pub search_request: u64,
    /// Retained full search snapshot, kept in memory for the whole session.
    pub search_index: Option<Arc<Snapshot>>,
    /// Whether a background search snapshot build is in flight.
    pub search_index_pending: bool,
    /// Vault paths changed while the search view was open or a build was pending.
    search_index_dirty_paths: Vec<PathBuf>,
    /// A full search rescan is needed once the current view closes/build lands.
    search_index_dirty_rescan: bool,
}

impl App {
    /// Create a browser for `notes_dir` with an initial listing.
    pub fn new(notes_dir: PathBuf, entries: Vec<Entry>) -> Self {
        // Deferred: the full index is built off the critical path and
        // delivered via Msg::IndexLoaded; an empty placeholder keeps link
        // calls safe (they no-op until ready).
        let index = NoteIndex::empty(&notes_dir, true);
        Self {
            root: notes_dir.clone(),
            notes_dir,
            entries,
            note_meta: NoteMetaCache::new(),
            cursor: 0,
            scroll: 0,
            viewport: 0,
            terminal_width: 80,
            terminal_height: 24,
            reader: None,
            code_view: None,
            code_extensions: CodeExtensions::markdown_only(),
            code_line_numbers: true,
            config_path: None,
            respect_gitignore: false,
            history: None,
            search: None,
            index,
            wikilinks: true,
            reader_history: Vec::new(),
            reader_forward_history: Vec::new(),
            link_entry: None,
            link_chooser: None,
            link_create: None,
            link_notice: None,
            reader_search_cursor: 0,
            code_search_cursor: 0,
            code_line_entry: None,
            code_line_highlight_state: None,
            images: ImageStore::shared(),
            image_picker: None,
            zellij_painter: false,
            zellij_cell: DEFAULT_CELL,
            zellij_ids: Vec::new(),
            status: None,
            error: None,
            selection: HashSet::new(),
            visual: false,
            anchor: 0,
            clipboard: Clipboard::default(),
            prompt: None,
            confirm: None,
            help_visible: false,
            theme: Theme::default(),
            watcher_error: None,
            should_quit: false,
            index_ready: false,
            meta_pending: HashSet::new(),
            pending_scan_dir: None,
            pending_folders: HashSet::new(),
            pending_effects: Vec::new(),
            index_pending: false,
            picker_ready: false,
            search_request: 0,
            search_index: None,
            search_index_pending: false,
            search_index_dirty_paths: Vec::new(),
            search_index_dirty_rescan: false,
        }
    }

    /// Install the probed terminal picker, re-opening the current reader so
    /// its image mode picks up the real protocol. Returns whether a reader
    /// was re-opened (the event loop must redraw).
    pub fn set_image_picker(&mut self, picker: Option<ImagePicker>) -> bool {
        self.image_picker = picker;
        self.picker_ready = true;
        let Some(path) = self
            .reader
            .as_ref()
            .map(|reader| reader.path().to_path_buf())
        else {
            return false;
        };
        if self.zellij_painter {
            return false;
        }
        self.open_reader_keep_history(&path)
    }

    /// List rows with section labels and the gap between groups.
    pub fn rows(&self) -> Vec<ListRow> {
        list_rows(&self.entries)
    }

    /// Update the layout for a terminal of `width` columns and `height` rows.
    pub fn resize(&mut self, width: u16, height: u16) {
        self.terminal_width = width;
        self.terminal_height = height;
        self.viewport = height.saturating_sub(CHROME_ROWS) as usize;
        if let Some(history) = self.history.as_mut() {
            history.resize(width, height);
        }
        if let Some(search) = self.search.as_mut() {
            search.resize(width, height);
        }
        self.ensure_cursor_visible();

        let resized = self
            .reader
            .as_mut()
            .map(|reader| reader.resize(reading_width(width), reading_height(height)));
        if let Some(Err(error)) = resized {
            self.close_reader();
            self.status = None;
            self.error = Some(error.to_string());
        }
        if let Some(viewer) = self.code_view.as_mut() {
            viewer.resize(width, code::content_height(height));
        }
    }

    /// Re-render the open reader so newly loaded images appear.
    ///
    /// The event loop calls this once after draining a batch of image
    /// completions. A render failure closes the reader and reports in the
    /// browser message row, like a resize failure.
    pub fn refresh_reader_images(&mut self) {
        let error = match self.reader.as_mut() {
            Some(reader) => reader.refresh_images().err().map(|error| error.to_string()),
            None => return,
        };
        if let Some(error) = error {
            self.close_reader();
            self.status = None;
            self.error = Some(error);
        }
    }

    /// Active go-to-line gutter highlight: the resolved one-based target
    /// line from the last confirmed lowercase `<n>g` jump, while its
    /// 3-second deadline has not passed. Returns `None` when no highlight
    /// is active, when the deadline has been reached, or when line numbers
    /// are disabled (`code_line_numbers == false` creates no state at all).
    /// A line already on screen is still returned even if the jump did not
    /// move the scroll offset.
    pub fn code_line_highlight(&self) -> Option<usize> {
        self.code_line_highlight_at(Instant::now())
    }

    /// Time-aware core of [`Self::code_line_highlight`] for controlled
    /// (non-sleeping) tests.
    fn code_line_highlight_at(&self, now: Instant) -> Option<usize> {
        self.code_line_highlight_state
            .filter(|highlight| now < highlight.deadline)
            .map(|highlight| highlight.line)
    }

    /// Clear the go-to-line highlight if its deadline has arrived by `now`.
    /// Returns `true` only when an active highlight was cleared because the
    /// deadline was reached (the caller must redraw so the normal gutter
    /// returns); returns `false` when nothing was active or the deadline
    /// is still ahead.
    pub fn expire_code_line_highlight(&mut self, now: Instant) -> bool {
        let expired = self
            .code_line_highlight_state
            .is_some_and(|highlight| now >= highlight.deadline);
        if expired {
            self.code_line_highlight_state = None;
        }
        expired
    }

    /// Remaining time until the go-to-line highlight expires, for sizing
    /// the event-loop poll timeout so expiry redraws at the deadline
    /// rather than at the next plain poll. Returns `None` with no active
    /// highlight and `Some(Duration::ZERO)` at or past the deadline (never
    /// panicking) so a caller capping its timeout by this value wakes
    /// immediately and lets `expire_code_line_highlight` clear the state.
    pub fn code_line_highlight_remaining(&self) -> Option<Duration> {
        self.code_line_highlight_remaining_at(Instant::now())
    }

    /// Time-aware core of [`Self::code_line_highlight_remaining`].
    fn code_line_highlight_remaining_at(&self, now: Instant) -> Option<Duration> {
        self.code_line_highlight_state
            .map(|highlight| highlight.deadline.saturating_duration_since(now))
    }

    /// Set (or replace) the go-to-line highlight after a confirmed
    /// lowercase `<n>g` jump. `requested` is the parsed number; the
    /// highlight stores the resolved target — the requested line clamped
    /// into the open file (`0` -> line 1, out-of-range/overflow -> last
    /// line) — even when that line was already visible and the scroll did
    /// not move. No state is created when line numbers are disabled or the
    /// file is empty. `now` is the jump instant; the deadline is
    /// `now + 3s`.
    fn set_code_line_highlight(&mut self, requested: usize, now: Instant) {
        // Gutter disabled: the jump already happened normally, but no
        // highlight state is created. This also drops any stale highlight
        // left over from an enabled period, so it can never surface later.
        if !self.code_line_numbers {
            self.code_line_highlight_state = None;
            return;
        }
        let Some(viewer) = self.code_view.as_ref() else {
            self.code_line_highlight_state = None;
            return;
        };
        let count = viewer.line_count();
        self.code_line_highlight_state = (count > 0).then(|| {
            let line = requested.clamp(1, count);
            let deadline = now
                .checked_add(Duration::from_secs(3))
                .unwrap_or(Instant::now() + Duration::from_secs(3));
            CodeLineHighlight { line, deadline }
        });
    }

    /// Drop any go-to-line highlight (viewer close/open paths). Mirrors the
    /// `code_line_entry` resets.
    fn clear_code_line_highlight(&mut self) {
        self.code_line_highlight_state = None;
    }

    /// Number of markdown notes in the current listing.
    pub fn note_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_note()).count()
    }

    /// One-based cursor position and total entry count.
    pub fn position(&self) -> (usize, usize) {
        if self.entries.is_empty() {
            (0, 0)
        } else {
            (self.cursor + 1, self.entries.len())
        }
    }

    fn cursor_entry(&self) -> Option<&Entry> {
        self.entries.get(self.cursor)
    }

    fn move_cursor_by(&mut self, delta: isize) {
        if self.entries.is_empty() {
            self.cursor = 0;
            return;
        }

        let last = self.entries.len() - 1;
        self.cursor = (self.cursor as isize + delta).clamp(0, last as isize) as usize;
        self.ensure_cursor_visible();
    }

    fn page_down(&mut self) {
        self.move_cursor_by(self.viewport.max(1) as isize);
    }

    fn page_up(&mut self) {
        self.move_cursor_by(-(self.viewport.max(1) as isize));
    }

    fn top(&mut self) {
        self.cursor = 0;
        self.scroll = 0;
        self.ensure_cursor_visible();
    }

    fn bottom(&mut self) {
        self.cursor = self.entries.len().saturating_sub(1);
        self.ensure_cursor_visible();
    }

    fn cursor_row(&self) -> Option<usize> {
        self.rows()
            .iter()
            .position(|row| *row == ListRow::Entry(self.cursor))
    }

    fn ensure_cursor_visible(&mut self) {
        if self.viewport == 0 {
            self.scroll = 0;
        } else if let Some(row) = self.cursor_row() {
            if row < self.scroll {
                self.scroll = row;
            } else if row >= self.scroll + self.viewport {
                self.scroll = row + 1 - self.viewport;
            }

            let max_scroll = self.rows().len().saturating_sub(self.viewport);
            self.scroll = self.scroll.min(max_scroll);
        } else {
            self.scroll = 0;
        }

        if let Some(effect) = self.request_visible_meta() {
            self.pending_effects.push(effect);
        }
        if let Some(effect) = self.request_folder_scans() {
            self.pending_effects.push(effect);
        }
    }

    /// Drain deferred effects queued during state changes.
    pub fn take_pending_effects(&mut self) -> Vec<crate::app::Effect> {
        std::mem::take(&mut self.pending_effects)
    }

    /// Queue a background full-index build for the current vault/settings.
    /// No-ops while one is in flight or when already ready with the same
    /// wikilink setting.
    pub fn request_index(&mut self) {
        if self.index_pending || (self.index_ready && self.index.wikilinks() == self.wikilinks) {
            return;
        }
        self.index_pending = true;
        self.pending_effects.push(crate::app::Effect::BuildIndex {
            root: self.root.clone(),
            wikilinks: self.wikilinks,
        });
    }

    /// Queue background loads for visible notes and unscanned folders.
    pub(crate) fn queue_visible_meta_and_scans(&mut self) {
        if let Some(effect) = self.request_visible_meta() {
            self.pending_effects.push(effect);
        }
        if let Some(effect) = self.request_folder_scans() {
            self.pending_effects.push(effect);
        }
    }

    /// Queue background metadata loads for visible notes that are neither
    /// cached nor already in flight. Returns the load effect, if any.
    pub(crate) fn request_visible_meta(&mut self) -> Option<crate::app::Effect> {
        let paths: Vec<PathBuf> = self
            .rows()
            .into_iter()
            .skip(self.scroll)
            .take(self.viewport)
            .filter_map(|row| match row {
                ListRow::Entry(index) => self.entries.get(index),
                _ => None,
            })
            .filter(|entry| entry.is_note() && self.note_meta.cached(&entry.path).is_none())
            .map(|entry| entry.path.clone())
            .filter(|path| self.meta_pending.insert(path.clone()))
            .collect();
        if paths.is_empty() {
            None
        } else {
            Some(crate::app::Effect::LoadNoteMeta { paths })
        }
    }

    /// Queue background preview/count scans for folders in the current
    /// listing that have none yet. Tokened by the listing's directory.
    pub(crate) fn request_folder_scans(&mut self) -> Option<crate::app::Effect> {
        if self.pending_scan_dir.as_deref() == Some(self.notes_dir.as_path()) {
            return None;
        }
        let folders: Vec<PathBuf> = self
            .entries
            .iter()
            .filter(|entry| entry.is_dir && entry.children.is_none())
            .map(|entry| entry.path.clone())
            .collect();
        if folders.is_empty() {
            return None;
        }
        self.pending_scan_dir = Some(self.notes_dir.clone());
        self.pending_folders = folders.iter().cloned().collect();
        Some(crate::app::Effect::ScanFolders {
            root: self.root.clone(),
            dir: self.notes_dir.clone(),
            folders,
            respect_gitignore: self.respect_gitignore,
        })
    }

    /// Drop cached metadata for paths no longer in the current listing.
    fn prune_note_meta(&mut self) {
        let entries = &self.entries;
        self.note_meta
            .retain(|path| entries.iter().any(|entry| entry.path == path));
    }

    /// Apply background folder scans for the listing tokened by `dir`.
    /// Stale batches (navigated away meanwhile) are ignored.
    pub fn apply_folder_scans(
        &mut self,
        dir: &std::path::Path,
        scans: Vec<(PathBuf, crate::browser::FolderScan)>,
    ) {
        if self.pending_scan_dir.as_deref() != Some(dir) || dir != self.notes_dir.as_path() {
            return;
        }
        for (path, scan) in scans {
            self.pending_folders.remove(&path);
            if let Some(entry) = self
                .entries
                .iter_mut()
                .find(|entry| entry.path == path && entry.is_dir)
            {
                entry.preview = scan.preview;
                entry.children = Some(scan.children);
            }
        }
        if self.pending_folders.is_empty() {
            self.pending_scan_dir = None;
        }
    }

    /// Insert background-loaded metadata, clearing the in-flight markers.
    pub fn apply_note_meta_loaded(
        &mut self,
        loaded: Vec<(PathBuf, Option<crate::note_meta::NoteMeta>)>,
    ) {
        for (path, meta) in loaded {
            self.meta_pending.remove(&path);
            self.note_meta.insert_loaded(path, meta);
        }
        // Files that vanished read as None in the worker; clear them too so
        // the paths are not queued forever.
        self.meta_pending
            .retain(|path| self.entries.iter().any(|entry| &entry.path == path));
    }
}

/// Reading column width for a terminal `width` cells wide.
pub fn reading_width(width: u16) -> u16 {
    width.clamp(1, reader::MAX_WIDTH)
}

/// Reading viewport height for a terminal `height` rows tall.
pub fn reading_height(height: u16) -> usize {
    height.saturating_sub(reader::CHROME_ROWS) as usize
}

fn list_rows(entries: &[Entry]) -> Vec<ListRow> {
    let folders: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.is_dir)
        .map(|(index, _)| index)
        .collect();
    let notes: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.is_note())
        .map(|(index, _)| index)
        .collect();
    let code: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.is_code())
        .map(|(index, _)| index)
        .collect();

    let (file_section, files) = if code.is_empty() {
        (Section::Notes, notes)
    } else {
        (
            Section::Files,
            notes.into_iter().chain(code).collect::<Vec<_>>(),
        )
    };

    let mut rows = Vec::with_capacity(entries.len() + 3);
    let mut first = true;
    for (section, indices) in [(Section::Folders, folders), (file_section, files)] {
        if indices.is_empty() {
            continue;
        }
        if !first {
            rows.push(ListRow::Gap);
        }
        first = false;
        rows.push(ListRow::Section(section));
        rows.extend(indices.into_iter().map(ListRow::Entry));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool) -> Entry {
        Entry {
            name: name.to_owned(),
            path: PathBuf::from(name),
            is_dir,
            modified: None,
            preview: None,
            children: None,
        }
    }

    fn app(entries: Vec<Entry>) -> App {
        App::new(PathBuf::from("/notes"), entries)
    }

    #[test]
    fn rows_include_sections_and_the_gap() {
        let app = app(vec![entry("folder", true), entry("note.md", false)]);

        assert_eq!(
            app.rows(),
            [
                ListRow::Section(Section::Folders),
                ListRow::Entry(0),
                ListRow::Gap,
                ListRow::Section(Section::Notes),
                ListRow::Entry(1),
            ]
        );
    }

    #[test]
    fn rows_omit_an_empty_group() {
        let app = app(vec![entry("note.md", false)]);

        assert_eq!(
            app.rows(),
            [ListRow::Section(Section::Notes), ListRow::Entry(0)]
        );
    }

    #[test]
    fn rows_unify_notes_and_code_when_code_is_present() {
        let app = app(vec![
            entry("folder", true),
            entry("note.md", false),
            entry("main.py", false),
            entry("lib.rs", false),
        ]);

        assert_eq!(
            app.rows(),
            [
                ListRow::Section(Section::Folders),
                ListRow::Entry(0),
                ListRow::Gap,
                ListRow::Section(Section::Files),
                ListRow::Entry(1),
                ListRow::Entry(2),
                ListRow::Entry(3),
            ]
        );
    }

    #[test]
    fn rows_use_files_when_only_code_is_present() {
        let app = app(vec![entry("main.py", false)]);

        assert_eq!(
            app.rows(),
            [ListRow::Section(Section::Files), ListRow::Entry(0)]
        );
    }

    #[test]
    fn scroll_accounts_for_section_labels_and_the_gap() {
        let mut app = app(vec![
            entry("one", true),
            entry("two", true),
            entry("first.md", false),
            entry("second.md", false),
        ]);
        app.resize(80, 8);

        app.bottom();

        assert_eq!(app.cursor, 3);
        assert_eq!(app.scroll, 4);
    }
}
