//! Pure markdown extraction for the link index: headings and Tier 0 links.
//!
//! The parser is `pulldown-cmark` with the same base options the reader uses.
//! Code blocks and code spans never produce events for links, and frontmatter
//! is stripped before parsing, so neither contributes headings or links.
//! Link ordinals are the zero-based positions in [`Extracted::links`].

use std::collections::HashSet;
use std::ops::Range;

use pulldown_cmark::{Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};
use pulldown_cmark_mdcat::{markdown_options, strip_frontmatter};
use unicode_normalization::UnicodeNormalization;

/// A heading extracted from a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    /// Plain heading text without markdown markers.
    pub text: String,
    /// Heading level, 1 through 6.
    pub level: u8,
    /// GitHub-style slug, including any duplicate suffix.
    pub slug: String,
    /// Byte range of the heading in the note source.
    pub range: Range<usize>,
}

/// Syntax that produces a followable Tier 0 link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    /// `[text](note.md)` or `[text](note.md#heading)`.
    Inline,
    /// `[text](#heading)` pointing at the current note.
    SameNoteAnchor,
    /// `<https://example.com>`.
    Autolink,
    /// A GFM bare URL such as `https://example.com`.
    BareUrl,
    /// `[[Note]]`, `[[Note|alias]]`, or `[[Note#heading]]`.
    WikiLink,
}

/// One link occurrence in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawLink {
    /// Syntax that produced this link.
    pub kind: LinkKind,
    /// Target path or URL before resolution. For internal links this excludes
    /// the `#heading` part; it is kept as written (percent encoding included).
    pub target: String,
    /// Heading fragment without its leading `#`.
    pub anchor: Option<String>,
    /// Visible link text. For wikilink aliases this is the alias.
    pub display: String,
    /// Byte range of the whole link syntax in the note source.
    pub range: Range<usize>,
}

/// The parts of a note the link index keeps.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Extracted {
    /// First H1, or the filename stem when no H1 exists.
    pub title: String,
    /// Headings in document order with unique slugs.
    pub headings: Vec<Heading>,
    /// Followable Tier 0 links in document order.
    pub links: Vec<RawLink>,
}

/// Extract headings, Tier 0 links, and the title of `source`.
///
/// `filename_stem` is the filename without its markdown extension, used as
/// the title when the note has no non-empty H1. When `wikilinks` is false,
/// `[[...]]` stays plain text.
pub fn extract(source: &str, filename_stem: &str, wikilinks: bool) -> Extracted {
    let body = strip_frontmatter(source);
    let offset = source.len() - body.len();

    let mut options = markdown_options(false);
    if wikilinks {
        options |= Options::ENABLE_WIKILINKS;
    }

    let mut headings: Vec<Heading> = Vec::new();
    let mut links: Vec<RawLink> = Vec::new();
    let mut used_slugs = HashSet::new();
    let mut heading: Option<HeadingBuilder> = None;
    let mut link: Option<LinkBuilder> = None;
    let mut in_link = 0usize;
    let mut in_image = 0usize;
    let mut in_code_block = 0usize;

    for (event, range) in Parser::new_ext(body, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                heading = Some(HeadingBuilder {
                    text: String::new(),
                    level: heading_level(level),
                    range: shift(range, offset),
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                let Some(builder) = heading.take() else {
                    continue;
                };
                let text = builder.text.trim().to_owned();
                let mut base = slugify(&text);
                if base.is_empty() {
                    base = format!("heading-{}", headings.len() + 1);
                }
                let slug = unique_slug(&base, &mut used_slugs);
                headings.push(Heading {
                    text,
                    level: builder.level,
                    slug,
                    range: builder.range,
                });
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                in_link += 1;
                if let Some((kind, target, anchor)) =
                    classify_link(&link_type, &dest_url, &range, body)
                {
                    link = Some(LinkBuilder {
                        kind,
                        target,
                        anchor,
                        display: String::new(),
                        range: shift(range, offset),
                    });
                }
            }
            Event::End(TagEnd::Link) => {
                in_link = in_link.saturating_sub(1);
                let Some(builder) = link.take() else {
                    continue;
                };
                let display = if builder.display.is_empty() {
                    fallback_display(&builder)
                } else {
                    builder.display
                };
                links.push(RawLink {
                    kind: builder.kind,
                    target: builder.target,
                    anchor: builder.anchor,
                    display,
                    range: builder.range,
                });
            }
            Event::Start(Tag::Image { .. }) => {
                in_image += 1;
            }
            Event::End(TagEnd::Image) => {
                in_image = in_image.saturating_sub(1);
            }
            Event::Start(Tag::CodeBlock(_)) => {
                in_code_block += 1;
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = in_code_block.saturating_sub(1);
            }
            Event::Text(text) => {
                append(&mut heading, &mut link, &text);
                if in_link == 0 && in_image == 0 && in_code_block == 0 {
                    let source = body.get(range.clone()).unwrap_or(text.as_ref());
                    push_bare_urls(source, range.start + offset, &mut links);
                }
            }
            Event::Code(code) => {
                append(&mut heading, &mut link, &code);
            }
            Event::SoftBreak | Event::HardBreak => {
                append(&mut heading, &mut link, " ");
            }
            _ => {}
        }
    }

    let title = headings
        .iter()
        .find(|heading| heading.level == 1 && !heading.text.is_empty())
        .map(|heading| heading.text.clone())
        .unwrap_or_else(|| filename_stem.to_owned());

    Extracted {
        title,
        headings,
        links,
    }
}

