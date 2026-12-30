//! Read-only code and text viewer: capped UTF-8 reads, syntax highlighting,
//! in-file search, and scroll state.
//!
//! Files are read synchronously when opened. Anything that is not regular
//! readable UTF-8 text, or exceeds the byte or line cap, is rejected with a
//! typed error and never rendered. Highlighting uses syntect's default syntax
//! set, loaded lazily on the first open, and the active theme's `[syntax]`
//! palette (falling back to the built-in syntax palette when unset).

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Style as SyntectStyle, Theme as SyntectTheme};
use syntect::parsing::{SyntaxReference, SyntaxSet};
use thiserror::Error;
use unicode_width::UnicodeWidthChar;

use crate::reader_search::{HighlightRange, MatchRange, SearchSnapshot, SearchState};
use crate::ui::theme::Theme;

/// Rows reserved for the viewer header, footer rule, and help row.
pub const CHROME_ROWS: u16 = 3;

/// Largest file the viewer reads, in bytes.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Largest number of lines the viewer reads.
pub const MAX_LINES: usize = 100_000;

/// Tab stop width in terminal cells.
pub const TAB_WIDTH: usize = 4;

/// Largest scrollable content height, in rows, for a fullscreen `height`.
pub fn content_height(height: u16) -> usize {
    height.saturating_sub(CHROME_ROWS) as usize
}

/// Size and modification time of a file when it was loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    Some(FileStamp {
        len: metadata.len(),
        modified: metadata.modified().ok(),
    })
}

/// Errors from opening or reloading a code file.
#[derive(Debug, Error)]
pub enum CodeError {
    #[error("could not read {}: {source}", .path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("{} is too large to read", .path.display())]
    TooLarge { path: PathBuf },

    #[error("{} has too many lines to read", .path.display())]
    TooManyLines { path: PathBuf },

    #[error("{} is not UTF-8 text", .path.display())]
    NotText { path: PathBuf },
}

/// A code or text file loaded into the read-only viewer.
pub struct CodeViewer {
    path: PathBuf,
    lines: Vec<Line<'static>>,
    stamp: Option<FileStamp>,
    syntax: Option<&'static SyntaxReference>,
    render_theme: SyntectTheme,
    viewport: usize,
    scroll: usize,
    search: CodeSearch,
}

/// In-file search state over the code viewer's rendered lines.
#[derive(Debug, Default)]
pub struct CodeSearch {
    state: SearchState,
}

impl CodeSearch {
    /// Query text, verbatim (not trimmed).
    pub fn query(&self) -> &str {
        self.state.query()
    }

    /// Whether the query prompt is currently being edited.
    pub fn editing(&self) -> bool {
        self.state.editing()
    }

    /// Whether a search is editing or has a non-empty confirmed query.
    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }

    /// All matches in document order.
    pub fn matches(&self) -> &[MatchRange] {
        self.state.matches()
    }

    /// Zero-based index of the current match, if any.
    pub fn current_index(&self) -> Option<usize> {
        self.state.current_index()
    }

    /// Current match, if any.
    pub fn current_match(&self) -> Option<MatchRange> {
        self.state.current_match()
    }

    /// One-based position of the current match, or zero when there is none.
    pub fn position(&self) -> usize {
        self.state.position()
    }

    /// Total number of matches.
    pub fn total(&self) -> usize {
        self.state.total()
    }

    /// Highlight ranges on `line`, each marked if it is the current match.
    pub fn highlights(&self, line: usize) -> Vec<HighlightRange> {
        self.state.highlights(line)
    }

    fn begin(&mut self, anchor_line: usize) {
        self.state.begin(anchor_line);
    }

    fn clear(&mut self) {
        self.state.clear();
    }

    fn update_query(&mut self, query: &str, lines: &[Line<'_>]) {
        self.state.update_query(query, lines);
    }

    fn confirm(&mut self) {
        self.state.confirm();
    }

    fn cancel(&mut self) {
        self.state.cancel();
    }

    fn next(&mut self) -> bool {
        self.state.next()
    }

    fn previous(&mut self) -> bool {
        self.state.previous()
    }

    fn snapshot(&self, lines: &[Line<'_>]) -> SearchSnapshot {
        self.state.snapshot(lines)
    }

    fn recompute(&mut self, lines: &[Line<'_>], snapshot: SearchSnapshot) {
        self.state.recompute(lines, snapshot);
    }
}

impl std::fmt::Debug for CodeViewer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeViewer")
            .field("path", &self.path)
            .field("lines", &self.lines.len())
            .field("viewport", &self.viewport)
            .field("scroll", &self.scroll)
            .finish()
    }
}

/// Text read from disk with tab-expanded lines and its file stamp.
struct LoadedText {
    lines: Vec<String>,
    stamp: Option<FileStamp>,
}

