use std::fmt;

use aes_gcm::aead::AeadInOut;
use aes_gcm::{Aes256Gcm, KeyInit};

use crate::memory::GuardedSecret;
use crate::{CryptoError, KdfParams, Result, Salt, SecretBytes, kdf, random_array};

/// Size in bytes of an AES-GCM nonce.
pub const NONCE_SIZE: usize = 12;
/// Size in bytes of an AES-GCM authentication tag.
pub const TAG_SIZE: usize = 16;

/// What must be stored next to a ciphertext to decrypt it. Not secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seal {
    /// Random value, unique to this encryption.
    pub nonce: [u8; NONCE_SIZE],
    /// Proves that neither the ciphertext nor its context was altered.
    pub tag: [u8; TAG_SIZE],
}

/// An AES-256-GCM key.
///
/// Its memory is inaccessible except during each operation. It can move
/// between threads but not be shared by them.
pub struct EncryptionKey(GuardedSecret);

impl EncryptionKey {
    /// Size in bytes.
    const SIZE: usize = 32;

    /// Derives the key from `password` with Argon2id. Slow on purpose.
    ///
    /// # Errors
    ///
    /// [`CryptoError::OutOfMemory`] if the memory `params` asks for is not
    /// available.
    pub fn derive(password: &[u8], salt: &Salt, params: KdfParams) -> Result<Self> {
        let mut key = SecretBytes::zeroed(Self::SIZE)?;
        kdf::derive(password, salt.as_bytes(), params, key.as_mut_slice())?;
        Ok(Self(GuardedSecret::new(key)))
    }

    /// Encrypts `data` in place under a fresh random nonce. `context` is
    /// authenticated but not stored: decrypting requires the same one.
    ///
    /// # Errors
    ///
    /// [`CryptoError::Random`] or [`CryptoError::MessageTooLong`]; `data`
    /// must then be considered garbage.
    pub fn encrypt(&self, context: &[u8], data: &mut [u8]) -> Result<Seal> {
        // The nonce must never repeat under one key, so it is always drawn
        // here instead of being left to the caller.
        self.encrypt_with_nonce(random_array()?, context, data)
    }

    fn encrypt_with_nonce(
        &self,
        nonce: [u8; NONCE_SIZE],
        context: &[u8],
        data: &mut [u8],
    ) -> Result<Seal> {
        let tag = self
            .cipher()?
            .encrypt_inout_detached(&nonce.into(), context, data.into())
            .map_err(|_| CryptoError::MessageTooLong)?;
        Ok(Seal {
            nonce,
            tag: tag.into(),
        })
    }

    /// Decrypts `data` in place.
    ///
    /// # Errors
    ///
    /// [`CryptoError::Authentication`], leaving the ciphertext in `data`,
    /// if the key, `context` or `seal` is not the one it was encrypted with
    /// or if anything was altered.
    pub fn decrypt(&self, context: &[u8], seal: &Seal, data: &mut [u8]) -> Result<()> {
        self.cipher()?
            .decrypt_inout_detached(&seal.nonce.into(), context, data.into(), &seal.tag.into())
            .map_err(|_| CryptoError::Authentication)
    }

    /// The expanded key, which wipes itself on drop.
    fn cipher(&self) -> Result<Aes256Gcm> {
        self.0
            .read(Aes256Gcm::new_from_slice)?
            .map_err(|_| CryptoError::KeyDerivation)
    }
}

