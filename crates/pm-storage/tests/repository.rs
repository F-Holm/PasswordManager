//! Storing accounts, alone and next to other programs.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
// The suggested paths do not compile: `Reader` has a lifetime.
#![allow(clippy::redundant_closure_for_method_calls)]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pm_crypto::{KdfParams, Salt, Seal};
use pm_model::{
    AccountId, KeyEpoch, Revision, SealedAccount, SealedDescription, SealedFields, Uid, VaultMeta,
};
use pm_storage::{Repository, StorageError, Writer};
use rusqlite::Connection;
use tempfile::TempDir;

struct Fixture {
    directory: TempDir,
    path: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("test.vault");
        Self { directory, path }
    }

    fn create(&self) -> Repository {
        Repository::create(&self.path, &meta()).unwrap()
    }

    fn open(&self) -> Repository {
        Repository::open(&self.path).unwrap()
    }

    /// Changes the closed vault behind the repository's back.
    fn tamper(&self, sql: &str) {
        Connection::open(&self.path)
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }
}

fn seal(byte: u8) -> Seal {
    Seal {
        nonce: [byte; 12],
        tag: [byte; 16],
    }
}

fn meta() -> VaultMeta {
    VaultMeta {
        salt: Salt::from_bytes([1; 16]),
        kdf_params: KdfParams::new(64, 2, 3).unwrap(),
        verifier: [2; 32],
        verifier_seal: seal(3),
        key_epoch: KeyEpoch::new(4),
    }
}

fn account(byte: u8) -> SealedAccount {
    SealedAccount {
        uid: Uid::from_bytes([byte; 16]),
        description: SealedDescription {
            ciphertext: [byte; 128],
            seal: seal(byte),
        },
        fields: SealedFields {
            ciphertext: vec![byte; 4096],
            seal: seal(byte.wrapping_add(1)),
        },
    }
}

fn add(repository: &mut Repository, byte: u8) -> AccountId {
    repository.write(|w| w.add(&account(byte))).unwrap()
}

fn order(repository: &mut Repository) -> Vec<AccountId> {
    let index = repository.read(|r| r.index()).unwrap();
    index.into_iter().map(|(id, _)| id).collect()
}

