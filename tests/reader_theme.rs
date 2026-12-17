use std::fs;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use naskah::app::{App, Msg};
use naskah::images::ImageStore;
use naskah::reader::Reader;
use naskah::ui::theme::{SyntaxTheme, Theme};
use ratatui::style::{Color, Modifier};

const MARKDOWN: &str = "\
# Heading

A [link](https://example.com) here.

```python
if True:
    print(\"hi\")
```
";

fn themed_reader(markdown: &str, theme: &Theme) -> (tempfile::TempDir, Reader) {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("note.md");
    fs::write(&path, markdown).expect("write note");
    let reader = Reader::open_with_theme(&path, 60, 20, None, ImageStore::new(), theme)
        .expect("open reader");
    (temp, reader)
}

fn has_span(reader: &Reader, text: &str, fg: Color, bg: Option<Color>) -> bool {
    reader.content().lines.iter().any(|line| {
        line.spans.iter().any(|span| {
            span.content.contains(text) && span.style.fg == Some(fg) && span.style.bg == bg
        })
    })
}

#[test]
fn reader_uses_the_themed_markdown_colors() {
    let mut theme = Theme::default();
    theme.reader.link = Color::Rgb(0x11, 0x22, 0x33);
    theme.reader.h1 = Color::Rgb(0x44, 0x55, 0x66);
    theme.reader.h1_background = Color::Rgb(0x77, 0x88, 0x99);

    let (_temp, reader) = themed_reader(MARKDOWN, &theme);

    assert!(has_span(
        &reader,
        "Heading",
        Color::Rgb(0x44, 0x55, 0x66),
        Some(Color::Rgb(0x77, 0x88, 0x99))
    ));
    assert!(has_span(
        &reader,
        "link",
        Color::Rgb(0x11, 0x22, 0x33),
        None
    ));
    let heading = reader
        .content()
        .lines
        .iter()
        .flat_map(|line| &line.spans)
        .find(|span| span.content.contains("Heading"))
        .expect("heading span");
    assert!(heading.style.add_modifier.contains(Modifier::BOLD));
}

#[test]
fn syntax_tokens_recolor_code_blocks() {
    let mut theme = Theme::default();
    theme.syntax = Some(SyntaxTheme {
        keyword: Color::Rgb(0xaa, 0xbb, 0xcc),
        string: Color::Rgb(0xdd, 0xee, 0xff),
        ..SyntaxTheme::default()
    });

    let (_temp, reader) = themed_reader(MARKDOWN, &theme);

    assert!(has_span(&reader, "if", Color::Rgb(0xaa, 0xbb, 0xcc), None));
    assert!(has_span(&reader, "hi", Color::Rgb(0xdd, 0xee, 0xff), None));
    assert!(has_span(
        &reader,
        "True",
        SyntaxTheme::default().constant,
        None
    ));
}

#[test]
fn resize_and_reload_keep_the_reader_theme() {
    let mut theme = Theme::default();
    theme.reader.link = Color::Rgb(0x11, 0x22, 0x33);
    let (temp, mut reader) = themed_reader(MARKDOWN, &theme);

    reader.resize(30, 20).expect("resize reader");
    assert!(has_span(
        &reader,
        "link",
        Color::Rgb(0x11, 0x22, 0x33),
        None
    ));

    let path = temp.path().join("note.md");
    fs::write(&path, format!("{MARKDOWN}\nAppended paragraph.\n")).expect("rewrite note");
    reader.reload().expect("reload reader");
    assert!(has_span(
        &reader,
        "link",
        Color::Rgb(0x11, 0x22, 0x33),
        None
    ));
}

#[test]
fn opening_a_note_uses_the_app_theme_for_the_reader() {
    let temp = tempfile::tempdir().expect("temp dir");
    let path = temp.path().join("note.md");
    fs::write(&path, "A [link](https://example.com) here.\n").expect("write note");
    let entries = naskah::browser::list(temp.path()).expect("list notes");
    let mut app = App::new(temp.path().to_path_buf(), entries);
    app.theme.reader.link = Color::Rgb(0x11, 0x22, 0x33);
    app.update(Msg::Resize {
        width: 80,
        height: 24,
    });
    app.update(Msg::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));

    let reader = app.reader.as_ref().expect("reader opened");
    assert!(has_span(reader, "link", Color::Rgb(0x11, 0x22, 0x33), None));
}
