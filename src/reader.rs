//! Markdown rendering and scroll state for the embedded reader.
//!
//! On terminals with the Kitty graphics protocol (Kitty and Ghostty) block
//! images render inline as terminal graphics, including SVG images which are
//! rasterized to PNG first; everywhere else images fall back to their alt
//! text. The image-aware line count is established by the first draw, which
//! builds the live widget cache; until then scroll offsets use the text line
//! count.
//!
//! Images load through [`ImageStore`] on a worker thread. Opening a note
//! collects its image targets and returns immediately, so the first frame
//! shows alt text for images that are still loading; the event loop calls
//! [`Reader::refresh_images`] when the cache has them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::images::{ImageStore, collect_assets, resolve_reference};
use crate::links::{
    RenderLink, escape_markdown_text, render_links, rewrite_links, rewrite_links_plain,
};
use crate::reader_search::{HighlightRange, MatchRange, ReaderSearch};
use crate::ui::theme::{ReaderRenderTheme, Theme};
use crate::zellij_images::{ZellijImages, marker_line};
use pulldown_cmark::{Event, Parser, Tag};
use pulldown_cmark_mdcat::ratatui::{
    ImageMode, MdcatWidget, MdcatWidgetState, RenderOptions, Renderer,
};
use pulldown_cmark_mdcat::resources::ResourceUrlHandler;
use pulldown_cmark_mdcat::{Environment, markdown_options, strip_frontmatter};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span, Text};
use thiserror::Error;
use url::Url;

pub use pulldown_cmark_mdcat::ratatui::{
    ImageCapability, ImagePicker, ImageProtocol, detect_image_picker,
};

/// Probe stdio for image support with a short timeout, falling back to
/// halfblocks so startup never waits the library-default 2 s on terminals
/// that do not answer. Runs terminal queries — call off the critical path.
pub fn detect_image_picker_fast() -> ImagePicker {
    use ratatui_image::picker::Picker;
    use ratatui_image::picker::cap_parser::QueryStdioOptions;
    use std::time::Duration;

    let options = QueryStdioOptions {
        timeout: Duration::from_millis(150),
        ..QueryStdioOptions::default()
    };
    match Picker::from_query_stdio_with_options(options) {
        Ok(picker) => picker,
        Err(_) => ImagePicker::halfblocks(),
    }
}

/// Widest reading column, in terminal cells.
pub const MAX_WIDTH: u16 = 100;

/// Rows reserved for the reader header and help row.
pub const CHROME_ROWS: u16 = 2;

/// Size and modification time of a note file when it was loaded.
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

/// A note loaded into the embedded reader.
pub struct Reader {
    path: PathBuf,
    source: String,
    /// File stamp of the source last read for this note.
    stamp: Option<FileStamp>,
    content: Text<'static>,
    width: u16,
    viewport: usize,
    scroll: usize,
    /// Rendered line count including image overlay rows.
    lines: usize,
    environment: Option<Environment>,
    render_theme: ReaderRenderTheme,
    images: ImageStore,
    picker: Option<ImagePicker>,
    widget: MdcatWidgetState,
    /// Labels and footer rows for the Tier 0 links in this note.
    links: Vec<RenderLink>,
    /// Whether this note is drawn through the image-overlay widget path.
    overlays: bool,
    /// Whether `[[wikilinks]]` are part of the rendered markdown.
    wikilinks: bool,
    /// Placeholder-free image painter for Zellij. When set, the reader
    /// renders text only and the painter emits the images around each frame.
    zellij: Option<ZellijImages>,
    /// In-note search state over the rendered text lines.
    search: ReaderSearch,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader")
            .field("path", &self.path)
            .field("width", &self.width)
            .field("viewport", &self.viewport)
            .field("scroll", &self.scroll)
            .field("lines", &self.lines)
            .field("has_images", &self.has_images())
            .field("has_zellij_painter", &self.zellij.is_some())
            .finish()
    }
}

/// A note read from disk and rendered to text, before image handling.
struct LoadedNote {
    path: PathBuf,
    source: String,
    stamp: Option<FileStamp>,
    content: Text<'static>,
    width: u16,
    environment: Option<Environment>,
    images: ImageStore,
    links: Vec<RenderLink>,
    overlays: bool,
}

