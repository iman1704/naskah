use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use chrono::{DateTime, Local, TimeZone};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use naskah::app::{
    App, Effect, HISTORY_CHROME_ROWS, HistoryLine, HistoryState, Msg, subject_column,
};
use naskah::browser::Entry;
use naskah::history::Commit;
use naskah::ui;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

fn entry(name: &str) -> Entry {
    Entry {
        name: name.to_owned(),
        path: PathBuf::from("/notes").join(name),
        is_dir: false,
        modified: Some(SystemTime::now()),
        preview: None,
        children: None,
    }
}

fn commit(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    subject: &str,
    body: Option<&str>,
) -> Commit {
    let date: DateTime<Local> = Local
        .with_ymd_and_hms(year, month, day, hour, minute, 0)
        .single()
        .expect("local date");
    Commit {
        date,
        subject: subject.to_owned(),
        body: body.map(str::to_owned),
    }
}

fn press(app: &mut App, code: KeyCode) -> Vec<Effect> {
    app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)))
}

fn press_key(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> Vec<Effect> {
    app.update(Msg::Key(KeyEvent::new(code, modifiers)))
}

fn app_with_browser_entries() -> App {
    App::new(
        PathBuf::from("/notes"),
        vec![entry("one.md"), entry("two.md"), entry("three.md")],
    )
}

fn open_and_load(app: &mut App, commits: Vec<Commit>) {
    press(app, KeyCode::Char('t'));
    app.update(Msg::HistoryLoaded { commits });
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

fn char_index(line: &str, needle: &str) -> usize {
    let byte = line.find(needle).expect("needle in line");
    line[..byte].chars().count()
}

fn cursor_header_visible(history: &naskah::app::HistoryView) -> bool {
    let lines = history.lines();
    let end = history
        .scroll
        .saturating_add(history.viewport)
        .min(lines.len());
    (history.scroll..end).any(
        |line| matches!(lines[line], HistoryLine::Header { commit } if commit == history.cursor),
    )
}

fn cursor_commit_visible(history: &naskah::app::HistoryView) -> bool {
    let lines = history.lines();
    let end = history
        .scroll
        .saturating_add(history.viewport)
        .min(lines.len());
    (history.scroll..end).any(|line| lines[line].commit() == history.cursor)
}

#[test]
fn t_opens_history_from_the_browser_only() {
    let mut app = app_with_browser_entries();
    app.resize(80, 24);

    let effects = press(&mut app, KeyCode::Char('t'));

    assert!(
        effects.iter().any(|effect| matches!(
            effect,
            Effect::LoadHistory { path } if path == &PathBuf::from("/notes")
        )),
        "{effects:?} should request the history load"
    );
    let history = app.history.as_ref().expect("history open");
    assert_eq!(history.state, HistoryState::Loading);
    assert_eq!(history.cursor, 0);
    assert_eq!(history.scroll, 0);
    assert!(history.expanded.is_empty());

    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("note.md");
    fs::write(&path, "# Note\n").expect("write note");
    let note_entry = Entry {
        name: "note.md".to_owned(),
        path,
        is_dir: false,
        modified: Some(SystemTime::now()),
        preview: None,
        children: None,
    };
    let mut reader_app = App::new(temp.path().to_path_buf(), vec![note_entry]);
    reader_app.resize(80, 24);
    press(&mut reader_app, KeyCode::Enter);
    assert!(reader_app.reader.is_some());

    press(&mut reader_app, KeyCode::Char('t'));

    assert!(reader_app.history.is_none());
    assert!(reader_app.reader.is_some());
}

#[test]
fn closing_history_restores_the_browser_exactly() {
    let mut app = app_with_browser_entries();
    app.resize(80, 10);
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char('y'));
    press(&mut app, KeyCode::Char('v'));
    app.status = Some("kept status".to_owned());
    app.error = Some("kept error".to_owned());
    app.scroll = 0;
    app.visual = true;

    let expected_cursor = app.cursor;
    let expected_selection = app.selection.clone();
    let expected_clipboard = app.clipboard.entries.clone();
    let expected_status = app.status.clone();
    let expected_error = app.error.clone();

    for close in [KeyCode::Char('t'), KeyCode::Esc, KeyCode::Char('q')] {
        let effects = press(&mut app, KeyCode::Char('t'));
        assert!(matches!(effects.as_slice(), [Effect::LoadHistory { .. }]));
        app.update(Msg::HistoryLoaded {
            commits: vec![commit(2026, 12, 22, 3, 6, "A commit", Some("Body"))],
        });
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Enter);

        press(&mut app, close);

        assert!(app.history.is_none());
        assert!(!app.should_quit);
        assert_eq!(app.cursor, expected_cursor);
        assert_eq!(app.scroll, 0);
        assert_eq!(app.selection, expected_selection);
        assert_eq!(app.clipboard.entries, expected_clipboard);
        assert!(app.visual);
        assert_eq!(app.status, expected_status);
        assert_eq!(app.error, expected_error);
        assert_eq!(app.notes_dir, PathBuf::from("/notes"));
    }
}

