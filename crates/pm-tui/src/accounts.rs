//! The list of accounts, searched while typing.

use pm_core::{AccountId, Index, IndexEntry};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;

use crate::input::{Edit, Input};
use crate::{page, text};

/// Longest search, in bytes. No description is longer.
const LIMIT: usize = 128;

pub(crate) struct Accounts {
    index: Index,
    search: Input,
    /// `None` stands for the first one.
    selected: Option<AccountId>,
    /// How many accounts fit on the screen.
    rows: usize,
}

impl Accounts {
    pub(crate) fn new(index: Index) -> Self {
        Self {
            index,
            search: Input::new(LIMIT),
            selected: None,
            rows: 1,
        }
    }

    /// Shows a newer list, keeping the search and the selection.
    pub(crate) fn update(&mut self, index: Index) {
        self.index = index;
    }

    pub(crate) fn index(&self) -> &Index {
        &self.index
    }

    /// The account that the selection is on.
    pub(crate) fn selected(&self) -> Option<AccountId> {
        self.matches().nth(self.place()).map(|entry| entry.id)
    }

    /// Selects an account, dropping a search that would hide it.
    pub(crate) fn select_account(&mut self, id: AccountId) {
        self.selected = Some(id);
        if !self.matches().any(|entry| entry.id == id) {
            self.search.clear();
        }
    }

    fn matches(&self) -> impl Iterator<Item = IndexEntry<'_>> {
        self.index.search(self.search.text())
    }

    /// Place of the selected account among the matches.
    fn place(&self) -> usize {
        self.matches()
            .position(|entry| Some(entry.id) == self.selected)
            .unwrap_or(0)
    }

    pub(crate) fn handle(&mut self, key: KeyEvent) -> Edit {
        match key.code {
            KeyCode::Up => self.select(self.place().saturating_sub(1)),
            KeyCode::Down => self.select(self.place() + 1),
            KeyCode::PageUp => self.select(self.place().saturating_sub(self.rows)),
            KeyCode::PageDown => self.select(self.place() + self.rows),
            KeyCode::Esc => {
                self.search.clear();
                Edit::Changed
            }
            _ => {
                let edit = self.search.handle(key);
                self.searched(edit)
            }
        }
    }

    pub(crate) fn paste(&mut self, pasted: &str) -> Edit {
        let edit = self.search.paste(pasted);
        self.searched(edit)
    }

    /// A new search starts from its first match.
    fn searched(&mut self, edit: Edit) -> Edit {
        if edit == Edit::Changed {
            self.selected = None;
        }
        edit
    }

    /// Selects the match at a place, or the last one if there are fewer.
    fn select(&mut self, place: usize) -> Edit {
        self.selected = self.matches().take(place + 1).last().map(|entry| entry.id);
        Edit::Moved
    }

    /// How many accounts are shown, for the title.
    pub(crate) fn summary(&self) -> String {
        let all = self.index.len();
        if self.search.is_empty() {
            format!("{all} account{}", if all == 1 { "" } else { "s" })
        } else {
            format!("{} of {all}", self.matches().count())
        }
    }

    pub(crate) fn draw(&mut self, frame: &mut Frame<'_>, area: Rect) {
        const LABEL: &str = "Search  ";
        let mut rows = area.rows();
        let Some(search_row) = rows.next() else {
            return;
        };
        frame.render_widget(Line::from(LABEL).bold(), search_row);
        let column = page::length(LABEL.len());
        let field = Rect {
            x: search_row.x + column,
            width: search_row.width.saturating_sub(column),
            ..search_row
        };
        self.search.draw(frame, field, false, true);

        // A blank row sets the list apart when there is room for it.
        let gap = u16::from(area.height >= 8);
        let height = area.height.saturating_sub(1 + gap);
        self.rows = usize::from(height).max(1);
        let rows = rows.skip(usize::from(gap));
        if self.matches().next().is_none() {
            let explanation = if self.index.is_empty() {
                "There are no accounts yet. Ctrl+N adds one."
            } else {
                "No account matches. Esc clears the search."
            };
            let area = Rect {
                y: area.y + 1 + gap,
                height,
                ..area
            };
            page::draw_text(frame, area, explanation);
            return;
        }
        let place = self.place();
        let first = page::first_visible(place, height);
        for (row, (at, entry)) in rows.zip(self.matches().enumerate().skip(first)) {
            draw_row(frame, row, entry.description, at == place);
        }
    }
}

