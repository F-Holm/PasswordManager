//! Paths that the user types.

use std::io;
use std::path::PathBuf;

use directories::BaseDirs;

/// The path that the user typed, made absolute. Nobody but the shell expands
/// `~`, and it does not see what is typed here.
pub(crate) fn resolve(typed: &str) -> io::Result<PathBuf> {
    let home = typed
        .strip_prefix("~/")
        .and_then(|rest| Some(BaseDirs::new()?.home_dir().join(rest)));
    std::path::absolute(home.unwrap_or_else(|| PathBuf::from(typed)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths_become_absolute() {
        assert!(resolve("a.vault").unwrap().is_absolute());
        let home = BaseDirs::new().unwrap().home_dir().to_owned();
        assert_eq!(resolve("~/a.vault").unwrap(), home.join("a.vault"));
    }
}
