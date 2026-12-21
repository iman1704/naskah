//! Recursive vault watching for live listing, note, and link-index updates.
//!
//! The watcher runs on `notify`'s thread and reports back over a standard
//! library channel, so the single-threaded event loop stays free of an async
//! runtime. The vault root is watched recursively; a debounce worker coalesces
//! bursts of events (~100 ms of quiet) so atomic saves and their delete/create
//! pairs arrive as one batch. Every report is tagged with the directory or
//! note that was current when the burst started, so stale reports from a
//! previous directory are dropped.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notify::event::{DataChange, ModifyKind};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use thiserror::Error;

/// Quiet period after the last raw event before a coalesced batch is reported.
pub const DEBOUNCE: Duration = Duration::from_millis(100);

/// A report from the watcher worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchMessage {
    /// Something listing-relevant changed directly inside `dir`.
    Changed {
        /// The browser directory that was current when the burst started.
        dir: PathBuf,
    },
    /// The open note changed on disk and should be re-rendered.
    NoteChanged {
        /// The note that was open when the burst started.
        path: PathBuf,
    },
    /// Coalesced vault changes for the in-memory link index.
    VaultChanged {
        /// Paths named by the burst, in configured-root form, sorted and
        /// de-duplicated. A delete-then-create pair contributes one path.
        paths: Vec<PathBuf>,
        /// True when a path-less event asks for a full fast-path rescan.
        rescan: bool,
    },
    /// The watcher itself failed; live refresh stops until navigation retries.
    Failed {
        /// Human-readable failure for the message row.
        error: String,
    },
}

