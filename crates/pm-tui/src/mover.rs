//! Moving an account to another place of the list.

use pm_core::{AccountId, Index, IndexEntry};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;

use crate::accounts::draw_row;
use crate::page;

pub(crate) struct Mover {
    id: AccountId,
    /// Where it would go, among the readable accounts.
    place: usize,
    /// How many accounts fit on the screen.
    rows: usize,
}

/// What the user wants after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MoverAction {
    None,
    Place,
    Cancel,
}

impl Mover {
    pub(crate) fn new(id: AccountId, index: &Index) -> Self {
        Self {
            id,
            place: index
                .entries()
                .position(|entry| entry.id == id)
                .unwrap_or(0),
            rows: 1,
        }
    }

    pub(crate) fn id(&self) -> AccountId {
        self.id
    }

    /// The position to move the account to, counting damaged accounts too.
    pub(crate) fn position(&self, index: &Index) -> Option<usize> {
        index.entries().nth(self.place).map(|entry| entry.position)
    }

    pub(crate) fn handle(&mut self, key: KeyEvent, index: &Index) -> MoverAction {
        let last = index.len().saturating_sub(1);
        self.place = match key.code {
            KeyCode::Esc => return MoverAction::Cancel,
            KeyCode::Enter => return MoverAction::Place,
            KeyCode::Up => self.place.saturating_sub(1),
            KeyCode::Down => self.place + 1,
            KeyCode::PageUp => self.place.saturating_sub(self.rows),
            KeyCode::PageDown => self.place + self.rows,
            KeyCode::Home => 0,
            KeyCode::End => last,
            _ => self.place,
        }
        .min(last);
        MoverAction::None
    }

    /// Draws the list as it would be.
    pub(crate) fn draw(&mut self, frame: &mut Frame<'_>, area: Rect, index: &Index) {
        self.rows = usize::from(area.height).max(1);
        let mut entries: Vec<IndexEntry<'_>> = index.entries().collect();
        if let Some(from) = entries.iter().position(|entry| entry.id == self.id) {
            let moved = entries.remove(from);
            entries.insert(self.place.min(entries.len()), moved);
        }
        let first = page::first_visible(self.place, area.height);
        for (row, entry) in area.rows().zip(entries.iter().skip(first)) {
            draw_row(frame, row, entry.description, entry.id == self.id);
        }
    }
}
