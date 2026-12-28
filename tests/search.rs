use std::fs;
use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use naskah::app::{App, Effect, Msg, ReaderPosition};
use naskah::browser::CodeExtensions;
use naskah::links::NoteIndex;
use naskah::search::Snapshot;
use naskah::ui;
use naskah::ui::theme::Theme;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;

fn vault(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temp dir");
    for (name, content) in files {
        let path = dir.path().join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, content).expect("write note");
    }
    dir
}

fn app_for(dir: &Path) -> App {
    let entries = naskah::browser::list(dir).expect("list vault");
    let mut app = App::new(dir.to_path_buf(), entries);
    app.resize(80, 24);
    app
}

fn app_for_code(dir: &Path, filter: &CodeExtensions) -> App {
    let entries = naskah::browser::list_with(dir, filter).expect("list vault");
    let mut app = App::new(dir.to_path_buf(), entries);
    app.code_extensions = filter.clone();
    app.resize(80, 24);
    app
}

fn press(app: &mut App, code: KeyCode) {
    app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

fn press_with(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
    app.update(Msg::Key(KeyEvent::new(code, modifiers)));
}

fn type_text(app: &mut App, text: &str) {
    for ch in text.chars() {
        press(app, KeyCode::Char(ch));
    }
}

fn render_buffer(app: &mut App, width: u16, height: u16) -> Buffer {
    app.update(Msg::Resize { width, height });
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| ui::draw(frame, app))
        .expect("draw frame");
    terminal.backend().buffer().clone()
}

fn render_lines(app: &mut App, width: u16, height: u16) -> Vec<String> {
    render_buffer(app, width, height)
        .content()
        .chunks(width as usize)
        .map(|cells| cells.iter().map(|cell| cell.symbol()).collect())
        .collect()
}

fn render_text(app: &mut App, width: u16, height: u16) -> String {
    render_lines(app, width, height).join("\n")
}

fn open_search_loading(app: &mut App) -> Vec<Effect> {
    let effects = app.update(Msg::Key(KeyEvent::new(
        KeyCode::Char('/'),
        KeyModifiers::NONE,
    )));
    assert!(app.search.is_some(), "search should be open");
    effects
}

fn open_search(app: &mut App) {
    for effect in open_search_loading(app) {
        if let Effect::BuildSearch {
            root,
            code,
            respect_gitignore,
            request_id,
        } = effect
        {
            app.update(Msg::SearchLoaded {
                snapshot: Snapshot::scan_filtered(&root, &code, respect_gitignore),
                request_id,
            });
        }
    }
}

#[test]
fn search_opens_with_index_metadata_and_fills_body_results_later() {
    let dir = vault(&[
        ("a.md", "# Share one\n\nunrelated words\n"),
        (
            "b.md",
            "# Share too\n\nshare share share share share share share share share share secret body needle\n",
        ),
    ]);
    let mut app = app_for(dir.path());
    let index = NoteIndex::scan(dir.path(), true);
    app.update(Msg::IndexLoaded {
        index,
        wikilinks: true,
    });

    let effects = open_search_loading(&mut app);
    let request_id = effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::BuildSearch { request_id, .. } => Some(request_id),
            _ => None,
        })
        .expect("search queues a background body scan");
    assert!(app.search.as_ref().expect("search open").body_pending);

    // Title and description searches work from the index without reading bodies.
    type_text(&mut app, "share");
    let search = app.search.as_ref().expect("search open");
    assert_eq!(search.results.len(), 2);
    assert!(
        search
            .results
            .iter()
            .any(|result| result.relative == Path::new("a.md"))
    );
    let title_score = search
        .results
        .iter()
        .find(|result| result.relative == Path::new("b.md"))
        .unwrap()
        .score;

    // Body-only queries wait for the background snapshot instead of falsely
    // showing "no matches".
    for _ in 0.."share".len() {
        press(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "secret");
    assert!(app.search.as_ref().unwrap().results.is_empty());
    let loading = render_text(&mut app, 80, 24);
    assert!(loading.contains("searching vault…"));
    assert!(loading.contains("indexing vault…"));
    assert!(!loading.contains("no matches"));

    // The full snapshot fills body hits and keeps the selected note under the cursor.
    for _ in 0.."secret".len() {
        press(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "share");
    press(&mut app, KeyCode::Down);
    let selected_before = app
        .search
        .as_ref()
        .unwrap()
        .cursor_result()
        .unwrap()
        .relative
        .clone();
    app.update(Msg::SearchLoaded {
        snapshot: Snapshot::scan(dir.path()),
        request_id,
    });
    let search = app.search.as_ref().unwrap();
    assert!(!search.body_pending);
    assert_eq!(
        search.cursor_result().unwrap().relative,
        selected_before,
        "the selected note stays under the cursor when body results arrive"
    );
    let body_score = search
        .results
        .iter()
        .find(|result| result.relative == Path::new("b.md"))
        .unwrap()
        .score;
    assert!(body_score > title_score, "body occurrences now contribute");
}

#[test]
fn search_uses_an_index_that_lands_later_and_ignores_stale_snapshots() {
    let dir = vault(&[("note.md", "# Later needle\n\nbody\n")]);
    let mut app = app_for(dir.path());
    let old_effects = open_search_loading(&mut app);
    let old_id = old_effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::BuildSearch { request_id, .. } => Some(request_id),
            _ => None,
        })
        .expect("old search request");
    type_text(&mut app, "later");
    assert!(app.search.as_ref().unwrap().results.is_empty());

    // The startup index lands while search is open: metadata appears at once.
    app.update(Msg::IndexLoaded {
        index: NoteIndex::scan(dir.path(), true),
        wikilinks: true,
    });
    let search = app.search.as_ref().unwrap();
    assert!(search.body_pending);
    assert_eq!(search.results.len(), 1);
    assert_eq!(search.results[0].path, "note.md");

    press(&mut app, KeyCode::Esc);
    assert!(app.search.is_none());
    let new_effects = open_search_loading(&mut app);
    assert!(
        new_effects.is_empty(),
        "reopening reuses the in-flight build instead of scanning again"
    );
    assert!(app.search.as_ref().unwrap().body_pending);

    // A snapshot for an unrelated request id must not mark the view ready.
    app.update(Msg::SearchLoaded {
        snapshot: Snapshot::scan(dir.path()),
        request_id: old_id.wrapping_add(1),
    });
    assert!(app.search.as_ref().unwrap().body_pending);

    app.update(Msg::SearchLoaded {
        snapshot: Snapshot::scan(dir.path()),
        request_id: old_id,
    });
    assert!(!app.search.as_ref().unwrap().body_pending);
}

