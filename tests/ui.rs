use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use naskah::app::{App, Effect, Msg};
use naskah::browser::Entry;
use naskah::ui;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;

fn entry(name: &str, is_dir: bool, modified: Option<SystemTime>) -> Entry {
    Entry {
        name: name.to_owned(),
        path: PathBuf::from("/notes").join(name),
        is_dir,
        modified,
        preview: None,
        children: None,
    }
}

fn folder(name: &str) -> Entry {
    entry(name, true, None)
}

fn note(name: &str) -> Entry {
    entry(name, false, Some(SystemTime::now()))
}

fn press(app: &mut App, code: KeyCode) {
    app.update(Msg::Key(KeyEvent::new(code, KeyModifiers::NONE)));
}

fn render(app: &mut App, width: u16, height: u16) -> String {
    render_lines(app, width, height).join("")
}

fn render_lines(app: &mut App, width: u16, height: u16) -> Vec<String> {
    let buffer = render_buffer(app, width, height);
    buffer
        .content()
        .chunks(width as usize)
        .map(|cells| cells.iter().map(|cell| cell.symbol()).collect())
        .collect()
}

fn render_buffer(app: &mut App, width: u16, height: u16) -> Buffer {
    let effects = app.update(Msg::Resize { width, height });
    // Visible-note metadata loads in the background now; deliver it inline
    // like the event-loop worker would, so renders see the same state.
    for effect in &effects {
        if let Effect::LoadNoteMeta { paths } = effect {
            let loaded = paths
                .iter()
                .map(|path| {
                    let meta = std::fs::read_to_string(path)
                        .ok()
                        .map(|text| naskah::note_meta::parse(&text));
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
    terminal.backend().buffer().clone()
}

#[test]
fn renders_header_sections_notes_and_dates() {
    let mut app = App::new(
        PathBuf::from("/notes"),
        vec![folder("Projects"), note("First note.md"), note("Second.md")],
    );

    let text = render(&mut app, 80, 24);

    assert!(text.contains("Naskah"));
    assert!(text.contains("FOLDERS"));
    assert!(text.contains("NOTES"));
    assert!(text.contains("Projects"));
    assert!(text.contains("First note"));
    assert!(text.contains("Second"));
    assert!(!text.contains("First note.md"));
    assert!(text.contains("1 of 3"));
    assert!(!text.contains("2 notes"));
    assert!(text.contains("now"));
}

#[test]
fn renders_the_empty_state() {
    let mut app = App::new(PathBuf::from("/notes"), Vec::new());

    let text = render(&mut app, 80, 24);

    assert!(text.contains("no markdown notes here — a new note · A new folder"));
    assert!(text.contains("0 of 0"));
    assert!(!text.contains("0 notes"));
}

#[test]
fn section_headers_show_group_counts_and_a_rule() {
    let mut app = App::new(
        PathBuf::from("/notes"),
        vec![
            folder("Projects"),
            note("First.md"),
            note("Second.md"),
            note("Third.md"),
        ],
    );

    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    terminal
        .draw(|frame| ui::draw(frame, &mut app))
        .expect("draw frame");
    let lines: Vec<String> = terminal
        .backend()
        .buffer()
        .content()
        .chunks(80)
        .map(|cells| cells.iter().map(|cell| cell.symbol()).collect())
        .collect();

    let folders = lines
        .iter()
        .find(|line| line.contains("FOLDERS"))
        .expect("folder section");
    assert_eq!(folders, &format!(" FOLDERS 1 {}", "─".repeat(69)));
    let notes = lines
        .iter()
        .find(|line| line.contains("NOTES"))
        .expect("note section");
    assert_eq!(notes, &format!(" NOTES 3 {}", "─".repeat(71)));
}

#[test]
fn section_meta_is_hidden_on_narrow_terminals_but_labels_remain() {
    let mut app = App::new(
        PathBuf::from("/notes"),
        vec![folder("Projects"), note("First.md")],
    );

    let lines = render_lines(&mut app, 31, 24);
    let folders = lines
        .iter()
        .find(|line| line.contains("FOLDERS"))
        .expect("folder section");
    assert_eq!(folders.trim_end(), " FOLDERS");
    let notes = lines
        .iter()
        .find(|line| line.contains("NOTES"))
        .expect("note section");
    assert_eq!(notes.trim_end(), " NOTES");

    let text = render(&mut app, 32, 24);
    assert!(text.contains("FOLDERS 1 ─"));
    assert!(text.contains("NOTES 1 ─"));
}

#[test]
fn header_summary_keeps_state_prefixes_before_the_position() {
    let mut app = App::new(
        PathBuf::from("/notes"),
        vec![note("First.md"), note("Second.md"), note("Third.md")],
    );

    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char(' '));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("2 sel · 2 of 3"));

    press(&mut app, KeyCode::Char('y'));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("copy 2 · 2 sel · 2 of 3"));

    press(&mut app, KeyCode::Char('x'));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("cut 2 · 2 sel · 2 of 3"));

    press(&mut app, KeyCode::Char('v'));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("VISUAL · cut 2 · 2 of 3"));
}

#[test]
fn renders_the_help_overlay() {
    let mut app = App::new(PathBuf::from("/notes"), vec![note("note.md")]);
    press(&mut app, KeyCode::Char('?'));

    let text = render(&mut app, 80, 24);

    assert!(text.contains("Help"));
    assert!(text.contains("move down"));
    assert!(text.contains("close help"));
}

#[test]
fn renders_selection_clipboard_and_visual_indicators() {
    let mut app = App::new(
        PathBuf::from("/notes"),
        vec![note("First.md"), note("Second.md"), note("Third.md")],
    );

    press(&mut app, KeyCode::Char(' '));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char(' '));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("✓"));
    assert!(text.contains("2 sel"));

    press(&mut app, KeyCode::Char('y'));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("⧉"));
    assert!(text.contains("copy 2"));

    press(&mut app, KeyCode::Char('x'));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("✂"));
    assert!(!text.contains("✓"));

    press(&mut app, KeyCode::Char('v'));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("VISUAL"));
    assert!(text.contains("j/k extend"));
}

#[test]
fn renders_the_prompt_with_placeholder_and_typed_value() {
    let mut app = App::new(PathBuf::from("/notes"), vec![note("note.md")]);
    press(&mut app, KeyCode::Char('a'));

    let text = render(&mut app, 80, 24);
    assert!(text.contains("New note: "));
    assert!(text.contains("note.md"));

    press(&mut app, KeyCode::Char('h'));
    press(&mut app, KeyCode::Char('i'));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("New note: "));
    assert!(text.contains("hi"));
    assert!(text.contains("? help"));
}