impl fmt::Debug for EncryptionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EncryptionKey([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{hex, unhex};

    fn key(byte: u8) -> EncryptionKey {
        EncryptionKey(GuardedSecret::new(
            SecretBytes::copy_from(&[byte; EncryptionKey::SIZE]).unwrap(),
        ))
    }

    /// Test case 16 of the GCM specification by `McGrew` and Viega.
    #[test]
    fn matches_the_gcm_specification() {
        let key = EncryptionKey(GuardedSecret::new(
            SecretBytes::copy_from(&unhex(
                "feffe9928665731c6d6a8f9467308308feffe9928665731c6d6a8f9467308308",
            ))
            .unwrap(),
        ));
        let nonce = unhex("cafebabefacedbaddecaf888").try_into().unwrap();
        let context = unhex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
        let plaintext = unhex(
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72\
             1c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39",
        );

        let mut data = plaintext.clone();
        let seal = key.encrypt_with_nonce(nonce, &context, &mut data).unwrap();
        assert_eq!(
            hex(&data),
            "522dc1f099567d07f47f37a32a84427d643a8cdcbfe5c0c97598a2bd2555d1aa\
             8cb08e48590dbb3da7b08b1056828838c5f61e6393ba7a0abcc9f662"
        );
        assert_eq!(hex(&seal.tag), "76fc6ece0f4e1768cddf8853bb2d551b");

        key.decrypt(&context, &seal, &mut data).unwrap();
        assert_eq!(data, plaintext);
    }

    #[test]
    fn every_encryption_uses_a_new_nonce() {
        let key = key(1);
        let (mut first, mut second) = (*b"same", *b"same");
        let first_seal = key.encrypt(b"", &mut first).unwrap();
        let second_seal = key.encrypt(b"", &mut second).unwrap();
        assert_ne!(first_seal.nonce, second_seal.nonce);
        assert_ne!(first, second);
    }

    #[test]
    fn rejects_anything_that_was_altered() {
        let key_a = key(1);
        let mut data = *b"attack at dawn";
        let seal = key_a.encrypt(b"context", &mut data).unwrap();

        let rejects = |key: &EncryptionKey, context: &[u8], seal: &Seal, data: &[u8]| {
            let mut copy = data.to_vec();
            assert_eq!(
                key.decrypt(context, seal, &mut copy),
                Err(CryptoError::Authentication)
            );
            assert_eq!(copy, data, "no unauthenticated plaintext may leak");
        };

        rejects(&key(2), b"context", &seal, &data);
        rejects(&key_a, b"other", &seal, &data);
        rejects(&key_a, b"context", &seal, &data[1..]);
        for bit in 0..data.len() * 8 {
            let mut altered = data;
            altered[bit / 8] ^= 1 << (bit % 8);
            rejects(&key_a, b"context", &seal, &altered);
        }
        for bit in 0..TAG_SIZE * 8 {
            let mut altered = seal;
            altered.tag[bit / 8] ^= 1 << (bit % 8);
            rejects(&key_a, b"context", &altered, &data);
        }
        for bit in 0..NONCE_SIZE * 8 {
            let mut altered = seal;
            altered.nonce[bit / 8] ^= 1 << (bit % 8);
            rejects(&key_a, b"context", &altered, &data);
        }
    }

    #[test]
    fn derived_keys_depend_on_password_salt_and_costs() {
        let costs = KdfParams::new(64, 1, 1).unwrap();
        let salt = Salt::from_bytes([1; 16]);
        let derive =
            |password: &[u8], salt, costs| EncryptionKey::derive(password, &salt, costs).unwrap();

        let mut data = *b"secret";
        let seal = derive(b"password", salt, costs)
            .encrypt(b"", &mut data)
            .unwrap();
        let opens = |key: EncryptionKey| key.decrypt(b"", &seal, &mut data.clone()).is_ok();

        assert!(opens(derive(b"password", salt, costs)));
        assert!(!opens(derive(b"Password", salt, costs)));
        assert!(!opens(derive(
            b"password",
            Salt::from_bytes([2; 16]),
            costs
        )));
        assert!(!opens(derive(
            b"password",
            salt,
            KdfParams::new(64, 2, 1).unwrap()
        )));
    }

    #[test]
    fn debug_output_hides_the_key() {
        assert_eq!(format!("{:?}", key(7)), "EncryptionKey([REDACTED])");
    }

    #[test]
    fn keys_can_move_to_another_thread() {
        let key = key(3);
        let mut data = *b"moved";
        let seal = key.encrypt(b"", &mut data).unwrap();
        std::thread::spawn(move || key.decrypt(b"", &seal, &mut data).unwrap())
            .join()
            .unwrap();
    }
}
