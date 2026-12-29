//! Copying accounts between vaults through an encrypted file.

use std::path::Path;

use pm_crypto::{CryptoError, EncryptionKey, SecretBytes};
use pm_model::export::{
    ExportHeader, ExportKeyInfo, HEADER_SIZE, MAX_FILE_SIZE, PayloadReader, PayloadWriter,
    payload_size,
};
use pm_model::{AccountError, Uid};

use crate::vault::open_stored;
use crate::{Error, Result, Vault, sealing};

const TOO_SHORT: Error = Error::Corrupted("the file is truncated");

impl Vault {
    /// Writes every account to a new file at `path`.
    ///
    /// The file opens with the master password the vault has now, even if it
    /// changes later. It appears at `path` complete or not at all.
    ///
    /// # Errors
    ///
    /// [`Error::FileAlreadyExists`] if anything is at `path`,
    /// [`Error::AccountDamaged`] if an account cannot be decrypted, and
    /// [`Error::ExportTooLarge`].
    pub fn export(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let file = self.read(|reader, key| {
            let sizes = reader.sizes()?;
            let payload_size =
                payload_size(sizes.iter().map(|(_, size)| *size)).ok_or(Error::ExportTooLarge)?;
            let mut file = SecretBytes::zeroed(HEADER_SIZE.saturating_add(payload_size))?;
            let (header, payload) = split_header(&mut file)?;

            let mut writer = PayloadWriter::new(payload, sizes.len()).map_err(export_error)?;
            for (id, _) in sizes {
                let (_, _, account) = open_stored(reader, key, id)?;
                writer.push(&account).map_err(export_error)?;
            }
            if !writer.is_complete() {
                return Err(Error::Corrupted("wrong size for the fields"));
            }

            // The key is the vault's, so its salt and costs are too.
            let meta = reader.meta()?;
            let key_info = ExportKeyInfo {
                salt: meta.salt,
                kdf_params: meta.kdf_params,
            };
            let seal = key.encrypt(&key_info.context(), payload)?;
            header.copy_from_slice(&ExportHeader { key_info, seal }.encode());
            Ok(file)
        })?;
        Ok(pm_storage::create_file(path.as_ref(), file.as_slice())?)
    }

    /// Adds every account of the export at `path` to the end of the list,
    /// all or none, and returns how many there were. `password` is the
    /// master password the exported vault had at that moment.
    ///
    /// # Errors
    ///
    /// [`Error::WrongPassword`] if the password is wrong or the file was
    /// altered, [`Error::Corrupted`] if it is not a valid export, and
    /// [`Error::UnsupportedVersion`].
    pub fn import(&mut self, path: impl AsRef<Path>, password: &str) -> Result<usize> {
        let mut file = pm_storage::read_file(path.as_ref(), MAX_FILE_SIZE)?;
        let (header, payload) = split_header(&mut file)?;
        let header = ExportHeader::decode(header)?;
        let key = EncryptionKey::derive(
            password.as_bytes(),
            &header.key_info.salt,
            header.key_info.kdf_params,
        )?;
        key.decrypt(&header.key_info.context(), &header.seal, payload)
            .map_err(|error| match error {
                CryptoError::Authentication => Error::WrongPassword,
                other => other.into(),
            })?;

        self.write(|writer, key| {
            let mut count: usize = 0;
            for account in PayloadReader::new(payload)? {
                let sealed = sealing::seal_account(key, Uid::random()?, &account?)?;
                writer.add(&sealed)?;
                count = count.saturating_add(1);
            }
            Ok(count)
        })
    }
}

fn split_header(file: &mut SecretBytes) -> Result<(&mut [u8], &mut [u8])> {
    file.as_mut_slice()
        .split_at_mut_checked(HEADER_SIZE)
        .ok_or(TOO_SHORT)
}

fn export_error(error: AccountError) -> Error {
    match error {
        AccountError::TooLarge => Error::ExportTooLarge,
        other => other.into(),
    }
}