/// Read `path` and render it for a column `width` cells wide.
fn load(
    path: &Path,
    width: u16,
    images: ImageStore,
    render_theme: &ReaderRenderTheme,
    wikilinks: bool,
    want_overlays: bool,
) -> Result<LoadedNote, ReaderError> {
    let raw = fs::read_to_string(path).map_err(|source| ReaderError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let stamp = file_stamp(path);
    let overlays = want_overlays && has_overlay_assets(&raw);
    let (source, links) = prepare_source(path, &raw, wikilinks, overlays);
    let environment = render_environment(path);
    let width = width.max(1);
    let content = render(environment.as_ref(), &source, width, render_theme)?;
    Ok(LoadedNote {
        path: path.to_path_buf(),
        source,
        stamp,
        content,
        width,
        environment,
        images,
        links,
        overlays,
    })
}

impl Reader {
    /// Read `path` and render it for a column `width` cells wide with a
    /// `viewport`-row reading area.
    ///
    /// Pass the shared Kitty image picker to render block images as terminal
    /// graphics; pass `None` to keep the text fallback. Images are prefetched
    /// through `images` when a picker is present.
    pub fn open(
        path: &Path,
        width: u16,
        viewport: usize,
        picker: Option<ImagePicker>,
        images: ImageStore,
    ) -> Result<Self, ReaderError> {
        Self::open_with_theme(path, width, viewport, picker, images, &Theme::default())
    }

    /// Read `path` and render it with the active `theme`.
    ///
    /// This is [`Reader::open`] with the markdown and syntax colors supplied
    /// by the UI theme instead of mdcat's built-in defaults.
    pub fn open_with_theme(
        path: &Path,
        width: u16,
        viewport: usize,
        picker: Option<ImagePicker>,
        images: ImageStore,
        theme: &Theme,
    ) -> Result<Self, ReaderError> {
        Self::open_with_theme_and_wikilinks(path, width, viewport, picker, images, theme, true)
    }

    /// [`Reader::open_with_theme`] with the configured wikilink switch.
    pub fn open_with_theme_and_wikilinks(
        path: &Path,
        width: u16,
        viewport: usize,
        picker: Option<ImagePicker>,
        images: ImageStore,
        theme: &Theme,
        wikilinks: bool,
    ) -> Result<Self, ReaderError> {
        let render_theme = theme.reader_render_theme();
        let with_picker = picker.is_some();
        let LoadedNote {
            path: loaded_path,
            source,
            stamp,
            mut content,
            width: loaded_width,
            environment,
            images: loaded_images,
            links,
            overlays,
        } = load(path, width, images, &render_theme, wikilinks, with_picker)?;
        if !overlays {
            content = finish_content(content, &links, render_theme.link_style);
        }
        let lines = content.lines.len();
        let reader = Self {
            path: loaded_path,
            source,
            stamp,
            content,
            width: loaded_width,
            viewport,
            scroll: 0,
            lines,
            environment,
            render_theme,
            images: loaded_images,
            picker,
            widget: MdcatWidgetState::new(),
            links,
            overlays,
            wikilinks,
            zellij: None,
            search: ReaderSearch::default(),
        };
        if reader.picker.is_some() {
            reader.prefetch_images();
        }
        Ok(reader)
    }

    /// Read `path` and render it for Zellij, where unicode placeholders do
    /// not display. The note renders as text with blank spacers where raster
    /// images belong, and the painter emits those images around each frame.
    /// `cell` is the terminal cell size in pixels, used to size the images.
    pub fn open_zellij(
        path: &Path,
        width: u16,
        viewport: usize,
        cell: (u16, u16),
        images: ImageStore,
    ) -> Result<Self, ReaderError> {
        Self::open_zellij_with_theme(path, width, viewport, cell, images, &Theme::default())
    }

    /// Read `path` for Zellij and render it with the active `theme`.
    ///
    /// This is [`Reader::open_zellij`] with the markdown and syntax colors
    /// supplied by the UI theme instead of mdcat's built-in defaults.
    pub fn open_zellij_with_theme(
        path: &Path,
        width: u16,
        viewport: usize,
        cell: (u16, u16),
        images: ImageStore,
        theme: &Theme,
    ) -> Result<Self, ReaderError> {
        Self::open_zellij_with_theme_and_wikilinks(path, width, viewport, cell, images, theme, true)
    }

    /// [`Reader::open_zellij_with_theme`] with the configured wikilink switch.
    pub fn open_zellij_with_theme_and_wikilinks(
        path: &Path,
        width: u16,
        viewport: usize,
        cell: (u16, u16),
        images: ImageStore,
        theme: &Theme,
        wikilinks: bool,
    ) -> Result<Self, ReaderError> {
        let render_theme = theme.reader_render_theme();
        let LoadedNote {
            path: loaded_path,
            source,
            stamp,
            content,
            width: loaded_width,
            environment,
            images: loaded_images,
            links,
            overlays: _,
        } = load(path, width, images, &render_theme, wikilinks, false)?;
        let mut reader = Self {
            path: loaded_path,
            source,
            stamp,
            content,
            width: loaded_width,
            viewport,
            scroll: 0,
            lines: 0,
            environment,
            render_theme,
            images: loaded_images,
            picker: None,
            widget: MdcatWidgetState::new(),
            links,
            overlays: false,
            wikilinks,
            zellij: None,
            search: ReaderSearch::default(),
        };
        reader.prefetch_images();
        let base_url = reader.base_url();
        let painter = ZellijImages::build(
            &reader.source,
            &mut reader.content,
            base_url.as_ref(),
            &reader.images,
            cell,
            reader.width,
        );
        reader.content = finish_content(
            reader.content,
            &reader.links,
            reader.render_theme.link_style,
        );
        reader.lines = reader.content.lines.len();
        reader.zellij = Some(painter);
        Ok(reader)
    }

    /// Path of the note being read.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Rendered markdown lines (the text fallback, also used for scrolling
    /// when no image picker is set).
    pub fn content(&self) -> &Text<'static> {
        &self.content
    }

    /// Whether block images render as terminal graphics.
    pub fn has_images(&self) -> bool {
        self.overlays
    }

    /// Placeholder-free image painter for Zellij, if this reader uses one.
    pub fn zellij_images(&mut self) -> Option<&mut ZellijImages> {
        self.zellij.as_mut()
    }

    /// First rendered line shown in the viewport.
    pub fn scroll(&self) -> usize {
        self.scroll
    }

    /// Largest valid scroll offset, or zero when the note fits on screen.
    pub fn max_scroll(&self) -> usize {
        if self.has_images() && !self.search.is_active() {
            self.lines.saturating_sub(self.viewport)
        } else {
            self.content.lines.len().saturating_sub(self.viewport)
        }
    }

    /// Scroll position as a whole percentage. A note that fits reads as 100%.
    pub fn percent(&self) -> u16 {
        let max = self.max_scroll();
        if max == 0 {
            100
        } else {
            (((self.scroll as u32 * 100 + max as u32 / 2) / max as u32) as u16).min(100)
        }
    }

    /// Resize the reading area, re-rendering the note when the column width
    /// changes and keeping the approximate reading position.
    pub fn resize(&mut self, width: u16, viewport: usize) -> Result<(), ReaderError> {
        let ratio = self.ratio();
        let anchor = (self.zellij.is_some() && width.max(1) == self.width)
            .then(|| self.capture_anchor())
            .flatten();
        let search_snapshot = self.search.snapshot(&self.content);
        let width = width.max(1);
        self.viewport = viewport;

        if width != self.width {
            self.content = render(
                self.environment.as_ref(),
                &self.source,
                width,
                &self.render_theme,
            )?;
            self.width = width;
            if self.zellij.is_some() {
                let base_url = self.base_url();
                if let Some(painter) = self.zellij.as_mut() {
                    painter.reflow_at_width(
                        &self.source,
                        &mut self.content,
                        base_url.as_ref(),
                        &self.images,
                        width,
                    );
                }
            }
            if !self.overlays {
                let content = std::mem::take(&mut self.content);
                self.content = finish_content(content, &self.links, self.render_theme.link_style);
            }
            self.lines = self.content.lines.len();
            self.search.recompute(&self.content, search_snapshot);
        }

        self.restore_position(anchor.as_ref(), ratio);
        Ok(())
    }

    /// Re-read the note when its file stamp changed since the last load.
    ///
    /// Watcher reports use this: a duplicate report for a note already loaded
    /// or just reloaded at the current size and modification time is a no-op.
    /// A missing or unreadable file falls through to [`Self::reload`] so the
    /// caller still sees the read error.
    pub fn reload_if_changed(&mut self) -> Result<(), ReaderError> {
        let current = file_stamp(&self.path);
        if current.is_some() && current == self.stamp {
            return Ok(());
        }
        self.reload()
    }

    /// Re-read the note from disk and re-render it at the current width,
    /// keeping the approximate reading position.
    pub fn reload(&mut self) -> Result<(), ReaderError> {
        let ratio = self.ratio();
        let anchor = self
            .zellij
            .is_some()
            .then(|| self.capture_anchor())
            .flatten();
        let search_snapshot = self.search.snapshot(&self.content);
        let raw = fs::read_to_string(&self.path).map_err(|source| ReaderError::Read {
            path: self.path.clone(),
            source,
        })?;
        let stamp = file_stamp(&self.path);
        let overlays = self.picker.is_some() && has_overlay_assets(&raw);
        let (source, links) = prepare_source(&self.path, &raw, self.wikilinks, overlays);
        let mut content = render(
            self.environment.as_ref(),
            &source,
            self.width,
            &self.render_theme,
        )?;
        let base_url = self.base_url();
        if self.zellij.is_some()
            && let Some(painter) = self.zellij.as_mut()
        {
            painter.rebuild(&source, &mut content, base_url.as_ref(), &self.images);
        }
        if !overlays {
            content = finish_content(content, &links, self.render_theme.link_style);
        }
        self.source = source;
        self.stamp = stamp;
        self.content = content;
        self.links = links;
        self.overlays = overlays;
        self.prefetch_images();
        self.lines = self.content.lines.len();
        self.search.recompute(&self.content, search_snapshot);

        self.restore_position(anchor.as_ref(), ratio);
        Ok(())
    }

    /// Show images that finished loading after the note opened.
    ///
    /// Kitty rendering caches the whole document including which images could
    /// be read, so the cache is cleared and the next draw rebuilds it from the
    /// now-populated image store. In Zellij painter mode the text is rendered
    /// again from the source and the painter rebuilds its spacers. The reading
    /// position is kept.
    pub fn refresh_images(&mut self) -> Result<(), ReaderError> {
        if self.picker.is_some() {
            self.widget.clear_cache();
        }
        if self.zellij.is_some() {
            let ratio = self.ratio();
            let anchor = self.capture_anchor();
            let search_snapshot = self.search.snapshot(&self.content);
            self.content = render(
                self.environment.as_ref(),
                &self.source,
                self.width,
                &self.render_theme,
            )?;
            let base_url = self.base_url();
            if let Some(painter) = self.zellij.as_mut() {
                painter.reflow_at_width(
                    &self.source,
                    &mut self.content,
                    base_url.as_ref(),
                    &self.images,
                    self.width,
                );
            }
            let content = std::mem::take(&mut self.content);
            self.content = finish_content(content, &self.links, self.render_theme.link_style);
            self.lines = self.content.lines.len();
            self.search.recompute(&self.content, search_snapshot);
            self.restore_position(anchor.as_ref(), ratio);
        }
        Ok(())
    }

    /// Draw the note body, with image overlays when a picker is set.
    ///
    /// The surrounding centered column, header, and help row stay in
    /// `src/ui/reader.rs`; this only renders the markdown area.
    pub fn draw(&mut self, frame: &mut Frame, area: Rect) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let renderer = image_renderer(
            self.environment.as_ref(),
            &self.images,
            self.width,
            self.picker.as_ref(),
            &self.render_theme,
        );
        self.widget.set_scroll(self.clamped_scroll());
        let widget = MdcatWidget::with_renderer(self.source.as_str(), renderer);
        frame.render_stateful_widget(widget, area, &mut self.widget);
        self.lines = self.widget.total_lines();
        self.clamp();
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

    /// Jump to the first rendered line.
    pub fn top(&mut self) {
        self.scroll = 0;
    }

    /// Jump to the last page of rendered lines.
    pub fn bottom(&mut self) {
        self.scroll = self.max_scroll();
    }

    /// Jump to a specific rendered line, clamped to the scrollable range.
    pub fn scroll_to(&mut self, scroll: usize) {
        self.scroll = scroll.min(self.max_scroll());
    }

    /// Scroll to the `occurrence`-th rendered line containing `heading`.
    ///
    /// Returns `false` when no such line is present.
    pub fn scroll_to_heading(&mut self, heading: &str, occurrence: usize) -> bool {
        let Some(line) = self
            .content
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line_text(line).contains(heading))
            .nth(occurrence)
            .map(|(index, _)| index)
        else {
            return false;
        };
        self.scroll = line.min(self.max_scroll());
        true
    }

    /// Scroll to the first rendered line containing `text` after trimming it.
    ///
    /// Returns `false` when the trimmed text is empty or no rendered line
    /// contains it, leaving the scroll position unchanged.
    pub fn scroll_to_line_containing(&mut self, text: &str) -> bool {
        let needle = text.trim();
        if needle.is_empty() {
            return false;
        }
        let Some(line) = self
            .content
            .lines
            .iter()
            .position(|line| line_text(line).contains(needle))
        else {
            return false;
        };
        self.scroll = line.min(self.max_scroll());
        true
    }

    /// In-note search state over the rendered text lines.
    pub fn search(&self) -> &ReaderSearch {
        &self.search
    }

    /// Open the in-note search prompt, clearing any prior search and anchoring
    /// live selection at the current scroll line.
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
        self.search.update_query(query, &self.content);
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

    fn ratio(&self) -> f32 {
        let max = self.max_scroll();
        if max == 0 {
            0.0
        } else {
            self.scroll as f32 / max as f32
        }
    }

    fn clamped_scroll(&self) -> u16 {
        u16::try_from(self.scroll.min(self.max_scroll())).unwrap_or(u16::MAX)
    }

    fn clamp(&mut self) {
        self.scroll = self.scroll.min(self.max_scroll());
    }

    fn base_url(&self) -> Option<Url> {
        base_url(self.environment.as_ref())
    }

    /// Queue the note's images, favouring those within the viewport and one
    /// page beyond it. Remaining targets still load, just later.
    fn prefetch_images(&self) {
        let base_url = self.base_url();
        let horizon = self.scroll.saturating_add(self.viewport.saturating_mul(2));
        let mut near = Vec::new();
        let mut far = Vec::new();
        for asset in collect_assets(&self.source) {
            let Some(url) = resolve_reference(base_url.as_ref(), &asset.target) else {
                continue;
            };
            let line = marker_line(&self.content, &asset.alt).unwrap_or(usize::MAX);
            if line < horizon {
                near.push(url);
            } else {
                far.push(url);
            }
        }
        for url in near.into_iter().chain(far) {
            self.images.prefetch(&url);
        }
    }

    /// Identity of the first visible non-empty line, used to keep that line in
    /// place when images above it insert rows.
    fn capture_anchor(&self) -> Option<ScrollAnchor> {
        for (index, line) in self.content.lines.iter().enumerate().skip(self.scroll) {
            let text = line_text(line);
            if text.trim().is_empty() {
                continue;
            }
            let occurrence = self.content.lines[..index]
                .iter()
                .filter(|line| line_text(line) == text)
                .count();
            return Some(ScrollAnchor {
                text,
                occurrence,
                offset: index - self.scroll,
            });
        }
        None
    }

    fn restore_anchor(&mut self, anchor: &ScrollAnchor) -> bool {
        let mut occurrence = 0;
        for (index, line) in self.content.lines.iter().enumerate() {
            if line_text(line) != anchor.text {
                continue;
            }
            if occurrence == anchor.occurrence {
                self.scroll = index.saturating_sub(anchor.offset);
                return true;
            }
            occurrence += 1;
        }
        false
    }

    /// Restore the captured text anchor, or fall back to the scroll ratio
    /// when reflowing or reloading made the anchor disappear.
    fn restore_position(&mut self, anchor: Option<&ScrollAnchor>, ratio: f32) {
        if ratio <= 0.0 {
            self.scroll = 0;
        } else if ratio >= 1.0 {
            self.scroll = self.max_scroll();
        } else if anchor.is_none_or(|anchor| !self.restore_anchor(anchor)) {
            self.scroll = (ratio * self.max_scroll() as f32).round() as usize;
        }
        self.clamp();
    }
}

