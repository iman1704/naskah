//! Reader link state: numbered entry, follow actions, history, chooser, and
//! create-from-unresolved confirmations.

use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent};

use super::{App, Effect};
use crate::links::{self, FollowAction, NoteIndex, ResolveState};

/// One saved spot on the reader navigation stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderPosition {
    pub path: PathBuf,
    pub scroll: usize,
}

/// An open ambiguous-link chooser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkChooser {
    pub ordinal: usize,
    pub candidates: Vec<PathBuf>,
}

/// An unresolved link waiting for `create note? (y/N)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingLinkCreate {
    pub ordinal: usize,
    /// Resolution preview text shown beside the question.
    pub target: String,
}

/// Read-only reader link state handed to the UI for one frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReaderLinkView {
    /// A full help-row override (pending number, confirmation, notice).
    pub help: Option<String>,
    /// Present while the ambiguous-link chooser is open.
    pub chooser: Option<LinkChooserView>,
}

/// Text for the ambiguous-link popup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkChooserView {
    pub title: String,
    pub choices: Vec<String>,
}

impl App {
    /// Change the wikilink setting; the index is rescanned in the
    /// background (see `Effect::BuildIndex`) and link actions wait for it.
    pub fn set_wikilinks(&mut self, wikilinks: bool) {
        if self.wikilinks == wikilinks {
            self.request_index();
            return;
        }
        self.wikilinks = wikilinks;
        self.index_ready = false;
        self.index_pending = false;
        self.request_index();
    }

    /// Rescan the vault root into the in-memory link index.
    pub fn rebuild_index(&mut self) {
        self.index = NoteIndex::scan(&self.root, self.wikilinks);
        self.index_ready = true;
        self.index_pending = false;
    }

    /// Extract `path` into the index on demand so link actions against it
    /// are trustworthy. No-ops when the index is ready or the note is
    /// already indexed.
    pub(super) fn ensure_indexed(&mut self, path: &Path) {
        if self.index_ready {
            return;
        }
        if let Ok(relative) = path.strip_prefix(&self.root)
            && self.index.note(relative).is_some()
        {
            return;
        }
        self.index.reindex_file(path);
    }

    /// Build the reader link help text and chooser overlay for this frame.
    pub fn reader_link_view(&self) -> ReaderLinkView {
        ReaderLinkView {
            help: self.reader_link_help(),
            chooser: self.link_chooser.as_ref().map(|chooser| {
                let title = format!(
                    "Choose link {} ({} matches)",
                    chooser.ordinal + 1,
                    chooser.candidates.len()
                );
                let choices = chooser
                    .candidates
                    .iter()
                    .enumerate()
                    .map(|(index, candidate)| {
                        let title = self
                            .index
                            .note(candidate)
                            .map(|note| note.title.as_str())
                            .unwrap_or("");
                        if title.is_empty() {
                            format!("{}. {}", index + 1, candidate.display())
                        } else {
                            format!("{}. {}  ·  {title}", index + 1, candidate.display())
                        }
                    })
                    .collect();
                LinkChooserView { title, choices }
            }),
        }
    }

    fn reader_link_help(&self) -> Option<String> {
        if let Some(digits) = self.link_entry.as_deref() {
            return Some(self.pending_number_help(digits));
        }
        if let Some(pending) = &self.link_create {
            return Some(format!("create note? (y/N)  {}", pending.target));
        }
        if let Some(chooser) = &self.link_chooser {
            return Some(format!(
                "choose a link number · 1-{} select · Esc cancel",
                chooser.candidates.len()
            ));
        }
        self.link_notice.clone()
    }

    fn pending_number_help(&self, digits: &str) -> String {
        let Some(reader) = self.reader.as_ref() else {
            return String::new();
        };
        let Ok(number) = digits.parse::<usize>() else {
            return format!("{digits} → no link · Enter follow · Esc cancel");
        };
        if number == 0 {
            return format!("{number} → no link · Enter follow · Esc cancel");
        }
        if !self.index_ready {
            return format!("{number} → indexing… · Enter follow · Esc cancel");
        }
        let Some(resolution) = self.index.resolve(reader.path(), number - 1) else {
            return format!("{number} → no link · Enter follow · Esc cancel");
        };
        let suffix = match &resolution.state {
            ResolveState::Resolved(_) | ResolveState::External => "",
            ResolveState::Unresolved => " · unresolved",
            ResolveState::Ambiguous(_) => " · ambiguous",
            ResolveState::AnchorMissing(_) => " · heading not found",
        };
        format!(
            "{number} → {}{} · Enter follow · Esc cancel",
            resolution.target, suffix
        )
    }