/// Errors from starting or re-pointing the folder watcher.
#[derive(Debug, Error)]
pub enum WatchError {
    #[error("could not start the file watcher: {0}")]
    Spawn(#[source] notify::Error),

    #[error("could not watch {}: {source}", .path.display())]
    Watch {
        path: PathBuf,
        #[source]
        source: notify::Error,
    },

    #[error("could not start the watch worker: {0}")]
    Thread(#[source] std::io::Error),
}

/// The directory and note the filters were using when a burst began.
#[derive(Debug, Clone, PartialEq, Eq)]
struct WatchFilter {
    watched: PathBuf,
    note: Option<PathBuf>,
}

/// A recursive watcher for the vault root.
///
/// `watched` is the browser directory whose direct children drive
/// [`WatchMessage::Changed`]; it defaults to the vault root and can be moved
/// with [`FolderWatcher::watch`] without restarting the recursive watch.
pub struct FolderWatcher {
    watcher: RecommendedWatcher,
    root: PathBuf,
    filter: Arc<Mutex<WatchFilter>>,
    receiver: mpsc::Receiver<WatchMessage>,
    watched: PathBuf,
    watched_note: Option<PathBuf>,
}

struct Session {
    watcher: RecommendedWatcher,
    receiver: mpsc::Receiver<WatchMessage>,
    filter: Arc<Mutex<WatchFilter>>,
}

enum StartError {
    Notify(notify::Error),
    Thread(std::io::Error),
}

impl FolderWatcher {
    /// Start watching `root` recursively and return the watcher plus its
    /// channel. Reports arrive on the channel; drain them with [`Self::drain`].
    pub fn spawn(root: &Path) -> Result<Self, WatchError> {
        let filter = WatchFilter {
            watched: root.to_path_buf(),
            note: None,
        };
        let session = start_session(root, filter).map_err(|error| match error {
            StartError::Notify(source) => WatchError::Spawn(source),
            StartError::Thread(source) => WatchError::Thread(source),
        })?;
        Ok(Self {
            watcher: session.watcher,
            root: root.to_path_buf(),
            filter: session.filter,
            receiver: session.receiver,
            watched: root.to_path_buf(),
            watched_note: None,
        })
    }

    /// The browser directory whose direct children are reported as `Changed`.
    pub fn watched(&self) -> &Path {
        &self.watched
    }

    /// The open note whose saves are reported as `NoteChanged`, if any.
    pub fn watched_note(&self) -> Option<&Path> {
        self.watched_note.as_deref()
    }

    /// Point the listing filter at `dir`.
    ///
    /// A directory inside the watched root keeps the recursive vault watch and
    /// only moves the listing filter. A directory outside it re-roots the
    /// recursive watch, preserving the open-note filter. Watching the same
    /// directory again is a no-op.
    pub fn watch(&mut self, dir: &Path) -> Result<(), WatchError> {
        if dir == self.watched {
            return Ok(());
        }
        if dir.starts_with(&self.root) {
            self.watched = dir.to_path_buf();
            let mut filter = self
                .filter
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            filter.watched = dir.to_path_buf();
            return Ok(());
        }
        let filter = WatchFilter {
            watched: dir.to_path_buf(),
            note: self.watched_note.clone(),
        };
        let session = start_session(dir, filter).map_err(|error| match error {
            StartError::Notify(source) => WatchError::Watch {
                path: dir.to_path_buf(),
                source,
            },
            StartError::Thread(source) => WatchError::Thread(source),
        })?;
        self.watcher = session.watcher;
        self.receiver = session.receiver;
        self.filter = session.filter;
        self.root = dir.to_path_buf();
        self.watched = dir.to_path_buf();
        Ok(())
    }

    /// Watch `note` for saves while it is open in the reader, or stop watching
    /// the note when passed `None`. The recursive vault watch already sees
    /// every note inside the root; this only updates the filter. Watching the
    /// same note again is a no-op.
    pub fn watch_note(&mut self, note: Option<&Path>) -> Result<(), WatchError> {
        if self.watched_note.as_deref() == note {
            return Ok(());
        }
        let wanted = note.map(Path::to_path_buf);
        {
            let mut filter = self
                .filter
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            filter.note = wanted.clone();
        }
        self.watched_note = wanted;
        Ok(())
    }

    /// Collect every pending watcher report without blocking.
    pub fn drain(&self) -> Vec<WatchMessage> {
        self.receiver.try_iter().collect()
    }
}

fn start_session(root: &Path, filter: WatchFilter) -> Result<Session, StartError> {
    let canonical_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let (raw_sender, raw_receiver) = mpsc::channel::<Event>();
    let (message_sender, message_receiver) = mpsc::channel::<WatchMessage>();
    let error_sender = message_sender.clone();
    let mut watcher = RecommendedWatcher::new(
        move |result: Result<Event, notify::Error>| match result {
            Ok(event) => {
                let _ = raw_sender.send(event);
            }
            Err(error) => {
                let _ = error_sender.send(WatchMessage::Failed {
                    error: error.to_string(),
                });
            }
        },
        notify::Config::default(),
    )
    .map_err(StartError::Notify)?;
    watcher
        .watch(root, RecursiveMode::Recursive)
        .map_err(StartError::Notify)?;

    let filter = Arc::new(Mutex::new(filter));
    let worker_filter = Arc::clone(&filter);
    let worker_root = root.to_path_buf();
    std::thread::Builder::new()
        .name("naskah-watch-debounce".to_owned())
        .spawn(move || {
            debounce_loop(
                raw_receiver,
                message_sender,
                worker_root,
                canonical_root,
                worker_filter,
            );
        })
        .map_err(StartError::Thread)?;
    Ok(Session {
        watcher,
        receiver: message_receiver,
        filter,
    })
}

/// Whether a `notify` event should reach the vault link index.
///
/// Everything except an access is relevant, including content-only writes and
/// events for nested files. Path-less events request a full rescan.
pub fn is_vault_relevant(event: &Event) -> bool {
    !matches!(event.kind, EventKind::Access(_))
}

/// Whether a `notify` event should reload the open note.
///
/// Unlike the directory listing, content-only writes matter here: any
/// non-access event that names `note` directly counts. Accesses and path-less
/// events never reload the reader.
pub fn is_note_relevant(event: &Event, note: &Path) -> bool {
    if !is_vault_relevant(event) {
        return false;
    }
    event.paths.iter().any(|path| path == note)
}

/// Whether a `notify` event should refresh the listing for `watched`.
///
/// A direct child (or `watched` itself, for example when the directory is
/// removed) counts for listing kinds. Content-only writes to a direct child
/// and file accesses never change the listing, so they are ignored.
/// Changes anywhere below `watched` also count, including content-only
/// writes, because folder previews depend on the modification time of the
/// newest nested note. Path-less events are treated as relevant so unusual
/// backends still trigger a rescan.
pub fn is_relevant(event: &Event, watched: &Path) -> bool {
    if !is_vault_relevant(event) {
        return false;
    }
    if event.paths.is_empty() {
        return true;
    }
    event.paths.iter().any(|path| {
        if is_nested(path, watched) {
            true
        } else if path == watched || path.parent() == Some(watched) {
            is_listing_kind(&event.kind)
        } else {
            false
        }
    })
}

fn is_listing_kind(kind: &EventKind) -> bool {
    !matches!(
        kind,
        EventKind::Access(_) | EventKind::Modify(ModifyKind::Data(DataChange::Content))
    )
}

/// Whether `path` lies strictly below `watched` (not `watched` itself and not
/// one of its direct children).
fn is_nested(path: &Path, watched: &Path) -> bool {
    path != watched && path.starts_with(watched) && path.parent() != Some(watched)
}

/// The events that arrived during one quiet-period window.
#[derive(Debug, Default, PartialEq, Eq)]
struct PendingBatch {
    /// Every path named by a vault-relevant event (index and note filters).
    paths: BTreeSet<PathBuf>,
    /// Paths whose event can change a browser listing.
    listing_paths: BTreeSet<PathBuf>,
    /// A path-less vault event asked for a full rescan.
    rescan: bool,
    /// A path-less listing event asked for a listing refresh.
    listing_rescan: bool,
}

impl PendingBatch {
    fn record(&mut self, event: &Event, root: &Path, canonical_root: &Path) {
        if !is_vault_relevant(event) {
            return;
        }
        if event.paths.is_empty() {
            self.rescan = true;
            // A path-less event may name a nested content-only write, which
            // can change a folder preview.
            self.listing_rescan = true;
            return;
        }
        let listing = is_listing_kind(&event.kind);
        for path in &event.paths {
            let path = normalise_event_path(path, root, canonical_root);
            if listing {
                self.listing_paths.insert(path.clone());
            }
            self.paths.insert(path);
        }
    }
}

/// Translate a canonical `notify` path back into the configured-root form the
/// app uses for its notes, so path comparisons and index keys both agree.
fn normalise_event_path(path: &Path, root: &Path, canonical_root: &Path) -> PathBuf {
    path.strip_prefix(canonical_root)
        .map(|relative| root.join(relative))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// The messages one coalesced batch asks the event loop to apply.
fn messages_for(batch: &PendingBatch, filter: &WatchFilter) -> Vec<WatchMessage> {
    let mut messages = Vec::new();
    if batch.rescan || !batch.paths.is_empty() {
        messages.push(WatchMessage::VaultChanged {
            paths: batch.paths.iter().cloned().collect(),
            rescan: batch.rescan,
        });
    }
    if let Some(note) = &filter.note
        && batch.paths.contains(note)
    {
        messages.push(WatchMessage::NoteChanged { path: note.clone() });
    }
    let listing_changed = batch.listing_rescan
        || batch
            .listing_paths
            .iter()
            .any(|path| path == &filter.watched || path.parent() == Some(filter.watched.as_path()))
        || batch
            .paths
            .iter()
            .any(|path| is_nested(path, &filter.watched));
    if listing_changed {
        messages.push(WatchMessage::Changed {
            dir: filter.watched.clone(),
        });
    }
    messages
}

fn debounce_loop(
    receiver: mpsc::Receiver<Event>,
    sender: mpsc::Sender<WatchMessage>,
    root: PathBuf,
    canonical_root: PathBuf,
    filter: Arc<Mutex<WatchFilter>>,
) {
    loop {
        let Ok(first) = receiver.recv() else {
            return;
        };
        // The filter is captured when the burst starts so a directory move
        // during the debounce window still drops stale reports.
        let active = filter
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        let mut batch = PendingBatch::default();
        batch.record(&first, &root, &canonical_root);
        let complete = loop {
            match receiver.recv_timeout(DEBOUNCE) {
                Ok(event) => batch.record(&event, &root, &canonical_root),
                Err(RecvTimeoutError::Timeout) => break true,
                Err(RecvTimeoutError::Disconnected) => break false,
            }
        };
        for message in messages_for(&batch, &active) {
            if sender.send(message).is_err() {
                return;
            }
        }
        if !complete {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::EventKind;
    use notify::event::{AccessKind, AccessMode, CreateKind, DataChange, ModifyKind, RemoveKind};

    fn event(kind: EventKind, paths: &[&str]) -> Event {
        let mut event = Event::new(kind);
        event.paths = paths.iter().map(PathBuf::from).collect();
        event
    }

    #[test]
    fn create_inside_the_watched_dir_is_relevant() {
        let event = event(EventKind::Create(CreateKind::File), &["/notes/new.md"]);

        assert!(is_relevant(&event, Path::new("/notes")));
    }

    #[test]
    fn nested_paths_are_relevant_for_folder_previews() {
        let event = event(
            EventKind::Create(CreateKind::File),
            &["/notes/sub/nested.md"],
        );

        assert!(is_relevant(&event, Path::new("/notes")));
    }

    #[test]
    fn nested_content_writes_are_relevant_for_folder_previews() {
        let event = event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &["/notes/sub/deep/nested.md"],
        );

        assert!(is_relevant(&event, Path::new("/notes")));
    }

    #[test]
    fn nested_accesses_are_ignored() {
        let event = event(
            EventKind::Access(AccessKind::Open(AccessMode::Read)),
            &["/notes/sub/nested.md"],
        );

        assert!(!is_relevant(&event, Path::new("/notes")));
    }

    #[test]
    fn a_sibling_with_the_same_prefix_is_not_nested() {
        let event = event(
            EventKind::Create(CreateKind::File),
            &["/notes-archive/nested.md"],
        );

        assert!(!is_relevant(&event, Path::new("/notes")));
    }

    #[test]
    fn events_for_another_directory_are_ignored() {
        let event = event(EventKind::Remove(RemoveKind::File), &["/other/old.md"]);

        assert!(!is_relevant(&event, Path::new("/notes")));
    }

    #[test]
    fn content_only_writes_are_ignored() {
        let event = event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &["/notes/note.md"],
        );

        assert!(!is_relevant(&event, Path::new("/notes")));
    }

    #[test]
    fn renames_are_relevant() {
        let event = event(
            EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::To)),
            &["/notes/renamed.md"],
        );

        assert!(is_relevant(&event, Path::new("/notes")));
    }

    #[test]
    fn accesses_are_ignored() {
        let event = event(
            EventKind::Access(AccessKind::Open(AccessMode::Read)),
            &["/notes/note.md"],
        );

        assert!(!is_relevant(&event, Path::new("/notes")));
    }

    #[test]
    fn the_watched_directory_itself_is_relevant() {
        let event = event(EventKind::Remove(RemoveKind::Folder), &["/notes"]);

        assert!(is_relevant(&event, Path::new("/notes")));
    }

    #[test]
    fn content_writes_to_the_open_note_are_relevant() {
        let event = event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &["/notes/note.md"],
        );

        assert!(is_note_relevant(&event, Path::new("/notes/note.md")));
    }

