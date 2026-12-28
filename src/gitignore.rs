//! `.gitignore` matching shared by browser listings, folder scans, and search.

use std::path::Path;

use ignore::Match;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

/// A stack of `.gitignore` matchers from the vault root down to one directory.
///
/// Matchers are applied from shallowest to deepest so nested `.gitignore`
/// files and negation patterns follow git's precedence rules. Unreadable or
/// invalid ignore files are skipped silently.
#[derive(Debug, Clone, Default)]
pub struct GitignoreChain {
    matchers: Vec<Gitignore>,
}

impl GitignoreChain {
    /// Build the chain for entries directly inside `dir`, under `root`.
    pub fn for_dir(root: &Path, dir: &Path) -> Self {
        let mut chain = Self::default();
        let Ok(relative) = dir.strip_prefix(root) else {
            return chain;
        };
        chain.enter(root);
        let mut current = root.to_path_buf();
        for component in relative.components() {
            current.push(component);
            chain.enter(&current);
        }
        chain
    }

    /// Add the `.gitignore` inside `dir`, if one exists.
    pub fn enter(&mut self, dir: &Path) {
        let path = dir.join(".gitignore");
        if !path.is_file() {
            return;
        }
        let mut builder = GitignoreBuilder::new(dir);
        let _ = builder.add(&path);
        if let Ok(matcher) = builder.build() {
            self.matchers.push(matcher);
        }
    }

    /// Remove the most recently added matcher, if any.
    pub fn leave(&mut self) {
        self.matchers.pop();
    }

    /// Whether `path` is ignored by the rules currently in the chain.
    pub fn is_ignored(&self, path: &Path, is_dir: bool) -> bool {
        let mut ignored = false;
        for matcher in &self.matchers {
            match matcher.matched(path, is_dir) {
                Match::Ignore(_) => ignored = true,
                Match::Whitelist(_) => ignored = false,
                Match::None => {}
            }
        }
        ignored
    }
}
