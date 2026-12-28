# Comprehensive linking support

> Decisions (2026-11-10; link navigation revised 2026-12-20): Tier 0 MVP is
> minimal navigation only. Backend is an in-memory synchronous index (no SQLite,
> no worker). Navigation uses the numbered link references shown at the note
> footer: type a link's number in the reader, then `Enter`. There is no link
> mode. Organisation presets are plain folders plus Obsidian basics (relative
> paths, `[[title/filename]]`, heading anchors). Everything else is an
> explicitly deferred tier below.

## Tiers

- **Tier 0 (MVP):** followable internal links in the reader with create/chooser.
  Rows marked `0` below.
- **Tier 1 (deferred):** embeds/transclusion, reference definitions handling,
  frontmatter links, mailto/local-file opener, peek.
- **Tier 2 (deferred):** citations, typed links/inline fields, non-image
  attachments, custom schemes beyond `denote:`/`id:` passthrough, health
  dashboard and rename rewriting.

The `Tier` column in the tables uses these definitions. Anything marked `1`,
`2`, or `n/a` is out of the MVP.

## Vault scope

- The vault root is `notes_dir` (the browser `root`). The browser stays
  confined to it; the index stays inside it.
- MVP indexes `*.md` only (extension match is case-insensitive, so `.MD`
  counts), recursively. It skips hidden entries (names starting with `.`),
  `.git/`, and dangling symlinks, following the `browser` rules. Symlinked
  directories are followed with a visited-path guard against loops.
- Note identity in the MVP is the vault-relative path. There is no stable
  surrogate key yet: a rename is delete-plus-create and backlink history follows
  the path. Stable IDs and move detection are Tier 1.
- The index is disposable and rebuilt from scratch on startup. No migrations.

## Link tables with read-mode display

MVP starts from today's `mdcat` body rendering and adds link awareness around
it: one numbered `[N]` label per followable Tier 0 link, with matching
`[N]: target` rows in the note footer reference list, a reader help-row target
preview, and follow/create. The numbers are the navigation hotkeys. The
rendering layer extends mdcat's reference numbering so every Tier 0 link has a
number, including wikilinks and links whose text equals their target (autolinks
and bare URLs), which mdcat does not number today. Per-span recolouring inside
the `mdcat` widget is deferred; state is shown through the number preview and
the chooser, so colour is never the only cue.

**Internal note links**

| Type | Example | Tier | MVP read-mode display |
|---|---|---|---|
| Standard inline link | `[text](note.md)` | 0 | `text[N]` inline; the note footer lists `[N]: note.md`. The full target is also previewed in the reader help row while `N` is entered. |
| Standard link with anchor | `[text](note.md#heading)` | 0 | `text[N]`. While `N` is entered, the reader help row previews `Note title › Heading`. |
| Same-note anchor | `[text](#heading)` | 0 | `text[N]` with a small in-page marker (e.g. `↴`, ASCII fallback `v`). Activating scrolls the preview, never changes notes. |
| Spaces or encoding | `[text](<my note.md>)` | 0 | Same as a standard link, including its number and footer row. `%20` is decoded for display, never shown raw. |
| Wikilink | `[[Note]]` | 0 | Title as written, without brackets, followed by `[N]`; the note footer lists its target. If written by filename, show the note's title (H1 else filename stem). No bracket-keeping option in MVP. |
| Wikilink with alias | `[[Note\|display text]]` | 0 | Alias text only, followed by `[N]`. The target is previewed while `N` is entered and listed in the note footer. |
| Wikilink to heading | `[[Note#Heading]]` | 0 | `Note › Heading[N]`. `[[#Heading]]` shows only `Heading[N]`. |
| Path-qualified wikilink | `[[folder/Note]]` | 0 | Last path segment (or resolved title) without the folder, followed by `[N]`. Full path is previewed while `N` is entered. Used to disambiguate same-named notes. |
| ID-based link | `[[202611101432]]` | 1 | Deferred. Treated as an unresolved wikilink in MVP. |
| Wikilink to block | `[[Note#^block-id]]` | 1 | Deferred. |
| Custom scheme link | `[text](denote:20261110T1432)` | 1 | Deferred. Rendered as plain external text in MVP. |
| Reference-style link | `[text][ref]` | 1 | Deferred. `mdcat` renders as today; hiding/dimming `[ref]: …` definitions is Tier 1. |