/// Read `path` with the byte, binary, UTF-8, and line caps applied.
fn load_text(path: &Path) -> Result<LoadedText, CodeError> {
    let metadata = fs::metadata(path).map_err(|source| CodeError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.is_file() {
        return Err(CodeError::Read {
            path: path.to_path_buf(),
            source: io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"),
        });
    }
    if metadata.len() > MAX_BYTES {
        return Err(CodeError::TooLarge {
            path: path.to_path_buf(),
        });
    }

    let file = File::open(path).map_err(|source| CodeError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| CodeError::Read {
            path: path.to_path_buf(),
            source,
        })?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(CodeError::TooLarge {
            path: path.to_path_buf(),
        });
    }
    if bytes.contains(&0) {
        return Err(CodeError::NotText {
            path: path.to_path_buf(),
        });
    }
    let text = String::from_utf8(bytes).map_err(|_| CodeError::NotText {
        path: path.to_path_buf(),
    })?;

    let source_lines: Vec<&str> = text.lines().collect();
    if source_lines.len() > MAX_LINES {
        return Err(CodeError::TooManyLines {
            path: path.to_path_buf(),
        });
    }
    let stamp = file_stamp(path);
    Ok(LoadedText {
        lines: source_lines
            .into_iter()
            .map(expand_tabs)
            .collect::<Vec<_>>(),
        stamp,
    })
}

/// The default syntect syntax set, loaded once on first use.
fn syntax_set() -> &'static SyntaxSet {
    static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAX_SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

/// Look up a syntax by file name/extension, falling back to a first-line
/// match; unknown or unreadable paths simply return `None` (plain text).
fn find_syntax(path: &Path) -> Option<&'static SyntaxReference> {
    syntax_set().find_syntax_for_file(path).ok().flatten()
}

/// Expand tabs to [`TAB_WIDTH`] space stops, counting display columns.
fn expand_tabs(line: &str) -> String {
    if !line.contains('\t') {
        return line.to_owned();
    }
    let mut expanded = String::with_capacity(line.len() + 8);
    let mut column = 0usize;
    for character in line.chars() {
        if character == '\t' {
            let spaces = TAB_WIDTH - column % TAB_WIDTH;
            expanded.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        } else {
            expanded.push(character);
            column += UnicodeWidthChar::width(character).unwrap_or(0);
        }
    }
    expanded
}

/// Highlight tab-expanded lines into ratatui lines.
///
/// Without a matching syntax every line is plain text in the syntax theme's
/// text color, never an error.
fn highlight(
    lines: &[String],
    syntax: Option<&SyntaxReference>,
    theme: &SyntectTheme,
) -> Vec<Line<'static>> {
    let plain = plain_style(theme);
    let Some(syntax) = syntax else {
        return lines
            .iter()
            .map(|line| Line::from(Span::styled(line.clone(), plain)))
            .collect();
    };

    let set = syntax_set();
    let mut highlighter = HighlightLines::new(syntax, theme);
    lines
        .iter()
        .map(|line| {
            let mut source = String::with_capacity(line.len() + 1);
            source.push_str(line);
            source.push('\n');
            match highlighter.highlight_line(&source, set) {
                Ok(regions) => {
                    let spans: Vec<Span<'static>> = regions
                        .into_iter()
                        .filter_map(|(style, text)| {
                            let text = text.strip_suffix('\n').unwrap_or(text);
                            (!text.is_empty())
                                .then(|| Span::styled(text.to_owned(), syntect_style(style)))
                        })
                        .collect();
                    Line::from(spans)
                }
                Err(_) => Line::from(Span::styled(line.clone(), plain)),
            }
        })
        .collect()
}

/// Convert a syntect highlight style to a ratatui style.
fn syntect_style(style: SyntectStyle) -> Style {
    let mut out = Style::default().fg(Color::Rgb(
        style.foreground.r,
        style.foreground.g,
        style.foreground.b,
    ));
    if style.font_style.contains(FontStyle::BOLD) {
        out = out.add_modifier(Modifier::BOLD);
    }
    if style.font_style.contains(FontStyle::ITALIC) {
        out = out.add_modifier(Modifier::ITALIC);
    }
    if style.font_style.contains(FontStyle::UNDERLINE) {
        out = out.add_modifier(Modifier::UNDERLINED);
    }
    out
}

/// Plain text style in the syntax theme's text color.
fn plain_style(theme: &SyntectTheme) -> Style {
    theme
        .settings
        .foreground
        .map_or_else(Style::default, |color| {
            Style::default().fg(Color::Rgb(color.r, color.g, color.b))
        })
}

