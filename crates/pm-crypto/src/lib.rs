//! Cryptographic primitives and guarded memory for the password manager.
//!
//! - [`EncryptionKey`]: AES-256-GCM under a key derived with Argon2id.
//! - [`SecretBytes`] and [`SecretString`]: memory for secrets, wiped on drop.
//! - [`fill_random`] and [`random_array`]: the system's random generator.

mod cipher;
mod error;
mod kdf;
mod memory;
mod random;
mod secret_string;
#[cfg(test)]
mod test_util;

pub use cipher::{EncryptionKey, NONCE_SIZE, Seal, TAG_SIZE};
pub use error::{CryptoError, Result};
pub use kdf::{KdfParams, Salt};
pub use memory::SecretBytes;
pub use random::{fill_random, random_array};
pub use secret_string::SecretString;
