use std::io;

use rusqlite::ErrorCode;

/// Why a vault file could not be read or written.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StorageError {
    /// There is no file at the path.
    #[error("the file does not exist")]
    FileNotFound,
    /// The path is already taken.
    #[error("the file already exists")]
    FileAlreadyExists,
    /// The file belongs to another program.
    #[error("the file is not a vault")]
    NotAVault,
    /// A newer version of the program wrote the vault.
    #[error("vault version {0} is not supported")]
    UnsupportedVersion(i64),
    /// The vault has no account with that id.
    #[error("the account does not exist")]
    AccountNotFound,
    /// The position is not in the list.
    #[error("the position is outside the list")]
    InvalidPosition,
    /// The account was edited since it was read.
    #[error("the account was changed in the meantime")]
    Conflict,
    /// Another program kept the vault locked for too long.
    #[error("the vault is in use by another program")]
    Busy,
    /// The vault is damaged.
    #[error("the vault is damaged: {0}")]
    Corrupted(&'static str),
    /// The operating system reported a failure.
    #[error("file error: {0}")]
    Io(#[from] io::Error),
    /// SQLite reported any other failure.
    #[error("database error: {0}")]
    Database(#[source] rusqlite::Error),
}

/// Result of a storage operation.
pub type Result<T, E = StorageError> = std::result::Result<T, E>;

impl From<rusqlite::Error> for StorageError {
    fn from(error: rusqlite::Error) -> Self {
        use rusqlite::Error;
        match &error {
            Error::FromSqlConversionFailure(..)
            | Error::InvalidColumnType(..)
            | Error::IntegralValueOutOfRange(..) => Self::Corrupted("unexpected value"),
            // Every statement is fixed, so only the schema can be at fault.
            // SQLite reports some of these as an unknown error, see below.
            Error::SqlInputError { .. } => Self::Corrupted("unexpected schema"),
            _ => match error.sqlite_error_code() {
                Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Self::Busy,
                Some(ErrorCode::DatabaseCorrupt) => Self::Corrupted("malformed database"),
                Some(ErrorCode::NotADatabase) => Self::NotAVault,
                Some(ErrorCode::Unknown) => Self::Corrupted("unexpected schema"),
                _ => Self::Database(error),
            },
        }
    }
}