#[test]
fn eager_search_index_is_retained_across_opens_and_updated_incrementally() {
    let dir = vault(&[
        ("alpha.md", "# Alpha\n\nfirst body needle\n"),
        ("beta.md", "# Beta\n\nsecond body needle\n"),
    ]);
    let mut app = app_for(dir.path());

    // Eager startup build: queued once and carries the configured code filter.
    app.start_search_index();
    let effects = app.take_pending_effects();
    let request_id = effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::BuildSearch { request_id, .. } => Some(request_id),
            _ => None,
        })
        .expect("startup queues a search build");
    app.start_search_index();
    assert!(
        app.take_pending_effects().is_empty(),
        "a second eager start does not queue another build"
    );
    app.update(Msg::SearchLoaded {
        snapshot: Snapshot::scan(dir.path()),
        request_id,
    });

    // First open is immediate: no scan, no pending state, full body results.
    assert!(open_search_loading(&mut app).is_empty());
    let search = app.search.as_ref().unwrap();
    assert!(!search.body_pending);
    type_text(&mut app, "needle");
    assert_eq!(app.search.as_ref().unwrap().results.len(), 2);

    // Closing keeps the snapshot and reopening does no work.
    press(&mut app, KeyCode::Esc);
    assert!(app.search_index.is_some());
    assert!(open_search_loading(&mut app).is_empty());
    assert!(!app.search.as_ref().unwrap().body_pending);
    type_text(&mut app, "needle");
    assert_eq!(app.search.as_ref().unwrap().results.len(), 2);
    press(&mut app, KeyCode::Esc);

    // Watcher changes update the retained snapshot while search is closed.
    fs::write(
        dir.path().join("alpha.md"),
        "# Alpha\n\nreplacement token\n",
    )
    .unwrap();
    fs::write(dir.path().join("gamma.md"), "# Gamma\n\nnew note token\n").unwrap();
    app.update(Msg::VaultChanged {
        paths: vec![dir.path().join("alpha.md"), dir.path().join("gamma.md")],
        rescan: false,
    });
    open_search_loading(&mut app);
    type_text(&mut app, "token");
    let results = &app.search.as_ref().unwrap().results;
    assert_eq!(results.len(), 2);
    assert!(results.iter().any(|result| result.path == "alpha.md"));
    assert!(results.iter().any(|result| result.path == "gamma.md"));
    assert!(!results.iter().any(|result| result.path == "beta.md"));
    press(&mut app, KeyCode::Esc);

    // Changes reported while search is open are applied when it closes.
    open_search_loading(&mut app);
    fs::write(
        dir.path().join("beta.md"),
        "# Beta\n\nfresh while-open token\n",
    )
    .unwrap();
    app.update(Msg::VaultChanged {
        paths: vec![dir.path().join("beta.md")],
        rescan: false,
    });
    press(&mut app, KeyCode::Esc);
    open_search_loading(&mut app);
    type_text(&mut app, "while-open");
    let results = &app.search.as_ref().unwrap().results;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].path, "beta.md");
    press(&mut app, KeyCode::Esc);

    // Removing a note drops it without a full rescan.
    fs::remove_file(dir.path().join("gamma.md")).unwrap();
    app.update(Msg::VaultChanged {
        paths: vec![dir.path().join("gamma.md")],
        rescan: false,
    });
    open_search_loading(&mut app);
    type_text(&mut app, "token");
    let results = &app.search.as_ref().unwrap().results;
    assert_eq!(results.len(), 2);
    assert!(!results.iter().any(|result| result.path == "gamma.md"));
    press(&mut app, KeyCode::Esc);

    // A directory change keeps the old snapshot usable and queues a rebuild.
    let effects = app.update(Msg::VaultChanged {
        paths: vec![dir.path().to_path_buf()],
        rescan: false,
    });
    assert!(
        effects
            .iter()
            .any(|effect| matches!(effect, Effect::BuildSearch { .. })),
        "directory reports schedule a background rescan"
    );
    assert!(open_search_loading(&mut app).is_empty());
    assert!(
        !app.search.as_ref().unwrap().body_pending,
        "the retained snapshot stays usable while the rescan runs"
    );
}

