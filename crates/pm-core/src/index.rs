use std::fmt;
use std::ops::Range;

use pm_crypto::{EncryptionKey, SecretBytes};
use pm_model::{AccountId, MAX_DESCRIPTION_SIZE, Revision, parse_description};
use pm_storage::IndexRow;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::{Error, Result, sealing};

/// An account as shown in a list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IndexEntry<'a> {
    /// Identifies the account.
    pub id: AccountId,
    /// 0-based place in the list, as
    /// [`Vault::move_to`](crate::Vault::move_to) takes it. Damaged accounts
    /// take places too.
    pub position: usize,
    /// Changes when the account is edited.
    pub revision: Revision,
    /// The decrypted description.
    pub description: &'a str,
}

impl fmt::Debug for IndexEntry<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IndexEntry")
            .field("id", &self.id)
            .field("position", &self.position)
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

/// The list of accounts at one moment, without their fields.
///
/// It is independent of the vault: it does not follow later changes, and
/// its descriptions stay in guarded memory until it is dropped. Drop it when
/// locking the vault.
pub struct Index {
    /// Every description, padded, one after the other.
    descriptions: SecretBytes,
    slots: Vec<Slot>,
    damaged: Vec<AccountId>,
}

struct Slot {
    id: AccountId,
    position: usize,
    revision: Revision,
    description: Range<usize>,
}

impl Index {
    pub(crate) fn open(
        key: &EncryptionKey,
        rows: &[(AccountId, Option<IndexRow>)],
    ) -> Result<Self> {
        let size = rows
            .len()
            .checked_mul(MAX_DESCRIPTION_SIZE)
            .ok_or(Error::Corrupted("impossible count"))?;
        let mut descriptions = SecretBytes::zeroed(size)?;
        let mut slots = Vec::with_capacity(rows.len());
        let mut damaged = Vec::new();
        let (buffers, _) = descriptions
            .as_mut_slice()
            .as_chunks_mut::<MAX_DESCRIPTION_SIZE>();
        for (position, ((id, row), buffer)) in rows.iter().zip(buffers).enumerate() {
            let opened = row.as_ref().and_then(|row| {
                sealing::open_description(key, row.uid, &row.description, buffer).ok()?;
                Some((row.revision, parse_description(buffer).ok()?.len()))
            });
            let Some((revision, len)) = opened else {
                damaged.push(*id);
                continue;
            };
            let start = position.saturating_mul(MAX_DESCRIPTION_SIZE);
            slots.push(Slot {
                id: *id,
                position,
                revision,
                description: start..start.saturating_add(len),
            });
        }
        Ok(Self {
            descriptions,
            slots,
            damaged,
        })
    }

    /// Number of readable accounts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether there are no readable accounts.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The readable accounts, in list order.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = IndexEntry<'_>> {
        self.slots.iter().map(|slot| IndexEntry {
            id: slot.id,
            position: slot.position,
            revision: slot.revision,
            description: self
                .descriptions
                .as_slice()
                .get(slot.description.clone())
                .and_then(|text| std::str::from_utf8(text).ok())
                .unwrap_or_default(),
        })
    }

    /// The accounts whose description contains `query`, ignoring case,
    /// accents and other marks: `pinguino` finds `PINGÜINO` and the other way
    /// around. An empty query matches every account.
    pub fn search(&self, query: &str) -> impl Iterator<Item = IndexEntry<'_>> {
        self.entries()
            .filter(move |entry| contains_folded(entry.description, query))
    }

    /// Accounts whose description is damaged or was tampered with. They can
    /// only be removed.
    #[must_use]
    pub fn damaged(&self) -> &[AccountId] {
        &self.damaged
    }
}

impl fmt::Debug for Index {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Index")
            .field("len", &self.len())
            .field("damaged", &self.damaged)
            .finish_non_exhaustive()
    }
}

/// Compares in place: a folded copy would leave the text behind in ordinary
/// memory.
fn contains_folded(text: &str, query: &str) -> bool {
    let mut rest = folded(text);
    loop {
        let mut candidate = rest.clone();
        if folded(query).all(|expected| candidate.next() == Some(expected)) {
            return true;
        }
        if rest.next().is_none() {
            return false;
        }
    }
}

/// The letters of `text` in lowercase and without marks.
fn folded(text: &str) -> impl Iterator<Item = char> + Clone {
    text.chars()
        .flat_map(char::to_lowercase)
        .nfd()
        .filter(|&c| !is_combining_mark(c))
}
