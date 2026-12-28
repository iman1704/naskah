//! Vault-wide search snapshot, weighted scoring, ranking, and best-hit snippets.
//!
//! Opening search reads every visible markdown note once into a process-local
//! [`Snapshot`]. When code visibility is configured, the files allowed by
//! [`crate::browser::CodeExtensions`] join the snapshot by filename only —
//! their bodies are never read. Queries run entirely in memory against that
//! snapshot: the whole trimmed query must appear as one case-insensitive,
//! NFC-normalised substring of a field (no fuzzy matching, tokenising,
//! regex, or diacritic folding). Results are ranked by a weighted field
//! score with deterministic tie-breaks, and each result carries the best-hit
//! field plus a sanitised one-line snippet.

use std::collections::HashSet;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Minimum number of files before a scan fans out across worker threads.
const PARALLEL_SCAN_THRESHOLD: usize = 8;

use memchr::memmem::Finder;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use crate::browser::CodeExtensions;
use crate::gitignore::GitignoreChain;
use crate::links::{NoteIndex, extract};
use crate::note_meta;

/// Title field base score: as large as the capped body contribution (10 × 10).
const TITLE_WEIGHT: usize = 100;
/// Bonus when the whole title equals the query.
const TITLE_EXACT_BONUS: usize = 50;
/// Bonus when the title starts with the query (exact title wins first).
const TITLE_PREFIX_BONUS: usize = 25;
/// Vault-relative path field score.
const PATH_WEIGHT: usize = 80;
/// Headings field score per matching heading.
const HEADING_WEIGHT: usize = 50;
/// Maximum number of matching headings that add to the score. Capped at one
/// so heading matches stay below a bare title hit (50 < 100); extra matching
/// headings still count as tie-break evidence.
const HEADING_CAP: usize = 1;
/// Front-matter description field score.
const DESCRIPTION_WEIGHT: usize = 30;
/// Body field score per occurrence.
const BODY_WEIGHT: usize = 10;
/// Maximum number of body occurrences that add to the score.
const BODY_CAP: usize = 10;
/// Score penalty per ancestor folder level, so files closer to the vault root
/// rank above otherwise-equivalent files in child folders. Matches one body
/// occurrence. Applied to every match (notes and code files), floored at 1.
const DEPTH_PENALTY: usize = 10;

/// A read-once snapshot of every visible markdown note under a vault root,
/// plus filename-only entries for the code files the caller allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    notes: Vec<SnapshotNote>,
}

/// Result of reconciling one or more vault paths with a loaded snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshOutcome {
    /// At least one snapshot entry changed.
    Updated,
    /// Nothing in the snapshot needed to change.
    Unchanged,
    /// A directory changed; a full background scan is needed.
    NeedsRescan,
}

/// A file discovered during a walk, ready to be read by a worker.
enum ScanTask {
    Note {
        path: PathBuf,
        relative: PathBuf,
        modified: Option<SystemTime>,
    },
    Code {
        name: std::ffi::OsString,
        relative: PathBuf,
        modified: Option<SystemTime>,
    },
}

/// What one snapshot note holds. Built from a single read of the source.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SnapshotNote {
    /// Path relative to the vault root, used for opening the note.
    relative: PathBuf,
    /// Whether this entry is a code file matched by filename only.
    is_code: bool,
    /// Vault-relative path with `/` separators, used for matching and display.
    path: String,
    /// `path` NFC-normalised and lowercased, precomputed for searching.
    path_norm: String,
    /// First H1, else the filename stem.
    title: String,
    /// `title` NFC-normalised and lowercased, precomputed for searching.
    title_norm: String,
    /// Heading texts in document order.
    headings: Vec<String>,
    /// `headings` NFC-normalised and lowercased, precomputed for searching.
    headings_norm: Vec<String>,
    /// One-line front-matter description, when present.
    description: Option<String>,
    /// `description` NFC-normalised and lowercased, precomputed for searching.
    description_norm: Option<String>,
    /// Body source after a valid front-matter block is removed.
    body: String,
    /// Whole `body` NFC-normalised and lowercased once, precomputed for
    /// searching. NFC/lowercasing cannot introduce or remove `\n` (a newline
    /// is its own composition boundary), so `body_norm` lines align 1:1 with
    /// `body` lines when both are split by `\n`.
    body_norm: String,
    /// Zero-based source line index of the first body line.
    body_start_line: usize,
    /// Modification time for the recency tie-break.
    modified: Option<SystemTime>,
}

/// One ranked search hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResult {
    /// Vault-relative path, suitable for joining with the vault root.
    pub relative: PathBuf,
    /// Vault-relative path with `/` separators.
    pub path: String,
    /// Note title (first H1, else filename stem); for code files, the
    /// filename with its extension.
    pub title: String,
    /// Byte range of the matched query in `title`, when the title matched.
    pub title_match: Option<Range<usize>>,
    /// Byte range of the matched query in `path`, when the path matched.
    pub path_match: Option<Range<usize>>,
    /// Whether this result is a code file matched by filename only.
    pub is_code: bool,
    /// Sanitised one-line snippet with the matched range when applicable.
    pub snippet: Snippet,
    /// The highest-weight field the query matched, with landing details.
    pub best_hit: BestHit,
    /// Weighted score used for ranking.
    pub score: usize,
}

/// A one-line snippet and the byte range of the matched query inside it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snippet {
    /// Sanitised text: whitespace collapsed to single spaces, control
    /// characters removed. Empty when the note has no snippet.
    pub text: String,
    /// Byte range of the matched substring inside `text`, when the snippet
    /// shows the matching field. Context-only snippets have `None`.
    pub matched: Option<Range<usize>>,
}

/// The highest-weight field a note matched, used for snippets and landing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BestHit {
    /// Title match; open at the top.
    Title,
    /// Vault-relative path match; open at the top.
    Path,
    /// Heading match; scroll to the heading.
    Heading {
        /// Heading text as extracted from the note.
        text: String,
        /// Duplicate occurrence index among headings with the same text.
        occurrence: usize,
    },
    /// Front-matter description match; open at the top.
    Description,
    /// Body line match; scroll to the matching rendered line text.
    Body {
        /// Matching source line text.
        text: String,
        /// One-based source line number in the original file.
        source_line: usize,
    },
}

/// A scored candidate before sorting and conversion into a [`SearchResult`].
struct Candidate<'a> {
    note: &'a SnapshotNote,
    score: usize,
    occurrences: usize,
    title_path_len: usize,
    title_match: Option<Range<usize>>,
    path_match: Option<Range<usize>>,
    best_hit: BestHit,
    snippet: Snippet,
}

