# History View

> Decisions (2026-12-22): full-screen, read-only commit history for the vault.
> Local `git log` only. Opened from the browser with `t`.

## Summary

History is an audit view of note activity. It shows commits that changed files
inside the vault, newest first, as a full-screen list. Each commit starts as one
collapsed line with its date and title; expanding a row reveals the rest of the
commit message. Nothing in the view changes files, refs, or repository state.

## Scope and source

- **Vault-wide:** include every commit touching any path under `notes_dir`.
  If `notes_dir` is a subdirectory of a larger repository, only commits that
  change files under `notes_dir` appear.
- **Current branch:** use commits reachable from the currently checked-out
  `HEAD`. Do not include commits that exist only on other branches.
- **Local only:** read history with `git log`. Never run `git fetch`,
  `git pull`, or any other network or write operation. Do not add sync behavior
  to the watcher.
- **All commits:** load the complete matching log when the view opens. No
  pagination, incremental loading, or live refresh while the view is open.
- **Snapshot:** commits created while the view is open appear the next time it
  is opened. Reopening always starts a fresh load with every row collapsed.
- Requires `git` on `PATH`. A missing binary, a directory outside any git
  repository, or a failed `git log` is reported inside the history screen.

## Screen

The history view replaces the browser for the duration of the view. Closing it
returns to the browser with its directory, cursor, scroll position, selections,
clipboard, and any visual state unchanged.

- **Header:** brand, `History`, the home-shortened vault path, and a
  right-aligned cursor position/commit count.
- **Body:** the commit list, or a loading, empty, or error message.
- **Footer:** divider rule and a help row with the history keys. No prompts or
  contextual browser footer are shown.
- Uses the active theme tokens and full-screen chrome. No new theme tokens or
  configuration keys are added.

## Commit rows

The list uses a timeline rail on the left. Collapsed row contents, left to right:

1. A timeline gutter: a single-cell cursor rail (`▌`) on the cursor header row
   or blank on other rows, an accent timeline node (`●`), and one spacer cell.
2. Compact local author date and time, `YYYY-MM-DD HH:MM` (no seconds), muted.
3. A dim expansion caret when the commit has a message body.
4. The commit subject, bright.
   The cursor header row renders with the browser-style full-width tinted band
   starting after the cursor rail, with the cursor foreground and bold style.

Expanding a row shows the remainder of the commit message below the subject; the
timeline gutter continues with a dim vertical guide (`│`) on body rows. Body
lines hang under the subject column and wrap to the remaining width. The
subject remains as the row header, so the subject plus expanded body together
form the full message. Paragraph breaks and line breaks are preserved.

- Multiple rows may be expanded independently.
- Commits with only a subject (no body) have no expansion caret and cannot be
  expanded.
- Commit messages are treated as data: control characters are removed so they
  cannot emit terminal control sequences.
- Long bodies scroll with the list. No truncation is applied to message text.

## Interactions

The view is opened with `t` while browsing. `t` is not handled by the reader.

| Key | Action |
|---|---|
| `j` / `Down` | Move cursor down one commit |
| `k` / `Up` | Move cursor up one commit |
| `PageDown` / `PageUp` | Move one page through the list |
| `g` / `Home` | Jump to the newest commit |
| `G` / `End` | Jump to the oldest commit |
| `Enter` / `Space` | Toggle the cursor commit |
| `Right` / `l` | Expand the cursor commit |
| `Left` / `h` | Collapse the cursor commit |
| `t` / `Esc` / `q` | Close history |
| `Ctrl-C` | Quit Naskah |

Expansion keys do nothing on commits without a body. All other browser keys do
nothing while history is open. `q` closes the view rather than quitting the
application.

Scrolling is tracked in rendered lines so expanded, wrapped bodies are
accounted for. Movement, page changes, expansion/collapse, and terminal
resize keep the cursor commit visible.

## Responsive behavior

On narrow terminals the date column is shortened first and then dropped before
the subject is truncated. Subjects use the existing width-aware ellipsis
truncation. Expanded bodies wrap to the remaining width; the timeline gutter is
hidden on very narrow terminals so the caret and subject keep space. The layout
must not panic at zero or very small sizes.

## States

- **Loading:** shown while `git log` runs. Large histories may pause briefly.
- **Ready:** the commit list, with newest at the top.
- **Empty:** the repository has no commits yet, or no commits touch the vault.
- **Error:** not a git repository, `git` unavailable, or another git failure.
  The error is shown in the history screen; the view remains closable and the
  browser stays usable.

## Non-goals

- No fetch, pull, push, checkout, reset, restore, or any other repository write.
- No diffs, changed-file lists, author names, or commit hashes in the UI.
- No filtering, search, branch switching, pagination, or live updates.
- No access from the reader.
- No changes to the file watcher or configuration.

## Acceptance criteria

- `t` opens the full-screen history from the browser only and displays commits
  touching the vault on the current branch, newest first.
- Each row shows a compact local date and time plus the subject; rows with a
  body expand and collapse without affecting other rows.
- Navigation, paging, resizing, and long wrapped bodies keep the cursor visible
  without panics.
- Closing with `t`, `Esc`, or `q` restores the browser exactly as it was.
- Empty, non-repository, missing-`git`, and git-failure cases render clear
  in-screen states.
- History performs no network or repository-write operations.
