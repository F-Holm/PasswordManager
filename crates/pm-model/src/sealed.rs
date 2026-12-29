use pm_crypto::{KdfParams, Salt, Seal};

use crate::{KeyEpoch, MAX_DESCRIPTION_SIZE, Uid};

/// Size in bytes of the block that tells whether a key is right.
pub const VERIFIER_SIZE: usize = 32;

/// An encrypted description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedDescription {
    /// The encrypted, padded text.
    pub ciphertext: [u8; MAX_DESCRIPTION_SIZE],
    /// What decrypting it takes.
    pub seal: Seal,
}

/// The encrypted fields of an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedFields {
    /// The encrypted, padded fields.
    pub ciphertext: Vec<u8>,
    /// What decrypting them takes.
    pub seal: Seal,
}

/// An account as stored: both parts encrypted on their own, so listing the
/// accounts does not decrypt their fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SealedAccount {
    /// Ties both ciphertexts to this account.
    pub uid: Uid,
    /// The encrypted description.
    pub description: SealedDescription,
    /// The encrypted fields.
    pub fields: SealedFields,
}

/// What a vault stores about its key. Not secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultMeta {
    /// Salt of the master password.
    pub salt: Salt,
    /// Costs of deriving the key.
    pub kdf_params: KdfParams,
    /// A known block encrypted with the key, to recognise a wrong password.
    pub verifier: [u8; VERIFIER_SIZE],
    /// What decrypting the verifier takes.
    pub verifier_seal: Seal,
    /// Changes with every password change.
    pub key_epoch: KeyEpoch,
}
