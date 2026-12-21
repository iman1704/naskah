//! Link resolution and the query surface the reader uses.
//!
//! Resolution is synchronous and derived on demand: candidates are the indexed
//! notes' normalised paths, stems, and titles. There are no tie-breakers in
//! Tier 0, so any stage with more than one match is ambiguous.

use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;
use unicode_normalization::UnicodeNormalization;

use super::extract::{LinkKind, RawLink, slugify};
use super::index::NoteIndex;

/// What an internal link points at after lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveState {
    /// Exactly one note matched. Paths are vault-relative.
    Resolved(PathBuf),
    /// No note matched.
    Unresolved,
    /// More than one note matched; the candidates are sorted and unique.
    Ambiguous(Vec<PathBuf>),
    /// A note matched, but its headings do not contain the requested anchor.
    AnchorMissing(PathBuf),
    /// An `http`/`https` link; never checked for existence.
    External,
}

/// A resolved link together with the text shown in the pending-number preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// Resolution state used by the reader.
    pub state: ResolveState,
    /// Decoded target text without a state suffix, such as `Note title ›
    /// Heading`, `folder/Note`, or the external URL.
    pub target: String,
}

/// The action a followed link asks the app to take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowAction {
    /// Open another note in the reader. `anchor` is the target heading slug.
    Open {
        note: PathBuf,
        anchor: Option<String>,
    },
    /// Scroll the open note to the same-note heading with this slug.
    Scroll { slug: String },
    /// Open an external URL with the configured opener.
    External { url: String },
    /// Ask the user whether to create the unresolved note.
    Create,
    /// Let the user pick one of the ambiguous candidates.
    Choose { candidates: Vec<PathBuf> },
    /// Open the note at the top and report the missing heading.
    MissingHeading { note: PathBuf, anchor: String },
}

/// Errors from deriving or creating a note for an unresolved link.
#[derive(Debug, Error)]
pub enum LinkCreateError {
    /// The note or link ordinal is not in the index.
    #[error("no link {0}")]
    Missing(usize),
    /// The link resolves; creation is only for unresolved targets.
    #[error("link {0} is not unresolved")]
    NotUnresolved(usize),
    /// The target does not name a note file.
    #[error("link target has no filename")]
    NoFilename,
    /// The target would leave the vault root.
    #[error("link target leaves the vault")]
    OutsideVault,
    /// Name validation or the filesystem call failed.
    #[error(transparent)]
    Files(#[from] crate::files::Error),
}

impl NoteIndex {
    /// Resolve the link at `ordinal` in `note`'s document-order links.
    ///
    /// Returns `None` when the note is not indexed or the ordinal is out of
    /// range.
    pub fn resolve(&self, note: &Path, ordinal: usize) -> Option<Resolution> {
        let key = self.key_for(note)?;
        let indexed = self.notes.get(&key)?;
        let link = indexed.links.get(ordinal)?;
        let state = self.resolve_state(&key, link);
        let target = self.preview_target(&key, link, &state);
        Some(Resolution { state, target })
    }

    /// Turn the link at `ordinal` into the action the reader should perform.
    pub fn follow(&self, note: &Path, ordinal: usize) -> Option<FollowAction> {
        let key = self.key_for(note)?;
        let indexed = self.notes.get(&key)?;
        let link = indexed.links.get(ordinal)?;
        let state = self.resolve_state(&key, link);
        let anchor = link.anchor.as_deref().filter(|anchor| !anchor.is_empty());

        Some(match state {
            ResolveState::Resolved(target) => {
                if is_same_note_anchor(link, &key, &target) {
                    FollowAction::Scroll {
                        slug: anchor.map(anchor_slug).unwrap_or_default(),
                    }
                } else {
                    FollowAction::Open {
                        note: target,
                        anchor: anchor.map(anchor_slug),
                    }
                }
            }
            ResolveState::Unresolved => FollowAction::Create,
            ResolveState::Ambiguous(candidates) => FollowAction::Choose { candidates },
            ResolveState::AnchorMissing(note) => FollowAction::MissingHeading {
                note,
                anchor: percent_decode(link.anchor.as_deref().unwrap_or_default()),
            },
            ResolveState::External => FollowAction::External {
                url: link.target.clone(),
            },
        })
    }

