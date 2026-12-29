//! Directory listing for the note browser.

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use thiserror::Error;

use crate::gitignore::GitignoreChain;

/// Which non-markdown files the browser lists in `FILES`.
///
/// The default is markdown-only: no code files are listed. Extensions are
/// compared case-insensitively and stored without their leading dot; `*`
/// shows every visible non-markdown file.
///
/// The filter also carries an exclusion list (the `code_extensions_exclude`
/// config key). An excluded extension is never allowed, even when the
/// allowlist admits it explicitly or via `*`: the denylist takes precedence
/// over the allowlist. Excluding `*` hides every code file again. The
/// exclusion only subtracts from what the allowlist admits, so with an
/// empty allowlist the filter stays markdown-only regardless of exclusions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeExtensions {
    all: bool,
    extensions: BTreeSet<String>,
    excluded_all: bool,
    excluded: BTreeSet<String>,
}

impl CodeExtensions {
    /// The markdown-only default: no code files are visible.
    pub fn markdown_only() -> Self {
        Self::default()
    }

    /// Build a filter from configured extension names.
    ///
    /// Values are trimmed and matched case-insensitively; a leading `.` is
    /// optional and `*` includes all non-markdown files. Empty values and
    /// duplicate extensions are ignored.
    pub fn parse<I, S>(values: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self::parse_with_exclusions(values, [] as [&str; 0])
    }

    /// Build a filter from an allowlist plus an exclusion list.
    ///
    /// Both sides are normalised like [`Self::parse`]. An excluded
    /// extension (or `*`) always wins over the allowlist; see the type
    /// docs. Files without an extension are hidden by an excluded `*`
    /// but never by a named excluded extension.
    pub fn parse_with_exclusions<I, S, J, T>(allow: I, exclude: J) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
        J: IntoIterator<Item = T>,
        T: AsRef<str>,
    {
        let (all, extensions) = parse_values(allow);
        let (excluded_all, excluded) = parse_values(exclude);
        Self {
            all,
            extensions,
            excluded_all,
            excluded,
        }
    }

    /// Whether no code files are configured (the default).
    ///
    /// Exclusions alone do not leave markdown-only mode: with an empty
    /// allowlist nothing is shown either way.
    pub fn is_markdown_only(&self) -> bool {
        !self.all && self.extensions.is_empty()
    }

    /// Whether `name` is a visible non-markdown file under this filter.
    ///
    /// Markdown files are always listed as notes instead, so they never
    /// match here even if `.md` is configured. A denylisted extension (or
    /// an excluded `*`) never matches, even when the allowlist admits the
    /// file. Files without an extension are admitted only by an allowed
    /// `*` and hidden only by an excluded `*`.
    pub fn allows(&self, name: &OsStr) -> bool {
        if is_markdown(name) || self.excluded_all {
            return false;
        }
        let extension = Path::new(name)
            .extension()
            .and_then(OsStr::to_str)
            .map(str::to_ascii_lowercase);
        if let Some(extension) = &extension
            && self.excluded.contains(extension)
        {
            return false;
        }
        if self.all {
            return true;
        }
        extension.is_some_and(|extension| self.extensions.contains(&extension))
    }

    /// The normalized allowlist, without leading dots or exclusions.
    ///
    /// An allowlist containing `*` is represented by `["*"]` alone.
    pub fn allowed(&self) -> Vec<String> {
        if self.all {
            vec!["*".to_owned()]
        } else {
            self.extensions.iter().cloned().collect()
        }
    }

    /// The normalized exclusion list, without leading dots.
    ///
    /// When exclusions contain `*`, it is returned first, followed by any
    /// named exclusions.
    pub fn excluded(&self) -> Vec<String> {
        let mut excluded = Vec::with_capacity(self.excluded.len() + usize::from(self.excluded_all));
        if self.excluded_all {
            excluded.push("*".to_owned());
        }
        excluded.extend(self.excluded.iter().cloned());
        excluded
    }

    /// Whether the denylist excludes `name`, independently of the allowlist.
    ///
    /// Markdown is never excluded. Named exclusions do not match files
    /// without an extension; an excluded `*` does.
    pub fn is_excluded(&self, name: &OsStr) -> bool {
        !is_markdown(name)
            && (self.excluded_all
                || Path::new(name)
                    .extension()
                    .and_then(OsStr::to_str)
                    .map(str::to_ascii_lowercase)
                    .is_some_and(|extension| self.excluded.contains(&extension)))
    }

