//! The command line.

use std::ffi::OsString;

pub(crate) const HELP: &str = "\
Password manager for the terminal

Usage: pm [VAULT]

Arguments:
  [VAULT]  Vault to open or create; by default, the last one that was opened

Options:
  -h, --help     Show this help
  -V, --version  Show the version

Accounts and passwords are never taken from the command line, where other
programs and the history of the shell could see them.
";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Open(Option<String>),
    Help,
    Version,
}

/// Reads the arguments, without the name of the program. The error is a
/// message for the user.
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, &'static str> {
    let mut vault = None;
    let mut only_paths = false;
    for arg in args {
        let arg = arg
            .into_string()
            .map_err(|_| "the path of the vault is not valid Unicode")?;
        match arg.as_str() {
            "--" if !only_paths => only_paths = true,
            "-h" | "--help" if !only_paths => return Ok(Command::Help),
            "-V" | "--version" if !only_paths => return Ok(Command::Version),
            option if !only_paths && option.starts_with('-') => return Err("unknown option"),
            _ if vault.is_some() => return Err("only one vault can be opened"),
            _ => vault = Some(arg),
        }
    }
    Ok(Command::Open(vault))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, &'static str> {
        super::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn takes_at_most_one_vault() {
        assert_eq!(parse(&[]), Ok(Command::Open(None)));
        assert_eq!(parse(&["a"]), Ok(Command::Open(Some("a".into()))));
        assert!(parse(&["a", "b"]).is_err());
    }

    #[test]
    fn options_are_not_mistaken_for_vaults() {
        assert_eq!(parse(&["--help"]), Ok(Command::Help));
        assert_eq!(parse(&["-V"]), Ok(Command::Version));
        assert!(parse(&["--password=x"]).is_err());
        assert_eq!(parse(&["--", "-V"]), Ok(Command::Open(Some("-V".into()))));
    }
}
