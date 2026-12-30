//! Key and event routing for the browser and reader.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{App, Effect, Msg, reading_height, reading_width};
use crate::browser::Entry;
use crate::code::{self, CodeViewer};
use crate::reader::Reader;

impl App {
    /// Apply one message, plus any effects queued during the state change
    /// (background metadata/folder-scan/index loads), and return the
    /// effects the event loop must run.
    pub fn update(&mut self, msg: Msg) -> Vec<Effect> {
        let mut effects = self.handle(msg);
        effects.extend(self.take_pending_effects());
        effects
    }

    fn handle(&mut self, msg: Msg) -> Vec<Effect> {
        match msg {
            Msg::Key(key) => self.handle_key(key),
            Msg::Resize { width, height } => {
                self.resize(width, height);
                Vec::new()
            }
            Msg::DirectoryLoaded {
                path,
                entries,
                reselect,
            } => {
                self.apply_listing(path, entries, reselect);
                Vec::new()
            }
            Msg::DirectoryLoadFailed { error } => {
                self.error = Some(error.to_string());
                self.status = None;
                Vec::new()
            }
            Msg::WatcherEvent { dir } => {
                if dir != self.notes_dir {
                    return Vec::new();
                }
                vec![Effect::RefreshDirectory {
                    dir: self.notes_dir.clone(),
                }]
            }
            Msg::NoteChanged { path } => {
                self.apply_note_changed(&path);
                Vec::new()
            }
            Msg::VaultChanged { paths, rescan } => {
                self.apply_vault_changed(&paths, rescan);
                self.refresh_changed_entries(&paths);
                Vec::new()
            }
            Msg::RefreshLoaded { dir, entries } => {
                self.apply_refresh(&dir, entries);
                Vec::new()
            }
            Msg::RefreshFailed { error } => {
                self.refresh_failed(error);
                Vec::new()
            }
            Msg::IndexLoaded { index, wikilinks } => {
                // Ignore results built for a superseded wikilink setting.
                if wikilinks == self.wikilinks {
                    self.index = index;
                    self.index_ready = true;
                    self.index_pending = false;
                    if self.search_index.is_none()
                        && self
                            .search
                            .as_ref()
                            .is_some_and(|search| search.body_pending)
                    {
                        let snapshot = crate::search::Snapshot::from_index(&self.index);
                        if let Some(search) = self.search.as_mut() {
                            search.replace_snapshot(snapshot, true);
                        }
                    }
                }
                Vec::new()
            }
            Msg::NoteMetaLoaded(loaded) => {
                self.apply_note_meta_loaded(loaded);
                Vec::new()
            }
            Msg::SearchLoaded {
                mut snapshot,
                request_id,
            } => {
                if request_id == self.search_request {
                    let mut needs_rebuild = std::mem::take(&mut self.search_index_dirty_rescan);
                    let dirty_paths = std::mem::take(&mut self.search_index_dirty_paths);
                    if !needs_rebuild
                        && !dirty_paths.is_empty()
                        && snapshot.refresh_paths_filtered(
                            &self.root,
                            &dirty_paths,
                            &self.code_extensions,
                            self.respect_gitignore,
                        ) == crate::search::RefreshOutcome::NeedsRescan
                    {
                        needs_rebuild = true;
                    }
                    let snapshot = std::sync::Arc::new(snapshot);
                    self.search_index = Some(std::sync::Arc::clone(&snapshot));
                    self.search_index_pending = false;
                    if let Some(search) = self.search.as_mut() {
                        search.replace_snapshot_shared(snapshot, false);
                    }
                    if needs_rebuild {
                        self.request_search_rebuild();
                    }
                }
                Vec::new()
            }
            Msg::FolderScansLoaded { dir, scans } => {
                self.apply_folder_scans(&dir, scans);
                Vec::new()
            }
            Msg::HistoryLoaded { commits } => {
                self.apply_history_loaded(commits);
                Vec::new()
            }
            Msg::HistoryLoadFailed { error } => {
                self.apply_history_failed(error);
                Vec::new()
            }
        }
    }