#[test]
fn renders_the_trash_confirmation() {
    let mut app = App::new(PathBuf::from("/notes"), vec![note("First.md")]);
    press(&mut app, KeyCode::Char('d'));

    let text = render(&mut app, 80, 24);
    assert!(text.contains("Trash \"First.md\"? (y/N)"));
    assert!(text.contains("? help"));
}

#[test]
fn renders_status_and_error_rows() {
    let mut app = App::new(PathBuf::from("/notes"), vec![note("note.md")]);
    app.status = Some("saved".to_owned());

    let text = render(&mut app, 80, 24);
    assert!(text.contains("saved"));
    assert!(text.contains("? help"));

    app.status = None;
    app.error = Some("boom".to_owned());
    let text = render(&mut app, 80, 24);
    assert!(text.contains("! boom"));
}

fn reader_app(markdown: &str) -> (tempfile::TempDir, App) {
    let temp = tempfile::tempdir().expect("scratch directory");
    let path = temp.path().join("note.md");
    fs::write(&path, markdown).expect("write note");
    let entry = Entry {
        name: "note.md".to_owned(),
        path: path.clone(),
        is_dir: false,
        modified: Some(SystemTime::now()),
        preview: None,
        children: None,
    };
    let mut app = App::new(temp.path().to_path_buf(), vec![entry]);
    // The link index builds in the background now; seed it so pending-link
    // previews resolve like they would after the event loop delivers it.
    app.update(Msg::IndexLoaded {
        index: naskah::links::NoteIndex::scan(temp.path(), true),
        wikilinks: true,
    });
    (temp, app)
}

#[test]
fn renders_markdown_in_the_reader_with_header_and_help() {
    let (_temp, mut app) =
        reader_app("# Reader Title\n\nReader **body** text with a [link](https://example.com).\n");
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);

    let text = render(&mut app, 80, 24);

    assert!(text.contains("Reader Title"));
    assert!(text.contains("Reader body text"));
    assert!(text.contains("example.com"));
    assert!(text.contains("100%"));
    assert!(text.contains("scroll"));
    assert!(text.contains("prev/next"));
    assert!(!text.contains("NOTES"));
}

#[test]
fn reader_help_row_shows_watch_and_editor_errors() {
    let (_temp, mut app) = reader_app("# Title\n\nA short note.\n");
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);

    app.error = Some("could not start editor".to_owned());
    let text = render(&mut app, 80, 24);
    assert!(text.contains("! could not start editor"));
    assert!(!text.contains("scroll"));

    app.error = None;
    app.watcher_error = Some("watch failed".to_owned());
    let text = render(&mut app, 80, 24);
    assert!(text.contains("! watch failed"));
    assert!(!text.contains("scroll"));
}

#[test]
fn reader_search_prompt_renders_query_with_block_cursor() {
    use ratatui::style::Modifier;

    let (_temp, mut app) = reader_app("# Title\n\nterm here term there\n");
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('/'));
    for character in "term".chars() {
        press(&mut app, KeyCode::Char(character));
    }

    let buffer = render_buffer(&mut app, 80, 24);
    let help_row = 23;
    let row = &buffer.content()[80 * help_row as usize..80 * (help_row as usize + 1)];
    let help: String = row.iter().map(|cell| cell.symbol()).collect();
    assert!(help.contains("/ term"), "{help}");
    assert!(!help.contains("scroll"), "{help}");

    let slash = row
        .iter()
        .position(|cell| cell.symbol() == "/")
        .expect("prompt slash");
    let cursor = row
        .iter()
        .skip(slash)
        .find(|cell| cell.modifier.contains(Modifier::REVERSED))
        .expect("block cursor");
    assert_eq!(cursor.symbol(), " ");
}

#[test]
fn reader_search_confirmed_shows_counter_hints_and_clears() {
    let (_temp, mut app) = reader_app("# Title\n\nterm here term there term\n");
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('/'));
    for character in "term".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);

    let text = render(&mut app, 80, 24);
    assert!(text.contains("1/3 · /term"), "{text}");
    assert!(text.contains("n/N next/prev · esc clear"), "{text}");
    assert!(!text.contains("scroll"), "{text}");

    press(&mut app, KeyCode::Esc);
    let text = render(&mut app, 80, 24);
    assert!(!text.contains("/term"), "{text}");
    assert!(text.contains("scroll"), "{text}");
    assert!(app.reader.is_some());

    press(&mut app, KeyCode::Char('/'));
    for character in "zzz".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);
    let text = render(&mut app, 80, 24);
    assert!(text.contains("0/0 · /zzz"), "{text}");
    assert!(text.contains("n/N next/prev · esc clear"), "{text}");
}

#[test]
fn reader_search_help_precedence_keeps_prompt_and_error_rules() {
    let (_temp, mut app) = reader_app("# Title\n\nterm here term\n");
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('/'));
    for character in "term".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);

    app.error = Some("boom".to_owned());
    let text = render(&mut app, 80, 24);
    assert!(text.contains("! boom"), "{text}");
    assert!(!text.contains("1/2 · /term"), "{text}");

    app.error = None;
    app.watcher_error = Some("watch failed".to_owned());
    let text = render(&mut app, 80, 24);
    assert!(text.contains("! watch failed"), "{text}");
    assert!(!text.contains("1/2 · /term"), "{text}");

    app.watcher_error = None;
    let text = render(&mut app, 80, 24);
    assert!(text.contains("1/2 · /term"), "{text}");

    press(&mut app, KeyCode::Char('/'));
    press(&mut app, KeyCode::Char('o'));
    press(&mut app, KeyCode::Char('k'));
    app.error = Some("late error".to_owned());
    let text = render(&mut app, 80, 24);
    assert!(text.contains("/ ok"), "{text}");
    assert!(!text.contains("! late error"), "{text}");
}

#[test]
fn reader_search_narrow_and_zero_width_renders_without_panicking() {
    let (_temp, mut app) = reader_app("# Title\n\nsearchable text here\n");
    app.update(Msg::Resize {
        width: 10,
        height: 6,
    });
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('/'));
    for character in "searchable".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    let text = render(&mut app, 10, 6);
    assert!(text.contains('…'), "{text}");

    press(&mut app, KeyCode::Enter);
    let text = render(&mut app, 10, 6);
    assert!(text.contains("1/1"), "{text}");

    let _ = render_buffer(&mut app, 0, 0);
    let _ = render(&mut app, 1, 1);
    assert!(app.reader.is_some());
}

