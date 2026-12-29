use std::fs;
use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use naskah::app::{App, Effect, Msg};
use naskah::browser;
use naskah::links::NoteIndex;
use tempfile::TempDir;

fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fixture directory");
    }
    fs::write(path, contents).expect("write fixture note");
}

fn press(app: &mut App, code: KeyCode) -> Vec<Effect> {
    app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)))
}

fn follow_link(app: &mut App, digit: char) {
    press(app, KeyCode::Char(digit));
    press(app, KeyCode::Enter);
}

fn scroll_down(app: &mut App, times: usize) {
    for _ in 0..times {
        press(app, KeyCode::Char('j'));
    }
}

fn long_body(paragraphs: usize) -> String {
    (0..paragraphs)
        .map(|index| format!("Paragraph {index:02}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn entry_app(root: &Path, selected: &str) -> App {
    let entries = browser::list(root).expect("list notes");
    let mut app = App::new(root.to_path_buf(), entries);
    app.resize(80, 24);
    app.cursor = app
        .entries
        .iter()
        .position(|entry| entry.name == selected)
        .unwrap_or_else(|| panic!("missing browser entry {selected}"));
    press(&mut app, KeyCode::Enter);
    assert!(app.reader.is_some(), "reader did not open");
    // The link index builds in the background now; deliver the scan the way
    // the event loop would before the tests follow links through it.
    app.update(Msg::IndexLoaded {
        index: NoteIndex::scan(root, true),
        wikilinks: true,
    });
    app
}

fn home_vault() -> (TempDir, App) {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    write(
        root,
        "index.md",
        "\
# Home

[Target](target.md)
[Missing](missing.md)
[Anchor](target.md#details)
[Web](https://example.com)
[[Wiki]]
",
    );
    write(root, "target.md", "# Target\n\nSome text.\n\n## Details\n");
    write(root, "wiki.md", "# Wiki\n");
    let app = entry_app(root, "index.md");
    (temp, app)
}

#[test]
fn number_entry_previews_and_follows_into_reader_history() {
    let (temp, mut app) = home_vault();

    press(&mut app, KeyCode::Char('1'));
    assert_eq!(app.link_entry.as_deref(), Some("1"));
    let view = app.reader_link_view();
    assert!(
        view.help
            .as_deref()
            .is_some_and(|help| help.contains("1 → target.md") && help.contains("Enter follow"))
    );

    let effects = press(&mut app, KeyCode::Enter);
    assert!(effects.is_empty());
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("target.md")
    );
    assert_eq!(app.reader_history.len(), 1);
    assert_eq!(app.reader_history[0].path, temp.path().join("index.md"));
    assert!(app.reader_forward_history.is_empty());
    assert!(app.link_entry.is_none());

    press(&mut app, KeyCode::Char('h'));
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("index.md")
    );
    assert!(app.reader_history.is_empty());
    assert_eq!(app.reader_forward_history.len(), 1);
    assert_eq!(
        app.reader_forward_history[0].path,
        temp.path().join("target.md")
    );

    press(&mut app, KeyCode::Char('l'));
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("target.md")
    );
    assert_eq!(app.reader_history.len(), 1);
    assert!(app.reader_forward_history.is_empty());

    press(&mut app, KeyCode::Char('h'));
    press(&mut app, KeyCode::Char('h'));
    assert!(app.reader.is_none());
    assert!(app.reader_history.is_empty());
    assert!(app.reader_forward_history.is_empty());
}

#[test]
fn h_at_the_start_of_history_returns_to_the_browser() {
    let (temp, mut app) = home_vault();
    press(&mut app, KeyCode::Char('q'));
    assert!(app.reader.is_none());

    let mut app = entry_app(temp.path(), "index.md");
    press(&mut app, KeyCode::Char('h'));
    assert!(app.reader.is_none());
}

#[test]
fn multi_digit_entry_edits_and_invalid_numbers_report_no_link() {
    let temp = tempfile::tempdir().expect("temp dir");
    let links = (1..=12)
        .map(|index| format!("[L{index}](target.md)"))
        .collect::<Vec<_>>()
        .join("\n");
    write(temp.path(), "index.md", &format!("# Home\n\n{links}\n"));
    write(temp.path(), "target.md", "# Target\n");
    let mut app = entry_app(temp.path(), "index.md");

    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Char('2'));
    press(&mut app, KeyCode::Backspace);
    assert_eq!(app.link_entry.as_deref(), Some("1"));
    press(&mut app, KeyCode::Char('2'));
    let view = app.reader_link_view();
    assert!(
        view.help
            .as_deref()
            .is_some_and(|help| help.contains("12 → target.md"))
    );
    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("target.md")
    );

    press(&mut app, KeyCode::Char('h'));
    press(&mut app, KeyCode::Char('0'));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.link_notice.as_deref(), Some("no link 0"));
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("index.md")
    );

    press(&mut app, KeyCode::Char('9'));
    press(&mut app, KeyCode::Char('9'));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.link_notice.as_deref(), Some("no link 99"));
    assert!(app.link_entry.is_none());
}

