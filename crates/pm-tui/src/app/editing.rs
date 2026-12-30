//! Adding, changing, moving and deleting accounts.

use pm_core::{AccountId, Error};

use super::{App, Screen};
use crate::accounts::Accounts;
use crate::dialog::{Consent, Dialog};
use crate::editor::{Editor, EditorAction};
use crate::generator::{Generator, GeneratorAction};
use crate::input::Edit;
use crate::mover::{Mover, MoverAction};

impl App {
    pub(super) fn add_account(&mut self) {
        self.screen = Screen::Editor(Editor::blank());
    }

    /// Edits the account on the screen.
    pub(super) fn edit_account(&mut self) {
        if let Screen::Detail(detail) = &self.screen {
            self.screen = Screen::Editor(Editor::of(detail.record()));
        }
    }

    pub(super) fn handle_editor(&mut self, action: EditorAction) {
        let Screen::Editor(editor) = &mut self.screen else {
            return;
        };
        match action {
            EditorAction::None => {}
            EditorAction::Reject => self.typed(Edit::Rejected),
            EditorAction::ChooseField => self.show_error("Choose a field first"),
            EditorAction::Cancel if editor.is_changed() => {
                self.dialog = Some(Dialog::new(Consent::Discard));
            }
            EditorAction::Cancel => self.leave_editor(),
            EditorAction::Save if !editor.has_description() => {
                self.show_error("Type a description to find the account by");
            }
            EditorAction::Save => self.save(false),
            EditorAction::Generate => {
                editor.hide();
                self.generator = Some(Generator::new());
            }
        }
    }

    /// Goes back to the account that was being edited, or to the list.
    fn leave_editor(&mut self) {
        let Screen::Editor(editor) = &self.screen else {
            return;
        };
        let target = editor.target();
        self.screen = Screen::Accounts;
        if let Some((id, _)) = target {
            self.open_account(id);
        }
    }

    /// Saves the account being edited, over the changes of other programs
    /// only if `overwrite`.
    fn save(&mut self, overwrite: bool) {
        let (Screen::Editor(editor), Some(vault)) = (&self.screen, &mut self.vault) else {
            return;
        };
        let target = editor.target();
        let saved = editor
            .account()
            .map_err(Error::from)
            .and_then(|account| match target {
                None => vault.add(&account),
                Some((id, _)) if overwrite => vault.overwrite(id, &account).map(|_| id),
                Some((id, revision)) => vault.edit(id, revision, &account).map(|_| id),
            });
        match saved {
            Ok(id) => {
                self.screen = Screen::Accounts;
                self.reload();
                if let Some(accounts) = &mut self.accounts {
                    accounts.select_account(id);
                }
                self.open_account(id);
                self.show_info("Saved");
            }
            Err(Error::Conflict) => self.dialog = Some(Dialog::new(Consent::Overwrite)),
            Err(Error::AccountNotFound) => self.dialog = Some(Dialog::new(Consent::SaveAsNew)),
            Err(error) => self.failed(&error),
        }
    }

    pub(super) fn handle_generator(&mut self, action: GeneratorAction) {
        match action {
            GeneratorAction::None => {}
            GeneratorAction::Cancel => self.generator = None,
            GeneratorAction::Use => {
                let Some(generator) = self.generator.take() else {
                    return;
                };
                if let (Some(password), Screen::Editor(editor)) =
                    (generator.password(), &mut self.screen)
                {
                    editor.set_value(password.expose());
                    self.show_info("Password replaced. Save to keep it");
                }
            }
        }
    }

    pub(super) fn start_moving(&mut self) {
        if let (Screen::Detail(detail), Some(accounts)) = (&self.screen, &self.accounts) {
            let mover = Mover::new(detail.record().id, accounts.index());
            self.screen = Screen::Mover(mover);
        }
    }

    pub(super) fn handle_mover(&mut self, action: MoverAction) {
        let Screen::Mover(mover) = &self.screen else {
            return;
        };
        let id = mover.id();
        let index = self.accounts.as_ref().map(Accounts::index);
        let position = index.and_then(|index| mover.position(index));
        match action {
            MoverAction::None => {}
            MoverAction::Cancel => {
                self.screen = Screen::Accounts;
                self.open_account(id);
            }
            MoverAction::Place => {
                let (Some(vault), Some(position)) = (&mut self.vault, position) else {
                    return;
                };
                let result = vault.move_to(id, position);
                self.screen = Screen::Accounts;
                self.reload();
                match result {
                    Ok(()) => self.show_info("Moved"),
                    Err(error) => self.failed(&error),
                }
            }
        }
    }