#[test]
fn reader_search_switches_image_notes_to_highlighted_text_and_restores() {
    use naskah::reader::{ImagePicker, ImageProtocol};
    use ratatui::style::Modifier;

    let temp = tempfile::tempdir().expect("scratch directory");
    let picture = image::RgbImage::from_fn(20, 40, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
    });
    picture
        .save(temp.path().join("tall.png"))
        .expect("write png");
    let path = temp.path().join("note.md");
    fs::write(
        &path,
        "# Heading\n\nvisible before targetword after\n\n![Tall image](tall.png)\n",
    )
    .expect("write note");
    let entry = Entry {
        name: "note.md".to_owned(),
        path: path.clone(),
        is_dir: false,
        modified: Some(SystemTime::now()),
        preview: None,
        children: None,
    };
    let mut app = App::new(temp.path().to_path_buf(), vec![entry]);
    let mut picker = ImagePicker::halfblocks();
    picker.set_protocol_type(ImageProtocol::Kitty);
    app.image_picker = Some(picker);
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);
    assert!(
        app.reader
            .as_ref()
            .is_some_and(|reader| reader.has_images())
    );

    press(&mut app, KeyCode::Char('/'));
    for character in "targetword".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    let buffer = render_buffer(&mut app, 80, 24);
    let row = buffer
        .content()
        .chunks(80)
        .find(|row| {
            row.iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains("targetword")
        })
        .expect("targetword row");
    let row_text: String = row.iter().map(|cell| cell.symbol()).collect();
    let start = row_text[..row_text.find("targetword").expect("match")]
        .chars()
        .count();
    let cell = &row[start];
    assert_eq!(cell.fg, app.theme.accent);
    assert!(cell.modifier.contains(Modifier::BOLD));
    assert!(cell.modifier.contains(Modifier::REVERSED));

    press(&mut app, KeyCode::Esc);
    let buffer = render_buffer(&mut app, 80, 24);
    assert!(!app.reader.as_ref().expect("reader").is_search_active());
    assert!(
        app.reader
            .as_ref()
            .is_some_and(|reader| reader.has_images())
    );
    let cleared_row = buffer
        .content()
        .chunks(80)
        .find(|row| {
            row.iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains("targetword")
        })
        .expect("restored targetword row");
    let cleared_text: String = cleared_row.iter().map(|cell| cell.symbol()).collect();
    let cleared_start = cleared_text[..cleared_text.find("targetword").expect("match")]
        .chars()
        .count();
    assert!(
        !cleared_row[cleared_start]
            .modifier
            .contains(Modifier::REVERSED)
    );
}

#[test]
fn scrolled_reader_shows_the_end_of_the_note() {
    let markdown = (0..60)
        .map(|index| format!("Paragraph {index:02}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let (_temp, mut app) = reader_app(&markdown);
    app.update(Msg::Resize {
        width: 80,
        height: 12,
    });
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('G'));

    let text = render(&mut app, 80, 12);

    assert!(text.contains("Paragraph 59"));
    assert!(!text.contains("Paragraph 00"));
    assert!(text.contains("100%"));
}

#[test]
fn reader_body_draws_only_the_visible_slice_at_top_middle_and_bottom() {
    let markdown = (0..30)
        .map(|index| format!("Row {index:02}  "))
        .collect::<Vec<_>>()
        .join("\n");
    let (_temp, mut app) = reader_app(&markdown);
    app.update(Msg::Resize {
        width: 80,
        height: 12,
    });
    press(&mut app, KeyCode::Enter);

    let body = |app: &mut App| {
        render_lines(app, 80, 12)[1..11]
            .iter()
            .map(|line| line.trim_end().to_owned())
            .collect::<Vec<_>>()
    };

    app.reader.as_mut().expect("reader").scroll_to(0);
    let top = body(&mut app);
    assert_eq!(top.first().map(String::as_str), Some("Row 00"));
    assert_eq!(top.last().map(String::as_str), Some("Row 09"));

    app.reader.as_mut().expect("reader").scroll_to(10);
    let middle = body(&mut app);
    assert_eq!(middle.first().map(String::as_str), Some("Row 10"));
    assert_eq!(middle.last().map(String::as_str), Some("Row 19"));

    app.reader.as_mut().expect("reader").scroll_to(usize::MAX);
    let expected: Vec<String> = {
        let reader = app.reader.as_ref().expect("reader");
        reader.content().lines[reader.scroll()..]
            .iter()
            .take(10)
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect()
    };
    let bottom = body(&mut app);
    assert_eq!(bottom, expected);
    assert!(bottom.iter().any(|line| line == "Row 29"));
    assert!(bottom.iter().all(|line| line != "Row 19"));
}

#[test]
fn short_and_empty_reader_documents_draw_no_stale_lines() {
    let (_temp, mut app) = reader_app("# Title\n\nShort body.\n");
    app.update(Msg::Resize {
        width: 80,
        height: 12,
    });
    press(&mut app, KeyCode::Enter);
    app.reader.as_mut().expect("reader").scroll_to(usize::MAX);

    let text = render(&mut app, 80, 12);
    assert!(text.contains("Title"));
    assert!(text.contains("Short body."));

    let (_temp, mut app) = reader_app("");
    app.update(Msg::Resize {
        width: 80,
        height: 12,
    });
    press(&mut app, KeyCode::Enter);

    let text = render(&mut app, 80, 12);
    assert!(text.contains("scroll"));
    assert!(text.contains("100%"));
}

#[test]
fn narrow_reader_renders_without_panicking() {
    let (_temp, mut app) = reader_app("# Title\n\nA short note.\n");
    app.update(Msg::Resize {
        width: 20,
        height: 8,
    });
    press(&mut app, KeyCode::Enter);

    let text = render(&mut app, 20, 8);

    assert!(text.contains("Title"));
}

#[test]
fn reader_with_a_kitty_picker_renders_images_without_panicking() {
    use naskah::reader::{ImagePicker, ImageProtocol};

    let temp = tempfile::tempdir().expect("scratch directory");
    let picture = image::RgbImage::from_fn(20, 120, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
    });
    picture
        .save(temp.path().join("tall.png"))
        .expect("write png");
    let path = temp.path().join("note.md");
    fs::write(&path, "![Tall image](tall.png)\n").expect("write note");
    let entry = Entry {
        name: "note.md".to_owned(),
        path: path.clone(),
        is_dir: false,
        modified: Some(SystemTime::now()),
        preview: None,
        children: None,
    };
    let mut app = App::new(temp.path().to_path_buf(), vec![entry]);
    let mut picker = ImagePicker::halfblocks();
    picker.set_protocol_type(ImageProtocol::Kitty);
    app.image_picker = Some(picker);
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);

    let text = render(&mut app, 80, 24);

    assert!(
        app.reader
            .as_ref()
            .is_some_and(|reader| reader.has_images())
    );
    assert!(text.contains("100%"));
    assert!(text.contains("prev/next"));
}

#[test]
fn narrow_layout_truncates_without_panicking() {
    let mut app = App::new(
        PathBuf::from("/a/very/long/path/to/some/notes/directory"),
        vec![
            folder("A folder with a very long name"),
            note("A note with an extremely long title that should truncate.md"),
        ],
    );

    let text = render(&mut app, 30, 8);

    assert!(text.contains("Naskah"));
    assert!(text.contains("…"));
}

