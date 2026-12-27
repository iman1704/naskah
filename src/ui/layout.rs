//! Screen regions for the browser layout.

use ratatui::layout::{Constraint, Layout, Rect};

/// The horizontal regions of the browser: header, message, list, and footer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Areas {
    pub header: Rect,
    pub message: Rect,
    pub list: Rect,
    pub footer: FooterAreas,
}

/// The three footer rows: divider rule, context line, and hotkey help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FooterAreas {
    pub rule: Rect,
    pub context: Rect,
    pub help: Rect,
}

/// The horizontal regions of the history screen: header, body, rule, and help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HistoryAreas {
    pub header: Rect,
    pub body: Rect,
    pub rule: Rect,
    pub help: Rect,
}

/// The regions of the search screen: header, query row, body, rule, and help.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchAreas {
    pub header: Rect,
    pub query: Rect,
    pub body: Rect,
    pub rule: Rect,
    pub help: Rect,
}

/// Split the terminal into header, message, list, footer rule, context, and help.
pub fn split(area: Rect) -> Areas {
    let [header, message, list, rule, context, help] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);

    Areas {
        header,
        message,
        list,
        footer: FooterAreas {
            rule,
            context,
            help,
        },
    }
}

/// Split the terminal into the history header, body, divider rule, and help.
pub fn split_history(area: Rect) -> HistoryAreas {
    let [header, body, rule, help] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);

    HistoryAreas {
        header,
        body,
        rule,
        help,
    }
}

/// Split the terminal into the search header, query row, body, rule, and help.
pub fn split_search(area: Rect) -> SearchAreas {
    let [header, query, body, rule, help] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);

    SearchAreas {
        header,
        query,
        body,
        rule,
        help,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_footer_takes_three_rows_below_the_list() {
        let areas = split(Rect::new(0, 0, 80, 24));

        assert_eq!(areas.header.height, 1);
        assert_eq!(areas.message.height, 1);
        assert_eq!(areas.list.height, 19);
        assert_eq!(areas.footer.rule, Rect::new(0, 21, 80, 1));
        assert_eq!(areas.footer.context, Rect::new(0, 22, 80, 1));
        assert_eq!(areas.footer.help, Rect::new(0, 23, 80, 1));
    }

    #[test]
    fn short_terminals_split_without_panicking() {
        for height in 0..12 {
            let areas = split(Rect::new(0, 0, 20, height));
            for row in [
                areas.header,
                areas.message,
                areas.list,
                areas.footer.rule,
                areas.footer.context,
                areas.footer.help,
            ] {
                assert!(row.y + row.height <= height);
            }
        }
    }

    #[test]
    fn history_split_reserves_header_body_and_two_footer_rows() {
        let areas = split_history(Rect::new(0, 0, 80, 24));
        assert_eq!(areas.header, Rect::new(0, 0, 80, 1));
        assert_eq!(areas.body, Rect::new(0, 1, 80, 21));
        assert_eq!(areas.rule, Rect::new(0, 22, 80, 1));
        assert_eq!(areas.help, Rect::new(0, 23, 80, 1));

        for height in 0..8 {
            let areas = split_history(Rect::new(0, 0, 20, height));
            for row in [areas.header, areas.body, areas.rule, areas.help] {
                assert!(row.y + row.height <= height);
            }
        }
    }

    #[test]
    fn search_split_reserves_header_query_and_two_footer_rows() {
        let areas = split_search(Rect::new(0, 0, 80, 24));
        assert_eq!(areas.header, Rect::new(0, 0, 80, 1));
        assert_eq!(areas.query, Rect::new(0, 1, 80, 1));
        assert_eq!(areas.body, Rect::new(0, 2, 80, 20));
        assert_eq!(areas.rule, Rect::new(0, 22, 80, 1));
        assert_eq!(areas.help, Rect::new(0, 23, 80, 1));

        for height in 0..8 {
            let areas = split_search(Rect::new(0, 0, 20, height));
            for row in [
                areas.header,
                areas.query,
                areas.body,
                areas.rule,
                areas.help,
            ] {
                assert!(row.y + row.height <= height);
            }
        }
    }
}
