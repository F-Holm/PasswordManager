//! Screens that ask for a few texts.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;

use crate::input::{Edit, Input};
use crate::{page, text};

/// Longest path or password that can be typed, in bytes.
const LIMIT: usize = 4096;

/// What a form is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormKind {
    Unlock,
    Create,
    ChangePassword,
    Export,
    Import,
}

pub(crate) struct Form {
    pub(crate) kind: FormKind,
    fields: Vec<Field>,
    focus: usize,
}

struct Field {
    label: &'static str,
    input: Input,
    secret: bool,
}

/// What the user wants after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FormAction {
    None,
    Submit,
    Cancel,
    /// The text does not fit.
    Reject,
}

impl Form {
    fn new(kind: FormKind, fields: Vec<Field>) -> Self {
        let first_empty = fields.iter().position(|field| field.input.is_empty());
        Self {
            kind,
            fields,
            focus: first_empty.unwrap_or(0),
        }
    }

    pub(crate) fn unlock(path: &str) -> Self {
        Self::new(
            FormKind::Unlock,
            vec![Field::path("Vault", path), Field::secret("Password")],
        )
    }

    /// Asks again for the password that was typed to unlock a vault that
    /// does not exist.
    pub(crate) fn create(path: &str, password: &str) -> Self {
        let mut first = Field::secret("Password");
        first.input = Input::with_text(LIMIT, password);
        Self::new(
            FormKind::Create,
            vec![
                Field::path("Vault", path),
                first,
                Field::secret("Repeat it"),
            ],
        )
    }

    pub(crate) fn change_password() -> Self {
        Self::new(
            FormKind::ChangePassword,
            vec![
                Field::secret("Current"),
                Field::secret("New"),
                Field::secret("Repeat it"),
            ],
        )
    }

    pub(crate) fn export(path: &str) -> Self {
        Self::new(FormKind::Export, vec![Field::path("File", path)])
    }

    pub(crate) fn import() -> Self {
        Self::new(
            FormKind::Import,
            vec![Field::path("File", ""), Field::secret("Password")],
        )
    }

    /// The text of a field, by its place in the form.
    pub(crate) fn text(&self, field: usize) -> &str {
        self.fields
            .get(field)
            .map_or("", |field| field.input.text())
    }

    /// Wipes the last field and goes back to it.
    pub(crate) fn ask_last_again(&mut self) {
        self.focus = self.fields.len().saturating_sub(1);
        if let Some(field) = self.fields.last_mut() {
            field.input.clear();
        }
    }

    pub(crate) fn handle(&mut self, key: KeyEvent) -> FormAction {
        let last = self.fields.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => return FormAction::Cancel,
            KeyCode::Enter if self.focus == last => return FormAction::Submit,
            KeyCode::Enter | KeyCode::Tab | KeyCode::Down => {
                self.focus = if self.focus == last {
                    0
                } else {
                    self.focus + 1
                };
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.focus = self.focus.checked_sub(1).unwrap_or(last);
            }
            _ => return self.edit(|input| input.handle(key)),
        }
        FormAction::None
    }

    pub(crate) fn paste(&mut self, pasted: &str) -> FormAction {
        self.edit(|input| input.paste(pasted))
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Input) -> Edit) -> FormAction {
        let field = self.fields.get_mut(self.focus);
        match field.map(|field| edit(&mut field.input)) {
            Some(Edit::Rejected) => FormAction::Reject,
            _ => FormAction::None,
        }
    }

    fn introduction(&self) -> &'static str {
        match self.kind {
            FormKind::Unlock => "Open a vault, or type a new path to create one.",
            FormKind::Create => {
                "There is no vault at that path. Repeat the password to create it. \
                 Nobody can recover a forgotten password."
            }
            FormKind::ChangePassword => {
                "Copies made before keep the old password. Nobody can recover a \
                 forgotten password."
            }
            FormKind::Export => {
                "The copy is encrypted, and opens with the master password the \
                 vault has now."
            }
            FormKind::Import => {
                "Adds the accounts of an export. Its password is the one that \
                 vault had when it was exported."
            }
        }
    }

    pub(crate) fn draw(&self, frame: &mut Frame<'_>, area: Rect) {
        let introduction = self.introduction();
        let rows = page::length(self.fields.len());
        let lines = page::length(text::wrap(introduction, usize::from(area.width)).len()) + 1;
        // What the form asks for matters more than its explanation.
        let top = if area.height >= rows + lines {
            page::draw_text(frame, area, introduction);
            lines
        } else {
            0
        };
        let area = Rect {
            y: area.y + top,
            height: area.height - top,
            ..area
        };
        let labels = self.fields.iter().map(|field| text::width(field.label));
        let column = page::length(labels.max().unwrap_or(0)) + 2;
        let fields = self.fields.iter().enumerate();
        for (row, (index, field)) in area
            .rows()
            .zip(fields.skip(page::first_visible(self.focus, area.height)))
        {
            let focused = index == self.focus;
            let label = Line::from(field.label);
            frame.render_widget(if focused { label.bold() } else { label }, row);
            let value = Rect {
                x: row.x + column,
                width: row.width.saturating_sub(column),
                ..row
            };
            field.input.draw(frame, value, field.secret, focused);
        }
    }
}

impl Field {
    fn path(label: &'static str, path: &str) -> Self {
        Self {
            label,
            input: Input::with_text(LIMIT, path),
            secret: false,
        }
    }

    fn secret(label: &'static str) -> Self {
        Self {
            label,
            input: Input::new(LIMIT),
            secret: true,
        }
    }
}
