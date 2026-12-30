# `app`

Source: `src/app/mod.rs`, `src/app/message.rs`, `src/app/update.rs`, `src/app/selection.rs`, `src/app/clipboard.rs`, `src/app/prompt.rs`, `src/app/refresh.rs`, `src/app/links.rs`, `src/app/history.rs`, `src/app/search.rs`, `src/app/reader_search.rs`, `src/app/code_search.rs`

## Purpose

Owns the browser's, reader's, and code viewer's UI state and turns input into state changes or effects. Rendering lives in `src/ui`; directory reads are requested through effects and executed by the event loop, while a note is read and rendered synchronously by `src/reader` and a code/text file is read and highlighted synchronously by `src/code`. Index builds, search scans, visible-note metadata, and folder scans are background loads requested as effects and merged when their results arrive, so startup draws the first frame without walking the vault.

## What it handles

- The notes root and current directory, the current listing, cursor entry, scroll offset, viewport size, terminal size, status, error, help state, and quit flag.
- The active UI color `Theme` (built-in by default; the binary assigns the theme loaded with the config). Renderers borrow it from `App`; the app itself never reloads or picks themes.
- The open reader and its rendered markdown: `enter` on a note reads and renders it with the active theme's reader and syntax colors, `h`/`l` and left/right move through reader history (previous falls back to the browser at the oldest note, next is a no-op at the newest), `q`/`esc` return to the browser with the cursor and selection unchanged, and `j`/`k`, `PageDown`/`PageUp`, and `g`/`G` scroll the rendered note. `open` receives the shared Kitty image picker so block images render as terminal graphics where supported; under Zellij the reader opens in painter mode instead (see `docs/zellij_images.md`). Both modes prefetch through the app's `ImageStore` and refresh the open reader when images finish loading.
- Reader live reload: `Msg::NoteChanged` calls `apply_note_changed`, which reloads the open note through `Reader::reload_if_changed` (skipping a duplicate report when the file stamp matches the last load) and re-renders it at the reading ratio; the link index is already refreshed by `Msg::VaultChanged` (or `apply_editor_exit`). Reports for other paths are ignored, and a note that can no longer be read closes the reader with the failure in the browser message row. Watch and editor failures stay visible in the reader help row; a shown `error` clears on the next non-quit reader key while `watcher_error` stays until the next successful refresh.
- Code viewer: `enter` on a file entry dispatches by kind — markdown notes open in the reader, code/text entries open in the read-only `CodeViewer` — while folders emit `Effect::LoadDirectory`. Opening reads synchronously with `CodeViewer::open(path, code::content_height(terminal_height), theme)`; binary, non-UTF-8, unreadable, over-2-MiB, or over-100k-line files stay in the browser with the error in the message row and leave the cursor and listing untouched. The viewer supports `j`/`Down`, `k`/`Up`, `PageDown`/`PageUp`, `g`/`Home`, `G`/`End`, `e` (emit `Effect::OpenEditor` for the open file), `q`/`Esc`/`h`/`Left` (close back to the browser with the cursor unchanged — with no search active, `Esc` behaves like the others), and Ctrl-C quit; `t` is ignored and plain digits start `<n>g` line entry (see the detailed navigation paragraph below), and code files never enter reader history, link state, or the link index; search includes their filenames when `App::code_extensions` allows them. The watcher keeps a file watch on the open code path through the same mechanism as the reader; `Msg::NoteChanged` reloads the viewer through `reload_if_changed`, preserving the scroll position and keeping the last good content with the error in the help row if a reload fails. `apply_editor_exit` reloads the open code file for `e` round-trips without reindexing it into the link index. Resizing updates the viewer viewport without reflowing lines.
- Code viewer in-file search: mirrors reader in-note search. The app owns only the query prompt's byte cursor (`App::code_search_cursor`, reset whenever a search starts, confirms, cancels, clears, the viewer closes, or a file opens); the query text, matches, current match, and highlight ranges live in the open `CodeViewer` (`docs/code.md`), which recomputes them on reload and keeps them valid on resize. Routing in `handle_code_key`: an editing search prompt takes every key after Ctrl-C — printable characters insert at the cursor (including `j`/`k`/`q`/`g`/`n`/`N`/`e`/digits/`/`, with Ctrl/Alt/Cmd chords never typing), Backspace/Delete and the shared prompt word/line hotkeys edit the query, and every text change is pushed to the viewer with `update_search_query` so matches scroll live; `Enter` confirms via `confirm_search` (an empty query clears the search), `Esc` cancels via `cancel_search` and clears it; the editing prompt takes precedence over a shown `error` while typing. In the normal viewer state, `/` calls `start_search` (clearing any prior search first) and opens the empty prompt, so `/` on a confirmed search restarts cleanly; with a confirmed search, `n`/`N` call `next_match`/`previous_match` (no-ops with no matches, wrapping past the ends, gated by the plain-key `prompt::is_typing` rule) and clear a shown `error` like other non-quit keys — with no active search they are ignored but still clear it — and `Esc` first clears the confirmed search via `clear_search` and stays in the viewer, only closing with no active search. Movement and `e` keep working with a confirmed search active; same-file reloads (watcher/editor) and the `e` round-trip keep the search (the viewer recomputes matches itself), while closing the viewer, opening another file (`open_code`), or a failed open's replacement all start clean, and closing resets the prompt cursor. `App::code_search_view()` exposes the render model: `CodeSearchView::Editing { query, cursor }` (byte cursor on a char boundary, for block-cursor rendering) while editing, `CodeSearchView::Confirmed { query, position, total }` (one-based position, 0 when no matches) once confirmed, and `None` otherwise.
- Link index and navigation: `App` owns a `links::NoteIndex` built for the vault root (with the `wikilinks` setting) by a background scan (`Effect::BuildIndex` -> `Msg::IndexLoaded`) queued at startup — including via a same-value `set_wikilinks` call — and whenever `set_wikilinks` changes the setting, with repeats deduplicated while a build is pending or a ready index already matches the setting; until the first scan lands, link actions report the index is still loading and opening a note extracts that one note on demand; the recursive vault watcher keeps the index current while running, and opening a note does not walk the vault. `Msg::VaultChanged { paths, rescan }` applies the coalesced recursive-vault watcher batch through `apply_vault_changed`: only reported markdown files are re-extracted, non-markdown files are ignored, a batch that needs reconciliation triggers at most one fast-path rescan, and a path-less event asks for the full fast-path rescan. Resolution is on demand from the current entries, so updating one entry re-resolves every affected outlink without touching other notes. In the reader, digits start and extend a pending link number, Backspace edits it, Esc cancels, Enter follows it, and any other key cancels entry then runs normally. The help-row preview comes from `resolve(ordinal)` with unresolved/ambiguous/heading-not-found state suffixes. Resolved links open the target in the same reader after pushing the current note and scroll onto `reader_history` and clear `reader_forward_history`; same-note anchors scroll to the heading; external links emit `Effect::OpenExternal`; unresolved links ask `create note? (y/N)` and create a blank note through `create_from_unresolved`; ambiguous links open a numbered chooser; a missing heading opens the note at the top with a `heading not found` notice. `h`/Left and `l`/Right move through history; previous at the oldest entry leaves the reader. Chooser and create-confirmation keys are handled before normal reader keys.
- Reader in-note search: the app owns only the query prompt's byte cursor (`App::reader_search_cursor`, reset whenever a search starts, confirms, cancels, clears, or the note changes); the query text, matches, current match, and highlight ranges live in the open `Reader` (`docs/reader.md`), which recomputes them on reload/reflow. Routing in `handle_reader_key`: the link-create confirmation and ambiguous-link chooser keep priority, then an editing search prompt takes every key — printable characters insert at the cursor (including `j`/`k`/`q`/`g`/`n`/`N`/`e`/digits/`/`, with Ctrl/Alt/Cmd chords never typing and Ctrl-C still quitting), Backspace/Delete and the shared prompt word/line hotkeys edit the query, and every text change is pushed to the reader with `update_search_query` so matches scroll live; `Enter` confirms via `confirm_search` (an empty query clears the search), `Esc` cancels via `cancel_search` and clears it. A pending link number also still yields: any non-number key cancels entry and falls through, so `/` after digits opens a fresh prompt cleanly. In the normal reader state, `/` calls `Reader::start_search` (clearing any prior search) and opens the empty prompt; with a confirmed search, `n`/`N` call `next_match`/`previous_match` (no-ops with no matches, wrapping past the ends), and `Esc` first clears the confirmed search via `clear_search` and stays in the reader — only with no active search does `Esc` close the reader like `q`. Movement, `e`, `h`/`l` history, and digit link-number entry keep working with a confirmed search active. Closing the reader, opening another note (`open_reader`, link follows, reader history previous/next that change the note, create-from-unresolved) all clear the search through `reset_reader_link_state`; same-note anchor scrolls also clear it (link navigation always starts clean). Same-note reloads (watcher/editor) and the `e` editor round-trip keep the search, since the reader recomputes matches itself; a reload failure closes the reader (and clears the cursor) with the usual error. Error/link-notice dismissal matches normal reader keys: any non-quit key while editing or pressing `Esc` to clear a confirmed search clears them first. `App::reader_search_view()` exposes the render model: `ReaderSearchView::Editing { query, cursor }` (byte cursor on a char boundary, for block-cursor rendering) while editing, `ReaderSearchView::Confirmed { query, position, total }` (one-based position, 0 when no matches) once confirmed, and `None` otherwise.
- Reader editing: `e` in the reader emits `Effect::OpenEditor` for the open note; the event loop refreshes the listing and calls `apply_editor_exit`, which force-reindexes the edited file with `NoteIndex::reindex_file` (without waiting for the watcher) and re-renders the reader if it still shows that note. The watcher batch from the same save finds the index and reader stamps already current, so it does not re-parse or re-render the note. `e` in the code viewer follows the same editor round-trip, but reloads/highlights the code file at the same scroll position and never adds it to the link index.
- Image completions: `refresh_reader_images` asks the open reader to re-render after background loads. The event loop drains a batch of completions and calls it once, then redraws; a render failure closes the reader and reports in the browser message row.
- Read or render failures stay in the browser and appear in the message row. Ctrl-C still quits while the reader is open.
- History view: `t` while browsing opens a full-screen, read-only commit history for the vault root and emits `Effect::LoadHistory`. The history state is `Loading`, `Ready(Vec<Commit>)`, `Empty`, or `Error(String)`; `Msg::HistoryLoaded` and `Msg::HistoryLoadFailed` fill it. `j`/`k`/arrows move by commit, `PageDown`/`PageUp` move through rendered lines, `g`/`Home` and `G`/`End` jump to newest/oldest, `Enter`/`Space` toggle the cursor commit, `Right`/`l` expand and `Left`/`h` collapse, `t`/`Esc`/`q` close, and Ctrl-C quits. Expansion only applies to commits with a body; each commit expands independently. Scrolling is tracked in rendered lines (wrapped bodies and blank lines included), and movement, paging, expansion, collapse, and resize keep the cursor commit visible. Reopening starts a fresh load with every row collapsed. While history is open, all other browser keys do nothing and the browser state is preserved untouched so closing restores it exactly. History is not opened from the reader.
- Search view: the binary calls `App::start_search_index()` after configuring `code_extensions`, which queues `Effect::BuildSearch { root, code, respect_gitignore, request_id }` once at startup; the event loop runs `search::Snapshot::scan_filtered(&root, &code, respect_gitignore)` on a dedicated `naskah-search` thread and delivers `Msg::SearchLoaded { snapshot, request_id }`. The full snapshot is retained in `App::search_index` as an `Arc` for the whole session. `/` while browsing (committing an active visual range first) opens a full-screen search immediately with no synchronous filesystem scan and no `BuildSearch` effect when the retained snapshot exists: the view shares the `Arc` without cloning vault data and is ready immediately. If no snapshot exists yet, open reuses an in-flight eager build or queues one, and builds a metadata-only fallback from `App.index` (`Snapshot::from_index`, zero disk I/O) when the link index is ready or `Snapshot::empty()` otherwise; the view shows `body_pending` until that build lands, and `Msg::IndexLoaded` refreshes the metadata fallback only while no retained snapshot exists. Code files match by filename only, with no body text. `Msg::SearchLoaded` is accepted only when its `request_id` matches `App::search_request`; it stores the new snapshot, replaces any open view's shared snapshot preserving the cursor's selected result by relative path, and applies any watcher/editor changes queued while the build was in flight. Stale request ids are ignored. Watcher/editor updates (`Msg::VaultChanged` and `apply_editor_exit`) reconcile the retained snapshot in place with `Snapshot::refresh_paths` while search is closed; paths reported while search is open are queued and applied when the view closes (or folded into a landing build). An existing directory returns `NeedsRescan`, which queues a background `BuildSearch` while the old snapshot stays usable; directory reports with `rescan` do the same. Closing search keeps the retained snapshot, so reopening does no indexing work. Query editing reuses the footer prompt's byte-cursor model: printable keys insert characters (including `j`, `k`, `q`, `t`, and `g`; Ctrl/Alt/Cmd chords never type), Backspace/Delete remove, Left/Right/Home/End move by character or to the line edges, and macOS/readline-style cursor hotkeys work too (Option+Left/Right or Ctrl+Left/Right or Alt+b/f move by word, Cmd+Left/Right, Cmd+Up/Down, or Ctrl+A/E jump to the query edges, Option/Ctrl+Backspace, Ctrl+W, or Option+Backspace delete a word backward, Option/Ctrl+Delete or Alt+d delete a word forward, Cmd+Backspace or Ctrl+U delete to the start, and Cmd+Delete or Ctrl+K delete to the end). Any query change re-scores the current snapshot in memory and resets the result cursor to the first hit; no files are re-read while typing. Down/Up and PageDown/PageUp move by result, movement and resize keep the cursor visible, Enter opens the cursor note hit in the reader with a fresh reader history and scrolls to its best hit (heading with duplicate occurrence, matching body line, or top for title/path/description), while a code hit closes search and opens the code viewer at the top (open errors stay in the browser message row), and Esc closes search leaving the browser exactly as it was and retaining the snapshot. Changes reported while search is open appear on the next open; there are no live updates inside the open view. Ctrl-C still quits. `/` does nothing in the history view, help overlay, prompt, or confirmation; in the reader it opens the in-note search prompt instead (see the reader search bullet below). Search is not opened while another screen or prompt owns the keys.
- Multi-selection: `Space` toggles the cursor entry; `v` starts a Vim-style range at the cursor that `j`/`k` extend, and a second `v` commits the range. `Space` is ignored while a visual range is active.
- The internal clipboard: `y` copies and `x` cuts the effective selection, which falls back to the cursor entry when nothing is selected. The clipboard survives navigation; `y`/`x` leave the selection intact until paste or `esc`.
- Copy/cut status messages (`copied <name>`, `cut <name>`, `<n> items`) and the `nothing selected` status for an empty listing.
- The new note (`a`), new folder (`A`), and rename (`R`) prompts in the footer context row, with typing, arrow/Home/End movement, the same word/line cursor and delete hotkeys as search (Option/Ctrl chords, Cmd+Left/Right/Backspace/Delete, Ctrl+A/E/U/K/W, Alt+b/f/d), Backspace/Delete, prefilled rename names, `.md` handling, validation errors under the header, and `esc` cancel.
- Paste (`p`): copies or moves every clipboard entry into the current directory, drops missing sources, keeps copy entries for repeated pastes, removes moved cut entries, continues after failures with `<verb> <n> of <m> items: <error>` summaries, then refreshes and reselects the last pasted entry.
- Trash (`d`) with a `Trash "name"? (y/N)` confirmation: moves every confirmed entry to the flat XDG trash, continues after failures, refreshes onto the nearest remaining entry, and filters trashed paths out of the clipboard.
- Ignore extension (`i`): collects the lowercased extensions of the effective selection (falling back to the cursor entry) among code/text files and emits `Effect::IgnoreExtensions` plus a `RefreshDirectory` for the current folder (the event loop persists first, then refreshes; see `Effect::IgnoreExtensions` below). Folders, notes, and extensionless files contribute nothing; when no entry yields an extension the status is `nothing to ignore: select a code or text file` (or `nothing selected` on an empty listing). The selection is cleared so vanished entries cannot linger selected. Re-enabling an ignored extension is manual: remove it from `code_extensions_exclude` in the config file.
- Rename follows the renamed path (and queued descendants) in the clipboard. Renaming a code file preserves its source extension like the `.md` rule for notes.
- `esc` priority: an open prompt or trash confirmation cancels first, then the help overlay closes, and otherwise one press clears visual mode, all selections, and the clipboard.
- Any non-visual key commits the active visual range before running its action, so ranges never leak into unrelated behavior. Rename, edit, and open always use the cursor entry.
- The row model: `FOLDERS` plus one file section — `FILES` when any code entry is present, with notes first, code files grouped by extension, and a single total count; otherwise `NOTES` with its note count — one blank gap between non-empty sections, and entry rows. Cursor and scroll positions are tracked in rendered rows, so labels and the gap are accounted for.
- Note metadata cache: `note_meta` holds metadata for markdown notes that have been visible in the list viewport; code files are never queued into it or invalidated as notes. Whenever navigation, scrolling, resizing, a listing load, or a refresh can change the visible note rows, the app queues the uncached ones (deduplicated via `meta_pending`) for a background load, which merges through `insert_loaded` when it lands; changed stamps are invalidated on refresh so fresh content reloads. Listing loads and refreshes prune cached paths that are no longer in the listing. Content-only saves reported by the watcher invalidate the changed note's cache entry and reload visible metadata through `refresh_changed_entries`. The cache is never read from `ui::draw`, which only calls its pure `cached` lookup. `note_count()` counts markdown notes only, not code files.
- Navigation: `j`/down, `k`/up, `PageDown`/`PageUp`, `g`/`Home`, `G`/`End`, `h`/left/backspace for the parent, and `l`/right/enter to open.
- Opening a folder returns `Effect::LoadDirectory`; opening a note loads it into the reader; opening a code/text entry loads it into the code viewer. `list_with` with the app's `CodeExtensions` drives all runtime directory listings, while the markdown-only default stays available for callers that want it.
- `e` opens the cursor note or code file in the external editor via `Effect::OpenEditor` and is restricted to the cursor entry like rename. Folders and empty listings report a status instead.
- Parent navigation stops at the configured notes root. Returning to a parent reselects the child directory it came from.
- Directory listings loaded or failed by the event loop. Loading a new listing clears the selection and visual range but keeps the clipboard.
- Live refresh: a `WatcherEvent` for the current directory returns `Effect::RefreshDirectory`. The watcher reports direct listing changes and any change below the current directory, including nested note saves, so folder previews update live without navigation. Content-only saves of notes in the current directory do not trigger a listing reload; `Msg::VaultChanged` calls `refresh_changed_entries` to update their modification time and invalidate cached metadata, so dates, descriptions, and word counts update live. `RefreshLoaded` reconciles the listing: the cursor stays on its entry (clamped when it is gone), surviving selections are kept, the active visual range commits first, and the clipboard, prompts, confirmation, help, status, and error state are left alone. Identical listings only update modification times; already-scanned folder previews and children are preserved, and a nested vault change clears the affected folder's preview so it rescans in the background. Reports for other directories are stale and ignored.
- Failed refreshes keep the last listing and show the failure in `watcher_error` (rendered in the message row). The next successful refresh or navigation clears it, so navigation doubles as a retry.
- Resize handling: recomputes the visible list height and keeps the cursor row visible. When a note is open, the reader is reflowed to the new column width and clamped to the new viewport height; a reflow failure closes the reader and shows the error in the browser.
- Help overlay state and message dismissal.