    pub(super) fn reset_reader_link_state(&mut self) {
        self.link_entry = None;
        self.link_chooser = None;
        self.link_create = None;
        self.link_notice = None;
        // A note change (open, link follow, reader history, create-from-
        // unresolved) also discards any search prompt or confirmed search;
        // the fresh `Reader` starts clean, and a failed open leaves no
        // stale prompt cursor. Same-note reloads and editor round-trips
        // never call this, so their search survives (see `open_reader`).
        self.reader_search_cursor = 0;
        if let Some(reader) = self.reader.as_mut() {
            reader.clear_search();
        }
    }

    /// Type another digit into the pending link number.
    pub(super) fn push_link_digit(&mut self, digit: char) {
        match &mut self.link_entry {
            Some(entry) => entry.push(digit),
            None => self.link_entry = Some(digit.to_string()),
        }
    }

    /// Remove the last digit; returns whether a number is still pending.
    pub(super) fn pop_link_digit(&mut self) -> bool {
        let Some(entry) = self.link_entry.as_mut() else {
            return false;
        };
        entry.pop();
        if entry.is_empty() {
            self.link_entry = None;
            false
        } else {
            true
        }
    }

    /// Follow the pending number, or report `no link N`.
    pub(super) fn follow_pending_link(&mut self) -> Vec<Effect> {
        let Some(digits) = self.link_entry.take() else {
            return Vec::new();
        };
        let number = digits.parse::<usize>().unwrap_or(usize::MAX);
        let Some(reader) = self.reader.as_ref() else {
            return Vec::new();
        };
        if number == 0 || number == usize::MAX {
            self.link_notice = Some(format!("no link {number}"));
            return Vec::new();
        }
        let ordinal = number - 1;
        if !self.index_ready {
            self.link_notice = Some("index still loading".to_string());
            return Vec::new();
        }
        let Some(action) = self.index.follow(reader.path(), ordinal) else {
            self.link_notice = Some(format!("no link {number}"));
            return Vec::new();
        };
        self.apply_follow_action(ordinal, action)
    }

    fn apply_follow_action(&mut self, ordinal: usize, action: FollowAction) -> Vec<Effect> {
        match action {
            FollowAction::Open { note, anchor } => {
                let path = self.root.join(note);
                self.open_link_target(&path, anchor.as_deref(), None);
                Vec::new()
            }
            FollowAction::Scroll { slug } => {
                self.scroll_to_current_anchor(&slug);
                Vec::new()
            }
            FollowAction::External { url } => vec![Effect::OpenExternal { url }],
            FollowAction::Create => {
                let target = self
                    .reader
                    .as_ref()
                    .and_then(|reader| self.index.resolve(reader.path(), ordinal))
                    .map(|resolution| resolution.target)
                    .unwrap_or_default();
                self.link_create = Some(PendingLinkCreate { ordinal, target });
                Vec::new()
            }
            FollowAction::Choose { candidates } => {
                self.link_chooser = Some(LinkChooser {
                    ordinal,
                    candidates,
                });
                Vec::new()
            }
            FollowAction::MissingHeading { note, anchor: _ } => {
                let path = self.root.join(note);
                self.open_link_target(&path, None, Some("heading not found"));
                Vec::new()
            }
        }
    }

    /// Open another note from the reader, recording the current position.
    ///
    /// A same-note target just scrolls (or reports the missing heading) instead
    /// of reloading and recording itself in history.
    fn open_link_target(&mut self, path: &Path, anchor_slug: Option<&str>, notice: Option<&str>) {
        let same_note = self
            .reader
            .as_ref()
            .is_some_and(|reader| reader.path() == path);
        if same_note {
            if let Some(slug) = anchor_slug {
                self.scroll_to_current_anchor(slug);
            } else if notice.is_some()
                && let Some(reader) = self.reader.as_mut()
            {
                reader.top();
            }
            if let Some(notice) = notice {
                self.link_notice = Some(notice.to_owned());
            }
            return;
        }

        let previous = self.current_position();
        if self.open_reader_keep_history(path) {
            if let Some(previous) = previous {
                self.reader_history.push(previous);
            }
            // A new link navigation discards where `l` would have gone.
            self.reader_forward_history.clear();
            if let Some(slug) = anchor_slug {
                self.scroll_to_current_anchor(slug);
            }
            if let Some(notice) = notice {
                self.link_notice = Some(notice.to_owned());
            }
        }
    }

    /// Scroll to a heading in the open note by its index slug.
    pub(super) fn scroll_to_current_anchor(&mut self, slug: &str) -> bool {
        let Some(path) = self
            .reader
            .as_ref()
            .map(|reader| reader.path().to_path_buf())
        else {
            return false;
        };
        let Some(note) = self.index.note(&path) else {
            return false;
        };
        let Some(position) = note
            .headings
            .iter()
            .position(|heading| heading.slug == slug)
        else {
            return false;
        };
        let heading = &note.headings[position];
        let occurrence = note.headings[..position]
            .iter()
            .filter(|previous| previous.text == heading.text)
            .count();
        let text = heading.text.clone();
        self.reader
            .as_mut()
            .is_some_and(|reader| reader.scroll_to_heading(&text, occurrence))
    }