fn write_error(
    repository: &mut Repository,
    body: impl FnOnce(&Writer<'_>) -> Result<(), StorageError>,
) -> StorageError {
    repository.write(body).unwrap_err()
}

#[test]
fn a_reopened_vault_has_what_was_stored() {
    let fixture = Fixture::new();
    let id = add(&mut fixture.create(), 7);

    let mut reopened = fixture.open();
    assert_eq!(reopened.read(|r| r.meta()).unwrap(), meta());
    let (revision, stored) = reopened.read(|r| r.account(id)).unwrap();
    assert_eq!(revision, Revision::new(0));
    assert_eq!(stored, account(7));
    let index = reopened.read(|r| r.index()).unwrap();
    assert_eq!(index.len(), 1);
    assert_eq!(
        index[0].1.as_ref().unwrap().description,
        account(7).description
    );
    assert_eq!(reopened.read(|r| r.sizes()).unwrap(), [(id, 4096)]);
}

#[test]
fn creating_never_touches_what_is_there() {
    let fixture = Fixture::new();
    fs::write(&fixture.path, "precious").unwrap();
    let error = Repository::create(&fixture.path, &meta()).unwrap_err();
    assert!(matches!(error, StorageError::FileAlreadyExists));
    assert_eq!(fs::read(&fixture.path).unwrap(), b"precious");
}

#[test]
fn creating_refuses_the_journal_of_a_deleted_vault() {
    let fixture = Fixture::new();
    fs::write(fixture.directory.path().join("test.vault-wal"), "old").unwrap();
    let error = Repository::create(&fixture.path, &meta()).unwrap_err();
    assert!(matches!(error, StorageError::FileAlreadyExists));
    assert!(!fixture.path.exists());
}

#[test]
fn creating_leaves_no_temporary_files() {
    let fixture = Fixture::new();
    drop(fixture.create());
    let names: Vec<_> = fs::read_dir(fixture.directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["test.vault"]);
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_read_a_vault() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    drop(fixture.create());
    let mode = fs::metadata(&fixture.path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn unusual_file_names_work() {
    let directory = tempfile::tempdir().unwrap();
    for name in ["a b%20#1.vault", "ñandú 🔑.vault", "file.vault&mode=memory"] {
        let path = directory.path().join(name);
        drop(Repository::create(&path, &meta()).unwrap());
        assert!(path.is_file());
        Repository::open(&path).unwrap();
    }
}

#[test]
fn a_missing_file_is_not_created_by_opening_it() {
    let fixture = Fixture::new();
    let error = Repository::open(&fixture.path).unwrap_err();
    assert!(matches!(error, StorageError::FileNotFound));
    assert!(!fixture.path.exists());
}

#[test]
fn files_of_other_programs_are_refused_untouched() {
    let fixture = Fixture::new();
    let refused = |path: &Path| {
        let error = Repository::open(path).unwrap_err();
        assert!(matches!(error, StorageError::NotAVault), "{error:?}");
    };
    refused(fixture.directory.path());
    for contents in ["", "short", &"not a database ".repeat(1000)] {
        fs::write(&fixture.path, contents).unwrap();
        refused(&fixture.path);
        assert_eq!(fs::read(&fixture.path).unwrap(), contents.as_bytes());
    }

    // A database with changes still in its write-ahead log, which opening
    // it normally would move into the file.
    let other = fixture.directory.path().join("other.db");
    let connection = Connection::open(&other).unwrap();
    connection
        .execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t (x); INSERT INTO t VALUES (1);")
        .unwrap();
    let copy = fixture.directory.path().join("copy.db");
    let copy_wal = fixture.directory.path().join("copy.db-wal");
    fs::copy(&other, &copy).unwrap();
    fs::copy(fixture.directory.path().join("other.db-wal"), &copy_wal).unwrap();
    let before = (fs::read(&copy).unwrap(), fs::read(&copy_wal).unwrap());
    refused(&copy);
    assert_eq!(
        (fs::read(&copy).unwrap(), fs::read(&copy_wal).unwrap()),
        before
    );
}

#[test]
fn newer_and_damaged_vaults_are_told_apart() {
    let meta_error = |sql: &str| {
        let fixture = Fixture::new();
        drop(fixture.create());
        fixture.tamper(sql);
        fixture.open().read(|r| r.meta()).unwrap_err()
    };
    assert!(matches!(
        meta_error("UPDATE vault_meta SET version = 2"),
        StorageError::UnsupportedVersion(2)
    ));
    for sql in [
        "UPDATE vault_meta SET version = 0",
        "UPDATE vault_meta SET kdf_memory_kib = 4294967295",
        "UPDATE vault_meta SET kdf_iterations = -1",
        "UPDATE vault_meta SET kdf_salt = x'00'",
        "UPDATE vault_meta SET verifier = 'text'",
        "UPDATE vault_meta SET verifier_iv = x'00'",
        "UPDATE vault_meta SET verifier_tag = x'00'",
        "UPDATE vault_meta SET key_epoch = 'text'",
        "UPDATE vault_meta SET kdf_parallelism = 'text'",
        "UPDATE vault_meta SET version = 'text'",
        "ALTER TABLE vault_meta RENAME COLUMN kdf_salt TO other",
        "DELETE FROM vault_meta",
        "DROP TABLE vault_meta",
    ] {
        let error = meta_error(sql);
        assert!(
            matches!(error, StorageError::Corrupted(_)),
            "{sql}: {error:?}"
        );
    }
}

#[test]
fn oversized_fields_are_not_loaded() {
    let fixture = Fixture::new();
    let id = add(&mut fixture.create(), 1);
    fixture.tamper("UPDATE accounts SET data = zeroblob(50000000)");
    let error = fixture.open().read(|r| r.account(id)).unwrap_err();
    assert!(matches!(error, StorageError::Corrupted(_)));
}

#[test]
fn a_damaged_row_does_not_hide_the_others() {
    let fixture = Fixture::new();
    let mut repository = fixture.create();
    let damaged = add(&mut repository, 1);
    let healthy = add(&mut repository, 2);
    drop(repository);
    fixture.tamper("UPDATE accounts SET iv_description = x'00' WHERE position = 0");
    let index = fixture.open().read(|r| r.index()).unwrap();
    assert_eq!(index[0], (damaged, None));
    assert_eq!(index[1].0, healthy);
    assert!(index[1].1.is_some());
}

#[test]
fn edits_require_the_current_revision() {
    let fixture = Fixture::new();
    let mut repository = fixture.create();
    let id = add(&mut repository, 1);
    let mut edited = account(1);
    edited.fields.ciphertext = vec![9; 8192];

    let first = Revision::new(0);
    let second = repository.write(|w| w.edit(id, first, &edited)).unwrap();
    assert_ne!(first, second);
    assert_eq!(
        repository.read(|r| r.account(id)).unwrap(),
        (second, edited.clone())
    );

    let stale = write_error(&mut repository, |w| {
        w.edit(id, first, &account(1)).map(drop)
    });
    assert!(matches!(stale, StorageError::Conflict));
    assert_eq!(repository.read(|r| r.account(id)).unwrap().1, edited);

    let missing = AccountId::new(99);
    let error = write_error(&mut repository, |w| {
        w.edit(missing, first, &account(1)).map(drop)
    });
    assert!(matches!(error, StorageError::AccountNotFound));
}

#[test]
fn moving_and_removing_keep_the_list_in_order() {
    let fixture = Fixture::new();
    let mut repository = fixture.create();
    let ids: Vec<_> = (0..5).map(|byte| add(&mut repository, byte)).collect();
    let (a, b, c, d) = (ids[0], ids[1], ids[2], ids[3]);
    let last = ids[4];

    repository.write(|w| w.move_to(b, 3)).unwrap();
    assert_eq!(order(&mut repository), [a, c, d, b, last]);
    repository.write(|w| w.move_to(last, 0)).unwrap();
    assert_eq!(order(&mut repository), [last, a, c, d, b]);
    repository.write(|w| w.move_to(c, 2)).unwrap();
    assert_eq!(order(&mut repository), [last, a, c, d, b]);

    repository.write(|w| w.remove(a)).unwrap();
    assert_eq!(order(&mut repository), [last, c, d, b]);
    // Positions must still be dense for this to land at the end.
    repository.write(|w| w.move_to(last, 3)).unwrap();
    assert_eq!(order(&mut repository), [c, d, b, last]);

    let error = write_error(&mut repository, |w| w.move_to(c, 4));
    assert!(matches!(error, StorageError::InvalidPosition));
    let error = write_error(&mut repository, |w| w.remove(a));
    assert!(matches!(error, StorageError::AccountNotFound));
    assert_eq!(order(&mut repository), [c, d, b, last]);
}

#[test]
fn ids_are_never_reused() {
    let fixture = Fixture::new();
    let mut repository = fixture.create();
    let removed = add(&mut repository, 1);
    repository.write(|w| w.remove(removed)).unwrap();
    assert_ne!(add(&mut repository, 2), removed);
}

#[test]
fn a_failed_write_leaves_nothing_behind() {
    let fixture = Fixture::new();
    let mut repository = fixture.create();
    let id = add(&mut repository, 1);
    write_error(&mut repository, |w| {
        w.add(&account(2))?;
        w.remove(id)?;
        assert_eq!(w.reader().count()?, 1);
        Err(StorageError::Conflict)
    });
    assert_eq!(order(&mut repository), [id]);
    assert_eq!(repository.read(|r| r.account(id)).unwrap().1, account(1));
}

#[test]
fn a_read_sees_one_moment_even_if_others_write() {
    let fixture = Fixture::new();
    let mut reader = fixture.create();
    let mut writer = fixture.open();
    reader
        .read(|r| {
            assert_eq!(r.count()?, 0);
            add(&mut writer, 1);
            assert_eq!(r.count()?, 0);
            Ok::<_, StorageError>(())
        })
        .unwrap();
    assert_eq!(reader.read(|r| r.count()).unwrap(), 1);
}

#[test]
fn a_second_writer_waits_and_then_gives_up() {
    let fixture = Fixture::new();
    let mut first = fixture.create();
    let mut second = fixture.open();
    second.set_busy_timeout(Duration::from_millis(20)).unwrap();
    first
        .write(|w| {
            w.add(&account(1))?;
            let error = write_error(&mut second, |w| w.add(&account(2)).map(drop));
            assert!(matches!(error, StorageError::Busy));
            Ok::<_, StorageError>(())
        })
        .unwrap();
    add(&mut second, 2);
    assert_eq!(first.read(|r| r.count()).unwrap(), 2);
}

/// Opening a file must not drop the locks that this process already holds.
#[cfg(unix)]
#[test]
fn opening_again_does_not_break_the_locks() {
    let fixture = Fixture::new();
    let mut first = fixture.create();
    first
        .write(|w| {
            w.add(&account(1))?;
            drop(fixture.open());
            let mut second = fixture.open();
            second.set_busy_timeout(Duration::ZERO)?;
            let error = write_error(&mut second, |w| w.add(&account(2)).map(drop));
            assert!(matches!(error, StorageError::Busy));
            Ok::<_, StorageError>(())
        })
        .unwrap();
}

#[test]
fn only_changes_by_others_change_the_data_version() {
    let fixture = Fixture::new();
    let mut ours = fixture.create();
    let mut theirs = fixture.open();
    let before = ours.data_version().unwrap();
    add(&mut ours, 1);
    assert_eq!(ours.data_version().unwrap(), before);
    add(&mut theirs, 2);
    assert_ne!(ours.data_version().unwrap(), before);
}

#[test]
fn compacting_shrinks_the_file_and_erases_removed_accounts() {
    let fixture = Fixture::new();
    let mut repository = fixture.create();
    let mut large = account(0xAB);
    large.fields.ciphertext = vec![0xAB; 1 << 20];
    let removed = repository.write(|w| w.add(&large)).unwrap();
    let kept = add(&mut repository, 1);
    repository.flush_log();
    let size = || fs::metadata(&fixture.path).unwrap().len();
    let before = size();

    repository.write(|w| w.remove(removed)).unwrap();
    repository.flush_log();
    let contents = fs::read(&fixture.path).unwrap();
    assert!(!contents.windows(64).any(|window| window == [0xAB; 64]));

    repository.compact().unwrap();
    assert!(size() < before / 2);
    drop(repository);
    assert_eq!(order(&mut fixture.open()), [kept]);
}

#[test]
fn damage_to_any_part_of_an_account_is_reported() {
    for damage in [
        "uid = x'00'",
        "revision = 'text'",
        "description = x'00'",
        "iv_description = x'00'",
        "tag_description = x'00'",
        "data = x'00'",
        "data = 'text'",
        "iv_data = x'00'",
        "tag_data = x'00'",
    ] {
        let fixture = Fixture::new();
        let id = add(&mut fixture.create(), 1);
        fixture.tamper(&format!("UPDATE accounts SET {damage}"));
        let error = fixture.open().read(|r| r.account(id)).unwrap_err();
        assert!(
            matches!(error, StorageError::Corrupted(_)),
            "{damage}: {error:?}"
        );
    }
}

#[test]
fn a_vault_without_its_tables_is_damaged() {
    let fixture = Fixture::new();
    let mut repository = fixture.create();
    let id = add(&mut repository, 1);
    drop(repository);
    fixture.tamper("DROP TABLE accounts; DELETE FROM vault_meta;");

    let mut repository = fixture.open();
    let first = Revision::new(0);
    let errors = [
        repository.read(|r| r.count()).unwrap_err(),
        repository.read(|r| r.index()).unwrap_err(),
        repository.read(|r| r.sizes()).unwrap_err(),
        repository.read(|r| r.account(id)).unwrap_err(),
        repository.write(|w| w.add(&account(2))).unwrap_err(),
        repository
            .write(|w| w.edit(id, first, &account(1)))
            .unwrap_err(),
        write_error(&mut repository, |w| w.reseal(id, first, &account(1))),
        write_error(&mut repository, |w| w.remove(id)),
        write_error(&mut repository, |w| w.move_to(id, 0)),
        write_error(&mut repository, |w| w.update_meta(&meta())),
    ];
    for error in errors {
        assert!(matches!(error, StorageError::Corrupted(_)), "{error:?}");
    }
}

#[test]
fn a_malformed_database_is_damaged() {
    let fixture = Fixture::new();
    let id = add(&mut fixture.create(), 1);
    // Everything but the first page, which holds the header and the schema.
    let mut contents = fs::read(&fixture.path).unwrap();
    contents[4096..].fill(0xff);
    fs::write(&fixture.path, contents).unwrap();
    let error = fixture.open().read(|r| r.account(id)).unwrap_err();
    assert!(matches!(error, StorageError::Corrupted(_)), "{error:?}");
}

#[test]
fn an_account_keeps_its_uid() {
    let fixture = Fixture::new();
    let mut repository = fixture.create();
    let id = add(&mut repository, 1);
    let first = Revision::new(0);
    // Two accounts with one uid could have their contents swapped.
    let error = repository.write(|w| w.add(&account(1))).unwrap_err();
    assert!(matches!(error, StorageError::Database(_)), "{error:?}");
    let error = write_error(&mut repository, |w| w.reseal(id, first, &account(2)));
    assert!(matches!(error, StorageError::AccountNotFound));
    assert_eq!(repository.read(|r| r.account(id)).unwrap().1, account(1));
}

#[test]
fn an_exhausted_revision_does_not_wrap_around() {
    let fixture = Fixture::new();
    let id = add(&mut fixture.create(), 1);
    fixture.tamper("UPDATE accounts SET revision = 9223372036854775807");
    let error = write_error(&mut fixture.open(), |w| {
        w.edit(id, Revision::new(i64::MAX), &account(1)).map(drop)
    });
    assert!(matches!(error, StorageError::Corrupted(_)));
}

#[test]
fn compacting_gives_up_while_another_program_writes() {
    let fixture = Fixture::new();
    let mut first = fixture.create();
    let second = fixture.open();
    second.set_busy_timeout(Duration::ZERO).unwrap();
    first
        .write(|_| {
            assert!(matches!(second.compact(), Err(StorageError::Busy)));
            Ok::<_, StorageError>(())
        })
        .unwrap();
    second.compact().unwrap();
}

#[test]
fn unusable_paths_are_errors() {
    let fixture = Fixture::new();
    let missing = fixture.directory.path().join("missing").join("a.vault");
    for path in [Path::new(""), Path::new("nul\0byte"), &missing] {
        let error = Repository::create(path, &meta()).unwrap_err();
        assert!(matches!(error, StorageError::Io(_)), "{path:?}: {error:?}");
    }
    let error = Repository::open(Path::new("nul\0byte")).unwrap_err();
    assert!(matches!(error, StorageError::Io(_)));
}

#[test]
fn damaged_places_and_revisions_stop_changes() {
    let fixture = Fixture::new();
    let id = add(&mut fixture.create(), 1);
    fixture.tamper("UPDATE accounts SET position = 'text', revision = 'text'");
    let mut repository = fixture.open();
    for error in [
        write_error(&mut repository, |w| w.move_to(id, 0)),
        write_error(&mut repository, |w| w.remove(id)),
        write_error(&mut repository, |w| {
            w.edit(id, Revision::new(0), &account(1)).map(drop)
        }),
    ] {
        assert!(matches!(error, StorageError::Corrupted(_)), "{error:?}");
    }
}

#[test]
fn a_change_the_database_refuses_is_reported() {
    let fixture = Fixture::new();
    let mut repository = fixture.create();
    let id = add(&mut repository, 1);
    add(&mut repository, 2);
    drop(repository);
    fixture.tamper("CREATE UNIQUE INDEX one_description ON accounts(description)");
    let mut repository = fixture.open();
    let mut same_description = account(1);
    same_description.description = account(2).description;
    let error = write_error(&mut repository, |w| {
        w.reseal(id, Revision::new(0), &same_description)
    });
    assert!(matches!(error, StorageError::Database(_)), "{error:?}");
    assert_eq!(repository.read(|r| r.account(id)).unwrap().1, account(1));
}