struct HeadingBuilder {
    text: String,
    level: u8,
    range: Range<usize>,
}

struct LinkBuilder {
    kind: LinkKind,
    target: String,
    anchor: Option<String>,
    display: String,
    range: Range<usize>,
}

fn append(heading: &mut Option<HeadingBuilder>, link: &mut Option<LinkBuilder>, text: &str) {
    if let Some(heading) = heading {
        heading.text.push_str(text);
    }
    if let Some(link) = link {
        link.display.push_str(text);
    }
}

fn shift(range: Range<usize>, offset: usize) -> Range<usize> {
    (range.start + offset)..(range.end + offset)
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn fallback_display(link: &LinkBuilder) -> String {
    match link.kind {
        LinkKind::Autolink | LinkKind::BareUrl => link.target.clone(),
        LinkKind::WikiLink if link.target.is_empty() => link.anchor.clone().unwrap_or_default(),
        _ => link.target.clone(),
    }
}

/// Decide whether a parsed link is a Tier 0 link and split its target from
/// its heading anchor. Deferred syntax returns `None`.
fn classify_link(
    link_type: &LinkType,
    dest: &str,
    range: &Range<usize>,
    body: &str,
) -> Option<(LinkKind, String, Option<String>)> {
    match link_type {
        LinkType::Inline => classify_internal(dest),
        LinkType::Autolink => {
            let dest = dest.trim();
            if !is_web_target(dest) {
                return None;
            }
            let kind = if body
                .get(range.clone())
                .is_some_and(|source| source.trim_start().starts_with('<'))
            {
                LinkKind::Autolink
            } else {
                LinkKind::BareUrl
            };
            Some((kind, dest.to_owned(), None))
        }
        // Only emitted when `Options::ENABLE_WIKILINKS` is on.
        LinkType::WikiLink { .. } => {
            let dest = dest.trim();
            if is_web_target(dest) {
                return Some((LinkKind::WikiLink, dest.to_owned(), None));
            }
            let (mut target, anchor) = split_anchor(dest);
            // In a GFM table the cell scanner unescapes an alias pipe, while
            // the wikilink scanner only looks for `|`; the destination can
            // therefore end up with the escape backslash still attached.
            if target.ends_with('\\')
                && body
                    .get(range.clone())
                    .is_some_and(|source| source.contains("\\|"))
            {
                while target.ends_with('\\') {
                    target.pop();
                }
            }
            if target.is_empty() {
                return anchor.map(|anchor| (LinkKind::WikiLink, String::new(), Some(anchor)));
            }
            if has_non_web_scheme(&target) || has_non_markdown_extension(&target) {
                return None;
            }
            Some((LinkKind::WikiLink, target, anchor))
        }
        // Reference links, email autolinks, and everything else are deferred.
        _ => None,
    }
}

fn classify_internal(dest: &str) -> Option<(LinkKind, String, Option<String>)> {
    let dest = dest.trim();
    if dest.is_empty() {
        return None;
    }
    if is_web_target(dest) {
        return Some((LinkKind::Inline, dest.to_owned(), None));
    }
    if has_non_web_scheme(dest) {
        return None;
    }

    let (target, anchor) = split_anchor(dest);
    if target.is_empty() {
        return anchor.map(|anchor| (LinkKind::SameNoteAnchor, String::new(), Some(anchor)));
    }
    if has_non_markdown_extension(&target) {
        return None;
    }
    Some((LinkKind::Inline, target, anchor))
}

fn split_anchor(dest: &str) -> (String, Option<String>) {
    match dest.find('#') {
        Some(index) => {
            let anchor = &dest[index + 1..];
            (
                dest[..index].to_owned(),
                (!anchor.is_empty()).then(|| anchor.to_owned()),
            )
        }
        None => (dest.to_owned(), None),
    }
}

/// Find bare `http(s)://` URLs in text that the markdown parser left as text.
///
/// pulldown-cmark 0.13 has no GFM extended-autolink pass, so Tier 0 adds the
/// missing bare URLs here. The returned ranges are byte ranges in `text`.
fn bare_url_ranges(text: &str) -> Vec<Range<usize>> {
    let lower = text.to_ascii_lowercase();
    let mut candidates: Vec<usize> = lower
        .match_indices("http://")
        .chain(lower.match_indices("https://"))
        .map(|(index, _)| index)
        .collect();
    candidates.sort_unstable();
    candidates.dedup();

    let mut ranges = Vec::new();
    let mut consumed = 0;
    for start in candidates {
        if start < consumed {
            continue;
        }
        let boundary = text[..start]
            .chars()
            .next_back()
            .is_none_or(|character| !character.is_alphanumeric() && character != '_');
        if !boundary {
            continue;
        }

        let rest = &text[start..];
        let mut end = rest
            .char_indices()
            .find(|(_, character)| {
                character.is_whitespace() || matches!(character, '<' | '>' | '"' | '`')
            })
            .map(|(index, _)| index)
            .unwrap_or(rest.len());

        while let Some(last) = rest[..end].chars().next_back() {
            let unmatched_close = last == ')' && {
                let candidate = &rest[..end];
                candidate.matches(')').count() > candidate.matches('(').count()
            };
            if matches!(last, '.' | ',' | ':' | ';' | '!' | '?' | '*' | '_' | '~')
                || unmatched_close
            {
                end -= last.len_utf8();
            } else {
                break;
            }
        }

        let url = &rest[..end];
        let has_host = url
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.is_empty());
        if has_host {
            ranges.push(start..start + end);
            consumed = start + end;
        }
    }
    ranges
}

