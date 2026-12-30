//! Taking care of the vault as a whole.

use std::path::Path;

use pm_core::{Error, SecretString, Vault};

use super::{App, Outcome, Screen};
use crate::dialog::{Consent, Dialog};
use crate::form::{Form, FormKind};
use crate::menu::{Menu, MenuAction, Task};
use crate::paths;

impl App {
    pub(super) fn open_menu(&mut self) {
        self.screen = Screen::Menu(Menu::new(self.damaged()));
    }

    /// How many accounts cannot be read.
    pub(super) fn damaged(&self) -> usize {
        let accounts = self.accounts.as_ref();
        accounts.map_or(0, |accounts| accounts.index().damaged().len())
    }

    pub(super) fn handle_menu(&mut self, action: MenuAction) {
        let task = match action {
            MenuAction::None => return,
            MenuAction::Back => {
                self.screen = Screen::Accounts;
                return;
            }
            MenuAction::Start(task) => task,
        };
        let form = match task {
            Task::ChangePassword => Form::change_password(),
            Task::Export => {
                let path = Path::new(&self.vault_path).with_extension("pmexport");
                Form::export(&path.to_string_lossy())
            }
            Task::Import => Form::import(),
            Task::Compact => {
                return self.use_vault("Shrinking the file", |vault| {
                    vault.compact()?;
                    Ok("The file takes no more than it needs".into())
                });
            }
            Task::RemoveDamaged => {
                let mut dialog = Dialog::new(Consent::RemoveDamaged);
                dialog.text = format!("{} in total. {}", self.damaged(), dialog.text);
                self.dialog = Some(dialog);
                return;
            }
        };
        self.screen = Screen::Form(form);
    }

    /// Does what a form about the open vault asks for.
    pub(super) fn submit_task(&mut self) {
        let Screen::Form(form) = &mut self.screen else {
            return;
        };
        // Moved into the thread, so they have to be copied.
        let texts = SecretString::new(form.text(0))
            .and_then(|first| Ok((first, SecretString::new(form.text(1))?)));
        let (first, second) = match texts {
            Ok(texts) => texts,
            Err(error) => return self.show_error(error.to_string()),
        };
        match form.kind {
            FormKind::Unlock | FormKind::Create => {}
            FormKind::ChangePassword if second.expose().is_empty() => {
                self.show_error("Type the new password");
            }
            FormKind::ChangePassword if second.expose() != form.text(2) => {
                form.ask_last_again();
                self.show_error("The passwords are different");
            }
            FormKind::ChangePassword => {
                self.use_vault("Changing the master password", move |vault| {
                    vault.change_password(first.expose(), second.expose(), None)?;
                    Ok("The master password was changed".into())
                });
            }
            FormKind::Export | FormKind::Import => {
                let importing = form.kind == FormKind::Import;
                let Ok(path) = paths::resolve(first.expose()) else {
                    return self.show_error("Type the path of the file");
                };
                if importing {
                    self.use_vault("Importing", move |vault| {
                        let count = vault.import(path, second.expose())?;
                        let plural = if count == 1 { "" } else { "s" };
                        Ok(format!("{count} account{plural} imported"))
                    });
                } else {
                    self.use_vault("Exporting", move |vault| {
                        vault.export(&path)?;
                        Ok(format!("Exported to {}", path.display()))
                    });
                }
            }
        }
    }

    /// Runs a slow operation on the open vault, which returns what to tell
    /// the user.
    fn use_vault(
        &mut self,
        label: &'static str,
        operation: impl FnOnce(&mut Vault) -> Result<String, Error> + Send + 'static,
    ) {
        if let Some(mut vault) = self.vault.take() {
            self.start(label, move || {
                let result = operation(&mut vault);
                Outcome::Used(vault, result)
            });
        }
    }

    /// Takes the vault back after an operation.
    pub(super) fn used(&mut self, vault: Vault, result: Result<String, Error>) {
        self.vault = Some(vault);
        match result {
            Ok(done) => {
                self.screen = Screen::Accounts;
                self.reload();
                self.show_info(done);
            }
            Err(error) => self.failed(&error),
        }
    }