impl CodeViewer {
    /// Read `path` for a reading area `viewport` rows tall using `theme`.
    ///
    /// Returns an error for unreadable, binary/non-UTF-8, or over-cap files.
    pub fn open(path: &Path, viewport: usize, theme: &Theme) -> Result<Self, CodeError> {
        let syntax = find_syntax(path);
        let render_theme = theme.code_syntax_theme();
        let loaded = load_text(path)?;
        let lines = highlight(&loaded.lines, syntax, &render_theme);
        Ok(Self {
            path: path.to_path_buf(),
            lines,
            stamp: loaded.stamp,
            syntax,
            render_theme,
            viewport,
            scroll: 0,
            search: CodeSearch::default(),
        })
    }

    /// Path of the file being viewed.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Highlighted, tab-expanded lines ready to render.
    pub fn lines(&self) -> &[Line<'static>] {
        &self.lines
    }

    /// Number of source lines in the file.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// First visible line.
    pub fn scroll(&self) -> usize {
        self.scroll
    }

    /// Largest valid scroll offset, or zero when the file fits on screen.
    pub fn max_scroll(&self) -> usize {
        self.lines.len().saturating_sub(self.viewport)
    }

    /// Inclusive one-based range of source lines currently visible, from
    /// the first to the last line shown. Uses the scroll offset clamped to
    /// [`Self::max_scroll`], matching how rendering skips lines. Returns
    /// `None` for an empty file or a zero-height viewport.
    pub fn visible_line_range(&self) -> Option<(usize, usize)> {
        let count = self.line_count();
        if count == 0 || self.viewport == 0 {
            return None;
        }
        let first = self.scroll.min(self.max_scroll());
        let end = first.saturating_add(self.viewport).min(count);
        (first < end).then(|| (first + 1, end))
    }

    /// Scroll position as a whole percentage. A file that fits reads as 100%.
    pub fn percent(&self) -> u16 {
        let max = self.max_scroll();
        if max == 0 {
            100
        } else {
            ((self.scroll as u32 * 100 + max as u32 / 2) / max as u32) as u16
        }
    }

    /// Update the drawing width and viewport height, clamping the scroll.
    ///
    /// Lines never wrap: `width` is applied by clipping at draw time, so a
    /// resize only changes how many lines fit and keeps the scroll offset.
    pub fn resize(&mut self, _width: u16, viewport: usize) {
        self.viewport = viewport;
        self.clamp();
    }

    /// Re-read the file when its stamp changed since the last load.
    ///
    /// Returns `Ok(true)` when the content reloaded, `Ok(false)` when the
    /// stamp is unchanged, and `Err` when the file is now unreadable or over
    /// cap; on error the previous content is kept.
    pub fn reload_if_changed(&mut self) -> Result<bool, CodeError> {
        let current = file_stamp(&self.path);
        if current.is_some() && current == self.stamp {
            return Ok(false);
        }
        self.reload().map(|()| true)
    }

    /// Re-read the file from disk, clamping the scroll offset to the new
    /// content and recomputing active search matches without moving the
    /// viewport.
    ///
    /// On error the previous content and search state stay in place and the
    /// error is returned to the caller.
    pub fn reload(&mut self) -> Result<(), CodeError> {
        let loaded = load_text(&self.path)?;
        let lines = highlight(&loaded.lines, self.syntax, &self.render_theme);
        let search_snapshot = self.search.snapshot(&self.lines);
        self.lines = lines;
        self.stamp = loaded.stamp;
        self.search.recompute(&self.lines, search_snapshot);
        self.clamp();
        Ok(())
    }

    /// Scroll by a number of rendered lines.
    pub fn scroll_by(&mut self, delta: isize) {
        let next = if delta < 0 {
            self.scroll.saturating_sub(delta.unsigned_abs())
        } else {
            self.scroll.saturating_add(delta as usize)
        };
        self.scroll = next.min(self.max_scroll());
    }

    /// Scroll by a number of viewport pages.
    pub fn page_by(&mut self, pages: isize) {
        self.scroll_by(pages.saturating_mul(self.viewport.max(1) as isize));
    }

    /// Jump to the first line.
    pub fn top(&mut self) {
        self.scroll = 0;
    }

    /// Jump to the last page of lines.
    pub fn bottom(&mut self) {
        self.scroll = self.max_scroll();
    }

    /// Jump to a specific line, clamped to the scrollable range.
    pub fn scroll_to(&mut self, scroll: usize) {
        self.scroll = scroll.min(self.max_scroll());
    }