    /// Return a copy with normalized extensions added to the denylist.
    ///
    /// Empty values are ignored and `*` excludes every non-markdown file.
    pub fn with_exclusions_added(&self, extensions: &[String]) -> Self {
        let mut updated = self.clone();
        for extension in extensions {
            match normalise(extension).as_deref() {
                Some("*") => updated.excluded_all = true,
                Some(extension) => {
                    updated.excluded.insert(extension.to_owned());
                }
                None => {}
            }
        }
        updated
    }
}

/// Trim, strip leading dots, and lowercase a configured extension value;
/// `None` for empty values.
/// Parse configured values into a `*` flag plus a set of normalised
/// extensions.
fn parse_values<I, S>(values: I) -> (bool, BTreeSet<String>)
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut all = false;
    let mut extensions = BTreeSet::new();
    for value in values {
        match normalise(value.as_ref()).as_deref() {
            Some("*") => all = true,
            Some(extension) => {
                extensions.insert(extension.to_owned());
            }
            None => {}
        }
    }
    (all, extensions)
}

fn normalise(value: &str) -> Option<String> {
    let value = value.trim().trim_start_matches('.').to_ascii_lowercase();
    (!value.is_empty()).then_some(value)
}

/// The most recently modified markdown note below a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotePreview {
    /// Note filename without its directory or `.md` extension.
    pub title: String,
    /// Modification time used for the date label.
    pub modified: SystemTime,
}

/// Counts of a folder's direct, visible children.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChildCounts {
    /// Visible subdirectories directly inside the folder.
    pub folders: usize,
    /// Visible markdown notes directly inside the folder.
    pub notes: usize,
}

/// One browsable item in a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// File name without its directory.
    pub name: String,
    /// Full path (`dir.join(name)`).
    pub path: PathBuf,
    /// Whether the entry is a directory (symlinks are followed).
    pub is_dir: bool,
    /// Last modification time, when the filesystem reports one.
    pub modified: Option<SystemTime>,
    /// Latest markdown note anywhere below a folder; `None` for notes.
    pub preview: Option<NotePreview>,
    /// Direct visible children of a folder; `None` for notes.
    pub children: Option<ChildCounts>,
}

/// What kind of item a browser entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Folder,
    Note,
    Code,
}

impl Entry {
    /// The entry's kind: folders, markdown notes, or non-markdown code/text.
    pub fn kind(&self) -> EntryKind {
        if self.is_dir {
            EntryKind::Folder
        } else if is_markdown(self.name.as_ref()) {
            EntryKind::Note
        } else {
            EntryKind::Code
        }
    }

    /// Whether this is a markdown note.
    pub fn is_note(&self) -> bool {
        self.kind() == EntryKind::Note
    }

    /// Whether this is a visible non-markdown code or text file.
    pub fn is_code(&self) -> bool {
        self.kind() == EntryKind::Code
    }
}