impl Snapshot {
    /// Recursively read every visible markdown note under `root`.
    ///
    /// The walk uses the same visibility rules as the link index: only
    /// case-insensitive `*.md` files, hidden names starting with `.` skipped,
    /// directory symlinks followed with a canonical-path loop guard, and
    /// dangling symlinks skipped. Unreadable or non-UTF-8 files are skipped
    /// silently.
    pub fn scan(root: &Path) -> Self {
        Self::scan_with(root, &CodeExtensions::markdown_only())
    }

    /// Like [`Self::scan`], but also records the non-markdown files allowed
    /// by `code` after its exclusions by filename only: their bodies are
    /// never read, headings and description stay empty, and the filename
    /// (with extension) is the title. The markdown-only default keeps the
    /// scan notes-only, and exclusions never hide markdown notes.
    pub fn scan_with(root: &Path, code: &CodeExtensions) -> Self {
        Self::scan_filtered(root, code, false)
    }

    /// Like [`Self::scan_with`], but also hides entries matched by
    /// `.gitignore` files under `root` when `respect_gitignore` is enabled.
    pub fn scan_filtered(root: &Path, code: &CodeExtensions, respect_gitignore: bool) -> Self {
        let mut tasks = Vec::new();
        let mut visited = HashSet::new();
        let mut ignore = respect_gitignore.then(|| GitignoreChain::for_dir(root, root));
        walk(
            root,
            Path::new(""),
            &mut visited,
            &mut tasks,
            code,
            ignore.as_mut(),
        );
        Self {
            notes: process_tasks(tasks),
        }
    }

    /// Reconcile the snapshot after one reported path changed.
    ///
    /// Markdown and allowed code files are re-read immediately; removed paths
    /// drop their entries (including descendants of a removed directory). An
    /// existing directory returns [`RefreshOutcome::NeedsRescan`] because it
    /// may contain added or removed files, asking the caller to schedule a
    /// full background scan.
    pub fn refresh_path(
        &mut self,
        root: &Path,
        path: &Path,
        code: &CodeExtensions,
    ) -> RefreshOutcome {
        self.refresh_path_filtered(root, path, code, false)
    }

    /// Like [`Self::refresh_path`], also dropping files matched by
    /// `.gitignore` under `root` when `respect_gitignore` is enabled.
    pub fn refresh_path_filtered(
        &mut self,
        root: &Path,
        path: &Path,
        code: &CodeExtensions,
        respect_gitignore: bool,
    ) -> RefreshOutcome {
        let Some(relative) = relative_key(root, path) else {
            return RefreshOutcome::Unchanged;
        };
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        match fs::metadata(&absolute) {
            Ok(metadata) if metadata.is_dir() => RefreshOutcome::NeedsRescan,
            Ok(metadata) if metadata.is_file() => {
                let name = absolute
                    .file_name()
                    .or_else(|| relative.file_name())
                    .map(std::ffi::OsStr::to_os_string)
                    .unwrap_or_default();
                let ignored = respect_gitignore && {
                    let parent = relative.parent().unwrap_or(Path::new(""));
                    let chain = GitignoreChain::for_dir(root, &root.join(parent));
                    chain.is_ignored(&root.join(&relative), false)
                };
                if ignored {
                    if self.remove_entry(&relative) {
                        RefreshOutcome::Updated
                    } else {
                        RefreshOutcome::Unchanged
                    }
                } else if is_markdown(&relative) {
                    let note = read_note(&absolute, relative.clone(), metadata.modified().ok());
                    match note {
                        Some(note) => {
                            self.replace_entry(relative, Some(note));
                            RefreshOutcome::Updated
                        }
                        None => {
                            let changed = self.remove_entry(&relative);
                            if changed {
                                RefreshOutcome::Updated
                            } else {
                                RefreshOutcome::Unchanged
                            }
                        }
                    }
                } else if code.allows(&name) {
                    let entry = code_entry(&name, relative.clone(), metadata.modified().ok());
                    self.replace_entry(relative, Some(entry));
                    RefreshOutcome::Updated
                } else if self.remove_entry(&relative) {
                    RefreshOutcome::Updated
                } else {
                    RefreshOutcome::Unchanged
                }
            }
            _ => {
                let changed = self.remove_subtree(&relative);
                if changed {
                    RefreshOutcome::Updated
                } else {
                    RefreshOutcome::Unchanged
                }
            }
        }
    }

    /// Reconcile a batch of changed paths, returning whether any path still
    /// needs a full rescan while keeping the updates already applied.
    pub fn refresh_paths(
        &mut self,
        root: &Path,
        paths: &[PathBuf],
        code: &CodeExtensions,
    ) -> RefreshOutcome {
        self.refresh_paths_filtered(root, paths, code, false)
    }

    /// Like [`Self::refresh_paths`], applying the `.gitignore` toggle.
    pub fn refresh_paths_filtered(
        &mut self,
        root: &Path,
        paths: &[PathBuf],
        code: &CodeExtensions,
        respect_gitignore: bool,
    ) -> RefreshOutcome {
        let mut outcome = RefreshOutcome::Unchanged;
        for path in paths {
            match self.refresh_path_filtered(root, path, code, respect_gitignore) {
                RefreshOutcome::NeedsRescan => outcome = RefreshOutcome::NeedsRescan,
                RefreshOutcome::Updated if outcome == RefreshOutcome::Unchanged => {
                    outcome = RefreshOutcome::Updated;
                }
                _ => {}
            }
        }
        outcome
    }

    fn replace_entry(&mut self, relative: PathBuf, entry: Option<SnapshotNote>) {
        if let Some(index) = self.notes.iter().position(|note| note.relative == relative) {
            if let Some(entry) = entry {
                self.notes[index] = entry;
            } else {
                self.notes.remove(index);
            }
        } else if let Some(entry) = entry {
            self.notes.push(entry);
        }
    }

    fn remove_entry(&mut self, relative: &Path) -> bool {
        let before = self.notes.len();
        self.notes.retain(|note| note.relative != relative);
        self.notes.len() != before
    }

    fn remove_subtree(&mut self, relative: &Path) -> bool {
        let before = self.notes.len();
        self.notes
            .retain(|note| !note.relative.starts_with(relative));
        self.notes.len() != before
    }

