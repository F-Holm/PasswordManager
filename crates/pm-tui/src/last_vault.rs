//! Remembering which vault was opened last. Only its path is stored.

use std::fs::{self, DirBuilder};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use tempfile::NamedTempFile;

pub(crate) struct LastVault {
    /// `None` if the system has no place for it.
    directory: Option<PathBuf>,
}

impl LastVault {
    pub(crate) fn of_user() -> Self {
        let directory = ProjectDirs::from("", "", "password-manager").map(|directories| {
            directories
                .state_dir()
                .unwrap_or_else(|| directories.data_local_dir())
                .to_owned()
        });
        Self { directory }
    }

    #[cfg(test)]
    pub(crate) fn in_directory(directory: &Path) -> Self {
        Self {
            directory: Some(directory.to_owned()),
        }
    }

    pub(crate) fn load(&self) -> Option<String> {
        let path = fs::read_to_string(self.file()?).ok()?;
        (!path.is_empty()).then_some(path)
    }

    /// Remembers the vault, for the eyes of this user only.
    pub(crate) fn save(&self, vault: &Path) -> io::Result<()> {
        let (Some(directory), Some(file), Some(vault)) =
            (&self.directory, self.file(), vault.to_str())
        else {
            return Ok(());
        };
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(directory)?;
        // Temporary files are private, and replacing the old file at once
        // cannot leave half a path.
        let mut temporary = NamedTempFile::new_in(directory)?;
        temporary.write_all(vault.as_bytes())?;
        temporary.persist(file)?;
        Ok(())
    }

    fn file(&self) -> Option<PathBuf> {
        Some(self.directory.as_ref()?.join("last-vault"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_last_one_saved() {
        let directory = tempfile::tempdir().unwrap();
        let last = LastVault::in_directory(&directory.path().join("new/one"));
        assert_eq!(last.load(), None);
        last.save(Path::new("/a.vault")).unwrap();
        last.save(Path::new("/ñ.vault")).unwrap();
        assert_eq!(last.load().as_deref(), Some("/ñ.vault"));
    }

    #[cfg(unix)]
    #[test]
    fn other_users_cannot_read_it() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let last = LastVault::in_directory(&directory.path().join("private"));
        last.save(Path::new("/a.vault")).unwrap();
        let mode = |path: PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(last.file().unwrap()), 0o600);
        assert_eq!(mode(directory.path().join("private")), 0o700);
    }
}