#[test]
fn reopening_history_starts_a_fresh_collapsed_load() {
    let mut app = app_with_browser_entries();
    app.resize(80, 24);
    open_and_load(
        &mut app,
        vec![
            commit(2026, 12, 22, 3, 6, "Newest", Some("Body")),
            commit(2026, 12, 21, 2, 5, "Older", None),
        ],
    );
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.history.as_ref().expect("history").cursor, 1);
    assert!(!app.history.as_ref().expect("history").expanded.is_empty());

    press(&mut app, KeyCode::Esc);
    let effects = press(&mut app, KeyCode::Char('t'));

    assert!(matches!(effects.as_slice(), [Effect::LoadHistory { .. }]));
    let history = app.history.as_ref().expect("history reloading");
    assert_eq!(history.state, HistoryState::Loading);
    assert_eq!(history.cursor, 0);
    assert_eq!(history.scroll, 0);
    assert!(history.expanded.is_empty());
}

#[test]
fn ctrl_c_quits_from_history_while_q_closes() {
    let mut app = app_with_browser_entries();
    app.resize(80, 24);
    press(&mut app, KeyCode::Char('t'));
    press(&mut app, KeyCode::Char('q'));
    assert!(app.history.is_none());
    assert!(!app.should_quit);

    press(&mut app, KeyCode::Char('t'));
    press_key(&mut app, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(app.should_quit);
}

#[test]
fn history_navigation_and_expansion_keys_behave() {
    let mut app = app_with_browser_entries();
    app.resize(80, 24);
    open_and_load(
        &mut app,
        vec![
            commit(2026, 12, 22, 3, 6, "Newest", Some("Body")),
            commit(2026, 12, 21, 2, 5, "Middle", None),
            commit(2026, 12, 20, 1, 4, "Oldest", Some("Older body")),
        ],
    );

    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.history.as_ref().expect("history").cursor, 2);
    press(&mut app, KeyCode::Char('k'));
    assert_eq!(app.history.as_ref().expect("history").cursor, 1);
    press(&mut app, KeyCode::Down);
    assert_eq!(app.history.as_ref().expect("history").cursor, 2);
    press(&mut app, KeyCode::Up);
    assert_eq!(app.history.as_ref().expect("history").cursor, 1);
    press(&mut app, KeyCode::Char('G'));
    assert_eq!(app.history.as_ref().expect("history").cursor, 2);
    press(&mut app, KeyCode::Home);
    assert_eq!(app.history.as_ref().expect("history").cursor, 0);
    press(&mut app, KeyCode::End);
    assert_eq!(app.history.as_ref().expect("history").cursor, 2);
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(app.history.as_ref().expect("history").cursor, 0);

    press(&mut app, KeyCode::Enter);
    assert!(app.history.as_ref().expect("history").expanded.contains(&0));
    press(&mut app, KeyCode::Char(' '));
    assert!(app.history.as_ref().expect("history").expanded.is_empty());
    press(&mut app, KeyCode::Right);
    assert!(app.history.as_ref().expect("history").expanded.contains(&0));
    press(&mut app, KeyCode::Left);
    assert!(app.history.as_ref().expect("history").expanded.is_empty());
    press(&mut app, KeyCode::Char('l'));
    press(&mut app, KeyCode::Char('h'));
    assert!(app.history.as_ref().expect("history").expanded.is_empty());

    press(&mut app, KeyCode::Char('j'));
    for key in [
        KeyCode::Enter,
        KeyCode::Char(' '),
        KeyCode::Right,
        KeyCode::Char('l'),
        KeyCode::Left,
        KeyCode::Char('h'),
    ] {
        press(&mut app, key);
    }
    assert!(app.history.as_ref().expect("history").expanded.is_empty());

    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('l'));
    assert!(app.history.as_ref().expect("history").expanded.contains(&2));
    press(&mut app, KeyCode::Char('k'));
    press(&mut app, KeyCode::Char('k'));
    press(&mut app, KeyCode::Enter);
    let expanded = &app.history.as_ref().expect("history").expanded;
    assert!(expanded.contains(&0));
    assert!(expanded.contains(&2));
    press(&mut app, KeyCode::Char('h'));
    let expanded = &app.history.as_ref().expect("history").expanded;
    assert!(!expanded.contains(&0));
    assert!(expanded.contains(&2));

    for key in [
        KeyCode::Char('?'),
        KeyCode::Char('a'),
        KeyCode::Char('A'),
        KeyCode::Char('R'),
        KeyCode::Char('d'),
        KeyCode::Char('e'),
        KeyCode::Char('y'),
        KeyCode::Char('x'),
        KeyCode::Char('p'),
        KeyCode::Char('v'),
    ] {
        press(&mut app, key);
        assert!(app.history.is_some());
        assert!(app.prompt.is_none());
        assert!(app.confirm.is_none());
        assert!(app.reader.is_none());
        assert!(app.selection.is_empty());
        assert!(app.error.is_none());
    }
}

