//! Core of the password manager, shared by its frontends.
//!
//! A [`Vault`] is an encrypted file of accounts. It starts out as a
//! [`LockedVault`], and unlocking it takes the master password:
//!
//! ```
//! use pm_core::{Account, FieldKind, KdfParams, LockedVault, Vault};
//!
//! # fn main() -> Result<(), pm_core::Error> {
//! # let directory = tempfile::tempdir().map_err(pm_core::Error::Io)?;
//! # let path = directory.path().join("my.vault");
//! let mut vault = Vault::create(&path, "correct horse", KdfParams::default())?;
//! let account = Account::builder("Example")
//!     .field(FieldKind::TEXT, "user", "me")
//!     .field(FieldKind::TEXT, "password", "hunter2")
//!     .build()?;
//! let id = vault.add(&account)?;
//!
//! let locked: LockedVault = vault.lock();
//! let mut vault = locked.unlock("correct horse")?;
//! assert_eq!(vault.get(id)?.account.description(), "Example");
//! # Ok(())
//! # }
//! ```
//!
//! Call [`harden_process`] once at startup, before unlocking anything.
//!
//! The core is synchronous and never talks to the user. Creating and
//! unlocking a vault and changing its password are slow on purpose; a
//! graphical frontend should run them on another thread.

mod error;
mod export;
mod hardening;
mod index;
mod password;
mod sealing;
mod vault;

pub use error::{Error, Result};
pub use hardening::harden_process;
pub use index::{Index, IndexEntry};
pub use password::{ALL_SYMBOLS, MAX_PASSWORD_LENGTH, PasswordOptions, generate_password};
pub use vault::{AccountRecord, LockedVault, Vault};

pub use pm_crypto::{CryptoError, KdfParams, SecretBytes, SecretString};
pub use pm_model::{
    Account, AccountBuilder, AccountError, AccountId, Field, FieldKind, MAX_DESCRIPTION_SIZE,
    MAX_FIELD_NAME_SIZE, MAX_FIELD_VALUE_SIZE, Revision,
};
