use std::fmt;
use std::path::{Path, PathBuf};

use pm_crypto::{CryptoError, EncryptionKey, KdfParams};
use pm_model::{Account, AccountId, KeyEpoch, Revision, SealedAccount, Uid, VaultMeta};
use pm_storage::{Reader, Repository, StorageError, Writer};

use crate::{Error, Index, Result, sealing};

/// A vault that needs its master password.
///
/// It only remembers where the vault is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedVault {
    path: PathBuf,
}

impl LockedVault {
    /// Refers to the vault at `path`, without checking that it exists.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Where the vault is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Opens the vault. Slow on purpose: a user interface should call this
    /// from another thread.
    ///
    /// # Errors
    ///
    /// [`Error::WrongPassword`], [`Error::FileNotFound`],
    /// [`Error::NotAVault`] or [`Error::UnsupportedVersion`], among others.
    pub fn unlock(&self, password: &str) -> Result<Vault> {
        let mut repository = Repository::open(&self.path)?;
        let meta = repository.read(|reader| Ok::<_, Error>(reader.meta()?))?;
        let key = sealing::existing_key(password, &meta)?;
        Vault::new(self.path.clone(), repository, key, &meta)
    }
}

/// An account together with what editing it takes.
#[derive(Debug)]
pub struct AccountRecord {
    /// Identifies the account.
    pub id: AccountId,
    /// The revision that was read; pass it to [`Vault::edit`].
    pub revision: Revision,
    /// The decrypted account.
    pub account: Account,
}

/// An unlocked vault.
///
/// Dropping or [locking](Self::lock) it wipes the key. Several programs may
/// have the same vault open: writes wait for each other, and if one changes
/// the master password every operation of the others fails with
/// [`Error::Locked`] from then on.
///
/// A vault can move between threads, so slow operations need not block a
/// user interface, but only one thread can use it at a time.
pub struct Vault {
    path: PathBuf,
    /// `None` once the key turned out to be stale.
    session: Option<Session>,
}

struct Session {
    repository: Repository,
    key: EncryptionKey,
    key_epoch: KeyEpoch,
    data_version: i64,
}

impl Vault {
    /// Creates an empty vault at `path`, protected by `password`. As slow as
    /// unlocking it.
    ///
    /// The caller remains responsible for wiping the password, here and in
    /// every other operation that takes one.
    ///
    /// # Errors
    ///
    /// [`Error::FileAlreadyExists`] if anything is at `path`, and
    /// [`Error::EmptyPassword`].
    pub fn create(path: impl Into<PathBuf>, password: &str, kdf_params: KdfParams) -> Result<Self> {
        let path = path.into();
        let (key, meta) = sealing::new_key(password, kdf_params, KeyEpoch::default())?;
        let repository = Repository::create(&path, &meta)?;
        Self::new(path, repository, key, &meta)
    }

    fn new(
        path: PathBuf,
        repository: Repository,
        key: EncryptionKey,
        meta: &VaultMeta,
    ) -> Result<Self> {
        let data_version = repository.data_version()?;
        Ok(Self {
            path,
            session: Some(Session {
                repository,
                key,
                key_epoch: meta.key_epoch,
                data_version,
            }),
        })
    }

    /// Where the vault is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Wipes the key and closes the file.
    #[must_use = "unlock the returned vault to use it again"]
    pub fn lock(self) -> LockedVault {
        LockedVault { path: self.path }
    }

    /// Number of accounts.
    ///
    /// # Errors
    ///
    /// Fails only if the vault is locked or cannot be read.
    pub fn count(&mut self) -> Result<usize> {
        self.read(|reader, _| Ok(reader.count()?))
    }

    /// Loads the list of accounts. Damaged ones do not make it fail; see
    /// [`Index::damaged`].
    ///
    /// # Errors
    ///
    /// Fails only if the vault is locked or cannot be read.
    pub fn index(&mut self) -> Result<Index> {
        // Before reading, so that a change made while reading is noticed.
        self.has_external_changes()?;
        self.read(|reader, key| Index::open(key, &reader.index()?))
    }