## What it does not handle

- Reading directories. The event loop executes listing effects with `browser::list_filtered(&App::root, path, &App::code_extensions, App::respect_gitignore)`, and folder scans carry `root` and the same toggle to `browser::folder_scan_filtered`.
- Reading or highlighting code/text files for the code viewer. That belongs to `src/code`; the app only stores the `CodeViewer` and routes keys/reloads.
- Reading or rendering note bodies for the reader. That belongs to `src/reader`; note metadata reading lives behind `src/note_meta`'s cache.
- Running git and parsing commit history. That belongs to `src/history`; the app only holds the loaded commits and view state.
- Scanning the vault for search, parallel parsing, incremental path refresh, normalising fields, weighted scoring, tie-breaks, and snippet selection. That belongs to `src/search`; the app owns only the interactive `SearchView` state, retained snapshot lifecycle, and refresh/rebuild scheduling.
- Drawing either screen. That belongs to `src/ui`.
- Running the external editor/opener, background scans, or watching directories. The event loop owns the `watch` watcher, runs `Effect::BuildSearch` scans on the dedicated search thread, suspends the terminal around `editor::run`, and runs the configured link opener; the app only emits effects and reconciles results.
- Startup errors. The binary reports those to stderr.

## Dependencies

- `std::path` — root, current directory, and reselection paths.
- `crossterm` — `KeyCode`, `KeyEvent`, and modifiers.
- `crate::browser` — `Entry`, `EntryKind`, `CodeExtensions`, and `BrowserError`.
- `crate::code` — reading, highlighting, scrolling, and reloading the open code file.
- `crate::note_meta` — the parsed note metadata cache.
- `crate::files` — synchronous create, rename, copy, move, and trash.
- `crate::history` — commit data loaded by the event loop for the history view.
- `crate::images` — the process-wide image store shared with the reader.
- `crate::links` — the in-memory note/link index, resolver, follow actions, and unresolved-note creation.
- `crate::reader` — reading, rendering, and scrolling the open note.
- `crate::search` — the vault snapshot, ranked search results, and best-hit landing data.
- `crate::ui::theme` — the `Theme` value rendered by `src/ui`.

