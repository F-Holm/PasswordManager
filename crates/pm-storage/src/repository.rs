use std::path::Path;
use std::time::Duration;

use pm_model::VaultMeta;
use rusqlite::{Connection, TransactionBehavior};

use crate::transaction::{Reader, Writer};
use crate::{Result, StorageError, file, schema};

/// An open vault file. Several programs may have the same one open.
///
/// It stores what it is given and knows nothing about keys.
#[derive(Debug)]
pub struct Repository {
    connection: Connection,
}

impl Repository {
    /// Creates a vault without accounts at `path`.
    ///
    /// The file appears there complete or not at all.
    ///
    /// # Errors
    ///
    /// [`StorageError::FileAlreadyExists`] if anything is at `path`, or if
    /// the journal of a vault that used to be there is.
    pub fn create(path: &Path, meta: &VaultMeta) -> Result<Self> {
        let path = std::path::absolute(path)?;
        file::ensure_absent(&path)?;
        for suffix in ["-journal", "-wal", "-shm"] {
            // SQLite would replay these into the new vault.
            let mut leftover = path.clone().into_os_string();
            leftover.push(suffix);
            file::ensure_absent(leftover.as_ref())?;
        }
        let temporary = file::temporary_sibling(&path)?;
        schema::initialize(&temporary, meta)?;
        file::publish(temporary, &path)?;
        Self::open(&path)
    }

    /// Opens the vault at `path`.
    ///
    /// # Errors
    ///
    /// [`StorageError::FileNotFound`] if there is no file, and
    /// [`StorageError::NotAVault`], without changing it, if the file belongs
    /// to another program.
    pub fn open(path: &Path) -> Result<Self> {
        // SQLite treats names starting with "file:" as URIs; an absolute
        // path never does.
        let connection = schema::connect(&std::path::absolute(path)?)?;
        Ok(Self { connection })
    }

    /// Sets how long to wait while another program writes (5 seconds by
    /// default) before giving up with [`StorageError::Busy`].
    ///
    /// # Errors
    ///
    /// Fails only if SQLite does.
    pub fn set_busy_timeout(&self, timeout: Duration) -> Result<()> {
        Ok(self.connection.busy_timeout(timeout)?)
    }

    /// Runs `body` on a consistent snapshot of the vault.
    ///
    /// # Errors
    ///
    /// Whatever `body` fails with, or a failure to start reading.
    pub fn read<T, E: From<StorageError>>(
        &mut self,
        body: impl FnOnce(&Reader<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(StorageError::from)?;
        body(&Reader::new(&transaction))
    }

    /// Runs `body` as one write: either everything it did is kept or, if it
    /// or the commit fails, nothing is.
    ///
    /// # Errors
    ///
    /// Whatever `body` fails with, [`StorageError::Busy`] if another program
    /// does not finish writing in time, or a failure to commit.
    pub fn write<T, E: From<StorageError>>(
        &mut self,
        body: impl FnOnce(&Writer<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(StorageError::from)?;
        // Dropping the transaction without committing rolls it back.
        let result = body(&Writer::new(&transaction))?;
        transaction.commit().map_err(StorageError::from)?;
        Ok(result)
    }

    /// A number that changes whenever another program changes the vault.
    ///
    /// # Errors
    ///
    /// Fails only if the vault cannot be read.
    pub fn data_version(&self) -> Result<i64> {
        Ok(self.connection.pragma_query_one(None, "data_version")?)
    }

    /// Rebuilds the file to give back the space of removed accounts.
    ///
    /// # Errors
    ///
    /// [`StorageError::Busy`] if another program is using the vault.
    pub fn compact(&self) -> Result<()> {
        self.connection.execute_batch("VACUUM")?;
        self.flush_log();
        Ok(())
    }

    /// Moves every change from the write-ahead log to the vault file and
    /// empties the log, so nothing that was replaced remains in it.
    ///
    /// Best effort: another program may be using the log, and SQLite empties
    /// it anyway when the last program closes the vault.
    pub fn flush_log(&self) {
        let _ = self
            .connection
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    }
}