    /// Loads an account.
    ///
    /// # Errors
    ///
    /// [`Error::AccountNotFound`] or [`Error::AccountDamaged`].
    pub fn get(&mut self, id: AccountId) -> Result<AccountRecord> {
        self.read(|reader, key| {
            let (revision, _, account) = open_stored(reader, key, id)?;
            Ok(AccountRecord {
                id,
                revision,
                account,
            })
        })
    }

    /// Adds an account at the end of the list.
    ///
    /// # Errors
    ///
    /// Fails only if the vault is locked or cannot be written.
    pub fn add(&mut self, account: &Account) -> Result<AccountId> {
        self.write(|writer, key| {
            let sealed = sealing::seal_account(key, Uid::random()?, account)?;
            Ok(writer.add(&sealed)?)
        })
    }

    /// Replaces an account that was read at revision `expected`, and returns
    /// its new revision.
    ///
    /// # Errors
    ///
    /// [`Error::Conflict`], writing nothing, if it was edited since;
    /// [`Error::AccountNotFound`] if it was removed.
    pub fn edit(
        &mut self,
        id: AccountId,
        expected: Revision,
        account: &Account,
    ) -> Result<Revision> {
        self.write(|writer, key| {
            let (_, uid) = stored_identity(writer, id)?;
            let sealed = sealing::seal_account(key, uid, account)?;
            Ok(writer.edit(id, expected, &sealed)?)
        })
    }

    /// Replaces an account whatever its revision, discarding edits the user
    /// may not have seen. Prefer [`Self::edit`].
    ///
    /// # Errors
    ///
    /// [`Error::AccountNotFound`] if it was removed.
    pub fn overwrite(&mut self, id: AccountId, account: &Account) -> Result<Revision> {
        self.write(|writer, key| {
            let (current, uid) = stored_identity(writer, id)?;
            let sealed = sealing::seal_account(key, uid, account)?;
            Ok(writer.edit(id, current, &sealed)?)
        })
    }

    /// Removes an account, even a damaged one.
    ///
    /// # Errors
    ///
    /// [`Error::AccountNotFound`] if it does not exist.
    pub fn remove(&mut self, id: AccountId) -> Result<()> {
        self.write(|writer, _| Ok(writer.remove(id)?))
    }

    /// Moves an account to a 0-based position, shifting the ones between.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidPosition`] if the list is not that long;
    /// [`Error::AccountNotFound`] if the account does not exist.
    pub fn move_to(&mut self, id: AccountId, position: usize) -> Result<()> {
        self.write(|writer, _| Ok(writer.move_to(id, position)?))
    }

    /// Whether another program changed the vault since it was unlocked, the
    /// index was last loaded or this was last called. Cheap enough to poll.
    ///
    /// # Errors
    ///
    /// Fails only if the vault is locked or cannot be read.
    pub fn has_external_changes(&mut self) -> Result<bool> {
        let session = self.session.as_mut().ok_or(Error::Locked)?;
        let version = session.repository.data_version()?;
        let changed = version != session.data_version;
        session.data_version = version;
        Ok(changed)
    }

