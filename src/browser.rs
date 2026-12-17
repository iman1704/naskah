//! Directory listing for the note browser.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use thiserror::Error;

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
/// Hidden names and entries whose metadata cannot be read (including dangling
/// symlinks) are skipped. Directories come first, then files. Each group is
/// sorted case-insensitively by name, with the exact name as a tie-breaker.
pub fn list(dir: &Path) -> Result<Vec<Entry>, BrowserError> {
    let read_dir = fs::read_dir(dir).map_err(|source| BrowserError::ReadDir {
        path: dir.to_path_buf(),
        source,
    })?;

    let mut entries = Vec::new();
    for item in read_dir {
        let item = item.map_err(|source| BrowserError::ReadDir {
            path: dir.to_path_buf(),
            source,
        })?;

        let name = item.file_name();
        let display = name.to_string_lossy();
        if display.starts_with('.') {
            continue;
        }

        let path = item.path();
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        let is_dir = metadata.is_dir();
        if !is_dir && !(metadata.is_file() && is_markdown(&name)) {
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

    for entry in &mut entries {
        if entry.is_dir {
            let mut visited = HashSet::new();
            let scan = scan_folder(&entry.path, &mut visited);
            entry.preview = scan.newest.map(|note| NotePreview {
                title: note.title,
                modified: note.modified,
            });
            entry.children = Some(scan.children);
        }
    }

    entries
        .sort_by_cached_key(|entry| (!entry.is_dir, entry.name.to_lowercase(), entry.name.clone()));

    Ok(entries)
}

/// The newest note found while walking a folder's subtree.
struct NewestNote {
    title: String,
    path: PathBuf,
    modified: SystemTime,
}

/// What a recursive folder walk finds for one directory.
struct FolderScan {
    newest: Option<NewestNote>,
    children: ChildCounts,
}

fn scan_folder(dir: &Path, visited: &mut HashSet<PathBuf>) -> FolderScan {
    let mut scan = FolderScan {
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
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = item.path();
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };

        let candidate = if metadata.is_dir() {
            scan.children.folders += 1;
            scan_folder(&path, visited).newest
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

fn is_markdown(name: &OsStr) -> bool {
    Path::new(name)
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}
