//! Moving accounts between vaults.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

mod common;

use std::fs;
use std::path::PathBuf;

use common::{Fixture, PASSWORD, account, cheap, descriptions, value};
use pm_core::{Error, Vault};
use pm_crypto::{EncryptionKey, Salt};
use pm_model::export::{ExportHeader, ExportKeyInfo, PayloadWriter, payload_size};

struct Exported {
    fixture: Fixture,
    file: PathBuf,
}

/// An export with the accounts "a" and "b".
fn exported() -> Exported {
    let fixture = Fixture::new();
    let file = fixture.directory.path().join("backup.pmexport");
    let mut vault = fixture.create();
    vault.add(&account("a", "1")).unwrap();
    vault.add(&account("b", "2")).unwrap();
    vault.export(&file).unwrap();
    Exported { fixture, file }
}

/// A vault with another password that already has an account.
fn target(exported: &Exported) -> Vault {
    let path = exported.fixture.directory.path().join("target.vault");
    let mut vault = Vault::create(path, "target password", cheap()).unwrap();
    vault.add(&account("existing", "0")).unwrap();
    vault
}

#[test]
fn an_export_can_be_imported_into_another_vault() {
    let exported = exported();
    let mut target = target(&exported);
    assert_eq!(target.import(&exported.file, PASSWORD).unwrap(), 2);
    assert_eq!(descriptions(&mut target), ["existing", "a", "b"]);
    let last = target.index().unwrap().entries().last().unwrap().id;
    assert_eq!(value(&mut target, last), "2");

    // Importing twice duplicates the accounts instead of failing.
    assert_eq!(target.import(&exported.file, PASSWORD).unwrap(), 2);
    assert_eq!(target.count().unwrap(), 5);
}

#[test]
fn an_export_keeps_the_password_it_was_made_with() {
    let exported = exported();
    let mut source = exported.fixture.unlock();
    source.change_password(PASSWORD, "new", None).unwrap();
    let mut target = target(&exported);
    let result = target.import(&exported.file, "new");
    assert!(matches!(result, Err(Error::WrongPassword)));
    assert_eq!(target.import(&exported.file, PASSWORD).unwrap(), 2);
}

#[test]
fn an_empty_vault_can_be_exported() {
    let fixture = Fixture::new();
    let file = fixture.directory.path().join("empty.pmexport");
    let mut vault = fixture.create();
    vault.export(&file).unwrap();
    assert_eq!(vault.import(&file, PASSWORD).unwrap(), 0);
}

#[test]
fn exporting_never_overwrites() {
    let exported = exported();
    let before = fs::read(&exported.file).unwrap();
    let result = exported.fixture.unlock().export(&exported.file);
    assert!(matches!(result, Err(Error::FileAlreadyExists)));
    assert_eq!(fs::read(&exported.file).unwrap(), before);
}

#[test]
fn exports_hold_nothing_readable() {
    let fixture = Fixture::new();
    let file = fixture.directory.path().join("backup.pmexport");
    let mut vault = fixture.create();
    vault.add(&account("MyDescription", "MyPassword")).unwrap();
    vault.export(&file).unwrap();
    let contents = fs::read(&file).unwrap();
    for secret in ["MyDescription", "MyPassword"] {
        let found = contents
            .windows(secret.len())
            .any(|window| window == secret.as_bytes());
        assert!(!found);
    }
}

#[test]
fn altered_files_add_nothing() {
    let exported = exported();
    let mut target = target(&exported);
    let valid = fs::read(&exported.file).unwrap();
    let mut import = |contents: &[u8]| {
        fs::write(&exported.file, contents).unwrap();
        let error = target.import(&exported.file, PASSWORD).unwrap_err();
        assert_eq!(descriptions(&mut target), ["existing"]);
        error
    };

    // Any change after the version: salt, costs, nonce, tag and payload.
    for position in [12, 28, 40, 52, 68, valid.len() - 1] {
        let mut altered = valid.clone();
        altered[position] ^= 1;
        let error = import(&altered);
        assert!(
            matches!(error, Error::WrongPassword),
            "{position}: {error:?}"
        );
    }
    let error = import(&valid[..valid.len() - 1]);
    assert!(matches!(error, Error::WrongPassword));

    assert!(matches!(import(b""), Error::Corrupted(_)));
    assert!(matches!(import(&valid[..67]), Error::Corrupted(_)));
    assert!(matches!(import(&[b'x'; 100]), Error::Corrupted(_)));
    let mut newer = valid.clone();
    newer[8] = 2;
    assert!(matches!(import(&newer), Error::UnsupportedVersion));
}

#[test]
fn a_damaged_account_stops_an_export() {
    let exported = exported();
    exported
        .fixture
        .tamper("UPDATE accounts SET tag_data = zeroblob(16) WHERE position = 1");
    let file = exported.fixture.directory.path().join("second.pmexport");
    let result = exported.fixture.unlock().export(&file);
    assert!(matches!(result, Err(Error::AccountDamaged(_))));
    assert!(!file.exists());
}

#[test]
fn a_missing_export_is_reported_as_such() {
    let exported = exported();
    let missing = exported.fixture.directory.path().join("missing");
    let result = target(&exported).import(missing, PASSWORD);
    assert!(matches!(result, Err(Error::FileNotFound)));
}

/// An export of `payload` that is encrypted correctly, whatever it holds.
fn seal_export(mut payload: Vec<u8>) -> Vec<u8> {
    let key_info = ExportKeyInfo {
        salt: Salt::from_bytes([1; 16]),
        kdf_params: cheap(),
    };
    let key =
        EncryptionKey::derive(PASSWORD.as_bytes(), &key_info.salt, key_info.kdf_params).unwrap();
    let seal = key.encrypt(&key_info.context(), &mut payload).unwrap();
    let mut file = ExportHeader { key_info, seal }.encode();
    file.append(&mut payload);
    file
}

#[test]
fn an_export_with_one_bad_account_adds_none() {
    let exported = exported();
    let mut target = target(&exported);
    let good = account("good", "1");
    let size = payload_size([good.encoded_fields().len(); 2]).unwrap();
    let mut payload = vec![0; size];
    let mut writer = PayloadWriter::new(&mut payload, 2).unwrap();
    writer.push(&good).unwrap();
    writer.push(&good).unwrap();

    fs::write(&exported.file, seal_export(payload.clone())).unwrap();
    assert_eq!(target.import(&exported.file, PASSWORD).unwrap(), 2);

    // The padding at the end of the second account.
    payload[size - 1] = 1;
    for bad in [payload, vec![0; 3]] {
        fs::write(&exported.file, seal_export(bad)).unwrap();
        let result = target.import(&exported.file, PASSWORD);
        assert!(matches!(result, Err(Error::Corrupted(_))));
        assert_eq!(descriptions(&mut target), ["existing", "good", "good"]);
    }
}

#[test]
fn a_vault_too_large_to_export_is_refused() {
    let fixture = Fixture::new();
    drop(fixture.create());
    // A view, so that the file need not be that large.
    fixture.tamper(
        "DROP TABLE accounts; \
         CREATE VIEW accounts AS SELECT 1 AS id, 0 AS position, zeroblob(300000000) AS data;",
    );
    let file = fixture.directory.path().join("backup.pmexport");
    let result = fixture.unlock().export(&file);
    assert!(matches!(result, Err(Error::ExportTooLarge)), "{result:?}");
    assert!(!file.exists());
}
