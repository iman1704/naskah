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
}