#[test]
fn eager_search_index_uses_configured_code_extensions_and_editor_exit_refreshes() {
    let dir = vault(&[
        ("main.rs", "fn code_body() {}\n"),
        ("note.md", "# Note\n\ntext needle\n"),
    ]);
    let filter = CodeExtensions::parse(["rs"]);
    let mut app = app_for_code(dir.path(), &filter);
    app.start_search_index();
    let request_id = app
        .take_pending_effects()
        .into_iter()
        .find_map(|effect| match effect {
            Effect::BuildSearch {
                code, request_id, ..
            } => {
                assert_eq!(code, filter);
                Some(request_id)
            }
            _ => None,
        })
        .expect("startup search build");
    app.update(Msg::SearchLoaded {
        snapshot: Snapshot::scan_with(dir.path(), &filter),
        request_id,
    });

    open_search_loading(&mut app);
    assert!(!app.search.as_ref().unwrap().body_pending);
    type_text(&mut app, "main.rs");
    assert_eq!(app.search.as_ref().unwrap().results.len(), 1);
    assert!(app.search.as_ref().unwrap().results[0].is_code);
    press(&mut app, KeyCode::Esc);

    // Editor exit force-refreshes one file without waiting for the watcher.
    fs::write(dir.path().join("note.md"), "# Note\n\nedited needle\n").unwrap();
    app.apply_editor_exit(&dir.path().join("note.md"));
    open_search_loading(&mut app);
    type_text(&mut app, "edited");
    let results = &app.search.as_ref().unwrap().results;
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].path, "note.md");
}

#[test]
fn slash_opens_search_only_from_the_browser() {
    let dir = vault(&[("note.md", "# Note\n\nbody\n")]);
    let mut app = app_for(dir.path());

    open_search(&mut app);
    assert!(app.search.is_some());

    // Reader: `/` does not open search.
    let mut app = app_for(dir.path());
    press(&mut app, KeyCode::Enter);
    assert!(app.reader.is_some());
    press(&mut app, KeyCode::Char('/'));
    assert!(app.search.is_none());
    assert!(app.reader.is_some());

    // History: `/` does not open search.
    let mut app = app_for(dir.path());
    press(&mut app, KeyCode::Char('t'));
    assert!(app.history.is_some());
    press(&mut app, KeyCode::Char('/'));
    assert!(app.search.is_none());
    assert!(app.history.is_some());

    // Help overlay: `/` is ignored and does not open search.
    let mut app = app_for(dir.path());
    press(&mut app, KeyCode::Char('?'));
    assert!(app.help_visible);
    press(&mut app, KeyCode::Char('/'));
    assert!(app.search.is_none());
    assert!(app.help_visible);

    // Prompt: `/` does not open search.
    let mut app = app_for(dir.path());
    press(&mut app, KeyCode::Char('a'));
    assert!(app.prompt.is_some());
    press(&mut app, KeyCode::Char('/'));
    assert!(app.search.is_none());
    assert!(app.prompt.is_some());

    // Trash confirmation: `/` does not open search.
    let mut app = app_for(dir.path());
    press(&mut app, KeyCode::Char('d'));
    assert!(app.confirm.is_some());
    press(&mut app, KeyCode::Char('/'));
    assert!(app.search.is_none());
    assert!(app.confirm.is_some());
}

#[test]
fn typing_j_k_q_and_other_letters_edits_the_query() {
    let dir = vault(&[
        ("alpha.md", "# Alpha note\n\nfirst alpha\n"),
        ("beta.md", "# Beta note\n\nbeta note note\n"),
        ("gamma.md", "# Gamma note\n\ngamma\n"),
    ]);
    let mut app = app_for(dir.path());
    open_search(&mut app);

    type_text(&mut app, "jkqgtG");
    let search = app.search.as_ref().expect("search stays open");
    assert_eq!(search.query, "jkqgtG");
    assert!(!app.should_quit);
    assert!(app.search.is_some());

    // Cursor editing: Home, Right, Delete, End, Backspace, Left.
    press(&mut app, KeyCode::Home);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 0);
    press(&mut app, KeyCode::Delete);
    assert_eq!(app.search.as_ref().unwrap().query, "kqgtG");
    press(&mut app, KeyCode::End);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 5);
    press(&mut app, KeyCode::Backspace);
    assert_eq!(app.search.as_ref().unwrap().query, "kqgt");
    press(&mut app, KeyCode::Left);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 3);
    press(&mut app, KeyCode::Char('X'));
    assert_eq!(app.search.as_ref().unwrap().query, "kqgXt");

    // Ctrl-C quits even while search is open.
    press_with(&mut app, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(app.should_quit);
}