#[test]
fn scrolled_list_shows_the_last_entries() {
    let mut app = App::new(
        PathBuf::from("/notes"),
        (0..20)
            .map(|index| note(&format!("Note {index:02}.md")))
            .collect(),
    );
    app.update(Msg::Resize {
        width: 80,
        height: 10,
    });
    press(&mut app, KeyCode::Char('G'));

    let text = render(&mut app, 80, 10);

    assert!(text.contains("Note 19"));
    assert!(!text.contains("Note 00"));
}

fn app_with_description_and_preview() -> (tempfile::TempDir, App) {
    let temp = tempfile::tempdir().expect("scratch directory");
    fs::create_dir(temp.path().join("docs")).expect("create docs");
    fs::write(temp.path().join("docs/guide.md"), "# Guide\n").expect("write guide");
    fs::write(
        temp.path().join("README.md"),
        "---\ndescription: A short guide to the repo\n---\n\n# Body\n",
    )
    .expect("write note");
    let mut entries = naskah::browser::list(temp.path()).expect("list notes");
    // Folder previews/children now arrive via background folder scans.
    for entry in &mut entries {
        if entry.is_dir {
            let scan = naskah::browser::folder_scan(&entry.path);
            entry.preview = scan.preview;
            entry.children = Some(scan.children);
        }
    }
    let app = App::new(temp.path().to_path_buf(), entries);
    (temp, app)
}

#[test]
fn notes_show_front_matter_descriptions_and_folder_previews() {
    use naskah::ui::theme::Theme;
    use ratatui::style::Modifier;

    let (_temp, mut app) = app_with_description_and_preview();

    let text = render(&mut app, 80, 24);

    assert!(text.contains("▌▸  docs"));
    assert!(text.contains("guide ·  now"));
    assert!(text.contains("≡   README  A short guide to the repo"));

    press(&mut app, KeyCode::Char('j'));
    let buffer = render_buffer(&mut app, 80, 24);
    let row = buffer
        .content()
        .chunks(80)
        .find(|row| {
            row.iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains("README")
        })
        .expect("README row");
    let row_text: String = row.iter().map(|cell| cell.symbol()).collect();
    let start = row_text.find("A short guide").expect("description");
    let start = row_text[..start].chars().count();
    assert_eq!(row[start].fg, Theme::default().cursor_fg);
    assert!(row[start].modifier.contains(Modifier::BOLD));
}

#[test]
fn list_columns_drop_in_width_order() {
    let (_temp, mut app) = app_with_description_and_preview();

    let all = render(&mut app, 80, 24);
    assert!(all.contains("A short guide to the repo"));
    assert!(all.contains("guide ·  now"));

    let all_at_gate = render(&mut app, 72, 24);
    assert!(all_at_gate.contains("A short guide to the repo"));

    let no_descriptions = render(&mut app, 71, 24);
    assert!(!no_descriptions.contains("A short guide to the repo"));
    assert!(no_descriptions.contains("guide ·  now"));

    let preview_at_gate = render(&mut app, 56, 24);
    assert!(preview_at_gate.contains("guide ·  now"));

    let no_previews = render(&mut app, 55, 24);
    assert!(!no_previews.contains("guide ·  now"));
    assert!(no_previews.contains("now"));

    let no_dates = render(&mut app, 43, 24);
    assert!(!no_dates.contains("now"));
    assert!(no_dates.contains("FOLDERS 1 ─"));

    let lines = render_lines(&mut app, 31, 24);
    let labels_only = lines.join("");
    assert!(labels_only.contains("FOLDERS"));
    assert!(!labels_only.contains("FOLDERS 1"));
    assert!(!labels_only.contains("now"));
    assert!(labels_only.contains('▸'));
    let folder_section = lines
        .iter()
        .find(|line| line.contains("FOLDERS"))
        .expect("folder section");
    assert_eq!(folder_section.trim_end(), " FOLDERS");
}

#[test]
fn long_descriptions_are_clipped_and_do_not_shorten_titles() {
    let temp = tempfile::tempdir().expect("scratch directory");
    let long_description = "alpha ".repeat(40);
    fs::write(
        temp.path().join("README.md"),
        format!("---\ndescription: {}\n---\nbody\n", long_description.trim()),
    )
    .expect("write note");
    let long_title = "T".repeat(70);
    fs::write(
        temp.path().join(format!("{long_title}.md")),
        "---\ndescription: NEVER SHOWN\n---\nbody\n",
    )
    .expect("write long note");
    let entries = naskah::browser::list(temp.path()).expect("list notes");
    let mut app = App::new(temp.path().to_path_buf(), entries);

    let text = render(&mut app, 80, 24);

    assert!(text.contains("README  alpha"));
    assert!(text.contains('…'));
    assert!(text.contains("now"));
    assert!(!text.contains("NEVER SHOWN"));
}

#[test]
fn rows_have_glyphs_and_state_markers_take_precedence() {
    let mut app = App::new(
        PathBuf::from("/notes"),
        vec![folder("Projects"), note("First.md")],
    );

    let lines = render_lines(&mut app, 80, 24);
    let folder_line = lines
        .iter()
        .find(|line| line.contains("Projects"))
        .expect("folder row");
    assert!(folder_line.starts_with("▌▸  Projects"), "{folder_line:?}");
    let note_line = lines
        .iter()
        .find(|line| line.contains("First"))
        .expect("note row");
    assert!(note_line.starts_with("≡   First"), "{note_line:?}");

    press(&mut app, KeyCode::Char(' '));
    let lines = render_lines(&mut app, 80, 24);
    let folder_line = lines
        .iter()
        .find(|line| line.contains("Projects"))
        .expect("folder row");
    assert!(folder_line.starts_with("▌✓  Projects"), "{folder_line:?}");
    assert!(!folder_line.contains('▸'));

    press(&mut app, KeyCode::Char('j'));
    let lines = render_lines(&mut app, 80, 24);
    let folder_line = lines
        .iter()
        .find(|line| line.contains("Projects"))
        .expect("folder row");
    assert!(folder_line.starts_with("✓   Projects"), "{folder_line:?}");
    assert!(!folder_line.contains('▸'));
    let note_line = lines
        .iter()
        .find(|line| line.contains("First"))
        .expect("note row");
    assert!(note_line.starts_with("▌≡  First"), "{note_line:?}");
}

