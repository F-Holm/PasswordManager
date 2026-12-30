//! What the program is showing and how it reacts to keys.

use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::page::{self, Hint, Message, hint};

pub(crate) struct App {
    message: Option<Message>,
    /// The list of keys, when open, and how far it is scrolled.
    keys: Option<usize>,
    quit: bool,
}

impl App {
    pub(crate) fn new() -> Self {
        Self {
            message: None,
            keys: None,
            quit: false,
        }
    }

    pub(crate) fn show_error(&mut self, text: String) {
        self.message = Some(Message::Error(text));
    }

    pub(crate) fn should_quit(&self) -> bool {
        self.quit
    }

    pub(crate) fn handle(&mut self, event: &Event) {
        // Some terminals also report when a key is released.
        if let Event::Key(key) = event
            && key.kind != KeyEventKind::Release
        {
            self.handle_key(*key);
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        self.message = None;
        match (control(key), &mut self.keys) {
            (Some('q' | 'c'), _) => self.quit = true,
            (Some('k'), keys) => *keys = if keys.is_some() { None } else { Some(0) },
            (_, Some(scroll)) => match key.code {
                KeyCode::Esc => self.keys = None,
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll = scroll.saturating_add(1),
                _ => {}
            },
            _ => {}
        }
    }

    pub(crate) fn render(&mut self, frame: &mut Frame<'_>) {
        let hints = Self::hints();
        if let Some(scroll) = &mut self.keys {
            draw_keys(frame, hints, scroll);
            return;
        }
        if let Some(body) = page::draw(frame, "Password manager", self.message.as_ref(), hints) {
            page::draw_text(frame, body, "No vault is open.");
        }
    }

    fn hints() -> &'static [Hint] {
        const { &[hint("Ctrl+Q", "Quit")] }
    }
}

/// The letter of a combination with Ctrl.
pub(crate) fn control(key: KeyEvent) -> Option<char> {
    match key.code {
        // AltGr arrives as Ctrl+Alt on Windows, and types a character.
        KeyCode::Char(c)
            if key.modifiers & (KeyModifiers::CONTROL | KeyModifiers::ALT)
                == KeyModifiers::CONTROL =>
        {
            Some(c.to_ascii_lowercase())
        }
        _ => None,
    }
}

/// Every key of the screen underneath, for terminals too small to list them.
fn draw_keys(frame: &mut Frame<'_>, hints: &[Hint], scroll: &mut usize) {
    const HINTS: &[Hint] = &[hint("↑↓", "Scroll"), hint("Esc", "Back")];
    let Some(body) = page::draw(frame, "Keys", None, HINTS) else {
        return;
    };
    *scroll = (*scroll).min(hints.len().saturating_sub(usize::from(body.height)));
    let column = hints.iter().map(|hint| Span::from(hint.key).width()).max();
    let column = column.unwrap_or(0) + 2;
    let lines: Vec<Line<'_>> = hints
        .iter()
        .skip(*scroll)
        .map(|hint| {
            let gap = column - Span::from(hint.key).width();
            Line::from(vec![
                Span::from(hint.key).bold().cyan(),
                Span::from(" ".repeat(gap)),
                Span::from(hint.action),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), body);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) {
        app.handle(&Event::Key(KeyEvent::new(code, modifiers)));
    }

    #[test]
    fn only_the_control_key_makes_a_command() {
        let mut app = App::new();
        press(&mut app, KeyCode::Char('q'), KeyModifiers::NONE);
        press(
            &mut app,
            KeyCode::Char('q'),
            KeyModifiers::CONTROL | KeyModifiers::ALT,
        );
        assert!(!app.should_quit());
        press(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL);
        assert!(app.should_quit());
    }
}