    /// The open reader's current note and scroll position, if one is open.
    fn current_position(&self) -> Option<ReaderPosition> {
        self.reader.as_ref().map(|reader| ReaderPosition {
            path: reader.path().to_path_buf(),
            scroll: reader.scroll(),
        })
    }

    /// `h` / Left: go back through reader history, or leave the reader when
    /// there is no earlier note. The note left behind becomes the next
    /// forward (`l`) entry.
    pub(super) fn go_previous_from_reader(&mut self) {
        let Some(previous) = self.reader_history.pop() else {
            self.close_reader();
            return;
        };
        let current = self.current_position();
        self.reset_reader_link_state();
        if self.open_reader_keep_history(&previous.path) {
            if let Some(current) = current {
                self.reader_forward_history.push(current);
            }
            if let Some(reader) = self.reader.as_mut() {
                reader.scroll_to(previous.scroll);
            }
        } else {
            self.reader_history.push(previous);
        }
    }

    /// `l` / Right: go forward through reader history. At the newest note
    /// there is nowhere to go, so this is a no-op.
    pub(super) fn go_forward_from_reader(&mut self) {
        let Some(next) = self.reader_forward_history.pop() else {
            return;
        };
        let current = self.current_position();
        self.reset_reader_link_state();
        if self.open_reader_keep_history(&next.path) {
            if let Some(current) = current {
                self.reader_history.push(current);
            }
            if let Some(reader) = self.reader.as_mut() {
                reader.scroll_to(next.scroll);
            }
        } else {
            self.reader_forward_history.push(next);
        }
    }

    /// Leave the reader and discard its navigation session.
    pub(super) fn close_reader(&mut self) {
        self.reader = None;
        self.reader_history.clear();
        self.reader_forward_history.clear();
        self.reset_reader_link_state();
    }

    /// `y` / `n` while the unresolved-link confirmation is showing.
    pub(super) fn handle_create_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        let mut effects = Vec::new();
        match key.code {
            KeyCode::Char('y' | 'Y') => {
                let Some(pending) = self.link_create.take() else {
                    return effects;
                };
                let Some(source) = self
                    .reader
                    .as_ref()
                    .map(|reader| reader.path().to_path_buf())
                else {
                    return effects;
                };
                if !self.index_ready {
                    self.link_notice = Some("index still loading".to_string());
                    return effects;
                }
                match self.index.create_from_unresolved(&source, pending.ordinal) {
                    Ok(created) => {
                        self.open_link_target(&created, None, None);
                        effects.push(Effect::RefreshDirectory {
                            dir: self.notes_dir.clone(),
                        });
                    }
                    Err(error) => self.link_notice = Some(error.to_string()),
                }
            }
            KeyCode::Char('n' | 'N') | KeyCode::Esc => {
                self.link_create = None;
            }
            _ => {}
        }
        effects
    }

    /// Choose a candidate from the ambiguous-link chooser.
    pub(super) fn handle_chooser_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        match key.code {
            KeyCode::Esc => {
                self.link_chooser = None;
            }
            KeyCode::Char(digit) if digit.is_ascii_digit() => {
                let Some(index) = digit.to_digit(10).and_then(|number| number.checked_sub(1))
                else {
                    return Vec::new();
                };
                let index = index as usize;
                let Some(chooser) = self.link_chooser.as_ref() else {
                    return Vec::new();
                };
                let Some(candidate) = chooser.candidates.get(index).cloned() else {
                    return Vec::new();
                };
                let chooser = self.link_chooser.take().expect("chooser still open");
                self.choose_candidate(chooser.ordinal, candidate);
            }
            _ => {}
        }
        Vec::new()
    }

    fn choose_candidate(&mut self, ordinal: usize, candidate: PathBuf) {
        let Some(current) = self
            .reader
            .as_ref()
            .map(|reader| reader.path().to_path_buf())
        else {
            return;
        };
        let anchor = self
            .index
            .outlinks(&current)
            .and_then(|links| links.get(ordinal))
            .and_then(|link| link.anchor.clone())
            .filter(|anchor| !anchor.is_empty());
        let mut anchor_slug = None;
        let mut missing = None;
        if let Some(anchor) = anchor {
            let slug = links::anchor_slug(&anchor);
            let found = self
                .index
                .note(&candidate)
                .is_some_and(|note| note.headings.iter().any(|heading| heading.slug == slug));
            if found {
                anchor_slug = Some(slug);
            } else {
                missing = Some("heading not found");
            }
        }
        let path = self.root.join(candidate);
        self.open_link_target(&path, anchor_slug.as_deref(), missing);
    }
}