    /// Build the metadata-only snapshot from an already scanned link index.
    ///
    /// Titles, paths, headings, descriptions, and modification times are
    /// copied from the index without filesystem reads. Body text is empty
    /// until a full [`Self::scan`] replaces this snapshot.
    pub fn from_index(index: &NoteIndex) -> Self {
        let notes = index
            .notes()
            .map(|(relative, note)| {
                let path = relative.to_string_lossy().replace('\\', "/");
                let headings: Vec<String> = note
                    .headings
                    .iter()
                    .map(|heading| heading.text.clone())
                    .collect();
                let description = note.description.clone();
                SnapshotNote {
                    relative: relative.to_path_buf(),
                    is_code: false,
                    path_norm: normalize(&path),
                    path,
                    title_norm: normalize(&note.title),
                    title: note.title.clone(),
                    headings_norm: headings.iter().map(|heading| normalize(heading)).collect(),
                    headings,
                    description_norm: description.as_deref().map(normalize),
                    description,
                    body_norm: String::new(),
                    body: String::new(),
                    body_start_line: 0,
                    modified: note.modified,
                }
            })
            .collect();
        Self { notes }
    }

    /// An empty snapshot used while the link index is still loading.
    pub fn empty() -> Self {
        Self { notes: Vec::new() }
    }

    /// Number of entries (notes and code files) in the snapshot.
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    /// Whether the snapshot has no entries.
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// Score and rank every note that matches `query`.
    ///
    /// The trimmed query must appear as one substring of a field after NFC
    /// normalisation and lowercasing. Empty or whitespace-only queries return
    /// no results.
    pub fn search(&self, query: &str) -> Vec<SearchResult> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        let needle = normalize(trimmed);
        if needle.is_empty() {
            return Vec::new();
        }
        let finder = Finder::new(&needle);

        let mut candidates: Vec<Candidate<'_>> = self
            .notes
            .iter()
            .filter_map(|note| score_note(note, &needle, &finder))
            .collect();

        candidates.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.occurrences.cmp(&a.occurrences))
                .then_with(|| a.title_path_len.cmp(&b.title_path_len))
                .then_with(|| compare_modified(a.note.modified, b.note.modified))
                .then_with(|| a.note.path.cmp(&b.note.path))
        });

        candidates
            .into_iter()
            .map(|candidate| SearchResult {
                relative: candidate.note.relative.clone(),
                path: candidate.note.path.clone(),
                title: candidate.note.title.clone(),
                title_match: candidate.title_match,
                path_match: candidate.path_match,
                is_code: candidate.note.is_code,
                snippet: candidate.snippet,
                best_hit: candidate.best_hit,
                score: candidate.score,
            })
            .collect()
    }
}

fn score_note<'a>(
    note: &'a SnapshotNote,
    needle: &str,
    finder: &Finder<'_>,
) -> Option<Candidate<'a>> {
    let title_hit = finder.find(note.title_norm.as_bytes()).is_some();
    let title_match = title_hit
        .then(|| find_original_match(&note.title, needle))
        .flatten();

    // Code files match their filename only: the parent folders in the path
    // must not surface them, and there is no body text to search.
    let path_hit = !note.is_code && finder.find(note.path_norm.as_bytes()).is_some();
    let path_match = path_hit
        .then(|| find_original_match(&note.path, needle))
        .flatten();

    let mut heading_hits = 0usize;
    let mut best_heading: Option<(String, usize)> = None;
    for (index, heading_norm) in note.headings_norm.iter().enumerate() {
        if finder.find(heading_norm.as_bytes()).is_some() {
            heading_hits += 1;
            if best_heading.is_none() {
                let heading = &note.headings[index];
                let occurrence = note.headings[..index]
                    .iter()
                    .filter(|previous| *previous == heading)
                    .count();
                best_heading = Some((heading.clone(), occurrence));
            }
        }
    }

    let description_hit = note
        .description_norm
        .as_deref()
        .is_some_and(|text| finder.find(text.as_bytes()).is_some());

    let mut body_occurrences = 0usize;
    let mut first_matching_line: Option<(usize, &str)> = None;
    // `body_norm` lines align 1:1 with `body` lines, so matches are counted on
    // the normalised text while the hit keeps the original line text.
    for (index, (line, line_norm)) in note.body_lines().zip(note.body_norm.lines()).enumerate() {
        let count = count_with_finder(line_norm, finder);
        if count > 0 && first_matching_line.is_none() {
            first_matching_line = Some((index, line));
        }
        body_occurrences += count;
    }

    let title_score = if title_hit {
        TITLE_WEIGHT
            + if note.title_norm == needle {
                TITLE_EXACT_BONUS
            } else if note.title_norm.starts_with(needle) {
                TITLE_PREFIX_BONUS
            } else {
                0
            }
    } else {
        0
    };
    let field_score = title_score
        + usize::from(path_hit) * PATH_WEIGHT
        + heading_hits.min(HEADING_CAP) * HEADING_WEIGHT
        + usize::from(description_hit) * DESCRIPTION_WEIGHT
        + body_occurrences.min(BODY_CAP) * BODY_WEIGHT;
    if field_score == 0 {
        return None;
    }
    // Prefer files closer to the vault root: each ancestor folder subtracts
    // one body occurrence's worth of score, and a matched entry never drops
    // to zero.
    let depth = note.path.bytes().filter(|&byte| byte == b'/').count();
    let score = field_score.saturating_sub(depth * DEPTH_PENALTY).max(1);

    // Tie-break 1 uses uncapped evidence: title/path/description count as one
    // each, headings as the number of matching headings, and body as every
    // non-overlapping occurrence across all lines.
    let occurrences = usize::from(title_hit)
        + usize::from(path_hit)
        + heading_hits
        + usize::from(description_hit)
        + body_occurrences;

    let best_hit = if title_hit {
        BestHit::Title
    } else if path_hit {
        BestHit::Path
    } else if let Some((text, occurrence)) = best_heading {
        BestHit::Heading { text, occurrence }
    } else if description_hit {
        BestHit::Description
    } else {
        let (index, line) = first_matching_line.expect("positive score has a body match");
        BestHit::Body {
            text: line.to_owned(),
            source_line: note.body_start_line + index + 1,
        }
    };

    let snippet = build_snippet(note, &best_hit, needle);

    Some(Candidate {
        note,
        score,
        occurrences,
        title_path_len: note.title.chars().count() + note.path.chars().count(),
        title_match,
        path_match,
        best_hit,
        snippet,
    })
}

