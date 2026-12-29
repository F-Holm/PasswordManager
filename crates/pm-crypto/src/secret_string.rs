use std::fmt;

use crate::{Result, SecretBytes};

/// UTF-8 text kept in guarded memory (see [`SecretBytes`]).
pub struct SecretString(SecretBytes);

impl SecretString {
    /// Copies `text` into guarded memory. The caller remains responsible
    /// for wiping the original.
    ///
    /// # Errors
    ///
    /// [`CryptoError::OutOfMemory`](crate::CryptoError::OutOfMemory) if the
    /// memory cannot be allocated.
    pub fn new(text: &str) -> Result<Self> {
        SecretBytes::copy_from(text.as_bytes()).map(Self)
    }

    /// Takes over `bytes`, or returns `None` if they are not valid UTF-8.
    #[must_use]
    pub fn from_utf8(bytes: SecretBytes) -> Option<Self> {
        std::str::from_utf8(bytes.as_slice()).ok()?;
        Some(Self(bytes))
    }

    /// The secret text. Named so that uses are easy to find in a review.
    #[must_use]
    pub fn expose(&self) -> &str {
        // Every constructor checks the encoding, so the default is never used.
        std::str::from_utf8(self.0.as_slice()).unwrap_or_default()
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_text_but_never_prints_it() {
        let secret = SecretString::new("contraseña").unwrap();
        assert_eq!(secret.expose(), "contraseña");
        assert_eq!(format!("{secret:?}"), "SecretString([REDACTED])");
    }

    #[test]
    fn rejects_invalid_utf8() {
        let bytes = SecretBytes::copy_from(&[0xff, 0xfe]).unwrap();
        assert!(SecretString::from_utf8(bytes).is_none());
    }
}
