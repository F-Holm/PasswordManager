use argon2::{Algorithm, Argon2, Block, Params, Version};
use zeroize::Zeroize;

use crate::{CryptoError, Result, random_array};

/// Random salt that makes equal passwords derive different keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Salt([u8; Self::SIZE]);

impl Salt {
    /// Size in bytes.
    pub const SIZE: usize = 16;

    /// Generates a new salt.
    ///
    /// # Errors
    ///
    /// [`CryptoError::Random`] if the system's random generator fails.
    pub fn random() -> Result<Self> {
        random_array().map(Self)
    }

    /// Wraps a stored salt.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; Self::SIZE]) -> Self {
        Self(bytes)
    }

    /// The salt's bytes. They are not secret.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; Self::SIZE] {
        &self.0
    }
}

/// Argon2id costs, always within the accepted range.
///
/// Costs are read back from files before the password is known to be right,
/// so they are capped: a tampered file must not make opening it hang or
/// exhaust the memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    memory_kib: u32,
    iterations: u32,
    parallelism: u32,
}

impl KdfParams {
    /// Least memory, in KiB, for each lane.
    pub const MIN_MEMORY_KIB_PER_LANE: u32 = 8;
    /// Most memory, in KiB (1 GiB).
    pub const MAX_MEMORY_KIB: u32 = 1 << 20;
    /// Most passes over the memory.
    pub const MAX_ITERATIONS: u32 = 16;
    /// Most lanes.
    pub const MAX_PARALLELISM: u32 = 16;

    /// Checks and wraps a set of costs.
    ///
    /// # Errors
    ///
    /// [`CryptoError::InvalidKdfParams`] unless there is at least one pass
    /// and one lane, [`Self::MIN_MEMORY_KIB_PER_LANE`] for every lane, and
    /// nothing above its maximum.
    pub const fn new(memory_kib: u32, iterations: u32, parallelism: u32) -> Result<Self> {
        let valid = iterations >= 1
            && iterations <= Self::MAX_ITERATIONS
            && parallelism >= 1
            && parallelism <= Self::MAX_PARALLELISM
            && memory_kib <= Self::MAX_MEMORY_KIB
            && memory_kib >= Self::MIN_MEMORY_KIB_PER_LANE * parallelism;
        if !valid {
            return Err(CryptoError::InvalidKdfParams);
        }
        Ok(Self {
            memory_kib,
            iterations,
            parallelism,
        })
    }

    /// Memory, in KiB.
    #[must_use]
    pub const fn memory_kib(&self) -> u32 {
        self.memory_kib
    }

    /// Passes over the memory.
    #[must_use]
    pub const fn iterations(&self) -> u32 {
        self.iterations
    }

    /// Lanes.
    #[must_use]
    pub const fn parallelism(&self) -> u32 {
        self.parallelism
    }
}

impl Default for KdfParams {
    /// 64 MiB, 3 passes and 4 lanes.
    fn default() -> Self {
        Self {
            memory_kib: 64 << 10,
            iterations: 3,
            parallelism: 4,
        }
    }
}

/// Fills `out` with the Argon2id hash of `password`.
pub(crate) fn derive(
    password: &[u8],
    salt: &[u8],
    params: KdfParams,
    out: &mut [u8],
) -> Result<()> {
    let params = Params::new(
        params.memory_kib,
        params.iterations,
        params.parallelism,
        Some(out.len()),
    )
    .map_err(|_| CryptoError::InvalidKdfParams)?;

    // Allocated here rather than by argon2, which does not wipe it.
    let block_count = params.block_count();
    let mut blocks = Vec::new();
    blocks
        .try_reserve_exact(block_count)
        .map_err(|_| CryptoError::OutOfMemory)?;
    blocks.resize(block_count, Block::new());

    let result = Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(password, salt, out, &mut blocks[..])
        .map_err(|_| CryptoError::KeyDerivation);
    for block in &mut blocks {
        block.zeroize();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vectors published with the Argon2 reference implementation.
    #[test]
    fn matches_the_reference_implementation() {
        let cases: [(u32, u32, u32, &str); 3] = [
            (
                65536,
                2,
                1,
                "09316115d5cf24ed5a15a31a3ba326e5cf32edc24702987c02b6566f61913cf7",
            ),
            (
                256,
                2,
                1,
                "9dfeb910e80bad0311fee20f9c0e2b12c17987b4cac90c2ef54d5b3021c68bfe",
            ),
            (
                256,
                2,
                2,
                "6d093c501fd5999645e0ea3bf620d7b8be7fd2db59c20d9fff9539da2bf57037",
            ),
        ];
        for (memory, iterations, lanes, expected) in cases {
            let params = KdfParams::new(memory, iterations, lanes).unwrap();
            let mut out = [0; 32];
            derive(b"password", b"somesalt", params, &mut out).unwrap();
            assert_eq!(crate::test_util::hex(&out), expected);
        }
    }

    #[test]
    fn rejects_costs_outside_the_accepted_range() {
        let max = KdfParams::new(1 << 20, 16, 16);
        assert!(max.is_ok());
        for (memory, iterations, lanes) in [
            (0, 0, 0),
            (64, 0, 1),
            (64, 1, 0),
            (7, 1, 1),
            (31, 1, 4),
            ((1 << 20) + 1, 1, 1),
            (64, 17, 1),
            (1024, 1, 17),
            (u32::MAX, u32::MAX, u32::MAX),
        ] {
            assert_eq!(
                KdfParams::new(memory, iterations, lanes),
                Err(CryptoError::InvalidKdfParams)
            );
        }
    }

    #[test]
    fn the_default_costs_are_valid() {
        let default = KdfParams::default();
        assert_eq!(KdfParams::new(65536, 3, 4), Ok(default));
    }
}
