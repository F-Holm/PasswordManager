//! Vault files of the password manager.
//!
//! A [`Repository`] stores encrypted accounts in a SQLite database. Reads
//! and writes happen inside transactions, through a [`Reader`] or a
//! [`Writer`], so a write outside one cannot be expressed.

mod error;
mod file;
mod repository;
mod schema;
mod transaction;

pub use error::{Result, StorageError};
pub use file::{create_file, read_file};
pub use repository::Repository;
pub use transaction::{IndexRow, Reader, Writer};
