# Naskah Bug & Bottleneck Report

Findings from a logic and performance review of the codebase. Major issues only.
Each entry lists severity, location, logic context, trigger, and impact.

---

## Critical Bugs

### B1. Cross-filesystem move/trash of regular files always fails after copying
- **Severity:** Critical (data duplication, broken operation)
- **Location:** `src/files/mod.rs:287-301` (`move_path`), used by `move_entry` (`src/files/mod.rs:239-259`) and `trash` (`src/files/trash.rs:34`)
- **Logic:** `move_path` tries `fs::rename`; on any failure it falls back to `copy_path` then `fs::remove_dir_all(src)`.
- **Trigger:** Cut/paste or trash any single `.md` file when source and destination are on different filesystems (e.g. vault on external/Syncthing/iCloud volume, trash on home filesystem, or vice versa).
- **Impact:** `fs::rename` fails with `EXDEV`, the copy succeeds, then `fs::remove_dir_all` fails on a regular file (`ENOTDIR`). The error path returns `io::Error::other`, leaving the file in **both** locations. The UI reports failure, `do_paste` keeps the entry in the clipboard, `do_trash` does not count it as trashed, and the listing is not refreshed. Directory moves work, masking this in typical tests.

### B2. Failure cleanup can delete a foreign directory (data loss)
- **Severity:** Critical (data loss)
- **Location:** `src/files/mod.rs:229-232` (`copy_entry`), `src/files/mod.rs:288-294` (`move_path`)
- **Logic:** Cleanup on failed copy/move runs `let _ = fs::remove_dir_all(&dest)` / `remove_dir_all(dst)` without verifying the app created that destination.
- **Trigger:** A sync client or concurrent process creates a directory with the same name after `unique_path` returns but before the copy/move fails. (Also reachable because `move_path` treats *every* `fs::rename` error as cross-device, so a "destination exists as non-empty directory" rename error falls into `copy_path`, which fails at `DirBuilder::create`, then cleanup deletes the pre-existing directory.)
- **Impact:** Deletes a directory tree and its contents that naskah never created.

### B3. TOCTOU in `unique_path` overwrites files created externally
- **Severity:** Major (data loss under concurrency)
- **Location:** `src/files/mod.rs:126-154`, `:209-211`, `:228`, `:256`, `:262-276`
- **Logic:** `unique_path` checks non-existence, then `copy_path` uses `fs::copy` (truncates destination) or `rename` replaces destination. `create_note` uses `create_new` and is safe; copy/rename are not.
- **Trigger:** External process or sync tool creates `dst_dir/name.md` after the existence check but before the copy/rename.
- **Impact:** The foreign file is silently truncated/overwritten.

### B4. Copy/move-into-self guard is lexical — symlink bypass causes runaway recursive copy
- **Severity:** Major (disk exhaustion, UI freeze)
- **Location:** `src/files/mod.rs:156-159` (`is_within`), `:222`, `:250`, recursion at `:262-283`
- **Logic:** `is_within` compares path prefixes lexically, with no canonicalization.
- **Trigger:** Vault contains `link -> A` (symlink to sibling folder `A`); copy or move `A` into `link/`. Lexically `/vault/link` is not inside `/vault/A`.
- **Impact:** `copy_path` creates the destination inside `A` through the symlink, then `read_dir(src)` sees the new directory and recurses into it. The destination grows inside itself until ENOSPC/ENAMETOOLONG while freezing the UI. Only the error cleanup stops it.

### B5. Vault confinement broken by symlinked folders; watcher re-roots outside vault
- **Severity:** Major (state invariant, wrong-directory operations)
- **Location:** `src/browser.rs:83-98`, `src/app/update.rs:158-173`, `:335-354`, `src/watch.rs:140-170`
- **Logic:** `browser::list` lists symlinked directories as folders; `apply_listing` accepts any path; `FolderWatcher::watch` re-roots the recursive watch when pointed at a directory outside the root.
- **Trigger:** Vault contains a directory symlink to an external location (e.g. `link -> /etc` or `~/other-vault`); user enters it.
- **Impact:** `notes_dir` escapes the documented invariant (`root` or descendant). The user can browse, paste, and trash outside the root; `rewatch` permanently re-roots the recursive watcher there; parent navigation walks up the external tree.