#[test]
fn cursor_row_styles_glyph_and_preview_with_the_cursor_colors() {
    use naskah::browser::NotePreview;
    use naskah::ui::theme::Theme;
    use ratatui::style::Modifier;

    let mut folder = folder("docs");
    folder.preview = Some(NotePreview {
        title: "latest".to_owned(),
        modified: SystemTime::now(),
    });
    let mut app = App::new(PathBuf::from("/notes"), vec![folder]);
    let buffer = render_buffer(&mut app, 80, 24);
    let row = buffer
        .content()
        .chunks(80)
        .find(|row| {
            row.iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains("docs")
        })
        .expect("folder row");
    let row_text: String = row.iter().map(|cell| cell.symbol()).collect();

    let glyph = row_text.find('▸').expect("folder glyph");
    let glyph = row_text[..glyph].chars().count();
    let theme = Theme::default();
    assert_eq!(row[glyph].fg, theme.cursor_fg);
    assert!(row[glyph].modifier.contains(Modifier::BOLD));

    let preview = row_text.find("latest").expect("preview title");
    let preview = row_text[..preview].chars().count();
    assert_eq!(row[preview].fg, theme.cursor_fg);
    assert_eq!(row[preview].bg, theme.cursor_bg);
    assert!(row[preview].modifier.contains(Modifier::BOLD));
}

#[test]
fn footer_shows_folder_context_with_direct_child_counts_and_hint() {
    let temp = tempfile::tempdir().expect("scratch directory");
    let docs = temp.path().join("docs");
    fs::create_dir_all(docs.join("nested")).expect("create nested");
    fs::write(docs.join("a.md"), "# a\n").expect("write a");
    fs::write(docs.join("b.md"), "# b\n").expect("write b");
    fs::write(docs.join("nested/deep.md"), "# deep\n").expect("write deep");
    let solo = temp.path().join("solo");
    fs::create_dir(&solo).expect("create solo");
    fs::write(solo.join("only.md"), "# only\n").expect("write only");
    let mut entries = naskah::browser::list(temp.path()).expect("list notes");
    for entry in &mut entries {
        if entry.is_dir {
            let scan = naskah::browser::folder_scan(&entry.path);
            entry.preview = scan.preview;
            entry.children = Some(scan.children);
        }
    }
    let mut app = App::new(temp.path().to_path_buf(), entries);

    let lines = render_lines(&mut app, 80, 24);
    let context = lines[lines.len() - 2].trim_end().to_owned();
    assert!(
        context.starts_with("▸ docs/  1 folder · 2 notes"),
        "{context:?}"
    );
    assert!(context.ends_with("Enter to open"), "{context:?}");
    assert!(lines[lines.len() - 1].contains("? help"));

    press(&mut app, KeyCode::Char('j'));
    let lines = render_lines(&mut app, 80, 24);
    let context = lines[lines.len() - 2].trim_end();
    assert!(
        context.starts_with("▸ solo/  0 folders · 1 note"),
        "{context:?}"
    );
    assert!(context.ends_with("Enter to open"));
}

#[test]
fn footer_shows_note_context_with_word_count_and_reading_time() {
    let temp = tempfile::tempdir().expect("scratch directory");
    let body = "word ".repeat(1200);
    fs::write(
        temp.path().join("README.md"),
        format!("---\ndescription: A guide\n---\n\n{body}\n"),
    )
    .expect("write note");
    let entries = naskah::browser::list(temp.path()).expect("list notes");
    let mut app = App::new(temp.path().to_path_buf(), entries);
    let lines = render_lines(&mut app, 80, 24);
    let context = lines[lines.len() - 2].trim_end().to_owned();
    assert!(
        context.starts_with("≡ README.md  1.2k words · 6 min"),
        "{context:?}"
    );
    assert!(!context.contains("modified"), "{context:?}");
    assert!(context.ends_with("Enter to read"), "{context:?}");
}

#[test]
fn footer_shows_zero_words_and_omits_unavailable_metadata() {
    let temp = tempfile::tempdir().expect("scratch directory");
    fs::write(temp.path().join("empty.md"), "").expect("write empty note");
    let entries = naskah::browser::list(temp.path()).expect("list notes");
    let mut app = App::new(temp.path().to_path_buf(), entries);
    let lines = render_lines(&mut app, 80, 24);
    let context = lines[lines.len() - 2].trim_end().to_owned();
    assert!(
        context.starts_with("≡ empty.md  0 words · 0 min"),
        "{context:?}"
    );
    assert!(!context.contains("modified"), "{context:?}");

    let mut missing = App::new(PathBuf::from("/notes"), vec![note("missing.md")]);
    let lines = render_lines(&mut missing, 80, 24);
    let context = lines[lines.len() - 2].trim_end();
    assert!(context.starts_with("≡ missing.md"), "{context:?}");
    assert!(context.ends_with("Enter to read"), "{context:?}");
    assert!(!context.contains("words"));
    assert!(!context.contains("modified"));
}

#[test]
fn empty_listing_has_a_blank_context_and_a_full_footer_rule() {
    let mut app = App::new(PathBuf::from("/notes"), Vec::new());
    let lines = render_lines(&mut app, 80, 24);

    assert_eq!(lines[lines.len() - 2].trim_end(), "");
    assert_eq!(lines[lines.len() - 3], "─".repeat(80));
    assert!(lines[lines.len() - 1].contains("? help"));
}

#[test]
fn footer_drops_the_hint_before_truncating_the_left_text() {
    use naskah::browser::ChildCounts;

    let mut folder = folder("docs");
    folder.children = Some(ChildCounts {
        folders: 1,
        notes: 2,
    });
    let mut app = App::new(PathBuf::from("/notes"), vec![folder]);

    let lines = render_lines(&mut app, 40, 24);
    let context = &lines[lines.len() - 2];
    assert!(context.starts_with("▸ docs/  1 folder · 2 notes"));
    assert!(context.ends_with("Enter to open"));
    assert_eq!(context.chars().count(), 40);

    let lines = render_lines(&mut app, 39, 24);
    let context = &lines[lines.len() - 2];
    assert!(context.starts_with("▸ docs/  1 folder · 2 notes"));
    assert!(!context.contains("Enter to open"));
    assert!(!context.contains('…'));

    let lines = render_lines(&mut app, 20, 24);
    let context = &lines[lines.len() - 2];
    assert!(context.starts_with("▸ docs/"));
    assert!(context.contains('…'));
    assert!(!context.contains("Enter to open"));
}

#[test]
fn footer_hosts_prompts_confirms_status_and_visual_mode_with_help_always_visible() {
    let mut app = App::new(
        PathBuf::from("/notes"),
        vec![folder("docs"), note("note.md")],
    );

    press(&mut app, KeyCode::Char('a'));
    let lines = render_lines(&mut app, 80, 24);
    let context = lines[lines.len() - 2].clone();
    assert!(context.contains("New note: "), "{context:?}");
    assert!(!context.contains("Enter to open"));
    assert!(lines[lines.len() - 1].contains("? help"));
    app.prompt = None;
    app.status = None;

    press(&mut app, KeyCode::Char('d'));
    let lines = render_lines(&mut app, 80, 24);
    assert!(lines[lines.len() - 2].contains("Trash \"docs/\"? (y/N)"));
    assert!(lines[lines.len() - 1].contains("? help"));
    app.confirm = None;

    app.status = Some("saved".to_owned());
    let lines = render_lines(&mut app, 80, 24);
    assert_eq!(lines[lines.len() - 2].trim_end(), "saved");
    assert!(lines[lines.len() - 1].contains("? help"));

    app.status = None;
    app.visual = true;
    let lines = render_lines(&mut app, 80, 24);
    assert!(lines[lines.len() - 2].contains("VISUAL · j/k extend · v commit · esc cancel"));
    assert!(lines[lines.len() - 1].contains("? help"));

    app.visual = false;
    app.error = Some("boom".to_owned());
    let lines = render_lines(&mut app, 80, 24);
    assert!(lines[1].contains("! boom"));
    assert!(lines[lines.len() - 1].contains("? help"));
}

