use aes_gcm::aead::AeadInOut;
use aes_gcm::{Aes256Gcm, Key, KeyInit, Nonce, Tag};
use argon2::{Algorithm, Argon2, Params, Version};
use sha3::{Digest, Sha3_256, Sha3_512};
use std::slice;
use std::sync::OnceLock;
use zeroize::Zeroize;

// --- Constants ---
pub const SHA3_256_OUT_SIZE: usize = 32;
pub const SHA3_512_OUT_SIZE: usize = 64;
pub const AES256_KEY_SIZE: usize = 32;
pub const AES256_IV_SIZE: usize = 12;
pub const AES256_TAG_SIZE: usize = 16;

/// Macro to verify that pointers are not null before proceeding
macro_rules! check_null {
    ($($ptr:expr),*) => {
        $( if $ptr.is_null() { return false; } )*
    };
}

// --- FFI Functions ---

#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn sha3_256_hash(input: *const u8, len: usize, output: *mut u8) -> bool {
    check_null!(input, output);
    let input_slice = unsafe { slice::from_raw_parts(input, len) };
    let output_slice = unsafe { slice::from_raw_parts_mut(output, SHA3_256_OUT_SIZE) };

    let mut hasher = Sha3_256::new();
    hasher.update(input_slice);
    output_slice.copy_from_slice(&hasher.finalize());
    true
}

#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn sha3_512_hash(input: *const u8, len: usize, output: *mut u8) -> bool {
    check_null!(input, output);
    let input_slice = unsafe { slice::from_raw_parts(input, len) };
    let output_slice = unsafe { slice::from_raw_parts_mut(output, SHA3_512_OUT_SIZE) };

    let mut hasher = Sha3_512::new();
    hasher.update(input_slice);
    output_slice.copy_from_slice(&hasher.finalize());
    true
}

#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn encrypt_aes_gcm_256(
    key: *const u8,
    iv: *const u8,
    aad: *const u8,
    aad_len: usize,
    data: *mut u8,
    data_len: usize,
    tag_out: *mut u8,
) -> bool {
    check_null!(key, iv, data, tag_out);

    if aad_len > 0 {
        check_null!(aad);
    }

    let key_slice = unsafe { slice::from_raw_parts(key, AES256_KEY_SIZE) };
    let iv_slice = unsafe { slice::from_raw_parts(iv, AES256_IV_SIZE) };
    let aad_slice = if aad.is_null() {
        &[]
    } else {
        unsafe { slice::from_raw_parts(aad, aad_len) }
    };
    let data_slice = unsafe { slice::from_raw_parts_mut(data, data_len) };

    let key_array = Key::<Aes256Gcm>::try_from(key_slice).expect("key_slice is AES256_KEY_SIZE");
    let cipher = Aes256Gcm::new(&key_array);
    let nonce = Nonce::try_from(iv_slice).expect("iv_slice is AES256_IV_SIZE");

    match cipher.encrypt_inout_detached(&nonce, aad_slice, data_slice.into()) {
        Ok(tag) => {
            let out_tag = unsafe { slice::from_raw_parts_mut(tag_out, AES256_TAG_SIZE) };
            out_tag.copy_from_slice(&tag);
            true
        }
        Err(_) => false,
    }
}

#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn decrypt_aes_gcm_256(
    key: *const u8,
    iv: *const u8,
    aad: *const u8,
    aad_len: usize,
    data: *mut u8,
    data_len: usize,
    tag: *const u8,
) -> bool {
    check_null!(key, iv, tag, data);

    if aad_len > 0 {
        check_null!(aad);
    }

    let key_slice = unsafe { slice::from_raw_parts(key, AES256_KEY_SIZE) };
    let iv_slice = unsafe { slice::from_raw_parts(iv, AES256_IV_SIZE) };
    let aad_slice = if aad.is_null() {
        &[]
    } else {
        unsafe { slice::from_raw_parts(aad, aad_len) }
    };
    let tag_slice = unsafe { slice::from_raw_parts(tag, AES256_TAG_SIZE) };
    let data_slice = unsafe { slice::from_raw_parts_mut(data, data_len) };

    let key_array = Key::<Aes256Gcm>::try_from(key_slice).expect("key_slice is AES256_KEY_SIZE");
    let cipher = Aes256Gcm::new(&key_array);
    let nonce = Nonce::try_from(iv_slice).expect("iv_slice is AES256_IV_SIZE");
    let gcm_tag = Tag::try_from(tag_slice).expect("tag_slice is AES256_TAG_SIZE");

    cipher
        .decrypt_inout_detached(&nonce, aad_slice, data_slice.into(), &gcm_tag)
        .is_ok()
}

