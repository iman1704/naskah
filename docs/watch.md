# `watch`

Source: `src/watch.rs`

## Purpose

Watches the whole vault root recursively with `notify` and reports coalesced changes over a
channel, so the single-threaded event loop stays free of an async runtime. The same worker feeds
the browser listing, the open reader note, and the in-memory link index.

## What it handles

- Spawns a recursive watcher for the vault root (`FolderWatcher::spawn`) and drains reports without
  blocking (`drain`).
- Debounces raw events for ~100 ms of quiet (`DEBOUNCE`) on a background worker thread, then
  reports one coalesced batch. A batch keeps a sorted, de-duplicated path set, so an atomic-save
  delete-then-create pair arrives as one modification.
- Reports `WatchMessage::VaultChanged { paths, rescan }` for every vault-relevant event (anything
  except accesses, including content-only writes and nested files). A path-less event sets
  `rescan` so the app asks the link index for a full metadata fast-path rescan.
- Reports `WatchMessage::Changed { dir }` for listing-relevant events directly inside the current
  browser directory (or the directory itself), and for any event anywhere below the browser
  directory, including content-only writes. Nested changes matter because folder previews follow
  the modification time of the newest note in the subtree, so they refresh the listing live too.
- Direct content-only writes and file accesses are still ignored for the listing.
- Reports `WatchMessage::NoteChanged { path }` when the open note is named by a vault-relevant
  event, including content-only writes.
- Keeps the recursive watch rooted at spawn while `watch(dir)` moves the listing filter through
  subdirectories; the recursive root watch already covers their subtrees. Calling `watch` with a
  directory outside the root re-roots the recursive watch. Watching the same directory again is a
  no-op.
- `watch_note(note)` / `watched_note` update the open-note filter only; the recursive root watch
  already covers every note inside it.
- Translates canonical `notify` paths (macOS FSEvents) back into the configured-root form, so
  event paths match the app's note paths and index keys.
- Captures the directory and note filters when a debounce burst starts, so reports from a
  previous directory or note are stale, and tags `Changed`/`NoteChanged` with that captured value.
- Forwards watcher failures as `WatchMessage::Failed` instead of panicking, so the browser keeps
  working without live refresh.
- Keeps the event filters pure and testable (`is_relevant`, `is_note_relevant`,
  `is_vault_relevant`, plus the batch coalescer), tested with synthetic `notify::Event` values
  and no sleeping watcher tests.

## What it does not handle

- Reading directories or reconciling listings. The event loop re-reads with `browser::list` and
  the app reconciles in `src/app/refresh.rs`.
- Re-extracting notes or resolving links. `Msg::VaultChanged` applies the batch to the
  `links::NoteIndex` and refreshes current-directory entry metadata there; the watcher only
  reports paths.
- Rendering or error display. Failures surface in the message row through
  `App::watcher_error`.
- Retrying failed watches. The event loop retries on navigation.

## Dependencies

- `notify` — cross-platform recursive file watching (`RecommendedWatcher`).
- `std::sync::mpsc` — the watcher and debounce threads report to the event loop.
- `std::thread` and `std::time::Duration` — the debounce worker and its quiet period.
- `std::sync::{Arc, Mutex}` — the shared watched-directory/open-note filters.

## Public API

```rust
pub const DEBOUNCE: Duration;

pub enum WatchMessage {
    Changed { dir: PathBuf },
    NoteChanged { path: PathBuf },
    VaultChanged { paths: Vec<PathBuf>, rescan: bool },
    Failed { error: String },
}

pub enum WatchError {
    Spawn(#[source] notify::Error),
    Watch { path: PathBuf, #[source] source: notify::Error },
    Thread(#[source] std::io::Error),
}

pub struct FolderWatcher { /* recursive watcher, filters, channel */ }

impl FolderWatcher {
    pub fn spawn(root: &Path) -> Result<Self, WatchError>;
    pub fn watched(&self) -> &Path;
    pub fn watched_note(&self) -> Option<&Path>;
    pub fn watch(&mut self, dir: &Path) -> Result<(), WatchError>;
    pub fn watch_note(&mut self, note: Option<&Path>) -> Result<(), WatchError>;
    pub fn drain(&self) -> Vec<WatchMessage>;
}

pub fn is_relevant(event: &Event, watched: &Path) -> bool;
pub fn is_note_relevant(event: &Event, note: &Path) -> bool;
pub fn is_vault_relevant(event: &Event) -> bool;
```

- `spawn` roots the recursive vault watch; `watched()` is the current browser directory used for
  listing events, and `watched_note()` is the open note used for note reloads.
- `VaultChanged.paths` are in configured-root form, sorted and de-duplicated. `rescan` is true
  when a path-less event asked for a full fast-path rescan.
- `is_relevant` filters for the browser listing (direct children for listing kinds, plus any
  nested event for folder previews), `is_note_relevant` for the open note, and `is_vault_relevant`
  for the link index. Tests build `notify::Event` values directly, with no sleeping watcher.

## Example

```rust
let mut watcher = FolderWatcher::spawn(&app.root)?;
watcher.watch(&app.notes_dir)?;
watcher.watch_note(app.reader.as_ref().map(|reader| reader.path()))?;
for message in watcher.drain() {
    match message {
        WatchMessage::Changed { dir } => app.update(Msg::WatcherEvent { dir }),
        WatchMessage::NoteChanged { path } => app.update(Msg::NoteChanged { path }),
        WatchMessage::VaultChanged { paths, rescan } => {
            app.update(Msg::VaultChanged { paths, rescan })
        }
        WatchMessage::Failed { error } => app.update(Msg::RefreshFailed { error }),
    };
}
```
