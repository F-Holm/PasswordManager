//! Creating and reading plain files.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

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

#[test]
fn unusable_paths_are_errors() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing").join("file");
    for path in [Path::new(""), Path::new("nul\0byte"), &missing] {
        assert!(
            matches!(create_file(path, b"x"), Err(StorageError::Io(_))),
            "{path:?}"
        );
    }
    let result = read_file(Path::new("nul\0byte"), 10);
    assert!(matches!(result, Err(StorageError::Io(_))));
}

#[cfg(unix)]
#[test]
fn a_directory_cannot_be_read_as_a_file() {
    let directory = tempfile::tempdir().unwrap();
    let result = read_file(directory.path(), 1 << 20);
    assert!(matches!(result, Err(StorageError::Io(_))));
}

/// The kernel's files stand in for ones that change size while being read:
/// these claim to be empty or a whole page long, whatever they hold.
#[cfg(target_os = "linux")]
#[test]
fn files_of_another_size_than_reported_are_errors() {
    for path in ["/proc/self/status", "/sys/devices/system/cpu/online"] {
        let result = read_file(Path::new(path), 1 << 20);
        assert!(matches!(result, Err(StorageError::Corrupted(_))), "{path}");
    }
}
