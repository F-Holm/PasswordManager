use std::io;

use pm_crypto::CryptoError;
use pm_model::{AccountError, AccountId, DecodeError};
use pm_storage::StorageError;

/// Why an operation failed.
///
/// Frontends are expected to match on the cases they can do something about
/// and to show the message of the rest.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// There is no file at the path.
    #[error("the file does not exist")]
    FileNotFound,
    /// Something is already at the path. It was left alone.
    #[error("the file already exists")]
    FileAlreadyExists,
    /// The file belongs to another program. It was left alone.
    #[error("the file is not a vault")]
    NotAVault,
    /// A newer version of the program wrote the file; the user must update.
    #[error("the file was written by a newer version of the program")]
    UnsupportedVersion,
    /// The password does not open the file. For an export, the file may also
    /// have been altered.
    #[error("wrong password")]
    WrongPassword,
    /// A master password cannot be empty.
    #[error("the password is empty")]
    EmptyPassword,
    /// Another program changed the master password: call
    /// [`Vault::lock`](crate::Vault::lock) and unlock with the new one.
    #[error("the vault is locked")]
    Locked,
    /// The vault has no such account; perhaps another program removed it.
    #[error("the account does not exist")]
    AccountNotFound,
    /// The position is not in the list.
    #[error("the position is outside the list")]
    InvalidPosition,
    /// The account was edited since it was read. Nothing was written.
    #[error("the account was changed in the meantime")]
    Conflict,
    /// Another program kept the vault busy for too long; worth retrying.
    #[error("the vault is in use by another program")]
    Busy,
    /// The file is damaged.
    #[error("the file is damaged: {0}")]
    Corrupted(&'static str),
    /// This account is damaged or was tampered with. Removing it lets the
    /// operations that need every account work again.
    #[error("account {0} is damaged")]
    AccountDamaged(AccountId),
    /// The account breaks one of the limits.
    #[error(transparent)]
    InvalidAccount(AccountError),
    /// The vault is larger than an export can be.
    #[error("the vault is too large to export")]
    ExportTooLarge,
    /// No password satisfies the options.
    #[error("invalid password options")]
    InvalidPasswordOptions,
    /// A cryptographic operation failed, usually for lack of memory.
    #[error(transparent)]
    Crypto(CryptoError),
    /// The operating system reported a failure.
    #[error("file error: {0}")]
    Io(#[source] io::Error),
    /// The database reported an unexpected failure.
    #[error("{0}")]
    Database(#[source] Box<dyn std::error::Error + Send + Sync>),
}

/// Result of an operation of the core.
pub type Result<T, E = Error> = std::result::Result<T, E>;

impl From<StorageError> for Error {
    fn from(error: StorageError) -> Self {
        match error {
            StorageError::FileNotFound => Self::FileNotFound,
            StorageError::FileAlreadyExists => Self::FileAlreadyExists,
            StorageError::NotAVault => Self::NotAVault,
            StorageError::UnsupportedVersion(_) => Self::UnsupportedVersion,
            StorageError::AccountNotFound => Self::AccountNotFound,
            StorageError::InvalidPosition => Self::InvalidPosition,
            StorageError::Conflict => Self::Conflict,
            StorageError::Busy => Self::Busy,
            StorageError::Corrupted(what) => Self::Corrupted(what),
            StorageError::Io(error) => Self::Io(error),
            other => Self::Database(Box::new(other)),
        }
    }
}

impl From<CryptoError> for Error {
    fn from(error: CryptoError) -> Self {
        Self::Crypto(error)
    }
}

impl From<AccountError> for Error {
    fn from(error: AccountError) -> Self {
        match error {
            AccountError::Crypto(error) => Self::Crypto(error),
            other => Self::InvalidAccount(other),
        }
    }
}

impl From<DecodeError> for Error {
    fn from(error: DecodeError) -> Self {
        match error {
            DecodeError::Malformed(what) => Self::Corrupted(what),
            DecodeError::UnsupportedVersion(_) => Self::UnsupportedVersion,
            DecodeError::Crypto(error) => Self::Crypto(error),
            _ => Self::Corrupted("unreadable data"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_errors_keep_their_meaning() {
        let convert = |error: StorageError| Error::from(error);
        assert!(matches!(convert(StorageError::Busy), Error::Busy));
        assert!(matches!(convert(StorageError::NotAVault), Error::NotAVault));
        assert!(matches!(
            convert(StorageError::UnsupportedVersion(2)),
            Error::UnsupportedVersion
        ));
        assert!(matches!(
            convert(StorageError::Corrupted("what")),
            Error::Corrupted("what")
        ));
        assert!(matches!(
            convert(StorageError::Io(io::ErrorKind::StorageFull.into())),
            Error::Io(error) if error.kind() == io::ErrorKind::StorageFull
        ));
    }

    #[test]
    fn lack_of_memory_is_reported_as_such_wherever_it_happens() {
        for error in [
            Error::from(CryptoError::OutOfMemory),
            Error::from(AccountError::Crypto(CryptoError::OutOfMemory)),
            Error::from(DecodeError::Crypto(CryptoError::OutOfMemory)),
        ] {
            assert!(matches!(error, Error::Crypto(CryptoError::OutOfMemory)));
        }
    }

    #[test]
    fn invalid_accounts_say_what_is_wrong() {
        assert!(matches!(
            Error::from(AccountError::FieldNameTooLong(3)),
            Error::InvalidAccount(AccountError::FieldNameTooLong(3))
        ));
    }
}
