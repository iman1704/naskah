use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use naskah::app::{App, Effect, Msg};
use naskah::browser::{self, CodeExtensions};
use naskah::note_meta;
use naskah::ui;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

fn press(app: &mut App, code: KeyCode) {
    app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

fn app_for(dir: &Path, filter: &CodeExtensions) -> App {
    let entries = browser::list_with(dir, filter).expect("list with code");
    let mut app = App::new(dir.to_path_buf(), entries);
    app.code_extensions = filter.clone();
    app.update(Msg::Resize {
        width: 60,
        height: 10,
    });
    app
}

fn select(app: &mut App, name: &str) {
    app.cursor = app
        .entries
        .iter()
        .position(|entry| entry.name == name)
        .expect("entry exists");
}

fn render_lines(app: &mut App, width: u16, height: u16) -> Vec<String> {
    let effects = app.update(Msg::Resize { width, height });
    for effect in effects {
        if let Effect::LoadNoteMeta { paths } = effect {
            let loaded = paths
                .iter()
                .map(|path| {
                    let meta = std::fs::read_to_string(path)
                        .ok()
                        .map(|text| note_meta::parse(&text));
                    (path.clone(), meta)
                })
                .collect::<Vec<_>>();
            app.update(Msg::NoteMetaLoaded(loaded));
        }
    }
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| ui::draw(frame, app))
        .expect("draw frame");
    terminal
        .backend()
        .buffer()
        .content()
        .chunks(width as usize)
        .map(|cells| cells.iter().map(|cell| cell.symbol()).collect())
        .collect()
}

fn render(app: &mut App, width: u16, height: u16) -> String {
    render_lines(app, width, height).join("")
}

/// Open the fixture's `main.py` in the existing 60x10 app (7 code rows).
fn open_code_app(app: &mut App) {
    select(app, "main.py");
    press(app, KeyCode::Enter);
    assert!(app.code_view.is_some());
}

fn scroll(app: &App) -> usize {
    app.code_view.as_ref().expect("viewer open").scroll()
}

fn press_digit(app: &mut App, digit: char) {
    assert!(digit.is_ascii_digit());
    press(app, KeyCode::Char(digit));
}

/// Type a go-to-line number (one digit per key) and confirm with lowercase
/// `g` — the only key that sets the transient gutter highlight.
fn go_to_line(app: &mut App, digits: &str) {
    for digit in digits.chars() {
        press_digit(app, digit);
    }
    press(app, KeyCode::Char('g'));
}

fn any_key(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
    app.update(Msg::Key(KeyEvent::new(code, modifiers)));
}

fn bump_mtime(path: &Path, seconds: u64) {
    let before = fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open for mtime");
    file.set_modified(before + Duration::from_secs(seconds))
        .expect("set mtime");
}

#[test]
fn enter_dispatches_notes_to_the_reader_and_code_to_the_viewer() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("a.md"), "# Note\n").expect("write note");
    fs::write(dir.join("main.py"), "print('hi')\n").expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);

    select(&mut app, "main.py");
    press(&mut app, KeyCode::Enter);
    assert!(app.reader.is_none());
    let viewer = app.code_view.as_ref().expect("code viewer open");
    assert_eq!(viewer.path(), dir.join("main.py"));

    press(&mut app, KeyCode::Char('q'));
    assert!(app.code_view.is_none());
    assert_eq!(app.entries[app.cursor].name, "main.py");

    select(&mut app, "a.md");
    press(&mut app, KeyCode::Enter);
    assert!(app.reader.is_some());
    assert!(app.code_view.is_none());
}

#[test]
fn cursor_moves_through_notes_before_code_in_display_order() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("note1.md"), "# One\n").expect("write note");
    // Alphabetically before the first note; must still come after every note.
    fs::write(dir.join("aaa.py"), "print('hi')\n").expect("write code");
    fs::write(dir.join("note2.md"), "# Two\n").expect("write note");
    fs::write(dir.join("code2.py"), "print('hi')\n").expect("write code");
    fs::write(dir.join("note3.md"), "# Three\n").expect("write note");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);

    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.entries[app.cursor].name, "note2.md");
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.entries[app.cursor].name, "note3.md");
    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.entries[app.cursor].name, "aaa.py");
    press(&mut app, KeyCode::Char('k'));
    assert_eq!(app.entries[app.cursor].name, "note3.md");
}

