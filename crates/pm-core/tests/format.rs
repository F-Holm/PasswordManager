//! Files written by earlier builds must keep opening.
//!
//! If these tests fail, the file format changed: restore it, or raise its
//! version and migrate. Never regenerate the fixtures to make them pass.
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{Fixture, cheap};
use pm_core::{Account, FieldKind, LockedVault, Vault};

const FIXTURE_PASSWORD: &str = "fixture password ñ";

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn expected() -> Vec<Account> {
    vec![
        Account::builder("Bank ñ")
            .field(FieldKind::TEXT, "user", "me")
            .field(FieldKind::EMAIL, "mail", "me@example.com")
            .field(FieldKind::URL, "site", "https://example.com")
            .field(FieldKind::NOTE, "note", "two\nlines")
            .field(FieldKind::TOTP, "code", "JBSWY3DPEHPK3PXP")
            .field(FieldKind::from_code(77), "future", "")
            .build()
            .unwrap(),
        Account::builder("").build().unwrap(),
    ]
}

fn assert_expected(vault: &mut Vault) {
    let index = vault.index().unwrap();
    let ids: Vec<_> = index.entries().map(|entry| entry.id).collect();
    assert_eq!(ids.len(), expected().len());
    for (id, expected) in ids.into_iter().zip(expected()) {
        let account = vault.get(id).unwrap().account;
        assert_eq!(account.description(), expected.description());
        assert!(account.fields().eq(expected.fields()));
    }
}

#[test]
fn a_version_1_vault_opens() {
    let copy = Fixture::new();
    fs::copy(fixture_path("v1.vault"), &copy.path).unwrap();
    assert_expected(
        &mut LockedVault::new(&copy.path)
            .unlock(FIXTURE_PASSWORD)
            .unwrap(),
    );
}

#[test]
fn a_version_1_export_imports() {
    let mut vault = Fixture::new().create();
    vault
        .import(fixture_path("v1.pmexport"), FIXTURE_PASSWORD)
        .unwrap();
    assert_expected(&mut vault);
}

/// Writes the fixtures of a new format version. Refuses to replace any.
#[test]
#[ignore = "run by hand, only when adding a format version"]
fn write_fixtures() {
    fs::create_dir_all(fixture_path("")).unwrap();
    let mut vault = Vault::create(fixture_path("v1.vault"), FIXTURE_PASSWORD, cheap()).unwrap();
    for account in expected() {
        vault.add(&account).unwrap();
    }
    vault.export(fixture_path("v1.pmexport")).unwrap();
}
