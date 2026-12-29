//! Accounts and file formats of the password manager. Performs no I/O.

mod account;
mod codec;
mod error;
pub mod export;
mod id;
mod sealed;

pub use account::{
    Account, AccountBuilder, Field, FieldKind, MAX_DESCRIPTION_SIZE, MAX_ENCODED_FIELDS_SIZE,
    MAX_FIELD_NAME_SIZE, MAX_FIELD_VALUE_SIZE, MIN_ENCODED_FIELDS_SIZE, decode_description,
    is_valid_encoded_fields_size,
};
pub use error::{AccountError, DecodeError};
pub use id::{AccountId, KeyEpoch, Revision, Uid};
pub use sealed::{SealedAccount, SealedDescription, SealedFields, VERIFIER_SIZE, VaultMeta};