fn push_bare_urls(text: &str, offset: usize, links: &mut Vec<RawLink>) {
    for range in bare_url_ranges(text) {
        let target = text[range.clone()].to_owned();
        links.push(RawLink {
            kind: LinkKind::BareUrl,
            target: target.clone(),
            anchor: None,
            display: target,
            range: (range.start + offset)..(range.end + offset),
        });
    }
}

fn scheme_of(target: &str) -> Option<&str> {
    let colon = target.find(':')?;
    let scheme = &target[..colon];
    let mut characters = scheme.chars();
    if !characters.next()?.is_ascii_alphabetic() {
        return None;
    }
    if !characters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    Some(scheme)
}

fn is_web_target(target: &str) -> bool {
    scheme_of(target).is_some_and(|scheme| {
        scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
    }) || target
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("www."))
}

fn has_non_web_scheme(target: &str) -> bool {
    scheme_of(target).is_some_and(|scheme| {
        !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https")
    })
}

/// Notes are markdown files, so a target with another file extension is a
/// local-file link and stays out of Tier 0.
fn has_non_markdown_extension(target: &str) -> bool {
    let file = target.rsplit(['/', '\\']).next().unwrap_or(target);
    let Some(dot) = file.rfind('.') else {
        return false;
    };
    if dot == 0 {
        return false;
    }
    let extension = &file[dot + 1..];
    if extension.is_empty() {
        return false;
    }
    !extension.eq_ignore_ascii_case("md")
}

