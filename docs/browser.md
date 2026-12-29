# `browser`

Source: `src/browser.rs`

## Purpose

Provides the directory listing behind Naskah's note browser. Given a directory path, it returns the entries the TUI is allowed to show and navigate to.

## What it handles

- Lists immediate children of one directory (no recursion for the entries themselves).
- Includes subdirectories and `*.md` files always (extension match is case-insensitive, so `.MD` counts). With a `CodeExtensions` filter passed to `list_with`, non-markdown regular files whose extension is allowed are also listed as code files; `list(dir)` keeps the markdown-only default.
- Lists dot entries (names starting with `.`) like any other entry, except the exact name `.git`, which is never listed or descended into.
- When `list_filtered` or `folder_scan_filtered` receives `respect_gitignore = true`, entries matched by `.gitignore` files from `root` through the current directory are hidden using `crate::gitignore::GitignoreChain` (nested files and negation supported). Ignored directories are neither listed nor descended into by folder scans; the default helpers keep them visible.
- Follows symlinks to decide whether an entry is a directory; dangling symlinks are skipped. Entries whose metadata cannot be read are also skipped.
- Sorts output in the rendered section order — folders, then Markdown notes, then code files grouped by case-insensitive extension in ascending extension order, with extensionless files last — so linear cursor (`j`/`k`) movement in the app follows the on-screen `FOLDERS` / `FILES` order. Names are ordered case-insensitively within each kind or extension group, with the exact name as a deterministic tie-breaker. With no visible code files, the app renders the file entries under `NOTES` instead of `FILES` without changing this order.
- Collects each entry's modification time for the relative date labels.
- `list` is shallow: folder entries come back with `preview: None` and `children: None`. Folder decoration is computed separately by `folder_scan(path)`, which the event loop runs in the background (see `src/app`); results are merged into the listing when they land.
- `folder_scan` computes `preview` for one folder: the most recently modified markdown note anywhere below that folder. The walk stays markdown-only even when code files are enabled (case-insensitive `*.md`, exact `.git` skipped, unreadable entries and subtrees ignored), follows directory symlinks with a canonical-path visited guard so loops terminate, and skips notes with no reported modification time. Ties go to the lexicographically smaller path. A folder with no markdown notes below it has `preview: None`.
- `folder_scan` also records `children`: counts of the folder's direct, visible children, split into folders and markdown notes. Counts are not recursive, stay markdown-only (code files are not counted), and use the same visibility rules as the listing. A folder that cannot be read reports zero counts.
- `CodeExtensions` parses the config allowlist: case-insensitive extensions with an optional leading dot, or `"*"` to allow every visible non-markdown file. An empty allowlist (`CodeExtensions::markdown_only()`) keeps the markdown-only default; markdown files never match the filter because they are always notes.
- `CodeExtensions` also carries the `code_extensions_exclude` denylist (`parse_with_exclusions`): an excluded extension — or `"*"` — is never allowed, even when the allowlist admits it explicitly or via `"*"`. The denylist only subtracts, so exclusions alone stay markdown-only. Files without an extension are hidden only by an excluded `"*"`.
- `CodeExtensions` exposes its normalized allowlist/exclusions (`allowed()`/`excluded()`, case-folded with leading dots stripped; `allowed()` returns `["*"]` alone for a star allowlist) and `is_excluded(name)`, which reports the denylist independently of the allowlist (markdown never excluded; named exclusions never match extensionless files). `with_exclusions_added(extensions)` returns a copy with normalized extensions added to the denylist (`"*"` sets the excluded-all flag; empty values are ignored). The denylist is still persisted in the config file (see `config::exclude_extensions`).

## What it does not handle

- No UI state, selection, or navigation. That lives in `src/app`.
- No file creation, rename, copy, move, or trash. That lives in `src/files`.
- No reading or rendering of file contents; previews use only listing metadata (name and modification time).
- No date formatting; the UI turns `SystemTime` into relative labels.

