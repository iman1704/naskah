# `links`

Source: `src/links/mod.rs` (`extract.rs`, `index.rs`, `resolve.rs`)

## Purpose

Provides the Tier 0 link backend: extract headings and followable links from markdown, build a synchronous in-memory index of the vault, resolve a link to a target note/heading/action, and prepare the numbered labels and footer text the reader renders. The reader uses link ordinals and this query surface for numbering and follow behaviour.

## What it handles

- **Extraction** (`extract`) is a pure function of note text, the filename stem, and the `wikilinks` switch. It returns headings with plain text, level, byte range, and a GitHub-style slug (duplicates get `-1`, `-2`, …; an empty slug falls back to `heading-N`), the title (first H1 else filename stem), and links in document order.
- Extracted link kinds are `Inline`, `SameNoteAnchor`, `Autolink`, `BareUrl`, and `WikiLink`. Deferred syntax is not extracted: reference links, embeds, email/mailto, custom schemes, non-markdown file links, and images stay plain markdown for now.
- `RawLink` keeps the syntax kind, target (without `#anchor`), anchor, display text, and source byte range. Percent encoding is kept in the target and decoded only for matching and previews. Code blocks, code spans, images, and frontmatter never contribute headings or links.
- Each indexed note also stores the normalized one-line front-matter `description` (via `note_meta::parse_description`) for reuse by search without recounting body words; missing or malformed front matter yields `None`.
- `NoteIndex::scan(root, wikilinks)` recursively indexes; `NoteIndex::empty(root, wikilinks)` builds the placeholder the app starts with so the first frame never waits for a full vault walk — the scan runs on a background worker and lands via `Msg::IndexLoaded`, and link actions report "index still loading" until then (opening a note extracts just that note on demand). `*.md` (case-insensitive), skipping hidden names, `.git/`, and dangling symlinks. Directory symlinks are followed with a visited-path guard. Unreadable or non-UTF-8 notes become `Diagnostic`s and are skipped.
- **Incremental refresh** (`rescan`, `refresh_path`, `refresh_paths`, `reindex_file`): `rescan` walks the vault again using the indexed size + modification time as a fast path, so only changed or new files are re-extracted and removed entries are dropped. `refresh_path` re-extracts one changed markdown file; non-markdown files are ignored, and a directory, removed markdown path, or removed path that held indexed notes triggers a fast-path rescan. `refresh_paths` applies a coalesced watcher batch with at most one rescan for the whole batch. `reindex_file` forces a read even when metadata looks unchanged (editor exit). Resolution is derived from the current entries on every query, so replacing or removing one note is enough to re-resolve every outlink that names it; untouched notes are never reparsed.
- **Resolution** (`NoteIndex::resolve`) classifies external links and same-note anchors, normalises targets (percent-decode, angle brackets, trailing `.md`, NFC, lowercase, slash unification, `./` and `../` collapsing), then looks up in order: relative to the source directory, vault-root-relative, filename stem anywhere, title anywhere, and path suffix for qualified targets. Multiple matches are always `Ambiguous`; there are no tie-breakers.
- Anchors are slugified with the heading rule and compared against the target note's heading slugs, including duplicate suffixes. Missing anchors produce `AnchorMissing`.
- **Query surface** (`outlinks`, `resolve`, `follow`) accepts vault-relative paths or absolute paths inside the root. `resolve` returns the state plus a decoded preview string (`Note title › Heading`, full target, or URL). `follow` returns the reader action: open note (with anchor slug), scroll to a same-note heading, open external URL, ask to create, choose from ambiguous candidates, or open at top and report a missing heading.
- Wikilinks can be switched off; then `[[...]]` stays plain text and inline links still index.
- **Render labels** (`render_links`): each link gets its visible display label (resolved alias/title/heading), footer target, and marker (`↗` external, `↴` same-note anchor). `rewrite_links` substitutes those labels into a render-only copy of the markdown without touching the file; `rewrite_links_plain` is the same without link syntax for the image-overlay widget path, so mdcat cannot add its own numbers. Tier 0 ranges are held in a hash set, so the single rewrite parse skips them in constant time and stays linear in the number of links.
- **Unresolved creation** (`create_path`, `create_from_unresolved`): derives a vault-relative `.md` path using the author's case. Standard links and path-qualified wikilinks are source-relative; bare wikilinks go to the vault root. Missing folders are created and the final note uses the same validation and collision suffixes as `src/files`. `LinkCreateError` reports missing/resolved links, targets without a filename, vault escapes, and file errors.

## What it does not handle

- No reader UI state: number entry, history, chooser, create confirmation, and opener execution belong to `src/app` and `src/ui`.
- No watcher thread or debounce. `src/watch.rs` owns that and delivers coalesced paths as `Msg::VaultChanged`; the index only exposes the incremental update methods above.
- No link insertion or rename rewriting.
- No backlinks, embeds/transclusion, frontmatter links, tags, footnotes, fragments/peek, or tie-break preferences.
- No filesystem I/O in `extract`; `scan` reads the vault and `create_from_unresolved` writes the new note and its missing folders.

## Dependencies

