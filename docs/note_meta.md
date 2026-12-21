# `note_meta`

Source: `src/note_meta.rs`

## Purpose

Parses the metadata shown for a markdown note — its front-matter description, body word count, and reading time — and caches the parsed values for notes that have been visible in the browser.

## What it handles

- Front matter starts at a `---` line at the top of the note and ends at the next `---` or `...` line.
- Parses the block as YAML and reads only a top-level string `description`. A missing block or key, a non-string value, malformed YAML, and an unterminated block all mean no description.
- Normalizes descriptions to one line by trimming and collapsing internal whitespace.
- Counts whitespace-separated words in the body after the front-matter block; markdown syntax is not parsed out.
- Reading time is `ceil(words / 200)` minutes, with zero words giving zero minutes.
- Formats footer counts: exact below 1000, one decimal `k` from 1000 (dropping a trailing `.0`), singular `1 word`, and `N min`.
- `NoteMetaCache` is a process-local map keyed by path. It stores the parsed metadata beside the file's modification time and length; metadata is reused while that stamp is unchanged, and a new path, changed stamp, or missing path is a miss. Missing or unreadable files produce no entry and are retried later.
- `invalidate` drops cached metadata for one path so the next `get` re-reads it; `retain` drops entries for paths no longer in the listing; `cached` is a pure lookup the UI can use without touching the disk.

## What it does not handle

- Listing directories or computing folder previews. That lives in `src/browser`.
- Choosing which notes are visible, or when to load them. That lives in `src/app`.
- Rendering, truncating, or laying out descriptions and stats. That lives in `src/ui`.
- Watching files, reading note bodies for the reader, or persisting the cache.

## Dependencies

- `std::fs` — reading note text and file stamps.
- `std::time` — modification times.
- `serde_yaml` — parsing the front-matter block.

## Public API

```rust
pub struct NoteMeta {
    pub description: Option<String>,
    pub words: usize,
}

impl NoteMeta {
    pub fn reading_minutes(&self) -> usize;
}

pub fn parse(text: &str) -> NoteMeta;
pub fn word_count_label(words: usize) -> String;
pub fn reading_time_label(minutes: usize) -> String;

pub struct NoteMetaCache { /* ... */ }

impl NoteMetaCache {
    pub fn new() -> Self;
    pub fn get(&mut self, path: &Path) -> Option<&NoteMeta>;
    pub fn cached(&self, path: &Path) -> Option<&NoteMeta>;
    pub fn invalidate(&mut self, path: &Path);
    pub fn retain(&mut self, keep: impl FnMut(&Path) -> bool);
}
```

- `parse` returns a `NoteMeta` with `description: None` when there is no usable front matter and a body word count from after the block.
- `get` stats the file, reuses cached metadata while its modification time and length match, otherwise reads and parses the note. A stat or read failure removes any stale entry and returns `None`.
- `cached` never touches the filesystem and returns only metadata already loaded by `get`.
- `invalidate` removes one cached path without touching the disk; the app calls it when the watcher reports a note changed so the next load parses fresh content.
- `retain` prunes cache entries; the app calls it after listing loads and refreshes.
- The cache implements `Default`; nothing is persisted.

## Example

```rust
let meta = note_meta::parse("---\ndescription: A short guide\n---\n\nTwo words\n");
assert_eq!(meta.description.as_deref(), Some("A short guide"));
assert_eq!(meta.words, 2);
assert!(note_meta::word_count_label(meta.words).ends_with("words"));
```
