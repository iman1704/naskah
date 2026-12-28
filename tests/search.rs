use std::fs;
use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use naskah::app::{App, Msg, ReaderPosition};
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

fn open_search(app: &mut App) {
    press(app, KeyCode::Char('/'));
    assert!(app.search.is_some(), "search should be open");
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
    assert!(hint.contains("type to search titles, paths, headings and text"));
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
    assert!(no_results.contains("no notes match \"zzzz\""));
    assert!(no_results.contains("0 of 0 results"));

    // Whitespace-only query is hint state again.
    for _ in 0..4 {
        press(&mut app, KeyCode::Backspace);
    }
    press(&mut app, KeyCode::Char(' '));
    let whitespace = render_text(&mut app, 80, 24);
    assert!(whitespace.contains("type to search titles, paths, headings and text"));
    assert!(!whitespace.contains("no notes match"));
    assert!(!whitespace.contains("results"));
}

#[test]
fn narrow_widths_drop_snippet_then_path_then_truncate_title() {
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
    assert!(wide_row.contains("witchcraft trial"));

    let medium = render_lines(&mut app, 50, 24);
    let medium_row = &medium[2];
    assert!(medium_row.contains("Witchcraft notes"));
    assert!(medium_row.contains("archive/"));
    assert!(!medium_row.contains("the old witchcraft"));

    let narrow = render_lines(&mut app, 28, 24);
    let narrow_row = &narrow[2];
    assert!(narrow_row.contains("Witchcraft notes"));
    assert!(!narrow_row.contains("archive/"));
    assert!(!narrow_row.contains("the old witchcraft"));

    let tiny = render_lines(&mut app, 14, 24);
    let tiny_row = &tiny[2];
    assert!(tiny_row.contains('…'));
    assert!(!tiny_row.contains("Witchcraft notes"));
    assert!(!tiny_row.contains("archive/"));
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