    /// Changes the master password, encrypting every account again with a
    /// new key. `kdf_params` of `None` keeps the current costs.
    ///
    /// Either everything changes or, on failure, nothing does.
    ///
    /// # Errors
    ///
    /// [`Error::WrongPassword`] if `current` is wrong,
    /// [`Error::EmptyPassword`] if `new` is empty, and
    /// [`Error::AccountDamaged`] if an account cannot be decrypted.
    pub fn change_password(
        &mut self,
        current: &str,
        new: &str,
        kdf_params: Option<KdfParams>,
    ) -> Result<()> {
        let meta = self.read(|reader, _| Ok(reader.meta()?))?;
        sealing::existing_key(current, &meta)?;
        // Both slow derivations happen before the write starts, so other
        // programs are not kept waiting for them.
        let (new_key, new_meta) = sealing::new_key(
            new,
            kdf_params.unwrap_or(meta.kdf_params),
            meta.key_epoch.next(),
        )?;
        self.write(|writer, old_key| {
            for (id, _) in writer.reader().sizes()? {
                let (revision, uid, account) = open_stored(&writer.reader(), old_key, id)?;
                let sealed = sealing::seal_account(&new_key, uid, &account)?;
                writer.reseal(id, revision, &sealed)?;
            }
            Ok(writer.update_meta(&new_meta)?)
        })?;

        let session = self.session.as_mut().ok_or(Error::Locked)?;
        session.key = new_key;
        session.key_epoch = new_meta.key_epoch;
        // Nothing encrypted with the old password should linger.
        session.repository.flush_log();
        Ok(())
    }

    /// Rebuilds the file to give back the space of removed accounts.
    ///
    /// # Errors
    ///
    /// [`Error::Busy`] if another program is using the vault.
    pub fn compact(&mut self) -> Result<()> {
        let session = self.session.as_ref().ok_or(Error::Locked)?;
        Ok(session.repository.compact()?)
    }

    /// Reads a snapshot of the vault that is known to be under our key.
    pub(crate) fn read<T>(
        &mut self,
        body: impl FnOnce(&Reader<'_>, &EncryptionKey) -> Result<T>,
    ) -> Result<T> {
        let session = self.session.as_mut().ok_or(Error::Locked)?;
        let (key, key_epoch) = (&session.key, session.key_epoch);
        let result = session.repository.read(|reader| {
            check_epoch(reader, key_epoch)?;
            body(reader, key)
        });
        self.forget_stale_key(result)
    }

    /// Writes to the vault. The key is checked in the same transaction, so
    /// nothing is ever written under a key that was replaced.
    pub(crate) fn write<T>(
        &mut self,
        body: impl FnOnce(&Writer<'_>, &EncryptionKey) -> Result<T>,
    ) -> Result<T> {
        let session = self.session.as_mut().ok_or(Error::Locked)?;
        let (key, key_epoch) = (&session.key, session.key_epoch);
        let result = session.repository.write(|writer| {
            check_epoch(&writer.reader(), key_epoch)?;
            body(writer, key)
        });
        self.forget_stale_key(result)
    }

    fn forget_stale_key<T>(&mut self, result: Result<T>) -> Result<T> {
        if matches!(result, Err(Error::Locked)) {
            self.session = None;
        }
        result
    }
}

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Vault")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

fn check_epoch(reader: &Reader<'_>, expected: KeyEpoch) -> Result<()> {
    if reader.meta()?.key_epoch == expected {
        Ok(())
    } else {
        Err(Error::Locked)
    }
}

/// Loads and decrypts an account, blaming it for being unreadable.
pub(crate) fn open_stored(
    reader: &Reader<'_>,
    key: &EncryptionKey,
    id: AccountId,
) -> Result<(Revision, Uid, Account)> {
    let open = || {
        let (revision, sealed): (Revision, SealedAccount) = reader.account(id)?;
        let account = sealing::open_account(key, &sealed)?;
        Ok((revision, sealed.uid, account))
    };
    open().map_err(|error| match error {
        Error::Corrupted(_) | Error::Crypto(CryptoError::Authentication) => {
            Error::AccountDamaged(id)
        }
        other => other,
    })
}

/// The revision and uid of an account that is about to be replaced.
fn stored_identity(writer: &Writer<'_>, id: AccountId) -> Result<(Revision, Uid)> {
    match writer.reader().account(id) {
        Ok((revision, sealed)) => Ok((revision, sealed.uid)),
        Err(StorageError::Corrupted(_)) => Err(Error::AccountDamaged(id)),
        Err(error) => Err(error.into()),
    }
}
