//! Vault files of the password manager.

mod error;
mod file;

pub use error::{Result, StorageError};
pub use file::{create_file, read_file};
