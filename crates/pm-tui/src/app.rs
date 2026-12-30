//! What the program is showing and how it reacts to keys.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::Instant;

use pm_core::{Error, KdfParams, LockedVault, SecretString, Vault};
use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use zeroize::Zeroizing;

use crate::form::{Form, FormAction, FormKind};
use crate::last_vault::LastVault;
use crate::page::{self, Hint, Message, hint};
use crate::paths;

pub(crate) struct App {
    screen: Screen,
    /// Taken by the operation in progress, if it needs it.
    vault: Option<Vault>,
    busy: Option<Busy>,
    message: Option<Message>,
    /// The list of keys, when open, and how far it is scrolled.
    keys: Option<usize>,
    quit: bool,
    last_vault: LastVault,
    pub(crate) kdf_params: KdfParams,
}

enum Screen {
    Form(Form),
    Accounts,
}

/// A slow operation that runs on another thread.
struct Busy {
    label: &'static str,
    started: Instant,
    outcome: Receiver<Outcome>,
}

/// How a slow operation ended.
enum Outcome {
    Opened(Result<Vault, Error>),
}

impl App {
    /// Starts at the vault given on the command line, or else at the last
    /// one that was opened.
    pub(crate) fn new(vault: Option<String>, last_vault: LastVault) -> Self {
        let path = vault.or_else(|| last_vault.load()).unwrap_or_default();
        Self {
            screen: Screen::Form(Form::unlock(&path)),
            vault: None,
            busy: None,
            message: None,
            keys: None,
            quit: false,
            last_vault,
            kdf_params: KdfParams::default(),
        }
    }

    pub(crate) fn show_error(&mut self, text: impl Into<String>) {
        self.message = Some(Message::Error(text.into()));
    }

    fn show_info(&mut self, text: impl Into<String>) {
        self.message = Some(Message::Info(text.into()));
    }