    /// Go to a one-based source line.
    ///
    /// `0` goes to the top, and any line past the last line — including a
    /// saturated `usize::MAX` — goes to the bottom. A target already
    /// visible leaves the viewport where it is; an offscreen target is
    /// centered when possible and then clamped to the file boundaries.
    /// Unlike [`Self::scroll_to`], which takes a zero-based scroll offset,
    /// this takes a one-based source line. An empty file stays clamped at
    /// the top.
    pub fn go_to_line(&mut self, line: usize) {
        self.clamp();
        let count = self.line_count();
        if count == 0 || line == 0 {
            self.scroll = 0;
            return;
        }
        if line > count {
            self.scroll = self.max_scroll();
            return;
        }
        let target = line - 1;
        if let Some((first, last)) = self.visible_line_range()
            && (first..=last).contains(&line)
        {
            return;
        }
        self.scroll = target
            .saturating_sub(self.viewport / 2)
            .min(self.max_scroll());
    }

    /// In-file search state over the rendered code lines.
    pub fn search(&self) -> &CodeSearch {
        &self.search
    }

    /// Open the search prompt, clearing any prior search and anchoring live
    /// selection at the current scroll line.
    pub fn start_search(&mut self) {
        self.search.begin(self.scroll);
    }

    /// Clear all search state without moving the scroll position.
    pub fn clear_search(&mut self) {
        self.search.clear();
    }

    /// Replace the live query, recomputing matches and scrolling the current
    /// match into view. An empty query clears matches without scrolling.
    pub fn update_search_query(&mut self, query: &str) {
        self.search.update_query(query, &self.lines);
        if !query.is_empty() {
            self.scroll_to_current_match();
        }
    }

    /// Confirm the query and leave editing; an empty query clears the search.
    pub fn confirm_search(&mut self) {
        self.search.confirm();
    }

    /// Cancel the query prompt and clear the search.
    pub fn cancel_search(&mut self) {
        self.search.cancel();
    }

    /// Whether search is editing or has a non-empty confirmed query.
    pub fn is_search_active(&self) -> bool {
        self.search.is_active()
    }

    /// Whether the search query prompt is being edited.
    pub fn is_search_editing(&self) -> bool {
        self.search.editing()
    }

    /// The search query, verbatim.
    pub fn search_query(&self) -> &str {
        self.search.query()
    }

    /// All search matches in document order.
    pub fn search_matches(&self) -> &[MatchRange] {
        self.search.matches()
    }

    /// One-based current match position, or zero when there is no match.
    pub fn search_current_position(&self) -> usize {
        self.search.position()
    }

    /// Total number of search matches.
    pub fn search_total(&self) -> usize {
        self.search.total()
    }

    /// Highlight ranges on `line` with whether each is the current match.
    pub fn search_highlights(&self, line: usize) -> Vec<HighlightRange> {
        self.search.highlights(line)
    }

    /// Move to the next match with wrap-around and scroll it into view.
    pub fn next_match(&mut self) -> bool {
        if !self.search.next() {
            return false;
        }
        self.scroll_to_current_match();
        true
    }

    /// Move to the previous match with wrap-around and scroll it into view.
    pub fn previous_match(&mut self) -> bool {
        if !self.search.previous() {
            return false;
        }
        self.scroll_to_current_match();
        true
    }

    /// Scroll the minimum amount needed to bring the current match into view.
    fn scroll_to_current_match(&mut self) {
        let Some(range) = self.search.current_match() else {
            return;
        };
        let line = range.line;
        let max = self.max_scroll();
        if line < self.scroll || self.viewport == 0 {
            self.scroll = line.min(max);
        } else if line >= self.scroll.saturating_add(self.viewport) {
            self.scroll = (line + 1 - self.viewport).min(max);
        }
        self.clamp();
    }