#[test]
fn tiny_terminals_render_without_panicking() {
    let mut app = App::new(
        PathBuf::from("/notes"),
        vec![folder("docs"), note("note.md")],
    );
    for (width, height) in [
        (1, 1),
        (2, 2),
        (3, 3),
        (4, 4),
        (5, 5),
        (8, 4),
        (16, 5),
        (31, 6),
        (32, 7),
        (80, 1),
        (80, 2),
        (80, 4),
        (80, 5),
    ] {
        let _ = render(&mut app, width, height);
    }

    let lines = render_lines(&mut app, 80, 24);
    assert!(lines.last().expect("help line").contains("? help"));
}

#[test]
fn list_rows_use_the_compact_relative_date_labels() {
    use naskah::browser::NotePreview;
    use std::time::Duration;

    let now = SystemTime::now();
    let mut folder = folder("docs");
    folder.preview = Some(NotePreview {
        title: "latest".to_owned(),
        modified: now - Duration::from_secs(3 * 86_400),
    });
    let mut app = App::new(
        PathBuf::from("/notes"),
        vec![
            folder,
            entry(
                "recent.md",
                false,
                Some(now - Duration::from_secs(5 * 3_600)),
            ),
        ],
    );

    let text = render(&mut app, 80, 24);

    assert!(text.contains("latest ·   3d"));
    assert!(text.contains("5h"));
}

#[test]
fn folder_preview_dots_align_and_ages_share_the_right_edge() {
    use naskah::browser::NotePreview;
    use std::time::Duration;

    fn char_pos(line: &str, needle: &str) -> usize {
        let byte = line.find(needle).expect("needle in line");
        line[..byte].chars().count()
    }

    let now = SystemTime::now();
    let mut packaging = entry("packaging", true, None);
    packaging.preview = Some(NotePreview {
        title: "README".to_owned(),
        modified: now - Duration::from_secs(2 * 86_400),
    });
    let mut specs = entry("project-specs", true, None);
    specs.preview = Some(NotePreview {
        title: "ui-redesign".to_owned(),
        modified: now - Duration::from_secs(58 * 60),
    });
    let agents = entry(
        "AGENTS.md",
        false,
        Some(now - Duration::from_secs(5 * 3_600)),
    );
    let readme = entry(
        "README.md",
        false,
        Some(now - Duration::from_secs(8 * 86_400)),
    );

    let mut app = App::new(
        PathBuf::from("/notes"),
        vec![packaging, specs, agents, readme],
    );
    let lines = render_lines(&mut app, 80, 24);
    let list_lines = &lines[2..lines.len() - 3];

    let folder_lines: Vec<&String> = list_lines
        .iter()
        .filter(|line| line.contains('▸'))
        .collect();
    assert_eq!(folder_lines.len(), 2);
    let dots: Vec<usize> = folder_lines
        .iter()
        .map(|line| char_pos(line, "·"))
        .collect();
    assert_eq!(dots[0], dots[1], "{folder_lines:?}");
    assert_eq!(dots[0] + 6, 80, "the four-cell age ends at the right edge");

    let packaging_line = list_lines
        .iter()
        .find(|line| line.contains("packaging"))
        .expect("packaging row");
    let specs_line = list_lines
        .iter()
        .find(|line| line.contains("project-specs"))
        .expect("project-specs row");
    assert!(
        packaging_line.contains("README ·   2d"),
        "{packaging_line:?}"
    );
    assert!(specs_line.contains("ui-redesign ·  58m"), "{specs_line:?}");
    assert!(packaging_line.ends_with("  2d"));
    assert!(specs_line.ends_with(" 58m"));

    let note_lines: Vec<&String> = list_lines
        .iter()
        .filter(|line| line.contains('≡'))
        .collect();
    assert_eq!(note_lines.len(), 2);
    assert!(note_lines[0].ends_with("  5h"), "{:?}", note_lines[0]);
    assert!(note_lines[1].ends_with("  1w"), "{:?}", note_lines[1]);
}

#[test]
fn long_preview_names_are_capped_and_truncated() {
    use naskah::browser::NotePreview;

    let long_title = "very-long-preview-name";
    let mut folder = folder("docs");
    folder.preview = Some(NotePreview {
        title: long_title.to_owned(),
        modified: SystemTime::now(),
    });
    let mut app = App::new(PathBuf::from("/notes"), vec![folder]);

    let lines = render_lines(&mut app, 80, 24);
    let list_lines = &lines[2..lines.len() - 3];
    let row = list_lines
        .iter()
        .find(|line| line.contains("docs"))
        .expect("folder row");

    assert!(!row.contains(long_title), "{row:?}");
    assert!(row.contains("very-long-previ… ·"), "{row:?}");
    assert!(row.ends_with(" now"), "the age stays on the row: {row:?}");
}

#[test]
fn a_custom_theme_recolors_the_browser() {
    use ratatui::style::Color;

    let mut app = App::new(PathBuf::from("/notes"), vec![note("First.md")]);
    app.theme.accent = Color::Rgb(0x11, 0x22, 0x33);
    app.theme.cursor_bg = Color::Rgb(0x44, 0x55, 0x66);

    let buffer = render_buffer(&mut app, 80, 24);

    assert_eq!(
        buffer.cell((0, 0)).expect("brand cell").fg,
        Color::Rgb(0x11, 0x22, 0x33)
    );
    let row = buffer
        .content()
        .chunks(80)
        .find(|row| {
            row.iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains("First")
        })
        .expect("note row");
    let row_text: String = row.iter().map(|cell| cell.symbol()).collect();
    let title = row_text.find("First").expect("title");
    let title = row_text[..title].chars().count();
    assert_eq!(row[title].bg, Color::Rgb(0x44, 0x55, 0x66));
}

