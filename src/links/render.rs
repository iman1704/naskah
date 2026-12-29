//! Render-only link labels and footer rows.
//!
//! The stored note is never rewritten. Before handing markdown to mdcat, the
//! reader replaces each Tier 0 link (and other link syntax) with a link whose
//! destination equals its visible text. mdcat then keeps the link styling but
//! does not add its own reference number, leaving the numbering to the caller.
//!
//! `render_links` prepares the visible label and footer target for each
//! extracted link. `rewrite_links` applies those labels to a source string
//! using the byte ranges from extraction.

use std::collections::HashSet;
use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use pulldown_cmark_mdcat::{markdown_options, strip_frontmatter};

use super::extract::{LinkKind, RawLink, extract};
use super::resolve::{display_text, is_web_target};

/// Unicode glyph shown after external and same-note links.
pub const EXTERNAL_MARKER: &str = "↗";
/// Unicode glyph shown after a same-note anchor link.
pub const SAME_NOTE_MARKER: &str = "↴";
/// ASCII fallback for [`EXTERNAL_MARKER`].
pub const EXTERNAL_MARKER_ASCII: &str = "^";
/// ASCII fallback for [`SAME_NOTE_MARKER`].
pub const SAME_NOTE_MARKER_ASCII: &str = "v";

/// The extra marker a link gets after its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkMarker {
    /// Web link: `↗` before the number.
    External,
    /// Same-note anchor: `↴` before the number.
    SameNoteAnchor,
}

/// Display information for one Tier 0 link, in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderLink {
    /// Byte range of the link in the original note source.
    pub range: Range<usize>,
    /// Link syntax that produced it.
    pub kind: LinkKind,
    /// Visible label before the marker and number are appended.
    pub display: String,
    /// Target text shown in the `[N]: target` footer row.
    pub footer: String,
    /// Optional state marker.
    pub marker: Option<LinkMarker>,
}

impl RenderLink {
    /// The glyph appended for this link's marker, if any.
    pub fn marker_glyph(&self) -> Option<&'static str> {
        match self.marker {
            Some(LinkMarker::External) => Some(EXTERNAL_MARKER),
            Some(LinkMarker::SameNoteAnchor) => Some(SAME_NOTE_MARKER),
            None => None,
        }
    }

    /// Visible label with marker and `[N]`, where `number` is one-based.
    pub fn labelled(&self, number: usize) -> String {
        let mut visible = self.display.trim_end().to_owned();
        if let Some(glyph) = self.marker_glyph() {
            visible.push(' ');
            visible.push_str(glyph);
        }
        visible.push_str(&format!("[{number}]"));
        visible
    }
}

/// Build render labels for the Tier 0 links extracted from `source`.
pub fn render_links(source: &str, filename_stem: &str, wikilinks: bool) -> Vec<RenderLink> {
    extract(source, filename_stem, wikilinks)
        .links
        .iter()
        .map(RenderLink::from_raw)
        .collect()
}

impl RenderLink {
    fn from_raw(link: &RawLink) -> Self {
        let external = matches!(link.kind, LinkKind::Autolink | LinkKind::BareUrl)
            || is_web_target(&link.target);
        let marker = if external {
            Some(LinkMarker::External)
        } else if link.kind == LinkKind::SameNoteAnchor {
            Some(LinkMarker::SameNoteAnchor)
        } else {
            None
        };
        Self {
            range: link.range.clone(),
            kind: link.kind,
            display: link_display(link),
            footer: footer_target(link),
            marker,
        }
    }
}

fn link_display(link: &RawLink) -> String {
    if link.kind != LinkKind::WikiLink {
        return link.display.clone();
    }

    let written = match &link.anchor {
        Some(anchor) if link.target.is_empty() => format!("#{anchor}"),
        Some(anchor) => format!("{}#{anchor}", link.target),
        None => link.target.clone(),
    };
    if link.display != written {
        return link.display.clone();
    }

    let anchor = link.anchor.as_deref().filter(|anchor| !anchor.is_empty());
    if link.target.is_empty() {
        return anchor.map(display_text).unwrap_or_default();
    }

    let segment = link
        .target
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&link.target);
    let segment = display_text(strip_md_suffix(segment));
    match anchor {
        Some(anchor) => format!("{segment} › {}", display_text(anchor)),
        None => segment,
    }
}