/// Errors from listing a directory.
#[derive(Debug, Error)]
pub enum BrowserError {
    #[error("could not read directory {}: {source}", .path.display())]
    ReadDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// List the visible folders and markdown notes directly inside `dir`.
///
/// This is [`list_with`] with the markdown-only default filter.
pub fn list(dir: &Path) -> Result<Vec<Entry>, BrowserError> {
    list_with(dir, &CodeExtensions::markdown_only())
}

/// List the visible folders, markdown notes, and allowed code files in `dir`.
///
/// Dot entries (names starting with `.`) are listed like any other entry,
/// except the exact name `.git`, which is never listed or descended into.
/// Entries whose metadata cannot be read (including dangling symlinks) are
/// skipped. Markdown notes are always listed; non-markdown regular files are
/// listed when `code` allows them. Order matches the rendered FOLDERS / FILES
/// grouping: folders first, then notes, then code files grouped by
/// case-insensitive extension with extensionless files last, so linear cursor
/// movement follows the on-screen order. Names are sorted case-insensitively
/// within each kind or extension group, with the exact name as a tie-breaker.
/// With no visible code files, the rendered file section falls back to NOTES
/// without changing this order.
pub fn list_with(dir: &Path, code: &CodeExtensions) -> Result<Vec<Entry>, BrowserError> {
    list_filtered(dir, dir, code, false)
}

/// List visible entries in `dir`, applying `.gitignore` rules rooted at `root`
/// when `respect_gitignore` is enabled.
///
/// `dir` is normally `root` or one of its descendants. The chain includes
/// `.gitignore` files from `root` down to `dir`. Dot entries are listed like
/// any other entry except the exact name `.git`; see [`list_with`].
pub fn list_filtered(
    root: &Path,
    dir: &Path,
    code: &CodeExtensions,
    respect_gitignore: bool,
) -> Result<Vec<Entry>, BrowserError> {
    let read_dir = fs::read_dir(dir).map_err(|source| BrowserError::ReadDir {
        path: dir.to_path_buf(),
        source,
    })?;
    let ignore = respect_gitignore.then(|| GitignoreChain::for_dir(root, dir));

    let mut entries = Vec::new();
    for item in read_dir {
        let item = item.map_err(|source| BrowserError::ReadDir {
            path: dir.to_path_buf(),
            source,
        })?;

        let name = item.file_name();
        let display = name.to_string_lossy();
        if is_skipped(&name) {
            continue;
        }

        let path = item.path();
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        let is_dir = metadata.is_dir();
        if ignore
            .as_ref()
            .is_some_and(|ignore| ignore.is_ignored(&path, is_dir))
        {
            continue;
        }
        if !is_dir && !(metadata.is_file() && (is_markdown(&name) || code.allows(&name))) {
            continue;
        }

        entries.push(Entry {
            name: display.into_owned(),
            path,
            is_dir,
            modified: metadata.modified().ok(),
            preview: None,
            children: None,
        });
    }

    entries.sort_by_cached_key(|entry| {
        let (extension_rank, extension) = code_extension_group(entry);
        (
            kind_rank(entry),
            extension_rank,
            extension,
            entry.name.to_lowercase(),
            entry.name.clone(),
        )
    });

    Ok(entries)
}

/// The newest note found while walking a folder's subtree.
struct NewestNote {
    title: String,
    path: PathBuf,
    modified: SystemTime,
}

/// What a recursive folder walk finds for one directory.
#[derive(Debug, Clone)]
pub struct FolderScan {
    /// Latest markdown note anywhere below the folder.
    pub preview: Option<NotePreview>,
    /// Direct visible children counts.
    pub children: ChildCounts,
}

/// Walk a folder subtree to find its newest note and direct child counts.
///
/// This is the recursive work `list` used to do inline; callers should run it
/// off the startup path and merge the result into the entry.
pub fn folder_scan(dir: &Path) -> FolderScan {
    folder_scan_filtered(dir, dir, false)
}

/// Like [`folder_scan`], but applies `.gitignore` rules rooted at `root` when
/// `respect_gitignore` is enabled.
pub fn folder_scan_filtered(root: &Path, dir: &Path, respect_gitignore: bool) -> FolderScan {
    let mut visited = HashSet::new();
    let mut ignore = respect_gitignore.then(|| GitignoreChain::for_dir(root, dir));
    let scan = scan_folder(dir, &mut visited, ignore.as_mut());
    FolderScan {
        preview: scan.newest.map(|note| NotePreview {
            title: note.title,
            modified: note.modified,
        }),
        children: scan.children,
    }
}

struct FolderScanInner {
    newest: Option<NewestNote>,
    children: ChildCounts,
}

fn scan_folder(
    dir: &Path,
    visited: &mut HashSet<PathBuf>,
    mut ignore: Option<&mut GitignoreChain>,
) -> FolderScanInner {
    let mut scan = FolderScanInner {
        newest: None,
        children: ChildCounts::default(),
    };
    let Some(canonical) = fs::canonicalize(dir).ok() else {
        return scan;
    };
    if !visited.insert(canonical) {
        return scan;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return scan;
    };

    for item in read_dir.flatten() {
        let name = item.file_name();
        if is_skipped(&name) {
            continue;
        }
        let path = item.path();
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        let is_dir = metadata.is_dir();
        if ignore
            .as_deref()
            .is_some_and(|ignore| ignore.is_ignored(&path, is_dir))
        {
            continue;
        }

        let candidate = if is_dir {
            scan.children.folders += 1;
            if let Some(ignore) = ignore.as_deref_mut() {
                ignore.enter(&path);
                let newest = scan_folder(&path, visited, Some(ignore)).newest;
                ignore.leave();
                newest
            } else {
                scan_folder(&path, visited, None).newest
            }
        } else if metadata.is_file() && is_markdown(&name) {
            scan.children.notes += 1;
            let Some(modified) = metadata.modified().ok() else {
                continue;
            };
            Some(NewestNote {
                title: note_title(&name),
                path,
                modified,
            })
        } else {
            None
        };

        if let Some(candidate) = candidate
            && scan
                .newest
                .as_ref()
                .is_none_or(|current| is_newer(&candidate, current))
        {
            scan.newest = Some(candidate);
        }
    }

    scan
}

/// Prefer the greatest modification time, then the smallest path.
fn is_newer(candidate: &NewestNote, current: &NewestNote) -> bool {
    candidate.modified > current.modified
        || (candidate.modified == current.modified && candidate.path < current.path)
}

fn note_title(name: &OsStr) -> String {
    Path::new(name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_string_lossy().into_owned())
}

/// Sort rank matching the rendered section order: folders, notes, then code.
fn kind_rank(entry: &Entry) -> u8 {
    match entry.kind() {
        EntryKind::Folder => 0,
        EntryKind::Note => 1,
        EntryKind::Code => 2,
    }
}

/// Code extension grouping key: normalized extension, with extensionless files
/// ranked after every named extension. Other kinds use a neutral key because
/// `kind_rank` already separates them.
fn code_extension_group(entry: &Entry) -> (u8, String) {
    if !entry.is_code() {
        return (0, String::new());
    }
    match Path::new(&entry.name).extension() {
        Some(extension) if !extension.is_empty() => {
            (0, extension.to_string_lossy().to_ascii_lowercase())
        }
        _ => (1, String::new()),
    }
}

fn is_markdown(name: &OsStr) -> bool {
    Path::new(name)
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

/// Whether a directory entry is excluded from listings and folder scans.
///
/// Only the exact name `.git` is skipped. Other dot entries (`.gitignore`,
/// `.github`, `.git.md`, `.hidden`, …) are treated like regular entries.
fn is_skipped(name: &OsStr) -> bool {
    name == OsStr::new(".git")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_accessors_return_normalized_sorted_values() {
        let filter = CodeExtensions::parse_with_exclusions([".RS", "py", "rs"], ["PNG", ".py"]);
        assert_eq!(filter.allowed(), ["py", "rs"]);
        assert_eq!(filter.excluded(), ["png", "py"]);

        let all = CodeExtensions::parse_with_exclusions(["*", "rs"], ["*", "png"]);
        assert_eq!(all.allowed(), ["*"]);
        assert_eq!(all.excluded(), ["*", "png"]);
    }

    #[test]
    fn exclusion_checks_cover_markdown_named_extensions_and_extensionless_files() {
        let named = CodeExtensions::parse_with_exclusions(["*"], ["rs"]);
        assert!(named.is_excluded(OsStr::new("MAIN.RS")));
        assert!(!named.is_excluded(OsStr::new("main.py")));
        assert!(!named.is_excluded(OsStr::new("README")));
        assert!(!named.is_excluded(OsStr::new("note.md")));

        let all = named.with_exclusions_added(&["*".to_owned()]);
        assert!(all.is_excluded(OsStr::new("README")));
        assert!(all.is_excluded(OsStr::new("main.py")));
        assert!(!all.is_excluded(OsStr::new("note.md")));
    }

    #[test]
    fn adding_exclusions_normalizes_and_leaves_the_original_unchanged() {
        let original = CodeExtensions::parse(["*"]);
        let updated = original.with_exclusions_added(&[
            " RS ".to_owned(),
            ".rs".to_owned(),
            String::new(),
            ".PY".to_owned(),
        ]);

        assert_eq!(updated.excluded(), ["py", "rs"]);
        assert!(original.excluded().is_empty());
        assert!(!updated.allows(OsStr::new("main.rs")));
        assert!(!updated.allows(OsStr::new("main.py")));
        assert!(updated.allows(OsStr::new("main.txt")));
    }
}
