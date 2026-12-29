use pm_crypto::CryptoError;

use crate::{MAX_DESCRIPTION_SIZE, MAX_FIELD_NAME_SIZE, MAX_FIELD_VALUE_SIZE};

/// Why an account cannot be built. Sizes are in bytes of UTF-8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AccountError {
    /// The description does not fit.
    #[error("the description is longer than {MAX_DESCRIPTION_SIZE} bytes")]
    DescriptionTooLong,
    /// The description contains a NUL character.
    #[error("the description contains a NUL character")]
    DescriptionContainsNul,
    /// The name of the field at this index does not fit.
    #[error("the name of field {0} is longer than {MAX_FIELD_NAME_SIZE} bytes")]
    FieldNameTooLong(usize),
    /// The name of the field at this index contains a NUL character.
    #[error("the name of field {0} contains a NUL character")]
    FieldNameContainsNul(usize),
    /// The value of the field at this index does not fit.
    #[error("the value of field {0} is longer than {MAX_FIELD_VALUE_SIZE} bytes")]
    FieldValueTooLong(usize),
    /// The fields do not fit in an account together.
    #[error("the account is too large")]
    TooLarge,
    /// The guarded memory for the account could not be allocated.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

/// Why stored data cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DecodeError {
    /// The data does not follow the format.
    #[error("malformed data: {0}")]
    Malformed(&'static str),
    /// A newer version of the program wrote the data.
    #[error("format version {0} is not supported")]
    UnsupportedVersion(u32),
    /// The guarded memory for the data could not be allocated.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}
