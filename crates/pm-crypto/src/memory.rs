//! Guarded memory for secrets, on top of libsodium's `sodium_malloc`.
#![allow(unsafe_code)]

use std::cell::Cell;
use std::fmt;
use std::ptr::NonNull;
use std::slice;
use std::sync::OnceLock;

use crate::{CryptoError, Result};

/// Initializes libsodium once per process.
fn sodium_ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    // SAFETY: `sodium_init` has no preconditions and may be called repeatedly.
    *READY.get_or_init(|| unsafe { libsodium_sys::sodium_init() } >= 0)
}

/// A fixed-size buffer for secrets.
///
/// Its pages are kept out of swap and core dumps when the system allows it,
/// sit between inaccessible guard pages, and are wiped when it is dropped.
/// Every buffer takes several pages, so prefer one large buffer to many
/// small ones.
pub struct SecretBytes {
    /// Dangling if `len` is 0, otherwise a live `sodium_malloc` block of
    /// `len` initialized bytes that this value owns.
    ptr: NonNull<u8>,
    len: usize,
}

// SAFETY: the block is owned exclusively and not tied to a thread. Shared
// access only reads it.
unsafe impl Send for SecretBytes {}
// SAFETY: as above; writing requires `&mut self`.
unsafe impl Sync for SecretBytes {}

impl SecretBytes {
    /// Allocates `len` zero bytes.
    ///
    /// # Errors
    ///
    /// [`CryptoError::OutOfMemory`] if the memory cannot be allocated.
    pub fn zeroed(len: usize) -> Result<Self> {
        if len == 0 {
            return Ok(Self {
                ptr: NonNull::dangling(),
                len,
            });
        }
        if !sodium_ready() {
            return Err(CryptoError::OutOfMemory);
        }
        // SAFETY: libsodium is initialized.
        let block = unsafe { libsodium_sys::sodium_malloc(len) };
        let ptr = NonNull::new(block.cast::<u8>()).ok_or(CryptoError::OutOfMemory)?;
        // SAFETY: `ptr` is a fresh, writable block of `len` bytes.
        unsafe { ptr.write_bytes(0, len) };
        Ok(Self { ptr, len })
    }

    /// Copies `bytes` into guarded memory. The caller remains responsible
    /// for wiping the original.
    ///
    /// # Errors
    ///
    /// [`CryptoError::OutOfMemory`] if the memory cannot be allocated.
    pub fn copy_from(bytes: &[u8]) -> Result<Self> {
        let mut copy = Self::zeroed(bytes.len())?;
        copy.as_mut_slice().copy_from_slice(bytes);
        Ok(copy)
    }

    /// The secret bytes.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        // SAFETY: `ptr` is valid for `len` initialized bytes (see the field).
        unsafe { slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    /// The secret bytes, for writing.
    #[must_use]
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: as in `as_slice`, and `&mut self` makes the access unique.
        unsafe { slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }

    /// Number of bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the buffer holds no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        if self.len != 0 {
            // SAFETY: the block came from `sodium_malloc` and is not used
            // again. `sodium_free` restores write access and wipes it.
            unsafe { libsodium_sys::sodium_free(self.ptr.as_ptr().cast()) };
        }
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretBytes([REDACTED])")
    }
}

/// A secret whose pages are inaccessible except while it is being used.
///
/// Not `Sync`: page protection is shared by every user of the block, so two
/// threads could lock each other out.
pub(crate) struct GuardedSecret {
    bytes: SecretBytes,
    /// False where the system cannot protect pages; the secret then simply
    /// stays readable.
    protected: bool,
    /// Uses in progress. The pages are locked again when the last one ends.
    readers: Cell<usize>,
}

impl GuardedSecret {
    pub(crate) fn new(bytes: SecretBytes) -> Self {
        let protected = !bytes.is_empty()
            // SAFETY: a non-empty `SecretBytes` is a `sodium_malloc` block,
            // and no reference to it is alive: this function owns it.
            && unsafe { libsodium_sys::sodium_mprotect_noaccess(bytes.ptr.as_ptr().cast()) } == 0;
        Self {
            bytes,
            protected,
            readers: Cell::new(0),
        }
    }

    /// Runs `use_secret` with the secret readable.
    pub(crate) fn read<R>(&self, use_secret: impl FnOnce(&[u8]) -> R) -> Result<R> {
        let access = ReadAccess::new(self)?;
        Ok(use_secret(access.secret.bytes.as_slice()))
    }
}

/// Keeps the pages of a secret readable; locks them on drop, so also when
/// the code using the secret panics.
struct ReadAccess<'a> {
    secret: &'a GuardedSecret,
}

impl<'a> ReadAccess<'a> {
    fn new(secret: &'a GuardedSecret) -> Result<Self> {
        if secret.protected && secret.readers.get() == 0 {
            let block = secret.bytes.ptr.as_ptr().cast();
            // SAFETY: a protected secret is a live `sodium_malloc` block.
            if unsafe { libsodium_sys::sodium_mprotect_readonly(block) } != 0 {
                return Err(CryptoError::MemoryProtection);
            }
        }
        secret.readers.set(secret.readers.get() + 1);
        Ok(Self { secret })
    }
}

impl Drop for ReadAccess<'_> {
    fn drop(&mut self) {
        let remaining = self.secret.readers.get() - 1;
        self.secret.readers.set(remaining);
        if self.secret.protected && remaining == 0 {
            // SAFETY: the block is live, and no reference to it remains now
            // that the last reader is gone. If this fails, the secret stays
            // readable, which is safe.
            unsafe {
                libsodium_sys::sodium_mprotect_noaccess(self.secret.bytes.ptr.as_ptr().cast())
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_zeroed_and_keeps_what_is_written() {
        let mut secret = SecretBytes::zeroed(5000).unwrap();
        assert!(secret.as_slice().iter().all(|&b| b == 0));
        secret.as_mut_slice()[4999] = 7;
        assert_eq!(secret.as_slice()[4999], 7);
        assert_eq!(secret.len(), 5000);
    }

    #[test]
    fn empty_buffers_need_no_allocation() {
        let secret = SecretBytes::copy_from(&[]).unwrap();
        assert!(secret.is_empty());
        assert_eq!(secret.as_slice(), &[] as &[u8]);
    }

    #[test]
    fn impossible_sizes_are_an_error() {
        assert_eq!(
            SecretBytes::zeroed(usize::MAX).unwrap_err(),
            CryptoError::OutOfMemory
        );
    }

    #[test]
    fn debug_output_hides_the_contents() {
        let secret = SecretBytes::copy_from(b"hunter2").unwrap();
        assert_eq!(format!("{secret:?}"), "SecretBytes([REDACTED])");
    }

    #[test]
    fn guarded_secret_can_be_read_repeatedly_and_nested() {
        let secret = GuardedSecret::new(SecretBytes::copy_from(b"key").unwrap());
        secret
            .read(|outer| {
                secret.read(|inner| assert_eq!(inner, b"key")).unwrap();
                // Still readable after the nested use has ended.
                assert_eq!(outer, b"key");
            })
            .unwrap();
        secret.read(|bytes| assert_eq!(bytes, b"key")).unwrap();
    }
}