#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn argon2id_hash(
    password: *const u8,
    pass_len: usize,
    salt: *const u8,
    salt_len: usize,
    output: *mut u8,
    output_len: usize,
) -> bool {
    check_null!(password, salt, output);
    let pwd = unsafe { slice::from_raw_parts(password, pass_len) };
    let slt = unsafe { slice::from_raw_parts(salt, salt_len) };
    let out = unsafe { slice::from_raw_parts_mut(output, output_len) };

    let argon2 = Argon2::default();
    argon2.hash_password_into(pwd, slt, out).is_ok()
}

/// Derives `output_len` bytes from `password` and `salt` with Argon2id (v1.3)
/// using explicit cost parameters: `m_cost` in KiB, `t_cost` iterations and
/// `p_cost` lanes. Returns false on null pointers or invalid parameters
/// (see the argon2 crate's `Params::new` for the accepted ranges).
#[allow(clippy::missing_safety_doc)]
#[allow(clippy::too_many_arguments)]
#[no_mangle]
pub unsafe extern "C" fn argon2id_hash_params(
    password: *const u8,
    pass_len: usize,
    salt: *const u8,
    salt_len: usize,
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
    output: *mut u8,
    output_len: usize,
) -> bool {
    check_null!(password, salt, output);
    let pwd = unsafe { slice::from_raw_parts(password, pass_len) };
    let slt = unsafe { slice::from_raw_parts(salt, salt_len) };
    let out = unsafe { slice::from_raw_parts_mut(output, output_len) };

    let Ok(params) = Params::new(m_cost, t_cost, p_cost, Some(output_len)) else {
        return false;
    };
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    argon2.hash_password_into(pwd, slt, out).is_ok()
}

/// Fills `len` bytes at `output` with randomness from the operating system's
/// cryptographically secure generator. Returns false if `output` is null or
/// the generator fails; on failure the buffer is zeroed.
#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn random_bytes(output: *mut u8, len: usize) -> bool {
    check_null!(output);
    let out = unsafe { slice::from_raw_parts_mut(output, len) };
    if getrandom::fill(out).is_ok() {
        true
    } else {
        out.zeroize();
        false
    }
}

#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn secure_set_zero(ptr: *mut u8, len: usize) -> bool {
    if ptr.is_null() {
        return false;
    }
    let data = unsafe { slice::from_raw_parts_mut(ptr, len) };
    data.zeroize();
    true
}

/// Initializes libsodium once per process; true if it is usable.
fn sodium_ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    // SAFETY: sodium_init is thread-safe and idempotent.
    *READY.get_or_init(|| unsafe { libsodium_sys::sodium_init() } >= 0)
}

/// Allocates `len` bytes of guarded memory for secrets with libsodium's
/// `sodium_malloc`: the pages are locked (kept out of swap when the OS
/// allows it), surrounded by inaccessible guard pages and followed by a
/// canary checked on free. The contents are NOT zeroed. The returned pointer
/// is aligned for any type whose alignment divides `len`.
///
/// Returns null if `len` is 0, libsodium cannot be initialized or memory
/// runs out. Release it with `secure_free`, never with `free`.
#[no_mangle]
pub extern "C" fn secure_alloc(len: usize) -> *mut u8 {
    if len == 0 || !sodium_ready() {
        return std::ptr::null_mut();
    }
    // SAFETY: libsodium is initialized and `len` is non-zero.
    unsafe { libsodium_sys::sodium_malloc(len).cast::<u8>() }
}

/// Wipes, unlocks and frees memory from `secure_alloc`. Aborts the process
/// if the canary after the buffer was overwritten. Null is a no-op.
#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn secure_free(ptr: *mut u8) {
    if ptr.is_null() {
        return;
    }
    // SAFETY: the caller passes a pointer obtained from secure_alloc.
    unsafe { libsodium_sys::sodium_free(ptr.cast()) };
}

/// Makes memory from `secure_alloc` inaccessible: any read or write
/// crashes the process until `secure_readonly` or `secure_readwrite` is
/// called. Returns false if `ptr` is null or the OS cannot protect pages.
#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn secure_noaccess(ptr: *mut u8) -> bool {
    // SAFETY: the caller passes a pointer obtained from secure_alloc.
    !ptr.is_null() && unsafe { libsodium_sys::sodium_mprotect_noaccess(ptr.cast()) } == 0
}