fn footer_target(link: &RawLink) -> String {
    if matches!(link.kind, LinkKind::Autolink | LinkKind::BareUrl) || is_web_target(&link.target) {
        return link.target.trim().to_owned();
    }

    let base = display_text(&link.target);
    match link.anchor.as_deref().filter(|anchor| !anchor.is_empty()) {
        Some(anchor) => format!("{base}#{}", display_text(anchor)),
        None => base,
    }
}

fn strip_md_suffix(text: &str) -> &str {
    if let Some(start) = text.len().checked_sub(3)
        && text
            .get(start..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".md"))
    {
        return &text[..start];
    }
    text
}

/// Rewrite link syntax so mdcat renders our labels and no reference numbers.
///
/// Each Tier 0 link becomes a link whose destination equals its rendered
/// label, which keeps mdcat's link styling but suppresses its own reference
/// numbering. Other links (reference links, mailto, local files, custom
/// schemes) are neutralised the same way without a number; images are left
/// untouched. Frontmatter is left as written.
pub fn rewrite_links(source: &str, links: &[RenderLink], wikilinks: bool) -> String {
    rewrite(source, links, wikilinks, false)
}

/// Like [`rewrite_links`], but make links plain text so the image-overlay
/// widget path cannot add mdcat's own reference numbers.
pub fn rewrite_links_plain(source: &str, links: &[RenderLink], wikilinks: bool) -> String {
    rewrite(source, links, wikilinks, true)
}

fn rewrite(source: &str, links: &[RenderLink], wikilinks: bool, plain: bool) -> String {
    let body = strip_frontmatter(source);
    let offset = source.len() - body.len();
    let mut edits: Vec<(Range<usize>, String)> = links
        .iter()
        .enumerate()
        .map(|(index, link)| {
            let visible = link.labelled(index + 1);
            let replacement = if plain {
                escape_markdown_text(&visible)
            } else {
                bracket_link(&visible)
            };
            (link.range.clone(), replacement)
        })
        .collect();

    let mut options = markdown_options(false);
    if wikilinks {
        options |= Options::ENABLE_WIKILINKS;
    }
    // Tier 0 links already produced edits above; the parse below only adds
    // deferred links, so a hash set keeps the membership check O(1) per link
    // instead of scanning every Tier 0 link for each one.
    let tier0: HashSet<(usize, usize)> = links
        .iter()
        .map(|link| (link.range.start, link.range.end))
        .collect();
    let mut active: Option<LinkBuilder> = None;
    for (event, range) in Parser::new_ext(body, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                active = Some(LinkBuilder {
                    range: (range.start + offset)..(range.end + offset),
                    display: String::new(),
                    fallback: dest_url.into_string(),
                });
            }
            Event::End(TagEnd::Link) => {
                let Some(link) = active.take() else {
                    continue;
                };
                if tier0.contains(&(link.range.start, link.range.end)) {
                    continue;
                }
                let display = if link.display.trim().is_empty() {
                    link.fallback
                } else {
                    link.display
                };
                let replacement = if plain {
                    escape_markdown_text(display.trim())
                } else {
                    unnumbered_link(&display)
                };
                edits.push((link.range, replacement));
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(link) = active.as_mut() {
                    link.display.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(link) = active.as_mut() {
                    link.display.push(' ');
                }
            }
            _ => {}
        }
    }

    edits.sort_by_key(|(range, _)| range.start);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    for (range, replacement) in edits {
        if range.start < cursor || range.end > source.len() {
            continue;
        }
        output.push_str(&source[cursor..range.start]);
        output.push_str(&replacement);
        cursor = range.end;
    }
    output.push_str(&source[cursor..]);
    output
}

struct LinkBuilder {
    range: Range<usize>,
    display: String,
    fallback: String,
}

fn unnumbered_link(display: &str) -> String {
    let visible = display.trim();
    if visible.is_empty() {
        return String::new();
    }
    bracket_link(visible)
}

/// A link whose destination equals its visible label, so mdcat keeps its
/// styling but does not add a reference number.
fn bracket_link(visible: &str) -> String {
    format!(
        "[{}](<{}>)",
        escape_link_text(visible),
        escape_destination(visible)
    )
}

