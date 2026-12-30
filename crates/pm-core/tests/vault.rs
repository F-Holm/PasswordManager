//! One program using a vault.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

mod common;

use std::fs;

use common::{Fixture, PASSWORD, account, cheap, descriptions, tamper, value};
use pm_core::{Error, KdfParams, LockedVault, Vault};

fn assert_send<T: Send>() {}

#[test]
fn vaults_can_be_handed_to_another_thread() {
    assert_send::<Vault>();
    assert_send::<Error>();
}

#[test]
fn an_unlocked_vault_has_what_was_stored() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    let id = vault.add(&account("Bank", "s3cret")).unwrap();
    let mut vault = vault.lock().unlock(PASSWORD).unwrap();
    assert_eq!(vault.count().unwrap(), 1);
    assert_eq!(value(&mut vault, id), "s3cret");
    assert_eq!(descriptions(&mut vault), ["Bank"]);
    assert!(!vault.index().unwrap().is_empty());
    vault.remove(id).unwrap();
    assert!(vault.index().unwrap().is_empty());
}

#[test]
fn vaults_remember_where_they_are() {
    let fixture = Fixture::new();
    let vault = fixture.create();
    assert_eq!(vault.path(), fixture.path);
    assert_eq!(vault.lock().path(), fixture.path);
}

#[test]
fn nothing_readable_is_written_to_disk() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    vault.add(&account("MyDescription", "MyPassword")).unwrap();
    for entry in fs::read_dir(fixture.directory.path()).unwrap() {
        let contents = fs::read(entry.unwrap().path()).unwrap();
        for secret in ["MyDescription", "MyPassword", PASSWORD] {
            let found = contents
                .windows(secret.len())
                .any(|window| window == secret.as_bytes());
            assert!(!found, "{secret}");
        }
    }
}

#[test]
fn only_the_right_password_opens_a_vault() {
    let fixture = Fixture::new();
    drop(fixture.create());
    let locked = LockedVault::new(&fixture.path);
    for wrong in ["", "wrong", &PASSWORD.to_uppercase()] {
        assert!(matches!(locked.unlock(wrong), Err(Error::WrongPassword)));
    }
    locked.unlock(PASSWORD).unwrap();
}

#[test]
fn creating_checks_the_password_and_the_path() {
    let fixture = Fixture::new();
    let error = Vault::create(&fixture.path, "", cheap()).unwrap_err();
    assert!(matches!(error, Error::EmptyPassword));
    assert!(!fixture.path.exists());

    fixture.create().add(&account("kept", "")).unwrap();
    let error = Vault::create(&fixture.path, "other", cheap()).unwrap_err();
    assert!(matches!(error, Error::FileAlreadyExists));
    assert_eq!(descriptions(&mut fixture.unlock()), ["kept"]);
}

#[test]
fn a_missing_vault_is_reported_as_such() {
    let fixture = Fixture::new();
    let result = LockedVault::new(&fixture.path).unlock(PASSWORD);
    assert!(matches!(result, Err(Error::FileNotFound)));
}

#[test]
fn an_edit_needs_the_revision_that_was_read() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    let id = vault.add(&account("a", "1")).unwrap();
    let read = vault.get(id).unwrap().revision;

    let second = vault.edit(id, read, &account("b", "2")).unwrap();
    assert_eq!(vault.get(id).unwrap().revision, second);
    let result = vault.edit(id, read, &account("c", "3"));
    assert!(matches!(result, Err(Error::Conflict)));
    assert_eq!(value(&mut vault, id), "2");

    vault.overwrite(id, &account("d", "4")).unwrap();
    assert_eq!(value(&mut vault, id), "4");
    assert_eq!(descriptions(&mut vault), ["d"]);
}

#[test]
fn removed_accounts_are_gone() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    let id = vault.add(&account("a", "1")).unwrap();
    let revision = vault.get(id).unwrap().revision;
    vault.remove(id).unwrap();
    assert!(matches!(vault.get(id), Err(Error::AccountNotFound)));
    assert!(matches!(vault.remove(id), Err(Error::AccountNotFound)));
    let result = vault.edit(id, revision, &account("a", "1"));
    assert!(matches!(result, Err(Error::AccountNotFound)));
}

