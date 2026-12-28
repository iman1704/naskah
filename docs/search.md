# `search`

Source: `src/search.rs`

## Purpose

Provides the vault-wide search snapshot and ranking backend for the full-screen search view. The app eagerly builds a full snapshot in the background at startup, shares it through `Arc` across search opens for the whole session, and reconciles it incrementally with watcher and editor changes; a metadata-only snapshot from the link index remains fallback while the first build is still pending. Each query keystroke scores the in-memory snapshot synchronously and returns ranked results with a best-hit field, landing details, and a sanitised snippet. Larger scans read and parse files in parallel across standard worker threads while preserving walk order. When code visibility is configured (`browser::CodeExtensions`, including its denylist), the full snapshot also carries visible non-markdown files allowed after exclusions by filename only — their bodies are never read. Nothing is written to disk and no persistent index is created.

## What it handles

- Recursive vault scan (`Snapshot::scan` / `Snapshot::scan_with` / `Snapshot::scan_filtered`): reads every `*.md` file case-insensitively under the root using the same visibility rules as the link index. Hidden names starting with `.` are skipped, directory symlinks are followed with a canonical-path visited-set loop guard, dangling symlinks are skipped, and unreadable or non-UTF-8 notes are skipped silently. `scan(root)` stays markdown-only; `scan_with(root, code)` also records the visible non-markdown files allowed by `CodeExtensions` after its exclusions by filename only, without reading their contents (binary or non-UTF-8 files are still listed by name). `scan_filtered(root, code, respect_gitignore)` additionally skips entries matched by `.gitignore` files under the root (nested files and negations supported) via `GitignoreChain`, including ignored directories and their subtrees. Denylisted extensions lose to explicit allows and `"*"`; markdown notes remain searchable regardless of exclusions. After the walk collects tasks, eight or more files are read, parsed, and normalised on standard-library worker threads (`available_parallelism`, capped at the task count) and merged back in walk order, so results are deterministic. Pure-ASCII fields are normalised with a single ASCII lowercase allocation; Unicode fields use NFC plus lowercase.
- Incremental refresh (`Snapshot::refresh_path` / `Snapshot::refresh_paths` and `refresh_*_filtered`): reconciles reported vault paths without rescanning the tree. Existing markdown files are re-read and replaced by relative path; allowed code files rebuild their filename-only record; non-indexed files and removed paths drop matching entries, with a removed directory pruning its whole subtree. With `respect_gitignore = true`, a reported file that is now matched by `.gitignore` is removed instead of re-added. An existing directory returns `RefreshOutcome::NeedsRescan` because files may have been added or removed beneath it, asking the caller to schedule a full background scan while the old snapshot remains usable.
- Metadata-only snapshot (`Snapshot::from_index`): copies vault-relative paths, titles, headings, front-matter descriptions, and modification times from a loaded `links::NoteIndex` with zero disk I/O, leaving bodies empty. It contains notes only; code filenames join when the background full scan replaces it. `Snapshot::empty()` is the empty snapshot used while the index is still loading.
- One read per note into a snapshot record: vault-relative path with `/` separators and filename stem; title and headings in document order from `links::extract`; front-matter `description` parsed with `note_meta::parse_description` (front matter only, avoiding a body word count); body stored as a single owned source string after a valid front-matter block is removed; modification time; and the source line offset of the body. Alongside the original fields, each record stores NFC-normalised, lowercased copies of path, title, headings, description, and the whole body (`body_norm`, whose lines align 1:1 with the body lines), derived once via `normalize()`.
- One filename-only record per code file allowed after exclusions: vault-relative path, the filename including its extension as the title, modification time, and `is_code = true`; headings, description, and body are empty. A code file's body is never opened, so binary or non-UTF-8 code files are still listable.
- Query matching: the query is trimmed and normalised once with Unicode NFC followed by lowercasing, then matched against the precomputed normalised fields via a single `memchr::memmem::Finder`; body occurrences are counted over `body_norm` lines and keep the original line text for the hit. The whole trimmed query, including internal spaces, must appear as one substring of a field. Matching is literal for path separators, percent-encoding, and markdown syntax; there is no fuzzy matching, tokenising, regex, or diacritic folding. Occurrences are counted non-overlapping. Code files match their filename only — not parent folders, headings, descriptions, or body text.
- Weighted scoring: title `100` plus a match-quality bonus of `50` for an exact title or `25` for a title prefix, vault-relative path `80` boolean, headings `50` per heading containing the query capped at 1 heading for the score (so heading matches stay below a bare title hit), front-matter description `30` boolean, and body `10` per occurrence across all body lines capped at 10 occurrences. Code files score only their title (base plus exact/prefix bonus) and never match through path or body. Every match (notes and code files) then loses `10` points per ancestor folder in its vault-relative path, floored at `1`, so files closer to the vault root outrank otherwise-equal files in child folders. An entry matches only when its field score before the depth penalty is greater than zero.
- Deterministic ranking: descending score, then descending uncapped total occurrences (title/path/description count as one each; headings count matching headings; body counts every non-overlapping occurrence), then shorter `title + path` character length, then most recently modified first (missing mtime last), then vault-relative path ascending.
- Best hit: highest-weight matched field (title, path, heading, description, body). Within headings the earliest matching heading in document order wins; within body the earliest matching line and first match wins. Duplicate headings record their occurrence index among identical heading texts for reader landing. Code files can only produce `BestHit::Title`.
- Snippets: whitespace collapsed to single spaces and control characters removed, with the original matched range mapped back through NFC/lowercasing for accent highlighting. Title/path hits use the first body line as unhighlighted context (none when the body is empty); heading hits use the heading text; description hits use the description; body hits use the matching line. Code files have no body, so their snippet is empty. Results also carry matched byte ranges for the title and path when those fields matched, so the UI can highlight them alongside the snippet match. Mapping a normalized match back to the original text uses a zero-allocation ASCII fast path (case-insensitive byte scan, safe because ASCII normalization preserves offsets) and falls back to per-grapheme NFC/lowercase mapping only for non-ASCII text.
- Snapshot lifetime: a metadata-only snapshot has empty bodies (and no code entries), so body queries and code filenames return nothing until the full scan replaces it. The full snapshot is retained by the app for the whole session; opening search shares it without cloning vault data, and closing search keeps it. Watcher/editor changes reconcile it incrementally when search is closed, or are queued while search is open and applied when the view closes (or folded into a landing full scan).