#[test]
fn a_custom_theme_recolors_the_reader_chrome() {
    use ratatui::style::Color;

    let (_temp, mut app) = reader_app("# Title\n\nA short note.\n");
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);
    app.theme.accent = Color::Rgb(0x11, 0x22, 0x33);
    app.theme.help_key = Color::Rgb(0x44, 0x55, 0x66);

    let buffer = render_buffer(&mut app, 80, 24);

    assert_eq!(
        buffer.cell((0, 0)).expect("brand cell").fg,
        Color::Rgb(0x11, 0x22, 0x33)
    );
    let help_row = 23;
    let row = &buffer.content()[80 * help_row as usize..80 * (help_row as usize + 1)];
    assert!(
        row.iter()
            .any(|cell| cell.fg == Color::Rgb(0x44, 0x55, 0x66))
    );
}

#[test]
fn theme_frame_colors_fill_the_whole_screen() {
    use ratatui::style::Color;

    let background = Color::Rgb(0x01, 0x02, 0x03);
    let foreground = Color::Rgb(0x04, 0x05, 0x06);
    let mut app = App::new(PathBuf::from("/notes"), Vec::new());
    app.theme.background = Some(background);
    app.theme.foreground = Some(foreground);

    let buffer = render_buffer(&mut app, 80, 24);
    let bad: Vec<_> = buffer
        .content()
        .iter()
        .enumerate()
        .filter(|(_, cell)| cell.bg != background)
        .take(20)
        .map(|(index, cell)| ((index % 80, index / 80), cell.symbol().to_owned(), cell.bg))
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
    let blank = buffer.cell((0, 5)).expect("blank list cell");
    assert_eq!(blank.fg, foreground);

    app.help_visible = true;
    let buffer = render_buffer(&mut app, 80, 24);
    assert!(buffer.content().iter().all(|cell| cell.bg == background));
}

#[test]
fn reader_pending_number_shows_the_preview_and_follow_help() {
    let (_temp, mut app) = reader_app("# Title\n\n[link](https://example.com).\n");
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);

    press(&mut app, KeyCode::Char('1'));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("1 → https://example.com"), "{text}");
    assert!(text.contains("Enter follow"), "{text}");
    assert!(text.contains("Esc cancel"), "{text}");

    press(&mut app, KeyCode::Esc);
    let text = render(&mut app, 80, 24);
    assert!(text.contains("scroll"), "{text}");
    assert!(!text.contains("Enter follow"), "{text}");

    press(&mut app, KeyCode::Char('0'));
    let text = render(&mut app, 80, 24);
    assert!(text.contains("0 → no link"), "{text}");
    press(&mut app, KeyCode::Enter);
    let text = render(&mut app, 80, 24);
    assert!(text.contains("no link 0"), "{text}");
    assert!(app.reader.is_some());
}

#[test]
fn reader_narrow_pending_preview_truncates_without_panicking() {
    let (_temp, mut app) =
        reader_app("# Title\n\n[long link text](https://example.com/a/very/long/target)\n");
    app.update(Msg::Resize {
        width: 22,
        height: 8,
    });
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('1'));

    let text = render(&mut app, 22, 8);
    assert!(text.contains('…'), "{text}");
    assert!(app.reader.is_some());
}

fn code_app(source: &str, name: &str) -> (tempfile::TempDir, App) {
    let temp = tempfile::tempdir().expect("scratch directory");
    let path = temp.path().join(name);
    fs::write(&path, source).expect("write code");
    let entry = Entry {
        name: name.to_owned(),
        path,
        is_dir: false,
        modified: Some(SystemTime::now()),
        preview: None,
        children: None,
    };
    let mut app = App::new(temp.path().to_path_buf(), vec![entry]);
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);
    (temp, app)
}

#[test]
fn code_search_prompt_renders_query_with_block_cursor() {
    use ratatui::style::Modifier;

    let (_temp, mut app) = code_app("let term = 1;\nlet other = term;\n", "main.py");
    press(&mut app, KeyCode::Char('/'));
    for character in "term".chars() {
        press(&mut app, KeyCode::Char(character));
    }

    let buffer = render_buffer(&mut app, 80, 24);
    let help_row = 23;
    let row = &buffer.content()[80 * help_row as usize..80 * (help_row as usize + 1)];
    let help: String = row.iter().map(|cell| cell.symbol()).collect();
    assert!(help.contains("/ term"), "{help}");
    assert!(!help.contains("scroll"), "{help}");

    let slash = row
        .iter()
        .position(|cell| cell.symbol() == "/")
        .expect("prompt slash");
    let cursor = row
        .iter()
        .skip(slash)
        .find(|cell| cell.modifier.contains(Modifier::REVERSED))
        .expect("block cursor");
    assert_eq!(cursor.symbol(), " ");
}

#[test]
fn code_search_confirmed_shows_counter_hints_and_clears() {
    let (_temp, mut app) = code_app(
        "let term = 1;\nlet other = term;\nlet third = term;\n",
        "main.py",
    );
    press(&mut app, KeyCode::Char('/'));
    for character in "term".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);

    let text = render(&mut app, 80, 24);
    assert!(text.contains("1/3 · /term"), "{text}");
    assert!(text.contains("n/N next/prev · esc clear"), "{text}");
    assert!(!text.contains("scroll"), "{text}");

    press(&mut app, KeyCode::Esc);
    let text = render(&mut app, 80, 24);
    assert!(!text.contains("/term"), "{text}");
    assert!(text.contains("scroll"), "{text}");
    assert!(app.code_view.is_some());

    press(&mut app, KeyCode::Char('/'));
    for character in "zzz".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);
    let text = render(&mut app, 80, 24);
    assert!(text.contains("0/0 · /zzz"), "{text}");
    assert!(text.contains("n/N next/prev · esc clear"), "{text}");
}

#[test]
fn code_search_help_precedence_keeps_prompt_and_error_rules() {
    let (_temp, mut app) = code_app("let term = 1;\nlet other = term;\n", "main.py");
    press(&mut app, KeyCode::Char('/'));
    for character in "term".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);

    app.error = Some("boom".to_owned());
    let text = render(&mut app, 80, 24);
    assert!(text.contains("! boom"), "{text}");
    assert!(!text.contains("1/2 · /term"), "{text}");

    app.error = None;
    app.watcher_error = Some("watch failed".to_owned());
    let text = render(&mut app, 80, 24);
    assert!(text.contains("! watch failed"), "{text}");
    assert!(!text.contains("1/2 · /term"), "{text}");

    app.watcher_error = None;
    let text = render(&mut app, 80, 24);
    assert!(text.contains("1/2 · /term"), "{text}");

    press(&mut app, KeyCode::Char('/'));
    press(&mut app, KeyCode::Char('o'));
    press(&mut app, KeyCode::Char('k'));
    app.error = Some("late error".to_owned());
    let text = render(&mut app, 80, 24);
    assert!(text.contains("/ ok"), "{text}");
    assert!(!text.contains("! late error"), "{text}");
}