#[test]
fn escape_and_other_keys_cancel_pending_number_entry() {
    let (temp, mut app) = home_vault();

    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Esc);
    assert!(app.link_entry.is_none());
    assert!(app.reader.is_some());

    press(&mut app, KeyCode::Char('1'));
    let effects = press(&mut app, KeyCode::Char('e'));
    assert!(app.link_entry.is_none());
    assert_eq!(
        effects,
        vec![Effect::OpenEditor {
            path: temp.path().join("index.md"),
        }]
    );

    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Backspace);
    assert!(app.link_entry.is_none());
    // Backspace no longer navigates on its own; only `h` does.
    press(&mut app, KeyCode::Backspace);
    assert!(app.reader.is_some(), "bare Backspace does not navigate");
    press(&mut app, KeyCode::Char('h'));
    assert!(
        app.reader.is_none(),
        "empty history falls back to the browser"
    );
}

#[test]
fn following_an_anchor_opens_the_target_and_scrolls_to_the_heading() {
    let temp = tempfile::tempdir().expect("temp dir");
    write(
        temp.path(),
        "index.md",
        "# Home\n\n[Anchor](target.md#details)\n",
    );
    let body = (0..30)
        .map(|index| format!("Paragraph {index:02}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    write(
        temp.path(),
        "target.md",
        &format!("# Target\n\n{body}\n\n## Details\n\nMore text.\n"),
    );
    let mut app = entry_app(temp.path(), "index.md");
    app.resize(80, 10);

    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Enter);

    let reader = app.reader.as_ref().expect("reader");
    assert_eq!(reader.path(), temp.path().join("target.md"));
    assert!(
        reader.scroll() > 0,
        "target heading was not scrolled into view"
    );
}

#[test]
fn external_links_request_the_opener_effect() {
    let (_temp, mut app) = home_vault();

    press(&mut app, KeyCode::Char('4'));
    let effects = press(&mut app, KeyCode::Enter);

    assert_eq!(
        effects,
        vec![Effect::OpenExternal {
            url: "https://example.com".to_owned(),
        }]
    );
    assert!(app.reader.is_some());
    assert!(app.reader_history.is_empty());
}

#[test]
fn unresolved_links_confirm_create_a_blank_note_and_open_it() {
    let temp = tempfile::tempdir().expect("temp dir");
    write(
        temp.path(),
        "index.md",
        "# Home\n\n[Missing](missing.md)\n[[New]]\n[Deep](<nested/space note.md>)\n",
    );
    let mut app = entry_app(temp.path(), "index.md");

    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Enter);
    assert!(app.link_create.is_some());
    let view = app.reader_link_view();
    assert!(
        view.help
            .as_deref()
            .is_some_and(|help| help.contains("create note? (y/N)"))
    );
    press(&mut app, KeyCode::Char('n'));
    assert!(app.link_create.is_none());
    assert!(!temp.path().join("missing.md").exists());

    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('y'));

    let missing = temp.path().join("missing.md");
    assert!(missing.exists());
    assert_eq!(fs::read_to_string(&missing).expect("read new note"), "");
    assert_eq!(app.reader.as_ref().expect("reader").path(), missing);
    assert_eq!(app.reader_history.len(), 1);

    press(&mut app, KeyCode::Char('h'));
    press(&mut app, KeyCode::Char('2'));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("New.md")
    );

    press(&mut app, KeyCode::Char('h'));
    press(&mut app, KeyCode::Char('3'));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('y'));
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("nested/space note.md")
    );
}

