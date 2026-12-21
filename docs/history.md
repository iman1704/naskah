# `history`

Source: `src/history.rs`

## Purpose

Loads read-only commit history for the vault from the local git repository. Given the vault directory, it returns the commits touching files under that directory on the current branch, newest first.

## What it handles

- Reads commits reachable from `HEAD` only; commits on other branches are excluded.
- Scopes the log to files under the given vault directory, including when the vault is a subdirectory of a larger repository.
- Uses only read-only local `git rev-parse` and `git log` commands. No fetch, pull, or repository write runs; optional git locks are disabled.
- Returns an empty list for a repository with no commits yet, or when no commit touches the vault.
- Reports missing `git` on `PATH`, a directory outside any repository, and other `git log` failures as typed errors.
- Parses the local author date and full commit message. The first line is the subject; the remaining lines form the optional body, with paragraph and line breaks preserved.
- Treats commit messages as data: control characters are removed (tabs become spaces, line breaks are kept).

## What it does not handle

- No UI state, navigation, expansion, or rendering. That lives in `src/app` and `src/ui`.
- No live refresh, pagination, or branch switching; each `load` call is a fresh snapshot.
- No diffs, changed-file lists, hashes, or author names.

## Dependencies

- `std::process` — run local `git` commands with piped output.
- `std::path` — locate the vault directory.
- `chrono` — convert author timestamps to local `DateTime`.
- `thiserror` — typed history errors.

## Public API

```rust
pub struct Commit {
    pub date: DateTime<Local>,
    pub subject: String,
    pub body: Option<String>,
}

impl Commit {
    pub fn has_body(&self) -> bool;
}

pub enum HistoryError {
    GitUnavailable,
    NotRepository,
    GitFailed(String),
}

pub fn load(notes_dir: &Path) -> Result<Vec<Commit>, HistoryError>;
```

- `Commit::body` is `None` when the message has only a subject.
- `load(notes_dir)` returns commits touching paths under `notes_dir` on the current branch, newest first, or `HistoryError` when the directory is not in a repository, `git` is missing, or git fails.

## Example

```rust
let commits = history::load(Path::new("/Users/me/notes"))?;
for commit in commits {
    // commit.date, commit.subject, commit.body, commit.has_body()
}
```