#[test]
fn history_scrolls_in_rendered_lines_and_keeps_the_cursor_visible() {
    let mut app = app_with_browser_entries();
    let commits = (0..5)
        .map(|index| commit(2026, 12, 22 - index, 3, 6, &format!("Commit {index}"), None))
        .collect();
    app.resize(80, 6);
    open_and_load(&mut app, commits);
    assert_eq!(app.history.as_ref().expect("history").viewport, 3);

    press(&mut app, KeyCode::PageDown);
    assert_eq!(app.history.as_ref().expect("history").cursor, 3);
    assert!(cursor_header_visible(
        app.history.as_ref().expect("history")
    ));
    press(&mut app, KeyCode::PageDown);
    assert_eq!(app.history.as_ref().expect("history").cursor, 4);
    assert!(cursor_header_visible(
        app.history.as_ref().expect("history")
    ));
    press(&mut app, KeyCode::PageUp);
    assert_eq!(app.history.as_ref().expect("history").cursor, 1);
    assert!(cursor_header_visible(
        app.history.as_ref().expect("history")
    ));
    press(&mut app, KeyCode::Char('G'));
    assert_eq!(app.history.as_ref().expect("history").cursor, 4);
    assert!(cursor_header_visible(
        app.history.as_ref().expect("history")
    ));
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(app.history.as_ref().expect("history").cursor, 0);
    assert_eq!(app.history.as_ref().expect("history").scroll, 0);

    let long_body = "wrapped body text ".repeat(20);
    let mut body_app = app_with_browser_entries();
    body_app.resize(30, 6);
    open_and_load(
        &mut body_app,
        vec![
            commit(2026, 12, 22, 3, 6, "First", Some(long_body.trim())),
            commit(2026, 12, 21, 2, 5, "Second", None),
            commit(2026, 12, 20, 1, 4, "Third", None),
        ],
    );
    press(&mut body_app, KeyCode::Enter);
    let before = body_app.history.as_ref().expect("history").scroll;
    press(&mut body_app, KeyCode::PageDown);
    let history = body_app.history.as_ref().expect("history");
    assert!(history.scroll > before);
    assert_eq!(history.cursor, 0);
    assert!(cursor_commit_visible(history));
    for _ in 0..20 {
        press(&mut body_app, KeyCode::PageDown);
        assert!(cursor_commit_visible(
            body_app.history.as_ref().expect("history")
        ));
    }
    assert_eq!(body_app.history.as_ref().expect("history").cursor, 2);

    body_app.history.as_mut().expect("history").cursor = 0;
    body_app.history.as_mut().expect("history").scroll = 6;
    press(&mut body_app, KeyCode::Char('h'));
    let history = body_app.history.as_ref().expect("history");
    assert!(history.expanded.is_empty());
    assert!(cursor_header_visible(history));

    body_app.update(Msg::Resize {
        width: 20,
        height: 5,
    });
    let history = body_app.history.as_ref().expect("history");
    assert_eq!(history.viewport, 2);
    assert!(cursor_header_visible(history));
}

