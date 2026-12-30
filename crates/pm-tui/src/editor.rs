//! Writing a new account or changing an existing one.

use pm_core::{
    Account, AccountError, AccountId, AccountRecord, FieldKind, MAX_DESCRIPTION_SIZE,
    MAX_FIELD_NAME_SIZE, MAX_FIELD_VALUE_SIZE, Revision,
};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;

use crate::app::control;
use crate::input::{Edit, Input};
use crate::revealed::Revealed;
use crate::{page, text};

/// The kinds a field can be changed to, with their names.
const KINDS: [(FieldKind, &str); 5] = [
    (FieldKind::TEXT, "Text"),
    (FieldKind::EMAIL, "Email"),
    (FieldKind::URL, "Web"),
    (FieldKind::NOTE, "Note"),
    (FieldKind::TOTP, "TOTP key"),
];

pub(crate) struct Editor {
    /// The account being changed and what it was, or `None` for a new one.
    target: Option<(AccountId, Revision)>,
    description: Input,
    fields: Vec<EditedField>,
    focus: Focus,
    /// Whether the value that has the focus is readable.
    revealed: bool,
    changed: bool,
}

struct EditedField {
    kind: FieldKind,
    name: Input,
    value: Input,
}

/// Where the user is typing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Description,
    Name(usize),
    Value(usize),
}

/// What the user wants after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorAction {
    None,
    Save,
    Cancel,
    Generate,
    /// The text does not fit.
    Reject,
    /// The key is about a field, and none has the focus.
    ChooseField,
}

impl EditedField {
    fn new(kind: FieldKind, name: &str, value: &str) -> Self {
        Self {
            kind,
            name: Input::with_text(MAX_FIELD_NAME_SIZE, name),
            value: Input::with_text(MAX_FIELD_VALUE_SIZE, value),
        }
    }

    fn label(&self) -> &'static str {
        let known = KINDS.iter().find(|(kind, _)| *kind == self.kind);
        known.map_or("Other", |(_, label)| label)
    }
}

impl Editor {
    /// Starts a new account with the usual fields.
    pub(crate) fn blank() -> Self {
        Self {
            target: None,
            description: Input::new(MAX_DESCRIPTION_SIZE),
            fields: vec![
                EditedField::new(FieldKind::TEXT, "Username", ""),
                EditedField::new(FieldKind::TEXT, "Password", ""),
                EditedField::new(FieldKind::URL, "Website", ""),
            ],
            focus: Focus::Description,
            revealed: false,
            changed: false,
        }
    }

    pub(crate) fn of(record: &AccountRecord) -> Self {
        Self {
            target: Some((record.id, record.revision)),
            description: Input::with_text(MAX_DESCRIPTION_SIZE, record.account.description()),
            fields: record
                .account
                .fields()
                .map(|field| EditedField::new(field.kind, field.name, field.value))
                .collect(),
            focus: Focus::Description,
            revealed: false,
            changed: false,
        }
    }

    pub(crate) fn target(&self) -> Option<(AccountId, Revision)> {
        self.target
    }

    /// Makes saving add an account instead of changing one.
    pub(crate) fn forget_target(&mut self) {
        self.target = None;
    }

    pub(crate) fn is_changed(&self) -> bool {
        self.changed
    }

    pub(crate) fn is_revealed(&self) -> bool {
        self.revealed
    }

    /// The account as it was typed. Fields left blank are not part of it.
    pub(crate) fn account(&self) -> Result<Account, AccountError> {
        self.fields
            .iter()
            .filter(|field| !field.value.is_empty() || !self.drops_empty(field))
            .fold(
                Account::builder(self.description.text()),
                |builder, field| builder.field(field.kind, field.name.text(), field.value.text()),
            )
            .build()
    }

    /// Whether a field without a value is just one that was not needed. An
    /// existing account may have them on purpose.
    fn drops_empty(&self, field: &EditedField) -> bool {
        self.target.is_none() || field.name.is_empty()
    }

