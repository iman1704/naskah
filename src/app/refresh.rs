//! Listing reconciliation for live refreshes.
//!
//! Watcher events and editor exits re-read the current directory without the
//! navigation reset: the cursor stays on its entry, surviving selections are
//! kept, and the clipboard, prompts, and help overlay are left untouched. When
//! the entry set is unchanged only modification times are updated, so note
//! dates stay fresh without moving anything.

use std::path::{Path, PathBuf};

use super::App;
use crate::browser::Entry;

impl App {
    /// Reconcile a refreshed listing for the current directory.
    ///
    /// Reports for another directory are stale (the user navigated away while
    /// the read was in flight) and ignored. The active visual range commits
    /// first so it survives as a selection. Prompts, confirmations, help,
    /// clipboard, status, and error state are left alone.
    pub fn apply_refresh(&mut self, dir: &Path, entries: Vec<Entry>) {
        if dir != self.notes_dir.as_path() {
            return;
        }
        self.commit_visual();
        if same_listing(&self.entries, &entries) {
            for (current, fresh) in self.entries.iter_mut().zip(entries) {
                if current.modified != fresh.modified && current.is_note() {
                    // The note changed on disk: its cached metadata is stale.
                    // Drop it so the visible-note reload below re-reads it
                    // (the stamp check that used to catch this lived in the
                    // synchronous reader).
                    self.note_meta.invalidate(&current.path);
                }
                current.modified = fresh.modified;
                // Shallow listings carry no preview/children yet; keep the
                // previously scanned values instead of blanking them.
                if fresh.preview.is_some() {
                    current.preview = fresh.preview;
                }
                if fresh.children.is_some() {
                    current.children = fresh.children;
                }
            }
            self.watcher_error = None;
            self.queue_visible_meta_and_scans();
            return;
        }
        let cursor_path = self
            .entries
            .get(self.cursor)
            .map(|entry| entry.path.clone());
        // A structural refresh can still carry edited notes: drop cached
        // metadata whose on-disk stamp moved, then prune vanished paths.
        for fresh in &entries {
            if fresh.is_note()
                && let Some(previous) = self.entries.iter().find(|e| e.path == fresh.path)
                && previous.modified != fresh.modified
            {
                self.note_meta.invalidate(&fresh.path);
            }
        }
        self.entries = entries;
        self.prune_note_meta();
        self.cursor = cursor_path
            .and_then(|path| self.entries.iter().position(|entry| entry.path == path))
            .unwrap_or(self.cursor)
            .min(self.entries.len().saturating_sub(1));
        self.selection
            .retain(|path| self.entries.iter().any(|entry| &entry.path == path));
        self.anchor = 0;
        self.watcher_error = None;
        self.ensure_cursor_visible();
    }

    /// Keep the last listing and surface `error` in the message row.
    /// Navigation retries the read and clears the message on success.
    pub fn refresh_failed(&mut self, error: String) {
        self.watcher_error = Some(error);
    }

    /// Apply one coalesced batch of vault watcher paths to the link index.
    ///
    /// Only the reported notes are re-extracted; resolution is derived from
    /// the current entries on demand, so the next query sees the new targets
    /// without reparsing any other note. Path-less events request a full
    /// metadata fast-path rescan.
    pub fn apply_vault_changed(&mut self, paths: &[PathBuf], rescan: bool) {
        if rescan {
            self.index.rescan();
        } else {
            self.index.refresh_paths(paths);
        }
        self.refresh_search_paths(paths, rescan);
    }

    /// Re-extract `path` immediately after the external editor exits, then
    /// reload it when the reader is still showing that note. The forced read
    /// keeps link numbers and targets correct without waiting for the watcher.
    pub fn apply_editor_exit(&mut self, path: &Path) {
        self.index.reindex_file(path);
        self.refresh_search_paths(&[path.to_path_buf()], false);
        self.apply_note_changed(path);
    }

