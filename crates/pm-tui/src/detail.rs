//! An open account, with its values hidden until asked for.

use std::time::Duration;

use pm_core::{AccountRecord, Field};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;

use crate::accounts::draw_row;
use crate::clock::Moment;
use crate::revealed::Revealed;
use crate::{page, text};

/// How long a value stays revealed.
pub(crate) const HIDE_AFTER: Duration = Duration::from_secs(30);

pub(crate) struct Detail {
    record: AccountRecord,
    selected: usize,
    /// When the selected value was revealed. There is no way to say that
    /// two are.
    revealed: Option<Moment>,
    /// First line of the revealed value on the screen.
    scroll: usize,
    /// How many lines of it are on the screen.
    rows: usize,
}

/// What the user wants after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DetailAction {
    None,
    Back,
    Copy,
    Edit,
    Move,
    Delete,
}

impl Detail {
    pub(crate) fn new(record: AccountRecord) -> Self {
        Self {
            record,
            selected: 0,
            revealed: None,
            scroll: 0,
            rows: 1,
        }
    }

    pub(crate) fn record(&self) -> &AccountRecord {
        &self.record
    }

    pub(crate) fn field(&self) -> Option<Field<'_>> {
        self.record.account.fields().nth(self.selected)
    }

    pub(crate) fn is_revealed(&self) -> bool {
        self.revealed.is_some()
    }

    pub(crate) fn handle(&mut self, key: KeyEvent, now: Moment) -> DetailAction {
        match key.code {
            KeyCode::Esc => return DetailAction::Back,
            KeyCode::Char('c' | 'C') => return DetailAction::Copy,
            KeyCode::Char('e' | 'E') => return DetailAction::Edit,
            KeyCode::Char('m' | 'M') => return DetailAction::Move,
            KeyCode::Char('d' | 'D') => return DetailAction::Delete,
            KeyCode::Up => self.select(self.selected.saturating_sub(1)),
            KeyCode::Down => self.select(self.selected + 1),
            KeyCode::Enter if self.revealed.is_some() => self.revealed = None,
            KeyCode::Enter => {
                self.scroll = 0;
                self.revealed = self.field().map(|_| now);
            }
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(self.rows),
            // Drawing brings it back if it goes too far.
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(self.rows),
            _ => {}
        }
        DetailAction::None
    }

    fn select(&mut self, field: usize) {
        self.selected = field.min(self.record.account.field_count().saturating_sub(1));
        self.revealed = None;
    }

    pub(crate) fn hide(&mut self) {
        self.revealed = None;
    }

    /// Hides the value once it has been on the screen for long enough.
    pub(crate) fn tick(&mut self, now: Moment) {
        self.revealed = self.revealed.filter(|&since| now.since(since) < HIDE_AFTER);
    }

    pub(crate) fn draw(&mut self, frame: &mut Frame<'_>, area: Rect) -> Option<Revealed> {
        /// Tells the value apart from the names.
        const INDENT: u16 = 4;
        let account = &self.record.account;
        let Some(field) = account.fields().nth(self.selected) else {
            page::draw_text(frame, area, "This account has no fields.");
            return None;
        };
        let columns = area.width.saturating_sub(INDENT);
        let lines = if self.revealed.is_some() {
            text::wrap(field.value, usize::from(columns))
        } else {
            Vec::new()
        };
        let height = page::length(lines.len()).min(area.height.saturating_sub(1));
        self.rows = usize::from(height).max(1);
        self.scroll = self.scroll.min(lines.len().saturating_sub(self.rows));

        let names = account.fields().map(|field| text::width(label(field.name)));
        let column = names.max().unwrap_or(0).min(usize::from(area.width) / 2);
        let first = page::first_visible(self.selected + usize::from(height), area.height)
            .min(self.selected);
        let mut rows = area.rows();
        let mut revealed = None;
        for (at, field) in account.fields().enumerate().skip(first) {
            let Some(row) = rows.next() else {
                break;
            };
            let name = text::fit(label(field.name), column);
            let gap = " ".repeat(column - text::width(&name));
            let selected = at == self.selected;
            let value = if field.value.is_empty() {
                "(empty)".to_owned()
            } else if !selected || self.revealed.is_none() {
                // Always as many: the length is part of the secret.
                "••••••••".to_owned()
            } else if lines.len() > self.rows {
                let last = self.scroll + self.rows;
                format!("lines {}-{last} of {}", self.scroll + 1, lines.len())
            } else {
                String::new()
            };
            draw_row(frame, row, &format!("{name}{gap}  {value}"), selected);
            if selected && height > 0 {
                let area = Rect {
                    x: row.x + INDENT,
                    y: row.y + 1,
                    width: columns,
                    height,
                };
                let shown = lines.get(self.scroll..).unwrap_or_default();
                revealed = Revealed::new(area, field.value, shown);
                rows.by_ref().take(usize::from(height)).for_each(drop);
            }
        }
        revealed
    }
}

