//! Driving the interface in tests as a user would.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use pm_core::{Account, FieldKind, KdfParams, LockedVault, Vault};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use crate::app::App;
use crate::clipboard::Clipboard;
use crate::clock::Moment;
use crate::last_vault::LastVault;

pub(crate) const PASSWORD: &str = "correct horse";

/// Every size that the screens are tested at.
pub(crate) const SIZES: [(u16, u16); 4] = [(30, 8), (40, 12), (80, 24), (200, 60)];

/// The cheapest costs, to keep the tests fast.
pub(crate) fn cheap() -> KdfParams {
    KdfParams::new(8, 1, 1).unwrap()
}

/// A clipboard of its own for every test.
#[derive(Clone, Default)]
struct FakeClipboard(Rc<RefCell<String>>);

impl Clipboard for FakeClipboard {
    fn copy(&mut self, text: &str) -> Result<(), String> {
        self.0.replace(text.to_owned());
        Ok(())
    }

    fn clear(&mut self, text: &str) -> bool {
        if *self.0.borrow() == text {
            self.0.take();
        }
        true
    }
}

/// Adds an account with a password.
pub(crate) fn add(vault: &mut Vault, description: &str) {
    let account = Account::builder(description)
        .field(FieldKind::TEXT, "Username", "someone")
        .field(FieldKind::TEXT, "Password", "hunter2")
        .build()
        .unwrap();
    vault.add(&account).unwrap();
}

pub(crate) struct User {
    pub(crate) app: App,
    pub(crate) directory: TempDir,
    pub(crate) now: Moment,
    clipboard: FakeClipboard,
}

impl User {
    /// Starts the program where no vault exists yet.
    pub(crate) fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let now = Moment::now();
        let clipboard = FakeClipboard::default();
        let mut user = Self {
            app: App::new(
                None,
                LastVault::in_directory(directory.path()),
                Box::new(clipboard.clone()),
                now,
            ),
            directory,
            now,
            clipboard,
        };
        user.restart();
        user
    }

    pub(crate) fn restart(&mut self) {
        let last = LastVault::in_directory(self.directory.path());
        self.app = App::new(None, last, Box::new(self.clipboard.clone()), self.now);
        self.app.kdf_params = cheap();
    }

    pub(crate) fn vault_path(&self) -> PathBuf {
        self.directory.path().join("test.vault")
    }

    /// Starts the program with a vault already open.
    pub(crate) fn unlocked(fill: impl FnOnce(&mut Vault)) -> Self {
        let mut user = Self::new();
        let mut vault = Vault::create(user.vault_path(), PASSWORD, cheap()).unwrap();
        fill(&mut vault);
        drop(vault);
        user.enter(user.vault_path().to_str().unwrap());
        user.enter(PASSWORD);
        user.wait();
        user
    }

    /// Opens the vault as another program would.
    pub(crate) fn open_elsewhere(&self) -> Vault {
        LockedVault::new(self.vault_path())
            .unlock(PASSWORD)
            .unwrap()
    }

    pub(crate) fn press(&mut self, code: KeyCode) {
        self.app.handle(Event::Key(KeyEvent::from(code)), self.now);
    }

    pub(crate) fn control(&mut self, letter: char) {
        let key = KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL);
        self.app.handle(Event::Key(key), self.now);
    }

    pub(crate) fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.press(KeyCode::Char(c));
        }
    }

    pub(crate) fn enter(&mut self, text: &str) {
        self.type_text(text);
        self.press(KeyCode::Enter);
    }

    /// Lets time pass without touching a key.
    pub(crate) fn idle(&mut self, time: Duration) {
        self.now.steady += time;
        self.now.wall += time;
        self.app.tick(self.now);
    }

    /// Waits for the operation in progress.
    pub(crate) fn wait(&mut self) {
        for _ in 0..3000 {
            self.app.tick(self.now);
            if !self.app.is_busy() {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("the operation never ended");
    }

    fn render(&mut self, (width, height): (u16, u16)) -> (String, Option<String>) {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut revealed = None;
        terminal
            .draw(|frame| revealed = self.app.render(frame))
            .unwrap();
        let revealed = revealed.map(|it| String::from_utf8(it.bytes().to_vec()).unwrap());
        (terminal.backend().to_string(), revealed)
    }

    /// What the terminal library shows.
    pub(crate) fn screen_at(&mut self, size: (u16, u16)) -> String {
        self.render(size).0
    }

    /// The secret written over it.
    pub(crate) fn revealed_at(&mut self, size: (u16, u16)) -> Option<String> {
        self.render(size).1
    }

    pub(crate) fn revealed(&mut self) -> Option<String> {
        self.revealed_at((80, 24))
    }

    pub(crate) fn clipboard(&self) -> String {
        self.clipboard.0.borrow().clone()
    }

    pub(crate) fn set_clipboard(&self, text: &str) {
        self.clipboard.0.replace(text.to_owned());
    }

    pub(crate) fn screen(&mut self) -> String {
        self.screen_at((80, 24))
    }

    /// Checks that a text is on the screen.
    #[track_caller]
    pub(crate) fn sees(&mut self, text: &str) {
        let screen = self.screen();
        assert!(screen.contains(text), "{text:?} is not in\n{screen}");
    }
}