#[test]
fn history_states_and_results_after_close_are_safe() {
    let mut app = app_with_browser_entries();
    app.resize(80, 24);
    press(&mut app, KeyCode::Char('t'));
    assert!(app.history.as_ref().expect("history").is_loading());

    app.update(Msg::HistoryLoaded {
        commits: Vec::new(),
    });
    assert_eq!(
        app.history.as_ref().expect("history").state,
        HistoryState::Empty
    );
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::PageDown);
    press(&mut app, KeyCode::Enter);

    app.update(Msg::HistoryLoadFailed {
        error: "not a git repository".to_owned(),
    });
    assert_eq!(
        app.history.as_ref().expect("history").state,
        HistoryState::Error("not a git repository".to_owned())
    );

    press(&mut app, KeyCode::Esc);
    assert!(app.history.is_none());
    app.update(Msg::HistoryLoaded {
        commits: vec![commit(2026, 12, 22, 3, 6, "Late", None)],
    });
    assert!(app.history.is_none());
    press(&mut app, KeyCode::Char('a'));
    assert!(app.prompt.is_some());
}

#[test]
fn history_screen_renders_header_rows_and_no_browser_chrome() {
    let mut app = app_with_browser_entries();
    app.resize(80, 24);
    open_and_load(
        &mut app,
        vec![
            commit(
                2026,
                12,
                22,
                3,
                6,
                "Newest subject",
                Some("Body one\n\nBody two"),
            ),
            commit(2026, 12, 21, 2, 5, "Older subject", None),
        ],
    );

    let lines = render_lines(&mut app, 80, 24);
    let text = lines.join("\n");

    assert!(lines[0].contains("Naskah"), "{:?}", lines[0]);
    assert!(lines[0].contains("History"), "{:?}", lines[0]);
    assert!(lines[0].contains("/notes"), "{:?}", lines[0]);
    assert!(lines[0].contains("1 of 2"), "{:?}", lines[0]);
    assert!(lines[1].starts_with("▌● "), "{:?}", lines[1]);
    assert!(lines[1].contains("2026-12-22 03:06"), "{:?}", lines[1]);
    assert!(lines[1].contains('▸'), "{:?}", lines[1]);
    assert!(lines[1].contains("Newest subject"), "{:?}", lines[1]);
    assert!(lines[2].starts_with(" ● "), "{:?}", lines[2]);
    assert!(lines[2].contains("2026-12-21 02:05"), "{:?}", lines[2]);
    assert!(!lines[2].contains('▸'), "{:?}", lines[2]);
    assert!(lines[2].contains("Older subject"), "{:?}", lines[2]);
    assert!(!text.contains("Body one"));
    assert!(!text.contains("Enter to read"));
    assert!(!text.contains("? help"));
    assert_eq!(lines[22].trim_end(), "─".repeat(80));
    assert!(lines[23].contains("j/k"));
    assert!(lines[23].contains("enter"));
    assert!(lines[23].contains("t/esc/q"));

    press(&mut app, KeyCode::Char('j'));
    let lines = render_lines(&mut app, 80, 24);
    assert!(lines[0].contains("2 of 2"), "{:?}", lines[0]);
}

#[test]
fn expanding_shows_indented_wrapped_bodies_and_preserves_blank_lines() {
    let mut app = app_with_browser_entries();
    app.resize(80, 24);
    open_and_load(
        &mut app,
        vec![
            commit(2026, 12, 22, 3, 6, "First", Some("Body one\n\nBody two")),
            commit(2026, 12, 21, 2, 5, "Second", None),
        ],
    );

    press(&mut app, KeyCode::Enter);
    let lines = render_lines(&mut app, 80, 24);
    assert!(lines[1].contains('▾'), "{:?}", lines[1]);
    assert!(lines[1].contains("First"));
    assert!(lines[2].starts_with(" │"), "{:?}", lines[2]);
    assert_eq!(char_index(&lines[2], "Body one"), subject_column(80));
    assert_eq!(lines[3].trim_end(), " │");
    assert_eq!(char_index(&lines[4], "Body two"), subject_column(80));
    assert!(lines[5].contains("Second"), "{:?}", lines[5]);
    assert!(!lines[5].contains('▸'));

    let mut narrow = app_with_browser_entries();
    narrow.resize(24, 24);
    open_and_load(
        &mut narrow,
        vec![commit(
            2026,
            12,
            22,
            3,
            6,
            "Wrap",
            Some("alpha beta gamma delta epsilon"),
        )],
    );
    press(&mut narrow, KeyCode::Enter);
    let lines = render_lines(&mut narrow, 24, 24);
    assert!(lines[1].starts_with("▌● "), "{:?}", lines[1]);
    assert!(lines[2].starts_with(" │"), "{:?}", lines[2]);
    assert_eq!(
        char_index(&lines[2], "alpha beta gamma"),
        subject_column(24)
    );
    assert_eq!(char_index(&lines[3], "delta epsilon"), subject_column(24));
}