#[test]
fn macos_and_readline_hotkeys_edit_the_query() {
    let dir = vault(&[("alpha.md", "# Alpha beta gamma\n\nbody\n")]);
    let mut app = app_for(dir.path());
    open_search(&mut app);
    type_text(&mut app, "alpha beta gamma");

    // Cmd+Left/Right move to line edges; Option+Left/Right move by word.
    press_with(&mut app, KeyCode::Left, KeyModifiers::SUPER);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 0);
    press_with(&mut app, KeyCode::Right, KeyModifiers::ALT);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 5);
    press_with(&mut app, KeyCode::Right, KeyModifiers::ALT);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 10);
    press_with(&mut app, KeyCode::Left, KeyModifiers::ALT);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 6);
    press_with(&mut app, KeyCode::Right, KeyModifiers::SUPER);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 16);
    press_with(&mut app, KeyCode::Down, KeyModifiers::SUPER);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 16);
    press_with(&mut app, KeyCode::Char('a'), KeyModifiers::CONTROL);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 0);
    press_with(&mut app, KeyCode::Char('e'), KeyModifiers::CONTROL);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 16);

    // Option+Backspace and Ctrl+W delete words backward.
    press_with(&mut app, KeyCode::Backspace, KeyModifiers::ALT);
    assert_eq!(app.search.as_ref().unwrap().query, "alpha beta ");
    press_with(&mut app, KeyCode::Char('w'), KeyModifiers::CONTROL);
    assert_eq!(app.search.as_ref().unwrap().query, "alpha ");
    press_with(&mut app, KeyCode::Backspace, KeyModifiers::SUPER);
    assert_eq!(app.search.as_ref().unwrap().query, "");

    // Option+Delete / Option+d delete a word forward; Ctrl+K/Cmd+Delete
    // delete to the end of the line.
    type_text(&mut app, "one two three");
    press_with(&mut app, KeyCode::Left, KeyModifiers::SUPER);
    press_with(&mut app, KeyCode::Delete, KeyModifiers::ALT);
    assert_eq!(app.search.as_ref().unwrap().query, " two three");
    press_with(&mut app, KeyCode::Left, KeyModifiers::SUPER);
    press_with(&mut app, KeyCode::Char('f'), KeyModifiers::ALT);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 4);
    press_with(&mut app, KeyCode::Char('k'), KeyModifiers::CONTROL);
    assert_eq!(app.search.as_ref().unwrap().query, " two");
    press_with(&mut app, KeyCode::Delete, KeyModifiers::SUPER);
    assert_eq!(app.search.as_ref().unwrap().query, " two");

    // Cmd+letter does not type into the query.
    press_with(&mut app, KeyCode::Char('z'), KeyModifiers::SUPER);
    assert_eq!(app.search.as_ref().unwrap().query, " two");
}

#[test]
fn query_changes_rescore_reset_cursor_and_escape_closes() {
    let dir = vault(&[
        ("one.md", "# One note\n\nnote note\n"),
        ("two.md", "# Two note\n\nnote\n"),
        ("three.md", "# Three note\n\nnote\n"),
    ]);
    let mut app = app_for(dir.path());
    open_search(&mut app);
    type_text(&mut app, "note");
    let search = app.search.as_ref().expect("search open");
    assert_eq!(search.results.len(), 3);
    assert_eq!(search.position(), (1, 3));
    assert_eq!(search.query, "note");

    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.search.as_ref().unwrap().cursor, 2);
    press(&mut app, KeyCode::Backspace);
    let search = app.search.as_ref().expect("search open");
    assert_eq!(search.query, "not");
    assert_eq!(search.cursor, 0);
    assert_eq!(search.scroll, 0);
    assert_eq!(search.results.len(), 3);

    // Left/Right move the query cursor without resetting the result cursor.
    press(&mut app, KeyCode::Down);
    assert_eq!(app.search.as_ref().unwrap().cursor, 1);
    press(&mut app, KeyCode::Left);
    assert_eq!(app.search.as_ref().unwrap().query_cursor, 2);
    assert_eq!(app.search.as_ref().unwrap().cursor, 1);

    press(&mut app, KeyCode::Esc);
    assert!(app.search.is_none());
}

#[test]
fn escape_restores_browser_state_and_visual_range_commits_on_open() {
    let dir = vault(&[
        ("a.md", "# A\n\nalpha\n"),
        ("b.md", "# B\n\nbeta\n"),
        ("c.md", "# C\n\ngamma\n"),
    ]);
    let mut app = app_for(dir.path());
    let entries = app.entries.clone();
    assert!(entries.len() >= 3);
    app.selection.insert(entries[2].path.clone());
    app.clipboard.entries = vec![entries[2].clone()];
    app.clipboard.cut = true;
    app.cursor = 1;
    app.scroll = 1;
    app.status = Some("kept status".to_owned());
    app.error = Some("kept error".to_owned());
    app.visual = true;
    app.anchor = 0;

    open_search(&mut app);
    // `/` commits the visual range first, preserving existing selections.
    assert!(!app.visual);
    assert!(app.selection.contains(&entries[0].path));
    assert!(app.selection.contains(&entries[1].path));
    assert!(app.selection.contains(&entries[2].path));
    let notes_dir = app.notes_dir.clone();
    let cursor = app.cursor;
    let scroll = app.scroll;
    let selection = app.selection.clone();
    let clipboard_entries = app.clipboard.entries.clone();
    let clipboard_cut = app.clipboard.cut;
    let status = app.status.clone();
    let error = app.error.clone();

    type_text(&mut app, "note");
    press(&mut app, KeyCode::Esc);

    assert!(app.search.is_none());
    assert_eq!(app.notes_dir, notes_dir);
    assert_eq!(app.cursor, cursor);
    assert_eq!(app.scroll, scroll);
    assert_eq!(app.selection, selection);
    assert_eq!(app.clipboard.entries, clipboard_entries);
    assert_eq!(app.clipboard.cut, clipboard_cut);
    assert_eq!(app.status, status);
    assert_eq!(app.error, error);
    assert!(!app.visual);
}