/// The name of a field, or something to show in its place.
fn label(name: &str) -> &str {
    if name.is_empty() { "(no name)" } else { name }
}

#[cfg(test)]
mod tests {
    use pm_core::{Account, FieldKind};

    use super::*;
    use crate::testing::{SIZES, User, add};

    fn user() -> User {
        let mut user = User::unlocked(|vault| add(vault, "Bank"));
        user.press(KeyCode::Enter);
        user
    }

    #[test]
    fn values_are_hidden_until_asked_for() {
        let mut user = user();
        user.sees("Password");
        user.sees("••••••••");
        assert_eq!(user.revealed(), None);
        user.press(KeyCode::Down);
        user.press(KeyCode::Enter);
        assert!(user.revealed().unwrap().contains("hunter2"));
        user.press(KeyCode::Enter);
        assert_eq!(user.revealed(), None);
    }

    #[test]
    fn only_one_value_is_revealed_at_a_time() {
        let mut user = user();
        user.press(KeyCode::Enter);
        assert!(user.revealed().unwrap().contains("someone"));
        user.press(KeyCode::Down);
        assert_eq!(user.revealed(), None);
        user.press(KeyCode::Enter);
        let revealed = user.revealed().unwrap();
        assert!(revealed.contains("hunter2") && !revealed.contains("someone"));
    }

    #[test]
    fn values_never_reach_the_buffers_of_the_library() {
        let mut user = user();
        user.press(KeyCode::Down);
        user.press(KeyCode::Enter);
        for size in SIZES {
            assert!(!user.screen_at(size).contains("hunter2"));
            assert!(user.revealed_at(size).unwrap().contains("hunter2"));
        }
    }

    #[test]
    fn revealed_values_hide_by_themselves() {
        let mut user = user();
        user.press(KeyCode::Enter);
        user.idle(Duration::from_secs(29));
        assert!(user.revealed().is_some());
        user.idle(Duration::from_secs(1));
        assert_eq!(user.revealed(), None);
    }

    #[test]
    fn nothing_stays_revealed_under_another_page() {
        let mut user = user();
        user.press(KeyCode::Enter);
        user.control('k');
        assert_eq!(user.revealed(), None);
        user.press(KeyCode::Esc);
        user.press(KeyCode::Esc);
        assert_eq!(user.revealed(), None);
        user.sees("Search");
    }

    #[test]
    fn long_values_can_be_read_at_any_size() {
        let note: Vec<String> = (0..200).map(|line| format!("line{line}.")).collect();
        let note = note.join("\n");
        let mut user = User::unlocked(|vault| {
            let account = Account::builder("Notes").field(FieldKind::NOTE, "", &note);
            vault.add(&account.build().unwrap()).unwrap();
        });
        user.press(KeyCode::Enter);
        user.press(KeyCode::Enter);
        for size in SIZES {
            assert!(user.revealed_at(size).unwrap().contains("line0."));
            for _ in 0..200 {
                user.press(KeyCode::PageDown);
                user.revealed_at(size);
            }
            assert!(user.revealed_at(size).unwrap().contains("line199."));
            for _ in 0..200 {
                user.press(KeyCode::PageUp);
            }
        }
    }

    #[test]
    fn copies_are_cleared_after_a_while() {
        let mut user = user();
        user.press(KeyCode::Down);
        user.press(KeyCode::Char('c'));
        assert_eq!(user.clipboard(), "hunter2");
        user.idle(Duration::from_secs(29));
        assert_eq!(user.clipboard(), "hunter2");
        user.idle(Duration::from_secs(1));
        assert_eq!(user.clipboard(), "");
    }

    #[test]
    fn copies_are_cleared_when_locking_and_quitting() {
        let mut user = user();
        user.press(KeyCode::Char('c'));
        user.control('l');
        assert_eq!(user.clipboard(), "");

        let mut user = self::user();
        user.press(KeyCode::Char('c'));
        assert_eq!(user.clipboard(), "someone");
        user.restart();
        assert_eq!(user.clipboard(), "");
    }

    #[test]
    fn what_the_user_copied_elsewhere_is_left_alone() {
        let mut user = user();
        user.press(KeyCode::Char('c'));
        user.set_clipboard("a recipe");
        user.control('l');
        assert_eq!(user.clipboard(), "a recipe");
    }

    #[test]
    fn follows_changes_by_other_programs() {
        let mut user = user();
        let mut other = user.open_elsewhere();
        let id = other.index().unwrap().entries().next().unwrap().id;
        let renamed = Account::builder("New name").build().unwrap();
        other.overwrite(id, &renamed).unwrap();
        user.idle(Duration::from_secs(2));
        user.sees("New name");
        other.remove(id).unwrap();
        user.idle(Duration::from_secs(2));
        user.sees("no accounts yet");
    }
}