/// A visible text line and its distance from the top of the viewport.
#[derive(Debug)]
struct ScrollAnchor {
    text: String,
    occurrence: usize,
    offset: usize,
}

fn line_text(line: &Line<'_>) -> String {
    line.spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect()
}

fn base_url(environment: Option<&Environment>) -> Option<Url> {
    environment.map(|environment| environment.base_url.clone())
}

/// Errors from reading or rendering a note.
#[derive(Debug, Error)]
pub enum ReaderError {
    #[error("could not read note {}: {source}", path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not render markdown: {0}")]
    Render(#[source] io::Error),
}

fn render_environment(path: &Path) -> Option<Environment> {
    let parent = path.parent().filter(|parent| parent.is_absolute())?;
    Environment::for_local_directory(&parent).ok()
}

/// Give every image a unique alt prefix before handing the note to mdcat.
///
/// mdcat locates the rendered fallback line of an image by matching its alt
/// text. When two images share an alt and an earlier one cannot be loaded, a
/// later image can match the earlier image's fallback and render in the wrong
/// place. Prefixing each alt with a unique run of zero-width spaces keeps the
/// fallbacks distinct; the prefix has no display width, so the visible alt
/// text is unchanged.
fn unique_image_alts(source: &str) -> String {
    // A markdown image always begins with `![`; when the source cannot contain
    // one, skip the whole parse and return the text unchanged.
    if !source.contains("![") {
        return source.to_owned();
    }
    let body = strip_frontmatter(source);
    let base = source.len() - body.len();
    let mut positions: Vec<usize> = Parser::new_ext(body, markdown_options(false))
        .into_offset_iter()
        .filter_map(|(event, range)| {
            if !matches!(event, Event::Start(Tag::Image { .. })) {
                return None;
            }
            let start = base + range.start;
            let end = base + range.end;
            let offset = source.get(start..end)?.find("![")?;
            Some(start + offset + "![".len())
        })
        .collect();
    if positions.is_empty() {
        return source.to_owned();
    }
    positions.sort_unstable();
    positions.dedup();

    let mut output = String::with_capacity(source.len() + positions.len());
    let mut cursor = 0;
    for (index, position) in positions.into_iter().enumerate() {
        if position < cursor || !source.is_char_boundary(position) {
            continue;
        }
        output.push_str(&source[cursor..position]);
        output.extend(std::iter::repeat_n('\u{200B}', index + 1));
        cursor = position;
    }
    output.push_str(&source[cursor..]);
    output
}

/// Apply link labels and image-alt uniqueness before rendering.
fn prepare_source(
    path: &Path,
    raw: &str,
    wikilinks: bool,
    overlays: bool,
) -> (String, Vec<RenderLink>) {
    if !may_contain_links(raw) {
        return (raw.to_owned(), Vec::new());
    }
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let links = render_links(raw, &stem, wikilinks);
    let mut source = if overlays {
        rewrite_links_plain(raw, &links, wikilinks)
    } else {
        rewrite_links(raw, &links, wikilinks)
    };
    if overlays && !links.is_empty() {
        append_source_footer(&mut source, &links);
    }
    (unique_image_alts(&source), links)
}

/// Whether `source` can contain any markdown link at all.
///
/// Every link the extractor recognises needs a `[` (inline, reference,
/// shortcut, or wikilink), a `<` (autolink or email autolink), or an
/// `http(s)://` bare URL. When none is present the note has no Tier 0 links and
/// nothing for `rewrite_links` to neutralise, so the extract and rewrite parses
/// are skipped. Images also contain a `[`, so [`unique_image_alts`] is
/// unaffected.
fn may_contain_links(source: &str) -> bool {
    source.contains('[') || source.contains('<') || source.contains("://")
}

/// Whether the image-overlay widget has any work beyond plain text.
fn has_overlay_assets(source: &str) -> bool {
    let body = strip_frontmatter(source);
    Parser::new_ext(body, markdown_options(false)).any(|event| {
        matches!(
            event,
            Event::Start(Tag::Image { .. }) | Event::InlineMath(_) | Event::DisplayMath(_)
        )
    })
}

/// Add the reference list for the image-overlay rendering path, whose text is
/// produced inside `MdcatWidget` rather than from `Reader::content`.
///
/// A zero-width space after `[` keeps mdcat's `remove_reference_line` from
/// mistaking our rows for its own image references. mdcat numbers an image's
/// alt text `alt[N]`; if it removes row `[N]:`, an identical-looking footer
/// row would be removed too.
fn append_source_footer(source: &mut String, links: &[RenderLink]) {
    if !source.ends_with('\n') {
        source.push('\n');
    }
    source.push('\n');
    for (index, link) in links.iter().enumerate() {
        let row = format!("[\u{200b}{}]: {}", index + 1, link.footer);
        source.push_str(&escape_markdown_text(&row));
        source.push_str("  \n");
    }
}

/// Remove mdcat's reference rows and inline numbers, then add the link footer.
fn finish_content(
    mut content: Text<'static>,
    links: &[RenderLink],
    link_style: Style,
) -> Text<'static> {
    remove_generated_references(&mut content);
    if links.is_empty() {
        return content;
    }

