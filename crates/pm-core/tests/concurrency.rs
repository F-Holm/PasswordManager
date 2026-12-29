//! Several sessions using one vault at once.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

mod common;

use std::collections::HashSet;
use std::thread;

use common::{Fixture, PASSWORD, account, value};
use pm_core::{Error, Vault};

type Attempt<'a> = &'a dyn Fn(&mut Vault) -> Result<(), Error>;

#[test]
fn a_password_change_locks_the_other_sessions() {
    let fixture = Fixture::new();
    let mut ours = fixture.create();
    let id = ours.add(&account("a", "1")).unwrap();
    let revision = ours.get(id).unwrap().revision;
    fixture
        .unlock()
        .change_password(PASSWORD, "new", None)
        .unwrap();

    let file = fixture.directory.path().join("backup.pmexport");
    let attempts: [Attempt<'_>; 12] = [
        &|v| v.edit(id, revision, &account("a", "2")).map(drop),
        &|v| v.add(&account("b", "2")).map(drop),
        &|v| v.get(id).map(drop),
        &|v| v.index().map(drop),
        &|v| v.compact(),
        &|v| v.count().map(drop),
        &|v| v.overwrite(id, &account("a", "2")).map(drop),
        &|v| v.remove(id),
        &|v| v.move_to(id, 0),
        &|v| v.has_external_changes().map(drop),
        &|v| v.change_password(PASSWORD, "newer", None),
        &|v| v.export(&file),
    ];
    for attempt in attempts {
        assert!(matches!(attempt(&mut ours), Err(Error::Locked)));
    }

    assert!(!file.exists());

    let locked = ours.lock();
    assert!(matches!(locked.unlock(PASSWORD), Err(Error::WrongPassword)));
    let mut vault = locked.unlock("new").unwrap();
    assert_eq!(value(&mut vault, id), "1");
    assert_eq!(vault.count().unwrap(), 1);
}

#[test]
fn changes_by_others_are_noticed_once() {
    let fixture = Fixture::new();
    let mut ours = fixture.create();
    let mut theirs = fixture.unlock();
    ours.add(&account("ours", "")).unwrap();
    assert!(!ours.has_external_changes().unwrap());
    theirs.add(&account("theirs", "")).unwrap();
    assert!(ours.has_external_changes().unwrap());
    assert!(!ours.has_external_changes().unwrap());

    // Loading the index counts as having seen the changes.
    theirs.add(&account("theirs", "")).unwrap();
    assert_eq!(ours.index().unwrap().len(), 3);
    assert!(!ours.has_external_changes().unwrap());
}

#[test]
fn simultaneous_edits_never_lose_an_update() {
    const THREADS: usize = 4;
    const EDITS: usize = 15;
    let fixture = Fixture::new();
    let id = fixture.create().add(&account("counter", "0")).unwrap();
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                let mut vault = fixture.unlock();
                let mut done = 0;
                while done < EDITS {
                    let record = vault.get(id).unwrap();
                    let count: usize = record
                        .account
                        .fields()
                        .next()
                        .unwrap()
                        .value
                        .parse()
                        .unwrap();
                    let next = account("counter", &(count + 1).to_string());
                    match vault.edit(id, record.revision, &next) {
                        Ok(_) => done += 1,
                        Err(Error::Conflict | Error::Busy) => {}
                        Err(error) => panic!("{error}"),
                    }
                }
            });
        }
    });
    assert_eq!(
        value(&mut fixture.unlock(), id),
        (THREADS * EDITS).to_string()
    );
}

#[test]
fn simultaneous_adds_and_moves_keep_the_list_whole() {
    const THREADS: usize = 4;
    const ADDS: usize = 10;
    let fixture = Fixture::new();
    drop(fixture.create());
    let ids: Vec<_> = thread::scope(|scope| {
        let handles: Vec<_> = (0..THREADS)
            .map(|_| {
                scope.spawn(|| {
                    let mut vault = fixture.unlock();
                    (0..ADDS)
                        .map(|_| {
                            let id = vault.add(&account("x", "")).unwrap();
                            vault.move_to(id, 0).unwrap();
                            id
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect()
    });
    let mut vault = fixture.unlock();
    let index = vault.index().unwrap();
    let listed: HashSet<_> = index.entries().map(|entry| entry.id).collect();
    assert_eq!(listed.len(), THREADS * ADDS);
    assert_eq!(listed, ids.iter().copied().collect());
    // Dense positions: the last place exists and nothing is beyond it.
    vault.move_to(ids[0], THREADS * ADDS - 1).unwrap();
    assert_eq!(vault.index().unwrap().entries().last().unwrap().id, ids[0]);
}
