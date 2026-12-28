Project overview
This project is a TUI markdown note browser written in Rust. Features include directory-based browser, edit and reading mode with live file updates. Focuses on simplicity while delivering polished experienced for the available features.

Important notes
- Refer to `project-specs/project-plan.md` for the project scope and features
- Check for outstanding tasks in TODO.md and mark it as done after you've finished it
- Prioritise simple readable codes
- Use best practices for the chosen language and libraries as well as general development workflows
- Always ask questions for clarifications and to choose between ideas before making changes
- Never make assumptions
- Do not add `Co-Authored-By` lines or any Claude Code attribution to commits or pull requests

Development workflow
- Write code -> run the relevant test module(s) (`cargo test <module>` for unit tests in a file, `cargo test --test <name>` for an integration test in `tests/<name>.rs`) -> iterate.
- Do not verify progress with elaborate terminal commands, manual TUI launches, shell pipelines, or ad-hoc scripts.
- Do not run extensive testing commands (full suite, coverage, benchmarks) unless asked to.
- Format with `cargo fmt` and lint with `cargo clippy -- -D warnings`; both stay clean at all times.

Documentation
- `docs/` holds one `.md` per top-level module: `docs/<module>.md` documents `src/<module>.rs`, or `src/<module>/mod.rs` and its submodules when the module is a folder.
- Each doc contains the module's core dependencies, external API signatures, and a description of what the module handles. Its purpose is an overview and basic reference without having to read the code; no extensive technical detail.
- When modifying files, update the corresponding doc accordingly in the same change.
- Canonical example: `docs/browser.md` — follow its structure exactly
  (Purpose / What it handles / What it does not handle / Dependencies /
  Public API / Example). Read it before writing a new module doc;
  do not copy it into this file.

Project directory structure
Single crate with a thin binary and a library surface for tests. `app` owns UI state; `ui` renders it; `browser`, `files`, `config`, `editor`, and `watch` contain no TUI code.

- `src/main.rs`: thin entrypoint — parse the CLI, load config, start the TUI, map startup errors to stderr.
- `src/lib.rs`: exposes the modules so integration tests can exercise the app without launching a terminal.
- `src/config.rs`: loads `~/.config/naskah/naskah.toml` (honours `XDG_CONFIG_HOME`) and defaults.
- `src/browser.rs`: lists directories and `*.md` files only, sorting, note metadata.
- `src/history.rs`: read-only local `git log` loader for the history view.
- `src/files/`: name validation, create, rename, copy, cut/move, move-to-trash (`trash.rs`).
- `src/editor.rs`: builds the external editor command and suspends/resumes the terminal around it.
- `src/watch.rs`: folder watcher and event filtering.
- `src/reader.rs`: renders a note into the embedded reader (markdown → ratatui text, scroll).
- `src/links/`: Tier 0 link backend — extract, index, resolve.
- `src/images.rs`, `src/zellij_images.rs`, `src/svg.rs`: reader image pipeline (async cache, Zellij painting, SVG).
- `src/note_meta.rs`: front-matter/word-count/reading-time parsing and caching.
- `src/error.rs`: startup error type printed by the binary.
- `src/app/`: `App` state and the `Msg`/`Effect` state machine — update routing, selection, clipboard, prompts, refresh reconciliation, history view state and line layout.
- `src/ui/`: ratatui rendering — layout, browser list, history screen, help overlay, prompt and confirmation, text truncation, theme tokens.