#[test]
fn ambiguous_links_open_a_numbered_chooser() {
    let temp = tempfile::tempdir().expect("temp dir");
    write(temp.path(), "index.md", "# Home\n\n[Shared](Shared)\n");
    write(temp.path(), "a/Shared.md", "# Shared A\n");
    write(temp.path(), "b/Shared.md", "# Shared B\n");
    let mut app = entry_app(temp.path(), "index.md");

    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Enter);
    assert!(app.link_chooser.is_some());
    let view = app.reader_link_view();
    assert!(view.chooser.is_some());
    let choices = &view.chooser.as_ref().expect("chooser view").choices;
    assert_eq!(choices.len(), 2);
    assert!(choices[0].contains("a/Shared.md"));
    assert!(choices[1].contains("b/Shared.md"));

    press(&mut app, KeyCode::Esc);
    assert!(app.link_chooser.is_none());
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("index.md")
    );

    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('2'));
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("b/Shared.md")
    );
    assert_eq!(app.reader_history.len(), 1);
}

#[test]
fn missing_anchor_notice_is_shown_after_opening_the_target_at_top() {
    let (_temp, mut app) = home_vault();
    press(&mut app, KeyCode::Char('q'));

    let temp = tempfile::tempdir().expect("temp dir");
    write(temp.path(), "index.md", "# Home\n\n[Bad](target.md#nope)\n");
    write(
        temp.path(),
        "target.md",
        "# Target\n\nSome text.\n\n## Details\n",
    );
    let mut app = entry_app(temp.path(), "index.md");
    app.entries = browser::list(temp.path()).expect("list");
    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Enter);

    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("target.md")
    );
    assert_eq!(app.reader.as_ref().expect("reader").scroll(), 0);
    assert_eq!(app.link_notice.as_deref(), Some("heading not found"));
    assert_eq!(app.reader_history.len(), 1);
}

#[test]
fn back_then_forward_restores_notes_and_scroll_positions() {
    let temp = tempfile::tempdir().expect("temp dir");
    let body = long_body(30);
    write(
        temp.path(),
        "index.md",
        &format!("# Home\n\n[Target](target.md)\n\n{body}\n"),
    );
    write(temp.path(), "target.md", &format!("# Target\n\n{body}\n"));
    let mut app = entry_app(temp.path(), "index.md");

    scroll_down(&mut app, 3);
    assert_eq!(app.reader.as_ref().expect("reader").scroll(), 3);
    follow_link(&mut app, '1');
    scroll_down(&mut app, 5);
    assert_eq!(app.reader.as_ref().expect("reader").scroll(), 5);

    press(&mut app, KeyCode::Char('h'));
    let reader = app.reader.as_ref().expect("reader");
    assert_eq!(reader.path(), temp.path().join("index.md"));
    assert_eq!(reader.scroll(), 3);
    assert_eq!(app.reader_forward_history.len(), 1);
    assert_eq!(
        app.reader_forward_history[0].path,
        temp.path().join("target.md")
    );
    assert_eq!(app.reader_forward_history[0].scroll, 5);

    press(&mut app, KeyCode::Char('l'));
    let reader = app.reader.as_ref().expect("reader");
    assert_eq!(reader.path(), temp.path().join("target.md"));
    assert_eq!(reader.scroll(), 5);
    assert!(app.reader_forward_history.is_empty());
    assert_eq!(app.reader_history.len(), 1);
    assert_eq!(app.reader_history[0].path, temp.path().join("index.md"));
    assert_eq!(app.reader_history[0].scroll, 3);

    // The arrow keys are the same prev/next pair.
    press(&mut app, KeyCode::Left);
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("index.md")
    );
    press(&mut app, KeyCode::Right);
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("target.md")
    );
}