#[test]
fn enter_opens_reader_at_heading_and_body_hit_and_returns_to_browser() {
    let filler: String = (0..40).map(|index| format!("filler {index}\n\n")).collect();
    let heading_source = format!(
        "# Long heading\n\n{filler}## Target heading\n\nafter heading\n\n## Details\n\nfirst\n\n## Details\n\nsecond\n"
    );
    let body_source = format!("# Long body\n\n{filler}unique target line\n\nafter line\n");
    let dir = vault(&[("heading.md", &heading_source), ("body.md", &body_source)]);
    let mut app = app_for(dir.path());
    let original_dir = app.notes_dir.clone();
    let original_cursor = app.cursor;
    let original_scroll = app.scroll;
    // Seed stale reader history to verify search opens with a fresh stack.
    app.reader_history.push(ReaderPosition {
        path: dir.path().join("heading.md"),
        scroll: 5,
    });

    open_search(&mut app);
    type_text(&mut app, "target heading");
    let search = app.search.as_ref().expect("search open");
    assert_eq!(search.results[0].path, "heading.md");
    assert_eq!(search.results[0].snippet.text, "Target heading");
    assert_eq!(search.results[0].snippet.matched, Some(0..14));
    press(&mut app, KeyCode::Enter);
    assert!(app.search.is_none());
    let reader = app.reader.as_ref().expect("reader open");
    assert_eq!(reader.path(), dir.path().join("heading.md"));
    assert!(reader.scroll() > 0, "heading should be scrolled into view");
    assert!(app.reader_history.is_empty());
    assert!(app.reader_forward_history.is_empty());

    // Leaving the reader returns the browser listing unchanged.
    press(&mut app, KeyCode::Char('q'));
    assert!(app.reader.is_none());
    assert_eq!(app.notes_dir, original_dir);
    assert_eq!(app.cursor, original_cursor);
    assert_eq!(app.scroll, original_scroll);

    // Body hit scrolls to the rendered line containing the source line.
    open_search(&mut app);
    type_text(&mut app, "unique target line");
    let search = app.search.as_ref().expect("search open");
    assert_eq!(search.results[0].path, "body.md");
    assert_eq!(search.results[0].snippet.text, "unique target line");
    press(&mut app, KeyCode::Enter);
    let reader = app.reader.as_ref().expect("reader open");
    assert_eq!(reader.path(), dir.path().join("body.md"));
    assert!(
        reader.scroll() > 0,
        "body line should be scrolled into view"
    );
    press(&mut app, KeyCode::Esc);
    assert!(app.reader.is_none());
    assert_eq!(app.notes_dir, original_dir);
    assert_eq!(app.cursor, original_cursor);
    assert_eq!(app.scroll, original_scroll);
}

#[test]
fn enter_opens_title_path_and_description_hits_at_the_top() {
    let filler: String = (0..40).map(|index| format!("filler {index}\n\n")).collect();
    let title_source = format!("# Target title\n\n{filler}target body\n");
    let path_source = format!("# Other path\n\n{filler}target body\n");
    let description_source = format!(
        "---\ndescription: target description\n---\n# Other description\n\n{filler}target body\n"
    );
    let dir = vault(&[
        ("title.md", &title_source),
        ("target.md", &path_source),
        ("description.md", &description_source),
        ("notes.md", "# Notes\n\nnothing here\n"),
    ]);

    for (query, expected) in [
        ("target title", "title.md"),
        ("target.md", "target.md"),
        ("target description", "description.md"),
    ] {
        let mut app = app_for(dir.path());
        open_search(&mut app);
        type_text(&mut app, query);
        let search = app.search.as_ref().expect("search open");
        assert_eq!(search.results[0].path, expected);
        press(&mut app, KeyCode::Enter);
        let reader = app.reader.as_ref().expect("reader open");
        assert_eq!(reader.scroll(), 0, "{expected} should open at the top");
    }
}

