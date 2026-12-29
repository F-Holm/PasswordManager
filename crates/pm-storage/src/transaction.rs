use pm_crypto::{KdfParams, Salt, Seal};
use pm_model::{
    AccountId, KeyEpoch, Revision, SealedAccount, SealedDescription, SealedFields, Uid, VaultMeta,
    is_valid_encoded_fields_size,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::schema::FORMAT_VERSION;
use crate::{Result, StorageError};

/// An account in the list, without its fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexRow {
    /// Edits so far.
    pub revision: Revision,
    /// Ties the description to the account.
    pub uid: Uid,
    /// The encrypted description.
    pub description: SealedDescription,
}

/// Reads a vault as it was at one moment, whatever others write meanwhile.
pub struct Reader<'a> {
    connection: &'a Connection,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// What the vault stores about its key.
    ///
    /// # Errors
    ///
    /// [`StorageError::UnsupportedVersion`] if a newer program wrote it.
    pub fn meta(&self) -> Result<VaultMeta> {
        // On its own, as a newer version may have other columns.
        let version: i64 = self
            .connection
            .prepare_cached("SELECT version FROM vault_meta WHERE singleton = 0")?
            .query_row([], |row| row.get(0))
            .optional()?
            .ok_or(StorageError::Corrupted("the vault has no metadata"))?;
        if version > FORMAT_VERSION {
            return Err(StorageError::UnsupportedVersion(version));
        }
        if version != FORMAT_VERSION {
            return Err(StorageError::Corrupted("impossible version"));
        }
        self.connection
            .prepare_cached(
                "SELECT kdf_salt, kdf_memory_kib, kdf_iterations, kdf_parallelism, \
                 verifier, verifier_iv, verifier_tag, key_epoch \
                 FROM vault_meta WHERE singleton = 0",
            )?
            .query_row([], |row| Ok(read_meta(row)))?
    }

    /// Number of accounts.
    ///
    /// # Errors
    ///
    /// Fails only if the vault cannot be read.
    pub fn count(&self) -> Result<usize> {
        let count: i64 = self
            .connection
            .prepare_cached("SELECT COUNT(*) FROM accounts")?
            .query_row([], |row| row.get(0))?;
        usize::try_from(count).map_err(|_| StorageError::Corrupted("impossible count"))
    }

    /// Every account in list order, without fields. `None` stands for a
    /// damaged row, so that it does not hide the healthy ones.
    ///
    /// # Errors
    ///
    /// Fails only if the vault cannot be read.
    pub fn index(&self) -> Result<Vec<(AccountId, Option<IndexRow>)>> {
        self.connection
            .prepare_cached(
                "SELECT id, revision, uid, description, iv_description, tag_description \
                 FROM accounts ORDER BY position, id",
            )?
            .query_map([], |row| {
                Ok((AccountId::new(row.get(0)?), read_index_row(row).ok()))
            })?
            .map(|row| Ok(row?))
            .collect()
    }

    /// The id and the size of the encoded fields of every account, in list
    /// order.
    ///
    /// # Errors
    ///
    /// Fails only if the vault cannot be read.
    pub fn sizes(&self) -> Result<Vec<(AccountId, usize)>> {
        self.connection
            .prepare_cached("SELECT id, length(data) FROM accounts ORDER BY position, id")?
            .query_map([], |row| {
                Ok((AccountId::new(row.get(0)?), row.get::<_, u32>(1)?))
            })?
            .map(|row| {
                let (id, size) = row?;
                let size = usize::try_from(size)
                    .map_err(|_| StorageError::Corrupted("impossible size"))?;
                Ok((id, size))
            })
            .collect()
    }

    /// An account and its revision.
    ///
    /// # Errors
    ///
    /// [`StorageError::AccountNotFound`] if there is none with this id.
    pub fn account(&self, id: AccountId) -> Result<(Revision, SealedAccount)> {
        self.connection
            .prepare_cached(
                "SELECT revision, uid, description, iv_description, tag_description, \
                 data, iv_data, tag_data FROM accounts WHERE id = ?",
            )?
            .query_row([id.get()], |row| Ok(read_account(row)))
            .optional()?
            .ok_or(StorageError::AccountNotFound)?
    }

    fn position(&self, id: AccountId) -> Result<i64> {
        self.connection
            .prepare_cached("SELECT position FROM accounts WHERE id = ?")?
            .query_row([id.get()], |row| row.get(0))
            .optional()?
            .ok_or(StorageError::AccountNotFound)
    }
}

