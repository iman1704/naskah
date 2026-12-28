//! The synchronous in-memory note index and its recursive vault scan.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::extract::{Heading, RawLink, extract};
use crate::note_meta::parse_description;

/// A non-fatal problem found while scanning the vault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// Path of the entry that could not be indexed.
    pub path: PathBuf,
    /// Human-readable reason.
    pub message: String,
}

/// What the index remembers about one markdown note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedNote {
    /// First H1, or the filename stem when there is no H1.
    pub title: String,
    /// Normalized one-line front-matter `description`, when present.
    pub description: Option<String>,
    /// Headings in document order with unique slugs.
    pub headings: Vec<Heading>,
    /// Followable Tier 0 links in document order; the index is the ordinal.
    pub links: Vec<RawLink>,
    /// Last modification time reported by the filesystem.
    pub modified: Option<SystemTime>,
    /// File size in bytes.
    pub size: u64,
}

/// An in-memory snapshot of every markdown note below a vault root.
///
/// Keys are vault-relative paths. Queries accept either a vault-relative path
/// or an absolute path inside the root.
#[derive(Debug, PartialEq, Eq)]
pub struct NoteIndex {
    pub(super) root: PathBuf,
    pub(super) wikilinks: bool,
    pub(super) notes: BTreeMap<PathBuf, IndexedNote>,
    pub(super) diagnostics: Vec<Diagnostic>,
}

impl NoteIndex {
    /// Recursively index `root`.
    ///
    /// The walk includes only markdown files, skips hidden entries, and
    /// follows directory symlinks with a canonical-path loop guard. Missing,
    /// unreadable, or non-UTF-8 entries become diagnostics and are skipped.
    pub fn scan(root: &Path, wikilinks: bool) -> Self {
        let mut index = Self::empty(root, wikilinks);
        index.rescan();
        index
    }

    /// An unscanned index for `root`; populate with [`Self::rescan`] later.
    pub fn empty(root: &Path, wikilinks: bool) -> Self {
        Self {
            root: root.to_path_buf(),
            wikilinks,
            notes: BTreeMap::new(),
            diagnostics: Vec::new(),
        }
    }

    /// Reconcile the index with the vault on disk without reparsing unchanged
    /// notes.
    ///
    /// The walk uses the same ignore rules as [`Self::scan`]. A file whose size
    /// and modification time match its indexed entry is skipped; changed and
    /// new files are re-extracted, and entries whose files disappeared are
    /// dropped. Diagnostics are rebuilt for the new walk.
    pub fn rescan(&mut self) {
        self.diagnostics.clear();
        let root = self.root.clone();
        let mut visited = HashSet::new();
        let mut seen = HashSet::new();
        self.walk(&root, Path::new(""), &mut visited, &mut seen);
        self.notes.retain(|path, _| seen.contains(path));
    }

    /// Force-re-extract one markdown note, or drop its entry when it is gone.
    ///
    /// Accepts a vault-relative path or an absolute path inside the root. This
    /// is the editor round-trip path: it re-reads the file even when its size
    /// and modification time look unchanged.
    pub fn reindex_file(&mut self, path: &Path) {
        let Some(relative) = self.key_for(path) else {
            return;
        };
        if !is_markdown(&relative) {
            return;
        }
        let absolute = self.absolute_path(path);
        self.clear_diagnostics(&absolute);
        match fs::metadata(&absolute) {
            Ok(metadata) if metadata.is_file() => self.index_file(
                &absolute,
                relative,
                metadata.len(),
                metadata.modified().ok(),
            ),
            _ => {
                self.notes.remove(&relative);
            }
        }
    }

    /// Update the index after one reported path changed.
    ///
    /// A markdown file whose size and modification time still match its entry
    /// is left alone; another markdown file is re-extracted. Non-markdown
    /// files are ignored. A directory, a removed markdown path, or a removed
    /// path that held indexed notes triggers a fast-path [`Self::rescan`],
    /// which also handles renames and removed subtrees.
    pub fn refresh_path(&mut self, path: &Path) {
        if self.needs_rescan(path) {
            self.rescan();
        } else {
            self.refresh_file(path);
        }
    }