**Embeds and transclusion**

All deferred to Tier 1. In MVP `![alt](img.png)` keeps today's image
behaviour (Kitty/iTerm2/sixel chain, `🖼 alt` / `[img]` fallback), and
`![[Note]]`, section/block embeds, sized image embeds (`![[img.png|300]]`),
and non-image attachments (`![[paper.pdf#page=3]]`) render as plain text with
a followable link where `mdcat` already makes one. Cyclic/over-deep handling,
bordered embed blocks, length caps with "show more", and diagnostics belong to
the Tier 1 embed design.

**External links**

| Type | Example | Tier | MVP read-mode display |
|---|---|---|---|
| Web URL | `[text](https://example.com)` | 0 | Link text with a `↗` marker (ASCII `^`) and `[N]`. The help-row preview shows the target URL; the note footer lists the full URL. No OSC 8 in MVP. |
| Autolink | `<https://example.com>` | 0 | URL itself, middle-truncated to fit, followed by `[N]` and listed in the note footer. |
| GFM bare URL | `https://example.com` | 0 | Same as an autolink. |
| Mailto | `<mailto:a@b.com>` | 1 | Deferred to the opener work. |
| Local file | `[text](./data.csv)` | 1 | Deferred to the opener work. |
| Remote image | `![alt](https://…/img.png)` | 0 | Unchanged: today's `fetch_remote_images` behaviour (inline when enabled, `🖼 alt · host` placeholder otherwise). |

**State modifiers (apply to every MVP row)**

State is shown in the reader help-row preview for the pending link number, and
never by colour alone.

| State | MVP preview and effect |
|---|---|
| Resolved | `N → <target>`; `Enter` follows it. |
| Unresolved | `N → <target> · unresolved`; `Enter` offers `create note? (y/N)`. |
| Ambiguous | `N → <target> · ambiguous`; `Enter` opens the chooser. |
| Anchor missing | `N → Note title › Heading · heading not found`; `Enter` opens the note at the top and reports `heading not found`. No strike-through styling in MVP. |
| External | External style with `↗`/`^` marker on the link text; never checked for existence. The preview shows its target; `Enter` opens it via the opener. |
| Pending number | The reader help row shows the target preview instead of the normal key help until `Enter` or `Esc`. |
| Visited | Deferred. No visited dimming in MVP. |

**Design notes**

- Glyphs have ASCII fallbacks (`↗` → `^`, `🖼` → `[img]`, `↴` → `v`).
- The renderer never resolves. It asks the index for state by link ordinal
  within the note, so displayed numbers and previews always agree with follow
  behaviour.
- Activation is uniform: type a link number in the reader and press `Enter` to
  follow it; `Esc` cancels. There are no hint labels, no filtering, and no
  separate link mode. See "Numbered link navigation" below.
- Peek (popup preview of target paragraph/block/section) is Tier 1 and reuses
  the fragment fetch the embed design will add.

External links open via a configurable opener (default `xdg-open` on Linux,
`open` on macOS, split into program plus arguments like `editor`, never via a
shell). Remote-image fetching keeps the existing `fetch_remote_images` switch.

**Links in frontmatter**

Deferred to Tier 1. MVP strips frontmatter for display (today's `mdcat`
behaviour) and does not index `parent: "[[Index]]"` style fields. The Tier 1
design adds YAML parsing, broken-YAML diagnostics, and reuse of the resolver
for the tree lenses.

**Implicit link-like references**