    pub(crate) fn has_description(&self) -> bool {
        !self.description.text().trim().is_empty()
    }

    pub(crate) fn handle(&mut self, key: KeyEvent) -> EditorAction {
        match (control(key), key.code) {
            (Some('s'), _) => return EditorAction::Save,
            (_, KeyCode::Esc) => return EditorAction::Cancel,
            (Some('n'), _) => self.add_field(),
            (Some('g' | 'r' | 't' | 'd'), _) if self.field().is_none() => {
                return EditorAction::ChooseField;
            }
            (Some('g'), _) => return EditorAction::Generate,
            (Some('r'), _) => self.toggle_revealed(),
            (Some('t'), _) => self.change_kind(),
            (Some('d'), _) => self.remove_field(),
            (_, KeyCode::Enter) if self.takes_lines() => return self.edit(Input::break_line),
            (_, KeyCode::Enter | KeyCode::Tab | KeyCode::Down) => self.move_focus(true),
            (_, KeyCode::BackTab | KeyCode::Up) => self.move_focus(false),
            _ => return self.edit(|input| input.handle(key)),
        }
        EditorAction::None
    }

    pub(crate) fn paste(&mut self, pasted: &str) -> EditorAction {
        if self.takes_lines() {
            self.edit(|input| input.paste_lines(pasted))
        } else {
            self.edit(|input| input.paste(pasted))
        }
    }

    /// Replaces the value of the current field, as with a generated one.
    pub(crate) fn set_value(&mut self, value: &str) {
        if let Some(index) = self.field()
            && let Some(field) = self.fields.get_mut(index)
        {
            field.value = Input::with_text(MAX_FIELD_VALUE_SIZE, value);
            self.changed = true;
            self.set_focus(Focus::Value(index));
        }
    }

    /// The field that has the focus.
    fn field(&self) -> Option<usize> {
        match self.focus {
            Focus::Description => None,
            Focus::Name(index) | Focus::Value(index) => Some(index),
        }
    }

