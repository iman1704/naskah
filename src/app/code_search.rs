//! Code viewer in-file search prompt state handed to the UI, plus the
//! editing keys for the inline query prompt.
//!
//! The search itself — query text, matches, current match, highlighting
//! data — lives behind the open `CodeViewer` (`src/code.rs`), which
//! recomputes matches on reload. This module owns only the prompt's byte
//! cursor (`App::code_search_cursor`) and the key routing while the query
//! is being typed; `src/app/update.rs` routes `/`, `n`/`N`, and `Esc`
//! precedence around it. Mirrors `src/app/reader_search.rs`.

use crossterm::event::{KeyCode, KeyEvent};

use super::prompt::{EditAction, apply_edit_action, clamp_cursor, edit_action};
use super::{App, CodeSearchView, Effect};

impl App {
    /// Help-row view model for the open code viewer's search, or `None`
    /// when no search is editing or confirmed (including when no code
    /// viewer is open).
    pub fn code_search_view(&self) -> Option<CodeSearchView> {
        let viewer = self.code_view.as_ref()?;
        if viewer.is_search_editing() {
            let query = viewer.search_query().to_owned();
            let cursor = clamp_cursor(&query, self.code_search_cursor);
            Some(CodeSearchView::Editing { query, cursor })
        } else if viewer.is_search_active() {
            Some(CodeSearchView::Confirmed {
                query: viewer.search_query().to_owned(),
                position: viewer.search_current_position(),
                total: viewer.search_total(),
            })
        } else {
            None
        }
    }

    /// Clear any code viewer search and forget the prompt cursor, staying
    /// in the viewer. Used when `Esc` clears a confirmed search.
    pub(super) fn clear_code_search(&mut self) {
        if let Some(viewer) = self.code_view.as_mut() {
            viewer.clear_search();
        }
        self.code_search_cursor = 0;
    }