#[test]
fn code_viewer_keys_scroll_edit_and_return_without_history_or_links() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    app.update(Msg::Resize {
        width: 60,
        height: 10,
    });
    select(&mut app, "main.py");
    press(&mut app, KeyCode::Enter);

    press(&mut app, KeyCode::Char('j'));
    assert_eq!(app.code_view.as_ref().expect("viewer").scroll(), 1);
    press(&mut app, KeyCode::Char('k'));
    assert_eq!(app.code_view.as_ref().expect("viewer").scroll(), 0);
    press(&mut app, KeyCode::PageDown);
    assert_eq!(app.code_view.as_ref().expect("viewer").scroll(), 7);
    press(&mut app, KeyCode::PageUp);
    assert_eq!(app.code_view.as_ref().expect("viewer").scroll(), 0);
    press(&mut app, KeyCode::Char('G'));
    assert_eq!(app.code_view.as_ref().expect("viewer").scroll(), 33);
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(app.code_view.as_ref().expect("viewer").scroll(), 0);

    // A plain digit now starts a pending go-to-line number; `t` cancels it
    // without running an action, and the reader link entry stays untouched.
    press(&mut app, KeyCode::Char('1'));
    assert_eq!(app.code_line_entry.as_deref(), Some("1"));
    press(&mut app, KeyCode::Char('t'));
    assert!(app.code_line_entry.is_none());
    assert_eq!(app.code_view.as_ref().expect("viewer").scroll(), 0);
    assert!(app.link_entry.is_none());
    assert!(app.history.is_none());
    assert!(app.reader_history.is_empty());

    let effects = app.update(Msg::Key(KeyEvent::new(
        KeyCode::Char('e'),
        KeyModifiers::NONE,
    )));
    assert_eq!(
        effects,
        vec![Effect::OpenEditor {
            path: dir.join("main.py")
        }]
    );

    press(&mut app, KeyCode::Char('h'));
    assert!(app.code_view.is_none());
    assert_eq!(app.entries[app.cursor].name, "main.py");
    assert!(app.reader_history.is_empty());
}

#[test]
fn binary_invalid_and_unreadable_code_files_fail_in_the_browser_row() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("note.md"), "# Note\n").expect("write note");
    fs::write(dir.join("binary.txt"), b"abc\0def").expect("write binary");
    fs::write(dir.join("invalid.txt"), [0xff, 0xfe, 0x00, 0x01]).expect("write invalid");
    let filter = CodeExtensions::parse(["txt"]);
    let mut app = app_for(dir, &filter);

    for name in ["binary.txt", "invalid.txt"] {
        select(&mut app, name);
        let cursor = app.cursor;
        let count = app.entries.len();
        press(&mut app, KeyCode::Enter);

        assert!(app.code_view.is_none(), "{name} should not open");
        assert!(app.reader.is_none());
        assert!(
            app.error
                .as_deref()
                .is_some_and(|error| error.contains("not UTF-8 text")),
            "unexpected error for {name}: {:?}",
            app.error
        );
        assert_eq!(app.cursor, cursor);
        assert_eq!(app.entries.len(), count);
    }
}

#[test]
fn code_reload_on_save_and_editor_exit_preserves_scroll_and_keeps_index_clean() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let path = dir.join("main.py");
    let write = |prefix: &str| {
        let code: String = (1..=30).map(|n| format!("{prefix} {n}\n")).collect();
        fs::write(&path, code).expect("write code");
    };
    write("line");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    app.update(Msg::Resize {
        width: 60,
        height: 10,
    });
    select(&mut app, "main.py");
    press(&mut app, KeyCode::Enter);
    for _ in 0..5 {
        press(&mut app, KeyCode::Char('j'));
    }
    assert_eq!(app.code_view.as_ref().expect("viewer").scroll(), 5);

    write("saved");
    bump_mtime(&path, 2);
    app.apply_note_changed(&path);
    let line_text = |viewer: &naskah::code::CodeViewer, index: usize| {
        viewer.lines()[index]
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect::<String>()
    };
    let viewer = app.code_view.as_ref().expect("viewer stays open");
    assert_eq!(viewer.scroll(), 5);
    assert!(
        line_text(viewer, 5).contains("saved 6"),
        "{}",
        line_text(viewer, 5)
    );
    assert!(app.error.is_none());

    write("edited");
    bump_mtime(&path, 4);
    app.apply_editor_exit(&path);
    let viewer = app.code_view.as_ref().expect("viewer stays open");
    assert_eq!(viewer.scroll(), 5);
    assert!(
        line_text(viewer, 5).contains("edited 6"),
        "{}",
        line_text(viewer, 5)
    );
    assert!(
        app.index.outlinks(&path).is_none(),
        "a code file must not enter the link index"
    );
    assert!(app.reader_history.is_empty());
}

