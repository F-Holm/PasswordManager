//! Cryptographic primitives and guarded memory for the password manager.

mod error;
mod memory;
mod random;
mod secret_string;

pub use error::{CryptoError, Result};
pub use memory::SecretBytes;
pub use random::{fill_random, random_array};
pub use secret_string::SecretString;
