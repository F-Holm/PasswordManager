//! Creating files so that they appear complete or not at all.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use pm_crypto::SecretBytes;
use tempfile::{NamedTempFile, TempPath};

use crate::{Result, StorageError};

/// Creates `path` with `contents`.
///
/// The contents reach the disk under a temporary name first, so a crash
/// never leaves a partial file at `path`. Only the current user may read
/// the file where the system supports it.
///
/// # Errors
///
/// [`StorageError::FileAlreadyExists`], leaving that file alone, if `path`
/// is taken.
pub fn create_file(path: &Path, contents: &[u8]) -> Result<()> {
    let path = std::path::absolute(path)?;
    ensure_absent(&path)?;
    let mut file = NamedTempFile::new_in(parent(&path)?)?;
    file.write_all(contents)?;
    file.as_file().sync_all()?;
    publish(file.into_temp_path(), &path)
}

/// Reads a whole file of at most `max_size` bytes into guarded memory.
///
/// # Errors
///
/// [`StorageError::FileNotFound`] if there is none, and
/// [`StorageError::Corrupted`] if it is larger than `max_size` or changes
/// size while it is read.
pub fn read_file(path: &Path, max_size: usize) -> Result<SecretBytes> {
    let mut file = File::open(path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => StorageError::FileNotFound,
        _ => error.into(),
    })?;
    let size = usize::try_from(file.metadata()?.len())
        .ok()
        .filter(|&size| size <= max_size)
        .ok_or(StorageError::Corrupted("the file is too large"))?;
    let mut contents = SecretBytes::zeroed(size).map_err(io::Error::other)?;
    file.read_exact(contents.as_mut_slice())
        .map_err(|error| match error.kind() {
            io::ErrorKind::UnexpectedEof => StorageError::Corrupted("the file is truncated"),
            _ => error.into(),
        })?;
    if file.read(&mut [0])? != 0 {
        return Err(StorageError::Corrupted("the file grew while reading it"));
    }
    Ok(contents)
}

pub(crate) fn ensure_absent(path: &Path) -> Result<()> {
    // Not `exists`, which follows symbolic links and hides errors.
    match fs::symlink_metadata(path) {
        Ok(_) => Err(StorageError::FileAlreadyExists),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// An empty temporary file in the directory of `path`, removed on drop.
pub(crate) fn temporary_sibling(path: &Path) -> Result<TempPath> {
    Ok(NamedTempFile::new_in(parent(path)?)?.into_temp_path())
}

/// Moves a finished temporary file to `path` unless something is there.
pub(crate) fn publish(temporary: TempPath, path: &Path) -> Result<()> {
    temporary
        .persist_noclobber(path)
        .map_err(|failure| match failure.error.kind() {
            io::ErrorKind::AlreadyExists => StorageError::FileAlreadyExists,
            _ => failure.error.into(),
        })?;
    sync_directory(path);
    Ok(())
}

/// Makes the new name survive a power failure. The file itself is complete
/// at this point and not every file system supports this, so failing is not
/// an error.
fn sync_directory(path: &Path) {
    if cfg!(unix)
        && let Ok(directory) = parent(path).and_then(|parent| Ok(File::open(parent)?))
    {
        let _ = directory.sync_all();
    }
}

fn parent(path: &Path) -> Result<PathBuf> {
    path.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something may take the name after it was found to be free.
    #[test]
    fn publishing_never_replaces_a_file_that_just_appeared() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("file");
        let temporary = temporary_sibling(&path).unwrap();
        fs::write(&path, "precious").unwrap();

        let error = publish(temporary, &path).unwrap_err();
        assert!(matches!(error, StorageError::FileAlreadyExists));
        assert_eq!(fs::read(&path).unwrap(), b"precious");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn publishing_reports_other_failures() {
        let directory = tempfile::tempdir().unwrap();
        let temporary = temporary_sibling(&directory.path().join("file")).unwrap();
        let path = directory.path().join("missing").join("file");
        let error = publish(temporary, &path).unwrap_err();
        assert!(matches!(error, StorageError::Io(_)));
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_root_has_no_parent() {
        assert!(matches!(parent(Path::new("/")), Err(StorageError::Io(_))));
    }
}
