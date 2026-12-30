//! Reader in-note search prompt state handed to the UI, plus the editing
//! keys for the inline query prompt.
//!
//! The search itself — query text, matches, current match, highlighting
//! data — lives behind the open `Reader` (`src/reader_search.rs`), which
//! recomputes matches on reload and resize. This module owns only the
//! prompt's byte cursor (`App::reader_search_cursor`) and the key routing
//! while the query is being typed; `src/app/update.rs` routes `/`, `n`/`N`,
//! and `Esc` precedence around it.

use crossterm::event::{KeyCode, KeyEvent};

use super::prompt::{EditAction, edit_action, next_boundary, prev_boundary, word_left, word_right};
use super::{App, Effect};

/// Read-only reader search state for the help row: the query prompt while
/// editing, or the confirmed position counter once the query is confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReaderSearchView {
    /// Query prompt being edited. `cursor` is a byte index into `query`,
    /// always on a character boundary, for block-cursor rendering.
    Editing { query: String, cursor: usize },
    /// Confirmed search. `position` is the one-based current match (0 when
    /// there are no matches) out of `total` matches.
    Confirmed {
        query: String,
        position: usize,
        total: usize,
    },
}

impl App {
    /// Help-row view model for the open reader's search, or `None` when no
    /// search is editing or confirmed (including when no reader is open).
    pub fn reader_search_view(&self) -> Option<ReaderSearchView> {
        let reader = self.reader.as_ref()?;
        if reader.is_search_editing() {
            let query = reader.search_query().to_owned();
            let cursor = clamp_cursor(&query, self.reader_search_cursor);
            Some(ReaderSearchView::Editing { query, cursor })
        } else if reader.is_search_active() {
            Some(ReaderSearchView::Confirmed {
                query: reader.search_query().to_owned(),
                position: reader.search_current_position(),
                total: reader.search_total(),
            })
        } else {
            None
        }
    }

    /// Clear any reader search and forget the prompt cursor, staying in the
    /// reader. Used when `Esc` clears a confirmed search.
    pub(super) fn clear_reader_search(&mut self) {
        if let Some(reader) = self.reader.as_mut() {
            reader.clear_search();
        }
        self.reader_search_cursor = 0;
    }

    /// Route one key while the reader search prompt is being edited.
    ///
    /// Printable characters insert at the cursor (including `j`, `k`, `q`,
    /// `g`, `n`, `N`, `/`, `e`, and digits; Ctrl/Alt/Cmd chords never type —
    /// `Ctrl-C` quit is handled by the caller before this runs), and
    /// Backspace/Delete plus the shared word/line hotkeys from
    /// `edit_action` edit the query. Every text change is pushed to the
    /// reader so matches and highlighting update live. `Enter` confirms
    /// (an empty query clears the search); `Esc` cancels the prompt and
    /// clears the search. Like a normal non-quit reader key, any key here
    /// dismisses a shown error or link notice first.
    pub(super) fn handle_reader_search_editing_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        self.error = None;
        self.link_notice = None;
        match key.code {
            KeyCode::Esc => {
                if let Some(reader) = self.reader.as_mut() {
                    reader.cancel_search();
                }
                self.reader_search_cursor = 0;
            }
            KeyCode::Enter => {
                if let Some(reader) = self.reader.as_mut() {
                    reader.confirm_search();
                }
                self.reader_search_cursor = 0;
            }
            _ => {
                if let Some(action) = edit_action(&key) {
                    self.apply_reader_search_edit(action);
                }
            }
        }
        Vec::new()
    }

    /// Apply one editing action to the search query, pushing text changes
    /// to the reader so its matches, highlights, and scroll follow live.
    /// Cursor-only moves never touch the reader.
    fn apply_reader_search_edit(&mut self, action: EditAction) {
        let Some(reader) = self.reader.as_mut() else {
            return;
        };
        let mut value = reader.search_query().to_owned();
        let mut cursor = clamp_cursor(&value, self.reader_search_cursor);
        apply_edit_action(&mut value, &mut cursor, action);
        if action.mutates() {
            reader.update_search_query(&value);
        }
        self.reader_search_cursor = cursor;
    }
}

/// Clamp a stored byte cursor to `value`, stepping back to a character
/// boundary when it lands inside or past the text. (Unlike `prev_boundary`,
/// a cursor already on a boundary — including the end — stays put.)
fn clamp_cursor(value: &str, cursor: usize) -> usize {
    let mut cursor = cursor.min(value.len());
    while !value.is_char_boundary(cursor) {
        cursor -= 1;
    }
    cursor
}