fn escape_link_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_ascii_punctuation() {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// Escape plain text so markdown renders it literally.
pub fn escape_markdown_text(text: &str) -> String {
    escape_link_text(text)
}

fn escape_destination(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\\' | '<' | '>') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_and_dest(source: &str) -> (String, String) {
        let mut text = String::new();
        let mut dest = String::new();
        for event in Parser::new_ext(source, markdown_options(false)) {
            match event {
                Event::Text(value) => text.push_str(&value),
                Event::Start(Tag::Link { dest_url, .. }) => dest = dest_url.into_string(),
                _ => {}
            }
        }
        (text, dest)
    }

    #[test]
    fn labels_include_markers_and_numbers() {
        let source = "[plain](a.md) [web](https://example.com) [jump](#part)\n\n[[Note|Alias]]\n";
        let links = render_links(source, "note", true);

        assert_eq!(links[0].labelled(1), "plain[1]");
        assert_eq!(links[1].labelled(2), "web ↗[2]");
        assert_eq!(links[1].footer, "https://example.com");
        assert_eq!(links[2].labelled(3), "jump ↴[3]");
        assert_eq!(links[2].footer, "#part");
        assert_eq!(links[3].labelled(4), "Alias[4]");
        assert_eq!(links[3].footer, "Note");
    }

    #[test]
    fn wikilink_display_uses_the_last_segment_and_heading() {
        let source = "[[folder/Note#Heading]] [[Note]] [[#Part]] [[folder/Note.md]]\n";
        let links = render_links(source, "note", true);

        assert_eq!(links[0].display, "Note › Heading");
        assert_eq!(links[0].footer, "folder/Note#Heading");
        assert_eq!(links[1].display, "Note");
        assert_eq!(links[2].display, "Part");
        assert_eq!(links[2].footer, "#Part");
        assert_eq!(links[3].display, "Note");
    }

    #[test]
    fn display_decodes_percent_encoding() {
        let source = "[spaced](<my%20note.md>)\n";
        let links = render_links(source, "note", true);

        assert_eq!(links[0].display, "spaced");
        assert_eq!(links[0].footer, "my note.md");
    }

    #[test]
    fn generated_links_have_destination_equal_to_their_visible_text() {
        let source = "[a [bracketed] *label*](a.md) and https://example.com/x.\n";
        let links = render_links(source, "note", true);
        let rewritten = rewrite_links(source, &links, true);

        let (text, destination) = text_and_dest(&rewritten);
        assert!(text.contains("[1]"));
        assert!(text.contains("https://example.com/x ↗[2]"));
        assert!(!destination.is_empty());

        // Every link has text == destination after markdown escaping, so
        // mdcat's `needs_reference` check is false.
        let mut pending: Option<(String, String)> = None;
        for event in Parser::new_ext(&rewritten, markdown_options(false)) {
            match event {
                Event::Start(Tag::Link { dest_url, .. }) => {
                    pending = Some((String::new(), dest_url.into_string()));
                }
                Event::Text(text) => {
                    if let Some((text_acc, _)) = pending.as_mut() {
                        text_acc.push_str(&text);
                    }
                }
                Event::End(TagEnd::Link) => {
                    if let Some((text_acc, dest)) = pending.take() {
                        assert_eq!(text_acc.trim(), dest);
                    }
                }
                _ => {}
            }
        }
    }

    #[test]
    fn rewrite_keeps_images_and_neutralises_deferred_links() {
        let source = "[ref][label] ![alt](image.png) [file](data.csv)\n\n[label]: target.md\n";
        let links = render_links(source, "note", true);
        let rewritten = rewrite_links(source, &links, true);

        assert!(rewritten.contains("![alt](image.png)"));
        assert!(rewritten.contains("file"));
        assert!(!rewritten.contains("[file](data.csv)"));
        assert!(links.is_empty());
    }

    #[test]
    fn rewrite_numbers_every_tier0_link_once_among_deferred_links() {
        let source = "[a](a.md) [ref][x] [b](b.md) [c](c.md)\n\n[x]: d.md\n";
        let links = render_links(source, "note", true);
        assert_eq!(links.len(), 3);

        let rewritten = rewrite_links(source, &links, true);

        assert!(rewritten.contains("a[1]"));
        assert!(rewritten.contains("b[2]"));
        assert!(rewritten.contains("c[3]"));
        // The deferred reference link is neutralised, not numbered.
        assert!(!rewritten.contains("ref["));
    }
}
