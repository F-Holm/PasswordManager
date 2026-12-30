//! What the program is showing and how it reacts to keys.

mod editing;
mod upkeep;

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use pm_core::{AccountId, Error, KdfParams, LockedVault, SecretString, Vault};
use ratatui::Frame;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use zeroize::Zeroizing;

use crate::accounts::Accounts;
use crate::clipboard::Clipboard;
use crate::clock::Moment;
use crate::detail::{Detail, DetailAction, HIDE_AFTER};
use crate::dialog::{Consent, Dialog};
use crate::editor::Editor;
use crate::form::{Form, FormAction, FormKind};
use crate::generator::Generator;
use crate::input::Edit;
use crate::last_vault::LastVault;
use crate::menu::Menu;
use crate::mover::Mover;
use crate::page::{self, Hint, Message, hint};
use crate::paths;
use crate::revealed::Revealed;

/// How long an open vault can go without a key.
const LOCK_AFTER: Duration = Duration::from_mins(5);
/// How long before locking to warn about it.
const WARN_BEFORE: Duration = Duration::from_secs(30);
/// How often to look for changes made by other programs.
const REFRESH_EVERY: Duration = Duration::from_secs(2);
/// How long a copied value stays in the clipboard.
const CLEAR_CLIPBOARD_AFTER: Duration = Duration::from_secs(30);

pub(crate) struct App {
    screen: Screen,
    /// Taken by the operation in progress, if it needs it.
    vault: Option<Vault>,
    /// The accounts of the open vault.
    accounts: Option<Accounts>,
    last_refresh: Moment,
    busy: Option<Busy>,
    /// A question over the screen.
    dialog: Option<Dialog>,
    /// Open over the editor that will get the password.
    generator: Option<Generator>,
    message: Option<Message>,
    /// The list of keys, when open, and how far it is scrolled.
    keys: Option<usize>,
    quit: bool,
    /// Path of the vault that is or was open.
    vault_path: String,
    last_activity: Moment,
    /// Time left when the vault is about to lock by itself.
    locking_in: Option<Duration>,
    /// Set when the vault has to be locked once an operation ends.
    lock_when_done: Option<&'static str>,
    /// Whether the terminal may still hold copies of what it showed.
    wipe_requested: bool,
    last_vault: LastVault,
    clipboard: Box<dyn Clipboard>,
    /// What was copied and when, until it is cleared.
    copied: Option<(SecretString, Moment)>,
    pub(crate) kdf_params: KdfParams,
}

enum Screen {
    Form(Form),
    Accounts,
    Detail(Detail),
    Editor(Editor),
    Mover(Mover),
    Menu(Menu),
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
    /// The vault it used, and what to tell the user.
    Used(Vault, Result<String, Error>),
}

