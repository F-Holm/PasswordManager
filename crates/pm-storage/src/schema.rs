//! The database inside a vault file, and how connections to it are set up.

use std::fmt::Write;
use std::fs;
use std::io;
use std::path::Path;
use std::time::Duration;

use pm_model::VaultMeta;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, OpenFlags, TransactionBehavior};

use crate::transaction::Writer;
use crate::{Result, StorageError};

/// Marks a SQLite file as a vault: "PMVT".
const APPLICATION_ID: i32 = 0x504D_5654;
/// Version of the format. A newer one must be refused, not guessed at.
pub(crate) const FORMAT_VERSION: i64 = 1;
/// How long to wait for another program to finish its write.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

const SCHEMA: &str = "
CREATE TABLE accounts (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  uid BLOB NOT NULL UNIQUE,
  position INTEGER NOT NULL,
  revision INTEGER NOT NULL DEFAULT 0,
  description BLOB NOT NULL,
  data BLOB NOT NULL,
  iv_description BLOB NOT NULL,
  iv_data BLOB NOT NULL,
  tag_description BLOB NOT NULL,
  tag_data BLOB NOT NULL
);
CREATE INDEX idx_accounts_position ON accounts(position);
CREATE TABLE vault_meta (
  singleton INTEGER PRIMARY KEY CHECK (singleton = 0),
  version INTEGER NOT NULL,
  kdf_salt BLOB NOT NULL,
  kdf_memory_kib INTEGER NOT NULL,
  kdf_iterations INTEGER NOT NULL,
  kdf_parallelism INTEGER NOT NULL,
  verifier BLOB NOT NULL,
  verifier_iv BLOB NOT NULL,
  verifier_tag BLOB NOT NULL,
  key_epoch INTEGER NOT NULL
);
";

/// Turns the empty file at `path` into a vault.
///
/// Uses SQLite's default rollback journal: unlike a write-ahead log, it
/// leaves everything in the one file that is about to be renamed.
pub(crate) fn initialize(path: &Path, meta: &VaultMeta) -> Result<()> {
    let mut connection = Connection::open_with_flags(path, open_flags())?;
    harden(&connection)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
    transaction.execute_batch(SCHEMA)?;
    Writer::new(&transaction).insert_meta(meta)?;
    transaction.commit()?;
    connection.close().map_err(|(_, error)| error.into())
}

/// Opens the vault at the absolute path `path`.
pub(crate) fn connect(path: &Path) -> Result<Connection> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(StorageError::NotAVault),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(StorageError::FileNotFound);
        }
        Err(error) => return Err(error.into()),
    }
    check_untouched(path)?;

    let connection = Connection::open_with_flags(path, open_flags())?;
    connection.busy_timeout(BUSY_TIMEOUT)?;
    // Again, now that an interrupted transaction has been rolled back.
    check_application_id(&connection)?;
    harden(&connection)?;
    let mode: String = connection.pragma_query_one(None, "journal_mode")?;
    if mode != "wal" {
        connection.pragma_update_and_check(None, "journal_mode", "wal", |_| Ok(()))?;
    }
    Ok(connection)
}

fn open_flags() -> OpenFlags {
    // Neither creates the file nor interprets its name as a URI.
    OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
}

fn harden(connection: &Connection) -> Result<()> {
    // The file may have been tampered with: run nothing stored in it.
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    connection.pragma_update(None, "cell_size_check", true)?;
    // Overwrite deleted accounts instead of leaving them in free pages.
    connection.pragma_update_and_check(None, "secure_delete", true, |_| Ok(()))?;
    // A committed write must survive a power failure.
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.pragma_update(None, "fullfsync", true)?;
    connection.pragma_update(None, "checkpoint_fullfsync", true)?;
    Ok(())
}

/// Refuses files of other programs without changing them.
///
/// An ordinary connection could recover a journal or a write-ahead log and
/// so modify the file. An immutable one only reads it. The file is read
/// through SQLite because closing any other handle to it would drop the
/// locks this process holds on it (a quirk of POSIX locks).
fn check_untouched(path: &Path) -> Result<()> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection = Connection::open_with_flags(immutable_uri(path)?, flags)?;
    check_application_id(&connection)
}

fn check_application_id(connection: &Connection) -> Result<()> {
    let id: i32 = connection.pragma_query_one(None, "application_id")?;
    if id == APPLICATION_ID {
        Ok(())
    } else {
        Err(StorageError::NotAVault)
    }
}

fn immutable_uri(path: &Path) -> Result<String> {
    let mut uri = String::from("file://");
    let bytes = path_bytes(path)?;
    if !bytes.starts_with(b"/") {
        // A Windows drive: file:///C:/...
        uri.push('/');
    }
    for byte in bytes {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b':' | b'-' | b'_' | b'.' => {
                uri.push(char::from(byte));
            }
            _ => write!(uri, "%{byte:02X}").map_err(io::Error::other)?,
        }
    }
    uri.push_str("?immutable=1");
    Ok(uri)
}

#[cfg(unix)]
#[expect(clippy::unnecessary_wraps, reason = "fails on other systems")]
fn path_bytes(path: &Path) -> Result<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    Ok(path.as_os_str().as_bytes().to_vec())
}

#[cfg(not(unix))]
fn path_bytes(path: &Path) -> Result<Vec<u8>> {
    path.to_str()
        .map(|text| text.replace('\\', "/").into_bytes())
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidFilename).into())
}