    /// Quitting waits for the operation in progress, which may be writing.
    pub(crate) fn should_quit(&self) -> bool {
        self.quit && self.busy.is_none()
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    /// Does whatever does not depend on a key. Call it often.
    pub(crate) fn tick(&mut self) {
        self.finish_operation();
    }

    pub(crate) fn handle(&mut self, event: Event) {
        match event {
            // Some terminals also report when a key is released.
            Event::Key(key) if key.kind != KeyEventKind::Release => self.handle_key(key),
            Event::Paste(pasted) => self.handle_paste(&Zeroizing::new(pasted)),
            _ => {}
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        if let Some('q' | 'c') = control(key) {
            self.quit = true;
            return;
        }
        if self.busy.is_some() {
            return;
        }
        self.message = None;
        match (control(key), &mut self.keys) {
            (Some('k'), keys) => *keys = if keys.is_some() { None } else { Some(0) },
            (_, Some(scroll)) => match key.code {
                KeyCode::Esc => self.keys = None,
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll = scroll.saturating_add(1),
                _ => {}
            },
            _ => self.handle_screen_key(key),
        }
    }

    fn handle_screen_key(&mut self, key: KeyEvent) {
        match &mut self.screen {
            Screen::Form(form) => {
                let action = form.handle(key);
                self.handle_form(action);
            }
            Screen::Accounts => {}
        }
    }

    fn handle_paste(&mut self, pasted: &str) {
        if self.busy.is_some() || self.keys.is_some() {
            return;
        }
        self.message = None;
        match &mut self.screen {
            Screen::Form(form) => {
                let action = form.paste(pasted);
                self.handle_form(action);
            }
            Screen::Accounts => {}
        }
    }

    fn handle_form(&mut self, action: FormAction) {
        match action {
            FormAction::None => {}
            FormAction::Reject => self.show_error("That text does not fit here"),
            FormAction::Cancel => self.cancel_form(),
            FormAction::Submit => self.submit_form(),
        }
    }

    fn cancel_form(&mut self) {
        let Screen::Form(form) = &self.screen else {
            return;
        };
        match form.kind {
            FormKind::Unlock => {}
            FormKind::Create => self.screen = Screen::Form(Form::unlock(form.text(0))),
        }
    }

    fn submit_form(&mut self) {
        let Screen::Form(form) = &mut self.screen else {
            return;
        };
        let Ok(path) = paths::resolve(form.text(0)) else {
            return self.show_error("Type the path of the vault");
        };
        if form.text(1).is_empty() {
            return self.show_error("Type the password");
        }
        let password = match SecretString::new(form.text(1)) {
            Ok(password) => password,
            Err(error) => return self.show_error(error.to_string()),
        };
        match form.kind {
            FormKind::Unlock if path.try_exists().is_ok_and(|exists| !exists) => {
                let form = Form::create(form.text(0), form.text(1));
                self.screen = Screen::Form(form);
            }
            FormKind::Unlock => {
                form.ask_last_again();
                self.start("Unlocking the vault", move || {
                    Outcome::Opened(LockedVault::new(path).unlock(password.expose()))
                });
            }
            FormKind::Create if form.text(1) != form.text(2) => {
                form.ask_last_again();
                self.show_error("The passwords are different");
            }
            FormKind::Create => {
                let kdf_params = self.kdf_params;
                self.start("Creating the vault", move || {
                    Outcome::Opened(Vault::create(path, password.expose(), kdf_params))
                });
            }
        }
    }

    /// Runs a slow operation without freezing the interface.
    fn start(&mut self, label: &'static str, operation: impl FnOnce() -> Outcome + Send + 'static) {
        let (sender, outcome) = mpsc::channel();
        let thread = thread::Builder::new().spawn(move || {
            // If the interface is gone, so is the interest in the outcome.
            let _ = sender.send(operation());
        });
        match thread {
            Ok(_) => {
                self.busy = Some(Busy {
                    label,
                    started: Instant::now(),
                    outcome,
                });
            }
            Err(error) => self.show_error(error.to_string()),
        }
    }

    fn finish_operation(&mut self) {
        let Some(busy) = &self.busy else {
            return;
        };
        let outcome = match busy.outcome.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
            Ok(outcome) => Some(outcome),
        };
        self.busy = None;
        match outcome {
            None => self.show_error("Internal error; the operation did not finish"),
            Some(Outcome::Opened(Ok(vault))) => self.opened(vault),
            Some(Outcome::Opened(Err(error))) => self.show_error(sentence(&error)),
        }
    }

    fn opened(&mut self, vault: Vault) {
        if let Screen::Form(Form {
            kind: FormKind::Create,
            ..
        }) = self.screen
        {
            self.show_info("The vault was created");
        }
        if let Err(error) = self.last_vault.save(vault.path()) {
            self.show_error(format!("This vault will not be remembered: {error}"));
        }
        self.vault = Some(vault);
        self.screen = Screen::Accounts;
    }

    pub(crate) fn render(&mut self, frame: &mut Frame<'_>) {
        if let Some(busy) = &self.busy {
            draw_busy(frame, busy);
            return;
        }
        let hints = self.hints();
        if let Some(scroll) = &mut self.keys {
            draw_keys(frame, hints, scroll);
            return;
        }
        let title = self.title();
        let Some(body) = page::draw(frame, &title, self.message.as_ref(), hints) else {
            return;
        };
        match &self.screen {
            Screen::Form(form) => form.draw(frame, body),
            Screen::Accounts => page::draw_text(frame, body, "The vault is open."),
        }
    }

    fn title(&self) -> String {
        match &self.screen {
            Screen::Form(form) => match form.kind {
                FormKind::Unlock => "Password manager".into(),
                FormKind::Create => "Create a vault".into(),
            },
            Screen::Accounts => self
                .vault
                .as_ref()
                .map_or_else(String::new, |vault| name(vault.path())),
        }
    }

    fn hints(&self) -> &'static [Hint] {
        match &self.screen {
            Screen::Form(form) => match form.kind {
                FormKind::Unlock => {
                    const {
                        &[
                            hint("Enter", "Unlock"),
                            hint("Tab", "Next field"),
                            hint("Ctrl+Q", "Quit"),
                        ]
                    }
                }
                FormKind::Create => {
                    const {
                        &[
                            hint("Enter", "Create"),
                            hint("Esc", "Back"),
                            hint("Tab", "Next field"),
                            hint("Ctrl+Q", "Quit"),
                        ]
                    }
                }
            },
            Screen::Accounts => const { &[hint("Ctrl+Q", "Quit")] },
        }
    }
}