impl App {
    /// Starts at the vault given on the command line, or else at the last
    /// one that was opened.
    pub(crate) fn new(
        vault: Option<String>,
        last_vault: LastVault,
        clipboard: Box<dyn Clipboard>,
        now: Moment,
    ) -> Self {
        let path = vault.or_else(|| last_vault.load()).unwrap_or_default();
        Self {
            screen: Screen::Form(Form::unlock(&path)),
            vault: None,
            accounts: None,
            last_refresh: now,
            busy: None,
            dialog: None,
            generator: None,
            message: None,
            keys: None,
            quit: false,
            vault_path: path,
            last_activity: now,
            locking_in: None,
            lock_when_done: None,
            wipe_requested: false,
            last_vault,
            clipboard,
            copied: None,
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
    pub(crate) fn tick(&mut self, now: Moment) {
        self.finish_operation();
        self.watch_inactivity(now);
        match &mut self.screen {
            Screen::Detail(detail) => detail.tick(now),
            // Hiding a value while it is being typed would be in the way.
            Screen::Editor(editor) if now.since(self.last_activity) >= HIDE_AFTER => editor.hide(),
            _ => {}
        }
        if let Some((_, copied)) = &self.copied
            && now.since(*copied) >= CLEAR_CLIPBOARD_AFTER
        {
            self.clear_clipboard();
        }
        if now.since(self.last_refresh) >= REFRESH_EVERY {
            self.last_refresh = now;
            self.refresh();
        }
    }

    /// Whether something was locked since the last time, so the terminal has
    /// to be wiped before drawing on it.
    pub(crate) fn take_wipe_request(&mut self) -> bool {
        std::mem::take(&mut self.wipe_requested)
    }

    pub(crate) fn handle(&mut self, event: Event, now: Moment) {
        let is_input = match &event {
            Event::Key(key) => key.kind != KeyEventKind::Release,
            Event::Paste(_) => true,
            _ => false,
        };
        if !is_input {
            return;
        }
        // The computer may have slept until this very key.
        let locked = self.watch_inactivity(now);
        self.last_activity = now;
        // A key pressed to stay should not do anything else.
        let stays = self.locking_in.take().is_some();
        if locked || stays {
            return;
        }
        match event {
            Event::Key(key) => self.handle_key(key, now),
            Event::Paste(pasted) => self.handle_paste(&Zeroizing::new(pasted)),
            _ => {}
        }
    }

    fn handle_key(&mut self, key: KeyEvent, now: Moment) {
        // Insisting is as good as answering.
        let asks = self.has_unsaved_changes() && self.dialog.is_none();
        match control(key) {
            Some('q' | 'c') if asks => return self.ask(Consent::Quit),
            Some('q' | 'c') => {
                self.quit = true;
                return;
            }
            Some('l') if asks => return self.ask(Consent::Lock),
            Some('l') if self.vault_in_use() => return self.lock("The vault is locked"),
            _ => {}
        }
        if self.busy.is_some() {
            return;
        }
        self.message = None;
        if let Some(dialog) = &self.dialog {
            match key.code {
                KeyCode::Char('y' | 'Y') => {
                    let consent = dialog.consent;
                    self.dialog = None;
                    self.agreed(consent);
                }
                KeyCode::Esc | KeyCode::Char('n' | 'N') => self.dialog = None,
                _ => {}
            }
            return;
        }
        match (control(key), &mut self.keys) {
            (Some('k'), keys) => *keys = if keys.is_some() { None } else { Some(0) },
            (_, Some(scroll)) => match key.code {
                KeyCode::Esc => self.keys = None,
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll = scroll.saturating_add(1),
                _ => {}
            },
            _ => self.handle_screen_key(key, now),
        }
    }

    fn ask(&mut self, consent: Consent) {
        self.message = None;
        self.keys = None;
        self.dialog = Some(Dialog::new(consent));
    }

    fn handle_screen_key(&mut self, key: KeyEvent, now: Moment) {
        if let Some(generator) = &mut self.generator {
            let action = generator.handle(key);
            return self.handle_generator(action);
        }
        match &mut self.screen {
            Screen::Form(form) => {
                let action = form.handle(key);
                self.handle_form(action);
            }
            Screen::Accounts => {
                if let Some(accounts) = &mut self.accounts {
                    if control(key) == Some('n') {
                        self.add_account();
                    } else if control(key) == Some('o') {
                        self.open_menu();
                    } else if key.code == KeyCode::Enter {
                        if let Some(id) = accounts.selected() {
                            self.open_account(id);
                        }
                    } else {
                        let edit = accounts.handle(key);
                        self.typed(edit);
                    }
                }
            }
            Screen::Detail(detail) => match detail.handle(key, now) {
                DetailAction::None => {}
                DetailAction::Back => self.screen = Screen::Accounts,
                DetailAction::Copy => self.copy(now),
                DetailAction::Edit => self.edit_account(),
                DetailAction::Move => self.start_moving(),
                DetailAction::Delete => self.ask_to_delete(),
            },
            Screen::Editor(editor) => {
                let action = editor.handle(key);
                self.handle_editor(action);
            }
            Screen::Menu(menu) => {
                let action = menu.handle(key);
                self.handle_menu(action);
            }
            Screen::Mover(mover) => {
                if let Some(accounts) = &self.accounts {
                    let action = mover.handle(key, accounts.index());
                    self.handle_mover(action);
                }
            }
        }
    }

    fn handle_paste(&mut self, pasted: &str) {
        let covered = self.keys.is_some() || self.dialog.is_some() || self.generator.is_some();
        if self.busy.is_some() || covered {
            return;
        }
        self.message = None;
        match &mut self.screen {
            Screen::Form(form) => {
                let action = form.paste(pasted);
                self.handle_form(action);
            }
            Screen::Accounts => {
                if let Some(accounts) = &mut self.accounts {
                    let edit = accounts.paste(pasted);
                    self.typed(edit);
                }
            }
            Screen::Editor(editor) => {
                let action = editor.paste(pasted);
                self.handle_editor(action);
            }
            Screen::Detail(_) | Screen::Mover(_) | Screen::Menu(_) => {}
        }
    }

    fn open_account(&mut self, id: AccountId) {
        let Some(vault) = &mut self.vault else {
            return;
        };
        match vault.get(id) {
            Ok(record) => self.screen = Screen::Detail(Detail::new(record)),
            Err(error) => self.failed(&error),
        }
    }

    /// Copies the selected value, for a while.
    fn copy(&mut self, now: Moment) {
        let Screen::Detail(detail) = &self.screen else {
            return;
        };
        let Some(field) = detail.field().filter(|field| !field.value.is_empty()) else {
            return self.show_error("There is nothing to copy");
        };
        let copied = SecretString::new(field.value)
            .map_err(|error| error.to_string())
            .and_then(|value| self.clipboard.copy(value.expose()).map(|()| value));
        match copied {
            Ok(value) => {
                self.copied = Some((value, now));
                let seconds = CLEAR_CLIPBOARD_AFTER.as_secs();
                self.show_info(format!("Copied. It will be cleared in {seconds} s"));
            }
            Err(error) => self.show_error(format!("It could not be copied: {error}")),
        }
    }

    /// Clears the clipboard, unless something else was copied since.
    fn clear_clipboard(&mut self) {
        if let Some((value, _)) = &self.copied
            && self.clipboard.clear(value.expose())
        {
            self.copied = None;
        }
    }

    fn typed(&mut self, edit: Edit) {
        if edit == Edit::Rejected {
            self.show_error("That text does not fit here");
        }
    }

    fn handle_form(&mut self, action: FormAction) {
        match action {
            FormAction::None => {}
            FormAction::Reject => self.typed(Edit::Rejected),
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
            FormKind::ChangePassword | FormKind::Export | FormKind::Import => self.open_menu(),
        }
    }

    fn submit_form(&mut self) {
        let Screen::Form(form) = &mut self.screen else {
            return;
        };
        if !matches!(form.kind, FormKind::Unlock | FormKind::Create) {
            return self.submit_task();
        }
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
            _ => {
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

    /// Whether a vault is open or an operation is using it.
    fn vault_in_use(&self) -> bool {
        self.vault.is_some() || self.busy.is_some()
    }

    /// Locks after too long without a key, and says whether it did.
    fn watch_inactivity(&mut self, now: Moment) -> bool {
        let idle = now.since(self.last_activity);
        let left = LOCK_AFTER.saturating_sub(idle);
        if left.is_zero() {
            self.last_activity = now;
            if self.vault_in_use() {
                self.lock("Locked after 5 minutes without use");
            } else {
                // Whatever was typed of the password is wiped too.
                self.forget(None);
            }
            return true;
        }
        self.locking_in = (left <= WARN_BEFORE && self.vault_in_use()).then_some(left);
        false
    }

    /// Wipes everything that came out of the vault, or does so as soon as
    /// the operation in progress ends.
    fn lock(&mut self, reason: &'static str) {
        self.clear_clipboard();
        if self.busy.is_some() {
            self.lock_when_done = Some(reason);
        } else {
            self.forget(Some(Message::Info(reason.into())));
        }
    }

    /// Goes back to asking for the password, without keeping any secret.
    fn forget(&mut self, message: Option<Message>) {
        let path = match &self.screen {
            Screen::Form(form) if matches!(form.kind, FormKind::Unlock | FormKind::Create) => {
                form.text(0)
            }
            _ => &self.vault_path,
        };
        self.screen = Screen::Form(Form::unlock(path));
        self.vault = None;
        self.accounts = None;
        self.dialog = None;
        self.generator = None;
        self.keys = None;
        self.message = message;
        self.locking_in = None;
        self.wipe_requested = true;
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
        if let Some(reason) = self.lock_when_done.take() {
            self.lock(reason);
            // Nobody should have to guess which password the vault has now.
            if let Some(Outcome::Used(_, result)) = outcome {
                let ending = result.unwrap_or_else(|error| sentence(&error));
                self.show_info(format!("{reason}. {ending}"));
            }
            return;
        }
        match outcome {
            // The vault went down with the operation, if it had it.
            None => self.forget(Some(Message::Error(
                "Internal error; the operation did not finish".into(),
            ))),
            Some(Outcome::Used(vault, result)) => self.used(vault, result),
            Some(Outcome::Opened(Ok(vault))) => self.opened(vault),
            Some(Outcome::Opened(Err(error))) => self.show_error(sentence(&error)),
        }
    }

    /// Loads the list again if another program changed the vault.
    fn refresh(&mut self) {
        let Some(vault) = &mut self.vault else {
            return;
        };
        match vault.has_external_changes() {
            Ok(false) => {}
            Ok(true) => self.reload(),
            Err(error) => self.failed(&error),
        }
    }

    /// Loads the list of accounts.
    fn reload(&mut self) {
        let Some(vault) = &mut self.vault else {
            return;
        };
        match vault.index() {
            Ok(index) => match &mut self.accounts {
                Some(accounts) => accounts.update(index),
                None => self.accounts = Some(Accounts::new(index)),
            },
            Err(error) => return self.failed(&error),
        }
        self.reload_open_account();
    }

    /// Keeps the account on the screen up to date.
    fn reload_open_account(&mut self) {
        let (Screen::Detail(detail), Some(accounts)) = (&self.screen, &self.accounts) else {
            return;
        };
        let (id, revision) = (detail.record().id, detail.record().revision);
        let current = accounts.index().entries().find(|entry| entry.id == id);
        match current.map(|entry| entry.revision) {
            Some(current) if current == revision => {}
            Some(_) => {
                self.open_account(id);
                self.show_info("Another program changed this account");
            }
            None => {
                self.screen = Screen::Accounts;
                self.show_error("Another program removed the account");
            }
        }
    }

    /// Reports that an operation on the open vault failed.
    fn failed(&mut self, error: &Error) {
        if matches!(error, Error::Locked) {
            self.lock("The master password was changed. Unlock the vault again");
        } else {
            self.show_error(sentence(error));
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
        self.vault_path = vault.path().to_string_lossy().into_owned();
        self.vault = Some(vault);
        self.screen = Screen::Accounts;
        self.reload();
        let damaged = self
            .accounts
            .as_ref()
            .map_or(0, |accounts| accounts.index().damaged().len());
        if damaged > 0 {
            let plural = if damaged == 1 { "" } else { "s" };
            self.show_error(format!("{damaged} damaged account{plural} cannot be read"));
        }
    }

    /// Draws the screen, except for the secret it returns. That has to be
    /// written over the frame.
    pub(crate) fn render(&mut self, frame: &mut Frame<'_>) -> Option<Revealed> {
        let warning = self.locking_in.map(|left| {
            let seconds = left.as_secs().max(1);
            Message::Error(format!("Locking in {seconds} s. Press any key to stay."))
        });
        let message = warning.as_ref().or(self.message.as_ref());
        if let Some(busy) = &self.busy {
            draw_busy(frame, busy, warning.as_ref(), self.lock_when_done.is_some());
            return None;
        }
        let hints = self.hints();
        if let Some(scroll) = &mut self.keys {
            draw_keys(frame, hints, scroll, message);
            return None;
        }
        if let Some(dialog) = &self.dialog {
            let body = page::draw(frame, dialog.title, message, dialog.hints())?;
            page::draw_text(frame, body, &dialog.text);
            return None;
        }
        if let Some(generator) = &self.generator {
            let body = page::draw(frame, "Generate a password", message, hints)?;
            return generator.draw(frame, body);
        }
        let title = self.title();
        let body = page::draw(frame, &title, message, hints)?;
        match &mut self.screen {
            Screen::Detail(detail) => return detail.draw(frame, body),
            Screen::Editor(editor) => return editor.draw(frame, body),
            Screen::Menu(menu) => menu.draw(frame, body),
            Screen::Mover(mover) => {
                if let Some(accounts) = &self.accounts {
                    mover.draw(frame, body, accounts.index());
                }
            }
            Screen::Form(form) => form.draw(frame, body),
            Screen::Accounts => {
                if let Some(accounts) = &mut self.accounts {
                    accounts.draw(frame, body);
                }
            }
        }
        None
    }

    fn title(&self) -> String {
        match &self.screen {
            Screen::Detail(detail) => detail.record().account.description().to_owned(),
            Screen::Editor(editor) if editor.target().is_some() => "Edit account".into(),
            Screen::Editor(_) => "New account".into(),
            Screen::Mover(_) => "Move account".into(),
            Screen::Menu(_) => "Vault options".into(),
            Screen::Form(form) => match form.kind {
                FormKind::Unlock => "Password manager".into(),
                FormKind::Create => "Create a vault".into(),
                FormKind::ChangePassword => "Change the master password".into(),
                FormKind::Export => "Export a copy".into(),
                FormKind::Import => "Import accounts".into(),
            },
            Screen::Accounts => {
                let summary = self.accounts.as_ref().map(Accounts::summary);
                let vault = name(Path::new(&self.vault_path));
                format!("{vault} - {}", summary.unwrap_or_default())
            }
        }
    }

    fn hints(&self) -> &'static [Hint] {
        const REVEALED: &[Hint] = &[
            hint("Enter", "Hide"),
            hint("C", "Copy"),
            hint("E", "Edit"),
            hint("Esc", "Back"),
            hint("↑↓", "Choose"),
            hint("PgUp/PgDn", "Scroll"),
            hint("M", "Move"),
            hint("D", "Delete"),
            hint("Ctrl+L", "Lock"),
            hint("Ctrl+Q", "Quit"),
        ];
        const HIDDEN: &[Hint] = &[
            hint("Enter", "Show"),
            hint("C", "Copy"),
            hint("E", "Edit"),
            hint("Esc", "Back"),
            hint("↑↓", "Choose"),
            hint("M", "Move"),
            hint("D", "Delete"),
            hint("Ctrl+L", "Lock"),
            hint("Ctrl+Q", "Quit"),
        ];
        const GENERATOR: &[Hint] = &[
            hint("Enter", "Use it"),
            hint("Esc", "Back"),
            hint("Ctrl+G", "Another"),
            hint("↑↓", "Choose"),
            hint("←→", "Change length"),
            hint("Space", "Turn on or off"),
        ];
        const MENU: &[Hint] = &[
            hint("Enter", "Choose"),
            hint("Esc", "Back"),
            hint("↑↓", "Move"),
            hint("Ctrl+L", "Lock"),
            hint("Ctrl+Q", "Quit"),
        ];
        const MOVER: &[Hint] = &[
            hint("Enter", "Place here"),
            hint("Esc", "Cancel"),
            hint("↑↓", "Move"),
            hint("Ctrl+L", "Lock"),
            hint("Ctrl+Q", "Quit"),
        ];
        if self.generator.is_some() {
            return GENERATOR;
        }
        match &self.screen {
            Screen::Editor(editor) if editor.is_revealed() => EDITOR_REVEALED,
            Screen::Editor(_) => EDITOR,
            Screen::Mover(_) => MOVER,
            Screen::Menu(_) => MENU,
            Screen::Detail(detail) if detail.is_revealed() => REVEALED,
            Screen::Detail(_) => HIDDEN,
            Screen::Form(form) => match form.kind {
                FormKind::ChangePassword => TASK_CHANGE,
                FormKind::Export => TASK_EXPORT,
                FormKind::Import => TASK_IMPORT,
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
            Screen::Accounts => {
                const {
                    &[
                        hint("Enter", "Open"),
                        hint("Ctrl+N", "New account"),
                        hint("Ctrl+O", "Vault options"),
                        hint("Esc", "Clear search"),
                        hint("↑↓", "Choose"),
                        hint("Ctrl+L", "Lock"),
                        hint("Ctrl+Q", "Quit"),
                    ]
                }
            }
        }
    }
}

const TASK_CHANGE: &[Hint] = &task_hints("Change it");
const TASK_EXPORT: &[Hint] = &task_hints("Export");
const TASK_IMPORT: &[Hint] = &task_hints("Import");

const fn task_hints(action: &'static str) -> [Hint; 5] {
    [
        hint("Enter", action),
        hint("Esc", "Back"),
        hint("Tab", "Next field"),
        hint("Ctrl+L", "Lock"),
        hint("Ctrl+Q", "Quit"),
    ]
}

const EDITOR: &[Hint] = &editor_hints("Show");
const EDITOR_REVEALED: &[Hint] = &editor_hints("Hide");

const fn editor_hints(reveal: &'static str) -> [Hint; 10] {
    [
        hint("Ctrl+S", "Save"),
        hint("Esc", "Cancel"),
        hint("Tab", "Next"),
        hint("Ctrl+R", reveal),
        hint("Ctrl+G", "Generate"),
        hint("Ctrl+N", "Add field"),
        hint("Ctrl+D", "Remove field"),
        hint("Ctrl+T", "Change type"),
        hint("Ctrl+L", "Lock"),
        hint("Ctrl+Q", "Quit"),
    ]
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

fn draw_busy(frame: &mut Frame<'_>, busy: &Busy, warning: Option<&Message>, locking: bool) {
    const FRAMES: [char; 4] = ['|', '/', '-', '\\'];
    const HINTS: &[Hint] = &[
        hint("Ctrl+L", "Lock when done"),
        hint("Ctrl+Q", "Quit when done"),
    ];
    if let Some(body) = page::draw(frame, "Please wait", warning, HINTS) {
        let then = if locking {
            "\nIt will lock when done."
        } else {
            ""
        };
        let step = busy.started.elapsed().as_millis() / 150 % 4;
        let spinner = FRAMES.iter().zip(0..).find(|(_, index)| *index == step);
        let spinner = spinner.map_or(' ', |(spinner, _)| *spinner);
        page::draw_text(frame, body, &format!("{spinner} {}…{then}", busy.label));
    }
}

impl Drop for App {
    /// However the program ends, the clipboard does not outlive it.
    fn drop(&mut self) {
        self.clear_clipboard();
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
fn draw_keys(frame: &mut Frame<'_>, hints: &[Hint], scroll: &mut usize, message: Option<&Message>) {
    const HINTS: &[Hint] = &[hint("↑↓", "Scroll"), hint("Esc", "Back")];
    let Some(body) = page::draw(frame, "Keys", message, HINTS) else {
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

    impl App {
        pub(crate) fn accounts(&self) -> &Accounts {
            self.accounts.as_ref().unwrap()
        }
    }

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

    #[test]
    fn locking_forgets_everything_but_the_path() {
        let mut user = User::unlocked(|_| {});
        user.control('l');
        assert!(user.app.vault.is_none());
        assert!(user.app.take_wipe_request());
        user.sees("The vault is locked");
        user.enter(PASSWORD);
        user.wait();
        assert!(user.app.vault.is_some());
    }

    #[test]
    fn locks_after_five_minutes_without_keys() {
        let mut user = User::unlocked(|_| {});
        user.idle(Duration::from_secs(269));
        assert!(user.app.locking_in.is_none());
        user.idle(Duration::from_secs(10));
        for size in SIZES {
            assert!(user.screen_at(size).contains("Locking in 21 s"));
        }
        user.idle(Duration::from_secs(21));
        assert!(user.app.vault.is_none());
        user.sees("Locked after 5 minutes");
    }

    #[test]
    fn a_key_during_the_warning_only_keeps_it_open() {
        let mut user = User::unlocked(|_| {});
        user.idle(Duration::from_secs(280));
        user.control('q');
        assert!(!user.app.should_quit());
        user.idle(Duration::from_secs(200));
        assert!(user.app.vault.is_some());
        assert!(user.app.locking_in.is_none());
    }

    #[test]
    fn sleeping_counts_as_inactivity() {
        let mut user = User::unlocked(|_| {});
        user.now.wall += Duration::from_hours(1);
        // The key that wakes it up arrives before anything else.
        user.control('k');
        assert!(user.app.vault.is_none());
        assert!(user.app.keys.is_none());
    }

    #[test]
    fn setting_the_clock_back_does_not_postpone_locking() {
        let mut user = User::unlocked(|_| {});
        user.now.wall -= Duration::from_hours(1);
        user.idle(LOCK_AFTER);
        assert!(user.app.vault.is_none());
    }

    #[test]
    fn a_password_left_half_typed_is_forgotten() {
        let mut user = User::new();
        user.enter("a.vault");
        user.type_text(PASSWORD);
        user.idle(LOCK_AFTER);
        let screen = user.screen();
        assert!(
            !screen.contains('•') && screen.contains("a.vault"),
            "{screen}"
        );
    }

    #[test]
    fn an_operation_ends_before_the_vault_locks() {
        let mut user = User::unlocked(|_| {});
        user.control('l');
        user.enter(PASSWORD);
        user.control('l');
        user.wait();
        assert!(user.app.vault.is_none());
        user.sees("The vault is locked");
    }
}