    fn handle_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        if self.search.is_some() {
            return self.handle_search_key(key);
        }
        if self.history.is_some() {
            return self.handle_history_key(key);
        }
        if self.reader.is_some() {
            return self.handle_reader_key(key);
        }
        if self.code_view.is_some() {
            return self.handle_code_key(key);
        }
        if self.prompt.is_some() {
            return self.handle_prompt_key(key);
        }
        if self.confirm.is_some() {
            return self.handle_confirm_key(key);
        }

        if is_quit_key(&key) {
            self.should_quit = true;
            return Vec::new();
        }

        if self.help_visible {
            if matches!(key.code, KeyCode::Esc | KeyCode::Char('?')) {
                self.help_visible = false;
                self.status = None;
                self.error = None;
            }
            return Vec::new();
        }

        if key.code == KeyCode::Char('/') {
            if self.visual {
                self.commit_visual();
            }
            return self.open_search();
        }

        if key.code == KeyCode::Char('t') {
            return self.open_history();
        }

        self.status = None;
        self.error = None;

        if self.visual && !is_visual_key(&key) {
            self.commit_visual();
        }

        match key.code {
            KeyCode::Char('?') => self.help_visible = true,
            KeyCode::Esc => {
                if self.cancel_browser() {
                    self.status = Some("cancelled".to_owned());
                }
            }
            KeyCode::Char(' ') => self.toggle_selection(),
            KeyCode::Char('v') => self.toggle_visual(),
            KeyCode::Char('y') => self.copy_selection(),
            KeyCode::Char('x') => self.cut_selection(),
            KeyCode::Char('p') => return self.do_paste(),
            KeyCode::Char('d') => self.request_trash(),
            KeyCode::Char('i') => return self.ignore_effect(),
            KeyCode::Char('a') => self.open_new_note(),
            KeyCode::Char('A') => self.open_new_folder(),
            KeyCode::Char('R') => self.open_rename(),
            KeyCode::Char('e') => return self.edit_effect(),
            KeyCode::Char('j') | KeyCode::Down => self.move_cursor_by(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_cursor_by(-1),
            KeyCode::PageDown => self.page_down(),
            KeyCode::PageUp => self.page_up(),
            KeyCode::Char('g') | KeyCode::Home => self.top(),
            KeyCode::Char('G') | KeyCode::End => self.bottom(),
            KeyCode::Char('h') | KeyCode::Left | KeyCode::Backspace => {
                return self.parent_effect();
            }
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Enter => {
                return self.enter_effect();
            }
            _ => {}
        }

        Vec::new()
    }

    fn parent_effect(&self) -> Vec<Effect> {
        if self.notes_dir == self.root {
            return Vec::new();
        }

        let Some(parent) = self.notes_dir.parent() else {
            return Vec::new();
        };

        vec![Effect::LoadDirectory {
            path: parent.to_path_buf(),
            reselect: Some(self.notes_dir.clone()),
        }]
    }

    fn ignore_effect(&mut self) -> Vec<Effect> {
        let entries = self.operation_entries();
        if entries.is_empty() {
            self.status = Some("nothing selected".to_owned());
            return Vec::new();
        }

        let mut extensions = BTreeSet::new();
        for entry in &entries {
            if entry.is_dir || !entry.is_code() {
                continue;
            }
            if let Some(extension) = Path::new(&entry.name)
                .extension()
                .and_then(|extension| extension.to_str())
                .map(str::to_ascii_lowercase)
                .filter(|extension| !extension.is_empty())
            {
                extensions.insert(extension);
            }
        }

        if extensions.is_empty() {
            self.status = Some("nothing to ignore: select a code or text file".to_owned());
            return Vec::new();
        }

        self.selection.clear();
        let extensions: Vec<String> = extensions.into_iter().collect();
        // `apply_effects` pops from the end, so persistence runs before the
        // refresh reads the listing with the updated filter.
        vec![
            Effect::RefreshDirectory {
                dir: self.notes_dir.clone(),
            },
            Effect::IgnoreExtensions { extensions },
        ]
    }

