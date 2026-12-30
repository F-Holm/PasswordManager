//! The program outside of a terminal.
#![allow(clippy::unwrap_used)]

use std::process::{Command, Output, Stdio};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pm"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn help_and_version_need_no_terminal() {
    let help = run(&["--help"]);
    assert!(help.status.success());
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("Usage: pm")
    );
    let version = String::from_utf8(run(&["--version"]).stdout).unwrap();
    assert_eq!(
        version.trim_end(),
        concat!("pm ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn mistakes_are_reported_without_starting() {
    let unknown = run(&["--unknown"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert_eq!(unknown.stdout, b"");
    let no_terminal = run(&[]);
    assert_eq!(no_terminal.status.code(), Some(1));
    let error = String::from_utf8(no_terminal.stderr).unwrap();
    assert!(error.contains("needs a terminal"));
}