    pub(super) fn ask_to_delete(&mut self) {
        if let Screen::Detail(detail) = &mut self.screen {
            detail.hide();
            let record = detail.record();
            let mut dialog = Dialog::new(Consent::Delete(record.id));
            dialog.text = format!("{}\n{}", record.account.description(), dialog.text);
            self.dialog = Some(dialog);
        }
    }

    fn delete(&mut self, id: AccountId) {
        let Some(vault) = &mut self.vault else {
            return;
        };
        let removed = vault.remove(id);
        self.screen = Screen::Accounts;
        self.reload();
        match removed {
            Ok(()) => self.show_info("Deleted"),
            Err(error) => self.failed(&error),
        }
    }

    /// Does what the user agreed to.
    pub(super) fn agreed(&mut self, consent: Consent) {
        match consent {
            Consent::Discard => self.leave_editor(),
            Consent::Overwrite => self.save(true),
            Consent::SaveAsNew => {
                if let Screen::Editor(editor) = &mut self.screen {
                    editor.forget_target();
                }
                self.save(false);
            }
            Consent::Delete(id) => self.delete(id),
            Consent::RemoveDamaged => self.remove_damaged(),
            Consent::Lock => self.lock("The vault is locked"),
            Consent::Quit => self.quit = true,
        }
    }