    fn enter_effect(&mut self) -> Vec<Effect> {
        let Some(entry) = self.cursor_entry() else {
            return Vec::new();
        };
        let path = entry.path.clone();

        if entry.is_dir {
            vec![Effect::LoadDirectory {
                path,
                reselect: None,
            }]
        } else if entry.is_code() {
            self.open_code(&path);
            Vec::new()
        } else {
            self.open_reader(&path);
            Vec::new()
        }
    }

    /// Read a code or text file into the read-only viewer. Unreadable,
    /// binary/non-UTF-8, or over-cap files stay in the browser and report in
    /// the message row.
    pub(super) fn open_code(&mut self, path: &Path) {
        // Opening or attempting another file always drops any pending
        // go-to-line number and gutter highlight left by the previous viewer.
        self.code_line_entry = None;
        self.clear_code_line_highlight();
        match CodeViewer::open(
            path,
            code::content_height(self.terminal_height),
            &self.theme,
        ) {
            Ok(viewer) => {
                self.code_view = Some(viewer);
                // Opening a file starts with a fresh viewer and no search;
                // forget any prompt cursor left by the previous file.
                self.code_search_cursor = 0;
                self.status = None;
                self.error = None;
            }
            Err(error) => {
                self.status = None;
                self.error = Some(error.to_string());
            }
        }
    }

    /// Read and render a note into the reader. Read or render failures stay in
    /// the browser and appear in the message row.
    pub(super) fn open_reader(&mut self, path: &Path) {
        self.reader_history.clear();
        self.reader_forward_history.clear();
        self.reset_reader_link_state();
        let _ = self.open_reader_keep_history(path);
    }

    /// Open a note in the reader without touching the navigation history.
    pub(super) fn open_reader_keep_history(&mut self, path: &Path) -> bool {
        self.ensure_indexed(path);
        let open = if self.zellij_painter {
            Reader::open_zellij_with_theme_and_wikilinks(
                path,
                reading_width(self.terminal_width),
                reading_height(self.terminal_height),
                self.zellij_cell,
                self.images.clone(),
                &self.theme,
                self.wikilinks,
            )
        } else {
            Reader::open_with_theme_and_wikilinks(
                path,
                reading_width(self.terminal_width),
                reading_height(self.terminal_height),
                self.image_picker.clone(),
                self.images.clone(),
                &self.theme,
                self.wikilinks,
            )
        };
        match open {
            Ok(reader) => {
                self.reader = Some(reader);
                self.status = None;
                self.error = None;
                self.reset_reader_link_state();
                true
            }
            Err(error) => {
                self.status = None;
                self.error = Some(error.to_string());
                false
            }
        }
    }

