# `search`

Source: `src/search.rs`

## Purpose

Provides the vault-wide search snapshot and ranking backend for the full-screen search view. Search opens in two phases: a metadata-only snapshot can be built immediately from the link index, while a full snapshot read from disk is built in the background; each query keystroke scores whichever in-memory snapshot is loaded synchronously and returns ranked results with a best-hit field, landing details, and a sanitised snippet. When code visibility is configured (`browser::CodeExtensions`, including its denylist), the full snapshot also carries visible non-markdown files allowed after exclusions by filename only — their bodies are never read. Nothing is written to disk and no persistent index is created.

## What it handles

- Recursive vault scan (`Snapshot::scan` / `Snapshot::scan_with`): reads every `*.md` file case-insensitively under the root using the same visibility rules as the link index. Hidden names starting with `.` are skipped, directory symlinks are followed with a canonical-path visited-set loop guard, dangling symlinks are skipped, and unreadable or non-UTF-8 notes are skipped silently. `scan(root)` stays markdown-only; `scan_with(root, code)` also records the visible non-markdown files allowed by `CodeExtensions` after its exclusions by filename only, without reading their contents (binary or non-UTF-8 files are still listed by name). Denylisted extensions lose to explicit allows and `"*"`; markdown notes remain searchable regardless of exclusions.
- Metadata-only snapshot (`Snapshot::from_index`): copies vault-relative paths, titles, headings, front-matter descriptions, and modification times from a loaded `links::NoteIndex` with zero disk I/O, leaving bodies empty. It contains notes only; code filenames join when the background full scan replaces it. `Snapshot::empty()` is the empty snapshot used while the index is still loading.
- One read per note into a snapshot record: vault-relative path with `/` separators and filename stem; title and headings in document order from `links::extract`; front-matter `description` parsed with `note_meta::parse_description` (front matter only, avoiding a body word count); body stored as a single owned source string after a valid front-matter block is removed; modification time; and the source line offset of the body. Alongside the original fields, each record stores NFC-normalised, lowercased copies of path, title, headings, description, and the whole body (`body_norm`, whose lines align 1:1 with the body lines), derived once via `normalize()`.
- One filename-only record per code file allowed after exclusions: vault-relative path, the filename including its extension as the title, modification time, and `is_code = true`; headings, description, and body are empty. A code file's body is never opened, so binary or non-UTF-8 code files are still listable.
- Query matching: the query is trimmed and normalised once with Unicode NFC followed by lowercasing, then matched against the precomputed normalised fields via a single `memchr::memmem::Finder`; body occurrences are counted over `body_norm` lines and keep the original line text for the hit. The whole trimmed query, including internal spaces, must appear as one substring of a field. Matching is literal for path separators, percent-encoding, and markdown syntax; there is no fuzzy matching, tokenising, regex, or diacritic folding. Occurrences are counted non-overlapping. Code files match their filename only — not parent folders, headings, descriptions, or body text.
- Weighted scoring: title `100` boolean, vault-relative path `80` boolean, headings `50` per heading containing the query capped at 5 headings, front-matter description `30` boolean, and body `10` per occurrence across all body lines capped at 10 occurrences. Code files score only their title (100) and never match through path or body. An entry matches only when its score is greater than zero.
- Deterministic ranking: descending score, then descending uncapped total occurrences (title/path/description count as one each; headings count matching headings; body counts every non-overlapping occurrence), then shorter `title + path` character length, then most recently modified first (missing mtime last), then vault-relative path ascending.
- Best hit: highest-weight matched field (title, path, heading, description, body). Within headings the earliest matching heading in document order wins; within body the earliest matching line and first match wins. Duplicate headings record their occurrence index among identical heading texts for reader landing. Code files can only produce `BestHit::Title`.
- Snippets: whitespace collapsed to single spaces and control characters removed, with the original matched range mapped back through NFC/lowercasing for accent highlighting. Title/path hits use the first body line as unhighlighted context (none when the body is empty); heading hits use the heading text; description hits use the description; body hits use the matching line. Code files have no body, so their snippet is empty.
- Snapshot lifetime: a metadata-only snapshot has empty bodies (and no code entries), so body queries and code filenames return nothing until the full scan replaces it. Data is dropped when the search view closes, so edits made elsewhere while search is open do not appear until search is reopened.

## What it does not handle

- Terminal rendering, query cursor editing, key routing, loading states, or result scrolling. Those live in `src/app/search.rs` and `src/ui/search.rs`.
- Threading, stale-request rejection, or snapshot lifecycle; the app emits `Effect::BuildSearch { root, code, request_id }` and the event loop runs `Snapshot::scan_with(&root, &code)` on a dedicated `naskah-search` thread, then delivers `Msg::SearchLoaded`. `Snapshot::from_index` and `Snapshot::empty` let search open before any disk scan starts.
- Searching note tags or other front-matter keys, link targets, code file bodies or parent paths, current-folder-only filters, fuzzy/token search, regexes, or query syntax.
- Live updates while a snapshot is open; the watcher and link index are not connected to search.
- Debouncing or persisting an index.

## Dependencies

- `std::fs`, `std::path`, `std::collections::HashSet`, `std::time::SystemTime` — recursive read-only vault walk, visited loop guard, and modification times.
- `memchr` — `memmem::Finder` reused across all notes for one query to test field hits and count non-overlapping body occurrences.
- `unicode-normalization` — NFC normalisation of queries and fields.
- `unicode-segmentation` — grapheme-aware mapping of normalised matches back to original snippet text.
- `crate::browser` — `CodeExtensions` for the non-markdown code allowlist and its precedence-taking denylist.
- `crate::links` — title and heading extraction from the same source read, and the `NoteIndex` metadata source for metadata-only snapshots.
- `crate::note_meta` — front-matter description parsing.

## Public API

```rust
pub struct Snapshot { /* private notes */ }

impl Snapshot {
    pub fn scan(root: &Path) -> Self;
    pub fn scan_with(root: &Path, code: &CodeExtensions) -> Self;
    pub fn from_index(index: &NoteIndex) -> Self;
    pub fn empty() -> Self;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn search(&self, query: &str) -> Vec<SearchResult>;
}

pub struct SearchResult {
    pub relative: PathBuf,
    pub path: String,
    pub title: String,
    pub is_code: bool,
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

- `Snapshot::scan` reads the full vault once (markdown bodies included, code files excluded); `Snapshot::scan_with` also records the non-markdown files allowed by `code` after exclusions by filename only, without reading their bodies; `Snapshot::from_index` clones metadata from the link index with empty bodies and no disk I/O (notes only); `Snapshot::empty` creates an empty snapshot. `Snapshot::search` trims and normalises the query, returning no results for empty or whitespace-only queries and ranked hits for a positive score.
- `SearchResult::relative` is joined to the vault root to open the result; `path` is the slash-separated vault-relative path used for matching, display, and deterministic tie-breaks. `is_code` distinguishes code filename results from notes; code results only ever have `BestHit::Title` and an empty snippet. `score` is the weighted ranking score.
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