fn read_index_row(row: &Row<'_>) -> rusqlite::Result<IndexRow> {
    Ok(IndexRow {
        revision: Revision::new(row.get(1)?),
        uid: Uid::from_bytes(row.get(2)?),
        description: SealedDescription {
            ciphertext: row.get(3)?,
            seal: Seal {
                nonce: row.get(4)?,
                tag: row.get(5)?,
            },
        },
    })
}

fn read_meta(row: &Row<'_>) -> Result<VaultMeta> {
    Ok(VaultMeta {
        salt: Salt::from_bytes(row.get(0)?),
        kdf_params: KdfParams::new(row.get(1)?, row.get(2)?, row.get(3)?)
            .map_err(|_| StorageError::Corrupted("key derivation costs out of range"))?,
        verifier: row.get(4)?,
        verifier_seal: Seal {
            nonce: row.get(5)?,
            tag: row.get(6)?,
        },
        key_epoch: KeyEpoch::new(row.get(7)?),
    })
}

fn read_account(row: &Row<'_>) -> Result<(Revision, SealedAccount)> {
    let fields = row
        .get_ref(5)?
        .as_blob()
        .map_err(|_| StorageError::Corrupted("unexpected value"))?;
    // Checked before copying: nothing this program writes has another size.
    if !is_valid_encoded_fields_size(fields.len()) {
        return Err(StorageError::Corrupted("wrong size for the fields"));
    }
    let account = SealedAccount {
        uid: Uid::from_bytes(row.get(1)?),
        description: SealedDescription {
            ciphertext: row.get(2)?,
            seal: Seal {
                nonce: row.get(3)?,
                tag: row.get(4)?,
            },
        },
        fields: SealedFields {
            ciphertext: fields.to_vec(),
            seal: Seal {
                nonce: row.get(6)?,
                tag: row.get(7)?,
            },
        },
    };
    Ok((Revision::new(row.get(0)?), account))
}