fn build_snippet(note: &SnapshotNote, best_hit: &BestHit, needle: &str) -> Snippet {
    match best_hit {
        BestHit::Title | BestHit::Path => note
            .body_lines()
            .next()
            .map(|line| snippet_for_text(line, needle, false))
            .unwrap_or_default(),
        BestHit::Heading { text, .. } => snippet_for_text(text, needle, true),
        BestHit::Description => note
            .description
            .as_deref()
            .map(|text| snippet_for_text(text, needle, true))
            .unwrap_or_default(),
        BestHit::Body { text, .. } => snippet_for_text(text, needle, true),
    }
}

fn snippet_for_text(text: &str, needle: &str, show_match: bool) -> Snippet {
    let matched = if show_match {
        find_original_match(text, needle)
    } else {
        None
    };
    let (sanitized, matched) = sanitize_line(text, matched);
    Snippet {
        text: sanitized,
        matched,
    }
}

/// Compare modification times newest-first with missing times last.
fn compare_modified(a: Option<SystemTime>, b: Option<SystemTime>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (Some(a), Some(b)) => b.cmp(&a),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// NFC-normalise and lowercase a query or field value.
fn normalize(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        text.nfc().collect::<String>().to_lowercase()
    }
}

/// Convert an absolute-in-vault or relative path into its snapshot key.
fn relative_key(root: &Path, path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return Some(path.to_path_buf());
    }
    if let Ok(relative) = path.strip_prefix(root) {
        return Some(relative.to_path_buf());
    }
    let root = fs::canonicalize(root).ok()?;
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

/// Count non-overlapping occurrences of the finder's needle in `haystack`.
fn count_with_finder(haystack: &str, finder: &Finder<'_>) -> usize {
    let needle = finder.needle();
    if needle.is_empty() {
        return 0;
    }
    let mut count = 0;
    let mut start = 0;
    while start <= haystack.len() {
        let Some(offset) = finder.find(&haystack.as_bytes()[start..]) else {
            break;
        };
        count += 1;
        start += offset + needle.len();
    }
    count
}

/// Count non-overlapping occurrences of a `needle` string in `haystack`.
#[cfg(test)]
fn count_occurrences(haystack: &str, needle: &str) -> usize {
    count_with_finder(haystack, &Finder::new(needle))
}

/// Find the first match of an already-normalised `needle` in `text`, returning
/// a byte range in the original `text`.
///
/// The mapping is built per grapheme cluster so NFC/lowercase changes still
/// point back at the original characters for highlighting.
fn find_original_match(text: &str, needle: &str) -> Option<Range<usize>> {
    // Fast path for ASCII titles, paths, and snippets: lowercase normalization
    // preserves byte offsets and matches can be found without per-grapheme
    // normalization allocations.
    if !needle.is_empty() && text.is_ascii() {
        if !needle.is_ascii() {
            return None;
        }
        let haystack = text.as_bytes();
        let needle = needle.as_bytes();
        if needle.len() > haystack.len() {
            return None;
        }
        return haystack
            .windows(needle.len())
            .position(|window| window.eq_ignore_ascii_case(needle))
            .map(|start| start..start + needle.len());
    }

    let mut normalized = String::new();
    let mut chunks: Vec<(usize, usize, usize, usize)> = Vec::new();
    for (orig_start, grapheme) in text.grapheme_indices(true) {
        let orig_end = orig_start + grapheme.len();
        let normalized_grapheme: String = grapheme.nfc().collect::<String>().to_lowercase();
        let norm_start = normalized.len();
        normalized.push_str(&normalized_grapheme);
        let norm_end = normalized.len();
        if norm_end > norm_start {
            chunks.push((norm_start, norm_end, orig_start, orig_end));
        }
    }
    let position = normalized.find(needle)?;
    let end_position = position + needle.len();
    let start = chunks.iter().find(|chunk| chunk.1 > position)?;
    let end = chunks.iter().rev().find(|chunk| chunk.0 < end_position)?;
    Some(start.2..end.3)
}

/// Collapse whitespace to single spaces, remove control characters, and map an
/// optional match range from the original text into the sanitised string.
fn sanitize_line(text: &str, matched: Option<Range<usize>>) -> (String, Option<Range<usize>>) {
    struct Chunk {
        orig_start: usize,
        orig_end: usize,
        out_start: usize,
        out_end: usize,
    }

    let mut output = String::new();
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut last_space = false;
    for (index, character) in text.char_indices() {
        let orig_start = index;
        let orig_end = index + character.len_utf8();
        if character.is_whitespace() {
            if output.is_empty() || last_space {
                continue;
            }
            let out_start = output.len();
            output.push(' ');
            let out_end = output.len();
            chunks.push(Chunk {
                orig_start,
                orig_end,
                out_start,
                out_end,
            });
            last_space = true;
        } else if character.is_control() {
            continue;
        } else {
            let out_start = output.len();
            output.push(character);
            let out_end = output.len();
            chunks.push(Chunk {
                orig_start,
                orig_end,
                out_start,
                out_end,
            });
            last_space = false;
        }
    }
    if output.ends_with(' ') {
        output.pop();
    }

    let matched = matched.and_then(|range| {
        let start = chunks
            .iter()
            .find(|chunk| chunk.orig_end > range.start)?
            .out_start;
        let end = chunks
            .iter()
            .rev()
            .find(|chunk| chunk.orig_start < range.end)?
            .out_end
            .min(output.len());
        (end > start).then_some(start..end)
    });

    (output, matched)
}

/// Split the source after a valid front-matter block, returning the body and
/// the zero-based line index where the body begins.
fn body_after_front_matter(source: &str) -> (&str, usize) {
    let mut lines = source.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return (source, 0);
    };
    if strip_line_ending(first) != "---" {
        return (source, 0);
    }

    let mut line_number = 1usize;
    let mut cursor = first.len();
    for line in lines {
        line_number += 1;
        let end = cursor + line.len();
        let content = strip_line_ending(line);
        if content == "---" || content == "..." {
            return (&source[end..], line_number);
        }
        cursor = end;
    }
    (source, 0)
}