## Public API

```rust
pub const CHROME_ROWS: u16 = 5;
pub const HISTORY_CHROME_ROWS: u16 = 3;
pub const TIMELINE_WIDTH: usize = 3;
pub const SEARCH_CHROME_ROWS: u16 = 4;

pub fn reading_width(width: u16) -> u16;
pub fn reading_height(height: u16) -> usize;

pub enum Section { Folders, Notes, Files }
pub enum ListRow { Section(Section), Gap, Entry(usize) }

pub enum DateMode { Full, Short, None }
impl DateMode {
    pub fn for_width(width: u16) -> Self;
    pub fn format(self) -> Option<&'static str>;
    pub fn width(self) -> usize;
}

pub fn timeline_visible(width: u16) -> bool;
pub fn subject_column(width: u16) -> usize;

pub enum HistoryState { Loading, Ready(Vec<Commit>), Empty, Error(String) }
pub enum HistoryLine {
    Header { commit: usize },
    Body { commit: usize, text: String },
}

pub struct HistoryView {
    pub state: HistoryState,
    pub cursor: usize,
    pub scroll: usize,
    pub viewport: usize,
    pub width: u16,
    pub expanded: HashSet<usize>,
}

pub struct App {
    pub root: PathBuf,
    pub notes_dir: PathBuf,
    pub entries: Vec<Entry>,
    pub note_meta: NoteMetaCache,
    pub cursor: usize,
    pub scroll: usize,
    pub viewport: usize,
    pub terminal_width: u16,
    pub terminal_height: u16,
    pub reader: Option<Reader>,
    pub code_view: Option<CodeViewer>,
    pub code_line_numbers: bool,
    pub code_extensions: CodeExtensions,
    pub config_path: Option<PathBuf>,
    pub respect_gitignore: bool,
    pub history: Option<HistoryView>,
    pub search: Option<SearchView>,
    pub index: NoteIndex,
    pub wikilinks: bool,
    pub reader_history: Vec<ReaderPosition>,
    pub reader_forward_history: Vec<ReaderPosition>,
    pub link_entry: Option<String>,
    pub link_chooser: Option<LinkChooser>,
    pub link_create: Option<PendingLinkCreate>,
    pub link_notice: Option<String>,
    pub reader_search_cursor: usize,
    pub code_search_cursor: usize,
    pub code_line_entry: Option<String>,
    pub images: ImageStore,
    pub image_picker: Option<ImagePicker>,
    pub zellij_painter: bool,
    pub zellij_cell: (u16, u16),
    pub zellij_ids: Vec<u32>,
    pub status: Option<String>,
    pub error: Option<String>,
    pub selection: HashSet<PathBuf>,
    pub visual: bool,
    pub anchor: usize,
    pub clipboard: Clipboard,
    pub prompt: Option<Prompt>,
    pub confirm: Option<Confirm>,
    pub help_visible: bool,
    pub theme: Theme,
    pub watcher_error: Option<String>,
    pub should_quit: bool,
    pub index_ready: bool,
    pub search_request: u64,
    pub search_index: Option<Arc<Snapshot>>,
    pub search_index_pending: bool,
}

pub struct Clipboard {
    pub entries: Vec<Entry>,
    pub cut: bool,
}

impl Clipboard {
    pub fn active(&self) -> bool;
    pub fn has(&self, path: &Path) -> bool;
    pub fn clear(&mut self);
}

pub enum PromptKind { NewNote, NewFolder, Rename }

pub struct Prompt {
    pub kind: PromptKind,
    pub target: PathBuf,
    pub value: String,
    pub cursor: usize,
}

pub struct Confirm {
    pub entries: Vec<Entry>,
}

impl Confirm {
    pub fn question(&self) -> String;
}

impl App {
    pub fn new(notes_dir: PathBuf, entries: Vec<Entry>) -> Self;
    pub fn rows(&self) -> Vec<ListRow>;
    pub fn resize(&mut self, width: u16, height: u16);
    pub fn refresh_reader_images(&mut self);
    pub fn set_wikilinks(&mut self, wikilinks: bool);
    pub fn rebuild_index(&mut self);
    pub fn start_search_index(&mut self);
    pub fn reader_link_view(&self) -> ReaderLinkView;
    pub fn reader_search_view(&self) -> Option<ReaderSearchView>;
    pub fn code_search_view(&self) -> Option<CodeSearchView>;
    pub fn code_line_highlight(&self) -> Option<usize>;
    pub fn expire_code_line_highlight(
        &mut self,
        now: std::time::Instant,
    ) -> bool;
    pub fn code_line_highlight_remaining(
        &self,
    ) -> Option<std::time::Duration>;
    pub fn note_count(&self) -> usize;
    pub fn position(&self) -> (usize, usize);
    pub fn update(&mut self, msg: Msg) -> Vec<Effect>;
    pub fn in_visual_range(&self, index: usize) -> bool;
    pub fn entry_selected(&self, index: usize) -> bool;
    pub fn selected_entries(&self) -> Vec<Entry>;
    pub fn operation_entries(&self) -> Vec<Entry>;
    pub fn toggle_selection(&mut self);
    pub fn toggle_visual(&mut self);
    pub fn commit_visual(&mut self);
    pub fn cancel_browser(&mut self) -> bool;
    pub fn copy_selection(&mut self);
    pub fn cut_selection(&mut self);
    pub fn open_new_note(&mut self);
    pub fn open_new_folder(&mut self);
    pub fn open_rename(&mut self);
    pub fn handle_prompt_key(&mut self, key: KeyEvent) -> Vec<Effect>;
    pub fn request_trash(&mut self);
    pub fn handle_confirm_key(&mut self, key: KeyEvent) -> Vec<Effect>;
    pub fn do_paste(&mut self) -> Vec<Effect>;
    pub fn apply_refresh(&mut self, dir: &Path, entries: Vec<Entry>);
    pub fn apply_note_changed(&mut self, path: &Path);
    pub fn apply_vault_changed(&mut self, paths: &[PathBuf], rescan: bool);
    pub fn apply_editor_exit(&mut self, path: &Path);
    pub fn refresh_changed_entries(&mut self, paths: &[PathBuf]);
    pub fn refresh_failed(&mut self, error: String);
}

pub enum Msg {
    Key(KeyEvent),
    Resize { width: u16, height: u16 },
    DirectoryLoaded { path: PathBuf, entries: Vec<Entry>, reselect: Option<PathBuf> },
    DirectoryLoadFailed { error: BrowserError },
    WatcherEvent { dir: PathBuf },
    NoteChanged { path: PathBuf },
    VaultChanged { paths: Vec<PathBuf>, rescan: bool },
    RefreshLoaded { dir: PathBuf, entries: Vec<Entry> },
    RefreshFailed { error: String },
    HistoryLoaded { commits: Vec<Commit> },
    HistoryLoadFailed { error: String },
    SearchLoaded { snapshot: Snapshot, request_id: u64 },
}

pub enum Effect {
    LoadDirectory { path: PathBuf, reselect: Option<PathBuf> },
    RefreshDirectory { dir: PathBuf },
    IgnoreExtensions { extensions: Vec<String> },
    OpenEditor { path: PathBuf },
    OpenExternal { url: String },
    LoadHistory { path: PathBuf },
    BuildSearch {
        root: PathBuf,
        code: CodeExtensions,
        respect_gitignore: bool,
        request_id: u64,
    },
}

impl HistoryView {
    pub fn new(width: u16, height: u16) -> Self;
    pub fn resize(&mut self, width: u16, height: u16);
    pub fn set_loaded(&mut self, commits: Vec<Commit>);
    pub fn set_error(&mut self, error: String);
    pub fn is_loading(&self) -> bool;
    pub fn position(&self) -> (usize, usize);
    pub fn cursor_commit(&self) -> Option<&Commit>;
    pub fn lines(&self) -> Vec<HistoryLine>;
    pub fn move_cursor_by(&mut self, delta: isize);
    pub fn page_down(&mut self);
    pub fn page_up(&mut self);
    pub fn top(&mut self);
    pub fn bottom(&mut self);
    pub fn toggle_cursor(&mut self);
    pub fn expand_cursor(&mut self);
    pub fn collapse_cursor(&mut self);
}

pub struct SearchView {
    pub query: String,
    pub query_cursor: usize,
    pub snapshot: Arc<Snapshot>,
    pub results: Vec<SearchResult>,
    pub cursor: usize,
    pub scroll: usize,
    pub viewport: usize,
    pub width: u16,
    pub request_id: u64,
    pub body_pending: bool,
}

impl SearchView {
    pub fn new(snapshot: Snapshot, width: u16, height: u16) -> Self;
    pub fn new_shared(snapshot: Arc<Snapshot>, width: u16, height: u16) -> Self;
    pub fn loading(snapshot: Snapshot, width: u16, height: u16, request_id: u64) -> Self;
    pub fn loading_shared(
        snapshot: Arc<Snapshot>,
        width: u16,
        height: u16,
        request_id: u64,
    ) -> Self;
    pub fn replace_snapshot(&mut self, snapshot: Snapshot, body_pending: bool);
    pub fn replace_snapshot_shared(&mut self, snapshot: Arc<Snapshot>, body_pending: bool);
    pub fn resize(&mut self, width: u16, height: u16);
    pub fn is_hint(&self) -> bool;
    pub fn position(&self) -> (usize, usize);
    pub fn cursor_result(&self) -> Option<&SearchResult>;
    pub fn insert_char(&mut self, character: char);
    pub fn backspace(&mut self);
    pub fn delete(&mut self);
    pub fn delete_word_backward(&mut self);
    pub fn delete_word_forward(&mut self);
    pub fn delete_to_start(&mut self);
    pub fn delete_to_end(&mut self);
    pub fn move_query_left(&mut self);
    pub fn move_query_right(&mut self);
    pub fn move_query_word_left(&mut self);
    pub fn move_query_word_right(&mut self);
    pub fn query_home(&mut self);
    pub fn query_end(&mut self);
    pub fn move_cursor_by(&mut self, delta: isize);
    pub fn page_down(&mut self);
    pub fn page_up(&mut self);
    pub fn ensure_cursor_visible(&mut self);
}

pub struct ReaderPosition { pub path: PathBuf, pub scroll: usize }
pub struct LinkChooser { pub ordinal: usize, pub candidates: Vec<PathBuf> }
pub struct PendingLinkCreate { pub ordinal: usize, pub target: String }
pub struct ReaderLinkView { pub help: Option<String>, pub chooser: Option<LinkChooserView> }
pub struct LinkChooserView { pub title: String, pub choices: Vec<String> }

pub enum InlineSearchView {
    Editing { query: String, cursor: usize },
    Confirmed { query: String, position: usize, total: usize },
}
pub type ReaderSearchView = InlineSearchView;
pub type CodeSearchView = InlineSearchView;
```