    /// Reader keys: movement scrolls the rendered note; `e` edits the note and
    /// returns to the reader; `h`/`l` and the arrow keys move through reader
    /// history (previous falls back to the browser at the oldest note);
    /// `q`/`esc` return to the browser with the cursor unchanged. `t` is
    /// intentionally not handled here; history opens only from the browser.
    /// Ctrl-C still quits. A shown `error` clears on the next non-quit key so
    /// the help row returns; `watcher_error` stays until the next successful
    /// refresh.
    ///
    /// In-note search: `/` starts the query prompt (clearing any prior
    /// search); while editing, keys type into the query instead (see
    /// `handle_reader_search_editing_key` in `app::reader_search`); once
    /// confirmed, `n`/`N` cycle matches and `Esc` first clears the search,
    /// then (with no search) closes the reader like `q`. All movement,
    /// `e`, `h`/`l`, and link-number entry keep working with a confirmed
    /// search active. The link-create and link-chooser modals keep priority
    /// over search and can never open while it is editing, because numbers
    /// typed into a pending link number are digits, not search input.
    fn handle_reader_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return Vec::new();
        }

        if self.link_create.is_some() {
            return self.handle_create_key(key);
        }
        if self.link_chooser.is_some() {
            return self.handle_chooser_key(key);
        }

        if self
            .reader
            .as_ref()
            .is_some_and(|reader| reader.is_search_editing())
        {
            return self.handle_reader_search_editing_key(key);
        }

        if self.link_entry.is_some() {
            let digit = matches!(key.code, KeyCode::Char(character) if character.is_ascii_digit())
                && !key.modifiers.contains(KeyModifiers::CONTROL)
                && !key.modifiers.contains(KeyModifiers::ALT);
            match key.code {
                _ if digit => {
                    if let KeyCode::Char(character) = key.code {
                        self.push_link_digit(character);
                    }
                    return Vec::new();
                }
                KeyCode::Backspace => {
                    self.pop_link_digit();
                    return Vec::new();
                }
                KeyCode::Esc => {
                    self.link_entry = None;
                    return Vec::new();
                }
                KeyCode::Enter => return self.follow_pending_link(),
                _ => self.link_entry = None,
            }
        }

        if matches!(key.code, KeyCode::Char('q')) {
            self.close_reader();
            return Vec::new();
        }
        if key.code == KeyCode::Esc {
            // A confirmed search takes the first Esc: clear it and stay in
            // the reader (a normal non-quit key, so notices still clear).
            if self
                .reader
                .as_ref()
                .is_some_and(|reader| reader.is_search_active())
            {
                self.error = None;
                self.link_notice = None;
                self.clear_reader_search();
            } else {
                self.close_reader();
            }
            return Vec::new();
        }
        if matches!(key.code, KeyCode::Char('/')) && super::prompt::is_typing(&key) {
            // Start a fresh query prompt; `start_search` clears prior state.
            // A pending link number was already cancelled above when `/`
            // fell through, so the slash opens cleanly in normal state.
            if let Some(reader) = self.reader.as_mut() {
                reader.start_search();
            }
            self.reader_search_cursor = 0;
            self.error = None;
            self.link_notice = None;
            return Vec::new();
        }
        if matches!(key.code, KeyCode::Char('n' | 'N')) && super::prompt::is_typing(&key) {
            self.error = None;
            self.link_notice = None;
            if let Some(reader) = self.reader.as_mut() {
                if matches!(key.code, KeyCode::Char('n')) {
                    reader.next_match();
                } else {
                    reader.previous_match();
                }
            }
            return Vec::new();
        }
        if matches!(key.code, KeyCode::Char('h') | KeyCode::Left) {
            self.go_previous_from_reader();
            return Vec::new();
        }
        if matches!(key.code, KeyCode::Char('l') | KeyCode::Right) {
            self.go_forward_from_reader();
            return Vec::new();
        }

        self.error = None;
        self.link_notice = None;
        if matches!(key.code, KeyCode::Char('e')) && key.modifiers.is_empty() {
            let Some(reader) = self.reader.as_ref() else {
                return Vec::new();
            };
            return vec![Effect::OpenEditor {
                path: reader.path().to_path_buf(),
            }];
        }

        if let KeyCode::Char(character) = key.code
            && character.is_ascii_digit()
            && !key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT)
        {
            self.link_entry = Some(character.to_string());
            return Vec::new();
        }

        let Some(reader) = self.reader.as_mut() else {
            return Vec::new();
        };

        match key.code {
            KeyCode::Char('j') | KeyCode::Down => reader.scroll_by(1),
            KeyCode::Char('k') | KeyCode::Up => reader.scroll_by(-1),
            KeyCode::PageDown => reader.page_by(1),
            KeyCode::PageUp => reader.page_by(-1),
            KeyCode::Char('g') | KeyCode::Home => reader.top(),
            KeyCode::Char('G') | KeyCode::End => reader.bottom(),
            _ => {}
        }

        Vec::new()
    }

    /// Code viewer keys: movement scrolls the highlighted file; `e` edits it
    /// in the external editor and returns to the viewer reloaded at the same
    /// position (keeping any search); `q`/`esc`/`h`/`left` return to the
    /// browser with the cursor unchanged. Plain digits start a numeric
    /// go-to-line entry (`<n>g`, `0g` top, out-of-range bottom; a confirmed
    /// lowercase `<n>g` also highlights the resolved target line number for
    /// 3 seconds when the gutter is enabled), `t` stays
    /// ignored; Ctrl-C still quits. A shown `error` clears on the next
    /// non-quit key.
    ///
    /// In-file search mirrors the reader: `/` opens the query prompt (also
    /// restarting one after a confirmed search), typing edits live, Enter
    /// confirms, `n`/`N` cycle matches, and `Esc` is staged — cancel the
    /// prompt (and clear the search) first, then clear a confirmed search,
    /// only then close. Close drops the viewer (and its search state) and
    /// resets the app prompt cursor; the editing prompt takes precedence
    /// over a shown `error` display while typing.
    fn handle_code_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit = true;
            return Vec::new();
        }

        if self
            .code_view
            .as_ref()
            .is_some_and(|viewer| viewer.is_search_editing())
        {
            return self.handle_code_search_editing_key(key);
        }

        // A pending go-to-line number takes the next key: digits extend
        // it, Backspace trims it, Esc cancels it, plain `g` jumps to the
        // parsed line (overflow saturates to the bottom through
        // `go_to_line`), plain `G` goes to the bottom, and any other key
        // just cancels it without running its normal action. Ctrl-C quit
        // above and the editing search prompt above keep their higher
        // precedence, so digits typed into a `/` query never land here.
        if self.code_line_entry.is_some() {
            self.error = None;
            let plain = super::prompt::is_typing(&key);
            match key.code {
                KeyCode::Char(character) if plain && character.is_ascii_digit() => {
                    if let Some(entry) = self.code_line_entry.as_mut() {
                        entry.push(character);
                    }
                }
                KeyCode::Backspace => {
                    let cleared = self.code_line_entry.as_mut().is_some_and(|entry| {
                        entry.pop();
                        entry.is_empty()
                    });
                    if cleared {
                        self.code_line_entry = None;
                    }
                }
                KeyCode::Esc => self.code_line_entry = None,
                KeyCode::Char('g') if plain => {
                    let entry = self.code_line_entry.take().unwrap_or_default();
                    // Leading zeros parse fine; an overflowing number
                    // saturates so `go_to_line` sends it to the bottom
                    // instead of reporting an error.
                    let line = entry.parse::<usize>().unwrap_or(usize::MAX);
                    if let Some(viewer) = self.code_view.as_mut() {
                        viewer.go_to_line(line);
                    }
                    // The confirmed jump highlights its resolved target line
                    // number for 3 seconds (no state when the gutter is
                    // disabled or the file is empty). Enter never confirms
                    // here, and `<n>G` below deliberately does not set it.
                    self.set_code_line_highlight(line, Instant::now());
                }
                KeyCode::Char('G') if plain => {
                    self.code_line_entry = None;
                    if let Some(viewer) = self.code_view.as_mut() {
                        viewer.bottom();
                    }
                }
                _ => self.code_line_entry = None,
            }
            return Vec::new();
        }

        if matches!(key.code, KeyCode::Esc) {
            if self
                .code_view
                .as_ref()
                .is_some_and(|viewer| viewer.is_search_active())
            {
                self.error = None;
                self.clear_code_search();
                return Vec::new();
            }
            self.close_code_view();
            return Vec::new();
        }

        if matches!(
            key.code,
            KeyCode::Char('q') | KeyCode::Char('h') | KeyCode::Left
        ) {
            self.close_code_view();
            return Vec::new();
        }

        // `/` starts a fresh prompt; `start_search` clears prior state.
        if matches!(key.code, KeyCode::Char('/')) && super::prompt::is_typing(&key) {
            if let Some(viewer) = self.code_view.as_mut() {
                viewer.start_search();
            }
            self.code_search_cursor = 0;
            self.error = None;
            return Vec::new();
        }

        if matches!(key.code, KeyCode::Char('n' | 'N')) && super::prompt::is_typing(&key) {
            self.error = None;
            if let Some(viewer) = self.code_view.as_mut()
                && viewer.is_search_active()
            {
                if key.code == KeyCode::Char('n') {
                    viewer.next_match();
                } else {
                    viewer.previous_match();
                }
            }
            return Vec::new();
        }

        // A plain digit starts a go-to-line number for `<n>g`; digits held
        // with Ctrl/Alt/Cmd fall through ignored.
        if let KeyCode::Char(character) = key.code
            && character.is_ascii_digit()
            && super::prompt::is_typing(&key)
        {
            self.error = None;
            self.code_line_entry = Some(character.to_string());
            return Vec::new();
        }

        self.error = None;
        if matches!(key.code, KeyCode::Char('e')) && key.modifiers.is_empty() {
            let Some(viewer) = self.code_view.as_ref() else {
                return Vec::new();
            };
            return vec![Effect::OpenEditor {
                path: viewer.path().to_path_buf(),
            }];
        }

        let Some(viewer) = self.code_view.as_mut() else {
            return Vec::new();
        };

        match key.code {
            KeyCode::Char('j') | KeyCode::Down => viewer.scroll_by(1),
            KeyCode::Char('k') | KeyCode::Up => viewer.scroll_by(-1),
            KeyCode::PageDown => viewer.page_by(1),
            KeyCode::PageUp => viewer.page_by(-1),
            KeyCode::Char('g') | KeyCode::Home => viewer.top(),
            KeyCode::Char('G') | KeyCode::End => viewer.bottom(),
            _ => {}
        }

        Vec::new()
    }

    /// Close the code viewer, dropping its search state and forgetting the
    /// app prompt cursor.
    fn close_code_view(&mut self) {
        self.code_view = None;
        self.code_search_cursor = 0;
        self.code_line_entry = None;
        self.clear_code_line_highlight();
    }

    /// Open the cursor entry in the external editor. Like rename, editing is
    /// restricted to the cursor entry; the event loop runs the editor and
    /// refreshes the listing when it exits.
    fn edit_effect(&mut self) -> Vec<Effect> {
        let Some(entry) = self.cursor_entry() else {
            self.status = Some("nothing selected".to_owned());
            return Vec::new();
        };
        if entry.is_dir {
            self.status = Some("cannot edit a folder".to_owned());
            return Vec::new();
        }
        vec![Effect::OpenEditor {
            path: entry.path.clone(),
        }]
    }

    fn apply_listing(&mut self, path: PathBuf, entries: Vec<Entry>, reselect: Option<PathBuf>) {
        self.cursor = reselect
            .and_then(|wanted| entries.iter().position(|entry| entry.path == wanted))
            .unwrap_or(0);
        self.entries = entries;
        self.notes_dir = path;
        self.cursor = self.cursor.min(self.entries.len().saturating_sub(1));
        self.prune_note_meta();
        self.scroll = 0;
        self.status = None;
        self.error = None;
        // A successful navigation doubles as a refresh retry.
        self.watcher_error = None;
        // Selections belong to one listing, but the clipboard survives
        // navigation so entries can be pasted elsewhere.
        self.selection.clear();
        self.visual = false;
        self.anchor = 0;
        self.ensure_cursor_visible();
    }
}

