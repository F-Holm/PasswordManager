//! Bounds-checked little-endian reading and writing.

use std::ops::Range;

use crate::DecodeError;

const TRUNCATED: DecodeError = DecodeError::Malformed("unexpected end of data");

/// Reads a buffer from start to end.
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    /// The next `len` bytes and where they are in the buffer.
    pub(crate) fn take_range(
        &mut self,
        len: usize,
    ) -> Result<(Range<usize>, &'a [u8]), DecodeError> {
        let end = self.position.checked_add(len).ok_or(TRUNCATED)?;
        let range = self.position..end;
        let taken = self.bytes.get(range.clone()).ok_or(TRUNCATED)?;
        self.position = end;
        Ok((range, taken))
    }

    pub(crate) fn take(&mut self, len: usize) -> Result<&'a [u8], DecodeError> {
        self.take_range(len).map(|(_, taken)| taken)
    }

    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        self.take(N)?.try_into().map_err(|_| TRUNCATED)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, DecodeError> {
        self.array::<1>().map(|[byte]| byte)
    }

    pub(crate) fn u32(&mut self) -> Result<u32, DecodeError> {
        self.array().map(u32::from_le_bytes)
    }

    /// Reads a u32 that counts bytes or items.
    pub(crate) fn size(&mut self) -> Result<usize, DecodeError> {
        usize::try_from(self.u32()?).map_err(|_| TRUNCATED)
    }

    /// Everything not read yet.
    pub(crate) fn rest(&self) -> &'a [u8] {
        self.bytes.get(self.position..).unwrap_or_default()
    }
}

/// Fills a buffer from start to end. Every method returns `None` if the value
/// does not fit; the writer must not be used after that.
pub(crate) struct Writer<'a> {
    free: &'a mut [u8],
}

impl<'a> Writer<'a> {
    pub(crate) fn new(buffer: &'a mut [u8]) -> Self {
        Self { free: buffer }
    }

    pub(crate) fn put(&mut self, bytes: &[u8]) -> Option<()> {
        let (target, free) = std::mem::take(&mut self.free).split_at_mut_checked(bytes.len())?;
        target.copy_from_slice(bytes);
        self.free = free;
        Some(())
    }

    pub(crate) fn size(&mut self, value: usize) -> Option<()> {
        self.put(&u32::try_from(value).ok()?.to_le_bytes())
    }

    /// Writes `bytes` followed by zeros up to `width`.
    pub(crate) fn padded(&mut self, bytes: &[u8], width: usize) -> Option<()> {
        let (target, free) = std::mem::take(&mut self.free).split_at_mut_checked(width)?;
        let (start, padding) = target.split_at_mut_checked(bytes.len())?;
        start.copy_from_slice(bytes);
        padding.fill(0);
        self.free = free;
        Some(())
    }

    pub(crate) fn is_full(&self) -> bool {
        self.free.is_empty()
    }
}

/// The text before the first NUL of a NUL-padded buffer, or an error if
/// anything but padding follows it.
pub(crate) fn trim_padding(padded: &[u8]) -> Result<&[u8], DecodeError> {
    let len = padded.iter().position(|&b| b == 0).unwrap_or(padded.len());
    let (text, padding) = padded.split_at_checked(len).ok_or(TRUNCATED)?;
    if !is_zero(padding) {
        return Err(DecodeError::Malformed("text continues after its end"));
    }
    Ok(text)
}

pub(crate) fn is_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b == 0)
}
