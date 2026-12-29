//! File format of an exported vault.
//!
//! ```text
//! offset  size  field
//!      0     8  magic "PMVAULTX"
//!      8     4  format version (1)
//!     12    16  Argon2id salt
//!     28     4  Argon2id memory, in KiB
//!     32     4  Argon2id passes
//!     36     4  Argon2id lanes
//!     40    12  AES-256-GCM nonce
//!     52    16  AES-256-GCM tag
//!     68     -  encrypted payload
//! ```
//!
//! The payload is a u32 account count and then, for each account in list
//! order, its padded description, the u32 size of its encoded fields and the
//! encoded fields (see [`Account`]). Integers are little-endian.
//!
//! Bytes 0 to 39 are authenticated together with the payload.

use pm_crypto::{KdfParams, NONCE_SIZE, Salt, Seal, SecretBytes, TAG_SIZE};

use crate::codec::{Reader, Writer};
use crate::{Account, AccountError, DecodeError, MAX_DESCRIPTION_SIZE};

/// Size of the header, in bytes.
pub const HEADER_SIZE: usize = AUTHENTICATED_SIZE + NONCE_SIZE + TAG_SIZE;
/// Largest export, in bytes (256 MiB), so a bogus file cannot exhaust the
/// memory.
pub const MAX_FILE_SIZE: usize = 256 << 20;

const MAGIC: &[u8; 8] = b"PMVAULTX";
const VERSION: u32 = 1;
const LABEL: &[u8] = b"vault.export";
const AUTHENTICATED_SIZE: usize = MAGIC.len() + 4 + Salt::SIZE + 3 * 4;
const COUNT_SIZE: usize = 4;
/// Bytes of an account in the payload besides its encoded fields.
const ACCOUNT_OVERHEAD: usize = MAX_DESCRIPTION_SIZE + 4;

/// How the key of an export is derived from its password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportKeyInfo {
    /// Salt of the password.
    pub salt: Salt,
    /// Costs of deriving the key.
    pub kdf_params: KdfParams,
}

impl ExportKeyInfo {
    /// The data to authenticate together with the payload.
    #[must_use]
    pub fn context(&self) -> Vec<u8> {
        [LABEL, &self.authenticated_header()].concat()
    }

    fn authenticated_header(&self) -> Vec<u8> {
        [
            MAGIC.as_slice(),
            &VERSION.to_le_bytes(),
            self.salt.as_bytes(),
            &self.kdf_params.memory_kib().to_le_bytes(),
            &self.kdf_params.iterations().to_le_bytes(),
            &self.kdf_params.parallelism().to_le_bytes(),
        ]
        .concat()
    }
}

/// Everything in an export before its payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportHeader {
    /// How to derive the key.
    pub key_info: ExportKeyInfo,
    /// What decrypting the payload takes.
    pub seal: Seal,
}

impl ExportHeader {
    /// The first [`HEADER_SIZE`] bytes of the file.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut header = self.key_info.authenticated_header();
        header.extend_from_slice(&self.seal.nonce);
        header.extend_from_slice(&self.seal.tag);
        header
    }

    /// Reads the header at the start of `file`.
    ///
    /// # Errors
    ///
    /// [`DecodeError::UnsupportedVersion`] for a file from a newer program,
    /// [`DecodeError::Malformed`] for anything else that is not an export.
    pub fn decode(file: &[u8]) -> Result<Self, DecodeError> {
        let mut reader = Reader::new(file);
        if reader.array()? != *MAGIC {
            return Err(DecodeError::Malformed("not an exported vault"));
        }
        match reader.u32()? {
            VERSION => {}
            0 => return Err(DecodeError::Malformed("version 0")),
            newer => return Err(DecodeError::UnsupportedVersion(newer)),
        }
        let salt = Salt::from_bytes(reader.array()?);
        let kdf_params = KdfParams::new(reader.u32()?, reader.u32()?, reader.u32()?)
            .map_err(|_| DecodeError::Malformed("key derivation costs out of range"))?;
        Ok(Self {
            key_info: ExportKeyInfo { salt, kdf_params },
            seal: Seal {
                nonce: reader.array()?,
                tag: reader.array()?,
            },
        })
    }
}

/// Size of the payload for accounts whose encoded fields have these sizes,
/// or `None` if the file would exceed [`MAX_FILE_SIZE`].
pub fn payload_size(encoded_fields_sizes: impl IntoIterator<Item = usize>) -> Option<usize> {
    let size = encoded_fields_sizes
        .into_iter()
        .try_fold(COUNT_SIZE, |total, size| {
            total.checked_add(ACCOUNT_OVERHEAD)?.checked_add(size)
        })?;
    (size <= MAX_FILE_SIZE - HEADER_SIZE).then_some(size)
}

/// Writes the payload into a buffer of [`payload_size`] bytes.
pub struct PayloadWriter<'a> {
    writer: Writer<'a>,
    missing: usize,
}

impl<'a> PayloadWriter<'a> {
    /// Starts a payload of `count` accounts.
    ///
    /// # Errors
    ///
    /// [`AccountError::TooLarge`] if `buffer` cannot hold it.
    pub fn new(buffer: &'a mut [u8], count: usize) -> Result<Self, AccountError> {
        let mut writer = Writer::new(buffer);
        writer.size(count).ok_or(AccountError::TooLarge)?;
        Ok(Self {
            writer,
            missing: count,
        })
    }

    /// Adds an account.
    ///
    /// # Errors
    ///
    /// [`AccountError::TooLarge`] if it does not fit.
    pub fn push(&mut self, account: &Account) -> Result<(), AccountError> {
        let fields = account.encoded_fields();
        self.missing = self.missing.checked_sub(1).ok_or(AccountError::TooLarge)?;
        self.writer
            .padded(account.description().as_bytes(), MAX_DESCRIPTION_SIZE)
            .and_then(|()| self.writer.size(fields.len()))
            .and_then(|()| self.writer.put(fields))
            .ok_or(AccountError::TooLarge)
    }

    /// Whether every account was added and the buffer is exactly full.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.missing == 0 && self.writer.is_full()
    }
}

/// Reads the accounts of a decrypted payload one at a time.
///
/// After an error the iterator ends.
pub struct PayloadReader<'a> {
    reader: Reader<'a>,
    missing: usize,
    done: bool,
}

impl<'a> PayloadReader<'a> {
    /// Starts reading.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Malformed`] if there is no account count.
    pub fn new(payload: &'a [u8]) -> Result<Self, DecodeError> {
        let mut reader = Reader::new(payload);
        let missing = reader.size()?;
        Ok(Self {
            reader,
            missing,
            done: false,
        })
    }

    fn read_account(&mut self) -> Result<Account, DecodeError> {
        let description = self.reader.take(MAX_DESCRIPTION_SIZE)?;
        let size = self.reader.size()?;
        let fields = self.reader.take(size)?;
        Account::decode(description, SecretBytes::copy_from(fields)?)
    }
}

impl Iterator for PayloadReader<'_> {
    type Item = Result<Account, DecodeError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        if let Some(missing) = self.missing.checked_sub(1) {
            self.missing = missing;
            let account = self.read_account();
            self.done = account.is_err();
            return Some(account);
        }
        self.done = true;
        (!self.reader.rest().is_empty())
            .then_some(Err(DecodeError::Malformed("data after the last account")))
    }
}
