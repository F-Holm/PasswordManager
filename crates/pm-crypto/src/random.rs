use zeroize::Zeroize;

use crate::{CryptoError, Result};

/// Fills `buffer` from the operating system's secure random generator.
///
/// # Errors
///
/// [`CryptoError::Random`], with `buffer` zeroed, if the generator fails.
pub fn fill_random(buffer: &mut [u8]) -> Result<()> {
    getrandom::fill(buffer).map_err(|_| {
        buffer.zeroize();
        CryptoError::Random
    })
}

/// Returns `N` bytes from the operating system's secure random generator.
///
/// # Errors
///
/// [`CryptoError::Random`] if the generator fails.
pub fn random_array<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    fill_random(&mut bytes)?;
    Ok(bytes)
}