/// Apply a shared prompt editing action to a query string and its byte
/// cursor, keeping the cursor on character boundaries. Mirrors the prompt
/// and vault-search editing behavior in `src/app/prompt.rs`.
fn apply_edit_action(value: &mut String, cursor: &mut usize, action: EditAction) {
    match action {
        EditAction::Insert(character) => {
            value.insert(*cursor, character);
            *cursor += character.len_utf8();
        }
        EditAction::Backspace => {
            let previous = prev_boundary(value, *cursor);
            value.drain(previous..*cursor);
            *cursor = previous;
        }
        EditAction::Delete => {
            let next = next_boundary(value, *cursor);
            value.drain(*cursor..next);
        }
        EditAction::DeleteWordBackward => {
            let previous = word_left(value, *cursor);
            value.drain(previous..*cursor);
            *cursor = previous;
        }
        EditAction::DeleteWordForward => {
            let next = word_right(value, *cursor);
            value.drain(*cursor..next);
        }
        EditAction::DeleteToStart => {
            value.drain(..*cursor);
            *cursor = 0;
        }
        EditAction::DeleteToEnd => value.truncate(*cursor),
        EditAction::MoveLeft => *cursor = prev_boundary(value, *cursor),
        EditAction::MoveRight => *cursor = next_boundary(value, *cursor),
        EditAction::MoveWordLeft => *cursor = word_left(value, *cursor),
        EditAction::MoveWordRight => *cursor = word_right(value, *cursor),
        EditAction::MoveStart => *cursor = 0,
        EditAction::MoveEnd => *cursor = value.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Msg, reading_height, reading_width};
    use crate::reader::Reader;
    use crossterm::event::KeyModifiers;
    use std::path::PathBuf;

    const NOTE: &str = "foo bar Foo\n\nanother foo\n";

    fn app_with_note(source: &str) -> (tempfile::TempDir, App) {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("note.md");
        std::fs::write(&path, source).expect("write note");
        let mut app = App::new(temp.path().to_path_buf(), Vec::new());
        app.resize(80, 24);
        app.reader = Some(
            Reader::open(
                &path,
                reading_width(80),
                reading_height(24),
                None,
                app.images.clone(),
            )
            .expect("open reader"),
        );
        (temp, app)
    }

    fn press(app: &mut App, key: KeyEvent) {
        app.update(Msg::Key(key));
    }

    fn char_key(character: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE)
    }

    fn type_text(app: &mut App, text: &str) {
        for character in text.chars() {
            press(app, char_key(character));
        }
    }

    fn search_and_confirm(app: &mut App, query: &str) {
        press(app, char_key('/'));
        type_text(app, query);
        press(app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    }

    #[test]
    fn slash_opens_the_prompt_and_typing_updates_the_query_live() {
        let (_temp, mut app) = app_with_note(NOTE);

        press(&mut app, char_key('/'));

        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Editing {
                query: String::new(),
                cursor: 0,
            })
        );

        type_text(&mut app, "foo");

        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Editing {
                query: "foo".to_owned(),
                cursor: 3,
            })
        );
        let reader = app.reader.as_ref().expect("reader still open");
        assert_eq!(reader.search_query(), "foo");
        // Case-insensitive, per occurrence: "foo", "Foo", and "foo".
        assert_eq!(reader.search_total(), 3);
        assert_eq!(reader.search_current_position(), 1);
    }

    #[test]
    fn editing_types_reader_keys_as_text_and_supports_cursor_edits() {
        let (_temp, mut app) = app_with_note(NOTE);
        press(&mut app, char_key('/'));

        // j/k/q/n/N, /, e, and digits are query text while editing.
        type_text(&mut app, "jkq/n1e");
        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Editing {
                query: "jkq/n1e".to_owned(),
                cursor: 7,
            })
        );

        press(&mut app, KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        type_text(&mut app, "X");
        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Editing {
                query: "jkq/n1Xe".to_owned(),
                cursor: 7,
            })
        );

        press(
            &mut app,
            KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
        );
        press(&mut app, KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        press(&mut app, KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE));
        press(&mut app, KeyEvent::new(KeyCode::End, KeyModifiers::NONE));

        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Editing {
                query: "kq/n1e".to_owned(),
                cursor: 6,
            })
        );
        assert_eq!(
            app.reader
                .as_ref()
                .expect("reader still open")
                .search_query(),
            "kq/n1e"
        );
    }

    #[test]
    fn enter_confirms_and_n_cycles_matches_with_wrap() {
        let (_temp, mut app) = app_with_note(NOTE);
        search_and_confirm(&mut app, "foo");

        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 1,
                total: 3,
            })
        );

        press(&mut app, char_key('n'));
        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 2,
                total: 3,
            })
        );
        press(&mut app, char_key('n'));
        press(&mut app, char_key('n'));
        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 1,
                total: 3,
            }),
            "next past the last match wraps to the first"
        );

        press(&mut app, char_key('N'));
        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 3,
                total: 3,
            }),
            "previous before the first match wraps to the last"
        );
        assert!(app.reader.is_some());
    }

    #[test]
    fn shift_n_cycles_previous_match() {
        let (_temp, mut app) = app_with_note(NOTE);
        search_and_confirm(&mut app, "foo");

        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('N'), KeyModifiers::SHIFT),
        );

        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 3,
                total: 3,
            })
        );
    }

    #[test]
    fn cycling_matches_clears_shown_error_and_link_notice() {
        let (_temp, mut app) = app_with_note(NOTE);
        search_and_confirm(&mut app, "foo");

        app.error = Some("boom".to_owned());
        app.link_notice = Some("link notice".to_owned());
        press(&mut app, char_key('n'));
        assert_eq!(app.error, None);
        assert_eq!(app.link_notice, None);
        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 2,
                total: 3,
            })
        );

        app.error = Some("boom".to_owned());
        app.link_notice = Some("link notice".to_owned());
        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('N'), KeyModifiers::SHIFT),
        );
        assert_eq!(app.error, None);
        assert_eq!(app.link_notice, None);
        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 1,
                total: 3,
            })
        );
    }

    #[test]
    fn esc_cancels_editing_clears_confirmed_then_closes() {
        let (_temp, mut app) = app_with_note(NOTE);

        press(&mut app, char_key('/'));
        type_text(&mut app, "foo");
        press(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

        assert_eq!(app.reader_search_view(), None);
        let reader = app.reader.as_ref().expect("esc while editing stays");
        assert_eq!(reader.search_query(), "");
        assert_eq!(reader.search_total(), 0);

        search_and_confirm(&mut app, "foo");
        assert!(app.reader_search_view().is_some());

        press(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(
            app.reader_search_view(),
            None,
            "first esc clears the search"
        );
        assert!(app.reader.is_some(), "…and stays in the reader");

        press(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.reader.is_none(), "next esc closes the reader");
    }

    #[test]
    fn empty_enter_clears_and_no_match_search_is_a_noop_for_n() {
        let (_temp, mut app) = app_with_note(NOTE);

        press(&mut app, char_key('/'));
        press(&mut app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.reader_search_view(), None);

        search_and_confirm(&mut app, "zzz");
        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Confirmed {
                query: "zzz".to_owned(),
                position: 0,
                total: 0,
            })
        );

        press(&mut app, char_key('n'));
        press(&mut app, char_key('N'));
        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Confirmed {
                query: "zzz".to_owned(),
                position: 0,
                total: 0,
            })
        );
    }

    #[test]
    fn slash_restarts_the_prompt_clearing_the_prior_search() {
        let (_temp, mut app) = app_with_note(NOTE);
        search_and_confirm(&mut app, "foo");
        assert_eq!(app.reader.as_ref().expect("reader open").search_total(), 3);

        press(&mut app, char_key('/'));

        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Editing {
                query: String::new(),
                cursor: 0,
            })
        );
        assert_eq!(app.reader.as_ref().expect("reader open").search_total(), 0);
    }

    #[test]
    fn confirmed_search_keeps_normal_keys_and_link_numbers() {
        let long = (0..40)
            .map(|index| format!("Paragraph {index} foo"))
            .collect::<Vec<_>>()
            .join("\n\n");
        let (_temp, mut app) = app_with_note(&long);
        search_and_confirm(&mut app, "foo");

        press(&mut app, char_key('j'));
        let reader = app.reader.as_ref().expect("reader open");
        assert_eq!(reader.scroll(), 1, "scroll keys still work with a search");
        assert!(reader.is_search_active());

        // Digits still start link-number entry over a confirmed search…
        press(&mut app, char_key('1'));
        assert_eq!(app.link_entry.as_deref(), Some("1"));
        assert!(app.reader.as_ref().expect("reader open").is_search_active());

        // …and `/` cancels the pending number then opens a fresh prompt.
        press(&mut app, char_key('/'));
        assert_eq!(app.link_entry, None);
        assert_eq!(
            app.reader_search_view(),
            Some(ReaderSearchView::Editing {
                query: String::new(),
                cursor: 0,
            })
        );
    }

    #[test]
    fn opening_another_note_and_closing_clear_the_search() {
        let (temp, mut app) = app_with_note(NOTE);
        let second = temp.path().join("second.md");
        std::fs::write(&second, "second note\n").expect("write second note");

        search_and_confirm(&mut app, "foo");
        assert!(app.reader_search_view().is_some());

        app.open_reader(&second);
        assert_eq!(app.reader_search_view(), None);
        assert_eq!(
            app.reader.as_ref().expect("reader open").path(),
            second.as_path()
        );

        search_and_confirm(&mut app, "second");
        assert!(app.reader_search_view().is_some());

        press(&mut app, char_key('q'));
        assert!(app.reader.is_none());
        assert_eq!(app.reader_search_view(), None);
        assert_eq!(app.reader_search_cursor, 0);
    }

    #[test]
    fn ctrl_c_quits_while_editing() {
        let (_temp, mut app) = app_with_note(NOTE);
        press(&mut app, char_key('/'));
        type_text(&mut app, "fo");

        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
        );

        assert!(app.should_quit);
    }

    #[test]
    fn no_reader_means_no_search_view() {
        let app = App::new(PathBuf::from("/notes"), Vec::new());

        assert_eq!(app.reader_search_view(), None);
    }
}
