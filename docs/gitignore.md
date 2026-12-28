# `gitignore`

Source: `src/gitignore.rs`

## Purpose

Provides `.gitignore` matching shared by browser listings, folder scans, and search so the `respect_gitignore` toggle hides the same entries everywhere.

## What it handles

- Builds a chain of `.gitignore` matchers from the vault root down to a target directory using the `ignore` crate's gitignore parser.
- Supports standard gitignore syntax, including nested `.gitignore` files, directory patterns, and negation (`!`) patterns. Deeper files take precedence over shallower ones, and later rules within a file follow git's ordering.
- `enter` and `leave` let recursive walkers add and remove a directory's `.gitignore` as they descend, without reloading ancestor rules.
- Unreadable or invalid `.gitignore` files and individual invalid glob lines are skipped silently.

## What it does not handle

- It does not read `.git/info/exclude`, global git excludes, or plain `.ignore` files; only `.gitignore` files under the vault root are consulted.
- It does not walk directories itself or filter entries; callers pass each entry path and whether it is a directory.
- It does not handle config loading or decide whether the toggle is enabled.

## Dependencies

- `ignore` — `GitignoreBuilder`, `Gitignore`, and `Match` for gitignore parsing and matching.
- `std::path` — directory and path traversal.

## Public API

```rust
pub struct GitignoreChain { /* private */ }

impl GitignoreChain {
    pub fn for_dir(root: &Path, dir: &Path) -> Self;
    pub fn enter(&mut self, dir: &Path);
    pub fn leave(&mut self);
    pub fn is_ignored(&self, path: &Path, is_dir: bool) -> bool;
}
```

- `for_dir(root, dir)` loads `.gitignore` files from `root` through `dir` inclusive; if `dir` is not under `root`, the chain is empty.
- `enter(dir)` pushes the matcher for `dir/.gitignore` when that file exists; `leave()` pops the most recent matcher.
- `is_ignored(path, is_dir)` returns whether the deepest matching rule ignores `path` (whitelist/negation rules clear a prior ignore).

## Example

```rust
let mut ignore = GitignoreChain::for_dir(root, root);
if !ignore.is_ignored(&root.join("draft.md"), false) {
    // list the note
}
ignore.enter(&root.join("sub"));
```