/// Makes memory from `secure_alloc` read-only: writes crash the process.
/// Returns false if `ptr` is null or the OS cannot protect pages.
#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn secure_readonly(ptr: *mut u8) -> bool {
    // SAFETY: the caller passes a pointer obtained from secure_alloc.
    !ptr.is_null() && unsafe { libsodium_sys::sodium_mprotect_readonly(ptr.cast()) } == 0
}

/// Makes memory from `secure_alloc` readable and writable again (its state
/// after allocation). Returns false if `ptr` is null or the OS cannot
/// protect pages.
#[allow(clippy::missing_safety_doc)]
#[no_mangle]
pub unsafe extern "C" fn secure_readwrite(ptr: *mut u8) -> bool {
    // SAFETY: the caller passes a pointer obtained from secure_alloc.
    !ptr.is_null() && unsafe { libsodium_sys::sodium_mprotect_readwrite(ptr.cast()) } == 0
}

// --- Tests ---

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sha3_256_null_parameters() {
        let input = b"data";
        let mut output = [0u8; SHA3_256_OUT_SIZE];

        // input null
        unsafe {
            assert!(!sha3_256_hash(
                std::ptr::null(),
                input.len(),
                output.as_mut_ptr()
            ));

            // output null
            assert!(!sha3_256_hash(
                input.as_ptr(),
                input.len(),
                std::ptr::null_mut()
            ));
        }
    }

    #[test]
    fn test_sha3_512_null_parameters() {
        let input = b"data";
        let mut output = [0u8; SHA3_512_OUT_SIZE];
        unsafe {
            // input null
            assert!(!sha3_512_hash(
                std::ptr::null(),
                input.len(),
                output.as_mut_ptr()
            ));

            // output null
            assert!(!sha3_512_hash(
                input.as_ptr(),
                input.len(),
                std::ptr::null_mut()
            ));
        }
    }

    #[test]
    fn test_sha3_512() {
        let input = b"rust";
        let mut output = [0u8; SHA3_512_OUT_SIZE];
        unsafe {
            let res = sha3_512_hash(input.as_ptr(), input.len(), output.as_mut_ptr());
            assert!(res);
            // Verify output is not all zeros
            assert!(output.iter().any(|&x| x != 0));
        }
    }

    #[test]
    fn test_encrypt_null_parameters() {
        let key = [1u8; AES256_KEY_SIZE];
        let iv = [2u8; AES256_IV_SIZE];
        let aad = [3u8; 8];
        let mut data = *b"secret data";
        let mut tag = [0u8; AES256_TAG_SIZE];
        unsafe {
            // key null
            assert!(!encrypt_aes_gcm_256(
                std::ptr::null(),
                iv.as_ptr(),
                std::ptr::null(),
                0,
                data.as_mut_ptr(),
                data.len(),
                tag.as_mut_ptr()
            ));

            // iv null
            assert!(!encrypt_aes_gcm_256(
                key.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                data.as_mut_ptr(),
                data.len(),
                tag.as_mut_ptr()
            ));

            // data null
            assert!(!encrypt_aes_gcm_256(
                key.as_ptr(),
                iv.as_ptr(),
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                data.len(),
                tag.as_mut_ptr()
            ));

            // tag_out null
            assert!(!encrypt_aes_gcm_256(
                key.as_ptr(),
                iv.as_ptr(),
                std::ptr::null(),
                0,
                data.as_mut_ptr(),
                data.len(),
                std::ptr::null_mut()
            ));

            // aad_len > 0 pero aad null
            assert!(!encrypt_aes_gcm_256(
                key.as_ptr(),
                iv.as_ptr(),
                std::ptr::null(),
                aad.len(),
                data.as_mut_ptr(),
                data.len(),
                tag.as_mut_ptr()
            ));
        }
    }

    #[test]
    fn test_decrypt_null_parameters() {
        let key = [1u8; AES256_KEY_SIZE];
        let iv = [2u8; AES256_IV_SIZE];
        let aad = [3u8; 8];
        let mut data = *b"secret data";
        let tag = [9u8; AES256_TAG_SIZE];
        unsafe {
            // key null
            assert!(!decrypt_aes_gcm_256(
                std::ptr::null(),
                iv.as_ptr(),
                std::ptr::null(),
                0,
                data.as_mut_ptr(),
                data.len(),
                tag.as_ptr()
            ));

            // iv null
            assert!(!decrypt_aes_gcm_256(
                key.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                data.as_mut_ptr(),
                data.len(),
                tag.as_ptr()
            ));

            // tag null
            assert!(!decrypt_aes_gcm_256(
                key.as_ptr(),
                iv.as_ptr(),
                std::ptr::null(),
                0,
                data.as_mut_ptr(),
                data.len(),
                std::ptr::null()
            ));

            // data null
            assert!(!decrypt_aes_gcm_256(
                key.as_ptr(),
                iv.as_ptr(),
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                data.len(),
                tag.as_ptr()
            ));

            // aad_len > 0 pero aad null
            assert!(!decrypt_aes_gcm_256(
                key.as_ptr(),
                iv.as_ptr(),
                std::ptr::null(),
                aad.len(),
                data.as_mut_ptr(),
                data.len(),
                tag.as_ptr()
            ));
        }
    }

    #[test]
    fn test_aes_gcm_roundtrip() {
        let key = [1u8; 32];
        let iv = [2u8; 12];
        let mut data = *b"super secret message";
        let mut tag = [0u8; 16];
        unsafe {
            // Encrypt
            let enc_res = encrypt_aes_gcm_256(
                key.as_ptr(),
                iv.as_ptr(),
                std::ptr::null(),
                0,
                data.as_mut_ptr(),
                data.len(),
                tag.as_mut_ptr(),
            );
            assert!(enc_res);
            assert_ne!(&data, b"super secret message"); // Data must have changed

            // Decrypt
            let dec_res = decrypt_aes_gcm_256(
                key.as_ptr(),
                iv.as_ptr(),
                std::ptr::null(),
                0,
                data.as_mut_ptr(),
                data.len(),
                tag.as_ptr(),
            );
            assert!(dec_res);
            assert_eq!(&data, b"super secret message"); // Data must be back to original
        }
    }

    #[test]
    fn test_argon2id_null_parameters() {
        let pass = b"password";
        let salt = b"salt";
        let mut out = [0u8; 32];
        unsafe {
            // password null
            assert!(!argon2id_hash(
                std::ptr::null(),
                pass.len(),
                salt.as_ptr(),
                salt.len(),
                out.as_mut_ptr(),
                out.len()
            ));

            // salt null
            assert!(!argon2id_hash(
                pass.as_ptr(),
                pass.len(),
                std::ptr::null(),
                salt.len(),
                out.as_mut_ptr(),
                out.len()
            ));

            // output null
            assert!(!argon2id_hash(
                pass.as_ptr(),
                pass.len(),
                salt.as_ptr(),
                salt.len(),
                std::ptr::null_mut(),
                1
            ));
        }
    }

    #[test]
    fn test_argon2id_variable_lengths() {
        let pass = b"password";
        let salt = b"somesalt";
        let sizes = [16, 32, 64];

        for &size in sizes.iter() {
            let mut out = vec![0u8; size];
            unsafe {
                let success = argon2id_hash(
                    pass.as_ptr(),
                    pass.len(),
                    salt.as_ptr(),
                    salt.len(),
                    out.as_mut_ptr(),
                    out.len(),
                );

                assert!(success, "Failed to generate hash for size: {}", size);
                assert!(
                    out.iter().any(|&x| x != 0),
                    "Hash output is empty for size: {}",
                    size
                );
                assert_eq!(
                    out.len(),
                    size,
                    "The output buffer length ({}) does not match the requested size ({})",
                    out.len(),
                    size
                );
            }
        }
    }

    fn hash_params(password: &[u8], salt: &[u8], m: u32, t: u32, p: u32) -> Option<[u8; 32]> {
        let mut out = [0u8; 32];
        let ok = unsafe {
            argon2id_hash_params(
                password.as_ptr(),
                password.len(),
                salt.as_ptr(),
                salt.len(),
                m,
                t,
                p,
                out.as_mut_ptr(),
                out.len(),
            )
        };
        ok.then_some(out)
    }

    #[test]
    fn test_argon2id_params_null_parameters() {
        let mut out = [0u8; 32];
        unsafe {
            assert!(!argon2id_hash_params(
                std::ptr::null(),
                1,
                b"saltsalt".as_ptr(),
                8,
                8,
                1,
                1,
                out.as_mut_ptr(),
                out.len()
            ));
            assert!(!argon2id_hash_params(
                b"pw".as_ptr(),
                2,
                std::ptr::null(),
                8,
                8,
                1,
                1,
                out.as_mut_ptr(),
                out.len()
            ));
            assert!(!argon2id_hash_params(
                b"pw".as_ptr(),
                2,
                b"saltsalt".as_ptr(),
                8,
                8,
                1,
                1,
                std::ptr::null_mut(),
                32
            ));
        }
    }

    #[test]
    fn test_argon2id_params_is_deterministic() {
        let a = hash_params(b"password", b"somesalt", 8, 1, 1).unwrap();
        let b = hash_params(b"password", b"somesalt", 8, 1, 1).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn test_argon2id_params_change_output() {
        let base = hash_params(b"password", b"somesalt", 16, 1, 1).unwrap();
        assert_ne!(
            base,
            hash_params(b"password", b"somesalt", 32, 1, 1).unwrap()
        );
        assert_ne!(
            base,
            hash_params(b"password", b"somesalt", 16, 2, 1).unwrap()
        );
        assert_ne!(
            base,
            hash_params(b"password", b"somesalt", 16, 1, 2).unwrap()
        );
    }

    #[test]
    fn test_argon2id_params_matches_default_hash() {
        // Argon2::default() is Argon2id v1.3 with m=19456, t=2, p=1.
        let mut expected = [0u8; 32];
        unsafe {
            assert!(argon2id_hash(
                b"password".as_ptr(),
                8,
                b"somesalt".as_ptr(),
                8,
                expected.as_mut_ptr(),
                expected.len()
            ));
        }
        let actual = hash_params(b"password", b"somesalt", 19456, 2, 1).unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn test_argon2id_params_rejects_invalid_parameters() {
        // Memory must be at least 8 KiB per lane, and t/p at least 1.
        assert!(hash_params(b"password", b"somesalt", 7, 1, 1).is_none());
        assert!(hash_params(b"password", b"somesalt", 8, 0, 1).is_none());
        assert!(hash_params(b"password", b"somesalt", 8, 1, 0).is_none());
        // Salt shorter than 8 bytes.
        assert!(hash_params(b"password", b"salt", 8, 1, 1).is_none());
    }

    #[test]
    fn test_random_bytes_null_parameter() {
        unsafe {
            assert!(!random_bytes(std::ptr::null_mut(), 16));
        }
    }

    #[test]
    fn test_random_bytes_empty_buffer() {
        let mut out = [0u8; 0];
        unsafe {
            assert!(random_bytes(out.as_mut_ptr(), 0));
        }
    }

    #[test]
    fn test_random_bytes_fills_buffer() {
        let mut first = [0u8; 32];
        let mut second = [0u8; 32];
        unsafe {
            assert!(random_bytes(first.as_mut_ptr(), first.len()));
            assert!(random_bytes(second.as_mut_ptr(), second.len()));
        }
        // 2^-256 chance of a false failure for each assertion.
        assert_ne!(first, [0u8; 32]);
        assert_ne!(first, second);
    }

    #[test]
    fn test_secure_set_zero_null_parameter() {
        unsafe {
            assert!(!secure_set_zero(std::ptr::null_mut(), 16));
        }
    }

    #[test]
    fn test_zeroize() {
        let mut sensitive_data = [5u8; 10];
        unsafe {
            secure_set_zero(sensitive_data.as_mut_ptr(), sensitive_data.len());
        }
        assert_eq!(sensitive_data, [0u8; 10]);
    }

    #[test]
    fn test_secure_alloc_zero_length_is_null() {
        assert!(secure_alloc(0).is_null());
    }

    #[test]
    fn test_secure_alloc_is_writable() {
        const LEN: usize = 100;
        let ptr = secure_alloc(LEN);
        assert!(!ptr.is_null());
        let data = unsafe { slice::from_raw_parts_mut(ptr, LEN) };
        data.fill(0xA5);
        assert!(data.iter().all(|&b| b == 0xA5));
        unsafe { secure_free(ptr) };
    }

    #[test]
    fn test_secure_alloc_is_aligned_for_its_length() {
        let ptr = secure_alloc(64);
        assert!(!ptr.is_null());
        assert_eq!(ptr as usize % 16, 0);
        unsafe { secure_free(ptr) };
    }

    #[test]
    fn test_secure_free_null_is_noop() {
        unsafe { secure_free(std::ptr::null_mut()) };
    }

    #[test]
    fn test_secure_protect_null_is_rejected() {
        unsafe {
            assert!(!secure_noaccess(std::ptr::null_mut()));
            assert!(!secure_readonly(std::ptr::null_mut()));
            assert!(!secure_readwrite(std::ptr::null_mut()));
        }
    }

    #[test]
    fn test_secure_protect_round_trip() {
        const LEN: usize = 32;
        let ptr = secure_alloc(LEN);
        assert!(!ptr.is_null());
        unsafe {
            assert!(secure_noaccess(ptr));
            assert!(secure_readonly(ptr));
            assert_eq!(*ptr, 0xdb); // sodium_malloc's fill byte, still readable
            assert!(secure_readwrite(ptr));
            *ptr = 7;
            assert_eq!(*ptr, 7);
            // Freeing works from any protection state.
            assert!(secure_noaccess(ptr));
            secure_free(ptr);
        }
    }
}
