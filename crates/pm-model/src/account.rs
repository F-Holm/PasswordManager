use std::fmt;
use std::ops::Range;

use pm_crypto::{SecretBytes, SecretString};

use crate::codec::{Reader, Writer, is_zero, trim_padding};
use crate::{AccountError, DecodeError};

/// Longest description, in bytes.
pub const MAX_DESCRIPTION_SIZE: usize = 128;
/// Longest field name, in bytes.
pub const MAX_FIELD_NAME_SIZE: usize = 64;
/// Longest field value, in bytes (64 KiB).
pub const MAX_FIELD_VALUE_SIZE: usize = 64 << 10;
/// Smallest size of encoded fields, in bytes (4 KiB).
pub const MIN_ENCODED_FIELDS_SIZE: usize = 4 << 10;
/// Largest size of encoded fields, in bytes (1 MiB).
pub const MAX_ENCODED_FIELDS_SIZE: usize = 1 << 20;

const FIELDS_VERSION: u8 = 1;
/// Version and field count.
const HEADER_SIZE: usize = 1 + 4;
/// Kind, name and value size; the value follows.
const FIELD_OVERHEAD: usize = 1 + MAX_FIELD_NAME_SIZE + 4;

/// What a field holds, so a user interface can present it properly. Every
/// value is a secret whatever its kind.
///
/// Kinds without a constant here come from newer programs: show them as
/// text and keep them when saving the account again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FieldKind(u8);

impl FieldKind {
    /// Plain text, such as a user name or a password.
    pub const TEXT: Self = Self(0);
    /// An email address.
    pub const EMAIL: Self = Self(1);
    /// A web address.
    pub const URL: Self = Self(2);
    /// Text of several lines.
    pub const NOTE: Self = Self(3);
    /// The secret of a time-based one-time password.
    pub const TOTP: Self = Self(4);

    /// Wraps a stored kind.
    #[must_use]
    pub const fn from_code(code: u8) -> Self {
        Self(code)
    }

    /// The stored form of the kind.
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }
}

/// A field of an account.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Field<'a> {
    /// What the value is.
    pub kind: FieldKind,
    /// The label shown to the user.
    pub name: &'a str,
    /// The secret itself.
    pub value: &'a str,
}

impl fmt::Debug for Field<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Field")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// A decrypted account: a description, shown in lists and searched, plus any
/// number of fields.
///
/// Every text lives in guarded memory. The fields are kept in the encoded
/// form that gets encrypted:
///
/// ```text
/// u8   format version (1)
/// u32  field count
/// for each field:
///   u8        kind
///   [u8; 64]  name, padded with NULs
///   u32       value size
///   [u8]      value
/// zeros up to the padded size
/// ```
///
/// Integers are little-endian and texts are UTF-8. The padded size is a
/// power of two, at least 4 KiB, so the size of the ciphertext says little
/// about the account.
pub struct Account {
    description: SecretString,
    encoded_fields: SecretBytes,
    slots: Vec<FieldSlot>,
}

/// Where a field is inside `Account::encoded_fields`.
struct FieldSlot {
    kind: FieldKind,
    name: Range<usize>,
    value: Range<usize>,
}

impl Account {
    /// Starts building an account.
    pub fn builder(description: &str) -> AccountBuilder<'_> {
        AccountBuilder {
            description,
            fields: Vec::new(),
        }
    }

    /// The description.
    #[must_use]
    pub fn description(&self) -> &str {
        self.description.expose()
    }

    /// Number of fields.
    #[must_use]
    pub fn field_count(&self) -> usize {
        self.slots.len()
    }

    /// The fields, in order.
    pub fn fields(&self) -> impl ExactSizeIterator<Item = Field<'_>> {
        self.slots.iter().map(|slot| Field {
            kind: slot.kind,
            name: self.text(&slot.name),
            value: self.text(&slot.value),
        })
    }

    /// Text at a range checked when the slot was created.
    fn text(&self, range: &Range<usize>) -> &str {
        self.encoded_fields
            .as_slice()
            .get(range.clone())
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .unwrap_or_default()
    }

    /// The description padded with NULs to [`MAX_DESCRIPTION_SIZE`].
    ///
    /// # Errors
    ///
    /// Fails if the guarded memory cannot be allocated.
    pub fn encode_description(&self) -> Result<SecretBytes, AccountError> {
        let mut encoded = SecretBytes::zeroed(MAX_DESCRIPTION_SIZE)?;
        Writer::new(encoded.as_mut_slice())
            .put(self.description().as_bytes())
            .ok_or(AccountError::DescriptionTooLong)?;
        Ok(encoded)
    }

    /// The fields in their encoded form.
    #[must_use]
    pub fn encoded_fields(&self) -> &[u8] {
        self.encoded_fields.as_slice()
    }

    /// Reads an account back from its two encoded parts.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Malformed`] unless they are exactly what encoding some
    /// account produces.
    pub fn decode(description: &[u8], encoded_fields: SecretBytes) -> Result<Self, DecodeError> {
        let description = SecretString::new(parse_description(description)?)?;
        let slots = parse_fields(encoded_fields.as_slice())?;
        Ok(Self {
            description,
            encoded_fields,
            slots,
        })
    }
}

impl fmt::Debug for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Account([REDACTED])")
    }
}