    content.lines.push(Line::default());
    for (index, link) in links.iter().enumerate() {
        content.lines.push(Line::from(vec![
            Span::styled(format!("[{}]: ", index + 1), link_style),
            Span::styled(link.footer.clone(), link_style),
        ]));
    }
    content.lines.push(Line::default());
    content
}

fn remove_generated_references(content: &mut Text<'static>) {
    let mut references: Vec<usize> = Vec::new();
    let mut kept = Vec::with_capacity(content.lines.len());
    for line in std::mem::take(&mut content.lines) {
        if let Some(number) = reference_row(&line) {
            references.push(number);
        } else {
            kept.push(line);
        }
    }
    if references.is_empty() {
        content.lines = kept;
        return;
    }

    let numbers: std::collections::HashSet<usize> = references.into_iter().collect();
    for line in &mut kept {
        line.spans.retain(|span| {
            !(auto_label_number(span.content.as_ref())
                .is_some_and(|number| numbers.contains(&number)))
        });
    }
    while kept
        .last()
        .is_some_and(|line| line_text(line).trim().is_empty())
    {
        kept.pop();
    }
    content.lines = kept;
}

fn auto_label_number(text: &str) -> Option<usize> {
    let inner = text.strip_prefix('[')?.strip_suffix(']')?;
    if inner.is_empty() || !inner.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    inner.parse().ok()
}

fn reference_row(line: &Line<'_>) -> Option<usize> {
    let text = line_text(line);
    let rest = text.strip_prefix('[')?;
    let (number, _) = rest.split_once("]: ")?;
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    number.parse().ok()
}

/// Renderer for image-aware drawing at `width` columns.
///
/// The single lifetime keeps every borrow tied to the reader's fields, which
/// stay disjoint from the widget state borrowed for drawing.
fn image_renderer<'r>(
    environment: Option<&'r Environment>,
    resources: &'r dyn ResourceUrlHandler,
    width: u16,
    picker: Option<&'r ImagePicker>,
    render_theme: &'r ReaderRenderTheme,
) -> Renderer<'r> {
    let mut options = RenderOptions::default()
        .width(width)
        .theme(render_theme.mdcat.clone())
        .syntax_theme(render_theme.syntax.clone());
    if let Some(environment) = environment {
        options = options.environment(environment.clone());
    }
    options = options.resource_handler(resources);
    options = match picker {
        Some(picker) => options.images(ImageMode::Picker(picker.clone())),
        None => options.images(ImageMode::TextOnly),
    };
    Renderer::new(options)
}