- `cursor` indexes `entries`; `scroll` is the first rendered list row; `viewport` is the number of list rows available.
- `SEARCH_CHROME_ROWS` is the search header, query row, footer rule, and help row count; `SearchView::viewport` is the body row height after subtracting it (`height.saturating_sub(4)`). `SearchView::cursor` indexes ranked `results`, while `query_cursor` is a byte offset kept on character boundaries by the prompt boundary helpers. `SearchView::new` creates a ready view (`body_pending` false, `request_id` 0) and `new_shared` accepts a retained `Arc<Snapshot>` without cloning it; `SearchView::loading`/`loading_shared` set `body_pending` true for the given `request_id`; `replace_snapshot`/`replace_snapshot_shared` swap the snapshot, update `body_pending`, re-score, and preserve the cursor's selected result by relative path when still present. `start_search_index` queues one eager `Effect::BuildSearch` (carrying `App::code_extensions`) unless a snapshot or build already exists; each build request increments `App::search_request`, and `Msg::SearchLoaded` carrying the current id stores the retained snapshot and updates any open view while stale ids are ignored. `search_index` holds the session-lifetime full snapshot (including code entries), `search_index_pending` tracks an in-flight full build, and private dirty path/rescan fields accumulate changes reported while search is open or a build is pending. Returning to the browser after search never changes `notes_dir`, `entries`, `cursor`, `scroll`, selections, clipboard, prompt/confirm state, status, or error state.
- `CHROME_ROWS` is the header, message, footer rule, footer context, and help row count used by browser resize handling. `reading_width` and `reading_height` derive the centered reader column and content height; `code::content_height(height)` derives the code viewer body height (header, footer rule, help row subtracted). `Section::Files` is emitted with all non-directory entries when any code entry is present (one total count, notes before code); otherwise the file entries use `Section::Notes` exactly as before.
- `reader_history` / `reader_forward_history` are the back/forward reader navigation stacks (each a `ReaderPosition` path + scroll); following a new link pushes onto the back stack and clears the forward stack, and closing the reader discards both; `link_entry` holds digits while a number is pending, and `link_chooser`/`link_create` hold the two modal link flows. `link_notice` is the transient help-row message for invalid numbers and missing headings. `reader_link_view` builds the owned help text and chooser rows for the UI. `reader_search_cursor` is the byte cursor for the editing in-note search query (always on a char boundary, reset on start/confirm/cancel/clear/note change); the query, matches, and current match live in the open `Reader`, and `reader_search_view` snapshots them for the help row — `Editing` while typing (cursor clamped to a boundary), `Confirmed` with the one-based position (0 when there are no matches), `None` when no search is active. `code_search_cursor` is the same byte cursor for the code viewer search prompt (reset on start/confirm/cancel/clear/close/open); the query, matches, and current match live in the open `CodeViewer`, and `code_search_view` snapshots them for the help row with the same `Editing`/`Confirmed`/`None` shapes.
- `reader` is `None` on the browser screen and holds the rendered note plus scroll state on the reader screen; `code_view` is `None` while browsing and holds the open code file's highlighted lines and scroll state on the code viewer screen (the reader and code viewer are never open together). `code_extensions` is the browser's combined code visibility allowlist/denylist filter set from config (`CodeExtensions::markdown_only()` in `App::new`); exclusions also apply to directory refreshes and filename search, and grow at runtime when the event loop persists an `IgnoreExtensions` effect. `code_line_numbers` mirrors the config toggle for the viewer gutter, defaulting to `true` in `App::new` and assigned from `Config::code_line_numbers` by the binary, so the Markdown reader never shows a gutter. `code_line_entry` holds the digits typed for the code viewer's `<n>g` go-to-line keys while a number is pending (separate from the reader's `link_entry`); it resets when the viewer closes, when `open_code` opens or attempts another file, and on `g`/`G`/Backspace-to-empty/`Esc`/any unrelated key.