    /// Route one key while the code viewer search prompt is being edited.
    ///
    /// Printable characters insert at the cursor (including `j`, `k`, `q`,
    /// `g`, `n`, `N`, `/`, `e`, and digits; Ctrl/Alt/Cmd chords never type —
    /// `Ctrl-C` quit is handled by the caller before this runs), and
    /// Backspace/Delete plus the shared word/line hotkeys from
    /// `edit_action` edit the query. Every text change is pushed to the
    /// viewer so matches and highlighting update live. `Enter` confirms
    /// (an empty query clears the search); `Esc` cancels the prompt and
    /// clears the search. Like a normal non-quit viewer key, any key here
    /// dismisses a shown error first.
    pub(super) fn handle_code_search_editing_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        self.error = None;
        match key.code {
            KeyCode::Esc => {
                if let Some(viewer) = self.code_view.as_mut() {
                    viewer.cancel_search();
                }
                self.code_search_cursor = 0;
            }
            KeyCode::Enter => {
                if let Some(viewer) = self.code_view.as_mut() {
                    viewer.confirm_search();
                }
                self.code_search_cursor = 0;
            }
            _ => {
                if let Some(action) = edit_action(&key) {
                    self.apply_code_search_edit(action);
                }
            }
        }
        Vec::new()
    }

    /// Apply one editing action to the search query, pushing text changes
    /// to the viewer so its matches, highlights, and scroll follow live.
    /// Cursor-only moves never touch the viewer.
    fn apply_code_search_edit(&mut self, action: EditAction) {
        let Some(viewer) = self.code_view.as_mut() else {
            return;
        };
        let mut value = viewer.search_query().to_owned();
        let mut cursor = clamp_cursor(&value, self.code_search_cursor);
        apply_edit_action(&mut value, &mut cursor, action);
        if action.mutates() {
            viewer.update_search_query(&value);
        }
        self.code_search_cursor = cursor;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Msg;
    use crate::code::CodeViewer;
    use crossterm::event::KeyModifiers;
    use std::path::PathBuf;

    const CODE: &str = "foo bar Foo\nfn foo() {}\nanother foo\n";

    fn app_with_code(source: &str) -> (tempfile::TempDir, App) {
        let temp = tempfile::tempdir().expect("scratch directory");
        let path = temp.path().join("main.rs");
        std::fs::write(&path, source).expect("write code file");
        let mut app = App::new(temp.path().to_path_buf(), Vec::new());
        app.resize(80, 24);
        app.code_view = Some(
            CodeViewer::open(&path, crate::code::content_height(24), &app.theme)
                .expect("open viewer"),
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
        let (_temp, mut app) = app_with_code(CODE);

        press(&mut app, char_key('/'));

        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Editing {
                query: String::new(),
                cursor: 0,
            })
        );

        type_text(&mut app, "foo");

        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Editing {
                query: "foo".to_owned(),
                cursor: 3,
            })
        );
        let viewer = app.code_view.as_ref().expect("viewer still open");
        assert_eq!(viewer.search_query(), "foo");
        // Case-insensitive, per occurrence: "foo", "Foo", "foo", "foo".
        assert_eq!(viewer.search_total(), 4);
        assert_eq!(viewer.search_current_position(), 1);
    }

    #[test]
    fn editing_types_viewer_keys_as_text_and_supports_cursor_edits() {
        let (_temp, mut app) = app_with_code(CODE);
        press(&mut app, char_key('/'));

        // j/k/q/n/N, /, e, g, and digits are query text while editing.
        type_text(&mut app, "jkq/n1egN");
        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Editing {
                query: "jkq/n1egN".to_owned(),
                cursor: 9,
            })
        );

        press(&mut app, KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        type_text(&mut app, "X");
        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Editing {
                query: "jkq/n1egXN".to_owned(),
                cursor: 9,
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
            app.code_search_view(),
            Some(CodeSearchView::Editing {
                query: "kq/n1egN".to_owned(),
                cursor: 8,
            })
        );
        assert_eq!(
            app.code_view
                .as_ref()
                .expect("viewer still open")
                .search_query(),
            "kq/n1egN"
        );
    }

    #[test]
    fn editing_chords_never_type_into_the_query() {
        let (_temp, mut app) = app_with_code(CODE);
        press(&mut app, char_key('/'));
        type_text(&mut app, "fo");

        // Ctrl/Alt/Cmd chords must not insert characters.
        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL),
        );
        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('y'), KeyModifiers::ALT),
        );
        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('z'), KeyModifiers::SUPER),
        );

        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Editing {
                query: "fo".to_owned(),
                cursor: 2,
            })
        );

        // Ctrl-U still works as a shared line-editing shortcut.
        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        );
        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Editing {
                query: String::new(),
                cursor: 0,
            })
        );
    }

    #[test]
    fn enter_confirms_and_n_cycles_matches_with_wrap() {
        let (_temp, mut app) = app_with_code(CODE);
        search_and_confirm(&mut app, "foo");

        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 1,
                total: 4,
            })
        );

        press(&mut app, char_key('n'));
        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 2,
                total: 4,
            })
        );
        press(&mut app, char_key('n'));
        press(&mut app, char_key('n'));
        press(&mut app, char_key('n'));
        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 1,
                total: 4,
            }),
            "next past the last match wraps to the first"
        );

        press(&mut app, char_key('N'));
        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 4,
                total: 4,
            }),
            "previous before the first match wraps to the last"
        );
        assert!(app.code_view.is_some());
    }

    #[test]
    fn shift_n_cycles_previous_match() {
        let (_temp, mut app) = app_with_code(CODE);
        search_and_confirm(&mut app, "foo");

        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('N'), KeyModifiers::SHIFT),
        );

        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 4,
                total: 4,
            })
        );
    }

    #[test]
    fn clearing_search_and_opening_prompt_clear_shown_error() {
        let (_temp, mut app) = app_with_code(CODE);
        search_and_confirm(&mut app, "foo");

        app.error = Some("boom".to_owned());
        press(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(app.error, None);
        assert_eq!(app.code_search_view(), None);
        assert!(app.code_view.is_some());

        app.error = Some("boom".to_owned());
        press(&mut app, char_key('/'));
        assert_eq!(app.error, None);
        assert!(matches!(
            app.code_search_view(),
            Some(CodeSearchView::Editing { .. })
        ));
    }

    #[test]
    fn super_slash_does_not_open_the_prompt() {
        let (_temp, mut app) = app_with_code(CODE);
        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('/'), KeyModifiers::SUPER),
        );
        assert_eq!(app.code_search_view(), None);
        assert!(app.code_view.is_some());
    }

    #[test]
    fn cycling_matches_clears_shown_error() {
        let (_temp, mut app) = app_with_code(CODE);
        search_and_confirm(&mut app, "foo");

        app.error = Some("boom".to_owned());
        press(&mut app, char_key('n'));
        assert_eq!(app.error, None);
        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 2,
                total: 4,
            })
        );

        app.error = Some("boom".to_owned());
        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('N'), KeyModifiers::SHIFT),
        );
        assert_eq!(app.error, None);
        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 1,
                total: 4,
            })
        );
    }

    #[test]
    fn n_without_a_search_is_ignored_but_still_clears_error() {
        let (_temp, mut app) = app_with_code(CODE);

        app.error = Some("boom".to_owned());
        press(&mut app, char_key('n'));
        assert_eq!(app.error, None);
        assert!(app.code_view.is_some());
        assert_eq!(app.code_search_view(), None);

        app.error = Some("boom".to_owned());
        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('N'), KeyModifiers::SHIFT),
        );
        assert_eq!(app.error, None);
        assert_eq!(app.code_search_view(), None);
    }

    #[test]
    fn esc_cancels_editing_clears_confirmed_then_closes() {
        let (_temp, mut app) = app_with_code(CODE);

        press(&mut app, char_key('/'));
        type_text(&mut app, "foo");
        press(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

        assert_eq!(app.code_search_view(), None);
        let viewer = app.code_view.as_ref().expect("esc while editing stays");
        assert_eq!(viewer.search_query(), "");
        assert_eq!(viewer.search_total(), 0);

        search_and_confirm(&mut app, "foo");
        assert!(app.code_search_view().is_some());

        press(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(app.code_search_view(), None, "first esc clears the search");
        assert!(app.code_view.is_some(), "…and stays in the viewer");

        press(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.code_view.is_none(), "next esc closes the viewer");
    }

    #[test]
    fn empty_enter_clears_and_no_match_search_is_a_noop_for_n() {
        let (_temp, mut app) = app_with_code(CODE);

        press(&mut app, char_key('/'));
        press(&mut app, KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.code_search_view(), None);

        search_and_confirm(&mut app, "zzz");
        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Confirmed {
                query: "zzz".to_owned(),
                position: 0,
                total: 0,
            })
        );

        press(&mut app, char_key('n'));
        press(&mut app, char_key('N'));
        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Confirmed {
                query: "zzz".to_owned(),
                position: 0,
                total: 0,
            })
        );
    }

    #[test]
    fn slash_restarts_the_prompt_clearing_the_prior_search() {
        let (_temp, mut app) = app_with_code(CODE);
        search_and_confirm(&mut app, "foo");
        assert_eq!(
            app.code_view.as_ref().expect("viewer open").search_total(),
            4
        );

        press(&mut app, char_key('/'));

        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Editing {
                query: String::new(),
                cursor: 0,
            })
        );
        assert_eq!(
            app.code_view.as_ref().expect("viewer open").search_total(),
            0
        );
    }

    #[test]
    fn confirmed_search_keeps_normal_keys_and_e_opens_the_editor() {
        let long = (0..40)
            .map(|index| format!("line {index} foo"))
            .collect::<Vec<_>>()
            .join("\n");
        let (_temp, mut app) = app_with_code(&long);
        search_and_confirm(&mut app, "foo");

        press(&mut app, char_key('j'));
        let viewer = app.code_view.as_ref().expect("viewer open");
        assert_eq!(viewer.scroll(), 1, "scroll keys still work with a search");
        assert!(viewer.is_search_active());

        press(&mut app, char_key('G'));
        let viewer = app.code_view.as_ref().expect("viewer open");
        assert!(viewer.scroll() > 0, "G still bottoms out");
        assert!(viewer.is_search_active());

        press(&mut app, char_key('g'));
        let viewer = app.code_view.as_ref().expect("viewer open");
        assert_eq!(viewer.scroll(), 0, "g still tops out");
        assert!(viewer.is_search_active());

        // `e` still emits the editor effect for the open file…
        let effects = app.update(Msg::Key(char_key('e')));
        assert!(
            effects.iter().any(|effect| matches!(
                effect,
                Effect::OpenEditor { path } if path.ends_with("main.rs")
            )),
            "`e` opens the editor with a confirmed search"
        );
        // …and the search survives until the editor round-trip reloads.
        assert!(
            app.code_view
                .as_ref()
                .expect("viewer open")
                .is_search_active()
        );
    }

    #[test]
    fn editor_round_trip_reload_keeps_the_search() {
        let (temp, mut app) = app_with_code(CODE);
        search_and_confirm(&mut app, "foo");
        press(&mut app, char_key('n'));
        assert!(app.code_search_view().is_some());

        let path = temp.path().join("main.rs");
        std::fs::write(&path, "changed foo here\n").expect("rewrite code file");
        app.apply_editor_exit(&path);

        assert_eq!(
            app.code_search_view(),
            Some(CodeSearchView::Confirmed {
                query: "foo".to_owned(),
                position: 1,
                total: 1,
            }),
            "same-file editor reload recomputes and keeps the search"
        );
    }

    #[test]
    fn opening_another_file_and_closing_clear_the_search() {
        let (temp, mut app) = app_with_code(CODE);
        let second = temp.path().join("second.rs");
        std::fs::write(&second, "second file\n").expect("write second file");

        search_and_confirm(&mut app, "foo");
        assert!(app.code_search_view().is_some());

        app.open_code(&second);
        assert_eq!(app.code_search_view(), None);
        assert_eq!(
            app.code_view.as_ref().expect("viewer open").path(),
            second.as_path()
        );
        assert_eq!(app.code_search_cursor, 0);

        search_and_confirm(&mut app, "second");
        assert!(app.code_search_view().is_some());

        press(&mut app, char_key('q'));
        assert!(app.code_view.is_none());
        assert_eq!(app.code_search_view(), None);
        assert_eq!(app.code_search_cursor, 0);
    }

    #[test]
    fn q_h_and_left_close_and_drop_the_search() {
        for close_key in [
            char_key('q'),
            char_key('h'),
            KeyEvent::new(KeyCode::Left, KeyModifiers::NONE),
        ] {
            let (_temp, mut app) = app_with_code(CODE);
            search_and_confirm(&mut app, "foo");
            assert!(app.code_search_view().is_some());

            press(&mut app, close_key);

            assert!(app.code_view.is_none(), "close keys leave the viewer");
            assert_eq!(app.code_search_view(), None);
            assert_eq!(app.code_search_cursor, 0);
        }
    }

    #[test]
    fn ctrl_c_quits_while_editing() {
        let (_temp, mut app) = app_with_code(CODE);
        press(&mut app, char_key('/'));
        type_text(&mut app, "fo");

        press(
            &mut app,
            KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
        );

        assert!(app.should_quit);
    }

    #[test]
    fn no_viewer_means_no_search_view() {
        let app = App::new(PathBuf::from("/notes"), Vec::new());

        assert_eq!(app.code_search_view(), None);
    }
}