#[test]
fn search_renders_header_hint_results_highlight_and_footer() {
    let dir = vault(&[
        (
            "archive/ritual.md",
            "# Ritual notes\n\nthe old witchcraft trial happened here\n",
        ),
        ("other.md", "# Other\n\ndifferent text\n"),
    ]);
    let mut app = app_for(dir.path());
    open_search(&mut app);

    let hint = render_text(&mut app, 80, 24);
    assert!(hint.contains("Naskah"));
    assert!(hint.contains("Search"));
    assert!(hint.contains("type to search titles, paths, filenames and text"));
    assert!(hint.contains("↑/↓ move · PgDn/PgUp page · Enter open · Esc back"));
    assert!(!hint.contains("results"));

    type_text(&mut app, "witchcraft");
    let buffer = render_buffer(&mut app, 80, 24);
    let lines: Vec<String> = buffer
        .content()
        .chunks(80)
        .map(|cells| cells.iter().map(|cell| cell.symbol()).collect())
        .collect();
    assert!(lines[0].contains("Naskah"));
    assert!(lines[0].contains("Search"));
    assert!(lines[0].contains("1 of 1 results"));
    assert!(lines[1].starts_with("/ witchcraft"));
    assert!(lines[2].starts_with('▌'));
    assert!(lines[2].contains("≡"));
    assert!(lines[2].contains("Ritual notes"));
    assert!(lines[2].contains("archive/ritual.md"));
    assert!(lines[2].contains("the old witchcraft trial"));
    assert!(lines[22].starts_with('─'));
    assert!(lines[23].contains("↑/↓ move · PgDn/PgUp page · Enter open · Esc back"));

    let theme = Theme::default();
    // Cursor band starts after the rail.
    let row2 = &buffer.content()[2 * 80..3 * 80];
    assert_eq!(row2[0].symbol(), "▌");
    assert_eq!(row2[1].bg, theme.cursor_bg);
    assert_eq!(row2[2].bg, theme.cursor_bg);

    // The matched substring in the snippet uses the accent style.
    let snippet_col = lines[2].find("witchcraft").expect("match in snippet");
    let snippet_col = lines[2][..snippet_col].chars().count();
    assert_eq!(row2[snippet_col].fg, theme.accent);

    // No-result state.
    for _ in 0.."witchcraft".len() {
        press(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "zzzz");
    let no_results = render_text(&mut app, 80, 24);
    assert!(no_results.contains("no matches \"zzzz\""));
    assert!(no_results.contains("0 of 0 results"));

    // Whitespace-only query is hint state again.
    for _ in 0..4 {
        press(&mut app, KeyCode::Backspace);
    }
    press(&mut app, KeyCode::Char(' '));
    let whitespace = render_text(&mut app, 80, 24);
    assert!(whitespace.contains("type to search titles, paths, filenames and text"));
    assert!(!whitespace.contains("no matches"));
    assert!(!whitespace.contains("results"));
}

#[test]
fn narrow_widths_drop_path_then_snippet_then_truncate_title() {
    let dir = vault(&[(
        "archive/witchcraft.md",
        "# Witchcraft notes\n\nthe old witchcraft trial happened here\n",
    )]);
    let mut app = app_for(dir.path());
    open_search(&mut app);
    type_text(&mut app, "trial");

    let wide = render_lines(&mut app, 80, 24);
    let wide_row = &wide[2];
    assert!(wide_row.contains("Witchcraft notes"));
    assert!(wide_row.contains("archive/witchcraft.md"));
    assert!(wide_row.contains("trial"));

    // The path is metadata and drops before the target snippet.
    let medium = render_lines(&mut app, 50, 24);
    let medium_row = &medium[2];
    assert!(medium_row.contains("Witchcraft notes"));
    assert!(!medium_row.contains("archive/"));
    assert!(medium_row.contains("trial"));

    let narrow = render_lines(&mut app, 28, 24);
    let narrow_row = &narrow[2];
    assert!(narrow_row.contains("Witchcraft notes"));
    assert!(!narrow_row.contains("archive/"));
    assert!(!narrow_row.contains("trial"));

    let tiny = render_lines(&mut app, 14, 24);
    let tiny_row = &tiny[2];
    assert!(tiny_row.contains('…'));
    assert!(!tiny_row.contains("Witchcraft notes"));
    assert!(!tiny_row.contains("archive/"));
}

#[test]
fn title_and_path_matches_are_highlighted() {
    let dir = vault(&[
        ("ritual.md", "# Ritual\n\nfirst body\n"),
        ("archive/ritual.md", "# Ritual notes\n\nplain body\n"),
    ]);
    let mut app = app_for(dir.path());
    open_search(&mut app);
    type_text(&mut app, "ritual");
    let buffer = render_buffer(&mut app, 80, 24);
    let lines: Vec<String> = buffer
        .content()
        .chunks(80)
        .map(|cells| cells.iter().map(|cell| cell.symbol()).collect())
        .collect();
    // The shorter root note ranks first; the archive note sits on the next row.
    let row = &buffer.content()[3 * 80..4 * 80];
    let theme = Theme::default();
    assert!(lines[3].contains("Ritual notes"), "row: {:?}", lines[3]);

    let title_col = lines[3][..lines[3].find("Ritual").expect("title")]
        .chars()
        .count();
    assert_eq!(row[title_col].fg, theme.accent);
    assert_eq!(row[title_col + "Ritual".len()].fg, theme.breadcrumb);

    let path_start = lines[3].find("archive/ritual.md").expect("path");
    let path_col = lines[3][..path_start + "archive/".len()].chars().count();
    assert_eq!(row[path_col].fg, theme.accent);
    assert_eq!(row[path_col - 1].fg, theme.date);
}

#[test]
fn query_row_truncates_from_left_to_keep_the_cursor_visible() {
    let dir = vault(&[("note.md", "# Note\n\nbody\n")]);
    let mut app = app_for(dir.path());
    open_search(&mut app);
    type_text(&mut app, "abcdefghijklmnopqrstuvwxyz1234");

    let buffer = render_buffer(&mut app, 20, 10);
    let row = &buffer.content()[20..40];
    let line: String = row.iter().map(|cell| cell.symbol()).collect();
    assert!(line.starts_with("/ "));
    assert!(line.contains('…'));
    assert!(line.contains("1234"));
    assert!(line.chars().count() <= 20);
    assert!(
        row.iter()
            .any(|cell| cell.modifier.contains(Modifier::REVERSED)),
        "block cursor should remain visible"
    );
}

#[test]
fn tiny_terminals_do_not_panic_while_searching() {
    let dir = vault(&[
        (
            "archive/witchcraft.md",
            "# Witchcraft notes\n\nthe old witchcraft trial happened here\n",
        ),
        ("other.md", "# Other\n\nsomething else\n"),
    ]);
    let mut app = app_for(dir.path());
    open_search(&mut app);
    type_text(&mut app, "witchcraft");

    for height in 1..=6 {
        for width in [1, 2, 3, 4, 5, 8, 12, 16, 23, 24, 30, 40, 55, 56, 80] {
            let buffer = render_buffer(&mut app, width, height);
            assert_eq!(buffer.content().len(), width as usize * height as usize);
        }
    }
}

#[test]
fn help_overlay_lists_search() {
    let dir = vault(&[("note.md", "# Note\n\nbody\n")]);
    let mut app = app_for(dir.path());
    press(&mut app, KeyCode::Char('?'));
    let text = render_text(&mut app, 80, 24);
    assert!(text.contains('/'));
    assert!(text.contains("search"));
}

#[test]
fn code_results_appear_only_after_the_background_scan_and_respect_extensions() {
    let dir = vault(&[
        ("main.rs", "fn code_body_needle() {}\n"),
        ("notes.md", "# Main note\n\nbody\n"),
    ]);
    let filter = CodeExtensions::parse(["rs"]);
    let mut app = app_for_code(dir.path(), &filter);
    app.update(Msg::IndexLoaded {
        index: NoteIndex::scan(dir.path(), true),
        wikilinks: true,
    });

    let effects = open_search_loading(&mut app);
    let (code, request_id) = effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::BuildSearch {
                code, request_id, ..
            } => Some((code, request_id)),
            _ => None,
        })
        .expect("search queues a background scan");
    assert_eq!(
        code, filter,
        "the effect carries the configured code filter"
    );

    // The metadata snapshot has notes only; code results wait for the scan.
    type_text(&mut app, "main.rs");
    assert!(app.search.as_ref().unwrap().results.is_empty());
    assert!(render_text(&mut app, 80, 24).contains("searching vault…"));

    app.update(Msg::SearchLoaded {
        snapshot: Snapshot::scan_with(dir.path(), &code),
        request_id,
    });
    let search = app.search.as_ref().unwrap();
    assert_eq!(search.results.len(), 1);
    let result = &search.results[0];
    assert!(result.is_code);
    assert_eq!(result.path, "main.rs");
    assert_eq!(result.title, "main.rs");
    assert_eq!(
        result.score, 150,
        "exact title match earns the quality bonus"
    );
    assert_eq!(result.best_hit, naskah::search::BestHit::Title);
    assert!(result.snippet.text.is_empty());

    // Code bodies are not searched.
    for _ in 0.."main.rs".len() {
        press(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "code_body_needle");
    assert!(app.search.as_ref().unwrap().results.is_empty());

    // The markdown-only default keeps code files out.
    let mut default_app = app_for(dir.path());
    open_search(&mut default_app);
    type_text(&mut default_app, "main.rs");
    assert!(default_app.search.as_ref().unwrap().results.is_empty());

    // "*" includes visible non-markdown files but still skips hidden ones.
    let dir = vault(&[
        ("main.rs", "fn x() {}\n"),
        ("Makefile", "all:\n"),
        (".secret.rs", "hidden\n"),
    ]);
    let all = CodeExtensions::parse(["*"]);
    let snapshot = Snapshot::scan_with(dir.path(), &all);
    assert!(
        snapshot
            .search("makefile")
            .iter()
            .any(|result| result.title == "Makefile")
    );
    assert!(snapshot.search("secret").is_empty());
}