### B6. Note reload and index keys can miss canonical paths through symlinks
- **Severity:** Major (silent failure to reload)
- **Location:** `src/watch.rs:341-345` (`normalise_event_path`), consumed by `src/app/refresh.rs:92-99`
- **Logic:** Rebasing only strips `canonical_root` (canonical form of the root itself).
- **Trigger:** `vault/sub -> /elsewhere/sub`; open `vault/sub/note.md` in the reader and edit externally. If `notify` reports `/elsewhere/sub/note.md`, `strip_prefix` fails and the path stays canonical.
- **Impact:** Never equals `reader.path()` (`vault/sub/note.md`), so `apply_note_changed` drops it as stale and the reader never reloads. Link-index keys similarly split between the two spellings.

### B7. Unbounded image dimensions / decompression bombs → OOM or wedged image worker
- **Severity:** Major (memory exhaustion, resource DoS)
- **Location:** `src/svg.rs:69-78`, `src/images.rs:30-33`, `src/zellij_images.rs:453`, `:482-515`
- **Logic:** SVG rasterizes at declared native size via `Pixmap::new`; raster decoding uses `image::load_from_memory` with no `Limits`; Zellij cell height is capped only at `u16::MAX` cells; byte caps (10/20 MB) do not bound decoded pixels.
- **Trigger:** A note referencing an SVG declaring e.g. `width="20000" height="20000"` (~1.6 GB pixmap); a small PNG/GIF declaring 20000×20000 (≥1.2 GB RGBA); a tall panorama (1000×1,000,000 px) creating a multi-GB resized RGBA bitmap and 65k spacer lines.
- **Impact:** OOM or multi-second stall on the single image worker thread, blocking all subsequent images.

### B8. Char-boundary panic in link rewriting
- **Severity:** Major (TUI crash, conditional)
- **Location:** `src/links/render.rs:243-251`
- **Logic:** Rewrite guards range bounds (`range.start < cursor || range.end > source.len()`) but not UTF-8 char boundaries before `&source[cursor..range.start]`.
- **Trigger:** Indexed link ranges extracted from an earlier version of the note (external edit between extraction and render, or stale index) where multibyte text now sits at a stale byte offset.
- **Impact:** Panic and terminal teardown/crash.

### B9. Stale link index when mtime and size are unchanged
- **Severity:** Major (wrong navigation/render data)
- **Location:** `src/links/index.rs:173-180`, `:332-338`
- **Logic:** Change detection compares only `size == size && modified == modified`.
- **Trigger:** External edit preserving both (mtime-restoring editor, `touch -r`, `rsync -a`, same-size edit within 1–2 s filesystem timestamp granularity).
- **Impact:** Headings/links stay stale indefinitely; `follow` opens, scrolls, or creates based on the wrong note version. Only the editor-exit `reindex_file` forces a read.

### B10. Create-from-unresolved can write outside the vault via symlinked folder
- **Severity:** Major (unexpected file creation outside vault)
- **Location:** `src/links/resolve.rs:168-191`, `:201-212`, `src/links/index.rs:326-327`
- **Logic:** `create_path` escape checks are purely lexical (`..`, leading `/`); the indexer walks through symlinks and `create_dir_all` follows them.
- **Trigger:** Vault-local symlinked directory `sub -> ~/other/` plus unresolved `[[sub/New]]`.
- **Impact:** An empty note is created outside the vault.

### B11. Watcher starvation under continuous writes
- **Severity:** Major (missed updates, unbounded memory)
- **Location:** `src/watch.rs:198-215`, `:378-413`
- **Logic:** `debounce_loop` resets its 100 ms quiet timer on every event; both raw and message channels are unbounded `mpsc`.
- **Trigger:** Any process writing into the vault more often than every 100 ms (build output, sync client, log tail); or a long synchronous copy/editor session while events arrive.
- **Impact:** No `VaultChanged` / `NoteChanged` / `Changed` report is ever flushed until the stream pauses; during blocking operations events accumulate without limit in memory.

### B12. Wrong-file resolution via broad fallback stages
- **Severity:** Major (unexpected note opened, case/NFC folding)
- **Location:** `src/links/resolve.rs:249-305`
- **Logic:** Resolution tries source-relative, root-relative, suffix match (`*/sub/Note.md`), stem match, then title match, with case/NFC-folded keys. Ambiguity only protects exact multi-matches within a single stage.
- **Trigger:** A typo'd `[[folder/Note]]` matches `other/folder/Note.md` via suffix; `[[NOTE]]` opens `note.md` on case-sensitive filesystems. `percent_decode` uses `from_utf8_lossy` (`:491-508`), so `%FF` can match a literal `�.md` file.
- **Impact:** Silently opens a file the user did not intend.

---

