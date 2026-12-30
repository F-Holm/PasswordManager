//! What can be done with the vault as a whole.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;

use crate::accounts::draw_row;
use crate::page;

pub(crate) struct Menu {
    selected: usize,
    /// How many accounts are damaged. Removing them is offered only then.
    damaged: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Task {
    ChangePassword,
    Export,
    Import,
    Compact,
    RemoveDamaged,
}

/// What the user wants after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuAction {
    None,
    Start(Task),
    Back,
}

const TASKS: [(Task, &str); 5] = [
    (Task::ChangePassword, "Change the master password"),
    (Task::Export, "Export a copy"),
    (Task::Import, "Import accounts"),
    (Task::Compact, "Shrink the file"),
    (Task::RemoveDamaged, "Remove damaged accounts"),
];

impl Menu {
    pub(crate) fn new(damaged: usize) -> Self {
        Self {
            selected: 0,
            damaged,
        }
    }

    fn tasks(&self) -> impl Iterator<Item = (Task, &'static str)> {
        let damaged = self.damaged > 0;
        TASKS
            .into_iter()
            .filter(move |(task, _)| damaged || *task != Task::RemoveDamaged)
    }

    pub(crate) fn handle(&mut self, key: KeyEvent) -> MenuAction {
        match key.code {
            KeyCode::Esc => return MenuAction::Back,
            KeyCode::Enter => {
                let task = self.tasks().nth(self.selected);
                return task.map_or(MenuAction::None, |(task, _)| MenuAction::Start(task));
            }
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => {
                self.selected = (self.selected + 1).min(self.tasks().count() - 1);
            }
            _ => {}
        }
        MenuAction::None
    }

    pub(crate) fn draw(&self, frame: &mut Frame<'_>, area: Rect) {
        let first = page::first_visible(self.selected, area.height);
        for (row, (at, (_, label))) in area.rows().zip(self.tasks().enumerate().skip(first)) {
            draw_row(frame, row, label, at == self.selected);
        }
    }
}