    fn takes_lines(&self) -> bool {
        let Focus::Value(index) = self.focus else {
            return false;
        };
        let field = self.fields.get(index);
        field.is_some_and(|field| field.kind == FieldKind::NOTE)
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Input) -> Edit) -> EditorAction {
        let input = match self.focus {
            Focus::Description => Some(&mut self.description),
            Focus::Name(index) => self.fields.get_mut(index).map(|field| &mut field.name),
            Focus::Value(index) => self.fields.get_mut(index).map(|field| &mut field.value),
        };
        match input.map(edit) {
            Some(Edit::Changed) => self.changed = true,
            Some(Edit::Rejected) => return EditorAction::Reject,
            _ => {}
        }
        EditorAction::None
    }

    fn set_focus(&mut self, focus: Focus) {
        self.focus = focus;
        self.revealed = false;
    }

    fn move_focus(&mut self, forward: bool) {
        let fields = 0..self.fields.len();
        let places: Vec<Focus> = [Focus::Description]
            .into_iter()
            .chain(fields.flat_map(|index| [Focus::Name(index), Focus::Value(index)]))
            .collect();
        let at = places.iter().position(|place| *place == self.focus);
        let at = at.unwrap_or(0);
        let next = if forward {
            places.get(at + 1).or(places.first())
        } else {
            at.checked_sub(1)
                .and_then(|at| places.get(at))
                .or(places.last())
        };
        self.set_focus(next.copied().unwrap_or(Focus::Description));
    }

    fn add_field(&mut self) {
        self.fields.push(EditedField::new(FieldKind::TEXT, "", ""));
        self.changed = true;
        self.set_focus(Focus::Name(self.fields.len() - 1));
    }

    fn remove_field(&mut self) {
        if let Some(index) = self.field() {
            self.fields.remove(index);
            self.changed = true;
            self.set_focus(match index.checked_sub(1) {
                Some(previous) => Focus::Name(previous),
                None => Focus::Description,
            });
        }
    }

    fn change_kind(&mut self) {
        if let Some(field) = self.field().and_then(|index| self.fields.get_mut(index)) {
            let current = KINDS.iter().position(|(kind, _)| *kind == field.kind);
            let next = current.map_or(0, |index| index + 1);
            let next = KINDS.get(next).or(KINDS.first());
            field.kind = next.map_or(field.kind, |(kind, _)| *kind);
            self.changed = true;
        }
    }

    /// Reveals the value of the current field, or hides it.
    fn toggle_revealed(&mut self) {
        if let Some(index) = self.field() {
            let reveal = !self.revealed;
            self.set_focus(Focus::Value(index));
            self.revealed = reveal;
        }
    }

    pub(crate) fn hide(&mut self) {
        self.revealed = false;
    }

    pub(crate) fn draw(&self, frame: &mut Frame<'_>, area: Rect) -> Option<Revealed> {
        /// Width of the labels, with a gap.
        const LABELS: u16 = 13;
        let columns = area.width.saturating_sub(LABELS);
        let value = match self.focus {
            Focus::Value(index) if self.revealed => self.fields.get(index),
            _ => None,
        };
        let value = value.map(|field| &field.value);
        let lines = value.map(|value| text::wrap(value.text(), usize::from(columns)));
        // A long value leaves room for its surroundings.
        let height = lines.as_ref().map_or(1, |lines| {
            page::length(lines.len()).clamp(1, (area.height / 2).max(1))
        });

        let places = [Focus::Description].into_iter().chain(
            (0..self.fields.len()).flat_map(|index| [Focus::Name(index), Focus::Value(index)]),
        );
        let focused = places.clone().position(|place| place == self.focus);
        let focused = focused.unwrap_or(0);
        let first =
            page::first_visible(focused + usize::from(height) - 1, area.height).min(focused);
        let mut rows = area.rows();
        let mut revealed = None;
        for place in places.skip(first) {
            let Some(row) = rows.next() else {
                break;
            };
            let has_focus = place == self.focus;
            let (label, input, secret) = match place {
                Focus::Description => ("Description", Some(&self.description), false),
                Focus::Name(index) => {
                    let field = self.fields.get(index);
                    ("Field name", field.map(|field| &field.name), false)
                }
                Focus::Value(index) => {
                    let field = self.fields.get(index);
                    let label = field.map_or("", EditedField::label);
                    (label, field.map(|field| &field.value), true)
                }
            };
            let Some(input) = input else {
                continue;
            };
            // Indented, so that each value goes with the name above it.
            let label = format!("{}{label}", if secret { "  " } else { "" });
            let label = Line::from(label);
            frame.render_widget(if has_focus { label.bold() } else { label }, row);
            let place = Rect {
                x: row.x + LABELS,
                width: columns,
                ..row
            };
            match &lines {
                Some(lines) if has_focus => {
                    let area = Rect { height, ..place };
                    revealed = draw_revealed(frame, area, input, lines);
                    rows.by_ref().take(usize::from(height) - 1).for_each(drop);
                }
                // The length of a value is nobody's business either.
                _ if secret && !has_focus && !input.is_empty() => {
                    frame.render_widget(Line::from("••••••••").dim(), place);
                }
                _ => input.draw(frame, place, secret, has_focus),
            }
        }
        revealed
    }
}

/// Places the cursor in a revealed value, scrolled so that it is in view.
fn draw_revealed(
    frame: &mut Frame<'_>,
    area: Rect,
    input: &Input,
    lines: &[std::ops::Range<usize>],
) -> Option<Revealed> {
    let value = input.text();
    let line = lines
        .iter()
        .rposition(|line| line.start <= input.cursor())
        .unwrap_or(0);
    let start = lines.get(line).map_or(0, |line| line.start);
    let before = value.get(start..input.cursor()).unwrap_or_default();
    let first = page::first_visible(line, area.height);
    let column = page::length(text::width(before)).min(area.width.saturating_sub(1));
    frame.set_cursor_position((area.x + column, area.y + page::length(line - first)));
    Revealed::new(area, value, lines.get(first..)?)
}