#[test]
fn a_failed_code_reload_keeps_the_last_good_content_and_shows_the_error() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let path = dir.join("main.txt");
    fs::write(&path, "good line\n").expect("write code");
    let filter = CodeExtensions::parse(["txt"]);
    let mut app = app_for(dir, &filter);
    select(&mut app, "main.txt");
    press(&mut app, KeyCode::Enter);

    fs::write(&path, [0xff, 0xfe]).expect("corrupt");
    bump_mtime(&path, 2);
    app.apply_note_changed(&path);

    let viewer = app.code_view.as_ref().expect("viewer stays open");
    assert_eq!(viewer.lines()[0].spans[0].content, "good line");
    assert!(
        app.error
            .as_deref()
            .is_some_and(|error| error.contains("not UTF-8 text"))
    );
}

#[test]
fn files_section_has_total_count_and_notes_precede_grouped_code() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("alpha.md"), "# Alpha\n").expect("write alpha");
    fs::write(dir.join("beta.md"), "# Beta\n").expect("write beta");
    fs::write(dir.join("main.py"), "print('hi')\n").expect("write code");
    fs::write(dir.join("lib.rs"), "fn main() {}\n").expect("write rust");
    let filter = CodeExtensions::parse(["py", "rs"]);
    let mut app = app_for(dir, &filter);
    let note_path = dir.join("alpha.md");
    let code_path = dir.join("main.py");
    let meta_text = "---\ndescription: note description\n---\n\nword one two three\n";
    app.update(Msg::NoteMetaLoaded(vec![
        (note_path, Some(note_meta::parse(meta_text))),
        (code_path, Some(note_meta::parse(meta_text))),
    ]));

    let lines = render_lines(&mut app, 90, 24);
    let text = lines.join("");

    assert!(text.contains("FILES 4"), "{text}");
    assert!(!text.contains("NOTES"), "{text}");
    assert!(!text.contains("CODE"), "{text}");
    assert!(text.contains("main.py"));
    assert!(text.contains("lib.rs"));
    assert!(text.contains("</"));
    assert_eq!(
        text.matches("note description").count(),
        1,
        "only the markdown note shows its description"
    );

    let position = |needle: &str| {
        lines
            .iter()
            .position(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("missing row containing {needle}"))
    };
    assert!(position("alpha") < position("beta"));
    assert!(position("beta") < position("main.py"));
    assert!(position("main.py") < position("lib.rs"));

    let code_row = lines
        .iter()
        .find(|line| line.contains("main.py"))
        .expect("code row");
    assert!(code_row.contains("</"));
    assert!(!code_row.contains("words"));
    assert!(!code_row.contains("note description"));
    assert!(!code_row.contains("min read"));
}

#[test]
fn notes_section_is_kept_when_no_code_files_are_visible() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("note.md"), "# Note\n").expect("write note");
    fs::write(dir.join("ignored.rs"), "fn main() {}\n").expect("write rust");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);

    let text = render_lines(&mut app, 90, 24).join("");

    assert!(text.contains("NOTES 1"), "{text}");
    assert!(!text.contains("FILES"), "{text}");
}

#[test]
fn code_viewer_renders_full_width_clips_long_lines_and_survives_tiny_terminals() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let lines = format!(
        "first\n\tsecond\n{}\nlast\nline5\nline6\nline7\nline8\nline9\nline10\n",
        "X".repeat(120)
    );
    fs::write(dir.join("long.txt"), lines).expect("write code");
    let filter = CodeExtensions::parse(["txt"]);
    let mut app = app_for(dir, &filter);
    select(&mut app, "long.txt");
    press(&mut app, KeyCode::Enter);
    app.code_line_numbers = false;

    let narrow = render_lines(&mut app, 24, 8);
    assert_eq!(narrow.len(), 8);
    assert_eq!(narrow[0].chars().count(), 24);
    assert!(narrow[0].contains("Naskah"));
    assert!(narrow[1].contains("first"));
    assert!(narrow[2].contains("second"));
    assert!(narrow[2].contains("    second"));
    assert!(narrow[3].contains("XXXX"));
    assert!(!narrow[3].contains("last"));
    assert!(narrow[4].contains("last"));
    assert!(narrow[6].contains("─"));
    assert!(narrow[7].contains("j/k"));
    assert!(narrow.iter().any(|line| line.contains("0%")));

    for (width, height) in [(1, 1), (2, 2), (3, 3), (4, 4), (8, 5)] {
        let rendered = render_lines(&mut app, width, height);
        assert_eq!(rendered.len(), height as usize);
        assert!(
            rendered
                .iter()
                .all(|line| line.chars().count() == width as usize)
        );
    }
}