#[test]
fn code_search_narrow_and_zero_width_renders_without_panicking() {
    let (_temp, mut app) = code_app("let searchable = 1;\n", "main.py");
    app.update(Msg::Resize {
        width: 10,
        height: 6,
    });
    press(&mut app, KeyCode::Char('/'));
    for character in "searchable".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    let text = render(&mut app, 10, 6);
    assert!(text.contains('…'), "{text}");
    let buffer = render_buffer(&mut app, 10, 6);
    let help_row = 5;
    let row = &buffer.content()[10 * help_row..10 * (help_row + 1)];
    assert!(
        row.iter()
            .any(|cell| cell.modifier.contains(ratatui::style::Modifier::REVERSED)),
        "block cursor stays visible in narrow prompt"
    );

    press(&mut app, KeyCode::Enter);
    let text = render(&mut app, 10, 6);
    assert!(text.contains("1/1"), "{text}");

    let _ = render_buffer(&mut app, 0, 0);
    let _ = render(&mut app, 1, 1);
    assert!(app.code_view.is_some());
}

#[test]
fn code_search_highlights_current_and_other_matches_preserving_syntax_styles() {
    use ratatui::style::Modifier;

    let (_temp, mut app) = code_app("def term(term):\n    return term\n", "main.py");
    let before = render_buffer(&mut app, 80, 24);
    let before_row = before
        .content()
        .chunks(80)
        .find(|row| {
            row.iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains("def term")
        })
        .expect("source row");
    let before_text: String = before_row.iter().map(|cell| cell.symbol()).collect();
    let def_index = before_text[..before_text.find("def").expect("def")]
        .chars()
        .count();
    let keyword_style = before_row[def_index].clone();

    press(&mut app, KeyCode::Char('/'));
    for character in "term".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);

    let buffer = render_buffer(&mut app, 80, 24);
    let row = buffer
        .content()
        .chunks(80)
        .find(|row| {
            row.iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains("def term")
        })
        .expect("highlighted source row");
    let row_text: String = row.iter().map(|cell| cell.symbol()).collect();
    let first = row_text.find("term").expect("first match");
    let first = row_text[..first].chars().count();
    let second = row_text[first + 1..].find("term").expect("second match");
    let second = first + 1 + row_text[first + 1..][..second].chars().count();

    assert_eq!(row[first].fg, app.theme.accent);
    assert!(row[first].modifier.contains(Modifier::BOLD));
    assert!(row[first].modifier.contains(Modifier::REVERSED));

    assert_eq!(row[second].fg, app.theme.accent);
    assert!(!row[second].modifier.contains(Modifier::REVERSED));

    let def = row_text.find("def").expect("def");
    let def = row_text[..def].chars().count();
    assert_eq!(row[def], keyword_style, "syntax style is preserved");
}

#[test]
fn code_search_highlights_scrolled_rows_at_global_line_indices() {
    use ratatui::style::Modifier;

    let mut source = String::new();
    for line in 0..40 {
        if line == 30 {
            source.push_str("let needle = 30;\n");
        } else {
            source.push_str(&format!("let line_{line} = {line};\n"));
        }
    }
    let (_temp, mut app) = code_app(&source, "main.py");
    app.update(Msg::Resize {
        width: 80,
        height: 8,
    });
    press(&mut app, KeyCode::Char('/'));
    for character in "needle".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);

    let buffer = render_buffer(&mut app, 80, 8);
    let rows: Vec<(String, bool)> = buffer
        .content()
        .chunks(80)
        .map(|row| {
            let text: String = row.iter().map(|cell| cell.symbol()).collect();
            let reversed = row
                .iter()
                .any(|cell| cell.modifier.contains(Modifier::REVERSED));
            (text, reversed)
        })
        .collect();
    let match_rows: Vec<_> = rows
        .iter()
        .filter(|(text, _)| text.contains("let needle"))
        .collect();
    assert_eq!(match_rows.len(), 1, "{rows:?}");
    assert!(match_rows[0].1, "current match is reversed: {rows:?}");
    assert_eq!(
        rows.iter().filter(|(_, reversed)| *reversed).count(),
        1,
        "only the current match row is reversed: {rows:?}"
    );
}

#[test]
fn code_search_survives_reload_and_resize() {
    let temp = tempfile::tempdir().expect("scratch directory");
    let path = temp.path().join("main.py");
    fs::write(
        &path,
        "let term = 1;\nlet other = term;\nlet more = term;\n",
    )
    .expect("write code");
    let entry = Entry {
        name: "main.py".to_owned(),
        path: path.clone(),
        is_dir: false,
        modified: Some(SystemTime::now()),
        preview: None,
        children: None,
    };
    let mut app = App::new(temp.path().to_path_buf(), vec![entry]);
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('/'));
    for character in "term".chars() {
        press(&mut app, KeyCode::Char(character));
    }
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('n'));
    assert!(render(&mut app, 80, 24).contains("2/3 · /term"));

    fs::write(
        &path,
        "let header = 0;\nlet term = 1;\nlet other = term;\nlet more = term;\n",
    )
    .expect("rewrite code");
    let before = fs::metadata(&path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let file = fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open for mtime");
    file.set_modified(before + std::time::Duration::from_secs(2))
        .expect("set mtime");
    app.apply_note_changed(&path);

    let text = render(&mut app, 60, 12);
    assert!(text.contains("2/3 · /term"), "{text}");
    assert!(text.contains("n/N next/prev · esc clear"), "{text}");
    assert!(
        app.code_view
            .as_ref()
            .is_some_and(|viewer| viewer.is_search_active())
    );
}

#[test]
fn reader_ambiguous_chooser_renders_candidates_overlay() {
    let temp = tempfile::tempdir().expect("temp dir");
    fs::write(temp.path().join("index.md"), "# Home\n\n[shared](Shared)\n").expect("write");
    fs::create_dir_all(temp.path().join("a")).expect("mkdir");
    fs::create_dir_all(temp.path().join("b")).expect("mkdir");
    fs::write(temp.path().join("a/Shared.md"), "# Shared A\n").expect("write");
    fs::write(temp.path().join("b/Shared.md"), "# Shared B\n").expect("write");
    let entries = naskah::browser::list(temp.path()).expect("list");
    let mut app = App::new(temp.path().to_path_buf(), entries);
    app.update(Msg::IndexLoaded {
        index: naskah::links::NoteIndex::scan(temp.path(), true),
        wikilinks: true,
    });
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    app.cursor = app
        .entries
        .iter()
        .position(|entry| entry.name == "index.md")
        .expect("index entry");
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('1'));
    press(&mut app, KeyCode::Enter);

    let text = render(&mut app, 80, 24);
    assert!(text.contains("choose a link number"), "{text}");
    assert!(text.contains("Choose link 1 (2 matches)"), "{text}");
    assert!(text.contains("a/Shared.md"), "{text}");
    assert!(text.contains("b/Shared.md"), "{text}");
}