    /// Apply a coalesced batch of watcher-reported paths.
    ///
    /// Non-markdown files are ignored. When any path needs a fast-path rescan
    /// (a directory or removed path that can affect notes), one rescan handles
    /// the whole batch; otherwise each reported markdown file is checked in
    /// order. Duplicates are harmless because a second look at an untouched
    /// file finds unchanged metadata.
    pub fn refresh_paths(&mut self, paths: &[PathBuf]) {
        if paths.iter().any(|path| self.needs_rescan(path)) {
            self.rescan();
            return;
        }
        for path in paths {
            self.refresh_file(path);
        }
    }

    /// Whether reconciling `path` requires a full fast-path rescan.
    ///
    /// Existing directories may contain added or removed notes. A missing path
    /// matters only when it is a markdown path or an ancestor of indexed notes;
    /// a removed non-markdown file cannot change the index.
    fn needs_rescan(&self, path: &Path) -> bool {
        let Some(relative) = self.key_for(path) else {
            return false;
        };
        let absolute = self.absolute_path(path);
        match fs::metadata(&absolute) {
            Ok(metadata) => metadata.is_dir(),
            Err(_) => {
                is_markdown(&relative) || self.notes.keys().any(|key| key.starts_with(&relative))
            }
        }
    }

    /// Re-extract `path` when it is a markdown file whose stamp changed.
    fn refresh_file(&mut self, path: &Path) {
        let Some(relative) = self.key_for(path) else {
            return;
        };
        if !is_markdown(&relative) {
            return;
        }
        let absolute = self.absolute_path(path);
        let Ok(metadata) = fs::metadata(&absolute) else {
            return;
        };
        if !metadata.is_file() {
            return;
        }
        let modified = metadata.modified().ok();
        let size = metadata.len();
        let unchanged = self
            .notes
            .get(&relative)
            .is_some_and(|note| note.size == size && note.modified == modified);
        if !unchanged {
            self.clear_diagnostics(&absolute);
            self.index_file(&absolute, relative, size, modified);
        }
    }

    /// The vault root this index was scanned from.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether wikilinks were enabled for this scan.
    pub fn wikilinks(&self) -> bool {
        self.wikilinks
    }

    /// Number of indexed notes.
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    /// Whether the index has no notes.
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// Scan diagnostics collected while building the index.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// Iterate over `(vault-relative path, note)` in sorted path order.
    pub fn notes(&self) -> impl Iterator<Item = (&Path, &IndexedNote)> {
        self.notes.iter().map(|(path, note)| (path.as_path(), note))
    }

    /// Look up the note at `path`, relative to the vault root.
    pub fn note(&self, path: &Path) -> Option<&IndexedNote> {
        let key = self.key_for(path)?;
        self.notes.get(&key)
    }

    /// The links of `path` in document order, or `None` when the note is not
    /// indexed.
    pub fn outlinks(&self, path: &Path) -> Option<&[RawLink]> {
        self.note(path).map(|note| note.links.as_slice())
    }

    /// Convert a vault-relative or absolute-in-vault path to the map key.
    pub(crate) fn key_for(&self, path: &Path) -> Option<PathBuf> {
        if !path.is_absolute() {
            return Some(path.to_path_buf());
        }
        if let Ok(relative) = path.strip_prefix(&self.root) {
            return Some(relative.to_path_buf());
        }
        // On macOS, FSEvents reports canonical paths. Accept canonical forms
        // of the root and of the path (or its parent for deletions) as well.
        let root = fs::canonicalize(&self.root).ok()?;
        if let Ok(relative) = path.strip_prefix(&root) {
            return Some(relative.to_path_buf());
        }
        if let Ok(canonical) = fs::canonicalize(path)
            && let Ok(relative) = canonical.strip_prefix(&root)
        {
            return Some(relative.to_path_buf());
        }
        let parent = fs::canonicalize(path.parent()?).ok()?;
        parent
            .join(path.file_name()?)
            .strip_prefix(&root)
            .ok()
            .map(Path::to_path_buf)
    }