#[test]
fn following_a_new_link_after_going_back_truncates_forward() {
    let temp = tempfile::tempdir().expect("temp dir");
    write(
        temp.path(),
        "index.md",
        "# Home\n\n[Target](target.md)\n[Other](other.md)\n",
    );
    write(temp.path(), "target.md", "# Target\n");
    write(temp.path(), "other.md", "# Other\n");
    let mut app = entry_app(temp.path(), "index.md");

    follow_link(&mut app, '1');
    press(&mut app, KeyCode::Char('h'));
    assert_eq!(app.reader_forward_history.len(), 1);

    follow_link(&mut app, '2');
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("other.md")
    );
    assert!(app.reader_forward_history.is_empty());
    assert_eq!(app.reader_history.len(), 1);
    assert_eq!(app.reader_history[0].path, temp.path().join("index.md"));

    press(&mut app, KeyCode::Char('l'));
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("other.md"),
        "next at the newest entry is a no-op"
    );
}

#[test]
fn next_at_the_newest_entry_and_old_back_keys_do_not_navigate() {
    let (_temp, mut app) = home_vault();

    press(&mut app, KeyCode::Char('l'));
    assert!(app.reader_history.is_empty());
    assert!(app.reader_forward_history.is_empty());

    press(&mut app, KeyCode::Char('b'));
    press(&mut app, KeyCode::Backspace);
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        _temp.path().join("index.md"),
        "b and bare Backspace no longer navigate"
    );
}

#[test]
fn forward_to_a_deleted_note_keeps_the_entry_and_stays_put() {
    let (temp, mut app) = home_vault();
    follow_link(&mut app, '1');
    press(&mut app, KeyCode::Char('h'));
    assert_eq!(app.reader_forward_history.len(), 1);

    fs::remove_file(temp.path().join("target.md")).expect("delete target");
    press(&mut app, KeyCode::Char('l'));

    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("index.md")
    );
    assert_eq!(app.reader_forward_history.len(), 1);
    assert_eq!(
        app.reader_forward_history[0].path,
        temp.path().join("target.md")
    );
    assert!(app.error.is_some());
}

#[test]
fn same_note_anchor_after_going_back_preserves_forward() {
    let temp = tempfile::tempdir().expect("temp dir");
    let body = long_body(30);
    write(
        temp.path(),
        "index.md",
        &format!(
            "# Home\n\n[Target](target.md)\n[Details](#details)\n\n{body}\n\n## Details\n\nMore text.\n"
        ),
    );
    write(temp.path(), "target.md", "# Target\n");
    let mut app = entry_app(temp.path(), "index.md");

    follow_link(&mut app, '1');
    press(&mut app, KeyCode::Char('h'));
    assert_eq!(app.reader_forward_history.len(), 1);

    follow_link(&mut app, '2');
    let reader = app.reader.as_ref().expect("reader");
    assert_eq!(reader.path(), temp.path().join("index.md"));
    assert!(reader.scroll() > 0, "anchor jump scrolls within the note");
    assert_eq!(app.reader_forward_history.len(), 1);

    press(&mut app, KeyCode::Char('l'));
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("target.md")
    );
}

#[test]
fn reopening_from_the_browser_resets_both_history_stacks() {
    let (temp, mut app) = home_vault();
    follow_link(&mut app, '1');
    press(&mut app, KeyCode::Char('h'));
    assert_eq!(app.reader_forward_history.len(), 1);

    press(&mut app, KeyCode::Char('q'));
    assert!(app.reader.is_none());
    assert!(app.reader_history.is_empty());
    assert!(app.reader_forward_history.is_empty());

    press(&mut app, KeyCode::Enter);
    assert_eq!(
        app.reader.as_ref().expect("reader").path(),
        temp.path().join("index.md")
    );
    assert!(app.reader_history.is_empty());
    assert!(app.reader_forward_history.is_empty());
}

#[test]
fn startup_wikilink_setting_queues_the_initial_index_build() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path().to_path_buf();
    // App::new defaults to wikilinks=true and the default config is also
    // true, so the binary's startup call is a same-value set. It must still
    // schedule the initial background build.
    let mut app = App::new(root.clone(), Vec::new());
    assert!(!app.index_pending);

    app.set_wikilinks(true);

    assert!(app.index_pending);
    assert_eq!(
        app.take_pending_effects(),
        vec![Effect::BuildIndex {
            root,
            wikilinks: true,
        }]
    );

    // A repeat same-value call while the build is pending queues nothing new.
    app.set_wikilinks(true);
    assert!(app.index_pending);
    assert!(app.take_pending_effects().is_empty());
}