/// Draws a row of a list. The selected one is marked with more than color.
pub(crate) fn draw_row(frame: &mut Frame<'_>, row: Rect, content: &str, selected: bool) {
    let mark = if selected { "> " } else { "  " };
    let content = text::fit(content, usize::from(row.width).saturating_sub(mark.len()));
    let line = Line::from(format!("{mark}{content}"));
    if selected {
        frame.render_widget(line.bold(), row);
        frame
            .buffer_mut()
            .set_style(row, ratatui::style::Style::new().reversed());
    } else {
        frame.render_widget(line, row);
    }
}

#[cfg(test)]
mod tests {
    use pm_core::Account;

    use super::*;
    use crate::testing::{SIZES, User, add};

    fn user() -> User {
        User::unlocked(|vault| {
            for description in ["Banco Nación", "Correo", "Home banking", "Pingüino"] {
                add(vault, description);
            }
        })
    }

    /// The description marked as selected.
    fn selected(user: &mut User) -> String {
        let screen = user.screen_at((40, 12));
        let line = screen.lines().find_map(|line| line.split_once("> "));
        line.map_or_default(|(_, description)| description.trim_end_matches(['"', ' ']).to_owned())
    }

    #[test]
    fn matches_narrow_with_every_letter() {
        let mut user = user();
        user.sees("4 accounts");
        for (letter, expected) in [('b', 2), ('a', 2), ('n', 2), ('c', 1)] {
            user.press(KeyCode::Char(letter));
            user.sees(&format!("{expected} of 4"));
        }
        assert_eq!(selected(&mut user), "Banco Nación");
        assert!(!user.screen().contains("Correo"));
        user.press(KeyCode::Backspace);
        user.sees("2 of 4");
        user.press(KeyCode::Esc);
        user.sees("4 accounts");
    }

    #[test]
    fn marks_and_case_do_not_matter() {
        let mut user = user();
        user.type_text("NACION");
        assert_eq!(selected(&mut user), "Banco Nación");
        user.press(KeyCode::Esc);
        user.type_text("pinguï");
        assert_eq!(selected(&mut user), "Pingüino");
        user.type_text("zz");
        user.sees("No account matches");
    }

    #[test]
    fn the_selection_stays_inside_the_matches_and_in_view() {
        let mut user = User::unlocked(|vault| {
            for number in 0..50 {
                add(vault, &format!("Account {number}"));
            }
        });
        for size in SIZES {
            user.screen_at(size);
            user.press(KeyCode::PageDown);
            let place = user.app.accounts().place();
            assert!(place > 0);
            let expected = format!("> Account {place}");
            assert!(user.screen_at(size).contains(&expected));
        }
        for _ in 0..50 {
            user.press(KeyCode::Down);
        }
        assert_eq!(selected(&mut user), "Account 49");
        user.type_text("1");
        assert_eq!(selected(&mut user), "Account 1");
        user.press(KeyCode::Up);
        assert_eq!(selected(&mut user), "Account 1");
    }

    #[test]
    fn changes_by_other_programs_show_up() {
        let mut user = user();
        user.press(KeyCode::Down);
        let mut other = user.open_elsewhere();
        let first = other.index().unwrap().entries().next().unwrap().id;
        other.remove(first).unwrap();
        other
            .add(&Account::builder("Added").build().unwrap())
            .unwrap();
        user.idle(std::time::Duration::from_secs(3));
        user.sees("Added");
        assert_eq!(selected(&mut user), "Correo");
    }

    #[test]
    fn a_new_master_password_locks_the_vault() {
        let mut user = user();
        let mut other = user.open_elsewhere();
        other
            .change_password(crate::testing::PASSWORD, "another", None)
            .unwrap();
        user.idle(std::time::Duration::from_secs(3));
        user.sees("master password was changed");
        user.enter("another");
        user.wait();
        user.sees("4 accounts");
    }

    #[test]
    fn descriptions_cannot_control_the_terminal() {
        let mut user = User::unlocked(|vault| add(vault, "\u{1b}[2Jevil"));
        user.sees("␛[2Jevil");
    }
}