    fn clamp(&mut self) {
        self.scroll = self.scroll.min(self.max_scroll());
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::ui::theme::{SyntaxTheme, Theme};

    #[test]
    fn open_rejects_binary_and_invalid_utf8_files() {
        let temp = tempfile::tempdir().expect("temp dir");
        let binary = temp.path().join("binary.bin");
        fs::write(&binary, b"abc\0def").expect("write binary");
        let invalid = temp.path().join("invalid.txt");
        fs::write(&invalid, [0xff, 0xfe, 0x00, 0x01]).expect("write invalid");

        let theme = Theme::default();
        assert!(matches!(
            CodeViewer::open(&binary, 10, &theme),
            Err(CodeError::NotText { .. })
        ));
        assert!(matches!(
            CodeViewer::open(&invalid, 10, &theme),
            Err(CodeError::NotText { .. })
        ));
    }

    #[test]
    fn open_rejects_files_over_the_byte_or_line_cap() {
        let temp = tempfile::tempdir().expect("temp dir");
        let large = temp.path().join("large.txt");
        fs::write(&large, vec![b'a'; MAX_BYTES as usize + 1]).expect("write large");
        let many = temp.path().join("many.txt");
        fs::write(&many, "x\n".repeat(MAX_LINES + 1)).expect("write many");

        let theme = Theme::default();
        assert!(matches!(
            CodeViewer::open(&large, 10, &theme),
            Err(CodeError::TooLarge { .. })
        ));
        assert!(matches!(
            CodeViewer::open(&many, 10, &theme),
            Err(CodeError::TooManyLines { .. })
        ));
    }

    #[test]
    fn open_reports_missing_files_as_read_errors() {
        let temp = tempfile::tempdir().expect("temp dir");
        let missing = temp.path().join("missing.rs");

        let error = CodeViewer::open(&missing, 10, &Theme::default()).expect_err("missing file");

        assert!(matches!(error, CodeError::Read { .. }));
    }

    #[test]
    fn tabs_expand_to_four_column_stops() {
        assert_eq!(expand_tabs("\tx"), "    x");
        assert_eq!(expand_tabs("ab\tc"), "ab  c");
        assert_eq!(expand_tabs("abcd\te"), "abcd    e");
    }

    #[test]
    fn plain_text_uses_the_syntax_text_color_and_never_errors() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("notes.unknownext");
        fs::write(&path, "hello\nworld\n").expect("write text");

        let viewer = CodeViewer::open(&path, 10, &Theme::default()).expect("open plain text");
        let lines = viewer.lines();
        assert_eq!(lines.len(), 2);
        let expected = Style::default().fg(SyntaxTheme::default().text);
        assert_eq!(lines[0].spans[0].style, expected);
        assert_eq!(lines[0].spans[0].content, "hello");
        assert_eq!(lines[1].spans[0].content, "world");
    }

    #[test]
    fn rust_source_is_highlighted_with_multiple_colors() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("main.rs");
        fs::write(&path, "fn main() {\n    let value: u32 = 42;\n}\n").expect("write rust");

        let mut viewer = CodeViewer::open(&path, 10, &Theme::default()).expect("open rust");
        let lines = viewer.lines();
        assert_eq!(lines.len(), 3);
        let colors: std::collections::HashSet<_> = lines
            .iter()
            .flat_map(|line| line.spans.iter())
            .filter_map(|span| span.style.fg)
            .collect();
        assert!(
            colors.len() > 1,
            "expected syntax highlighting to use multiple colors, got {colors:?}"
        );

