/// Why a cryptographic operation failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CryptoError {
    /// The operating system's random generator is unavailable.
    #[error("the system random generator failed")]
    Random,
    /// Not enough memory for a secret or for the key derivation.
    #[error("not enough memory")]
    OutOfMemory,
    /// The pages holding a key could not be made readable.
    #[error("the memory holding the key could not be unlocked")]
    MemoryProtection,
    /// Key derivation costs outside the accepted range.
    #[error("invalid key derivation parameters")]
    InvalidKdfParams,
    /// The key derivation rejected its input.
    #[error("the key could not be derived")]
    KeyDerivation,
    /// The message is too long for AES-GCM.
    #[error("the message is too long to encrypt")]
    MessageTooLong,
    /// The key is wrong or the data was altered; which one cannot be told.
    #[error("the data could not be authenticated")]
    Authentication,
}

/// Result of a cryptographic operation.
pub type Result<T, E = CryptoError> = std::result::Result<T, E>;