#[test]
fn excluded_code_extensions_are_not_searchable() {
    let dir = vault(&[
        ("main.rs", "fn main() {}\n"),
        ("main.py", "def main():\n    pass\n"),
        ("main.md", "# Main note\n\nbody\n"),
    ]);
    // The denylist wins over "*", but never hides markdown notes.
    let filter = CodeExtensions::parse_with_exclusions(["*"], [".PY", "md"]);
    let mut app = app_for_code(dir.path(), &filter);

    let (code, request_id) = open_search_loading(&mut app)
        .into_iter()
        .find_map(|effect| match effect {
            Effect::BuildSearch {
                code, request_id, ..
            } => Some((code, request_id)),
            _ => None,
        })
        .expect("search queues a background scan");
    assert_eq!(code, filter, "the effect carries the combined filter");

    app.update(Msg::SearchLoaded {
        snapshot: Snapshot::scan_with(dir.path(), &code),
        request_id,
    });
    type_text(&mut app, "main");

    let results = &app.search.as_ref().unwrap().results;
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .any(|result| result.is_code && result.path == "main.rs")
    );
    assert!(
        results
            .iter()
            .any(|result| !result.is_code && result.path == "main.md")
    );
    assert!(!results.iter().any(|result| result.path == "main.py"));
}

