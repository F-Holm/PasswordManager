use std::fmt;

use pm_crypto::random_array;

/// Identifies an account within its vault. Never changes and is never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AccountId(i64);

impl AccountId {
    /// Wraps a stored id.
    #[must_use]
    pub const fn new(value: i64) -> Self {
        Self(value)
    }

    /// The stored form of the id.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Counts the edits of an account, to detect that someone else edited it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Revision(i64);

impl Revision {
    /// Wraps a stored revision.
    #[must_use]
    pub const fn new(value: i64) -> Self {
        Self(value)
    }

    /// The stored form of the revision.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// Counts the password changes of a vault, to detect that a key is stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyEpoch(i64);

impl KeyEpoch {
    /// Wraps a stored epoch.
    #[must_use]
    pub const fn new(value: i64) -> Self {
        Self(value)
    }

    /// The stored form of the epoch.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }

    /// The epoch after a password change. Only equality matters, so
    /// wrapping around is harmless.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

/// Random identifier that ties the ciphertexts of an account to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Uid([u8; Self::SIZE]);

impl Uid {
    /// Size in bytes.
    pub const SIZE: usize = 16;

    /// Generates a new identifier.
    ///
    /// # Errors
    ///
    /// Fails if the system's random generator does.
    pub fn random() -> pm_crypto::Result<Self> {
        random_array().map(Self)
    }

    /// Wraps a stored identifier.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; Self::SIZE]) -> Self {
        Self(bytes)
    }

    /// The identifier's bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; Self::SIZE] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_ids_are_shown_as_their_number() {
        assert_eq!(AccountId::new(42).to_string(), "42");
    }
}