#[test]
fn code_go_to_line_centers_offscreen_and_ignores_visible_targets() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);

    // 120g: offscreen target is centered (7 rows shown: 117..=123).
    for digit in ['1', '2', '0'] {
        press_digit(&mut app, digit);
    }
    assert_eq!(app.code_line_entry.as_deref(), Some("120"));
    press(&mut app, KeyCode::Char('g'));
    assert!(app.code_line_entry.is_none());
    assert_eq!(scroll(&app), 116);
    assert_eq!(
        app.code_view.as_ref().expect("viewer").visible_line_range(),
        Some((117, 123))
    );

    // 121g: already visible, so the viewport does not move.
    for digit in ['1', '2', '1'] {
        press_digit(&mut app, digit);
    }
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(scroll(&app), 116);

    // 0g goes to the top; leading zeros still parse.
    press_digit(&mut app, '0');
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(scroll(&app), 0);
    for digit in ['0', '0', '1', '2'] {
        press_digit(&mut app, digit);
    }
    assert_eq!(app.code_line_entry.as_deref(), Some("0012"));
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(scroll(&app), 8);
}

#[test]
fn code_go_to_line_out_of_range_and_overflow_go_to_the_bottom() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);

    for digit in ['9', '9', '9'] {
        press_digit(&mut app, digit);
    }
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(scroll(&app), 193);

    press(&mut app, KeyCode::Char('g'));
    assert_eq!(scroll(&app), 0);

    // A number too large for usize saturates to the bottom, without error.
    for _ in 0..30 {
        press_digit(&mut app, '9');
    }
    press(&mut app, KeyCode::Char('g'));
    assert!(app.code_line_entry.is_none());
    assert!(app.error.is_none());
    assert_eq!(scroll(&app), 193);

    // <n>G always goes to the bottom, whatever the number.
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(scroll(&app), 0);
    press_digit(&mut app, '2');
    press(&mut app, KeyCode::Char('G'));
    assert!(app.code_line_entry.is_none());
    assert_eq!(scroll(&app), 193);

    // Standalone End/Home still jump.
    press(&mut app, KeyCode::Home);
    assert_eq!(scroll(&app), 0);
    press(&mut app, KeyCode::End);
    assert_eq!(scroll(&app), 193);
}

#[test]
fn code_line_entry_backspace_esc_and_unrelated_keys_cancel_without_acting() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);

    // Backspace trims digits and clears the state when empty.
    press_digit(&mut app, '1');
    press_digit(&mut app, '2');
    press(&mut app, KeyCode::Backspace);
    assert_eq!(app.code_line_entry.as_deref(), Some("1"));
    press(&mut app, KeyCode::Backspace);
    assert!(app.code_line_entry.is_none());
    press_digit(&mut app, '1');
    press_digit(&mut app, '3');
    press(&mut app, KeyCode::Backspace);
    press_digit(&mut app, '4');
    assert_eq!(app.code_line_entry.as_deref(), Some("14"));
    press(&mut app, KeyCode::Char('g'));
    assert_eq!(scroll(&app), 10);

    // Esc cancels only the pending number; the viewer stays open.
    press_digit(&mut app, '5');
    press(&mut app, KeyCode::Esc);
    assert!(app.code_line_entry.is_none());
    assert!(app.code_view.is_some());
    assert_eq!(scroll(&app), 10);

    // An unrelated key cancels without running its normal action.
    press_digit(&mut app, '9');
    press(&mut app, KeyCode::Char('j'));
    assert!(app.code_line_entry.is_none());
    assert_eq!(scroll(&app), 10);

    press_digit(&mut app, '9');
    press(&mut app, KeyCode::Char('q'));
    assert!(app.code_line_entry.is_none());
    assert!(app.code_view.is_some(), "q only cancelled the number");

    // `/` while pending cancels the number instead of starting a search.
    press_digit(&mut app, '9');
    press(&mut app, KeyCode::Char('/'));
    assert!(app.code_line_entry.is_none());
    assert!(app.code_view.is_some());
    assert!(!app.code_view.as_ref().expect("viewer").is_search_editing());
}

#[test]
fn code_line_entry_modifiers_do_not_start_or_extend_it_and_digits_clear_errors() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);

    // A digit with Ctrl/Alt held does not start an entry.
    for modifiers in [
        KeyModifiers::CONTROL,
        KeyModifiers::ALT,
        KeyModifiers::SUPER,
    ] {
        any_key(&mut app, KeyCode::Char('1'), modifiers);
        assert!(app.code_line_entry.is_none());
    }

    // Starting an entry clears a shown error.
    app.error = Some("boom".to_owned());
    press_digit(&mut app, '7');
    assert!(app.error.is_none());
    assert_eq!(app.code_line_entry.as_deref(), Some("7"));

    // A modified digit cancels the pending entry instead of extending it.
    any_key(&mut app, KeyCode::Char('2'), KeyModifiers::ALT);
    assert!(app.code_line_entry.is_none());
    assert_eq!(scroll(&app), 0);
}

