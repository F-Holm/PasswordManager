//! Helpers shared by the integration tests.
#![allow(dead_code, unreachable_pub, clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use pm_core::{Account, AccountId, FieldKind, KdfParams, LockedVault, Vault};
use tempfile::TempDir;

pub const PASSWORD: &str = "correct horse battery staple";

/// The cheapest costs, to keep the tests fast.
pub fn cheap() -> KdfParams {
    KdfParams::new(8, 1, 1).unwrap()
}

pub struct Fixture {
    pub directory: TempDir,
    pub path: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("test.vault");
        Self { directory, path }
    }

    pub fn create(&self) -> Vault {
        Vault::create(&self.path, PASSWORD, cheap()).unwrap()
    }

    pub fn unlock(&self) -> Vault {
        LockedVault::new(&self.path).unlock(PASSWORD).unwrap()
    }

    /// Changes the closed vault without the core.
    pub fn tamper(&self, sql: &str) {
        tamper(&self.path, sql);
    }
}

pub fn tamper(path: &Path, sql: &str) {
    rusqlite::Connection::open(path)
        .unwrap()
        .execute_batch(sql)
        .unwrap();
}

pub fn account(description: &str, value: &str) -> Account {
    Account::builder(description)
        .field(FieldKind::TEXT, "password", value)
        .build()
        .unwrap()
}

pub fn value(vault: &mut Vault, id: AccountId) -> String {
    let record = vault.get(id).unwrap();
    record.account.fields().next().unwrap().value.to_owned()
}

pub fn descriptions(vault: &mut Vault) -> Vec<String> {
    let index = vault.index().unwrap();
    index
        .entries()
        .map(|entry| entry.description.to_owned())
        .collect()
}
