//! Questions that need an answer before going on.

use pm_core::AccountId;

use crate::page::{Hint, hint};

/// What happens if the user agrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Consent {
    /// Leave the editor without saving.
    Discard,
    /// Save over the changes of another program.
    Overwrite,
    /// Save an account again after another program removed it.
    SaveAsNew,
    Delete(AccountId),
    RemoveDamaged,
    Lock,
    Quit,
}

/// A question that takes the whole page, so it fits on any terminal.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Dialog {
    pub(crate) title: &'static str,
    pub(crate) text: String,
    pub(crate) consent: Consent,
}

impl Dialog {
    pub(crate) fn new(consent: Consent) -> Self {
        let (title, text) = match consent {
            Consent::Discard => ("Discard changes", "The changes were not saved."),
            Consent::Lock => ("Lock without saving", "The changes were not saved."),
            Consent::Quit => ("Quit without saving", "The changes were not saved."),
            Consent::Overwrite => (
                "Overwrite the account",
                "Another program changed this account while you were editing it. \
                 Saving loses those changes.",
            ),
            Consent::SaveAsNew => (
                "Save as a new account",
                "Another program removed this account while you were editing it.",
            ),
            Consent::RemoveDamaged => (
                "Remove damaged accounts",
                "They cannot be read, and removing them cannot be undone.",
            ),
            Consent::Delete(_) => ("Delete the account", "This cannot be undone."),
        };
        Self {
            title,
            text: text.to_owned(),
            consent,
        }
    }

    /// Agreeing takes a key that nobody presses by habit.
    pub(crate) fn hints(&self) -> &'static [Hint] {
        const NO: Hint = hint("Esc", "Go back");
        match self.consent {
            Consent::Discard => const { &[hint("Y", "Discard changes"), NO] },
            Consent::Lock => const { &[hint("Y", "Lock anyway"), NO] },
            Consent::Quit => const { &[hint("Y", "Quit anyway"), NO] },
            Consent::Overwrite => const { &[hint("Y", "Overwrite"), NO] },
            Consent::SaveAsNew => const { &[hint("Y", "Save as new"), NO] },
            Consent::RemoveDamaged => const { &[hint("Y", "Remove"), NO] },
            Consent::Delete(_) => const { &[hint("Y", "Delete"), NO] },
        }
    }
}