#[test]
fn the_index_follows_the_list_order() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    for description in ["a", "b", "c"] {
        vault.add(&account(description, "")).unwrap();
    }
    let index = vault.index().unwrap();
    let last = index.entries().last().unwrap();
    assert_eq!((last.description, last.position), ("c", 2));
    vault.move_to(last.id, 0).unwrap();
    assert_eq!(descriptions(&mut vault), ["c", "a", "b"]);
    let result = vault.move_to(last.id, 3);
    assert!(matches!(result, Err(Error::InvalidPosition)));
}

#[test]
fn searching_ignores_marks_and_the_case_of_every_letter() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    for description in ["Banco Nación", "PINGÜINO", "Peña", "Cafe\u{301}", "Ελλάδα"] {
        vault.add(&account(description, "")).unwrap();
    }
    let index = vault.index().unwrap();
    let search = |query: &str| -> Vec<_> { index.search(query).map(|e| e.position).collect() };
    assert_eq!(search("nacion"), [0]);
    assert_eq!(search("NACIÓN"), [0]);
    assert_eq!(search("pinguino"), [1]);
    assert_eq!(search("pingüíno"), [1]);
    assert_eq!(search("pena"), [2]);
    assert_eq!(search("café"), [3]);
    assert_eq!(search("ΕΛΛΑΔΑ"), [4]);
    assert_eq!(search("nacional"), [0; 0]);
}

#[test]
fn searching_ignores_ascii_case() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    for description in ["GitHub work", "Correo", "github", ""] {
        vault.add(&account(description, "")).unwrap();
    }
    let index = vault.index().unwrap();
    let search = |query: &str| -> Vec<_> { index.search(query).map(|e| e.position).collect() };
    assert_eq!(search("GITHUB"), [0, 2]);
    assert_eq!(search("hub w"), [0]);
    assert_eq!(search("nothing"), [0; 0]);
    assert_eq!(search(&"long".repeat(100)), [0; 0]);
    assert_eq!(search(""), [0, 1, 2, 3]);
}

#[test]
fn a_new_password_replaces_the_old_one() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    let id = vault.add(&account("Bank", "s3cret")).unwrap();
    let revision = vault.get(id).unwrap().revision;

    let costs = KdfParams::new(16, 2, 1).unwrap();
    vault.change_password(PASSWORD, "new", Some(costs)).unwrap();
    // The same session goes on, and what it had read is still current.
    vault.edit(id, revision, &account("Bank", "newer")).unwrap();

    let locked = vault.lock();
    assert!(matches!(locked.unlock(PASSWORD), Err(Error::WrongPassword)));
    let mut vault = locked.unlock("new").unwrap();
    assert_eq!(value(&mut vault, id), "newer");
}

#[test]
fn a_failed_password_change_changes_nothing() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    let healthy = vault.add(&account("healthy", "1")).unwrap();
    let damaged = vault.add(&account("damaged", "2")).unwrap();
    let result = vault.change_password("wrong", "new", None);
    assert!(matches!(result, Err(Error::WrongPassword)));
    let result = vault.change_password(PASSWORD, "", None);
    assert!(matches!(result, Err(Error::EmptyPassword)));

    // This one fails half-way, after the first account was encrypted again.
    drop(vault);
    fixture.tamper("UPDATE accounts SET tag_data = zeroblob(16) WHERE position = 1");
    let mut vault = fixture.unlock();
    let result = vault.change_password(PASSWORD, "new", None);
    assert!(matches!(result, Err(Error::AccountDamaged(id)) if id == damaged));
    assert_eq!(value(&mut vault, healthy), "1");

    vault.remove(damaged).unwrap();
    vault.change_password(PASSWORD, "new", None).unwrap();
}