#[test]
fn code_line_entry_digits_stay_search_text_while_editing() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);

    press(&mut app, KeyCode::Char('/'));
    for character in ['1', 'a', '2'] {
        press(&mut app, KeyCode::Char(character));
    }
    let viewer = app.code_view.as_ref().expect("viewer open");
    assert!(viewer.is_search_editing());
    assert_eq!(viewer.search_query(), "1a2");
    assert!(app.code_line_entry.is_none());

    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Esc);
    assert!(app.code_line_entry.is_none());
    assert!(!app.code_view.as_ref().expect("viewer").is_search_editing());
}

#[test]
fn code_line_entry_resets_on_close_reopen_and_failed_open() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    fs::write(dir.join("binary.txt"), b"abc\0def").expect("write binary");
    let filter = CodeExtensions::parse(["py", "txt"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);

    press_digit(&mut app, '5');
    press_digit(&mut app, '5');
    press(&mut app, KeyCode::Esc);
    assert!(app.code_line_entry.is_none());
    assert!(app.code_view.is_some());

    press(&mut app, KeyCode::Char('q'));
    assert!(app.code_view.is_none());
    assert!(app.code_line_entry.is_none());

    open_code_app(&mut app);
    assert!(app.code_line_entry.is_none());
    assert_eq!(scroll(&app), 0);

    // A failed open attempt also drops a stale pending number.
    app.code_line_entry = Some("12".to_owned());
    app.code_view = None;
    select(&mut app, "binary.txt");
    press(&mut app, KeyCode::Enter);
    assert!(app.code_line_entry.is_none());
    assert!(app.code_view.is_none());
    assert!(app.error.is_some());
}

#[test]
fn help_overlay_has_a_code_section() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("main.py"), "print('hi')\n").expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);

    press(&mut app, KeyCode::Char('?'));
    let text = render(&mut app, 80, 30);

    assert!(text.contains("CODE"));
    assert!(text.contains("read code or note"));
    assert!(text.contains("<n>g"));
    assert!(text.contains("top / bottom / line"));
    assert!(text.contains("back to browser"));
}

#[test]
fn code_viewer_line_number_gutter_toggles_and_aligns_right() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=12).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("nums.txt"), code).expect("write code");
    let filter = CodeExtensions::parse(["txt"]);
    let mut app = app_for(dir, &filter);
    select(&mut app, "nums.txt");
    press(&mut app, KeyCode::Enter);
    assert!(app.code_line_numbers);

    let with_gutter = render_lines(&mut app, 40, 16);
    assert!(with_gutter[0].trim_end().ends_with("1-12/12 · 100%"));
    assert!(with_gutter[1].starts_with(" 1  line 1"), "{with_gutter:?}");
    assert!(
        with_gutter[10].starts_with("10  line 10"),
        "{with_gutter:?}"
    );
    for row in &with_gutter[1..=12] {
        assert_eq!(row.find("line"), Some(4), "{row:?}");
    }

    app.code_line_numbers = false;
    let without_gutter = render_lines(&mut app, 40, 16);
    assert!(
        without_gutter[1].starts_with("line 1"),
        "{without_gutter:?}"
    );
    assert!(!without_gutter[1].starts_with(" 1"), "{without_gutter:?}");
    assert!(without_gutter[0].trim_end().ends_with("1-12/12 · 100%"));

    app.code_line_numbers = true;
    for (width, height) in [(1, 1), (2, 2), (3, 4), (4, 5), (5, 3), (8, 2)] {
        let rows = render_lines(&mut app, width, height);
        assert_eq!(rows.len(), height as usize);
        assert!(rows.iter().all(|row| row.chars().count() == width as usize));
    }
}

#[test]
fn code_viewer_header_shows_visible_range_and_adapts_on_narrow_widths() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);
    app.code_line_numbers = true;

    let top = render_lines(&mut app, 80, 10);
    assert!(top[0].trim_end().ends_with("1-7/40 · 0%"), "{top:?}");
    assert!(top[1].starts_with(" 1  line 1"), "{top:?}");

    press(&mut app, KeyCode::Char('G'));
    let bottom = render_lines(&mut app, 80, 10);
    assert!(
        bottom[0].trim_end().ends_with("34-40/40 · 100%"),
        "{bottom:?}"
    );
    assert!(bottom[7].starts_with("40  line 40"), "{bottom:?}");

    let fits_detail = render_lines(&mut app, 30, 10);
    assert!(
        fits_detail[0].trim_end().ends_with("34-40/40 · 100%"),
        "{fits_detail:?}"
    );
    let only_percent = render_lines(&mut app, 16, 10);
    assert!(
        only_percent[0].trim_end().ends_with("100%"),
        "{only_percent:?}"
    );
    assert!(!only_percent[0].contains("34-40"), "{only_percent:?}");

    for (width, height) in [(1, 1), (2, 2), (3, 3), (12, 3), (13, 4), (14, 5), (18, 6)] {
        let rows = render_lines(&mut app, width, height);
        assert_eq!(rows.len(), height as usize);
        assert!(rows.iter().all(|row| row.chars().count() == width as usize));
    }
}