/// Turn heading text into a GitHub-style slug.
///
/// The result is NFC-normalised and lowercased, keeps only alphanumeric
/// characters, `-`, and `_`, turns spaces into `-`, and collapses repeated
/// hyphens. An empty result is returned as an empty string; the caller supplies
/// the `heading-N` fallback.
pub fn slugify(text: &str) -> String {
    let normalized: String = text.nfc().collect::<String>().to_lowercase();
    let mut slug = String::new();
    for character in normalized.chars() {
        if character.is_alphanumeric() || character == '_' || character == '-' {
            slug.push(character);
        } else if character.is_whitespace() {
            slug.push('-');
        }
    }

    let mut collapsed = String::with_capacity(slug.len());
    for character in slug.chars() {
        if character == '-' && collapsed.ends_with('-') {
            continue;
        }
        collapsed.push(character);
    }
    collapsed
}

fn unique_slug(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_owned()) {
        return base.to_owned();
    }
    let mut suffix = 1;
    loop {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(extracted: &Extracted) -> Vec<(&str, Option<&str>)> {
        extracted
            .links
            .iter()
            .map(|link| (link.target.as_str(), link.anchor.as_deref()))
            .collect()
    }

    #[test]
    fn extracts_inline_links_in_document_order() {
        let source = "First [one](a.md) then [two](folder/b.md#Part).\n";
        let extracted = extract(source, "note", true);

        assert_eq!(
            targets(&extracted),
            vec![("a.md", None), ("folder/b.md", Some("Part"))]
        );
        assert_eq!(extracted.links[0].kind, LinkKind::Inline);
        assert_eq!(extracted.links[0].display, "one");
        assert_eq!(extracted.links[1].display, "two");
        assert_eq!(&source[extracted.links[0].range.clone()], "[one](a.md)");
        assert_eq!(
            &source[extracted.links[1].range.clone()],
            "[two](folder/b.md#Part)"
        );
    }

    #[test]
    fn extracts_same_note_anchors_and_web_links() {
        let source = "[jump](#part) [site](https://example.com/a#b) <https://example.org> https://example.net\n";
        let extracted = extract(source, "note", true);

        assert_eq!(
            targets(&extracted),
            vec![
                ("", Some("part")),
                ("https://example.com/a#b", None),
                ("https://example.org", None),
                ("https://example.net", None),
            ]
        );
        assert_eq!(extracted.links[0].kind, LinkKind::SameNoteAnchor);
        assert_eq!(extracted.links[1].kind, LinkKind::Inline);
        assert_eq!(extracted.links[2].kind, LinkKind::Autolink);
        assert_eq!(extracted.links[3].kind, LinkKind::BareUrl);
    }

    #[test]
    fn skips_code_blocks_code_spans_and_images() {
        let source = "\
Inline `[code](a.md)` and [real](real.md).

```md
[fenced](fenced.md)
```

    [indented](indented.md)

![alt](image.png)
";
        let extracted = extract(source, "note", true);

        assert_eq!(targets(&extracted), vec![("real.md", None)]);
        assert_eq!(extracted.links[0].display, "real");
    }

    #[test]
    fn skips_deferred_links_and_non_note_files() {
        let source = "\
[ref][label] [closed][] [shortcut]

[mail](mailto:a@b.com) [local](data.csv) [custom](denote:20261110T1432)
<img src=\"x.png\"> <mailto:a@b.com>

[label]: a.md
[closed]: b.md
[shortcut]: c.md
";
        let extracted = extract(source, "note", true);

        assert!(extracted.links.is_empty());
    }

    #[test]
    fn extracts_wikilinks_with_aliases_and_anchors_when_enabled() {
        let source = "[[Note]] [[Note|Alias]] [[Note#Heading]] [[#Heading]] [[folder/Note]]\n";
        let extracted = extract(source, "note", true);

        assert_eq!(
            targets(&extracted),
            vec![
                ("Note", None),
                ("Note", None),
                ("Note", Some("Heading")),
                ("", Some("Heading")),
                ("folder/Note", None),
            ]
        );
        assert!(
            extracted
                .links
                .iter()
                .all(|link| link.kind == LinkKind::WikiLink)
        );
        assert_eq!(extracted.links[1].display, "Alias");
        assert_eq!(extracted.links[2].display, "Note#Heading");
        assert_eq!(extracted.links[3].display, "#Heading");
    }

    #[test]
    fn wikilinks_stay_plain_text_when_disabled() {
        let source = "[[Note]] and [real](real.md)\n";
        let extracted = extract(source, "note", false);

        assert_eq!(targets(&extracted), vec![("real.md", None)]);
    }

    #[test]
    fn escaped_pipe_in_a_table_still_works_as_an_alias() {
        let source = "| Cell |\n| --- |\n| [[folder/Note\\|display]] |\n";
        let extracted = extract(source, "note", true);

        assert_eq!(extracted.links.len(), 1, "links: {:?}", extracted.links);
        assert_eq!(extracted.links[0].target, "folder/Note");
        assert_eq!(extracted.links[0].display, "display");
    }

    #[test]
    fn bare_urls_trim_sentence_punctuation_but_keep_query_fragments() {
        let source = "See https://example.com/a?x=1#part, and (https://example.org/path).\n";
        let extracted = extract(source, "note", true);

        assert_eq!(
            targets(&extracted),
            vec![
                ("https://example.com/a?x=1#part", None),
                ("https://example.org/path", None)
            ]
        );
        assert_eq!(extracted.links[0].kind, LinkKind::BareUrl);
        assert_eq!(
            &source[extracted.links[0].range.clone()],
            "https://example.com/a?x=1#part"
        );
    }

    #[test]
    fn bare_urls_are_not_scanned_inside_code_or_links() {
        let source = "`https://code.example` [https://link.example](a.md)\n\n```\nhttps://fence.example\n```\n";
        let extracted = extract(source, "note", true);

        assert_eq!(targets(&extracted), vec![("a.md", None)]);
    }

    #[test]
    fn slugs_headings_and_suffixes_duplicates() {
        let source = "# Hello, World!\n## Hello, World!\n### Hello   World\n# Café\n";
        let extracted = extract(source, "note", true);

        let slugs: Vec<_> = extracted
            .headings
            .iter()
            .map(|heading| heading.slug.as_str())
            .collect();
        assert_eq!(
            slugs,
            vec!["hello-world", "hello-world-1", "hello-world-2", "café"]
        );
        assert_eq!(extracted.headings[0].level, 1);
        assert_eq!(extracted.headings[1].level, 2);
    }

    #[test]
    fn headings_with_no_slug_fall_back_to_heading_number() {
        let source = "# !!!\n## ???\n";
        let extracted = extract(source, "note", true);

        let slugs: Vec<_> = extracted
            .headings
            .iter()
            .map(|heading| heading.slug.as_str())
            .collect();
        assert_eq!(slugs, vec!["heading-1", "heading-2"]);
    }

    #[test]
    fn title_uses_the_first_h1_else_the_filename_stem() {
        let extracted = extract("## Only H2\n# First H1\n# Second H1\n", "stem", true);
        assert_eq!(extracted.title, "First H1");

        let extracted = extract("## No H1\n", "stem", true);
        assert_eq!(extracted.title, "stem");
    }

    #[test]
    fn frontmatter_does_not_contribute_headings_or_links() {
        let source = "---\nparent: \"[[Index]]\"\n---\n# Body\n[real](real.md)\n";
        let extracted = extract(source, "note", true);

        assert_eq!(extracted.title, "Body");
        assert_eq!(extracted.headings.len(), 1);
        assert_eq!(targets(&extracted), vec![("real.md", None)]);
        assert!(extracted.links[0].range.start > 30);
    }

    #[test]
    fn heading_ranges_point_at_the_original_heading() {
        let source = "intro\n\n## Details\n";
        let extracted = extract(source, "note", true);
        let heading = &extracted.headings[0];

        assert_eq!(heading.text, "Details");
        assert!(source[heading.range.clone()].contains("## Details"));
    }
}