    /// Derive the vault-relative markdown path for an unresolved link.
    ///
    /// Standard links and path-qualified wikilinks are created relative to the
    /// source note's directory; a bare `[[Note]]` is created at the vault
    /// root. The author's case is preserved and `.md` is appended. The path is
    /// validated like a new note from the browser, but no file is created.
    pub fn create_path(&self, note: &Path, ordinal: usize) -> Result<PathBuf, LinkCreateError> {
        let key = self
            .key_for(note)
            .ok_or(LinkCreateError::Missing(ordinal))?;
        let indexed = self
            .notes
            .get(&key)
            .ok_or(LinkCreateError::Missing(ordinal))?;
        let link = indexed
            .links
            .get(ordinal)
            .ok_or(LinkCreateError::Missing(ordinal))?;
        if !matches!(self.resolve_state(&key, link), ResolveState::Unresolved) {
            return Err(LinkCreateError::NotUnresolved(ordinal));
        }

        let target = normalize_target_for_creation(link.target.trim());
        if target.is_empty() {
            return Err(LinkCreateError::NoFilename);
        }
        let bare_wikilink = link.kind == LinkKind::WikiLink && !link.target.contains(['/', '\\']);
        let relative = if bare_wikilink || is_root_absolute(&link.target) {
            normalize_path(&target)
        } else {
            let directory = key
                .parent()
                .map(|path| path.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if directory.is_empty() {
                target
            } else {
                normalize_path(&format!("{directory}/{target}"))
            }
        };
        if escapes_vault(&relative) {
            return Err(LinkCreateError::OutsideVault);
        }
        if relative.is_empty() {
            return Err(LinkCreateError::NoFilename);
        }

        let parts: Vec<&str> = relative.split('/').collect();
        let Some((file_name, directories)) = parts.split_last() else {
            return Err(LinkCreateError::NoFilename);
        };
        for directory in directories {
            crate::files::validate_name(directory)?;
        }
        let file_name = format!("{file_name}.md");
        crate::files::validate_name(&file_name)?;

        let mut path = PathBuf::new();
        for directory in directories {
            path.push(directory);
        }
        path.push(file_name);
        Ok(path)
    }

    /// Create an empty markdown note for an unresolved link and return its
    /// absolute path. Missing parent folders are created; name collisions get
    /// the same numeric suffixes as browser note creation.
    pub fn create_from_unresolved(
        &self,
        note: &Path,
        ordinal: usize,
    ) -> Result<PathBuf, LinkCreateError> {
        let relative = self.create_path(note, ordinal)?;
        let absolute = self.root.join(&relative);
        let parent = absolute.parent().unwrap_or(&self.root);
        fs::create_dir_all(parent).map_err(|source| crate::files::Error::Io {
            context: "create note folders",
            source,
        })?;
        let name = absolute
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(LinkCreateError::NoFilename)?;
        Ok(crate::files::create_note(parent, name)?)
    }

    fn resolve_state(&self, source: &Path, link: &RawLink) -> ResolveState {
        if matches!(link.kind, LinkKind::Autolink | LinkKind::BareUrl)
            || is_web_target(&link.target)
        {
            return ResolveState::External;
        }

        let anchor = link.anchor.as_deref().filter(|anchor| !anchor.is_empty());
        let target = link.target.trim();

        if target.is_empty() {
            if anchor.is_none() {
                return ResolveState::Unresolved;
            }
            return self.with_anchor(source.to_path_buf(), anchor);
        }

        let absolute = is_root_absolute(target);
        let normalized = normalize_target(target);
        if normalized.is_empty() {
            return ResolveState::Unresolved;
        }

        if !absolute {
            let source_key = vault_key(source);
            let directory = match source_key.rsplit_once('/') {
                Some((directory, _)) => directory,
                None => "",
            };
            let candidate = if directory.is_empty() {
                normalized.clone()
            } else {
                normalize_path(&format!("{directory}/{normalized}"))
            };
            if !escapes_vault(&candidate)
                && let Some(state) = self.decide(self.matches_path(&candidate), anchor)
            {
                return state;
            }
        }

        if !escapes_vault(&normalized) {
            if let Some(state) = self.decide(self.matches_path(&normalized), anchor) {
                return state;
            }

            let has_directory = normalized.contains('/');
            let matches = if has_directory {
                let suffix = format!("/{normalized}");
                self.notes
                    .keys()
                    .filter(|path| {
                        let key = vault_key(path);
                        key == normalized || key.ends_with(&suffix)
                    })
                    .cloned()
                    .collect()
            } else {
                self.notes
                    .keys()
                    .filter(|path| stem_key(path) == normalized)
                    .cloned()
                    .collect()
            };
            if let Some(state) = self.decide(matches, anchor) {
                return state;
            }

            if !has_directory {
                let matches: Vec<PathBuf> = self
                    .notes
                    .iter()
                    .filter(|(_, note)| normalize_key(&note.title) == normalized)
                    .map(|(path, _)| path.clone())
                    .collect();
                if let Some(state) = self.decide(matches, anchor) {
                    return state;
                }
            }
        }

        ResolveState::Unresolved
    }

    fn matches_path(&self, candidate: &str) -> Vec<PathBuf> {
        self.notes
            .keys()
            .filter(|path| vault_key(path) == candidate)
            .cloned()
            .collect()
    }

    fn decide(&self, mut matches: Vec<PathBuf>, anchor: Option<&str>) -> Option<ResolveState> {
        match matches.len() {
            0 => None,
            1 => Some(self.with_anchor(matches.remove(0), anchor)),
            _ => {
                matches.sort();
                matches.dedup();
                if matches.len() == 1 {
                    Some(self.with_anchor(matches.remove(0), anchor))
                } else {
                    Some(ResolveState::Ambiguous(matches))
                }
            }
        }
    }

    fn with_anchor(&self, note: PathBuf, anchor: Option<&str>) -> ResolveState {
        let Some(anchor) = anchor.filter(|anchor| !anchor.is_empty()) else {
            return ResolveState::Resolved(note);
        };
        let wanted = anchor_slug(anchor);
        let found = self.notes.get(&note).is_some_and(|indexed| {
            indexed
                .headings
                .iter()
                .any(|heading| heading.slug == wanted)
        });
        if found {
            ResolveState::Resolved(note)
        } else {
            ResolveState::AnchorMissing(note)
        }
    }

    fn preview_target(&self, _source: &Path, link: &RawLink, state: &ResolveState) -> String {
        let anchor = link.anchor.as_deref().filter(|anchor| !anchor.is_empty());
        match state {
            ResolveState::External => link.target.trim().to_owned(),
            ResolveState::Resolved(path) => match anchor {
                Some(anchor) => format!("{} › {}", self.title_of(path), display_text(anchor)),
                None => display_text(&link.target),
            },
            ResolveState::AnchorMissing(path) => {
                let anchor = anchor.unwrap_or_default();
                format!("{} › {}", self.title_of(path), display_text(anchor))
            }
            ResolveState::Unresolved | ResolveState::Ambiguous(_) => {
                let target = display_text(&link.target);
                match anchor {
                    Some(anchor) if target.is_empty() => display_text(anchor),
                    Some(anchor) => format!("{target} › {}", display_text(anchor)),
                    None => target,
                }
            }
        }
    }

    fn title_of(&self, path: &Path) -> String {
        self.notes
            .get(path)
            .map(|note| note.title.clone())
            .unwrap_or_default()
    }
}

fn is_same_note_anchor(link: &RawLink, source: &Path, target: &Path) -> bool {
    target == source
        && (link.kind == LinkKind::SameNoteAnchor
            || (link.kind == LinkKind::WikiLink && link.target.trim().is_empty()))
}

pub(super) fn is_web_target(target: &str) -> bool {
    let target = target.trim();
    let Some(colon) = target.find(':') else {
        return target
            .get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("www."));
    };
    let scheme = &target[..colon];
    !scheme.contains(['/', '\\'])
        && (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
}

fn is_root_absolute(raw: &str) -> bool {
    let mut target = raw.trim();
    if let Some(inner) = target.strip_prefix('<').and_then(|s| s.strip_suffix('>')) {
        target = inner;
    }
    percent_decode(target).starts_with('/')
}

/// Normalise an internal target for lookup.
fn normalize_target(raw: &str) -> String {
    let mut target = raw.trim().to_owned();
    if let Some(inner) = target
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
    {
        target = inner.to_owned();
    }
    let decoded = percent_decode(&target);
    let folded: String = decoded.nfc().collect::<String>().to_lowercase();
    let slashed = folded.replace('\\', "/");
    let without_extension = strip_markdown_extension(&slashed);
    normalize_path(without_extension)
}

fn normalize_target_for_creation(raw: &str) -> String {
    let mut target = raw.trim().to_owned();
    if let Some(inner) = target
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
    {
        target = inner.to_owned();
    }
    let decoded = percent_decode(&target);
    let normalised: String = decoded.nfc().collect();
    let slashed = normalised.replace('\\', "/");
    let without_extension = strip_markdown_extension(&slashed);
    normalize_path(without_extension)
}

fn normalize_key(text: &str) -> String {
    text.nfc().collect::<String>().to_lowercase()
}

fn vault_key(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    normalize_key(strip_markdown_extension(&text))
}

fn stem_key(path: &Path) -> String {
    let Some(name) = path.file_name() else {
        return String::new();
    };
    let name = name.to_string_lossy();
    normalize_key(strip_markdown_extension(&name))
}

fn strip_markdown_extension(text: &str) -> &str {
    if let Some(start) = text.len().checked_sub(3)
        && text
            .get(start..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(".md"))
    {
        return &text[..start];
    }
    text
}

fn normalize_path(text: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if matches!(parts.last(), Some(last) if *last != "..") {
                    parts.pop();
                } else {
                    parts.push("..");
                }
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

fn escapes_vault(path: &str) -> bool {
    path == ".." || path.starts_with("../") || path.starts_with('/')
}

pub fn anchor_slug(anchor: &str) -> String {
    slugify(&percent_decode(anchor))
}

pub(super) fn display_text(raw: &str) -> String {
    let mut text = raw.trim();
    if let Some(inner) = text.strip_prefix('<').and_then(|s| s.strip_suffix('>')) {
        text = inner;
    }
    percent_decode(text)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[index + 1]), hex(bytes[index + 2]))
        {
            decoded.push((high << 4) | low);
            index += 3;
            continue;
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_encoding_case_separators_and_dot_segments() {
        assert_eq!(normalize_target("My%20Note.MD"), "my note");
        assert_eq!(normalize_target("<my note.md>"), "my note");
        assert_eq!(normalize_target("folder\\Note.md"), "folder/note");
        assert_eq!(normalize_target("a/./b/../c"), "a/c");
        assert_eq!(normalize_target("a/../../c"), "../c");
        assert_eq!(normalize_target("Café.md"), "café");
        assert_eq!(normalize_target("Cafe\u{301}.md"), "café");
    }

    #[test]
    fn percent_decoding_keeps_invalid_sequences() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("%E2%82%AC"), "€");
        assert_eq!(percent_decode("bad%2"), "bad%2");
        assert_eq!(percent_decode("bad%zz"), "bad%zz");
    }

    #[test]
    fn anchors_use_the_heading_slug_rule() {
        assert_eq!(anchor_slug("Hello, World!"), "hello-world");
        assert_eq!(anchor_slug("My%20Heading"), "my-heading");
        assert_eq!(anchor_slug("Title-1"), "title-1");
    }

    #[test]
    fn web_targets_are_classified_case_insensitively() {
        assert!(is_web_target("HTTPS://example.com"));
        assert!(is_web_target("http://example.com"));
        assert!(is_web_target("www.example.com"));
        assert!(!is_web_target("mailto:a@b.com"));
        assert!(!is_web_target("note.md"));
    }
}