- `pulldown-cmark` — markdown events, headings, inline links, autolinks, wikilinks.
- `pulldown-cmark-mdcat` — shared `markdown_options` and `strip_frontmatter`.
- `unicode-normalization` — NFC normalisation for slugs, targets, and lookup keys.
- `crate::files` — note-name validation, `.md` handling, collision suffixes, and note creation.
- `std::fs`, `std::path`, `std::time` — vault walk, paths, modification metadata, and folder creation.

## Public API

```rust
pub fn extract(source: &str, filename_stem: &str, wikilinks: bool) -> Extracted;
pub fn slugify(text: &str) -> String;
pub fn anchor_slug(anchor: &str) -> String;

pub struct Heading { pub text: String, pub level: u8, pub slug: String, pub range: Range<usize> }
pub enum LinkKind { Inline, SameNoteAnchor, Autolink, BareUrl, WikiLink }
pub struct RawLink {
    pub kind: LinkKind, pub target: String, pub anchor: Option<String>,
    pub display: String, pub range: Range<usize>,
}
pub struct Extracted { pub title: String, pub headings: Vec<Heading>, pub links: Vec<RawLink> }

pub struct NoteIndex { /* private */ }
impl NoteIndex {
    pub fn scan(root: &Path, wikilinks: bool) -> NoteIndex;
    pub fn rescan(&mut self);
    pub fn reindex_file(&mut self, path: &Path);
    pub fn refresh_path(&mut self, path: &Path);
    pub fn refresh_paths(&mut self, paths: &[PathBuf]);
    pub fn root(&self) -> &Path;
    pub fn wikilinks(&self) -> bool;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn diagnostics(&self) -> &[Diagnostic];
    pub fn notes(&self) -> impl Iterator<Item = (&Path, &IndexedNote)>;
    pub fn note(&self, path: &Path) -> Option<&IndexedNote>;
    pub fn outlinks(&self, path: &Path) -> Option<&[RawLink]>;
    pub fn resolve(&self, note: &Path, ordinal: usize) -> Option<Resolution>;
    pub fn follow(&self, note: &Path, ordinal: usize) -> Option<FollowAction>;
    pub fn create_path(&self, note: &Path, ordinal: usize) -> Result<PathBuf, LinkCreateError>;
    pub fn create_from_unresolved(&self, note: &Path, ordinal: usize) -> Result<PathBuf, LinkCreateError>;
}

pub fn render_links(source: &str, filename_stem: &str, wikilinks: bool) -> Vec<RenderLink>;
pub fn rewrite_links(source: &str, links: &[RenderLink], wikilinks: bool) -> String;
pub fn rewrite_links_plain(source: &str, links: &[RenderLink], wikilinks: bool) -> String;
pub fn escape_markdown_text(text: &str) -> String;

pub struct RenderLink {
    pub range: Range<usize>, pub kind: LinkKind,
    pub display: String, pub footer: String, pub marker: Option<LinkMarker>,
}
pub enum LinkMarker { External, SameNoteAnchor }
pub enum LinkCreateError { Missing(usize), NotUnresolved(usize), NoFilename, OutsideVault, Files(files::Error) }

pub struct IndexedNote { pub title: String, pub description: Option<String>, pub headings: Vec<Heading>, pub links: Vec<RawLink>, pub modified: Option<SystemTime>, pub size: u64 }
pub struct Diagnostic { pub path: PathBuf, pub message: String }

pub enum ResolveState { Resolved(PathBuf), Unresolved, Ambiguous(Vec<PathBuf>), AnchorMissing(PathBuf), External }
pub struct Resolution { pub state: ResolveState, pub target: String }
pub enum FollowAction {
    Open { note: PathBuf, anchor: Option<String> },
    Scroll { slug: String },
    External { url: String },
    Create,
    Choose { candidates: Vec<PathBuf> },
    MissingHeading { note: PathBuf, anchor: String },
}
```

- Link ordinals are zero-based positions in `IndexedNote::links`; the user-facing number is the ordinal plus one.
- `Resolution.target` is the decoded preview text without a state suffix (`unresolved`, `ambiguous`, `heading not found`). The UI adds those suffixes.
- `FollowAction::Open` and `Scroll` carry heading slugs. `Create` means the UI confirms and calls `create_from_unresolved`; `create_from_unresolved` returns the absolute path of the created note (including any collision suffix).
- `RenderLink` is derived from extraction without resolving; the reader embeds marker + `[N]` in the visible text and lists `link.footer` in `[N]: target` rows. The render helpers never write to the note file.
- `NoteIndex::resolve` and `follow` return `None` for an unindexed note or an out-of-range ordinal. An empty/invalid target resolves to `ResolveState::Unresolved`.

## Example

```rust
let index = NoteIndex::scan(Path::new("/notes"), true);
let Some(resolution) = index.resolve(Path::new("index.md"), 0) else {
    return;
};
match resolution.state {
    ResolveState::Resolved(note) => println!("{} -> {}", resolution.target, note.display()),
    ResolveState::External => {} // open resolution.target with the configured opener
    other => println!("{}: {:?}", resolution.target, other),
}
```