In the code viewer, plain (unmodified) digits start the go-to-line number `<n>g`, which calls `CodeViewer::go_to_line` — `0g` goes to the top, a visible target leaves the viewport in place, an offscreen target centers, and an out-of-range or overflowing number clamps to the bottom through the viewer rather than erroring; digits append or trim with Backspace, `Esc` cancels only the number, and any unrelated key (including `j`, `q`, or `/`) cancels it without running its normal action. `<n>G` always goes to the bottom; standalone `g`/`Home` and `G`/`End` keep their top/bottom jumps. Digits typed during an editing `/` search remain query text, never a number. `config_path` is the config file used to persist those exclusions (`None` until the binary assigns `Config::config_path`). `respect_gitignore` mirrors the config toggle (`false` in `App::new`) and is forwarded to listings, folder scans, and search. `image_picker` is detected once at startup by the binary and shared by every opened note; `None` keeps the text fallback.

A confirmed lowercase `<n>g` (`Enter` does not confirm) also records a private transient target-row highlight target and `Instant + 3s` deadline. `code_line_highlight()` returns the resolved one-based target while that deadline is still ahead — `0g` resolves to line 1, a valid requested line is used even when already visible and the scroll does not move, and out-of-range/overflow resolves to the last line. It returns `None` when absent, expired, or in an empty file; highlight state creation is prevented when `code_line_numbers` is false. A new `<n>g` replaces target and deadline; closing the viewer and opening or attempting to open another code file clear it, matching the `code_line_entry` reset paths. `<n>G`, standalone `g`/`G`/Home/End, and ordinary scrolling do not set or replace it. `expire_code_line_highlight(now)` clears state only at/past the deadline and returns `true` only for that clearing; the event loop checks it before drawing with `Instant::now()` and redraws when it returns `true`. `code_line_highlight_remaining()` returns the remaining window for capping the event poll, or zero at/past the deadline without panicking; the event loop caps either the 25ms image timeout or the 250ms normal timeout by it without continuous redraws. The deadline/state remains private to `App`; UI rendering is outside this module.
- `images` is the process-wide image store (`ImageStore::shared()`), cloned into every opened reader. The event loop drains its completions, calls `refresh_reader_images` once per batch, and redraws.
- File operations run synchronously inside `update`. `Effect::LoadDirectory` asks the event loop to call `browser::list_filtered` with `App::root`, `App::code_extensions`, and `App::respect_gitignore`, and feed the result back as a `Msg`, which clears the selection but keeps the clipboard. Search rebuilds and refresh paths pass `App::respect_gitignore` to `Snapshot::scan_filtered`/`refresh_paths_filtered`.
- `Effect::RefreshDirectory` reconciles instead of resetting: `apply_refresh` preserves the cursor and surviving selections, so external changes never steal the user's place. Reader state is independent and survives listing refreshes.
- `Effect::IgnoreExtensions { extensions }` is handled synchronously by the event loop: it persists the extensions to `code_extensions_exclude` via `config::exclude_extensions(App::config_path)`, and on success adds them to `App::code_extensions` (`with_exclusions_added`), sets the `ignored .rs, .py` status, and queues a search rebuild (`request_search_rebuild`) so filename search matches the new filter. The `RefreshDirectory` emitted alongside it runs after the persist (the loop pops effects from the end), so the refreshed listing already hides the ignored types. A missing config path or a persistence failure surfaces in `App::error` with the filter unchanged. `App::config_path` is `None` in `App::new`; the binary sets it from `Config::config_path`.
- `Effect::LoadHistory { path }` runs the local read-only git log for the vault root and reports back through `HistoryLoaded` or `HistoryLoadFailed`. `HistoryView::lines` lays out one header line per commit plus wrapped body lines for expanded commits; `scroll` indexes that rendered line list and `width` drives wrapping. `subject_column(width)` is the shared subject/body alignment column (timeline gutter, date column, caret, and gaps), `timeline_visible(width)` hides the gutter on very narrow terminals, and `DateMode` selects the full, shortened, or dropped local date column.
- `Msg::NoteChanged` calls `apply_note_changed`, which reloads the open reader or code viewer through `reload_if_changed` (skipping a duplicate for an unchanged file stamp) and preserves position; a failed code reload keeps the last good lines and shows the error, while a failed note reload closes the reader. The target's index entry is already refreshed by `Msg::VaultChanged` or `apply_editor_exit`, and code paths are never indexed. `Msg::VaultChanged` applies coalesced watcher paths to the index through `apply_vault_changed`, refreshes current-directory entry metadata through `refresh_changed_entries`, and reconciles or queues the retained search snapshot through `refresh_search_paths`. `Effect::OpenEditor` refreshes the listing, force-reindexes the edited file when it is markdown, refreshes its retained search entry, and then reloads the open note or code viewer if it still targets that path.

## Example

```rust
let entries = browser::list_filtered(
    &config.notes_dir,
    &config.notes_dir,
    &config.code_extensions,
    config.respect_gitignore,
)?;
let mut app = App::new(config.notes_dir, entries);
app.code_extensions = config.code_extensions;
app.config_path = Some(config.config_path.clone());
app.respect_gitignore = config.respect_gitignore;
app.start_search_index();

for effect in app.update(Msg::Key(key)) {
    if let Effect::LoadDirectory { path, reselect } = effect {
        let entries = browser::list_filtered(
            &app.root,
            &path,
            &app.code_extensions,
            app.respect_gitignore,
        )?;
        app.update(Msg::DirectoryLoaded { path, entries, reselect });
    }
}
```