    #[test]
    fn other_files_do_not_reload_the_open_note() {
        let event = event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &["/notes/other.md"],
        );

        assert!(!is_note_relevant(&event, Path::new("/notes/note.md")));
    }

    #[test]
    fn accesses_and_path_less_events_do_not_reload_the_note() {
        let access = event(
            EventKind::Access(AccessKind::Open(AccessMode::Read)),
            &["/notes/note.md"],
        );
        assert!(!is_note_relevant(&access, Path::new("/notes/note.md")));

        let mut path_less = Event::new(EventKind::Modify(ModifyKind::Other));
        path_less.paths = Vec::new();
        assert!(!is_note_relevant(&path_less, Path::new("/notes/note.md")));
    }

    fn filter(watched: &str, note: Option<&str>) -> WatchFilter {
        WatchFilter {
            watched: PathBuf::from(watched),
            note: note.map(PathBuf::from),
        }
    }

    fn batch_messages(events: &[Event], filter: &WatchFilter) -> Vec<WatchMessage> {
        let mut batch = PendingBatch::default();
        for event in events {
            batch.record(event, Path::new("/notes"), Path::new("/notes"));
        }
        messages_for(&batch, filter)
    }

    #[test]
    fn atomic_delete_then_create_coalesces_to_one_vault_change() {
        let events = [
            event(EventKind::Remove(RemoveKind::File), &["/notes/note.md"]),
            event(EventKind::Create(CreateKind::File), &["/notes/note.md"]),
        ];

        let messages = batch_messages(&events, &filter("/notes", Some("/notes/note.md")));

        assert_eq!(
            messages,
            vec![
                WatchMessage::VaultChanged {
                    paths: vec![PathBuf::from("/notes/note.md")],
                    rescan: false,
                },
                WatchMessage::NoteChanged {
                    path: PathBuf::from("/notes/note.md"),
                },
                WatchMessage::Changed {
                    dir: PathBuf::from("/notes"),
                },
            ]
        );
    }

    #[test]
    fn nested_vault_changes_update_the_index_and_refresh_the_listing() {
        let events = [event(
            EventKind::Create(CreateKind::File),
            &["/notes/sub/nested.md"],
        )];

        let messages = batch_messages(&events, &filter("/notes", None));

        assert_eq!(
            messages,
            vec![
                WatchMessage::VaultChanged {
                    paths: vec![PathBuf::from("/notes/sub/nested.md")],
                    rescan: false,
                },
                WatchMessage::Changed {
                    dir: PathBuf::from("/notes"),
                },
            ]
        );
    }

    #[test]
    fn nested_content_write_refreshes_the_listing_too() {
        let events = [event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &["/notes/sub/nested.md"],
        )];

        let messages = batch_messages(&events, &filter("/notes", None));

        assert_eq!(
            messages,
            vec![
                WatchMessage::VaultChanged {
                    paths: vec![PathBuf::from("/notes/sub/nested.md")],
                    rescan: false,
                },
                WatchMessage::Changed {
                    dir: PathBuf::from("/notes"),
                },
            ]
        );
    }

    #[test]
    fn nested_changes_outside_the_current_browser_directory_are_ignored() {
        let events = [event(
            EventKind::Create(CreateKind::File),
            &["/notes/other/nested.md"],
        )];

        let messages = batch_messages(&events, &filter("/notes/docs", None));

        assert_eq!(
            messages,
            vec![WatchMessage::VaultChanged {
                paths: vec![PathBuf::from("/notes/other/nested.md")],
                rescan: false,
            }]
        );
    }

    #[test]
    fn content_only_write_reaches_the_index_and_the_open_note_only() {
        let events = [event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &["/notes/note.md"],
        )];

        let messages = batch_messages(&events, &filter("/notes", Some("/notes/note.md")));

        assert_eq!(
            messages,
            vec![
                WatchMessage::VaultChanged {
                    paths: vec![PathBuf::from("/notes/note.md")],
                    rescan: false,
                },
                WatchMessage::NoteChanged {
                    path: PathBuf::from("/notes/note.md"),
                },
            ]
        );
    }

    #[test]
    fn path_less_events_request_a_full_rescan() {
        let mut path_less = Event::new(EventKind::Modify(ModifyKind::Other));
        path_less.paths = Vec::new();

        let messages = batch_messages(&[path_less], &filter("/notes", None));

        assert_eq!(
            messages,
            vec![
                WatchMessage::VaultChanged {
                    paths: Vec::new(),
                    rescan: true,
                },
                WatchMessage::Changed {
                    dir: PathBuf::from("/notes"),
                },
            ]
        );
    }

    #[test]
    fn path_less_content_events_also_request_a_listing_refresh() {
        let mut path_less = Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content)));
        path_less.paths = Vec::new();

        let messages = batch_messages(&[path_less], &filter("/notes", None));

        assert_eq!(
            messages,
            vec![
                WatchMessage::VaultChanged {
                    paths: Vec::new(),
                    rescan: true,
                },
                WatchMessage::Changed {
                    dir: PathBuf::from("/notes"),
                },
            ]
        );
    }

    #[test]
    fn canonical_event_paths_are_rebased_to_the_configured_root() {
        let mut batch = PendingBatch::default();
        let event = event(
            EventKind::Create(CreateKind::File),
            &["/private/tmp/vault/note.md"],
        );
        batch.record(
            &event,
            Path::new("/tmp/vault"),
            Path::new("/private/tmp/vault"),
        );

        assert_eq!(
            batch.paths.into_iter().collect::<Vec<_>>(),
            vec![PathBuf::from("/tmp/vault/note.md")]
        );
    }

    #[test]
    fn access_events_never_reach_the_index() {
        let access = event(
            EventKind::Access(AccessKind::Open(AccessMode::Read)),
            &["/notes/sub/note.md"],
        );

        assert!(!is_vault_relevant(&access));
        assert!(is_vault_relevant(&event(
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            &["/notes/sub/note.md"],
        )));
    }
}
