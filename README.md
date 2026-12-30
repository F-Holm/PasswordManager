# Password Manager

A password manager for the terminal, written in Rust. It keeps accounts in an encrypted file (a *vault*) that opens with one master password. Its core is a library that other programs can use too.

## Requirements

- [Rust](https://rustup.rs) 1.101 or later
- A C compiler, for the bundled SQLite and libsodium
- [just](https://just.systems) (optional), to run the commands below

## Commands

| Command | What it does |
| :--- | :--- |
| `just build` | Builds every crate. Add `--release` for an optimized build. |
| `just test` | Runs every test. |
| `just coverage` | Measures how much of the code the tests run. Needs [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov). |
| `just coverage-check` | Fails if line, function or region coverage is below 90%. |
| `just lint` | Runs Clippy and treats warnings as errors. |
| `just format` | Formats the code. |
| `just docs` | Generates the API documentation in `target/doc`. |
| `just ci` | Runs everything that CI checks. |
| `just clean` | Removes the build artifacts. |

## Using the program

```bash
cargo build --release -p pm-tui
./target/release/pm
```

`pm` offers the last vault that was opened. `pm my.vault` opens another one, or creates it if it does not exist. Accounts are never named on the command line, where other programs and the shell history could see them.

The bottom of the screen always shows the keys that work there. On a small terminal, `Ctrl+K` lists the ones that do not fit. The smallest usable size is 30x8.

| Where | Keys |
| :--- | :--- |
| Anywhere | `Ctrl+L` locks the vault, `Ctrl+Q` quits |
| List | Typing searches, ignoring case and accents. `Enter` opens an account, `Ctrl+N` adds one, `Ctrl+O` shows the options of the vault |
| Account | `Enter` shows or hides a value, `C` copies it, `E` edits, `M` moves, `D` deletes |
| Editor | `Ctrl+S` saves, `Ctrl+R` shows the value being typed, `Ctrl+G` generates a password |

- Only one value is visible at a time, for up to 30 seconds.
- A copied value is cleared from the clipboard after 30 seconds, when locking and when quitting.
- The vault locks after five minutes without a key, and time spent asleep counts. Unsaved changes are lost then.

## Using the core

A program depends only on `pm-core`:

```rust
use pm_core::{Account, FieldKind, KdfParams, Vault};

let mut vault = Vault::create("my.vault", "master password", KdfParams::default())?;
let account = Account::builder("Example")
    .field(FieldKind::TEXT, "password", "hunter2")
    .build()?;
let id = vault.add(&account)?;

let locked = vault.lock();
let mut vault = locked.unlock("master password")?;
println!("{}", vault.get(id)?.account.description());
```

[`crates/pm-core/examples/frontend.rs`](crates/pm-core/examples/frontend.rs) is a complete program:

```bash
cargo run -p pm-core --example frontend -- my.vault
```

What a frontend should know:

- Creating a vault, unlocking it and changing its password are slow on purpose. A `Vault` can move between threads, so do these outside the interface's thread.
- Several programs can use one vault. `Error::Conflict` means that an account was edited since it was read, and `Error::Locked` that another program changed the master password.
- `Index::damaged` lists accounts that cannot be decrypted. Until they are removed, exporting and changing the password fail.

## Structure

| Crate | Responsibility |
| :--- | :--- |
| `pm-tui` | The terminal program, `pm` |
| `pm-core` | Vault sessions, export and import, password generator, process hardening |
| `pm-storage` | The vault file: SQLite, transactions, atomic file creation |
| `pm-model` | Accounts and their binary formats, without I/O |
| `pm-crypto` | AES-256-GCM, Argon2id, random numbers, guarded memory |

Each crate depends only on the ones below it. `unsafe` code is limited to guarded memory (`pm-crypto`), process hardening (`pm-core`) and wiping ordinary memory as it is freed (`pm-tui`).

## Security

- The key is derived from the master password with Argon2id: 64 MiB, 3 passes and 4 lanes by default.
- Descriptions and fields are encrypted with AES-256-GCM under fresh random nonces, and tied to their account so they cannot be swapped.
- Keys and decrypted accounts live in locked memory that is wiped after use.
- The program shows values straight from that memory. The descriptions on the screen do pass through ordinary memory, which is wiped as it is freed.

What it does not protect against:

- Someone who controls the computer while a vault is unlocked.
- Copies made outside of the program: the terminal, tools such as `tmux`, and the system keep what they show or read from the keyboard. Clipboard managers are asked not to keep what is copied, but may do so.
- Someone who can write to the vault file can still delete or reorder accounts, or put back an older copy of an account or of the whole file.
- The file shows how many accounts there are and roughly how large each one is.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for the commit conventions.