## Major Performance Bottlenecks

### P1. `browser::list` recursively scans every folder subtree on startup and refresh
- **Location:** `src/browser.rs:101-111`, `:132-185`; called from `src/main.rs:44`, `:272`, `:283`, `:359`
- **Logic:** For every top-level folder, walks the entire subtree (for newest-note preview and child counts) with a `canonicalize` per directory, a `metadata` per entry, and a per-scan visited set (shared symlink targets re-walked per top-level folder).
- **Trigger:** Vault with large trees or one folder symlinked to a huge tree; a single nested save triggers `Changed` → full re-scan.
- **Impact:** Blocks the UI for seconds to minutes on slow/networked filesystems; the dominant freeze source.

### P2. All effects run synchronously on the UI thread
- **Location:** `src/main.rs:262-336`, `src/app/prompt.rs:298-423`, `src/files/mod.rs:1-6`
- **Logic:** Directory loads, recursive copies, trash batches, link opener `.status()`, and editor-exit reindex all block the event loop.
- **Trigger:** Paste a multi-GB folder; trash many large folders cross-device; a link opener that does not detach quickly; history load.
- **Impact:** TUI frozen for the duration; keystrokes queue unread; watcher events pile into unbounded channels (see B11).

### P3. History load is unbounded and blocking
- **Location:** `src/history.rs:48-108`, executed at `src/main.rs:305`
- **Logic:** Runs `git rev-parse` / `git log --format=%at%x00%B HEAD -- .` via `Command::output()` with no limit or timeout, retaining all commits and bodies in memory.
- **Trigger:** Press `t` in a repo where the vault has 10⁵ commits touching it.
- **Impact:** UI frozen inside `.output()` with no cancellation; peak memory scales with total history size.

### P4. Link resolution is a full-vault linear scan with per-note normalization on every query
- **Location:** `src/links/resolve.rs:249-305`, `:433-444`; invoked per frame/keystroke via `pending_number_help` (`src/app/links.rs:119`)
- **Logic:** `resolve_state` performs up to four full-vault scans (path, suffix, stem, title); each candidate key re-runs lossy-replace + NFC + lowercase allocations per note per stage.
- **Trigger:** Large vault, typing link digits in the reader (preview resolves per frame/keystroke).
- **Impact:** Hundreds of thousands of string allocations per redraw; visible TUI freezes.

### P5. Quadratic hot paths
- **Locations:**
  - `src/links/render.rs:211` — `links.iter().any(|candidate| candidate.range == link.range)` inside the per-link loop → O(L²) range comparisons per rewrite (index/MOC notes with thousands of links).
  - `src/links/extract.rs:482-494` — `unique_slug` restarts suffix probing from 1 for each duplicate → O(N²) hash probes for duplicate headings.
  - `src/links/extract.rs:372-384` — trailing-`)` trimming recounts parens over the whole URL on each peel → O(n²) on pathological input.
  - `src/reader.rs:741-748` — `unique_image_alts` injects `i+1` zero-width spaces for image `i` → quadratic memory/time on image-heavy notes.
  - `src/files/mod.rs:139-152` — `unique_path` stats suffixes from 1 each call → O(N²) against a directory pre-filled with `.1 … .N` names.
- **Impact:** Multi-second to multi-minute CPU stalls on large/generated content.

### P6. Per-frame full rebuilds in rendering
- **Locations:**
  - `src/ui/reader.rs:144` — `reader.content().clone()` deep-clones every `Line`/`Span`/`String` of the whole note on every redraw.
  - `src/ui/history.rs:156-160` + `src/app/history.rs:196-216` — `lines()` rebuilds and re-wraps every expanded commit body (grapheme segmentation) on every frame/cursor move, then discards all but one screenful in `skip/take`.
  - `src/ui/browser.rs:102`, `:138-144` — `app.rows()` allocates a row vector every frame; `section_count` is a full O(entries) scan per visible section header per frame.
- **Impact:** Per-keystroke latency that grows linearly (or worse) with note/history/folder size.

### P7. Cursor movement and resize repeat O(entries) work and stat visible notes
- **Location:** `src/app/mod.rs:249-322`, `src/note_meta.rs:142-165`
- **Logic:** `ensure_cursor_visible` builds `rows()` in `cursor_row`, again for `rows().len()`, and again in `load_visible_note_meta`; `note_meta.get` does a `metadata` syscall per visible note on every move/resize and reads the entire file (no size cap) on a stamp miss.
- **Trigger:** Directory with tens of thousands of entries on a slow filesystem; scrolling past a large note.
- **Impact:** Noticeable navigation lag and UI stalls on large notes.