#[test]
fn enter_on_a_code_result_opens_the_code_viewer_and_reports_open_errors() {
    let source: String = (0..60)
        .map(|index| format!("let line_{index} = {index};\n"))
        .collect();
    let dir = vault(&[
        ("main.rs", &source),
        ("note.md", "# Note\n\nbody\n"),
        ("bad.rs", "valid prefix\n"),
    ]);
    // Make one allowed code file unreadable as UTF-8; the filename-only scan
    // still lists it, so Enter surfaces the viewer open error.
    fs::write(dir.path().join("bad.rs"), [0xff, 0xfe, 0x00]).expect("write binary");
    let filter = CodeExtensions::parse(["rs"]);
    let mut app = app_for_code(dir.path(), &filter);
    open_search(&mut app);
    type_text(&mut app, "main.rs");
    assert_eq!(app.search.as_ref().unwrap().results.len(), 1);
    press(&mut app, KeyCode::Enter);
    assert!(app.search.is_none());
    assert!(app.reader.is_none());
    let viewer = app.code_view.as_ref().expect("code viewer open");
    assert_eq!(viewer.path(), dir.path().join("main.rs"));
    assert_eq!(viewer.scroll(), 0, "code results open at the top");

    press(&mut app, KeyCode::Char('q'));
    assert!(app.code_view.is_none());
    open_search(&mut app);
    type_text(&mut app, "bad.rs");
    press(&mut app, KeyCode::Enter);
    assert!(app.code_view.is_none());
    assert!(app.reader.is_none());
    assert!(app.error.is_some(), "the open error is reported");

    // Notes still route to the reader.
    open_search(&mut app);
    type_text(&mut app, "note");
    press(&mut app, KeyCode::Enter);
    assert!(app.reader.is_some());
    assert!(app.code_view.is_none());
}

#[test]
fn code_rows_use_the_code_glyph_with_no_snippet_and_stay_aligned_when_narrow() {
    let dir = vault(&[
        ("program.rs", "fn rust_body() {}\n"),
        ("program.py", "def python_body():\n"),
        ("notes.md", "# Other\n\nunrelated\n"),
    ]);
    let filter = CodeExtensions::parse(["rs", "py"]);
    let mut app = app_for_code(dir.path(), &filter);
    open_search(&mut app);
    type_text(&mut app, "program");

    let lines = render_lines(&mut app, 80, 24);
    assert!(
        lines[2].starts_with("▌</"),
        "cursor code row: {:?}",
        lines[2]
    );
    assert!(
        lines[3].starts_with("</  "),
        "plain code row: {:?}",
        lines[3]
    );
    assert_eq!(lines[2].chars().nth(4), Some('p'));
    assert_eq!(lines[3].chars().nth(4), Some('p'));
    assert!(lines[2].contains("program."));
    assert!(lines[3].contains("program."));
    assert!(!lines[2].contains("rust_body"));
    assert!(!lines[3].contains("python_body"));
    // The filename match in the code title is highlighted.
    let buffer = render_buffer(&mut app, 80, 24);
    let row = &buffer.content()[2 * 80..3 * 80];
    assert_eq!(row[4].fg, Theme::default().accent);

    // Code rows survive tiny and narrow widths without panicking.
    for width in [1, 2, 3, 4, 5, 8, 14, 28, 50, 80] {
        let buffer = render_buffer(&mut app, width, 12);
        assert_eq!(buffer.content().len(), width as usize * 12);
    }
}

#[test]
fn gitignore_filter_hides_ignored_notes_and_code_and_refresh_drops_them() {
    let dir = vault(&[
        (".gitignore", "ignored.md\n*.rs\n!keep.rs\n"),
        ("visible.md", "# Visible\n\nbody\n"),
        ("ignored.md", "# Ignored\n\nsecret\n"),
        ("main.rs", "fn main() {}\n"),
        ("keep.rs", "fn keep() {}\n"),
    ]);
    let root = dir.path();
    let filter = CodeExtensions::parse(["rs"]);

    let unfiltered = Snapshot::scan_with(root, &filter);
    assert!(
        unfiltered
            .search("ignored")
            .iter()
            .any(|result| result.path == "ignored.md")
    );
    assert!(
        unfiltered
            .search("main.rs")
            .iter()
            .any(|result| result.path == "main.rs")
    );

    let filtered = Snapshot::scan_filtered(root, &filter, true);
    assert!(
        filtered
            .search("visible")
            .iter()
            .any(|result| result.path == "visible.md")
    );
    assert!(
        filtered
            .search("ignored")
            .iter()
            .all(|result| result.path != "ignored.md")
    );
    assert!(filtered.search("main.rs").is_empty());
    assert!(
        filtered
            .search("keep.rs")
            .iter()
            .any(|result| result.path == "keep.rs")
    );

    let mut refreshed = unfiltered;
    refreshed.refresh_path_filtered(root, &root.join("ignored.md"), &filter, true);
    assert!(
        refreshed
            .search("ignored")
            .iter()
            .all(|result| result.path != "ignored.md")
    );
}
