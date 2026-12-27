# `search`

Source: `src/search.rs`

## Purpose

Provides the vault-wide search snapshot and ranking backend for the full-screen search view. Opening search reads every visible markdown note once into a process-local snapshot; each query keystroke scores that in-memory snapshot synchronously and returns ranked results with a best-hit field, landing details, and a sanitised snippet. Nothing is written to disk and no persistent index or background worker is created.

## What it handles

- Recursive vault scan (`Snapshot::scan`): reads every `*.md` file case-insensitively under the root using the same visibility rules as the link index. Hidden names starting with `.` are skipped, directory symlinks are followed with a canonical-path visited-set loop guard, dangling symlinks are skipped, and unreadable or non-UTF-8 files are skipped silently.
- One read per note into a snapshot record: vault-relative path with `/` separators and filename stem; title and headings in document order from `links::extract`; front-matter `description` from `note_meta::parse`; body source lines after a valid front-matter block is removed; modification time; and the source line offset of the body.
- Query matching: the query is trimmed and both query and fields are normalised with Unicode NFC followed by lowercasing. The whole trimmed query, including internal spaces, must appear as one substring of a field. Matching is literal for path separators, percent-encoding, and markdown syntax; there is no fuzzy matching, tokenising, regex, or diacritic folding. Occurrences are counted non-overlapping.
- Weighted scoring: title `100` boolean, vault-relative path `80` boolean, headings `50` per heading containing the query capped at 5 headings, front-matter description `30` boolean, and body `10` per occurrence across all body lines capped at 10 occurrences. A note matches only when its score is greater than zero.
- Deterministic ranking: descending score, then descending uncapped total occurrences (title/path/description count as one each; headings count matching headings; body counts every non-overlapping occurrence), then shorter `title + path` character length, then most recently modified first (missing mtime last), then vault-relative path ascending.
- Best hit: highest-weight matched field (title, path, heading, description, body). Within headings the earliest matching heading in document order wins; within body the earliest matching line and first match wins. Duplicate headings record their occurrence index among identical heading texts for reader landing.
- Snippets: whitespace collapsed to single spaces and control characters removed, with the original matched range mapped back through NFC/lowercasing for accent highlighting. Title/path hits use the first body line as unhighlighted context (none when the body is empty); heading hits use the heading text; description hits use the description; body hits use the matching line.
- Snapshot lifetime: data is dropped when the search view closes, so edits made elsewhere while search is open do not appear until search is reopened.

## What it does not handle

- Terminal rendering, query cursor editing, key routing, or result scrolling. Those live in `src/app/search.rs` and `src/ui/search.rs`.
- Searching note tags or other front-matter keys, link targets, non-markdown files, current-folder-only filters, fuzzy/token search, regexes, or query syntax.
- Live updates while a snapshot is open; the watcher and link index are not connected to search.
- Debouncing, background scanning, or persisting an index.

## Dependencies

- `std::fs`, `std::path`, `std::collections::HashSet`, `std::time::SystemTime` — recursive read-only vault walk, visited loop guard, and modification times.
- `unicode-normalization` — NFC normalisation of queries and fields.
- `unicode-segmentation` — grapheme-aware mapping of normalised matches back to original snippet text.
- `crate::links::extract` — title and heading extraction from the same source read.
- `crate::note_meta` — front-matter description parsing.

## Public API

```rust
pub struct Snapshot { /* private notes */ }

impl Snapshot {
    pub fn scan(root: &Path) -> Self;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn search(&self, query: &str) -> Vec<SearchResult>;
}

pub struct SearchResult {
    pub relative: PathBuf,
    pub path: String,
    pub title: String,
    pub snippet: Snippet,
    pub best_hit: BestHit,
    pub score: usize,
}

pub struct Snippet {
    pub text: String,
    pub matched: Option<Range<usize>>,
}

pub enum BestHit {
    Title,
    Path,
    Heading { text: String, occurrence: usize },
    Description,
    Body { text: String, source_line: usize },
}
```

- `Snapshot::scan` captures the vault once; `Snapshot::search` trims and normalises the query, returning no results for empty or whitespace-only queries and ranked hits for a positive score.
- `SearchResult::relative` is joined to the vault root to open the note; `path` is the slash-separated vault-relative path used for matching, display, and deterministic tie-breaks. `score` is the weighted ranking score.
- `BestHit::Heading` carries the extracted heading text and the occurrence index among earlier headings with the same text, matching `Reader::scroll_to_heading`. `BestHit::Body` carries the matching source line text and its one-based source line number; landing scrolls to the first rendered line containing the trimmed text.
- `Snippet::matched` is a byte range in the sanitised `text` when the snippet shows the matching field; context-only snippets leave it `None`.

## Example

```rust
use naskah::search::Snapshot;

let snapshot = Snapshot::scan(std::path::Path::new("/notes"));
for result in snapshot.search("getting started") {
    println!("{} {} ({})", result.path, result.title, result.score);
}
```