Deferred. Tags (`#tag`, `#a/b`), footnote references (`[^1]`), citation keys
(`[@smith2020]`), and typed links (`supports:: [[Note]]`) keep today's
rendering in MVP. Tags/footnotes get their own tables and follow actions in
Tier 1; citations and typed links are Tier 2.

**Link states to handle (MVP)**

- **Resolved:** a single match.
- **Unresolved:** no match; the preview marks it `unresolved`, and `Enter`
  offers to create the note.
- **Ambiguous:** several matches; `Enter` opens the chooser, never guess
  silently.
- **Anchor missing:** note exists but heading does not; open at top + message.
- **External:** not checked.

Rules that apply to all link types:

- Skip code blocks and code spans when extracting links.
- Store the original text and its source position, so later rename rewriting
  (Tier 2) is minimal and diff-friendly.
- Resolve on read, write on request. Writing a new link uses the configured
  `write_style`; reading accepts everything in the Tier 0 rows.
- If wikilinks are turned off in config, `[[…]]` is plain text.

## Numbered link navigation

This replaces the earlier vimium-like `f` link mode.

- Every followable Tier 0 link has one number, assigned in document order
  starting at 1. The number is shown inline as `[N]` next to the link text and
  repeated in the note footer's reference list (`[N]: target`). The number is
  the hotkey; there are no hint labels, no filtering, and no separate link
  mode.
- mdcat does not emit references for links whose text equals their target
  (autolinks and bare URLs) or for wikilinks. The reader's rendering adds the
  missing `[N]` labels and `[N]: target` reference rows so all Tier 0 links
  share one sequence.
- In the reader, typing a digit starts link-number entry. Further digits append
  to the number (so typing `12` selects link 12), `Backspace` removes the last
  digit, `Esc` cancels, and `Enter` follows the numbered link. Any other reader
  key cancels entry and is then handled normally.
- While a number is pending, the reader help row shows the target preview and
  state for that number, followed by `Enter follow · Esc cancel`. For example:
  `12 → Note title › Heading · Enter follow · Esc cancel`. With no number
  pending the help row stays the normal reader key help, with a short
  link-number hint.
- `Enter` with no matching number (including `0`) does nothing but report
  `no link N` in the help row and clears the pending number. A valid number
  acts by state: resolved opens the target note in the same reader (pushing the
  current note plus scroll onto a history stack, `h`/Left or `l`/Right in normal
  reader mode move back/forward through it, and following a new link clears the
  forward stack); same-note anchor scrolls; external opens via the
  opener; unresolved offers `create note? (y/N)` and creates with the
  configured template, then opens it; ambiguous opens the chooser (number keys
  select, `Esc` cancels); anchor-missing opens at top with a message.
- No splits in MVP. Numbered navigation works at any width, including narrow
  terminals, by truncating the target preview with `text::truncate_*` helpers.
- `F` (peek) is reserved for Tier 1.

## Backend design for link support (MVP: in-memory, synchronous)

The earlier SQLite WAL + single-writer worker design is rejected for the MVP
as over-engineered for this codebase (single-threaded event loop, synchronous
filesystem operations, no async runtime, focused test suites). The MVP keeps
separation of extraction from resolution, but both live in-process.

### 1. Pipeline overview

1. **Discovery:** recursive walk from the vault root on startup and on
   navigation; ignore rules as above.
2. **Extraction:** pure function of file content plus syntax config. No I/O,
   no cross-file lookups.
3. **Resolution:** match raw targets against the naming keys with the
   configured order. Re-runs over affected links only.
4. **Query:** serve link numbering, number preview, follow, create, and (Tier 1)
   backlinks from the in-memory tables.

The extraction step shares one `pulldown-cmark` parser pipeline with the
reader's link handling. `mdcat` keeps rendering the body; it is never asked
to resolve. Link identity between renderer and index is the link ordinal
(zero-based position among extracted links in document order, excluding code);
the user-facing `[N]` is ordinal + 1.

### 2. Extraction: what each file produces