## What it does not handle

- Terminal rendering, query cursor editing, key routing, loading states, or result scrolling. Those live in `src/app/search.rs` and `src/ui/search.rs`.
- Background scheduling, stale-request rejection, or app-level snapshot retention/refresh policy; the app eagerly emits `Effect::BuildSearch { root, code, respect_gitignore, request_id }` at startup, the event loop runs `Snapshot::scan_filtered(&root, &code, respect_gitignore)` on a dedicated `naskah-search` thread, then delivers `Msg::SearchLoaded`. `Snapshot::from_index` and `Snapshot::empty` let search open before the first scan lands. The app decides when to call `refresh_paths_filtered` and when to rebuild after `RefreshOutcome::NeedsRescan`.
- Searching note tags or other front-matter keys, link targets, code file bodies or parent paths, current-folder-only filters, fuzzy/token search, regexes, or query syntax.
- Live updates to an already-open search view; changes seen while search is open are applied when it closes and appear on the next open. Search still does not share the link index scan or parse in one pass.
- Debouncing or persisting an index.

## Dependencies

- `std::fs`, `std::path`, `std::collections::HashSet`, `std::time::SystemTime` — recursive read-only vault walk, visited loop guard, and modification times.
- `std::thread` — scoped standard-library worker threads for parallel file reading and parsing during larger scans, with no extra dependency.
- `memchr` — `memmem::Finder` reused across all notes for one query to test field hits and count non-overlapping body occurrences.
- `unicode-normalization` — NFC normalisation of queries and fields.
- `unicode-segmentation` — grapheme-aware mapping of normalised matches back to original snippet text.
- `crate::browser` — `CodeExtensions` for the non-markdown code allowlist and its precedence-taking denylist.
- `crate::links` — title and heading extraction from the same source read, and the `NoteIndex` metadata source for metadata-only snapshots.
- `crate::note_meta` — front-matter description parsing.

## Public API

```rust
pub struct Snapshot { /* private notes */ }

pub enum RefreshOutcome {
    Updated,
    Unchanged,
    NeedsRescan,
}

impl Snapshot {
    pub fn scan(root: &Path) -> Self;
    pub fn scan_with(root: &Path, code: &CodeExtensions) -> Self;
    pub fn scan_filtered(
        root: &Path,
        code: &CodeExtensions,
        respect_gitignore: bool,
    ) -> Self;
    pub fn from_index(index: &NoteIndex) -> Self;
    pub fn empty() -> Self;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn search(&self, query: &str) -> Vec<SearchResult>;
    pub fn refresh_path(
        &mut self,
        root: &Path,
        path: &Path,
        code: &CodeExtensions,
    ) -> RefreshOutcome;
    pub fn refresh_path_filtered(
        &mut self,
        root: &Path,
        path: &Path,
        code: &CodeExtensions,
        respect_gitignore: bool,
    ) -> RefreshOutcome;
    pub fn refresh_paths(
        &mut self,
        root: &Path,
        paths: &[PathBuf],
        code: &CodeExtensions,
    ) -> RefreshOutcome;
    pub fn refresh_paths_filtered(
        &mut self,
        root: &Path,
        paths: &[PathBuf],
        code: &CodeExtensions,
        respect_gitignore: bool,
    ) -> RefreshOutcome;
}

pub struct SearchResult {
    pub relative: PathBuf,
    pub path: String,
    pub title: String,
    pub title_match: Option<Range<usize>>,
    pub path_match: Option<Range<usize>>,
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

- `Snapshot::scan` reads the full vault once (markdown bodies included, code files excluded); `Snapshot::scan_with` also records the non-markdown files allowed by `code` after exclusions by filename only, without reading their bodies; `Snapshot::scan_filtered` additionally hides `.gitignore`-matched entries when enabled. `Snapshot::from_index` clones metadata from the link index with empty bodies and no disk I/O (notes only); `Snapshot::empty` creates an empty snapshot. `Snapshot::search` trims and normalises the query, returning no results for empty or whitespace-only queries and ranked hits for a positive score. `refresh_path`/`refresh_paths` apply file-level vault changes in place; the `_filtered` variants also drop newly ignored files and the unfiltered versions keep the default `respect_gitignore = false`. A `NeedsRescan` result means the caller should rebuild in the background while continuing to use the old snapshot.
- `SearchResult::relative` is joined to the vault root to open the result; `path` is the slash-separated vault-relative path used for matching, display, and deterministic tie-breaks. `title_match` and `path_match` are byte ranges of the query match in `title` and `path` when those fields matched. `is_code` distinguishes code filename results from notes; code results only ever have `BestHit::Title` and an empty snippet. `score` is the weighted ranking score.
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
