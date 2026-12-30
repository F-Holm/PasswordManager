//! Choosing how a generated password should be.

use pm_core::{ALL_SYMBOLS, MAX_PASSWORD_LENGTH, PasswordOptions, SecretString, generate_password};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::Rect;
use ratatui::style::Stylize;
use ratatui::text::Line;

use crate::accounts::draw_row;
use crate::app::control;
use crate::input::{Edit, Input};
use crate::revealed::Revealed;
use crate::{page, text};

/// Longest list of symbols. It leaves room for typing before deleting.
const LIMIT: usize = 2 * ALL_SYMBOLS.len();

pub(crate) struct Generator {
    options: PasswordOptions,
    symbols: Input,
    selected: Setting,
    /// `None` if no password satisfies the options.
    password: Option<SecretString>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Setting {
    Length,
    Digits,
    Uppercase,
    Lowercase,
    Symbols,
    Ambiguous,
}

const SETTINGS: [Setting; 6] = [
    Setting::Length,
    Setting::Digits,
    Setting::Uppercase,
    Setting::Lowercase,
    Setting::Symbols,
    Setting::Ambiguous,
];

/// What the user wants after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GeneratorAction {
    None,
    Use,
    Cancel,
}

impl Generator {
    pub(crate) fn new() -> Self {
        let mut generator = Self {
            options: PasswordOptions::default(),
            symbols: Input::with_text(LIMIT, ALL_SYMBOLS),
            selected: Setting::Length,
            password: None,
        };
        generator.generate();
        generator
    }

    pub(crate) fn password(&self) -> Option<&SecretString> {
        self.password.as_ref()
    }

    fn generate(&mut self) {
        self.options.symbols = self.symbols.text().to_owned();
        self.password = generate_password(&self.options).ok();
    }

    pub(crate) fn handle(&mut self, key: KeyEvent) -> GeneratorAction {
        match key.code {
            KeyCode::Esc => return GeneratorAction::Cancel,
            KeyCode::Enter => return GeneratorAction::Use,
            KeyCode::Up | KeyCode::BackTab => return self.select(false),
            KeyCode::Down | KeyCode::Tab => return self.select(true),
            _ if control(key) == Some('g') => {}
            _ if self.selected == Setting::Symbols => {
                if self.symbols.handle(key) != Edit::Changed {
                    return GeneratorAction::None;
                }
            }
            KeyCode::Left if self.selected == Setting::Length => {
                self.options.length = self.options.length.saturating_sub(1).max(1);
            }
            KeyCode::Right if self.selected == Setting::Length => {
                self.options.length = (self.options.length + 1).min(MAX_PASSWORD_LENGTH);
            }
            KeyCode::Char(' ') => self.toggle(),
            _ => return GeneratorAction::None,
        }
        self.generate();
        GeneratorAction::None
    }

    fn toggle(&mut self) {
        let option = match self.selected {
            Setting::Digits => &mut self.options.digits,
            Setting::Uppercase => &mut self.options.uppercase,
            Setting::Lowercase => &mut self.options.lowercase,
            Setting::Ambiguous => &mut self.options.exclude_ambiguous,
            Setting::Length | Setting::Symbols => return,
        };
        *option = !*option;
    }

    fn place(&self) -> usize {
        SETTINGS
            .iter()
            .position(|setting| *setting == self.selected)
            .unwrap_or(0)
    }

    fn select(&mut self, down: bool) -> GeneratorAction {
        let place = if down {
            self.place() + 1
        } else {
            self.place().saturating_sub(1)
        };
        self.selected = SETTINGS.get(place).copied().unwrap_or(self.selected);
        GeneratorAction::None
    }

    pub(crate) fn draw(&self, frame: &mut Frame<'_>, area: Rect) -> Option<Revealed> {
        const SYMBOLS: &str = "Symbols  ";
        let password = self.password.as_ref().map_or("", SecretString::expose);
        let lines = text::wrap(password, usize::from(area.width));
        let height = page::length(lines.len()).min((area.height / 2).max(1));
        let preview = Rect { height, ..area };
        if self.password.is_none() {
            let line = Line::from("No password fits these settings").red();
            frame.render_widget(line, preview);
        }

        let gap = u16::from(area.height > height + page::length(SETTINGS.len()));
        let settings = Rect {
            y: area.y + height + gap,
            height: area.height.saturating_sub(height + gap),
            ..area
        };
        let place = self.place();
        let first = page::first_visible(place, settings.height);
        for (row, setting) in settings.rows().zip(SETTINGS.iter().skip(first)) {
            let selected = *setting == self.selected;
            let check = |on: bool, label: &str| format!("[{}] {label}", if on { 'x' } else { ' ' });
            let content = match setting {
                Setting::Length => format!("Length   < {} >", self.options.length),
                Setting::Digits => check(self.options.digits, "Digits"),
                Setting::Uppercase => check(self.options.uppercase, "Uppercase letters"),
                Setting::Lowercase => check(self.options.lowercase, "Lowercase letters"),
                Setting::Symbols if selected => String::new(),
                Setting::Symbols => format!("{SYMBOLS}{}", self.symbols.text()),
                Setting::Ambiguous => {
                    check(self.options.exclude_ambiguous, "No look-alikes (0 O 1 l)")
                }
            };
            if *setting == Setting::Symbols && selected {
                let label = format!("> {SYMBOLS}");
                let column = page::length(text::width(&label));
                frame.render_widget(Line::from(label).bold(), row);
                let field = Rect {
                    x: row.x + column,
                    width: row.width.saturating_sub(column),
                    ..row
                };
                self.symbols.draw(frame, field, false, true);
            } else {
                draw_row(frame, row, &content, selected);
            }
        }
        self.password.as_ref()?;
        Revealed::new(preview, password, &lines)
    }
}