#[test]
fn a_damaged_account_does_not_hide_the_others() {
    for sql in [
        "UPDATE accounts SET tag_description = zeroblob(16) WHERE position = 0",
        "UPDATE accounts SET description = x'00' WHERE position = 0",
        "UPDATE accounts SET uid = zeroblob(16) WHERE position = 0",
    ] {
        let fixture = Fixture::new();
        let mut vault = fixture.create();
        let damaged = vault.add(&account("damaged", "1")).unwrap();
        let healthy = vault.add(&account("healthy", "2")).unwrap();
        drop(vault);
        fixture.tamper(sql);

        let mut vault = fixture.unlock();
        let index = vault.index().unwrap();
        assert_eq!(index.damaged(), [damaged], "{sql}");
        let entry = index.entries().next().unwrap();
        assert_eq!((entry.id, entry.position), (healthy, 1));
        let result = vault.get(damaged);
        assert!(matches!(result, Err(Error::AccountDamaged(id)) if id == damaged));
        assert_eq!(value(&mut vault, healthy), "2");
    }
}

#[test]
fn parts_of_accounts_cannot_be_swapped() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    let first = vault.add(&account("mail", "public")).unwrap();
    vault.add(&account("bank", "private")).unwrap();
    drop(vault);
    // Give the first account the fields of the second.
    fixture.tamper(
        "UPDATE accounts SET (data, iv_data, tag_data) = \
         (SELECT data, iv_data, tag_data FROM accounts WHERE position = 1) \
         WHERE position = 0",
    );
    let result = fixture.unlock().get(first);
    assert!(matches!(result, Err(Error::AccountDamaged(_))));
}

#[test]
fn accounts_of_another_vault_are_not_accepted() {
    let (ours, theirs) = (Fixture::new(), Fixture::new());
    let id = ours.create().add(&account("ours", "")).unwrap();
    // Even with the same password, the salt makes the keys differ.
    theirs.create().add(&account("theirs", "")).unwrap();
    tamper(
        &ours.path,
        &format!(
            "ATTACH '{}' AS other; DELETE FROM accounts; \
             INSERT INTO accounts SELECT * FROM other.accounts;",
            theirs.path.display()
        ),
    );
    let result = ours.unlock().get(id);
    assert!(matches!(result, Err(Error::AccountDamaged(_))));
}

#[test]
fn compacting_keeps_every_account() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    let ids: Vec<_> = (0..20)
        .map(|i| vault.add(&account(&i.to_string(), "x")).unwrap())
        .collect();
    for id in &ids[1..] {
        vault.remove(*id).unwrap();
    }
    vault.compact().unwrap();
    assert_eq!(value(&mut vault, ids[0]), "x");
}

#[test]
fn debug_output_hides_secrets() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    let id = vault.add(&account("Bank", "s3cret")).unwrap();
    let index = vault.index().unwrap();
    let outputs = [
        format!("{vault:?}"),
        format!("{index:?}"),
        format!("{:?}", index.entries().next()),
        format!("{:?}", vault.get(id).unwrap()),
    ];
    for output in outputs {
        assert!(
            !output.contains("Bank") && !output.contains("s3cret"),
            "{output}"
        );
    }
}

#[test]
fn an_unreadable_account_can_be_removed_but_not_replaced() {
    let fixture = Fixture::new();
    let id = fixture.create().add(&account("damaged", "1")).unwrap();
    fixture.tamper("UPDATE accounts SET uid = x'00'");
    let mut vault = fixture.unlock();
    let result = vault.overwrite(id, &account("new", "2"));
    assert!(matches!(result, Err(Error::AccountDamaged(damaged)) if damaged == id));
    vault.remove(id).unwrap();
    assert_eq!(vault.count().unwrap(), 0);
}

#[test]
fn an_unexpected_failure_of_the_database_is_reported() {
    let fixture = Fixture::new();
    let mut vault = fixture.create();
    vault.add(&account("a", "1")).unwrap();
    drop(vault);
    fixture.tamper("CREATE UNIQUE INDEX one_account ON accounts(length(data))");
    let mut vault = fixture.unlock();
    let result = vault.add(&account("b", "2"));
    assert!(matches!(result, Err(Error::Database(_))), "{result:?}");
    assert_eq!(vault.count().unwrap(), 1);
}
