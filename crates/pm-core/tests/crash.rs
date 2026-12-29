//! A program that dies in the middle of a write.
#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::env;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{Fixture, PASSWORD, account, cheap};
use pm_core::{Error, LockedVault, Vault};

const PATH_VARIABLE: &str = "PM_CRASH_TEST_VAULT";
const OTHER_PASSWORD: &str = "the other password";
const ACCOUNTS: usize = 30;

fn unlock_with_either(path: &PathBuf) -> (Vault, &'static str, &'static str) {
    let locked = LockedVault::new(path);
    match locked.unlock(PASSWORD) {
        Ok(vault) => (vault, PASSWORD, OTHER_PASSWORD),
        Err(Error::WrongPassword) => {
            let vault = locked.unlock(OTHER_PASSWORD).unwrap();
            (vault, OTHER_PASSWORD, PASSWORD)
        }
        Err(error) => panic!("{error}"),
    }
}

/// Not a test of its own: the program that gets killed. It rewrites the
/// whole vault over and over.
#[test]
#[ignore = "started by a_killed_program_leaves_a_whole_vault"]
fn victim() {
    let Some(path) = env::var_os(PATH_VARIABLE).map(PathBuf::from) else {
        return;
    };
    let (mut vault, mut current, mut next) = unlock_with_either(&path);
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        vault.change_password(current, next, Some(cheap())).unwrap();
        (current, next) = (next, current);
    }
}

#[test]
fn a_killed_program_leaves_a_whole_vault() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    for i in 0..ACCOUNTS {
        vault.add(&account(&i.to_string(), "value")).unwrap();
    }
    drop(vault);

    for round in 0..12 {
        let mut victim = Command::new(env::current_exe().unwrap())
            .args(["--exact", "victim", "--ignored"])
            .env(PATH_VARIABLE, &fixture.path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // A different moment each time.
        thread::sleep(Duration::from_millis(60 + round * 17));
        assert!(
            victim.try_wait().unwrap().is_none(),
            "the victim must be running"
        );
        victim.kill().unwrap();
        victim.wait().unwrap();

        let (mut vault, ..) = unlock_with_either(&fixture.path);
        let index = vault.index().unwrap();
        assert_eq!(index.len(), ACCOUNTS);
        for entry in index.entries() {
            vault.get(entry.id).unwrap();
        }
    }
}
