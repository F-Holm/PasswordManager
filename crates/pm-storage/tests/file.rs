//! Creating and reading plain files.
#![allow(clippy::unwrap_used)]

use std::fs;

use pm_storage::{StorageError, create_file, read_file};

#[test]
fn a_created_file_reads_back() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("file");
    create_file(&path, b"contents").unwrap();
    assert_eq!(read_file(&path, 8).unwrap().as_slice(), b"contents");
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn an_existing_file_is_kept() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("file");
    fs::write(&path, "old").unwrap();
    let error = create_file(&path, b"new").unwrap_err();
    assert!(matches!(error, StorageError::FileAlreadyExists));
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn missing_and_oversized_files_are_errors() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("file");
    assert!(matches!(
        read_file(&path, 10),
        Err(StorageError::FileNotFound)
    ));
    fs::write(&path, "12345").unwrap();
    assert!(matches!(
        read_file(&path, 4),
        Err(StorageError::Corrupted(_))
    ));
}