/// The name of a file, for a title.
fn name(path: &Path) -> String {
    path.file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned())
}

/// An error of the core as a sentence.
fn sentence(error: &Error) -> String {
    let text = error.to_string();
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn draw_busy(frame: &mut Frame<'_>, busy: &Busy) {
    const FRAMES: [char; 4] = ['|', '/', '-', '\\'];
    const HINTS: &[Hint] = &[hint("Ctrl+Q", "Quit when done")];
    if let Some(body) = page::draw(frame, "Please wait", None, HINTS) {
        let step = busy.started.elapsed().as_millis() / 150 % 4;
        let spinner = FRAMES.iter().zip(0..).find(|(_, index)| *index == step);
        let spinner = spinner.map_or(' ', |(spinner, _)| *spinner);
        page::draw_text(frame, body, &format!("{spinner} {}…", busy.label));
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
    use crate::testing::{PASSWORD, SIZES, User};

    #[test]
    fn only_the_control_key_makes_a_command() {
        let mut user = User::new();
        user.press(KeyCode::Char('q'));
        assert!(!user.app.should_quit());
        user.control('q');
        assert!(user.app.should_quit());
    }

    #[test]
    fn creates_a_vault_and_offers_it_the_next_time() {
        let mut user = User::new();
        let path = user.vault_path();
        user.enter(path.to_str().unwrap());
        user.enter(PASSWORD);
        user.sees("Repeat it");
        assert!(!path.exists());
        user.enter("something else");
        user.sees("The passwords are different");
        user.enter(PASSWORD);
        user.wait();
        user.sees("The vault was created");
        user.sees("test.vault");

        user.restart();
        user.enter("wrong");
        user.wait();
        user.sees("Wrong password");
        user.enter(PASSWORD);
        user.wait();
        user.sees("test.vault");
        assert!(user.app.vault.is_some());
    }

    #[test]
    fn passwords_are_never_on_the_screen() {
        let mut user = User::new();
        user.enter("new.vault");
        user.type_text(PASSWORD);
        for size in SIZES {
            let screen = user.screen_at(size);
            assert!(!screen.contains(PASSWORD), "{screen}");
            assert!(screen.contains("•••"), "{screen}");
            assert!(screen.contains("new.vault"), "{screen}");
        }
    }

    #[test]
    fn a_file_that_is_no_vault_is_left_alone() {
        let mut user = User::new();
        std::fs::write(user.vault_path(), "notes").unwrap();
        user.enter(user.vault_path().to_str().unwrap());
        user.enter(PASSWORD);
        user.wait();
        user.sees("not a vault");
        assert_eq!(std::fs::read(user.vault_path()).unwrap(), b"notes");
    }

    #[test]
    fn a_missing_path_or_password_is_asked_for() {
        let mut user = User::new();
        user.press(KeyCode::Enter);
        user.press(KeyCode::Enter);
        user.sees("Type the path");
        user.press(KeyCode::Up);
        user.enter("a.vault");
        user.press(KeyCode::Enter);
        user.sees("Type the password");
    }

    #[test]
    fn an_operation_that_panics_does_not_block_the_program() {
        let mut user = User::unlocked(|_| {});
        user.app.start("Failing", || panic!("on purpose"));
        user.control('q');
        assert!(!user.app.should_quit());
        user.sees("Failing");
        user.wait();
        assert!(user.app.should_quit());
        user.sees("Internal error");
    }
}