fn render(
    environment: Option<&Environment>,
    source: &str,
    width: u16,
    render_theme: &ReaderRenderTheme,
) -> Result<Text<'static>, ReaderError> {
    let mut options = RenderOptions::default()
        .width(width)
        .theme(render_theme.mdcat.clone())
        .syntax_theme(render_theme.syntax.clone());
    if let Some(environment) = environment {
        options = options.environment(environment.clone());
    }

    Renderer::new(options)
        .text_from_str(source)
        .map_err(ReaderError::Render)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn note(source: &str) -> (tempfile::TempDir, Reader) {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, source).expect("write note");
        let reader = Reader::open(&path, 40, 5, None, ImageStore::new()).expect("open reader");
        (temp, reader)
    }

    /// Wait until every image prefetched by the reader has finished.
    fn wait_for_images(store: &ImageStore) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while store.has_pending() {
            assert!(
                Instant::now() < deadline,
                "reader images did not finish loading"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = store.drain_completions();
    }

    fn kitty_picker() -> ImagePicker {
        let mut picker = ImagePicker::halfblocks();
        picker.set_protocol_type(ImageProtocol::Kitty);
        picker
    }

    fn write_png(path: &Path, width: u32, height: u32) {
        let picture = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        picture.save(path).expect("write png");
    }

    fn png_bytes(width: u32, height: u32) -> Vec<u8> {
        let picture = image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        let mut png = Vec::new();
        picture
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .expect("encode png");
        png
    }

    /// Serve `png` once over HTTP on loopback for the remote image test.
    fn serve_png_once(png: Vec<u8>) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                png.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&png);
        });
        addr
    }

    /// Serve `png` once, but wait for `release` before answering so a test can
    /// observe the reader before the image finishes loading.
    fn serve_png_when_released(png: Vec<u8>, release: mpsc::Receiver<()>) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let _ = release.recv();
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                png.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&png);
        });
        addr
    }

    fn long_note() -> String {
        (0..60)
            .map(|index| format!("Paragraph {index:02}"))
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    fn content_line(reader: &Reader, needle: &str) -> usize {
        reader
            .content()
            .lines
            .iter()
            .position(|line| line_text(line).contains(needle))
            .unwrap_or_else(|| panic!("missing line containing {needle}"))
    }

    fn rendered_text(reader: &Reader) -> String {
        reader
            .content()
            .lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn buffer_lines(terminal: &Terminal<TestBackend>) -> Vec<String> {
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer.cell((x, y)).expect("cell").symbol())
                    .collect()
            })
            .collect()
    }

    fn kitty_transmitted(terminal: &Terminal<TestBackend>) -> bool {
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .any(|cell| cell.symbol().contains("\u{1b}_G"))
    }

    #[test]
    fn opens_and_renders_markdown() {
        let (_temp, reader) = note("# Title\n\nHello **world**\n");

        assert!(reader.path().ends_with("note.md"));
        assert!(!reader.has_images());
        assert!(rendered_text(&reader).contains("Title"));
        assert!(rendered_text(&reader).contains("Hello world"));
    }

    #[test]
    fn scrolling_clamps_at_both_ends() {
        let (_temp, mut reader) = note(&long_note());

        assert!(reader.max_scroll() > 0);
        assert_eq!(reader.scroll(), 0);

        reader.scroll_by(-1);
        assert_eq!(reader.scroll(), 0);

        reader.scroll_by(3);
        assert_eq!(reader.scroll(), 3);

        reader.bottom();
        assert_eq!(reader.scroll(), reader.max_scroll());
        assert_eq!(reader.percent(), 100);

        reader.top();
        assert_eq!(reader.scroll(), 0);
        assert_eq!(reader.percent(), 0);
    }

    #[test]
    fn pages_move_by_the_viewport_height() {
        let (_temp, mut reader) = note(&long_note());

        reader.page_by(1);
        assert_eq!(reader.scroll(), 5);

        reader.page_by(-1);
        assert_eq!(reader.scroll(), 0);
    }

    #[test]
    fn a_note_that_fits_reads_as_complete() {
        let (_temp, reader) = note("Short note\n");

        assert_eq!(reader.max_scroll(), 0);
        assert_eq!(reader.percent(), 100);
    }

    #[test]
    fn resize_keeps_the_reading_position() {
        let (_temp, mut reader) = note(&long_note());

        reader.bottom();
        reader.resize(20, 8).expect("reflow");
        assert_eq!(reader.scroll(), reader.max_scroll());
        assert_eq!(reader.percent(), 100);

        reader.resize(80, 8).expect("reflow");
        assert!(reader.scroll() <= reader.max_scroll());
    }

    #[test]
    fn missing_note_reports_a_read_error() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("missing.md");

        let error = Reader::open(&path, 40, 5, None, ImageStore::new()).expect_err("missing note");

        assert!(matches!(error, ReaderError::Read { .. }));
    }

    #[test]
    fn reload_picks_up_saved_changes_and_keeps_the_position() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, long_note()).expect("write note");
        let mut reader = Reader::open(&path, 40, 8, None, ImageStore::new()).expect("open reader");

        reader.bottom();
        assert_eq!(reader.percent(), 100);

        fs::write(&path, format!("{}\n\nAppended line\n", long_note())).expect("rewrite note");
        reader.reload().expect("reload");

        assert!(rendered_text(&reader).contains("Appended line"));
        assert_eq!(reader.percent(), 100);
    }

    #[test]
    fn reload_of_a_removed_note_reports_a_read_error() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, "Hello\n").expect("write note");
        let mut reader = Reader::open(&path, 40, 5, None, ImageStore::new()).expect("open reader");

        fs::remove_file(&path).expect("remove note");

        assert!(matches!(
            reader.reload().expect_err("reload must fail"),
            ReaderError::Read { .. }
        ));
    }

    #[test]
    fn reload_if_changed_reloads_a_saved_note() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, "Hello\n").expect("write note");
        let mut reader = Reader::open(&path, 40, 5, None, ImageStore::new()).expect("open reader");

        fs::write(&path, "Hello updated\n").expect("rewrite note");
        reader.reload_if_changed().expect("reload");

        assert!(rendered_text(&reader).contains("Hello updated"));
    }

    #[test]
    fn reload_if_changed_skips_an_unchanged_stamp_and_reports_removed_notes() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, "# Note\n\nfirst\n").expect("write note");
        let mut reader = Reader::open(&path, 40, 5, None, ImageStore::new()).expect("open reader");
        let before = fs::metadata(&path).expect("metadata").modified().ok();
        let size = fs::metadata(&path).expect("metadata").len();

        fs::write(&path, "# Note\n\nother\n").expect("rewrite note");
        let file = fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open note");
        if let Some(before) = before {
            file.set_modified(before).expect("restore mtime");
        }
        drop(file);
        assert_eq!(fs::metadata(&path).expect("metadata").len(), size);
        reader.reload_if_changed().expect("skipped reload");
        assert!(rendered_text(&reader).contains("first"));

        fs::remove_file(&path).expect("remove note");
        assert!(matches!(
            reader.reload_if_changed().expect_err("reload must fail"),
            ReaderError::Read { .. }
        ));
    }

    #[test]
    fn local_image_renders_as_an_overlay_with_a_kitty_picker() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        write_png(&temp.path().join("tall.png"), 20, 120);
        fs::write(&path, "![Tall image](tall.png)\n").expect("write note");

        let plain = Reader::open(&path, 40, 8, None, ImageStore::new()).expect("open plain");
        let store = ImageStore::new();
        let mut imaged =
            Reader::open(&path, 40, 8, Some(kitty_picker()), store.clone()).expect("open imaged");

        assert!(imaged.has_images());
        assert!(rendered_text(&plain).contains("Tall image"));
        wait_for_images(&store);
        imaged.refresh_images().expect("refresh images");
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("terminal");
        terminal
            .draw(|frame| imaged.draw(frame, frame.area()))
            .expect("draw");
        assert!(imaged.lines > plain.content().lines.len());
    }

    #[test]
    fn missing_image_falls_back_to_alt_text() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, "![Alt text](nope.png)\n").expect("write note");
        let store = ImageStore::new();

        let reader =
            Reader::open(&path, 40, 8, Some(kitty_picker()), store.clone()).expect("open reader");
        wait_for_images(&store);

        assert!(reader.has_images());
        assert_eq!(reader.lines, reader.content().lines.len());
        assert!(rendered_text(&reader).contains("Alt text"));
    }

    #[test]
    fn remote_image_renders_as_an_overlay() {
        let png = png_bytes(20, 120);
        let addr = serve_png_once(png);
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, format!("![Remote](http://{addr}/pic.png)\n")).expect("write note");

        let plain = Reader::open(&path, 40, 8, None, ImageStore::new()).expect("open plain");
        let store = ImageStore::new();
        let mut imaged =
            Reader::open(&path, 40, 8, Some(kitty_picker()), store.clone()).expect("open imaged");

        wait_for_images(&store);
        imaged.refresh_images().expect("refresh images");
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("terminal");
        terminal
            .draw(|frame| imaged.draw(frame, frame.area()))
            .expect("draw");
        assert!(imaged.lines > plain.content().lines.len());
    }

    fn svg_bytes(width: u32, height: u32) -> Vec<u8> {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\">\
             <rect width=\"{width}\" height=\"{height}\" fill=\"red\"/></svg>"
        )
        .into_bytes()
    }

    #[test]
    fn local_svg_renders_as_an_overlay_with_a_kitty_picker() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(temp.path().join("tall.svg"), svg_bytes(20, 120)).expect("write svg");
        fs::write(&path, "![Tall vector](tall.svg)\n").expect("write note");

        let plain = Reader::open(&path, 40, 8, None, ImageStore::new()).expect("open plain");
        let store = ImageStore::new();
        let mut imaged =
            Reader::open(&path, 40, 8, Some(kitty_picker()), store.clone()).expect("open imaged");

        assert!(imaged.has_images());
        assert!(rendered_text(&plain).contains("Tall vector"));
        wait_for_images(&store);
        imaged.refresh_images().expect("refresh images");
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("terminal");
        terminal
            .draw(|frame| imaged.draw(frame, frame.area()))
            .expect("draw");
        assert!(imaged.lines > plain.content().lines.len());
    }

    #[test]
    fn remote_svg_renders_as_an_overlay() {
        let addr = serve_png_once(svg_bytes(20, 120));
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, format!("![Remote vector](http://{addr}/pic.svg)\n")).expect("write note");

        let plain = Reader::open(&path, 40, 8, None, ImageStore::new()).expect("open plain");
        let store = ImageStore::new();
        let mut imaged =
            Reader::open(&path, 40, 8, Some(kitty_picker()), store.clone()).expect("open imaged");

        wait_for_images(&store);
        imaged.refresh_images().expect("refresh images");
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("terminal");
        terminal
            .draw(|frame| imaged.draw(frame, frame.area()))
            .expect("draw");
        assert!(imaged.lines > plain.content().lines.len());
    }

    #[test]
    fn images_appear_after_prefetch_and_refresh() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        write_png(&temp.path().join("tall.png"), 20, 120);
        fs::write(&path, "![Tall image](tall.png)\n").expect("write note");
        let store = ImageStore::new();
        let mut reader =
            Reader::open(&path, 40, 8, Some(kitty_picker()), store.clone()).expect("open reader");

        wait_for_images(&store);
        reader.refresh_images().expect("refresh images");
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("terminal");
        terminal
            .draw(|frame| reader.draw(frame, frame.area()))
            .expect("draw");

        assert!(kitty_transmitted(&terminal));
    }

    #[test]
    fn first_frame_falls_back_to_alt_text_while_images_load() {
        let (release, wait) = mpsc::channel();
        let addr = serve_png_when_released(png_bytes(20, 120), wait);
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, format!("![Remote](http://{addr}/pic.png)\n")).expect("write note");
        let store = ImageStore::new();
        let mut reader =
            Reader::open(&path, 40, 8, Some(kitty_picker()), store.clone()).expect("open reader");

        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("terminal");
        terminal
            .draw(|frame| reader.draw(frame, frame.area()))
            .expect("draw");
        assert!(!kitty_transmitted(&terminal));
        assert!(
            buffer_lines(&terminal)
                .iter()
                .any(|line| line.contains("Remote"))
        );

        release.send(()).expect("release image response");
        wait_for_images(&store);
        reader.refresh_images().expect("refresh images");
        terminal
            .draw(|frame| reader.draw(frame, frame.area()))
            .expect("draw");
        assert!(kitty_transmitted(&terminal));
    }

    #[test]
    fn first_frame_transmits_math_images() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, "Inline $E = mc^2$ math.\n").expect("write note");
        let mut reader = Reader::open(&path, 40, 8, Some(kitty_picker()), ImageStore::new())
            .expect("open reader");

        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("terminal");
        terminal
            .draw(|frame| reader.draw(frame, frame.area()))
            .expect("draw");

        assert!(kitty_transmitted(&terminal));
    }

    #[test]
    fn shared_image_alts_get_distinct_markers() {
        let source = "![Logo](a.png)\n\n![Logo](b.png)\n\n```\n![Logo](c.png)\n```\n";

        let rewritten = unique_image_alts(source);

        assert!(rewritten.contains("![\u{200B}Logo](a.png)"));
        assert!(rewritten.contains("![\u{200B}\u{200B}Logo](b.png)"));
        assert!(rewritten.contains("```\n![Logo](c.png)\n```"));
    }

    #[test]
    fn unique_image_alts_leaves_a_source_without_images_unchanged() {
        let source = "# Title\n\nPlain text with an exclamation! and a bracket [here].\n";

        assert_eq!(unique_image_alts(source), source);
    }

    #[test]
    fn unique_image_alts_leaves_escaped_image_syntax_unchanged() {
        // `![` is present, so the parse runs, but there is no image event.
        let source = "Literal \\![not an image](x.png) text.\n";

        assert_eq!(unique_image_alts(source), source);
    }

    #[test]
    fn a_note_without_link_syntax_has_no_render_links() {
        let (_temp, reader) = note("# Title\n\nPlain words and numbers 12345, no delimiters.\n");

        assert!(reader.links.is_empty());
        assert!(rendered_text(&reader).contains("Plain words"));
    }

    #[test]
    fn a_bare_url_still_yields_a_render_link() {
        let (_temp, reader) = note("See https://example.com/x for details.\n");

        assert_eq!(reader.links.len(), 1);
        assert_eq!(reader.links[0].footer, "https://example.com/x");
    }

    #[test]
    fn a_missing_image_does_not_steal_a_later_shared_alt() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        write_png(&temp.path().join("real.png"), 20, 120);
        fs::write(
            &path,
            "Before\n\n![The Rust logo](missing.png)\n\nAfter first\n\n\
             ![The Rust logo](real.png)\n\nAfter second\n",
        )
        .expect("write note");
        let store = ImageStore::new();
        let mut reader =
            Reader::open(&path, 40, 30, Some(kitty_picker()), store.clone()).expect("open reader");

        wait_for_images(&store);
        reader.refresh_images().expect("refresh images");
        let mut terminal = Terminal::new(TestBackend::new(40, 30)).expect("terminal");
        terminal
            .draw(|frame| reader.draw(frame, frame.area()))
            .expect("draw");
        let lines = buffer_lines(&terminal);
        let fallback = lines
            .iter()
            .position(|line| line.contains("The Rust logo"))
            .expect("missing image fallback");
        let after_first = lines
            .iter()
            .position(|line| line.contains("After first"))
            .expect("first paragraph");
        let after_second = lines
            .iter()
            .position(|line| line.contains("After second"))
            .expect("second paragraph");

        assert!(fallback < after_first);
        assert!(after_first < after_second);
    }

    #[test]
    fn reopening_a_note_reuses_cached_remote_images() {
        let png = png_bytes(20, 120);
        let addr = serve_png_once(png);
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, format!("![Remote](http://{addr}/pic.png)\n")).expect("write note");
        let store = ImageStore::new();

        let mut first =
            Reader::open(&path, 40, 8, Some(kitty_picker()), store.clone()).expect("open first");
        wait_for_images(&store);
        first.refresh_images().expect("refresh images");
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("terminal");
        terminal
            .draw(|frame| first.draw(frame, frame.area()))
            .expect("first draw");
        assert!(kitty_transmitted(&terminal));

        // The cache answers the second open without another request.
        let mut second =
            Reader::open(&path, 40, 8, Some(kitty_picker()), store.clone()).expect("open second");
        assert!(!store.has_pending());
        let mut terminal = Terminal::new(TestBackend::new(40, 8)).expect("terminal");
        terminal
            .draw(|frame| second.draw(frame, frame.area()))
            .expect("second draw");
        assert!(kitty_transmitted(&terminal));
    }

    #[test]
    fn refresh_images_rebuilds_zellij_spacers_and_keeps_the_position() {
        let (release, wait) = mpsc::channel();
        let addr = serve_png_when_released(png_bytes(20, 120), wait);
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(
            &path,
            format!("![Tall image](http://{addr}/pic.png)\n\n{}", long_note()),
        )
        .expect("write note");
        let plain = Reader::open(&path, 40, 8, None, ImageStore::new()).expect("open plain");
        let store = ImageStore::new();
        let mut reader =
            Reader::open_zellij(&path, 40, 8, (10, 20), store.clone()).expect("open zellij reader");

        assert!(
            reader
                .zellij_images()
                .as_ref()
                .is_some_and(|painter| painter.is_empty())
        );
        reader.bottom();
        assert_eq!(reader.percent(), 100);

        release.send(()).expect("release image response");
        wait_for_images(&store);
        reader.refresh_images().expect("refresh images");

        assert!(!reader.zellij_images().as_ref().expect("painter").is_empty());
        assert!(reader.content().lines.len() > plain.content().lines.len());
        assert_eq!(reader.percent(), 100);

        reader.resize(20, 8).expect("reflow");
        assert!(!reader.zellij_images().as_ref().expect("painter").is_empty());
    }

    #[test]
    fn refresh_images_keeps_the_same_text_line_at_the_top() {
        let (release, wait) = mpsc::channel();
        let addr = serve_png_when_released(png_bytes(20, 120), wait);
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(
            &path,
            format!("![Tall image](http://{addr}/pic.png)\n\n{}", long_note()),
        )
        .expect("write note");
        let store = ImageStore::new();
        let mut reader =
            Reader::open_zellij(&path, 40, 8, (10, 20), store.clone()).expect("open zellij reader");

        let old_line = content_line(&reader, "Paragraph 10");
        reader.scroll = old_line;

        release.send(()).expect("release image response");
        wait_for_images(&store);
        reader.refresh_images().expect("refresh images");

        let new_line = content_line(&reader, "Paragraph 10");
        assert!(new_line > old_line, "image rows should be inserted above");
        assert_eq!(reader.scroll(), new_line);
    }

    #[test]
    fn repeated_refreshes_do_not_duplicate_zellij_spacers() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        write_png(&temp.path().join("tall.png"), 20, 120);
        fs::write(&path, "![Tall image](tall.png)\n\nAfter\n").expect("write note");
        let store = ImageStore::new();
        let mut reader =
            Reader::open_zellij(&path, 40, 8, (10, 20), store.clone()).expect("open zellij reader");
        wait_for_images(&store);

        reader.refresh_images().expect("first refresh");
        let lines = reader.content().lines.len();
        reader.refresh_images().expect("second refresh");
        reader.refresh_images().expect("third refresh");

        assert_eq!(reader.content().lines.len(), lines);
        assert!(!reader.zellij_images().as_ref().expect("painter").is_empty());
    }

    #[test]
    fn renders_numbered_link_labels_and_note_footer() {
        let (_temp, reader) =
            note("# Title\n\n[one](a.md) [[Wiki]] <https://example.com> https://example.org\n");
        let text = rendered_text(&reader);

        assert!(text.contains("one[1]"), "{text}");
        assert!(text.contains("Wiki[2]"), "{text}");
        assert!(text.contains("https://example.com ↗[3]"), "{text}");
        assert!(text.contains("https://example.org ↗[4]"), "{text}");
        assert!(text.contains("[1]: a.md"), "{text}");
        assert!(text.contains("[2]: Wiki"), "{text}");
        assert!(text.contains("[3]: https://example.com"), "{text}");
        assert!(text.contains("[4]: https://example.org"), "{text}");
        assert!(!text.contains("one[1]["), "{text}");
    }

    #[test]
    fn image_reference_numbers_do_not_consume_link_numbers() {
        let (_temp, reader) = note("![alt](image.png)\n\n[one](a.md)\n");
        let text = rendered_text(&reader);

        assert!(text.contains("alt"), "{text}");
        assert!(!text.contains("alt[1]"), "{text}");
        assert!(text.contains("one[1]"), "{text}");
        assert!(text.contains("[1]: a.md"), "{text}");
        assert!(!text.contains("image.png"), "{text}");
    }

    #[test]
    fn a_picker_without_images_keeps_the_finished_link_text() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("note.md");
        fs::write(&path, "# Title\n\n[one](a.md) and https://example.com\n").expect("write");
        let reader = Reader::open(
            &path,
            80,
            20,
            Some(ImagePicker::halfblocks()),
            ImageStore::new(),
        )
        .expect("open reader");

        assert!(!reader.has_images());
        let text = rendered_text(&reader);
        assert!(text.contains("one[1]"), "{text}");
        assert!(text.contains("https://example.com ↗[2]"), "{text}");
        assert!(text.contains("[1]: a.md"), "{text}");
    }

    #[test]
    fn widget_path_keeps_link_labels_without_mdcat_numbering() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        write_png(&temp.path().join("tall.png"), 20, 120);
        fs::write(&path, "[one](a.md)\n\n![Tall image](tall.png)\n").expect("write note");
        let store = ImageStore::new();
        let mut reader =
            Reader::open(&path, 60, 30, Some(kitty_picker()), store.clone()).expect("open reader");

        assert!(reader.has_images());
        wait_for_images(&store);
        reader.refresh_images().expect("refresh images");
        let mut terminal = Terminal::new(TestBackend::new(60, 30)).expect("terminal");
        terminal
            .draw(|frame| reader.draw(frame, frame.area()))
            .expect("draw");
        let text = buffer_lines(&terminal).join("").replace('\u{200b}', "");

        assert!(text.contains("one[1]"), "{text}");
        assert!(text.contains("[1]: a.md"), "{text}");
        assert!(!text.contains("one[1]["), "{text}");
    }

    #[test]
    fn scrolling_to_a_heading_finds_the_matching_rendered_line() {
        let source = format!(
            "# One\n\n{}\n\n## Details\n\n{}\n",
            long_note(),
            long_note()
        );
        let (_temp, mut reader) = note(&source);
        reader.resize(40, 10).expect("resize reader");
        assert!(reader.scroll_to_heading("Details", 0));
        assert!(reader.scroll() > 0);
        assert!(
            reader.content().lines[reader.scroll()]
                .spans
                .iter()
                .any(|span| span.content.contains("Details"))
        );
    }

    fn searchable_note() -> String {
        (0..40)
            .map(|index| {
                if matches!(index, 5 | 20 | 35) {
                    format!("item {index:02} needle")
                } else {
                    format!("item {index:02}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    #[test]
    fn reader_search_selects_from_live_anchor_and_scrolls_minimally() {
        let (_temp, mut reader) = note(&searchable_note());
        reader.resize(80, 6).expect("resize reader");
        let first = content_line(&reader, "item 05 needle");
        let second = content_line(&reader, "item 20 needle");
        let third = content_line(&reader, "item 35 needle");

        reader.scroll_to(first + 1);
        reader.start_search();
        assert!(reader.is_search_active());
        assert!(reader.is_search_editing());

        reader.update_search_query("NEEDLE");
        assert_eq!(reader.search_query(), "NEEDLE");
        assert_eq!(reader.search_total(), 3);
        assert_eq!(reader.search_current_position(), 2);
        assert_eq!(reader.scroll() + reader.viewport - 1, second);

        reader.confirm_search();
        assert!(!reader.is_search_editing());
        assert!(reader.is_search_active());
        assert_eq!(reader.search_current_position(), 2);

        assert!(reader.next_match());
        assert_eq!(reader.search_current_position(), 3);
        assert_eq!(reader.scroll() + reader.viewport - 1, third);

        assert!(reader.next_match());
        assert_eq!(reader.search_current_position(), 1);
        assert_eq!(reader.scroll(), first);

        assert!(reader.previous_match());
        assert_eq!(reader.search_current_position(), 3);
        assert_eq!(reader.scroll() + reader.viewport - 1, third);

        let scroll = reader.scroll();
        reader.clear_search();
        assert!(!reader.is_search_active());
        assert_eq!(reader.search_query(), "");
        assert_eq!(reader.search_total(), 0);
        assert_eq!(reader.scroll(), scroll);
    }

    #[test]
    fn reader_search_empty_query_and_no_matches_do_not_scroll() {
        let (_temp, mut reader) = note(&searchable_note());
        reader.resize(80, 6).expect("resize reader");
        reader.scroll_to(8);

        reader.start_search();
        reader.update_search_query("");
        assert_eq!(reader.search_total(), 0);
        assert_eq!(reader.search_current_position(), 0);
        assert_eq!(reader.scroll(), 8);

        reader.update_search_query("absent");
        assert_eq!(reader.search_total(), 0);
        assert_eq!(reader.scroll(), 8);
        assert!(!reader.next_match());
        assert!(!reader.previous_match());

        reader.cancel_search();
        assert!(!reader.is_search_active());
        assert_eq!(reader.scroll(), 8);
    }

    #[test]
    fn reader_search_query_is_not_trimmed_and_highlights_current() {
        let (_temp, mut reader) = note("alpha beta\n\nalpha beta\n");
        reader.start_search();
        reader.update_search_query(" ");

        assert_eq!(reader.search_total(), 2);
        assert_eq!(reader.search_query(), " ");
        let line = content_line(&reader, "alpha beta");
        let highlights = reader.search_highlights(line);
        assert_eq!(highlights.len(), 1);
        assert!(highlights[0].current);
        assert!(highlights[0].start < highlights[0].end);
    }

    #[test]
    fn reader_search_recomputes_on_reload_and_resize() {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        fs::write(&path, "Alpha needle\n\nMiddle\n\nBeta needle\n").expect("write note");
        let mut reader = Reader::open(&path, 80, 4, None, ImageStore::new()).expect("open reader");

        reader.start_search();
        reader.update_search_query("needle");
        reader.confirm_search();
        assert!(reader.next_match());
        let beta_line = content_line(&reader, "Beta needle");
        assert_eq!(reader.search_current_position(), 2);

        fs::write(
            &path,
            "Inserted header\n\nAlpha needle\n\nMiddle\n\nBeta needle\n",
        )
        .expect("rewrite note");
        reader.reload().expect("reload");
        assert_eq!(reader.search_query(), "needle");
        assert_eq!(reader.search_total(), 2);
        assert_eq!(reader.search_current_position(), 2);
        let reloaded_beta = content_line(&reader, "Beta needle");
        assert!(reloaded_beta > beta_line);
        assert_eq!(reader.search_matches()[1].line, reloaded_beta);
        assert!(!reader.is_search_editing());

        let long_word = "needle".repeat(10);
        fs::write(&path, format!("{long_word} needle\n")).expect("rewrite note");
        reader.reload().expect("reload");
        reader.resize(20, 4).expect("resize");
        assert_eq!(reader.search_query(), "needle");
        assert!(reader.search_total() >= 2);
        let current = reader
            .search()
            .current_match()
            .expect("current match survives reflow");
        let line = reader.content().lines[current.line].clone();
        let text = line_text(&line);
        assert!(text[current.start..current.end].eq_ignore_ascii_case("needle"));
    }
}