        viewer.start_search();
        viewer.update_search_query("LET VALUE");
        assert_eq!(
            viewer.search_matches(),
            &[MatchRange {
                line: 1,
                start: 4,
                end: 13,
            }]
        );
    }

    #[test]
    fn a_theme_syntax_palette_drives_code_colors() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("main.rs");
        fs::write(&path, "fn main() {}\n").expect("write rust");
        let theme = Theme {
            syntax: Some(SyntaxTheme {
                keyword: ratatui::style::Color::Rgb(0x12, 0x34, 0x56),
                text: ratatui::style::Color::Rgb(0x65, 0x43, 0x21),
                ..SyntaxTheme::default()
            }),
            ..Theme::default()
        };

        let viewer = CodeViewer::open(&path, 10, &theme).expect("open rust");
        let foregrounds: Vec<_> = viewer
            .lines()
            .iter()
            .flat_map(|line| line.spans.iter())
            .filter_map(|span| span.style.fg)
            .collect();
        assert!(
            foregrounds.contains(&ratatui::style::Color::Rgb(0x12, 0x34, 0x56))
                || foregrounds.contains(&ratatui::style::Color::Rgb(0x65, 0x43, 0x21)),
            "custom syntax colors were not applied: {foregrounds:?}"
        );
    }

    #[test]
    fn scroll_movement_is_clamped_and_pages_by_the_viewport() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("lines.txt");
        fs::write(
            &path,
            (1..=20).map(|n| format!("line {n}\n")).collect::<String>(),
        )
        .expect("write lines");
        let mut viewer = CodeViewer::open(&path, 5, &Theme::default()).expect("open");

        assert_eq!(viewer.max_scroll(), 15);
        assert_eq!(viewer.percent(), 0);
        viewer.scroll_by(-1);
        assert_eq!(viewer.scroll(), 0);
        viewer.page_by(1);
        assert_eq!(viewer.scroll(), 5);
        viewer.bottom();
        assert_eq!(viewer.scroll(), 15);
        assert_eq!(viewer.percent(), 100);
        viewer.top();
        assert_eq!(viewer.scroll(), 0);
        viewer.scroll_to(100);
        assert_eq!(viewer.scroll(), 15);
        viewer.resize(20, 10);
        assert_eq!(viewer.max_scroll(), 10);
        assert_eq!(viewer.scroll(), 10);
    }

    fn write_numbered_lines(path: &Path, count: usize) {
        fs::write(
            path,
            (1..=count)
                .map(|n| format!("line {n}\n"))
                .collect::<String>(),
        )
        .expect("write lines");
    }

    #[test]
    fn line_count_and_visible_range_follow_scroll_and_viewport() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("lines.txt");
        write_numbered_lines(&path, 20);
        let mut viewer = CodeViewer::open(&path, 5, &Theme::default()).expect("open");

        assert_eq!(viewer.line_count(), 20);
        // One-based lines: scroll offset 0 shows source lines 1..=5.
        assert_eq!(viewer.visible_line_range(), Some((1, 5)));
        // `scroll_to` stays zero-based: offset 10 shows lines 11..=15.
        viewer.scroll_to(10);
        assert_eq!(viewer.visible_line_range(), Some((11, 15)));
        viewer.bottom();
        assert_eq!(viewer.visible_line_range(), Some((16, 20)));
        // A file that fits on screen reports every line.
        viewer.resize(20, 20);
        assert_eq!(viewer.visible_line_range(), Some((1, 20)));

        let empty = temp.path().join("empty.txt");
        fs::write(&empty, "").expect("write empty");
        let viewer = CodeViewer::open(&empty, 5, &Theme::default()).expect("open empty");
        assert_eq!(viewer.line_count(), 0);
        assert_eq!(viewer.visible_line_range(), None);

        let zero_viewport =
            CodeViewer::open(&path, 0, &Theme::default()).expect("open zero viewport");
        assert_eq!(zero_viewport.line_count(), 20);
        assert_eq!(zero_viewport.visible_line_range(), None);
    }

    #[test]
    fn go_to_line_handles_zero_visible_centered_and_clamped_targets() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("lines.txt");
        write_numbered_lines(&path, 20);
        let mut viewer = CodeViewer::open(&path, 5, &Theme::default()).expect("open");

        // Already visible: no movement.
        viewer.go_to_line(3);
        assert_eq!(viewer.scroll(), 0);
        viewer.scroll_to(6);
        viewer.go_to_line(9);
        assert_eq!(viewer.scroll(), 6);

        // Zero goes to the top.
        viewer.go_to_line(0);
        assert_eq!(viewer.scroll(), 0);

        // Offscreen targets are centered in the 5-row viewport.
        viewer.go_to_line(12);
        assert_eq!(viewer.scroll(), 9);
        assert_eq!(viewer.visible_line_range(), Some((10, 14)));
        viewer.scroll_to(10);
        viewer.go_to_line(5);
        assert_eq!(viewer.scroll(), 2);
        assert_eq!(viewer.visible_line_range(), Some((3, 7)));

        // Centering clamps at the file boundaries.
        viewer.go_to_line(1);
        assert_eq!(viewer.scroll(), 0);
        viewer.go_to_line(20);
        assert_eq!(viewer.scroll(), viewer.max_scroll());
        assert_eq!(viewer.visible_line_range(), Some((16, 20)));

        // Past the last line (including a saturated prefix) goes to the bottom.
        viewer.top();
        viewer.go_to_line(21);
        assert_eq!(viewer.scroll(), viewer.max_scroll());
        viewer.top();
        viewer.go_to_line(usize::MAX);
        assert_eq!(viewer.scroll(), viewer.max_scroll());
    }

    #[test]
    fn go_to_line_is_clamped_for_empty_and_tiny_viewports() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("lines.txt");
        write_numbered_lines(&path, 20);

        // A one-row viewport shows only the target line.
        let mut viewer = CodeViewer::open(&path, 1, &Theme::default()).expect("open");
        viewer.go_to_line(7);
        assert_eq!(viewer.scroll(), 6);
        assert_eq!(viewer.visible_line_range(), Some((7, 7)));
        viewer.go_to_line(0);
        assert_eq!(viewer.scroll(), 0);

        // A zero-height viewport shows nothing but still clamps like scroll.
        let mut viewer = CodeViewer::open(&path, 0, &Theme::default()).expect("open");
        assert_eq!(viewer.visible_line_range(), None);
        viewer.go_to_line(7);
        assert_eq!(viewer.scroll(), 6);
        viewer.go_to_line(0);
        assert_eq!(viewer.scroll(), 0);
        viewer.go_to_line(usize::MAX);
        assert_eq!(viewer.scroll(), viewer.max_scroll());

        // Empty files stay clamped at the top for every target.
        let empty = temp.path().join("empty.txt");
        fs::write(&empty, "").expect("write empty");
        let mut viewer = CodeViewer::open(&empty, 5, &Theme::default()).expect("open empty");
        for line in [0, 1, 42, usize::MAX] {
            viewer.go_to_line(line);
            assert_eq!(viewer.scroll(), 0);
            assert_eq!(viewer.visible_line_range(), None);
        }
    }

    #[test]
    fn reload_if_changed_picks_up_saves_and_keeps_the_scroll_position() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("lines.txt");
        fs::write(
            &path,
            (1..=20).map(|n| format!("line {n}\n")).collect::<String>(),
        )
        .expect("write lines");
        let mut viewer = CodeViewer::open(&path, 5, &Theme::default()).expect("open");
        viewer.scroll_to(6);

        assert!(!viewer.reload_if_changed().expect("unchanged"));
        fs::write(
            &path,
            (1..=20)
                .map(|n| format!("changed {n}\n"))
                .collect::<String>(),
        )
        .expect("overwrite");
        assert!(viewer.reload_if_changed().expect("changed"));
        assert_eq!(viewer.scroll(), 6);
        assert!(
            viewer.lines()[6]
                .spans
                .iter()
                .any(|span| span.content.contains("changed 7"))
        );
    }

    #[test]
    fn failed_reload_keeps_the_last_good_content() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("main.txt");
        fs::write(&path, "good text\n").expect("write text");
        let mut viewer = CodeViewer::open(&path, 5, &Theme::default()).expect("open");
        fs::write(&path, [0xff, 0xfe]).expect("corrupt");

        let result = viewer.reload_if_changed();

        assert!(matches!(result, Err(CodeError::NotText { .. })));
        assert_eq!(viewer.lines()[0].spans[0].content, "good text");
    }

    #[test]
    fn code_search_selects_scrolls_highlights_and_wraps() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("search.txt");
        let content = (0..20)
            .map(|line| {
                if matches!(line, 2 | 10 | 18) {
                    format!("Needle {line}\n")
                } else {
                    format!("line {line}\n")
                }
            })
            .collect::<String>();
        fs::write(&path, content).expect("write text");
        let mut viewer = CodeViewer::open(&path, 5, &Theme::default()).expect("open");
        viewer.scroll_to(3);

        viewer.start_search();
        assert!(viewer.is_search_active());
        assert!(viewer.is_search_editing());
        assert_eq!(viewer.search_query(), "");
        assert_eq!(viewer.scroll(), 3);

        viewer.update_search_query("needle");
        assert_eq!(
            viewer.search_matches(),
            &[
                MatchRange {
                    line: 2,
                    start: 0,
                    end: 6,
                },
                MatchRange {
                    line: 10,
                    start: 0,
                    end: 6,
                },
                MatchRange {
                    line: 18,
                    start: 0,
                    end: 6,
                },
            ]
        );
        assert_eq!(viewer.search_current_position(), 2);
        assert_eq!(viewer.search_total(), 3);
        assert_eq!(viewer.search().current_match().expect("current").line, 10);
        assert_eq!(viewer.scroll(), 6);
        assert_eq!(
            viewer.search_highlights(10),
            vec![HighlightRange {
                start: 0,
                end: 6,
                current: true,
            }]
        );
        assert_eq!(
            viewer.search_highlights(2),
            vec![HighlightRange {
                start: 0,
                end: 6,
                current: false,
            }]
        );

        viewer.confirm_search();
        assert!(viewer.is_search_active());
        assert!(!viewer.is_search_editing());
        assert!(viewer.next_match());
        assert_eq!(viewer.search_current_position(), 3);
        assert_eq!(viewer.scroll(), 14);
        assert!(viewer.next_match());
        assert_eq!(viewer.search_current_position(), 1);
        assert_eq!(viewer.scroll(), 2);
        assert!(viewer.previous_match());
        assert_eq!(viewer.search_current_position(), 3);
        assert_eq!(viewer.scroll(), 14);

        viewer.clear_search();
        assert!(!viewer.is_search_active());
        assert_eq!(viewer.search_query(), "");
        assert_eq!(viewer.search_total(), 0);
        assert_eq!(viewer.search_current_position(), 0);
        assert!(viewer.search_highlights(18).is_empty());
        assert_eq!(viewer.scroll(), 14);
    }

    #[test]
    fn code_search_empty_verbatim_and_missing_queries_do_not_scroll() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("search.txt");
        fs::write(&path, "Needle\nother\n").expect("write text");
        let mut viewer = CodeViewer::open(&path, 1, &Theme::default()).expect("open");
        viewer.scroll_to(1);

        viewer.start_search();
        viewer.update_search_query("Needle ");
        assert_eq!(viewer.search_query(), "Needle ");
        assert_eq!(viewer.search_total(), 0);
        assert_eq!(viewer.search_current_position(), 0);
        assert_eq!(viewer.scroll(), 1);
        assert!(!viewer.next_match());
        assert!(!viewer.previous_match());

        viewer.update_search_query("");
        assert!(viewer.is_search_active());
        assert!(viewer.is_search_editing());
        assert_eq!(viewer.search_total(), 0);
        assert_eq!(viewer.scroll(), 1);
        viewer.confirm_search();
        assert!(!viewer.is_search_active());
        assert!(!viewer.is_search_editing());

        viewer.start_search();
        viewer.update_search_query("missing");
        viewer.cancel_search();
        assert!(!viewer.is_search_active());
        assert_eq!(viewer.search_query(), "");
        assert_eq!(viewer.search_total(), 0);
        assert_eq!(viewer.scroll(), 1);
    }

    #[test]
    fn code_search_successful_reload_preserves_identity_and_failed_reload_keeps_state() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("search.txt");
        let original = "zero needle needle\none\ntwo needle\nthree\nfour needle\n";
        fs::write(&path, original).expect("write text");
        let mut viewer = CodeViewer::open(&path, 2, &Theme::default()).expect("open");
        viewer.start_search();
        viewer.update_search_query("needle");
        assert!(viewer.next_match());
        viewer.confirm_search();
        assert_eq!(viewer.search_current_position(), 2);
        assert_eq!(viewer.search().current_match().expect("current").line, 0);
        viewer.scroll_to(4);

        fs::write(&path, format!("new first\n{original}")).expect("insert line");
        viewer.reload().expect("reload");
        assert_eq!(viewer.search_total(), 4);
        assert_eq!(viewer.search_current_position(), 2);
        assert_eq!(
            viewer.search().current_match().expect("current"),
            MatchRange {
                line: 1,
                start: 12,
                end: 18,
            }
        );
        assert_eq!(viewer.scroll(), 3);

        fs::write(&path, original).expect("remove inserted line");
        assert!(viewer.reload_if_changed().expect("reload changed"));
        assert_eq!(viewer.search_current_position(), 2);
        assert_eq!(viewer.search().current_match().expect("current").line, 0);
        assert_eq!(viewer.scroll(), 3);

        let old_lines = viewer.lines().to_vec();
        let old_matches = viewer.search_matches().to_vec();
        let old_current = viewer.search().current_match();
        let old_scroll = viewer.scroll();
        fs::write(&path, [0xff, 0xfe]).expect("corrupt");
        assert!(viewer.reload().is_err());
        assert_eq!(viewer.lines(), old_lines);
        assert_eq!(viewer.search_matches(), old_matches);
        assert_eq!(viewer.search().current_match(), old_current);
        assert_eq!(viewer.search_current_position(), 2);
        assert_eq!(viewer.search_query(), "needle");
        assert!(viewer.is_search_active());
        assert_eq!(viewer.scroll(), old_scroll);
    }

    #[test]
    fn code_search_reload_falls_back_to_the_previous_line() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("search.txt");
        fs::write(&path, "zero\none\nold needle\nthree\n").expect("write text");
        let mut viewer = CodeViewer::open(&path, 2, &Theme::default()).expect("open");
        viewer.start_search();
        viewer.update_search_query("needle");
        viewer.confirm_search();
        assert_eq!(viewer.search().current_match().expect("current").line, 2);

        fs::write(
            &path,
            "new zero\nnew needle one\nnew two\nnew needle three\n",
        )
        .expect("replace text");
        viewer.reload().expect("reload");

        assert_eq!(viewer.search_total(), 2);
        assert_eq!(viewer.search_current_position(), 2);
        assert_eq!(viewer.search().current_match().expect("current").line, 3);
        assert_eq!(viewer.scroll(), 1);
    }

    #[test]
    fn code_search_resize_keeps_matches_and_current_and_clamps_scroll() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("search.txt");
        let content = (0..20)
            .map(|line| {
                if matches!(line, 2 | 10 | 18) {
                    format!("needle {line}\n")
                } else {
                    format!("line {line}\n")
                }
            })
            .collect::<String>();
        fs::write(&path, content).expect("write text");
        let mut viewer = CodeViewer::open(&path, 5, &Theme::default()).expect("open");
        viewer.scroll_to(3);
        viewer.start_search();
        viewer.update_search_query("needle");
        viewer.confirm_search();
        let matches = viewer.search_matches().to_vec();
        let current = viewer.search().current_match();
        assert_eq!(viewer.scroll(), 6);

        viewer.resize(80, 2);
        assert_eq!(viewer.search_matches(), matches);
        assert_eq!(viewer.search().current_match(), current);
        assert_eq!(viewer.search_current_position(), 2);
        assert_eq!(viewer.scroll(), 6);

        viewer.resize(80, 20);
        assert_eq!(viewer.search_matches(), matches);
        assert_eq!(viewer.search().current_match(), current);
        assert_eq!(viewer.scroll(), 0);
        assert_eq!(viewer.scroll(), viewer.max_scroll());
    }
}