    pub(super) fn remove_damaged(&mut self) {
        let (Some(vault), Some(accounts)) = (&mut self.vault, &self.accounts) else {
            return;
        };
        let damaged = accounts.index().damaged();
        let removed = damaged.iter().try_for_each(|id| match vault.remove(*id) {
            // Another program was faster.
            Err(Error::AccountNotFound) => Ok(()),
            result => result,
        });
        self.screen = Screen::Accounts;
        self.reload();
        match removed {
            Ok(()) => self.show_info("The damaged accounts were removed"),
            Err(error) => self.failed(&error),
        }
    }
}

#[cfg(test)]
mod tests {
    use pm_core::{LockedVault, Vault};
    use ratatui::crossterm::event::KeyCode;

    use crate::testing::{PASSWORD, SIZES, User, add, cheap};

    fn user() -> User {
        User::unlocked(|vault| add(vault, "Bank"))
    }

    /// Chooses the task at a place of the menu.
    fn choose(user: &mut User, place: usize) {
        user.control('o');
        for _ in 0..place {
            user.press(KeyCode::Down);
        }
        user.press(KeyCode::Enter);
    }

    #[test]
    fn changes_the_master_password() {
        let mut user = user();
        choose(&mut user, 0);
        for size in SIZES {
            assert!(user.screen_at(size).contains("Current"));
        }
        user.enter("wrong");
        user.enter("new one");
        user.enter("another");
        user.sees("The passwords are different");
        user.enter("new one");
        user.wait();
        user.sees("Wrong password");
        user.press(KeyCode::Down);
        for _ in 0..5 {
            user.press(KeyCode::Backspace);
        }
        user.enter(PASSWORD);
        user.press(KeyCode::Enter);
        user.press(KeyCode::Enter);
        user.wait();
        user.sees("The master password was changed");
        user.sees("Bank");
        let vault = LockedVault::new(user.vault_path());
        assert!(vault.unlock(PASSWORD).is_err());
        assert!(vault.unlock("new one").is_ok());
    }

    #[test]
    fn locking_during_an_operation_still_tells_how_it_ended() {
        let mut user = user();
        choose(&mut user, 0);
        user.enter(PASSWORD);
        user.enter("new one");
        user.enter("new one");
        user.control('l');
        user.wait();
        user.sees("The vault is locked. The master password was changed");
        user.enter("new one");
        user.wait();
        user.sees("Bank");
    }

    #[test]
    fn exports_and_imports() {
        let mut user = user();
        choose(&mut user, 1);
        user.press(KeyCode::Enter);
        user.wait();
        user.sees("Exported to");
        let export = user.vault_path().with_extension("pmexport");
        assert!(export.exists());
        choose(&mut user, 1);
        user.press(KeyCode::Enter);
        user.wait();
        user.sees("The file already exists");
        user.press(KeyCode::Esc);
        user.press(KeyCode::Esc);

        choose(&mut user, 2);
        user.enter(export.to_str().unwrap());
        user.enter("wrong");
        user.wait();
        user.sees("Wrong password");
        for _ in 0..5 {
            user.press(KeyCode::Backspace);
        }
        user.enter(PASSWORD);
        user.wait();
        user.sees("1 account imported");
        user.sees("2 accounts");
    }

    #[test]
    fn shrinks_the_file() {
        let mut user = user();
        choose(&mut user, 3);
        user.wait();
        user.sees("no more than it needs");
        user.sees("Bank");
    }

    #[test]
    fn removes_damaged_accounts_after_agreeing() {
        let mut user = User::new();
        let mut vault = Vault::create(user.vault_path(), PASSWORD, cheap()).unwrap();
        add(&mut vault, "Bank");
        add(&mut vault, "Broken");
        drop(vault);
        rusqlite::Connection::open(user.vault_path())
            .unwrap()
            .execute_batch("UPDATE accounts SET description = zeroblob(length(description)) WHERE position = 1")
            .unwrap();
        user.enter(user.vault_path().to_str().unwrap());
        user.enter(PASSWORD);
        user.wait();
        user.sees("1 damaged account");
        choose(&mut user, 4);
        user.sees("1 in total");
        user.press(KeyCode::Char('y'));
        user.sees("damaged accounts were removed");
        assert_eq!(user.open_elsewhere().count().unwrap(), 1);
        user.control('o');
        assert!(!user.screen().contains("damaged"));
    }

    #[test]
    fn a_failed_operation_on_the_vault_leaves_it_locked() {
        let mut user = user();
        user.app.use_vault("Failing", |_| panic!("on purpose"));
        user.wait();
        user.sees("Internal error");
        user.enter(PASSWORD);
        user.wait();
        user.sees("Bank");
    }
}
