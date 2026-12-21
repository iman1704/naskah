//! In-memory link support: extraction, the synchronous vault index, and
//! resolution for Tier 0 links.
//!
//! Extraction is a pure function of note text plus the wikilink setting.
//! [`NoteIndex::scan`] walks the vault once and stores each note's headings,
//! links (in document order), and title. [`NoteIndex::resolve`] answers what a
//! link points at, and [`NoteIndex::follow`] turns it into a reader action.
//!
//! Only Tier 0 syntax is extracted: inline links, same-note anchors,
//! wikilinks, autolinks, and GFM bare URLs. Reference links, embeds, other
//! schemes, and non-markdown file links are left to the reader's normal
//! markdown handling. The index is disposable: it is rebuilt from disk with
//! [`NoteIndex::scan`].

mod extract;
mod index;
mod render;
mod resolve;

pub use extract::{Extracted, Heading, LinkKind, RawLink, extract, slugify};
pub use index::{Diagnostic, IndexedNote, NoteIndex};
pub use render::{
    EXTERNAL_MARKER, EXTERNAL_MARKER_ASCII, LinkMarker, RenderLink, SAME_NOTE_MARKER,
    SAME_NOTE_MARKER_ASCII, escape_markdown_text, render_links, rewrite_links, rewrite_links_plain,
};
pub use resolve::{FollowAction, LinkCreateError, Resolution, ResolveState, anchor_slug};
