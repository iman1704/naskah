//! Messages accepted by the app and effects the event loop executes.

use std::path::PathBuf;

use crossterm::event::KeyEvent;

use crate::browser::{BrowserError, CodeExtensions, Entry, FolderScan};
use crate::history::Commit;
use crate::links::NoteIndex;
use crate::note_meta::NoteMeta;
use crate::search::Snapshot;

/// Input or filesystem result delivered to [`crate::app::App::update`].
#[derive(Debug)]
pub enum Msg {
    /// A key press from the terminal.
    Key(KeyEvent),
    /// The terminal size changed.
    Resize { width: u16, height: u16 },
    /// A directory listing requested by an effect has loaded.
    DirectoryLoaded {
        path: PathBuf,
        entries: Vec<Entry>,
        reselect: Option<PathBuf>,
    },
    /// A requested directory listing failed.
    DirectoryLoadFailed { error: BrowserError },
    /// The watcher noticed a change inside `dir`.
    WatcherEvent { dir: PathBuf },
    /// The open note changed on disk and should be re-rendered.
    NoteChanged { path: PathBuf },
    /// A coalesced watcher batch names vault paths for the link index, or asks
    /// for a full metadata fast-path rescan when no paths are available.
    VaultChanged { paths: Vec<PathBuf>, rescan: bool },
    /// A refreshed listing for the current directory arrived.
    RefreshLoaded { dir: PathBuf, entries: Vec<Entry> },
    /// A refresh (or the watcher itself) failed; the listing is unchanged.
    RefreshFailed { error: String },
    /// A background link-index scan completed. `wikilinks` guards against
    /// stale results after the setting changed meanwhile.
    IndexLoaded { index: NoteIndex, wikilinks: bool },
    /// Background metadata for visible notes arrived.
    NoteMetaLoaded(Vec<(PathBuf, Option<NoteMeta>)>),
    /// The background full search snapshot arrived for `request_id`.
    SearchLoaded { snapshot: Snapshot, request_id: u64 },
    /// Background folder preview/children scans arrived for `dir`'s listing.
    FolderScansLoaded {
        dir: PathBuf,
        scans: Vec<(PathBuf, FolderScan)>,
    },
    /// A history load requested by an effect completed.
    HistoryLoaded { commits: Vec<Commit> },
    /// A history load failed.
    HistoryLoadFailed { error: String },
}

/// Work the event loop must perform outside the app state.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    /// Read a directory and report back with [`Msg::DirectoryLoaded`] or
    /// [`Msg::DirectoryLoadFailed`].
    LoadDirectory {
        path: PathBuf,
        reselect: Option<PathBuf>,
    },
    /// Re-read the current directory after a watcher event or an editor exit.
    /// Success reports back with [`Msg::RefreshLoaded`], failure with
    /// [`Msg::RefreshFailed`]; the listing is reconciled, not reset.
    RefreshDirectory { dir: PathBuf },
    /// Persist these extensions to the config denylist and refresh the listing.
    IgnoreExtensions { extensions: Vec<String> },
    /// Open `path` in the external editor. The event loop suspends the
    /// terminal around the editor and refreshes afterwards.
    OpenEditor { path: PathBuf },
    /// Open an external URL with the configured link opener.
    OpenExternal { url: String },
    /// Load commits touching `path` from the local git log and report back
    /// with [`Msg::HistoryLoaded`] or [`Msg::HistoryLoadFailed`].
    LoadHistory { path: PathBuf },
    /// Scan the vault into the link index off the critical path.
    BuildIndex { root: PathBuf, wikilinks: bool },
    /// Read the full search snapshot off the critical path. `code` carries
    /// the configured code visibility so allowed code files join the scan
    /// by filename only, and `respect_gitignore` hides ignored paths.
    BuildSearch {
        root: PathBuf,
        code: CodeExtensions,
        respect_gitignore: bool,
        request_id: u64,
    },
    /// Load metadata for notes that are not cached yet.
    LoadNoteMeta { paths: Vec<PathBuf> },
    /// Compute previews/child counts for the folders of `dir`'s listing,
    /// applying `.gitignore` rules from `root` when enabled.
    ScanFolders {
        root: PathBuf,
        dir: PathBuf,
        folders: Vec<PathBuf>,
        respect_gitignore: bool,
    },
}