#[test]
fn history_layout_shortens_then_drops_the_date_before_truncating() {
    let mut app = app_with_browser_entries();
    app.resize(80, 24);
    open_and_load(
        &mut app,
        vec![commit(2026, 12, 22, 3, 6, "Short subject", None)],
    );

    let wide = render_lines(&mut app, 80, 24);
    assert!(wide[1].contains("2026-12-22 03:06"), "{:?}", wide[1]);
    assert!(wide[1].contains("Short subject"), "{:?}", wide[1]);

    let medium = render_lines(&mut app, 40, 24);
    assert!(medium[1].contains("2026-12-22"), "{:?}", medium[1]);
    assert!(!medium[1].contains("03:06"), "{:?}", medium[1]);
    assert!(medium[1].contains("Short subject"), "{:?}", medium[1]);

    let narrow = render_lines(&mut app, 28, 24);
    assert!(!narrow[1].contains("2026-12-22"), "{:?}", narrow[1]);
    assert!(narrow[1].contains("Short subject"), "{:?}", narrow[1]);

    let mut long = app_with_browser_entries();
    long.resize(20, 24);
    open_and_load(
        &mut long,
        vec![commit(
            2026,
            12,
            22,
            3,
            6,
            "A very long commit subject that must truncate",
            None,
        )],
    );
    let lines = render_lines(&mut long, 20, 24);
    assert!(!lines[1].contains("2026-12-22"), "{:?}", lines[1]);
    assert!(lines[1].contains('…'), "{:?}", lines[1]);
}

#[test]
fn history_renders_loading_empty_and_error_states() {
    let mut app = app_with_browser_entries();
    app.resize(80, 24);
    press(&mut app, KeyCode::Char('t'));

    let text = render_text(&mut app, 80, 24);
    assert!(text.contains("loading history…"), "{text}");
    assert!(text.contains("History"), "{text}");
    assert!(text.contains("0 of 0"), "{text}");
    assert!(text.contains("t/esc/q"), "{text}");
    assert!(!text.contains("NOTES"), "{text}");

    app.update(Msg::HistoryLoaded {
        commits: Vec::new(),
    });
    let text = render_text(&mut app, 80, 24);
    assert!(text.contains("no commits touch this vault"), "{text}");
    assert!(text.contains("t/esc/q"), "{text}");

    app.update(Msg::HistoryLoadFailed {
        error: "not a git repository".to_owned(),
    });
    let text = render_text(&mut app, 80, 24);
    assert!(text.contains("! not a git repository"), "{text}");
    assert!(text.contains("t/esc/q"), "{text}");
}

#[test]
fn history_renders_at_tiny_sizes_without_panicking() {
    let mut app = app_with_browser_entries();
    app.resize(80, 24);
    open_and_load(
        &mut app,
        vec![
            commit(
                2026,
                12,
                22,
                3,
                6,
                "A long subject for tiny terminals",
                Some("A long body that wraps many times in small terminals"),
            ),
            commit(2026, 12, 21, 2, 5, "Another subject", None),
        ],
    );
    press(&mut app, KeyCode::Enter);

    for width in [1, 2, 3, 4, 5, 8, 16, 23, 24, 30, 40] {
        for height in 1..=6 {
            let _ = render_text(&mut app, width, height);
        }
    }
    assert_eq!(
        app.history.as_ref().expect("history").viewport,
        6 - HISTORY_CHROME_ROWS as usize
    );
}

#[test]
fn history_uses_the_active_theme_tokens() {
    use ratatui::style::Color;

    let mut app = app_with_browser_entries();
    app.resize(80, 24);
    open_and_load(
        &mut app,
        vec![commit(2026, 12, 22, 3, 6, "Themed commit", None)],
    );
    app.theme.accent = Color::Rgb(0x11, 0x22, 0x33);
    app.theme.cursor_bg = Color::Rgb(0x44, 0x55, 0x66);
    app.theme.cursor_fg = Color::Rgb(0x77, 0x88, 0x99);

    let buffer = render_buffer(&mut app, 80, 24);
    assert_eq!(
        buffer.cell((0, 0)).expect("brand cell").fg,
        Color::Rgb(0x11, 0x22, 0x33)
    );
    let row = &buffer.content()[80..160];
    let text: String = row.iter().map(|cell| cell.symbol()).collect();
    let subject = text.find("Themed commit").expect("subject");
    assert_eq!(row[subject].fg, Color::Rgb(0x77, 0x88, 0x99));
    assert_eq!(row[subject].bg, Color::Rgb(0x44, 0x55, 0x66));
}