#[test]
fn code_viewer_pending_line_entry_help_and_restoration() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=40).map(|n| format!("value = {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);
    app.code_line_numbers = false;

    press(&mut app, KeyCode::Char('/'));
    for character in ['v', 'a', 'l', 'u', 'e'] {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);
    let confirmed = render_lines(&mut app, 80, 10);
    assert!(confirmed[9].contains("/value"), "{confirmed:?}");
    assert!(!confirmed[9].contains("<n>g line"), "{confirmed:?}");

    press_digit(&mut app, '1');
    press_digit(&mut app, '2');
    assert_eq!(app.code_line_entry.as_deref(), Some("12"));
    app.error = Some("disk hiccup".to_owned());
    let pending = render_lines(&mut app, 80, 10);
    assert_eq!(pending[9].trim_end(), "12 g line · G bottom · esc cancel");

    let tight = render_lines(&mut app, 14, 10);
    assert_eq!(tight[9].chars().count(), 14);
    assert!(tight[9].starts_with("12 g line"), "{tight:?}");

    press(&mut app, KeyCode::Esc);
    assert!(app.code_line_entry.is_none());
    assert!(app.error.is_none());
    let restored_search = render_lines(&mut app, 80, 10);
    assert!(restored_search[9].contains("/value"), "{restored_search:?}");
    assert!(
        !restored_search[9].contains("esc cancel"),
        "{restored_search:?}"
    );

    press(&mut app, KeyCode::Esc);
    let normal = render_lines(&mut app, 80, 10);
    assert!(normal[9].contains("<n>g line"), "{normal:?}");
    assert!(normal[9].contains("g/G top/bottom"), "{normal:?}");

    press(&mut app, KeyCode::Char('/'));
    app.code_line_entry = Some("007".to_owned());
    let editing_wins = render_lines(&mut app, 80, 10);
    assert!(editing_wins[9].starts_with("/ "), "{editing_wins:?}");
    assert!(!editing_wins[9].contains("007 g line"), "{editing_wins:?}");
}

#[test]
fn code_viewer_gutter_with_search_highlights_and_empty_files() {
    use ratatui::style::Modifier;

    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("main.py"), "fn alpha() {\n    alpha();\n}\n").expect("write code");
    fs::write(dir.join("empty.txt"), "").expect("write empty");
    let filter = CodeExtensions::parse(["py", "txt"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);
    app.code_line_numbers = true;

    press(&mut app, KeyCode::Char('/'));
    for character in ['a', 'l', 'p', 'h', 'a'] {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);

    let backend = TestBackend::new(40, 10);
    let mut terminal = Terminal::new(backend).expect("terminal");
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let row1: String = buffer.content()[40..80]
        .iter()
        .map(|cell| cell.symbol())
        .collect();
    assert!(row1.starts_with("1  fn alpha()"), "{row1:?}");
    assert_eq!(
        buffer.content()[40].style().fg,
        app.theme.summary().fg,
        "gutter uses dim summary style"
    );
    let has_reversed_source = buffer.content()[40..80]
        .iter()
        .skip(3)
        .any(|cell| cell.style().add_modifier.contains(Modifier::REVERSED));
    assert!(has_reversed_source);

    press(&mut app, KeyCode::Char('q'));
    assert!(app.code_view.is_none());
    select(&mut app, "empty.txt");
    press(&mut app, KeyCode::Enter);
    assert!(app.code_view.is_some());

    let empty = render_lines(&mut app, 40, 10);
    assert!(empty[0].contains('%'), "{empty:?}");
    for row in &empty[1..8] {
        assert!(row.trim().is_empty(), "no gutter on empty file: {row:?}");
    }
    for width in 1..=6u16 {
        let rows = render_lines(&mut app, width, 4);
        assert!(rows.iter().all(|row| row.chars().count() == width as usize));
    }
}

fn app_with_40_lines() -> (App, tempfile::TempDir) {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);
    (app, temp)
}