    /// Whether locking or quitting would lose what was typed.
    pub(super) fn has_unsaved_changes(&self) -> bool {
        matches!(&self.screen, Screen::Editor(editor) if editor.is_changed())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pm_core::{Account, FieldKind};
    use ratatui::crossterm::event::KeyCode;

    use crate::testing::{SIZES, User, add};

    /// Every field of an account as "name=value".
    fn fields(user: &User, description: &str) -> Vec<String> {
        let mut vault = user.open_elsewhere();
        let index = vault.index().unwrap();
        let id = index.search(description).next().unwrap().id;
        let record = vault.get(id).unwrap();
        let fields = record.account.fields();
        fields
            .map(|it| format!("{}={}", it.name, it.value))
            .collect()
    }

    fn order(user: &User) -> Vec<String> {
        let index = user.open_elsewhere().index().unwrap();
        index
            .entries()
            .map(|it| it.description.to_owned())
            .collect()
    }

    fn user() -> User {
        User::unlocked(|vault| {
            for description in ["a", "b", "c"] {
                add(vault, description);
            }
        })
    }

    /// Opens the first account in the editor.
    fn editing() -> User {
        let mut user = user();
        user.press(KeyCode::Enter);
        user.press(KeyCode::Char('e'));
        user
    }

    #[test]
    fn adds_an_account_without_the_fields_left_blank() {
        let mut user = user();
        user.control('n');
        user.enter("Bank");
        user.press(KeyCode::Tab);
        user.enter("me");
        user.press(KeyCode::Tab);
        user.enter("s3cret");
        assert!(!user.screen().contains("s3cret"));
        user.control('s');
        user.sees("Saved");
        assert_eq!(fields(&user, "Bank"), ["Username=me", "Password=s3cret"]);
    }

    #[test]
    fn an_account_needs_a_description() {
        let mut user = user();
        user.control('n');
        user.control('s');
        user.sees("Type a description");
        assert_eq!(order(&user).len(), 3);
    }

    #[test]
    fn edits_every_part_of_an_account() {
        let mut user = editing();
        user.type_text("!");
        user.press(KeyCode::Down);
        user.control('d');
        user.press(KeyCode::Down);
        user.press(KeyCode::Down);
        user.type_text("3");
        user.control('n');
        user.enter("Notes");
        user.control('t');
        user.control('t');
        user.control('t');
        user.sees("Note");
        user.enter("one");
        user.type_text("two");
        user.control('s');
        assert_eq!(fields(&user, "a!"), ["Password=hunter23", "Notes=one\ntwo"]);
    }

    #[test]
    fn the_editor_reveals_one_value_and_only_on_request() {
        let mut user = editing();
        user.control('r');
        user.sees("Choose a field first");
        user.press(KeyCode::Tab);
        user.control('r');
        for size in SIZES {
            assert!(user.revealed_at(size).unwrap().contains("someone"));
            assert!(!user.screen_at(size).contains("someone"));
        }
        user.press(KeyCode::Tab);
        assert_eq!(user.revealed(), None);
        user.press(KeyCode::Tab);
        user.control('r');
        user.idle(Duration::from_secs(29));
        assert!(user.revealed().unwrap().contains("hunter2"));
        user.idle(Duration::from_secs(1));
        assert_eq!(user.revealed(), None);
    }

    #[test]
    fn unsaved_changes_are_not_lost_by_accident() {
        let mut user = editing();
        user.type_text("!");
        user.press(KeyCode::Esc);
        user.sees("The changes were not saved");
        user.press(KeyCode::Enter);
        user.press(KeyCode::Esc);
        user.sees("a!");
        user.control('q');
        assert!(!user.app.should_quit());
        user.press(KeyCode::Esc);
        user.control('l');
        user.sees("Lock without saving");
        user.press(KeyCode::Esc);
        user.press(KeyCode::Esc);
        user.press(KeyCode::Char('y'));
        user.sees("Username");
        assert_eq!(order(&user), ["a", "b", "c"]);
    }

    #[test]
    fn inactivity_does_not_wait_for_an_answer() {
        let mut user = editing();
        user.type_text("!");
        user.press(KeyCode::Esc);
        user.idle(Duration::from_mins(5));
        user.sees("Locked after 5 minutes");
    }

    #[test]
    fn asks_before_overwriting_the_changes_of_another_program() {
        let mut user = editing();
        user.type_text("!");
        let mut other = user.open_elsewhere();
        let id = other.index().unwrap().entries().next().unwrap().id;
        let theirs = Account::builder("theirs").field(FieldKind::TEXT, "x", "y");
        other.overwrite(id, &theirs.build().unwrap()).unwrap();
        user.control('s');
        user.sees("Another program changed this account");
        assert_eq!(order(&user), ["theirs", "b", "c"]);
        user.press(KeyCode::Char('y'));
        user.sees("Saved");
        assert_eq!(order(&user), ["a!", "b", "c"]);
    }

    #[test]
    fn an_account_removed_meanwhile_can_be_saved_again() {
        let mut user = editing();
        user.type_text("!");
        let mut other = user.open_elsewhere();
        let id = other.index().unwrap().entries().next().unwrap().id;
        other.remove(id).unwrap();
        user.control('s');
        user.press(KeyCode::Char('y'));
        user.sees("Saved");
        assert_eq!(order(&user), ["b", "c", "a!"]);
    }

    #[test]
    fn moves_an_account() {
        let mut user = user();
        user.press(KeyCode::Enter);
        user.press(KeyCode::Char('m'));
        user.press(KeyCode::Down);
        user.press(KeyCode::Down);
        user.press(KeyCode::Down);
        assert_eq!(order(&user), ["a", "b", "c"]);
        user.press(KeyCode::Enter);
        assert_eq!(order(&user), ["b", "c", "a"]);
        user.sees("Moved");
    }

    #[test]
    fn deletes_only_after_agreeing() {
        let mut user = user();
        user.press(KeyCode::Enter);
        user.press(KeyCode::Char('d'));
        assert!(user.screen().contains("│ a  "));
        user.press(KeyCode::Enter);
        user.press(KeyCode::Esc);
        assert_eq!(order(&user).len(), 3);
        user.press(KeyCode::Char('d'));
        user.press(KeyCode::Char('y'));
        user.sees("Deleted");
        assert_eq!(order(&user), ["b", "c"]);
    }

    #[test]
    fn generates_a_password_with_the_chosen_settings() {
        let mut user = editing();
        for _ in 0..4 {
            user.press(KeyCode::Tab);
        }
        user.control('g');
        user.sees("< 20 >");
        for size in SIZES {
            assert!(user.revealed_at(size).is_some());
        }
        user.press(KeyCode::Right);
        for _ in 0..3 {
            user.press(KeyCode::Down);
        }
        // Without lowercase letters nor symbols.
        user.press(KeyCode::Char(' '));
        user.press(KeyCode::Down);
        for _ in 0..40 {
            user.press(KeyCode::Backspace);
        }
        user.press(KeyCode::Enter);
        user.sees("Save to keep it");
        user.control('s');
        let password = fields(&user, "a").pop().unwrap();
        let password = password.strip_prefix("Password=").unwrap();
        assert_eq!(password.len(), 21);
        let allowed = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit();
        assert!(password.chars().all(allowed), "{password}");
    }

    #[test]
    fn impossible_settings_change_nothing() {
        let mut user = editing();
        user.press(KeyCode::Tab);
        user.control('g');
        for _ in 0..4 {
            user.press(KeyCode::Down);
        }
        user.type_text("ñ");
        user.sees("No password fits");
        user.press(KeyCode::Enter);
        user.control('s');
        assert_eq!(fields(&user, "a"), ["Username=someone", "Password=hunter2"]);
    }
}