/// The text of a description padded to [`MAX_DESCRIPTION_SIZE`], without
/// copying it.
///
/// # Errors
///
/// [`DecodeError::Malformed`] if it has another size, is not UTF-8 or
/// continues after its padding starts.
pub fn parse_description(padded: &[u8]) -> Result<&str, DecodeError> {
    if padded.len() != MAX_DESCRIPTION_SIZE {
        return Err(DecodeError::Malformed("wrong description size"));
    }
    std::str::from_utf8(trim_padding(padded)?)
        .map_err(|_| DecodeError::Malformed("text is not UTF-8"))
}

/// Whether encoded fields can have this size.
#[must_use]
pub fn is_valid_encoded_fields_size(size: usize) -> bool {
    (MIN_ENCODED_FIELDS_SIZE..=MAX_ENCODED_FIELDS_SIZE).contains(&size) && size.is_power_of_two()
}

fn parse_fields(encoded: &[u8]) -> Result<Vec<FieldSlot>, DecodeError> {
    if !is_valid_encoded_fields_size(encoded.len()) {
        return Err(DecodeError::Malformed("wrong size for the fields"));
    }
    let mut reader = Reader::new(encoded);
    if reader.u8()? != FIELDS_VERSION {
        return Err(DecodeError::Malformed("unknown version of the fields"));
    }
    let count = reader.size()?;
    // The count is not trusted with an allocation.
    let mut slots = Vec::new();
    for _ in 0..count {
        let kind = FieldKind::from_code(reader.u8()?);

        let (range, padded) = reader.take_range(MAX_FIELD_NAME_SIZE)?;
        let name = trim_padding(padded)?;
        let name_end = range.start.saturating_add(name.len());

        let value_size = reader.size()?;
        if value_size > MAX_FIELD_VALUE_SIZE {
            return Err(DecodeError::Malformed("field value too long"));
        }
        let (value_range, value) = reader.take_range(value_size)?;

        if std::str::from_utf8(name).is_err() || std::str::from_utf8(value).is_err() {
            return Err(DecodeError::Malformed("text is not UTF-8"));
        }
        slots.push(FieldSlot {
            kind,
            name: range.start..name_end,
            value: value_range,
        });
    }
    if !is_zero(reader.rest()) {
        return Err(DecodeError::Malformed("data after the last field"));
    }
    let used = encoded.len().saturating_sub(reader.rest().len());
    if padded_size(used) != Some(encoded.len()) {
        return Err(DecodeError::Malformed("too much padding"));
    }
    Ok(slots)
}

/// Size that encoded fields of `size` bytes are padded to, or `None` if they
/// are too large.
fn padded_size(size: usize) -> Option<usize> {
    let padded = size
        .max(MIN_ENCODED_FIELDS_SIZE)
        .checked_next_power_of_two()?;
    (padded <= MAX_ENCODED_FIELDS_SIZE).then_some(padded)
}

/// Collects the parts of an [`Account`].
///
/// It only borrows them, so building an account leaves no copies behind.
#[derive(Clone)]
#[must_use = "call `build` to get the account"]
pub struct AccountBuilder<'a> {
    description: &'a str,
    fields: Vec<Field<'a>>,
}

impl<'a> AccountBuilder<'a> {
    /// Adds a field after the ones added so far.
    pub fn field(mut self, kind: FieldKind, name: &'a str, value: &'a str) -> Self {
        self.fields.push(Field { kind, name, value });
        self
    }

    /// Checks every part and copies them into guarded memory.
    ///
    /// # Errors
    ///
    /// Says which part exceeds which limit.
    pub fn build(self) -> Result<Account, AccountError> {
        if self.description.len() > MAX_DESCRIPTION_SIZE {
            return Err(AccountError::DescriptionTooLong);
        }
        if self.description.contains('\0') {
            return Err(AccountError::DescriptionContainsNul);
        }
        let mut size = HEADER_SIZE;
        for (index, field) in self.fields.iter().enumerate() {
            if field.name.len() > MAX_FIELD_NAME_SIZE {
                return Err(AccountError::FieldNameTooLong(index));
            }
            if field.name.contains('\0') {
                return Err(AccountError::FieldNameContainsNul(index));
            }
            if field.value.len() > MAX_FIELD_VALUE_SIZE {
                return Err(AccountError::FieldValueTooLong(index));
            }
            size = size.saturating_add(FIELD_OVERHEAD + field.value.len());
        }
        let padded = padded_size(size).ok_or(AccountError::TooLarge)?;

        let mut encoded_fields = SecretBytes::zeroed(padded)?;
        self.write_fields(&mut Writer::new(encoded_fields.as_mut_slice()))
            .ok_or(AccountError::TooLarge)?;
        // Reading back what was written yields the slots, and proves that
        // whatever gets saved can be opened again.
        let slots = parse_fields(encoded_fields.as_slice()).map_err(|_| AccountError::TooLarge)?;
        Ok(Account {
            description: SecretString::new(self.description)?,
            encoded_fields,
            slots,
        })
    }

    fn write_fields(&self, writer: &mut Writer<'_>) -> Option<()> {
        writer.put(&[FIELDS_VERSION])?;
        writer.size(self.fields.len())?;
        for field in &self.fields {
            writer.put(&[field.kind.code()])?;
            writer.padded(field.name.as_bytes(), MAX_FIELD_NAME_SIZE)?;
            writer.size(field.value.len())?;
            writer.put(field.value.as_bytes())?;
        }
        Some(())
    }
}

impl fmt::Debug for AccountBuilder<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccountBuilder([REDACTED])")
    }
}