- Headings: text, level, byte range, computed slug (GitHub-style, see below),
  including the duplicate-suffix rule (`title`, `title-1`, `title-2`).
- Raw links: one record per occurrence with syntax kind (inline, autolink,
  bare URL, wikilink, same-note anchor), raw target exactly as written,
  anchor part, display text, source byte range, and ordinal. Embeds are
  recorded as plain links in MVP (no transclusion flag needed yet).
- Title candidate: first ATX/Setext H1 else filename stem. Aliases, tags,
  footnotes, block IDs, and frontmatter fields are Tier 1 and not extracted
  in MVP (block-id-looking text is plain text).
- Code blocks and spans are excluded here, so no later stage thinks about them.
- Broken UTF-8 or unreadable files produce a diagnostic and are skipped;
  broken YAML needs no handling in MVP because frontmatter is not parsed.

### 3. The data model (in-memory)

```rust
struct NoteIndex { notes: HashMap<RelativePath, IndexedNote> }
struct IndexedNote {
    headings: Vec<Heading>,          // text + slug
    links: Vec<RawLink>,             // in document order; index == ordinal
    title: String,                   // H1 else stem
    description: Option<String>,     // normalized front-matter description, reused by search
    mtime: SystemTime, size: u64     // invalidation fast path
}
struct RawLink { kind, target: String, anchor: Option<String>, display: String, range: Range<usize> }
enum ResolveState { Resolved(RelativePath), Unresolved, Ambiguous(Vec<RelativePath>), AnchorMissing(RelativePath), External }
```

There is no separate naming-key table process in MVP: candidates are derived
on demand from `(relative path, root-relative path, stem, title)` with one
normalisation function. A reverse lookup is a linear scan in MVP (fine for
vaults up to a few thousand notes); a `HashMap<NormalisedKey, Vec<Path>>`
reverse index is the first optimisation if profiling demands it, not a schema.

### 4. The resolver (MVP order)

1. **Classify:** external if it has a `http(s)` scheme or is a bare/autolink
   URL; same-note anchor if it starts with `#`; otherwise internal.