### P8. Vault change batches do per-path disk work on the UI thread
- **Location:** `src/app/refresh.rs:65-70`, `:122-144`, `src/app/update.rs:45-48`, `src/links/index.rs:309-341`
- **Logic:** Per batch, `index.refresh_paths` stats/reads each path, each path does a linear `entries.iter().position()` plus `fs::metadata`, and `load_visible_note_meta` re-stats visible rows. Path-less events trigger a full synchronous rescan (`canonicalize` per dir, multiple syscalls per file).
- **Trigger:** `git checkout` or a sync client touching thousands of files.
- **Impact:** Single-message UI freezes proportional to batch size; path-less events can repeat the full rescan.

### P9. Image pipeline serialization, copying, and unbounded state
- **Location:** `src/images.rs:114`, `:242-248`, `:294-319`; `src/reader.rs:603-643`
- **Logic:**
  - Single worker: one 10 s remote timeout blocks every queued local/fast image behind it.
  - Cache hits clone the full payload (`cached.data.clone()`) on every read, up to 20 MB per image per frame.
  - Job queue and `failures` map are unbounded.
  - `prefetch_images` calls `marker_line` (scans all lines, allocating per line) per asset → O(assets × lines); `capture_anchor`/`restore_anchor` rescan and allocate per line.
  - Zellij painter keeps 8 transmitted + 16 PNG variants per image with unbounded total retained bytes across a note (`src/zellij_images.rs:36-41`, `:387-437`).
- **Trigger:** Notes with many images, slow remote URLs, or repeated refreshes/scrolling.
- **Impact:** Slow image loading, repeated large allocations per frame, and growing memory use.

### P10. Structural / lower-tier issues
- **Thread leak:** `ImageStore::new()` creates an `Arc` cycle (`Shared` owns the job `Sender`, worker holds `Arc<Shared>`), so the worker never exits (`src/images.rs:116-135`, `:294-300`). Prod uses a `OnceLock` singleton; tests and additional stores leak threads.
- **Unbounded recursion:** `browser.rs:157-159` (`scan_folder`) and `files/mod.rs:269-272` (`copy_path`) recurse per directory depth with no cap; deeply nested trees can overflow the stack.
- **Remote fetch policy:** `src/images.rs:454-478` fetches any `http(s)` URL (including localhost/link-local/internal hosts) and `file://` anywhere on disk, with only GET + size/time caps.
- **Zellij edge cases:** `src/zellij_images.rs` uses plain `u16` `+` at `:267`, `:602-603` and `wrapping_add(1)` image ids at `:341`, `:364` (id-space wraparound after 2³² variants); a mid-paint I/O error (`:282-293`) leaves placements and painter state inconsistent and aborts via `paint_zellij_images(...)?` (`main.rs:167`).
- **Config side effect:** `src/config.rs:268-278` rewrites the example theme non-atomically on every launch (following symlinks, clobbering user edits), and a read-only config directory fails startup entirely even though the example file is optional.
- **Anchor scroll mismatch:** `src/app/links.rs:272-287` locates headings by slug, then counts prior headings with identical *text*, so distinct headings sharing a slug (e.g. "Hello, World!" vs "Hello World") scroll to the wrong one.
- **Recursion depth:** `src/links/index.rs:265-341` `walk` recurses per directory level and holds each level's `items` vector; symlink cycles are guarded, but very deep trees are a stack/memory risk.

---

## Checked and Found Sound

- Unicode-aware truncation (`src/ui/text.rs`) is grapheme- and width-safe; prompt cursor stays on char boundaries (`src/app/prompt.rs`).
- Narrow/short terminal width math is saturating (`ui/header.rs`, `ui/footer.rs`, `ui/history.rs`, `ui/reader.rs`, `ui/layout.rs`).
- Reader scroll/anchor arithmetic is saturating; percent calculations bounded.
- Link extraction slicing uses `get()`/char-boundary checks except for the stale-range rewrite in B8.
- Symlink cycles are guarded in the vault walk (`visited` canonical set) and folder scan.
- No lock-ordering deadlock in the image store; worker decodes outside the state lock; lock poisoning recovered.
- Zellij escape sequences interpolate only numeric ids/pixel sizes and base64 (no ESC/APC injection from alt text/URLs).
- Invalid UTF-8 is handled without panic: reader propagates read errors, metadata treats it as a miss, SVG sniffing is byte-based.
