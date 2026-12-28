use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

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

    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Char('t'));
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
    assert!(text.contains("back to browser"));
}