2. **Normalise:** percent-decode, strip `<…>`, drop a trailing `.md`
   (case-insensitive), NFC-normalise, lowercase (Unicode case-fold
   approximation), unify `\` to `/`, collapse `./`, resolve `../` against the
   source directory for relative targets.
3. **Look up in order:** (a) relative to the source note's directory,
   (b) vault-root-relative, (c) filename stem anywhere, (d) title anywhere.
   A path-qualified wikilink (`folder/Note`) matches as a path suffix, so it
   disambiguates same-named notes.
4. **No tie-breakers in MVP.** More than one match is ambiguous, even if one
   is "closer". `prefer-same-folder` / `prefer-shortest` options are Tier 1.
5. **Anchor:** slugify the fragment with the GitHub rule and compare against
   the target's heading slugs. Case-insensitive, `-1`/`-2` duplicates
   honoured. Missing anchor yields `AnchorMissing`, never a silent top-open.

The resolver never throws; unknown shapes degrade to `Unresolved` or
`External` with no diagnostic spam.

Slug rule (MVP): NFC → lowercase → remove anything that is not alphanumeric,
`-`, `_`, or space → spaces to `-` → collapse repeats → empty slug falls back
to `heading-N`. Must match the anchor comparison only; `mdcat` heading
rendering needs no change in MVP.

### 5. Incremental updates and invalidation

- Startup: full recursive scan. Fast path per file is `mtime + size`; content
  is read only when those changed versus the in-memory entry (which on a cold
  start means every file is read once — acceptable for MVP).
- While running: extend `watch.rs` from single-directory non-recursive to a
  recursive vault watch (still `notify` + `mpsc`, still no async). Debounce
  ~100 ms, coalesce atomic-save delete-then-create pairs into one modification.
- Editor exit reindexes the edited file immediately instead of waiting for the
  watcher, so link numbers and targets are correct the moment the user returns.
- Content change: re-extract that file, replace its entry, re-resolve its own
  outlinks. Key change (rename/title/H1 edit): re-resolve outlinks of every
  note whose raw targets normalise to the old or new key (linear scan in MVP).
- Config change: re-resolve everything without reparsing (cached extraction).
- Rename is delete-plus-create in MVP; no surrogate key, no move matching by
  hash/ID (Tier 1).

### 6. Change detection and the editor round-trip

Covered above. No content hashing in MVP except where `notify` coalescing
needs it; no background threads beyond the existing watcher thread and the
existing image worker.

### 7. Concurrency model

Single-threaded like today. The event loop owns the `NoteIndex`; watcher
messages and editor returns are handled as `Msg`s that mutate it
synchronously. No locks, no WAL, no service interface. Large vaults may pause
briefly on full rescan; that matches the existing "synchronous file
operations may pause the UI" constraint.

### 8. Query surface for the UI (MVP)

- Outlinks for the open note in document order (for the `[N]` labels and
  reference rows, and for number lookup).
- `resolve(link_ordinal) -> (ResolveState, display_target)` for the help-row
  target preview.
- `follow(link_ordinal) -> FollowAction` (open note / scroll / opener /
  create prompt / chooser).
- `create_from_unresolved(link_ordinal)` deriving filename from the raw target
  and the new-note template.
- Backlinks, neighbourhood traversal, fuzzy autocomplete, fragment fetch, and
  health queries are Tier 1. Do not add their APIs in MVP.

### 9. Embeds and transclusion

Tier 1. No index or render work in MVP beyond treating embed syntax as plain
links/images per the tables.

### 10. Writing links: create now, rewrite later

- MVP writes only: create-from-unresolved (filename from raw target through
  the same validation + collision-suffix rules as `files`, `.md` appended when
  missing) and insertion style `relative` for `[text](…)` plus bare filename
  for `[[…]]`.
- Rename/move rewriting with a preview plan, hash-checked safe application,
  temp-file atomic renames, and ambiguity-avoiding fallback to IDs/paths is
  Tier 2. The stored source ranges in extraction exist to enable it later.
- Link formatting for autocomplete insertion is Tier 1 with backlinks.

### 11. Pluggability

Deferred. MVP hardcodes one preset (plain folders + Obsidian basics). Identity
extractors, key generators, scheme handlers, hierarchy providers, and link
formatters become traits only when a second preset (Denote/IDs) is funded.

### 12. Portability and edge cases to plan for

- Case-insensitive filesystems (macOS default): normalisation is
  case-insensitive, but creation preserves the author's case; collisions use
  the existing suffix rules.
- macOS decomposed Unicode (NFD on disk): normalise to NFC before comparing.
- Windows separators: accept `\` as `/` during lookup. No Windows support
  commitment (still macOS/Linux only).
- Symlink loops: visited-set guard during the walk.
- Ignore `.git/`, hidden paths, and the XDG trash (outside the vault anyway).
- Pipes in tables: an escaped `\|` inside a cell is not an alias separator.
- Duplicate titles: data, not an error in MVP; links to them are ambiguous.
- The index is disposable by design.

### 13. Testing strategy (focused, per AGENTS.md)

- Unit tests in the new `links` module: extraction skips code, slugify +
  duplicates, normalisation (encoding, case, separators), resolver order and
  ambiguity, anchor-missing.
- Integration `tests/links.rs` with two small fixture vaults (plain folders;
  Obsidian basics with subfolders + wikilinks): golden expected states for a
  handful of links, plus create-from-unresolved round-trip via `tempfile`.
- App-level tests for link-number assignment, multi-digit entry, preview,
  cancel, invalid numbers, and follow/chooser/create actions without a terminal
  (`TestBackend` where needed).
- No property-based full-rebuild equivalence suite in MVP; one deterministic
  test that re-resolving after an incremental update equals a fresh rescan of
  the fixture vault.
- `cargo fmt` and `cargo clippy -- -D warnings` stay clean.