## Dependencies

- `std::fs` — read the directory and resolve symlinks.
- `std::path` — build entry paths and check the `.md` extension.
- `std::time` — carry modification times.
- `thiserror` — typed errors.
- `crate::gitignore` — `.gitignore` matching when filtering is enabled.

## Public API

```rust
pub struct CodeExtensions { /* private */ }

impl CodeExtensions {
    pub fn parse<I, S>(extensions: I) -> Self;
    pub fn parse_with_exclusions<I, S, J, T>(allow: I, exclude: J) -> Self;
    pub fn markdown_only() -> Self;
    pub fn is_markdown_only(&self) -> bool;
    pub fn allows(&self, name: &OsStr) -> bool;
    pub fn allowed(&self) -> Vec<String>;
    pub fn excluded(&self) -> Vec<String>;
    pub fn is_excluded(&self, name: &OsStr) -> bool;
    pub fn with_exclusions_added(&self, extensions: &[String]) -> Self;
}

pub enum EntryKind { Folder, Note, Code }

pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub modified: Option<SystemTime>,
    pub preview: Option<NotePreview>,
    pub children: Option<ChildCounts>,
}

impl Entry {
    pub fn kind(&self) -> EntryKind;
    pub fn is_note(&self) -> bool;
    pub fn is_code(&self) -> bool;
}

pub struct NotePreview {
    pub title: String,
    pub modified: SystemTime,
}

pub struct ChildCounts {
    pub folders: usize,
    pub notes: usize,
}

pub enum BrowserError {
    ReadDir { path: PathBuf, source: std::io::Error },
}

pub fn list(dir: &Path) -> Result<Vec<Entry>, BrowserError>;
pub fn list_with(dir: &Path, code: &CodeExtensions) -> Result<Vec<Entry>, BrowserError>;
pub fn list_filtered(
    root: &Path,
    dir: &Path,
    code: &CodeExtensions,
    respect_gitignore: bool,
) -> Result<Vec<Entry>, BrowserError>;

pub struct FolderScan { pub preview: Option<NotePreview>, pub children: ChildCounts }
pub fn folder_scan(dir: &Path) -> FolderScan;
pub fn folder_scan_filtered(root: &Path, dir: &Path, respect_gitignore: bool) -> FolderScan;
```

- `Entry` is one browsable item. `path` is the full joined path (`dir.join(name)`); `is_dir` is true for directories (including symlinks to directories).
- `name` is lossy for display. `path` keeps the original bytes for filesystem operations.
- `list(dir)` returns the sorted, filtered entries for `dir` using the markdown-only default filter; `list_with(dir, code)` also lists non-markdown files allowed by `code`. `list_filtered(root, dir, code, respect_gitignore)` additionally applies `.gitignore` rules rooted at `root` when enabled; `folder_scan_filtered` does the same for previews/counts, descending from the recursive walk with each subdirectory's `.gitignore`. `list`/`list_with`/`folder_scan` keep the default `respect_gitignore = false`. Listing calls return a `BrowserError` if `dir` cannot be read (for example, it does not exist).
- `Entry::kind()` classifies folders, markdown notes (`is_note()`), and visible non-markdown files (`is_code()`) from the entry name/`is_dir`; `Entry` keeps its existing fields so existing constructions stay valid.
- `modified` is `None` when the filesystem does not report a modification time.
- `preview` is `None` for notes, code files, and, from `list`, for folders (decorate with `folder_scan`). `title` is the note's filename stem without `.md`.
- `children` is `Some` for folders once scanned and `None` for non-folders and unscanned folders.

## Example

```rust
let entries = browser::list(Path::new("/Users/me/notes"))?;
let code = CodeExtensions::parse(["py", "rs", ".toml"]);
let with_code = browser::list_with(Path::new("/Users/me/notes"), &code)?;
for entry in with_code {
    // entry.name, entry.path, entry.kind(), entry.modified, entry.preview, entry.children
}
```
