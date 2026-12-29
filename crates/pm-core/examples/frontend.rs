//! Uses the core the way a frontend would.
//!
//! ```text
//! cargo run -p pm-core --example frontend -- my.vault
//! ```
//!
//! Creates the vault if there is none, adds an account and lists them all.
//! The master password is read from standard input and stays visible while
//! it is typed; a real frontend would hide it.
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::error::Error as StdError;
use std::path::PathBuf;
use std::{env, io, thread};

use pm_core::{
    Account, Error, FieldKind, KdfParams, LockedVault, PasswordOptions, SecretString, Vault,
    generate_password, harden_process,
};

fn main() -> Result<(), Box<dyn StdError>> {
    if let Err(error) = harden_process() {
        eprintln!("warning: the process could not be hardened: {error}");
    }
    let path = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: frontend <vault>")?;
    let password = read_password()?;

    // Deriving the key takes a while, so a graphical frontend does it on
    // another thread and gets the vault back.
    let worker = thread::spawn(move || open_or_create(path, &password));
    let mut vault = match worker.join().map_err(|_| "the worker thread panicked")? {
        Ok(vault) => vault,
        Err(Error::WrongPassword) => return Err("wrong password, try again".into()),
        Err(error) => return Err(error.into()),
    };

    let generated = generate_password(&PasswordOptions::default())?;
    let account = Account::builder("Example account")
        .field(FieldKind::EMAIL, "email", "me@example.com")
        .field(FieldKind::TEXT, "password", generated.expose())
        .build()?;
    vault.add(&account)?;

    let index = vault.index()?;
    for entry in index.entries() {
        println!("{:>4}  {}", entry.position, entry.description);
    }
    for id in index.damaged() {
        eprintln!("warning: account {id} is damaged");
    }

    // Editing needs the revision that was read, so that a change made by
    // another program in the meantime is not lost.
    if let Some(entry) = index.entries().last() {
        let record = vault.get(entry.id)?;
        let renamed = record
            .account
            .fields()
            .fold(Account::builder("Renamed account"), |builder, field| {
                builder.field(field.kind, field.name, field.value)
            })
            .build()?;
        match vault.edit(record.id, record.revision, &renamed) {
            Ok(_) => println!("renamed account {}", record.id),
            Err(Error::Conflict) => println!("someone else edited it; reload and try again"),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn open_or_create(path: PathBuf, password: &SecretString) -> Result<Vault, Error> {
    match LockedVault::new(&path).unlock(password.expose()) {
        Err(Error::FileNotFound) => Vault::create(path, password.expose(), KdfParams::default()),
        result => result,
    }
}

fn read_password() -> Result<SecretString, Box<dyn StdError>> {
    eprintln!("Master password:");
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(SecretString::new(line.trim_end_matches(['\r', '\n']))?)
}