/// Whether `key` belongs to the active visual range or its controls. Any
/// other key commits the range before running its action.
fn is_visual_key(key: &KeyEvent) -> bool {
    matches!(
        key.code,
        KeyCode::Char('j')
            | KeyCode::Down
            | KeyCode::Char('k')
            | KeyCode::Up
            | KeyCode::Char('v')
            | KeyCode::Char(' ')
            | KeyCode::Esc
    )
}

fn is_quit_key(key: &KeyEvent) -> bool {
    match key.code {
        KeyCode::Char('q') => key.modifiers.is_empty(),
        KeyCode::Char('c') => key.modifiers.contains(KeyModifiers::CONTROL),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::CodeExtensions;
    use std::time::Duration;

    fn entry(name: &str, is_dir: bool) -> Entry {
        Entry {
            name: name.to_owned(),
            path: PathBuf::from("/notes").join(name),
            is_dir,
            modified: None,
            preview: None,
            children: None,
        }
    }

    fn app_with(entries: Vec<Entry>) -> App {
        let mut app = App::new(PathBuf::from("/notes"), entries);
        app.code_extensions = CodeExtensions::parse(["*"]);
        app
    }

    fn press_ignore(app: &mut App) -> Vec<Effect> {
        app.update(Msg::Key(KeyEvent::new(
            KeyCode::Char('i'),
            KeyModifiers::NONE,
        )))
    }

    #[test]
    fn ignore_on_a_code_file_emits_the_extension_and_clears_the_selection() {
        let mut app = app_with(vec![entry("main.rs", false)]);
        app.selection.insert(PathBuf::from("/notes/main.rs"));

        let effects = press_ignore(&mut app);

        assert!(
            effects.contains(&Effect::IgnoreExtensions {
                extensions: vec!["rs".to_owned()],
            }),
            "{effects:?}"
        );
        assert!(
            effects.contains(&Effect::RefreshDirectory {
                dir: PathBuf::from("/notes"),
            }),
            "{effects:?}"
        );
        assert!(app.selection.is_empty());
    }

    #[test]
    fn ignore_on_a_folder_is_refused() {
        let mut app = app_with(vec![entry("docs", true)]);

        let effects = press_ignore(&mut app);

        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::IgnoreExtensions { .. })),
            "{effects:?}"
        );
        assert_eq!(
            app.status.as_deref(),
            Some("nothing to ignore: select a code or text file")
        );
    }

    #[test]
    fn ignore_on_a_note_is_refused() {
        let mut app = app_with(vec![entry("note.md", false)]);

        let effects = press_ignore(&mut app);

        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::IgnoreExtensions { .. })),
            "{effects:?}"
        );
        assert_eq!(
            app.status.as_deref(),
            Some("nothing to ignore: select a code or text file")
        );
    }

    #[test]
    fn ignore_on_multiple_selected_files_collects_every_extension() {
        let mut app = app_with(vec![entry("main.rs", false), entry("script.py", false)]);
        app.selection.insert(PathBuf::from("/notes/main.rs"));
        app.selection.insert(PathBuf::from("/notes/script.py"));

        let effects = press_ignore(&mut app);

        assert!(
            effects.contains(&Effect::IgnoreExtensions {
                extensions: vec!["py".to_owned(), "rs".to_owned()],
            }),
            "{effects:?}"
        );
        assert!(app.selection.is_empty());
    }

    #[test]
    fn ignore_on_an_extensionless_code_file_is_refused() {
        let mut app = app_with(vec![entry("README", false)]);

        let effects = press_ignore(&mut app);

        assert!(
            !effects
                .iter()
                .any(|effect| matches!(effect, Effect::IgnoreExtensions { .. })),
            "{effects:?}"
        );
        assert_eq!(
            app.status.as_deref(),
            Some("nothing to ignore: select a code or text file")
        );
    }

    /// Build an app with a real open viewer over `lines` source lines, so
    /// highlight resolution reads the actual line count.
    fn app_with_code_viewer(lines: usize) -> (App, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("main.py");
        let code: String = (1..=lines).map(|n| format!("line {n}\n")).collect();
        std::fs::write(&path, code).expect("write code");
        let mut app = app_with(vec![entry("main.py", false)]);
        app.open_code(&path);
        (app, dir)
    }

    #[test]
    fn code_line_highlight_expires_at_its_deadline_without_sleeping() {
        let (mut app, _dir) = app_with_code_viewer(40);
        let now = Instant::now();
        app.set_code_line_highlight(12, now);

        // Active before the deadline, with the full 3s remaining promptly
        // after the jump instant.
        assert_eq!(app.code_line_highlight_at(now), Some(12));
        assert_eq!(
            app.code_line_highlight_remaining_at(now),
            Some(Duration::from_secs(3))
        );
        assert!(!app.expire_code_line_highlight(now + Duration::from_millis(1)));

        // Just before the deadline it is still active; at/past it expires
        // exactly once and stops reporting.
        let before_deadline = now + Duration::from_secs(3) - Duration::from_millis(1);
        assert_eq!(app.code_line_highlight_at(before_deadline), Some(12));
        assert_eq!(
            app.code_line_highlight_remaining_at(before_deadline),
            Some(Duration::from_millis(1))
        );
        let at_deadline = now + Duration::from_secs(3);
        assert_eq!(app.code_line_highlight_at(at_deadline), None);
        assert_eq!(
            app.code_line_highlight_remaining_at(at_deadline),
            Some(Duration::ZERO)
        );
        assert!(app.expire_code_line_highlight(at_deadline));
        assert_eq!(app.code_line_highlight_at(at_deadline), None);
        assert!(!app.expire_code_line_highlight(at_deadline));
        assert_eq!(app.code_line_highlight_remaining_at(at_deadline), None);
    }

    #[test]
    fn code_line_highlight_replacement_moves_the_deadline() {
        let (mut app, _dir) = app_with_code_viewer(40);
        let start = Instant::now();
        app.set_code_line_highlight(5, start);
        let later = start + Duration::from_secs(2);
        app.set_code_line_highlight(20, later);

        // The first jump's deadline no longer applies; the new one does.
        assert_eq!(
            app.code_line_highlight_at(start + Duration::from_secs(3)),
            Some(20)
        );
        assert_eq!(
            app.code_line_highlight_at(later + Duration::from_secs(3) - Duration::from_millis(1)),
            Some(20)
        );
        assert_eq!(
            app.code_line_highlight_at(later + Duration::from_secs(3)),
            None
        );
    }

    #[test]
    fn code_line_highlight_is_not_created_with_the_gutter_disabled() {
        let (mut app, _dir) = app_with_code_viewer(40);
        app.code_line_numbers = false;
        let now = Instant::now();

        app.set_code_line_highlight(12, now);

        assert_eq!(app.code_line_highlight_at(now), None);
        assert_eq!(app.code_line_highlight_remaining_at(now), None);
        assert!(!app.expire_code_line_highlight(now + Duration::from_secs(60)));
    }

    #[test]
    fn code_line_highlight_resolves_zero_and_out_of_range_targets() {
        let (mut app, _dir) = app_with_code_viewer(40);
        let now = Instant::now();

        app.set_code_line_highlight(0, now);
        assert_eq!(app.code_line_highlight_at(now), Some(1));

        app.set_code_line_highlight(999, now);
        assert_eq!(app.code_line_highlight_at(now), Some(40));

        app.set_code_line_highlight(usize::MAX, now);
        assert_eq!(app.code_line_highlight_at(now), Some(40));
    }

    #[test]
    fn code_line_highlight_is_never_created_for_an_empty_file() {
        let (mut app, _dir) = app_with_code_viewer(0);
        let now = Instant::now();

        app.set_code_line_highlight(1, now);

        assert_eq!(app.code_line_highlight_at(now), None);
        assert_eq!(app.code_line_highlight_remaining_at(now), None);
    }

    #[test]
    fn a_failed_code_open_clears_the_highlight_even_without_a_viewer() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("main.py");
        std::fs::write(&path, "line 1\nline 2\n").expect("write code");
        let mut app = app_with(vec![entry("main.py", false)]);
        app.open_code(&path);
        app.set_code_line_highlight(2, Instant::now());
        assert!(app.code_line_highlight().is_some());

        // Attempting a missing file clears the state even though no viewer
        // replaces the (still open) previous one.
        let missing = dir.path().join("missing.py");
        app.open_code(&missing);

        assert_eq!(app.code_line_highlight(), None);
        assert_eq!(app.code_line_highlight_remaining(), None);
    }
}