#[test]
fn gutter_highlight_visible_target_is_recorded_without_scrolling() {
    let (mut app, _temp) = app_with_40_lines();

    go_to_line(&mut app, "3");

    assert_eq!(scroll(&app), 0);
    assert_eq!(app.code_line_highlight(), Some(3));
    let remaining = app
        .code_line_highlight_remaining()
        .expect("highlight creates remaining window");
    assert!(remaining <= Duration::from_secs(3));
    assert!(!remaining.is_zero());
}

#[test]
fn gutter_highlight_offscreen_zero_out_of_range_and_overflow_targets() {
    let (mut app, _temp) = app_with_40_lines();
    go_to_line(&mut app, "25");
    assert_eq!(app.code_line_highlight(), Some(25));
    assert!(scroll(&app) > 0);

    go_to_line(&mut app, "0");
    assert_eq!(scroll(&app), 0);
    assert_eq!(app.code_line_highlight(), Some(1));

    go_to_line(&mut app, "999");
    assert_eq!(scroll(&app), 33);
    assert_eq!(app.code_line_highlight(), Some(40));

    go_to_line(&mut app, "999999999999999999999999999");
    assert_eq!(scroll(&app), 33);
    assert_eq!(app.code_line_highlight(), Some(40));
}

#[test]
fn gutter_highlight_disabled_gutter_still_jumps_but_creates_no_state() {
    let (mut app, _temp) = app_with_40_lines();
    app.code_line_numbers = false;

    go_to_line(&mut app, "25");

    assert!(scroll(&app) > 0);
    assert_eq!(app.code_line_highlight(), None);
    assert_eq!(app.code_line_highlight_remaining(), None);
    assert!(!app.expire_code_line_highlight(Instant::now() + Duration::from_secs(60)));
}

#[test]
fn gutter_highlight_not_set_by_g_uppercase_home_end_or_scrolling() {
    let (mut app, _temp) = app_with_40_lines();

    press(&mut app, KeyCode::Char('g'));
    assert_eq!(app.code_line_highlight(), None);

    press(&mut app, KeyCode::Char('G'));
    assert_eq!(scroll(&app), 33);
    assert_eq!(app.code_line_highlight(), None);

    go_to_line(&mut app, "3");
    assert_eq!(app.code_line_highlight(), Some(3));

    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('k'));
    press(&mut app, KeyCode::Home);
    press(&mut app, KeyCode::End);
    assert_eq!(app.code_line_highlight(), Some(3));

    press_digit(&mut app, '5');
    press(&mut app, KeyCode::Char('G'));
    assert_eq!(scroll(&app), 33);
    assert_eq!(app.code_line_highlight(), Some(3));
}

#[test]
fn gutter_highlight_new_numbered_g_replaces_target_and_window() {
    let (mut app, _temp) = app_with_40_lines();

    go_to_line(&mut app, "10");
    assert_eq!(app.code_line_highlight(), Some(10));

    go_to_line(&mut app, "20");
    assert_eq!(app.code_line_highlight(), Some(20));
}

#[test]
fn gutter_highlight_clears_on_viewer_close_and_open_attempts() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    let code: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.join("main.py"), code).expect("write code");
    fs::write(dir.join("binary.txt"), b"abc\0def").expect("write binary");
    let filter = CodeExtensions::parse(["py", "txt"]);
    let mut app = app_for(dir, &filter);
    open_code_app(&mut app);

    go_to_line(&mut app, "25");
    assert_eq!(app.code_line_highlight(), Some(25));
    press(&mut app, KeyCode::Char('q'));
    assert_eq!(app.code_line_highlight(), None);
    assert_eq!(app.code_line_highlight_remaining(), None);

    open_code_app(&mut app);
    go_to_line(&mut app, "25");
    assert_eq!(app.code_line_highlight(), Some(25));

    // A failed open attempt also clears the previous highlight.
    app.code_line_entry = Some("12".to_owned());
    app.code_view = None;
    select(&mut app, "binary.txt");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.code_line_highlight(), None);
    assert_eq!(app.code_line_highlight_remaining(), None);
}

#[test]
fn gutter_highlight_empty_file_has_no_state() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("empty.py"), "").expect("write empty code");
    let filter = CodeExtensions::parse(["py"]);
    let mut app = app_for(dir, &filter);
    select(&mut app, "empty.py");
    press(&mut app, KeyCode::Enter);
    assert!(app.code_view.is_some());

    go_to_line(&mut app, "1");

    assert_eq!(app.code_line_highlight(), None);
    assert_eq!(app.code_line_highlight_remaining(), None);
}