    /// Re-render the open note or reload the open code file after it changed
    /// on disk, keeping the approximate reading position.
    ///
    /// The link index is refreshed by `VaultChanged` before `NoteChanged` (or
    /// by [`Self::apply_editor_exit`]), so this only reloads the open reader
    /// or code viewer, and skips the reload when the file stamp matches what
    /// was already loaded. Reports for another path are stale (the view moved
    /// on while the event was in flight) and ignored. A successful reload
    /// leaves status and error state alone so an editor message survives. When
    /// a note can no longer be read or rendered, the reader closes and the
    /// failure appears in the browser message row. A code file that can no
    /// longer be read keeps its last good content and shows the failure in
    /// the viewer help row.
    pub fn apply_note_changed(&mut self, path: &Path) {
        if self
            .reader
            .as_ref()
            .is_some_and(|reader| reader.path() == path)
        {
            let error = match self.reader.as_mut() {
                Some(reader) => reader
                    .reload_if_changed()
                    .err()
                    .map(|error| error.to_string()),
                None => None,
            };
            if let Some(error) = error {
                self.close_reader();
                self.status = None;
                self.error = Some(error);
            }
            return;
        }

        let Some(viewer) = self
            .code_view
            .as_mut()
            .filter(|viewer| viewer.path() == path)
        else {
            return;
        };
        if let Err(error) = viewer.reload_if_changed() {
            self.status = None;
            self.error = Some(error.to_string());
        }
    }

    /// Refresh browser display state for changed notes in the current listing.
    ///
    /// Content-only saves do not change the directory listing, so the watcher
    /// reports them only through the vault batch. Updating the entry's
    /// modification time and invalidating cached metadata keeps dates,
    /// descriptions, and word counts live while browsing. Reports for other
    /// directories and removed entries are ignored; structural changes are
    /// reconciled by the listing refresh.
    pub fn refresh_changed_entries(&mut self, paths: &[PathBuf]) {
        let mut touched = false;
        let mut folder_touched = false;
        for path in paths {
            // A nested change can move an ancestor folder's preview (its
            // newest note may have changed) and its child counts, so clear
            // those entries; the scan below repopulates them off-thread.
            if let Some(folder) = self
                .entries
                .iter_mut()
                .find(|entry| entry.is_dir && path.starts_with(&entry.path))
            {
                folder.preview = None;
                folder.children = None;
                folder_touched = true;
            }
            if path.parent() != Some(self.notes_dir.as_path()) {
                continue;
            }
            let Some(index) = self
                .entries
                .iter()
                .position(|entry| !entry.is_dir && &entry.path == path)
            else {
                continue;
            };
            if let Ok(metadata) = std::fs::metadata(path) {
                self.entries[index].modified = metadata.modified().ok();
            }
            if self.entries[index].is_note() {
                self.note_meta.invalidate(path);
            }
            touched = true;
        }
        if touched || folder_touched {
            // The token may still name this directory with an earlier batch
            // in flight; a cleared folder must be rescanned against the
            // fresh listing, so allow a new token.
            if folder_touched {
                self.pending_scan_dir = None;
            }
            self.queue_visible_meta_and_scans();
        }
    }
}