/// Changes a vault. Nobody else can write until the transaction ends, and
/// nothing is kept unless it ends successfully.
pub struct Writer<'a> {
    connection: &'a Connection,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(connection: &'a Connection) -> Self {
        Self { connection }
    }

    /// Reads the vault, including the changes made so far.
    #[must_use]
    pub fn reader(&self) -> Reader<'a> {
        Reader::new(self.connection)
    }

    pub(crate) fn insert_meta(&self, meta: &VaultMeta) -> Result<()> {
        self.write_meta(
            "INSERT INTO vault_meta (version, kdf_salt, kdf_memory_kib, kdf_iterations, \
             kdf_parallelism, verifier, verifier_iv, verifier_tag, key_epoch, singleton) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 0)",
            meta,
        )
    }

    /// Replaces what the vault stores about its key.
    ///
    /// # Errors
    ///
    /// Fails only if the vault cannot be written.
    pub fn update_meta(&self, meta: &VaultMeta) -> Result<()> {
        self.write_meta(
            "UPDATE vault_meta SET version = ?, kdf_salt = ?, kdf_memory_kib = ?, \
             kdf_iterations = ?, kdf_parallelism = ?, verifier = ?, verifier_iv = ?, \
             verifier_tag = ?, key_epoch = ? WHERE singleton = 0",
            meta,
        )
    }

    fn write_meta(&self, sql: &str, meta: &VaultMeta) -> Result<()> {
        let written = self.connection.prepare_cached(sql)?.execute(params![
            FORMAT_VERSION,
            meta.salt.as_bytes(),
            meta.kdf_params.memory_kib(),
            meta.kdf_params.iterations(),
            meta.kdf_params.parallelism(),
            meta.verifier,
            meta.verifier_seal.nonce,
            meta.verifier_seal.tag,
            meta.key_epoch.get(),
        ])?;
        if written == 1 {
            Ok(())
        } else {
            Err(StorageError::Corrupted("the vault has no metadata"))
        }
    }

    /// Adds an account at the end of the list.
    ///
    /// # Errors
    ///
    /// Fails only if the vault cannot be written.
    pub fn add(&self, account: &SealedAccount) -> Result<AccountId> {
        self.connection
            .prepare_cached(
                "INSERT INTO accounts (position, uid, description, iv_description, \
                 tag_description, data, iv_data, tag_data) VALUES (\
                 (SELECT COALESCE(MAX(position), -1) + 1 FROM accounts), \
                 ?, ?, ?, ?, ?, ?, ?)",
            )?
            .execute(params![
                account.uid.as_bytes(),
                account.description.ciphertext,
                account.description.seal.nonce,
                account.description.seal.tag,
                account.fields.ciphertext,
                account.fields.seal.nonce,
                account.fields.seal.tag,
            ])?;
        Ok(AccountId::new(self.connection.last_insert_rowid()))
    }

    /// Replaces an account and returns its new revision.
    ///
    /// # Errors
    ///
    /// [`StorageError::Conflict`] if it is not at the revision `expected`;
    /// [`StorageError::AccountNotFound`] if it does not exist.
    pub fn edit(
        &self,
        id: AccountId,
        expected: Revision,
        account: &SealedAccount,
    ) -> Result<Revision> {
        let current: i64 = self
            .connection
            .prepare_cached("SELECT revision FROM accounts WHERE id = ?")?
            .query_row([id.get()], |row| row.get(0))
            .optional()?
            .ok_or(StorageError::AccountNotFound)?;
        if current != expected.get() {
            return Err(StorageError::Conflict);
        }
        let next = current
            .checked_add(1)
            .ok_or(StorageError::Corrupted("impossible revision"))?;
        self.write_account(id, next, account)?;
        Ok(Revision::new(next))
    }

    /// Replaces the ciphertexts of an account whose contents stay the same,
    /// so its revision does too.
    ///
    /// # Errors
    ///
    /// [`StorageError::AccountNotFound`] if it does not exist.
    pub fn reseal(&self, id: AccountId, revision: Revision, account: &SealedAccount) -> Result<()> {
        self.write_account(id, revision.get(), account)
    }

    fn write_account(&self, id: AccountId, revision: i64, account: &SealedAccount) -> Result<()> {
        let written = self
            .connection
            .prepare_cached(
                "UPDATE accounts SET revision = ?, description = ?, iv_description = ?, \
                 tag_description = ?, data = ?, iv_data = ?, tag_data = ? \
                 WHERE id = ? AND uid = ?",
            )?
            .execute(params![
                revision,
                account.description.ciphertext,
                account.description.seal.nonce,
                account.description.seal.tag,
                account.fields.ciphertext,
                account.fields.seal.nonce,
                account.fields.seal.tag,
                id.get(),
                account.uid.as_bytes(),
            ])?;
        if written == 1 {
            Ok(())
        } else {
            Err(StorageError::AccountNotFound)
        }
    }

    /// Removes an account and closes the gap it leaves in the list.
    ///
    /// # Errors
    ///
    /// [`StorageError::AccountNotFound`] if it does not exist.
    pub fn remove(&self, id: AccountId) -> Result<()> {
        let position = self.reader().position(id)?;
        self.connection
            .prepare_cached("DELETE FROM accounts WHERE id = ?")?
            .execute([id.get()])?;
        self.connection
            .prepare_cached("UPDATE accounts SET position = position - 1 WHERE position > ?")?
            .execute([position])?;
        Ok(())
    }

    /// Moves an account to a 0-based position, shifting the ones between.
    ///
    /// # Errors
    ///
    /// [`StorageError::InvalidPosition`] if the list is not that long;
    /// [`StorageError::AccountNotFound`] if the account does not exist.
    pub fn move_to(&self, id: AccountId, position: usize) -> Result<()> {
        let from = self.reader().position(id)?;
        if position >= self.reader().count()? {
            return Err(StorageError::InvalidPosition);
        }
        let to = i64::try_from(position).map_err(|_| StorageError::InvalidPosition)?;
        if from < to {
            self.connection
                .prepare_cached(
                    "UPDATE accounts SET position = position - 1 \
                     WHERE position > ? AND position <= ?",
                )?
                .execute([from, to])?;
        } else {
            self.connection
                .prepare_cached(
                    "UPDATE accounts SET position = position + 1 \
                     WHERE position >= ? AND position < ?",
                )?
                .execute([to, from])?;
        }
        self.connection
            .prepare_cached("UPDATE accounts SET position = ? WHERE id = ?")?
            .execute([to, id.get()])?;
        Ok(())
    }
}