#[test]
fn gutter_highlight_expiry_is_deadline_only_and_idempotent() {
    let (mut app, _temp) = app_with_40_lines();
    go_to_line(&mut app, "25");
    assert_eq!(app.code_line_highlight(), Some(25));

    assert!(!app.expire_code_line_highlight(Instant::now()));
    assert_eq!(app.code_line_highlight(), Some(25));

    assert!(app.expire_code_line_highlight(Instant::now() + Duration::from_secs(60)));
    assert_eq!(app.code_line_highlight(), None);
    assert!(!app.expire_code_line_highlight(Instant::now() + Duration::from_secs(60)));
}

#[test]
fn gutter_highlight_rendering_tracks_confirmation_and_controlled_expiry() {
    use ratatui::style::Modifier;

    let (mut app, _temp) = app_with_40_lines();
    app.code_line_numbers = true;
    let draw = |app: &mut App| {
        let backend = TestBackend::new(40, 10);
        let mut terminal = Terminal::new(backend).expect("terminal");
        terminal
            .draw(|frame| ui::draw(frame, app))
            .expect("draw code viewer");
        terminal.backend().buffer().clone()
    };
    let baseline = draw(&mut app);

    press_digit(&mut app, '3');
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.code_line_highlight(), None);
    assert!(app.code_line_entry.is_none());

    go_to_line(&mut app, "3");
    assert_eq!(app.code_line_highlight(), Some(3));
    let highlighted = draw(&mut app);
    let width = 40;
    let target = 3 * width + 1;
    let non_target = 2 * width + 1;
    assert_eq!(highlighted.content()[target].symbol(), "3");
    assert_eq!(highlighted.content()[non_target].symbol(), "2");

    let cursor = app.theme.cursor_row();
    let target_style = highlighted.content()[target].style();
    assert_eq!(target_style.fg, cursor.fg);
    assert_eq!(target_style.bg, cursor.bg);
    assert!(target_style.add_modifier.contains(Modifier::BOLD));
    let summary = app.theme.summary();
    let non_target_style = highlighted.content()[non_target].style();
    assert_eq!(non_target_style.fg, summary.fg);
    assert_eq!(non_target_style, baseline.content()[non_target].style());
    assert!(!non_target_style.add_modifier.contains(Modifier::BOLD));

    // The whole target row carries the cursor background: gap, source, and
    // trailing blank cells to the edge. Symbols are unchanged everywhere and
    // foregrounds/modifiers are preserved on gap+source; non-target rows are
    // identical to the baseline.
    for x in 0..width {
        let index = 3 * width + x;
        let cell = &highlighted.content()[index];
        let base = &baseline.content()[index];
        assert_eq!(cell.symbol(), base.symbol(), "target row symbol at x {x}");
        assert_eq!(cell.style().bg, cursor.bg, "target row bg at x {x}");
        // The 2-cell number (x=0,1, " 3") keeps cursor fg/bold; every other
        // cell (gap/source/trailing) preserves baseline foregrounds/modifiers.
        if x >= 2 {
            assert_eq!(cell.style().fg, base.style().fg, "target row fg at x {x}");
            assert_eq!(
                cell.style().add_modifier,
                base.style().add_modifier,
                "target row modifiers at x {x}"
            );
            assert_eq!(
                cell.style().sub_modifier,
                base.style().sub_modifier,
                "target row sub-modifiers at x {x}"
            );
        }
    }
    {
        let gutter_style = highlighted.content()[3 * width].style();
        assert_eq!(gutter_style.fg, cursor.fg, "gutter keeps cursor fg");
        assert_eq!(gutter_style.bg, cursor.bg, "gutter keeps cursor bg");
        assert!(
            gutter_style.add_modifier.contains(Modifier::BOLD),
            "gutter keeps cursor bold"
        );
    }
    for y in [1usize, 2, 4, 5, 6, 7] {
        for x in 0..width {
            let index = y * width + x;
            assert_eq!(
                highlighted.content()[index].symbol(),
                baseline.content()[index].symbol(),
                "non-target symbol changed at cell {index}"
            );
            assert_eq!(
                highlighted.content()[index].style(),
                baseline.content()[index].style(),
                "non-target style changed at cell {index}"
            );
        }
    }

    assert!(app.expire_code_line_highlight(Instant::now() + Duration::from_secs(60)));
    assert_eq!(app.code_line_highlight(), None);
    let expired = draw(&mut app);
    let expired_style = expired.content()[target].style();
    assert_eq!(expired.content()[target].symbol(), "3");
    assert_eq!(expired_style.fg, summary.fg);
    assert_eq!(expired_style, baseline.content()[target].style());
    assert!(!expired_style.add_modifier.contains(Modifier::BOLD));
    assert_eq!(expired, baseline, "expiry must restore the baseline buffer");
}