    fn absolute_path(&self, path: &Path) -> PathBuf {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root.join(path)
        }
    }

    fn clear_diagnostics(&mut self, path: &Path) {
        self.diagnostics
            .retain(|diagnostic| diagnostic.path != path);
    }

    fn walk(
        &mut self,
        dir: &Path,
        relative: &Path,
        visited: &mut HashSet<PathBuf>,
        seen: &mut HashSet<PathBuf>,
    ) {
        let canonical = match fs::canonicalize(dir) {
            Ok(canonical) => canonical,
            Err(error) => {
                self.diagnostics.push(Diagnostic {
                    path: dir.to_path_buf(),
                    message: error.to_string(),
                });
                return;
            }
        };
        if !visited.insert(canonical) {
            return;
        }

        let read_dir = match fs::read_dir(dir) {
            Ok(read_dir) => read_dir,
            Err(error) => {
                self.diagnostics.push(Diagnostic {
                    path: dir.to_path_buf(),
                    message: error.to_string(),
                });
                return;
            }
        };

        let mut items = Vec::new();
        for item in read_dir {
            match item {
                Ok(item) => items.push(item),
                Err(error) => self.diagnostics.push(Diagnostic {
                    path: dir.to_path_buf(),
                    message: error.to_string(),
                }),
            }
        }
        // Visit real directories before symlinked ones so the canonical path
        // wins the visited guard when both point at the same directory.
        items.sort_by_key(|item| {
            let is_symlink = fs::symlink_metadata(item.path())
                .map(|metadata| metadata.file_type().is_symlink())
                .unwrap_or(false);
            (is_symlink, item.file_name())
        });

        for item in items {
            let name = item.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            let path = item.path();
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            let child_relative = relative.join(&name);
            if metadata.is_dir() {
                self.walk(&path, &child_relative, visited, seen);
            } else if metadata.is_file() && is_markdown(Path::new(&name)) {
                seen.insert(child_relative.clone());
                let size = metadata.len();
                let modified = metadata.modified().ok();
                let unchanged = self
                    .notes
                    .get(&child_relative)
                    .is_some_and(|note| note.size == size && note.modified == modified);
                if !unchanged {
                    self.index_file(&path, child_relative, size, modified);
                }
            }
        }
    }

    fn index_file(
        &mut self,
        path: &Path,
        relative: PathBuf,
        size: u64,
        modified: Option<SystemTime>,
    ) {
        let source = match fs::read_to_string(path) {
            Ok(source) => source,
            Err(error) => {
                self.notes.remove(&relative);
                self.diagnostics.push(Diagnostic {
                    path: path.to_path_buf(),
                    message: error.to_string(),
                });
                return;
            }
        };
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        let extracted = extract(&source, &stem, self.wikilinks);
        self.notes.insert(
            relative,
            IndexedNote {
                title: extracted.title,
                description: parse_description(&source),
                headings: extracted.headings,
                links: extracted.links,
                modified,
                size,
            },
        );
    }
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::ResolveState;
    use std::fs;

    fn write(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, contents).expect("write fixture");
    }

    #[test]
    fn scans_recursively_with_the_browser_ignore_rules() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        write(&root.join("One.md"), "# One\n");
        write(&root.join("sub/Two.MD"), "# Two\n");
        write(&root.join("sub/skip.txt"), "[x](x.md)\n");
        write(&root.join(".hidden.md"), "# Hidden\n");
        write(&root.join(".git/Inside.md"), "# Inside\n");
        write(&root.join("sub/.obsidian/Config.md"), "# Config\n");

        let index = NoteIndex::scan(root, true);

        let keys: Vec<_> = index
            .notes()
            .map(|(path, _)| path.to_string_lossy().replace('\\', "/"))
            .collect();
        assert_eq!(keys, vec!["One.md", "sub/Two.MD"]);
        assert_eq!(index.note(Path::new("sub/Two.MD")).unwrap().title, "Two");
        assert_eq!(index.note(&root.join("One.md")).unwrap().title, "One");
    }

    #[test]
    fn skips_unreadable_utf8_and_records_a_diagnostic() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        write(&root.join("Good.md"), "# Good\n");
        fs::write(root.join("Bad.md"), [0xff, 0xfe, 0x00]).expect("write invalid utf8");

        let index = NoteIndex::scan(root, true);

        assert_eq!(index.len(), 1);
        assert!(index.note(Path::new("Bad.md")).is_none());
        assert_eq!(index.diagnostics().len(), 1);
        assert!(index.diagnostics()[0].path.ends_with("Bad.md"));
    }

    #[cfg(unix)]
    #[test]
    fn follows_directory_symlinks_and_survives_loops() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        write(&root.join("Real/Note.md"), "# Note\n");
        symlink(root.join("Real"), root.join("Link")).expect("dir symlink");
        symlink(root, root.join("Real/loop")).expect("loop symlink");

        let index = NoteIndex::scan(root, true);

        assert!(index.note(Path::new("Real/Note.md")).is_some());
        assert_eq!(index.len(), 1, "the directory is indexed once");
        let walked: Vec<_> = index
            .notes()
            .map(|(path, _)| path.to_string_lossy().replace('\\', "/"))
            .collect();
        assert_eq!(walked, vec!["Real/Note.md"]);
    }

    #[cfg(unix)]
    #[test]
    fn skips_dangling_symlinks() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        write(&root.join("Good.md"), "# Good\n");
        symlink(root.join("Missing.md"), root.join("Dangling.md")).expect("dangling symlink");

        let index = NoteIndex::scan(root, true);

        assert_eq!(index.len(), 1);
        assert!(index.diagnostics().is_empty());
    }

    #[test]
    fn indexes_normalized_front_matter_descriptions() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        write(
            &root.join("With.md"),
            "---\ndescription: \"  A   short\\n guide \"\n---\n# With\n",
        );
        write(&root.join("Without.md"), "# Without\n\ndescription: body\n");
        write(
            &root.join("Broken.md"),
            "---\ndescription: [bad\n---\n# Broken\n",
        );

        let index = NoteIndex::scan(root, true);

        assert_eq!(
            index
                .note(Path::new("With.md"))
                .and_then(|note| note.description.as_deref()),
            Some("A short guide")
        );
        assert_eq!(
            index.note(Path::new("Without.md")).unwrap().description,
            None
        );
        assert_eq!(
            index.note(Path::new("Broken.md")).unwrap().description,
            None
        );
    }

    #[test]
    fn refresh_updates_indexed_descriptions() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        let path = root.join("note.md");
        write(&path, "---\ndescription: First\n---\n# Note\n");
        let mut index = NoteIndex::scan(root, true);
        assert_eq!(
            index
                .note(Path::new("note.md"))
                .unwrap()
                .description
                .as_deref(),
            Some("First")
        );

        write(&path, "---\ndescription: Second\n---\n# Note\n");
        index.refresh_path(&path);
        assert_eq!(
            index
                .note(Path::new("note.md"))
                .unwrap()
                .description
                .as_deref(),
            Some("Second")
        );

        write(&path, "# Note without front matter\n");
        index.reindex_file(&path);
        assert_eq!(index.note(Path::new("note.md")).unwrap().description, None);
    }

    #[test]
    fn outlinks_are_in_document_order() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        write(&root.join("Note.md"), "[first](a.md)\n[second](b.md)\n");

        let index = NoteIndex::scan(root, true);

        let links = index.outlinks(Path::new("Note.md")).expect("links");
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].target, "a.md");
        assert_eq!(links[1].target, "b.md");
        assert!(index.outlinks(Path::new("missing.md")).is_none());
    }

    #[test]
    fn incremental_refresh_matches_a_fresh_scan() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        write(
            &root.join("index.md"),
            "# Index\n\n[[Old title]]\n[[New title]]\n",
        );
        write(&root.join("sub/target.md"), "# Old title\n\n## Section\n");
        write(&root.join("sub/extra.md"), "# Extra\n");
        let mut index = NoteIndex::scan(root, true);
        assert!(matches!(
            index.resolve(Path::new("index.md"), 0).map(|r| r.state),
            Some(ResolveState::Resolved(path)) if path == Path::new("sub/target.md")
        ));
        assert_eq!(
            index.resolve(Path::new("index.md"), 1).map(|r| r.state),
            Some(ResolveState::Unresolved)
        );

        let target = root.join("sub/target.md");
        write(&target, "# New title\n\n## Section\n");
        std::fs::remove_file(root.join("sub/extra.md")).expect("remove extra note");
        write(&root.join("added.md"), "# Added\n\n[[New title]]\n");
        index.refresh_paths(&[target, root.join("sub/extra.md"), root.join("added.md")]);

        // The index-only refresh ends up identical to a cold scan, including
        // removals and newly created notes.
        assert_eq!(index, NoteIndex::scan(root, true));
        assert_eq!(
            index.resolve(Path::new("index.md"), 0).map(|r| r.state),
            Some(ResolveState::Unresolved)
        );
        assert!(matches!(
            index.resolve(Path::new("index.md"), 1).map(|r| r.state),
            Some(ResolveState::Resolved(path)) if path == Path::new("sub/target.md")
        ));
        assert_eq!(
            index.resolve(Path::new("index.md"), 0).map(|r| r.target),
            Some("Old title".to_owned())
        );
    }

    #[test]
    fn non_markdown_file_changes_do_not_rescan() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        write(&root.join("index.md"), "# Index\n\n[one](a.md)\n");
        write(&root.join("image.png"), "old");
        let mut index = NoteIndex::scan(root, true);

        // An out-of-band change a full rescan would pick up.
        write(&root.join("index.md"), "# Index\n\n[two](b.md)\n");
        let image = root.join("image.png");
        write(&image, "new content");
        index.refresh_path(&image);
        assert_eq!(
            index.outlinks(Path::new("index.md")).unwrap()[0].target,
            "a.md"
        );

        std::fs::remove_file(&image).expect("remove image");
        index.refresh_paths(&[image]);
        assert_eq!(
            index.outlinks(Path::new("index.md")).unwrap()[0].target,
            "a.md"
        );
    }

    #[test]
    fn directory_changes_still_rescan_for_new_notes() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        write(&root.join("index.md"), "# Index\n\n[one](a.md)\n");
        let mut index = NoteIndex::scan(root, true);

        write(&root.join("sub/Added.md"), "# Added\n");
        index.refresh_path(&root.join("sub"));

        assert!(index.note(Path::new("sub/Added.md")).is_some());
    }

    #[test]
    fn a_batch_refreshes_reported_markdown_and_ignores_other_paths() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        write(&root.join("note.md"), "# Note\n\n[one](a.md)\n");
        write(&root.join("other.md"), "[one](a.md)\n");
        write(&root.join("image.png"), "old");
        let mut index = NoteIndex::scan(root, true);

        write(&root.join("note.md"), "# Note\n\n[two](b.md)\n");
        // Unreported markdown change: a rescan would pick it up, so it must
        // stay stale when the batch only refreshes a reported file.
        write(&root.join("other.md"), "[two](b.md)\n");
        std::fs::remove_file(root.join("image.png")).expect("remove image");
        index.refresh_paths(&[root.join("image.png"), root.join("note.md")]);

        assert_eq!(
            index.outlinks(Path::new("note.md")).unwrap()[0].target,
            "b.md"
        );
        assert_eq!(
            index.outlinks(Path::new("other.md")).unwrap()[0].target,
            "a.md"
        );
    }

    #[test]
    fn reindex_file_forces_a_read_even_when_metadata_matches() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        let path = root.join("note.md");
        write(&path, "# Note\n\n[One](a.md)\n");
        let mut index = NoteIndex::scan(root, true);
        let before = index.note(Path::new("note.md")).expect("indexed").modified;
        let size = std::fs::metadata(&path).expect("metadata").len();

        write(&path, "# Note\n\n[Two](b.md)\n");
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open note");
        if let Some(before) = before {
            file.set_modified(before).expect("restore mtime");
        }
        drop(file);
        assert_eq!(std::fs::metadata(&path).expect("metadata").len(), size);

        // The watcher refresh trusts unchanged metadata; the editor-exit path
        // must not, so it re-reads the file.
        index.refresh_path(&path);
        assert_eq!(
            index.outlinks(Path::new("note.md")).unwrap()[0].target,
            "a.md"
        );
        index.reindex_file(&path);
        assert_eq!(
            index.outlinks(Path::new("note.md")).unwrap()[0].target,
            "b.md"
        );
    }
}