fn strip_line_ending(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

fn walk(
    dir: &Path,
    relative: &Path,
    visited: &mut HashSet<PathBuf>,
    tasks: &mut Vec<ScanTask>,
    code: &CodeExtensions,
    mut ignore: Option<&mut GitignoreChain>,
) {
    let Ok(canonical) = fs::canonicalize(dir) else {
        return;
    };
    if !visited.insert(canonical) {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<_> = read_dir.filter_map(Result::ok).collect();
    // Visit real directories before symlinked ones so the canonical path wins
    // the visited guard when both point at the same directory.
    items.sort_by_key(|item| {
        let is_symlink = item
            .file_type()
            .map(|file_type| file_type.is_symlink())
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
        let is_dir = metadata.is_dir();
        if ignore
            .as_deref()
            .is_some_and(|ignore| ignore.is_ignored(&path, is_dir))
        {
            continue;
        }
        if is_dir {
            if let Some(ignore) = ignore.as_deref_mut() {
                ignore.enter(&path);
                walk(&path, &child_relative, visited, tasks, code, Some(ignore));
                ignore.leave();
            } else {
                walk(&path, &child_relative, visited, tasks, code, None);
            }
        } else if metadata.is_file() && is_markdown(Path::new(&name)) {
            tasks.push(ScanTask::Note {
                path,
                relative: child_relative,
                modified: metadata.modified().ok(),
            });
        } else if metadata.is_file() && code.allows(&name) {
            tasks.push(ScanTask::Code {
                name,
                relative: child_relative,
                modified: metadata.modified().ok(),
            });
        }
    }
}

/// Read and parse discovered files, fanning out across threads for larger
/// vaults while preserving the walk's deterministic task order.
fn process_tasks(tasks: Vec<ScanTask>) -> Vec<SnapshotNote> {
    if tasks.len() < PARALLEL_SCAN_THRESHOLD {
        return tasks.into_iter().filter_map(process_task).collect();
    }
    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .min(tasks.len());
    if workers <= 1 {
        return tasks.into_iter().filter_map(process_task).collect();
    }
    let chunk_size = tasks.len().div_ceil(workers);
    let collected = std::thread::scope(|scope| {
        let handles: Vec<_> = tasks
            .chunks(chunk_size)
            .enumerate()
            .map(|(chunk_index, chunk)| {
                scope.spawn(move || {
                    let base = chunk_index * chunk_size;
                    chunk
                        .iter()
                        .enumerate()
                        .filter_map(|(offset, task)| {
                            process_task_ref(task).map(|note| (base + offset, note))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut collected = Vec::with_capacity(tasks.len());
        for handle in handles {
            if let Ok(part) = handle.join() {
                collected.extend(part);
            }
        }
        collected
    });
    let mut notes: Vec<Option<SnapshotNote>> = vec![None; tasks.len()];
    for (index, note) in collected {
        if let Some(slot) = notes.get_mut(index) {
            *slot = Some(note);
        }
    }
    notes.into_iter().flatten().collect()
}

fn process_task(task: ScanTask) -> Option<SnapshotNote> {
    process_task_ref(&task)
}

fn process_task_ref(task: &ScanTask) -> Option<SnapshotNote> {
    match task {
        ScanTask::Note {
            path,
            relative,
            modified,
        } => read_note(path, relative.clone(), *modified),
        ScanTask::Code {
            name,
            relative,
            modified,
        } => Some(code_entry(name, relative.clone(), *modified)),
    }
}

fn read_note(path: &Path, relative: PathBuf, modified: Option<SystemTime>) -> Option<SnapshotNote> {
    let source = fs::read_to_string(path).ok()?;
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let extracted = extract(&source, &stem, false);
    let description = note_meta::parse_description(&source);
    let (body, body_start_line) = body_after_front_matter(&source);
    let display_path = relative.to_string_lossy().replace('\\', "/");
    let headings: Vec<String> = extracted
        .headings
        .into_iter()
        .map(|heading| heading.text)
        .collect();
    let body = body.to_owned();
    Some(SnapshotNote {
        relative,
        is_code: false,
        path_norm: normalize(&display_path),
        path: display_path,
        title_norm: normalize(&extracted.title),
        title: extracted.title,
        headings_norm: headings.iter().map(|heading| normalize(heading)).collect(),
        headings,
        description_norm: description.as_deref().map(normalize),
        description,
        body_norm: normalize(&body),
        body,
        body_start_line,
        modified,
    })
}

/// A filename-only snapshot entry for a visible code file. The body is
/// deliberately not read: the filename (with extension) is the title, so
/// code files match at title weight and nothing else.
fn code_entry(
    name: &std::ffi::OsStr,
    relative: PathBuf,
    modified: Option<SystemTime>,
) -> SnapshotNote {
    let path = relative.to_string_lossy().replace('\\', "/");
    let title = name.to_string_lossy().into_owned();
    SnapshotNote {
        relative: relative.clone(),
        is_code: true,
        path_norm: normalize(&path),
        path,
        title_norm: normalize(&title),
        title,
        headings_norm: Vec::new(),
        headings: Vec::new(),
        description_norm: None,
        description: None,
        body_norm: String::new(),
        body: String::new(),
        body_start_line: 0,
        modified,
    }
}

impl SnapshotNote {
    /// Body lines view without storing one allocation per line.
    fn body_lines(&self) -> std::str::Lines<'_> {
        self.body.lines()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn time(seconds: u64) -> Option<SystemTime> {
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
    }

    fn note(
        path: &str,
        title: &str,
        headings: &[&str],
        description: Option<&str>,
        body: &[&str],
        modified: Option<SystemTime>,
    ) -> SnapshotNote {
        let headings: Vec<String> = headings
            .iter()
            .map(|heading| (*heading).to_owned())
            .collect();
        let body = body.join("\n");
        let description = description.map(str::to_owned);
        SnapshotNote {
            relative: PathBuf::from(path),
            is_code: false,
            path_norm: normalize(path),
            path: path.to_owned(),
            title_norm: normalize(title),
            title: title.to_owned(),
            headings_norm: headings.iter().map(|heading| normalize(heading)).collect(),
            headings,
            description_norm: description.as_deref().map(normalize),
            description,
            body_norm: normalize(&body),
            body,
            body_start_line: 0,
            modified,
        }
    }

    fn snap(notes: Vec<SnapshotNote>) -> Snapshot {
        Snapshot { notes }
    }

    fn titles(results: &[SearchResult]) -> Vec<&str> {
        results.iter().map(|result| result.title.as_str()).collect()
    }

    #[test]
    fn query_must_be_one_case_insensitive_nfc_normalised_substring() {
        let snapshot = snap(vec![
            note(
                "phrase.md",
                "Getting Started",
                &[],
                None,
                &["café and a café"],
                None,
            ),
            note("other.md", "Cafe", &[], None, &[], None),
        ]);

        let results = snapshot.search("  GETTING   started  ");
        assert!(results.is_empty(), "internal spacing must match exactly");

        let results = snapshot.search("getting started");
        assert_eq!(titles(&results), ["Getting Started"]);

        // NFD input matches an NFC title and vice versa.
        let decomposed = "cafe\u{301}";
        let results = snapshot.search(decomposed);
        assert_eq!(titles(&results), ["Getting Started"]);
        assert_eq!(results[0].score, 20, "two non-overlapping body hits");

        // Diacritic folding is not part of this MVP.
        assert!(
            snapshot
                .search("cafe")
                .iter()
                .all(|r| r.title != "Getting Started")
        );
        assert_eq!(titles(&snapshot.search("cafe")), ["Cafe"]);
    }

    #[test]
    fn original_match_ranges_handle_ascii_case_and_unicode() {
        assert_eq!(
            find_original_match("Archive/Notes.md", "notes"),
            Some(8..13)
        );
        assert_eq!(find_original_match("Program.RS", "program"), Some(0..7));
        assert_eq!(find_original_match("plain", "café"), None);
        assert_eq!(find_original_match("CAFÉ notes", "café"), Some(0..5));
    }

    #[test]
    fn occurrences_are_counted_non_overlapping() {
        assert_eq!(count_occurrences("aaaa", "aa"), 2);
        assert_eq!(count_occurrences("abcabc", "abc"), 2);
        assert_eq!(count_occurrences("abc", "abcd"), 0);
        assert_eq!(count_occurrences("anything", ""), 0);
    }

    #[test]
    fn weighted_tiers_caps_and_worked_consequences() {
        // A bare substring title hit (100) vs 10 body occurrences (capped at
        // 10 × 10 = 100): the scores tie and the 10 body occurrences win on
        // tie-break 1.
        let snapshot = snap(vec![
            note("title.md", "Old witchcraft", &[], None, &[], time(1)),
            note(
                "body.md",
                "Notes",
                &[],
                None,
                &[
                    "witchcraft witchcraft witchcraft witchcraft witchcraft witchcraft witchcraft witchcraft witchcraft witchcraft and one more",
                ],
                time(1),
            ),
        ]);
        let results = snapshot.search("witchcraft");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].title, "Notes");
        assert_eq!(results[0].score, 100);
        assert_eq!(results[1].title, "Old witchcraft");
        assert_eq!(results[1].score, 100);

        // A title hit plus anything else wins outright over a bare title.
        let snapshot = snap(vec![
            note("bare.md", "Witchcraft", &[], None, &[], time(1)),
            note(
                "both.md",
                "Witchcraft",
                &[],
                Some("witchcraft"),
                &[],
                time(1),
            ),
        ]);
        assert_eq!(
            titles(&snapshot.search("witchcraft")),
            ["Witchcraft", "Witchcraft"]
        );
        let results = snapshot.search("witchcraft");
        assert_eq!(results[0].path, "both.md");

        // Headings: 50 each, capped at 1 heading for the score so heading
        // matches stay below a bare title hit.
        let snapshot = snap(vec![note(
            "many.md",
            "Many",
            &[
                "alpha", "alpha", "alpha", "alpha", "alpha", "alpha", "alpha",
            ],
            None,
            &[],
            time(1),
        )]);
        let results = snapshot.search("alpha");
        assert_eq!(results[0].path, "many.md");
        assert_eq!(results[0].score, 50, "heading score caps at one heading");

        // One heading hit (50) beats up to four body occurrences (40), ties
        // five (50, body wins on uncapped occurrences), and loses to six (60).
        let snapshot = snap(vec![
            note("heading.md", "H", &["zebra"], None, &[], time(1)),
            note(
                "four.md",
                "Four",
                &[],
                None,
                &["zebra zebra zebra zebra"],
                time(1),
            ),
            note(
                "five.md",
                "Five",
                &[],
                None,
                &["zebra zebra zebra zebra zebra"],
                time(1),
            ),
            note(
                "six.md",
                "Six",
                &[],
                None,
                &["zebra zebra zebra zebra zebra zebra"],
                time(1),
            ),
        ]);
        let results = snapshot.search("zebra");
        assert_eq!(
            results
                .iter()
                .map(|r| (r.path.as_str(), r.score))
                .collect::<Vec<_>>(),
            [
                ("six.md", 60),
                ("five.md", 50),
                ("heading.md", 50),
                ("four.md", 40)
            ]
        );

        // Description (30) sits between three (30, body wins the occurrence
        // tie-break) and four (40) body hits.
        let snapshot = snap(vec![
            note("desc.md", "D", &[], Some("x"), &[], time(1)),
            note("three.md", "Three", &[], None, &["x x x"], time(1)),
            note("four.md", "Four", &[], None, &["x x x x"], time(1)),
        ]);
        let results = snapshot.search("x");
        assert_eq!(
            results
                .iter()
                .map(|r| (r.path.as_str(), r.score))
                .collect::<Vec<_>>(),
            [("four.md", 40), ("three.md", 30), ("desc.md", 30)]
        );
    }

    #[test]
    fn title_match_quality_and_heading_cap_keep_titles_above_headings() {
        let snapshot = snap(vec![
            note("exact.md", "Rust", &[], None, &[], time(1)),
            note("prefix.md", "Rust guide", &[], None, &[], time(1)),
            note("substring.md", "Learning Rust", &[], None, &[], time(1)),
            note(
                "heading.md",
                "Notes",
                &["rust", "rust", "rust", "rust", "rust"],
                None,
                &[],
                time(1),
            ),
        ]);

        let results = snapshot.search("rust");
        assert_eq!(
            results
                .iter()
                .map(|r| (r.path.as_str(), r.score))
                .collect::<Vec<_>>(),
            [
                ("exact.md", 150),
                ("prefix.md", 125),
                ("substring.md", 100),
                ("heading.md", 50),
            ]
        );
    }

    #[test]
    fn shallower_paths_outscore_deeper_files_for_equal_matches() {
        let snapshot = snap(vec![
            note("note.md", "Note", &[], None, &[], time(1)),
            note("child/note.md", "Note", &[], None, &[], time(1)),
            note("a/b/note.md", "Note", &[], None, &[], time(1)),
        ]);
        let results = snapshot.search("note");
        assert_eq!(
            results
                .iter()
                .map(|r| (r.path.as_str(), r.score))
                .collect::<Vec<_>>(),
            [
                ("note.md", 230),
                ("child/note.md", 220),
                ("a/b/note.md", 210),
            ]
        );

        // The depth penalty applies to all fields, not just path matches.
        let snapshot = snap(vec![
            note("root.md", "Root", &["zebra"], Some("zebra"), &[], time(1)),
            note(
                "child/root.md",
                "Root",
                &["zebra"],
                Some("zebra"),
                &[],
                time(1),
            ),
        ]);
        let results = snapshot.search("zebra");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].path, "root.md");
        assert_eq!(results[0].score, 80);
        assert_eq!(results[1].path, "child/root.md");
        assert_eq!(results[1].score, 70);

        // Code files get the same depth penalty even though their path is not
        // searched.
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        fs::create_dir_all(root.join("src")).expect("create src");
        fs::write(root.join("main.rs"), "fn root() {}\n").expect("write root code");
        fs::write(root.join("src/main.rs"), "fn nested() {}\n").expect("write nested code");
        let code = CodeExtensions::parse(["rs"]);
        let snapshot = Snapshot::scan_with(root, &code);
        let results = snapshot.search("main.rs");
        assert_eq!(
            results
                .iter()
                .map(|r| (r.path.as_str(), r.score))
                .collect::<Vec<_>>(),
            [("main.rs", 150), ("src/main.rs", 140)]
        );
    }

    #[test]
    fn every_tie_break_is_deterministic() {
        // 1. More uncapped occurrences beats a capped score tie: ten and
        // eleven body occurrences both score 100, but eleven has more evidence.
        let snapshot = snap(vec![
            note("few.md", "A", &[], None, &["z z z z z z z z z z"], time(1)),
            note(
                "many.md",
                "B",
                &[],
                None,
                &["z z z z z z z z z z z"],
                time(1),
            ),
        ]);
        let results = snapshot.search("z");
        assert_eq!(results[0].path, "many.md");
        assert_eq!(
            results[0].score, 100,
            "body score is capped at 10 occurrences"
        );
        assert_eq!(results[1].score, 100);

        // 2. Equal score and occurrences: shorter title + path wins.
        let snapshot = snap(vec![
            note("folder/long.md", "Longer name", &[], None, &["x"], time(1)),
            note("folder/a.md", "A", &[], None, &["x"], time(1)),
        ]);
        assert_eq!(titles(&snapshot.search("x")), ["A", "Longer name"]);

        // 3. Equal length: most recently modified wins; missing mtime last.
        let snapshot = snap(vec![
            note("a1.md", "T", &[], None, &["x"], time(1)),
            note("a2.md", "T", &[], None, &["x"], time(5)),
            note("a3.md", "T", &[], None, &["x"], None),
        ]);
        let results = snapshot.search("x");
        assert_eq!(
            results.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
            ["a2.md", "a1.md", "a3.md"]
        );

        // 4. Equal score, evidence, length, and mtime: path ascending.
        let snapshot = snap(vec![
            note("b.md", "T", &[], None, &["x"], time(1)),
            note("a.md", "T", &[], None, &["x"], time(1)),
        ]);
        assert_eq!(
            snapshot
                .search("x")
                .iter()
                .map(|r| r.path.as_str())
                .collect::<Vec<_>>(),
            ["a.md", "b.md"]
        );
    }

    #[test]
    fn best_hit_priority_heading_duplicates_and_snippets() {
        let snapshot = snap(vec![
            note(
                "witchcraft.md",
                "Witchcraft",
                &["Intro", "Rituals", "Rituals"],
                Some("A description"),
                &["first body line", "the old witchcraft trial"],
                time(1),
            ),
            note(
                "desc.md",
                "Other",
                &[],
                Some("witchcraft described"),
                &["witchcraft in body"],
                time(1),
            ),
            note(
                "body.md",
                "Body",
                &["witchcraft heading"],
                None,
                &["line one", "  the   WITCHCRAFT\tline  "],
                time(1),
            ),
        ]);

        let results = snapshot.search("witchcraft");
        let title_hit = results
            .iter()
            .find(|result| result.path == "witchcraft.md")
            .expect("title hit");
        assert_eq!(title_hit.best_hit, BestHit::Title);
        assert_eq!(title_hit.snippet.text, "first body line");
        assert_eq!(title_hit.snippet.matched, None);
        assert_eq!(
            title_hit.score,
            TITLE_WEIGHT + TITLE_EXACT_BONUS + PATH_WEIGHT + 10,
            "exact title and path and one body hit"
        );

        let desc_hit = results
            .iter()
            .find(|result| result.path == "desc.md")
            .expect("description hit");
        assert_eq!(desc_hit.best_hit, BestHit::Description);
        assert_eq!(desc_hit.snippet.text, "witchcraft described");
        assert_eq!(desc_hit.snippet.matched, Some(0..10));

        let body_hit = results
            .iter()
            .find(|result| result.path == "body.md")
            .expect("heading hit beats body");
        assert_eq!(
            body_hit.best_hit,
            BestHit::Heading {
                text: "witchcraft heading".to_owned(),
                occurrence: 0,
            }
        );
        assert_eq!(body_hit.snippet.text, "witchcraft heading");

        let snapshot = snap(vec![note(
            "body_only.md",
            "Body",
            &["Rituals", "Rituals"],
            None,
            &["line one", "  the   WITCHCRAFT\tline  "],
            time(1),
        )]);
        let results = snapshot.search("rituals");
        assert_eq!(
            results[0].best_hit,
            BestHit::Heading {
                text: "Rituals".to_owned(),
                occurrence: 0,
            }
        );

        let results = snapshot.search("witchcraft");
        assert_eq!(
            results[0].best_hit,
            BestHit::Body {
                text: "  the   WITCHCRAFT\tline  ".to_owned(),
                source_line: 2,
            }
        );
        assert_eq!(results[0].snippet.text, "the WITCHCRAFT line");
        let matched = results[0].snippet.matched.clone().expect("matched range");
        assert_eq!(&results[0].snippet.text[matched], "WITCHCRAFT");

        // Duplicate headings carry the duplicate occurrence index.
        let duplicate = snap(vec![note(
            "dup.md",
            "Dup",
            &["Details", "Other", "Details"],
            None,
            &["details"],
            time(1),
        )]);
        let results = duplicate.search("details");
        assert_eq!(
            results[0].best_hit,
            BestHit::Heading {
                text: "Details".to_owned(),
                occurrence: 0,
            }
        );
        let results = duplicate.search("other");
        assert!(matches!(results[0].best_hit, BestHit::Heading { .. }));
    }

    #[test]
    fn duplicate_heading_occurrence_is_relative_to_same_text() {
        let snapshot = snap(vec![note(
            "dup.md",
            "Dup",
            &["Details", "Details"],
            None,
            &["details"],
            time(1),
        )]);
        // Force the second duplicate as the only matching heading by matching
        // a phrase that appears in the heading after the first? Both text are
        // identical, so the earliest matching heading is always occurrence 0;
        // the landing occurrence is exercised through the app with a heading
        // index helper below.
        let results = snapshot.search("details");
        assert_eq!(
            results[0].best_hit,
            BestHit::Heading {
                text: "Details".to_owned(),
                occurrence: 0,
            }
        );

        let occurrence = heading_occurrence(&["Details", "Other", "Details"], 2);
        assert_eq!(occurrence, 1);
    }

    fn heading_occurrence(headings: &[&str], index: usize) -> usize {
        headings[..index]
            .iter()
            .filter(|previous| **previous == headings[index])
            .count()
    }

    #[test]
    fn snapshot_scan_skips_hidden_dangling_and_non_utf8_notes() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        let write = |path: &Path, contents: &str| {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create parent");
            }
            fs::write(path, contents).expect("write note");
        };
        write(&root.join("Root.md"), "# Root\n");
        write(&root.join("sub/Nested.MD"), "# Nested\n");
        write(&root.join("skip.txt"), "not markdown\n");
        write(&root.join(".hidden.md"), "# Hidden\n");
        write(&root.join(".git/Inside.md"), "# Inside\n");
        fs::write(root.join("bad.md"), [0xff, 0xfe, 0x00]).expect("write invalid utf8");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(root.join("missing.md"), root.join("dangling.md")).expect("dangling");
            symlink(root.join("sub"), root.join("link-to-sub")).expect("dir symlink");
            symlink(root, root.join("sub/loop")).expect("loop symlink");
        }

        let snapshot = Snapshot::scan(root);
        assert_eq!(snapshot.len(), 2);
        assert!(snapshot.search("").is_empty());

        let mut found = Vec::new();
        for query in ["root", "nested"] {
            for result in snapshot.search(query) {
                found.push(result.path);
            }
        }
        found.sort();
        assert_eq!(found, ["Root.md", "sub/Nested.MD"]);
    }

    #[test]
    fn front_matter_is_not_body_but_its_description_is_searchable() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        fs::write(
            root.join("note.md"),
            "---\ndescription: A hidden needle\nother: needle\n---\n# Title\n\nBody needle here\n",
        )
        .expect("write note");

        let snapshot = Snapshot::scan(root);
        let description = snapshot.search("hidden needle");
        assert_eq!(description.len(), 1);
        assert_eq!(description[0].best_hit, BestHit::Description);
        assert_eq!(description[0].snippet.text, "A hidden needle");

        let other_key = snapshot.search("other:");
        assert!(other_key.is_empty(), "only description is searched");

        let body = snapshot.search("body needle");
        assert_eq!(body.len(), 1);
        assert_eq!(
            body[0].best_hit,
            BestHit::Body {
                text: "Body needle here".to_owned(),
                source_line: 7,
            }
        );

        let title = snapshot.search("title");
        assert_eq!(title[0].best_hit, BestHit::Title);
        assert_eq!(title[0].snippet.text, "# Title");
    }

    #[test]
    fn title_falls_back_to_filename_stem() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        fs::write(root.join("Plain name.md"), "no heading here\n").expect("write note");

        let snapshot = Snapshot::scan(root);
        let results = snapshot.search("plain");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Plain name");
        assert_eq!(results[0].best_hit, BestHit::Title);
        assert_eq!(results[0].snippet.text, "no heading here");
    }

    #[test]
    fn code_files_are_excluded_by_default_and_match_filename_at_title_weight() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        fs::create_dir_all(root.join("projects")).expect("create dir");
        fs::write(root.join("projects/main.rs"), "fn hidden_needle() {}\n").expect("write code");
        fs::write(root.join("readme.md"), "# Projects\n\nbody\n").expect("write note");

        // The markdown-only default keeps code files out of the snapshot.
        let markdown_only = Snapshot::scan(root);
        assert_eq!(markdown_only.len(), 1);
        assert!(markdown_only.search("main").is_empty());

        let allowed = CodeExtensions::parse(["rs"]);
        let snapshot = Snapshot::scan_with(root, &allowed);
        assert_eq!(snapshot.len(), 2);

        // The filename with extension matches as an exact title, with no body
        // snippet.
        let results = snapshot.search("main.rs");
        assert_eq!(results.len(), 1);
        assert!(results[0].is_code);
        assert_eq!(results[0].title, "main.rs");
        assert_eq!(results[0].best_hit, BestHit::Title);
        assert_eq!(
            results[0].score,
            TITLE_WEIGHT + TITLE_EXACT_BONUS - DEPTH_PENALTY,
            "projects/main.rs is one folder deep"
        );
        assert_eq!(results[0].snippet.text, "");
        assert_eq!(results[0].snippet.matched, None);

        // Body text and parent folders are not searched for code files.
        assert!(snapshot.search("hidden_needle").is_empty());
        assert!(
            snapshot
                .search("projects")
                .iter()
                .all(|result| !result.is_code),
            "a code file must not match through its parent folder"
        );

        // The configured extension filter still applies.
        let filter = CodeExtensions::parse(["py"]);
        assert!(Snapshot::scan_with(root, &filter).search("main").is_empty());
    }

    #[test]
    fn code_scan_with_star_skips_hidden_and_dangling_and_reads_no_bodies() {
        let temp = tempfile::tempdir().expect("temp dir");
        let root = temp.path();
        fs::create_dir_all(root.join("src")).expect("create src");
        fs::write(root.join("src/lib.rs"), "needle body\n").expect("write code");
        fs::write(root.join("Makefile"), "needle body\n").expect("write code");
        fs::write(root.join(".hidden.rs"), "needle body\n").expect("write hidden");
        fs::write(root.join("note.md"), "# Note\n").expect("write note");
        fs::write(root.join("binary.dat"), [0xff, 0xfe, 0x00]).expect("write binary");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(root.join("missing.rs"), root.join("dangling.rs")).expect("dangling");
        }

        let all = CodeExtensions::parse(["*"]);
        let snapshot = Snapshot::scan_with(root, &all);

        // Bodies are never searched for code files, even binary ones.
        assert!(snapshot.search("needle").is_empty());

        let mut found = Vec::new();
        for query in ["lib.rs", "makefile", "binary", "hidden", "dangling"] {
            for result in snapshot.search(query) {
                assert!(result.is_code);
                found.push(result.path);
            }
        }
        found.sort();
        assert_eq!(found, ["Makefile", "binary.dat", "src/lib.rs"]);
    }
}