/// Whether two listings hold the same entries in the same order. Modification
/// times are compared separately so date-only changes take the fast path.
fn same_listing(current: &[Entry], fresh: &[Entry]) -> bool {
    current.len() == fresh.len()
        && current
            .iter()
            .zip(fresh)
            .all(|(a, b)| a.path == b.path && a.is_dir == b.is_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::SystemTime;

    fn entry(name: &str, is_dir: bool) -> Entry {
        Entry {
            name: name.to_owned(),
            path: PathBuf::from(format!("/notes/{name}")),
            is_dir,
            modified: None,
            preview: None,
            children: None,
        }
    }

    fn app() -> App {
        App::new(
            PathBuf::from("/notes"),
            vec![entry("a.md", false), entry("b.md", false)],
        )
    }

    #[test]
    fn refresh_keeps_the_cursor_on_its_entry() {
        let mut app = app();
        app.move_cursor_by(1);

        app.apply_refresh(
            Path::new("/notes"),
            vec![
                entry("a.md", false),
                entry("b.md", false),
                entry("c.md", false),
            ],
        );

        assert_eq!(app.cursor, 1);
        assert_eq!(app.entries[app.cursor].name, "b.md");
    }

    #[test]
    fn refresh_clamps_the_cursor_when_its_entry_is_gone() {
        let mut app = app();
        app.move_cursor_by(1);

        app.apply_refresh(Path::new("/notes"), vec![entry("a.md", false)]);

        assert_eq!(app.cursor, 0);
    }

    #[test]
    fn identical_listings_only_update_modification_times() {
        let mut app = app();
        app.toggle_selection();
        app.move_cursor_by(1);
        let now = SystemTime::now();
        let mut fresh = vec![entry("a.md", false), entry("b.md", false)];
        fresh[0].modified = Some(now);
        fresh[1].modified = Some(now);

        app.apply_refresh(Path::new("/notes"), fresh);

        assert_eq!(app.cursor, 1);
        assert_eq!(app.entries[0].modified, Some(now));
        assert!(app.entry_selected(0));
        assert!(!app.entry_selected(1));
    }

    #[test]
    fn refresh_drops_removed_selections_and_keeps_the_clipboard() {
        let mut app = app();
        app.toggle_selection();
        app.copy_selection();

        app.apply_refresh(Path::new("/notes"), vec![entry("b.md", false)]);

        assert!(app.selection.is_empty());
        assert!(app.clipboard.active());
    }

    #[test]
    fn refresh_commits_the_visual_range_first() {
        let mut app = app();
        app.toggle_visual();
        app.move_cursor_by(1);

        app.apply_refresh(
            Path::new("/notes"),
            vec![
                entry("a.md", false),
                entry("b.md", false),
                entry("c.md", false),
            ],
        );

        assert!(!app.visual);
        assert!(app.entry_selected(0));
        assert!(app.entry_selected(1));
    }

    #[test]
    fn refresh_keeps_prompts_and_help_open() {
        let mut app = app();
        app.open_new_note();
        app.help_visible = true;

        app.apply_refresh(
            Path::new("/notes"),
            vec![
                entry("a.md", false),
                entry("b.md", false),
                entry("c.md", false),
            ],
        );

        assert!(app.prompt.is_some());
        assert!(app.help_visible);
    }

    #[test]
    fn stale_directories_are_ignored() {
        let mut app = app();

        app.apply_refresh(Path::new("/other"), vec![entry("x.md", false)]);

        assert_eq!(app.entries.len(), 2);
        assert_eq!(app.notes_dir, PathBuf::from("/notes"));
    }

    #[test]
    fn failed_refresh_keeps_the_listing_and_shows_the_error() {
        let mut app = app();

        app.refresh_failed("watcher error".to_owned());

        assert_eq!(app.entries.len(), 2);
        assert_eq!(app.watcher_error.as_deref(), Some("watcher error"));
    }

    #[test]
    fn note_changed_reloads_the_open_note_and_ignores_other_paths() {
        use crate::app::{reading_height, reading_width};
        use crate::reader::Reader;

        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        std::fs::write(&path, "Hello\n").expect("write note");
        let mut app = App::new(temp.path().to_path_buf(), Vec::new());
        app.resize(80, 24);
        app.reader = Some(
            Reader::open(
                &path,
                reading_width(80),
                reading_height(24),
                None,
                app.images.clone(),
            )
            .expect("open reader"),
        );

        std::fs::write(&path, "Hello updated\n").expect("rewrite note");
        app.apply_note_changed(temp.path().join("other.md").as_path());
        assert!(app.reader.is_some());

        app.apply_note_changed(&path);
        assert!(app.reader.is_some());
        assert!(app.error.is_none());
    }

    #[test]
    fn note_changed_closes_the_reader_when_the_note_is_gone() {
        use crate::app::{reading_height, reading_width};
        use crate::reader::Reader;

        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        std::fs::write(&path, "Hello\n").expect("write note");
        let mut app = App::new(temp.path().to_path_buf(), Vec::new());
        app.resize(80, 24);
        app.reader = Some(
            Reader::open(
                &path,
                reading_width(80),
                reading_height(24),
                None,
                app.images.clone(),
            )
            .expect("open reader"),
        );

        std::fs::remove_file(&path).expect("remove note");
        app.apply_note_changed(&path);

        assert!(app.reader.is_none());
        assert!(app.error.is_some());
    }

    #[test]
    fn vault_changed_reindexes_reported_files_only() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        std::fs::write(root.join("index.md"), "# Index\n\n[[Old Title]]\n").expect("write");
        std::fs::write(root.join("target.md"), "# Old Title\n").expect("write");
        std::fs::write(root.join("other.md"), "[one](a.md)\n").expect("write");
        let mut app = App::new(root.to_path_buf(), Vec::new());
        // The link index builds in the background now; simulate its arrival.
        app.update(crate::app::Msg::IndexLoaded {
            index: crate::links::NoteIndex::scan(root, true),
            wikilinks: true,
        });
        assert!(matches!(
            app.index
                .resolve(Path::new("index.md"), 0)
                .map(|resolution| resolution.state),
            Some(crate::links::ResolveState::Resolved(_))
        ));

        std::fs::write(root.join("target.md"), "# New Title\n").expect("rewrite target");
        std::fs::write(root.join("other.md"), "[two](b.md)\n").expect("rewrite other");
        app.update(crate::app::Msg::VaultChanged {
            paths: vec![root.join("target.md")],
            rescan: false,
        });

        assert_eq!(
            app.index
                .resolve(Path::new("index.md"), 0)
                .map(|resolution| resolution.state),
            Some(crate::links::ResolveState::Unresolved)
        );
        assert_eq!(
            app.index.outlinks(Path::new("other.md")).expect("outlinks")[0].target,
            "a.md",
            "an unreported file is not re-extracted"
        );
    }

    #[test]
    fn vault_changed_refreshes_entry_metadata_and_date_for_direct_notes() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        let path = root.join("note.md");
        std::fs::write(&path, "---\ndescription: First\n---\n\none two\n").expect("write");
        let entries = crate::browser::list(root).expect("list");
        let mut app = App::new(root.to_path_buf(), entries);
        app.resize(80, 24);
        // Metadata for visible notes loads in the background now; simulate
        // the worker's read and deliver it like the event loop would.
        let first_text = std::fs::read_to_string(&path).expect("read note");
        app.update(crate::app::Msg::NoteMetaLoaded(vec![(
            path.clone(),
            Some(crate::note_meta::parse(&first_text)),
        )]));
        assert_eq!(
            app.note_meta
                .cached(&path)
                .and_then(|meta| meta.description.as_deref()),
            Some("First")
        );
        let old_modified = app.entries[0].modified;
        let before = std::fs::metadata(&path)
            .ok()
            .and_then(|metadata| metadata.modified().ok());

        std::fs::write(
            &path,
            "---\ndescription: Second\n---\n\nthree four five six\n",
        )
        .expect("rewrite");
        if let Some(before) = before {
            let file = std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .expect("open note");
            file.set_modified(before + std::time::Duration::from_secs(2))
                .expect("set mtime");
        }
        let effects = app.update(crate::app::Msg::VaultChanged {
            paths: vec![path.clone()],
            rescan: false,
        });
        assert!(
            effects
                .iter()
                .any(|effect| matches!(effect, crate::app::Effect::LoadNoteMeta { paths } if paths.contains(&path))),
            "the changed note's metadata is re-queued for background loading"
        );
        let second_text = std::fs::read_to_string(&path).expect("read note");
        app.update(crate::app::Msg::NoteMetaLoaded(vec![(
            path.clone(),
            Some(crate::note_meta::parse(&second_text)),
        )]));

        assert_eq!(
            app.note_meta
                .cached(&path)
                .and_then(|meta| meta.description.as_deref()),
            Some("Second")
        );
        assert_eq!(app.note_meta.cached(&path).map(|meta| meta.words), Some(4));
        assert_eq!(
            app.entries[0].modified,
            std::fs::metadata(&path)
                .ok()
                .and_then(|metadata| metadata.modified().ok())
        );
        assert_ne!(app.entries[0].modified, old_modified);
    }

    #[test]
    fn editor_exit_reindexes_the_edited_file_without_a_reader() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        let path = root.join("note.md");
        std::fs::write(&path, "# Note\n\n[one](a.md)\n").expect("write");
        let mut app = App::new(root.to_path_buf(), Vec::new());

        std::fs::write(&path, "# Note\n\n[two](b.md)\n").expect("rewrite");
        app.apply_editor_exit(&path);

        assert_eq!(
            app.index.outlinks(Path::new("note.md")).expect("outlinks")[0].target,
            "b.md"
        );
    }
}
