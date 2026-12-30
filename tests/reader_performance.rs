//! Opt-in reader performance measurements with deterministic notes.
//!
//! Run all measurements with:
//! `cargo test --test reader_performance -- --ignored --nocapture`
//!
//! These tests print timings for comparison before and after reader changes;
//! they intentionally make no timing assertions.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use naskah::app::ReaderLinkView;
use naskah::images::ImageStore;
use naskah::reader::{self, Reader};
use naskah::ui::{self, theme::Theme};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

const PARAGRAPH_COUNT: usize = 1_000;
const OPEN_ITERATIONS: usize = 5;
const DRAW_ITERATIONS: usize = 20;
const WIDTH: u16 = 100;
const HEIGHT: u16 = 30;
const VIEWPORT: usize = (HEIGHT - reader::CHROME_ROWS) as usize;

struct Fixture {
    _temp: tempfile::TempDir,
    path: PathBuf,
    bytes: usize,
}

impl Fixture {
    fn new(markdown: &str) -> Self {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, markdown).expect("write note");
        Self {
            _temp: temp,
            path,
            bytes: markdown.len(),
        }
    }
}

fn plain_note() -> String {
    let paragraphs = (0..PARAGRAPH_COUNT)
        .map(|index| {
            format!(
                "Paragraph {index:04} contains deterministic plain Markdown text for reader performance measurements. \
                 It has enough words to wrap across lines without using links, images, or code blocks."
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    format!("# Reader performance fixture\n\n{paragraphs}\n")
}

fn link_heavy_note() -> String {
    let paragraphs = (0..PARAGRAPH_COUNT)
        .map(|index| {
            format!(
                "Paragraph {index:04} contains [deterministic link {index:04}](https://example.com/notes/{index:04}) \
                 and enough trailing plain text to wrap across lines for reader performance measurements."
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    format!("# Reader link performance fixture\n\n{paragraphs}\n")
}

fn open_reader(path: &Path, images: ImageStore) -> Reader {
    Reader::open(path, WIDTH, VIEWPORT, None, images).expect("open reader")
}

fn draw_reader(terminal: &mut Terminal<TestBackend>, reader: &mut Reader, theme: &Theme) {
    let link_view = ReaderLinkView::default();
    terminal
        .draw(|frame| {
            let area = frame.area();
            ui::reader::draw(frame, reader, theme, None, &link_view, None, area);
        })
        .expect("draw reader");
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

fn microseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000_000.0
}

fn mean(samples: &[Duration]) -> Duration {
    samples.iter().sum::<Duration>() / samples.len() as u32
}

fn measure_open_and_first_draw(label: &str, markdown: &str) {
    let fixture = Fixture::new(markdown);
    let theme = Theme::default();
    let mut open_samples = Vec::with_capacity(OPEN_ITERATIONS);
    let mut first_draw_samples = Vec::with_capacity(OPEN_ITERATIONS);

    println!(
        "\n{label}: {PARAGRAPH_COUNT} paragraphs, {} bytes, {WIDTH}x{HEIGHT} terminal",
        fixture.bytes
    );

    for iteration in 0..OPEN_ITERATIONS {
        let images = ImageStore::new();
        let started = Instant::now();
        let mut reader = open_reader(&fixture.path, images);
        open_samples.push(started.elapsed());

        if iteration == 0 {
            println!("rendered lines: {}", reader.content().lines.len());
        }

        // Use a fresh backend so every sample includes that reader's cold first draw.
        let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).expect("test terminal");
        let started = Instant::now();
        draw_reader(&mut terminal, &mut reader, &theme);
        first_draw_samples.push(started.elapsed());
    }

    for (iteration, (open, draw)) in open_samples.iter().zip(&first_draw_samples).enumerate() {
        println!(
            "  iteration {}: open {:.3} ms; first draw {:.3} ms; combined {:.3} ms",
            iteration + 1,
            milliseconds(*open),
            milliseconds(*draw),
            milliseconds(*open + *draw),
        );
    }
    let mean_open = mean(&open_samples);
    let mean_draw = mean(&first_draw_samples);
    println!(
        "  mean over {OPEN_ITERATIONS}: open {:.3} ms; first draw {:.3} ms; combined {:.3} ms",
        milliseconds(mean_open),
        milliseconds(mean_draw),
        milliseconds(mean_open + mean_draw),
    );
}

#[test]
#[ignore = "opt-in performance measurement; run with --ignored --nocapture"]
fn large_plain_open_and_first_draw() {
    measure_open_and_first_draw("large plain open + first draw", &plain_note());
}

#[test]
#[ignore = "opt-in performance measurement; run with --ignored --nocapture"]
fn link_heavy_open_and_first_draw() {
    measure_open_and_first_draw("link-heavy open + first draw", &link_heavy_note());
}

#[test]
#[ignore = "opt-in performance measurement; run with --ignored --nocapture"]
fn large_plain_repeated_draws_and_scrolls_at_middle() {
    let fixture = Fixture::new(&plain_note());
    let theme = Theme::default();
    let mut reader = open_reader(&fixture.path, ImageStore::new());
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).expect("test terminal");

    reader.scroll_to(reader.max_scroll() / 2);
    draw_reader(&mut terminal, &mut reader, &theme); // Warm-up excluded from samples.
    reader.scroll_to(reader.max_scroll() / 2);
    let middle = reader.scroll();
    let max_scroll = reader.max_scroll();
    assert!(middle > 0 && middle < max_scroll);

    let mut draw_samples = Vec::with_capacity(DRAW_ITERATIONS);
    let mut scroll_pair_samples = Vec::with_capacity(DRAW_ITERATIONS);
    for _ in 0..DRAW_ITERATIONS {
        let started = Instant::now();
        draw_reader(&mut terminal, &mut reader, &theme);
        draw_samples.push(started.elapsed());

        let started = Instant::now();
        reader.scroll_by(1);
        reader.scroll_by(-1);
        scroll_pair_samples.push(started.elapsed());
        assert_eq!(reader.scroll(), middle);
    }

    let total_draw = draw_samples.iter().sum::<Duration>();
    let total_scroll_pairs = scroll_pair_samples.iter().sum::<Duration>();
    println!(
        "\nlarge plain repeated draws + scrolls: {} bytes, {rendered_lines} rendered lines, \
         middle line {middle} of max {max_scroll}, {DRAW_ITERATIONS} iterations",
        fixture.bytes,
        rendered_lines = reader.content().lines.len(),
    );
    println!(
        "  draws: total {:.3} ms; mean {:.3} ms/draw (warm-up excluded)",
        milliseconds(total_draw),
        milliseconds(mean(&draw_samples)),
    );
    println!(
        "  scrolls: total {:.3} ms for {DRAW_ITERATIONS} down/up pairs; mean {:.3} µs/pair",
        milliseconds(total_scroll_pairs),
        microseconds(mean(&scroll_pair_samples)),
    );
}
