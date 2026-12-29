//! Turning accounts into ciphertexts and back.
//!
//! Every ciphertext is bound to what it is and to its account, so parts
//! cannot be swapped inside a vault. Plaintext only ever exists in guarded
//! memory.

use pm_crypto::{CryptoError, EncryptionKey, KdfParams, Salt, Seal, SecretBytes};
use pm_model::{
    Account, KeyEpoch, MAX_DESCRIPTION_SIZE, SealedAccount, SealedDescription, SealedFields, Uid,
    VERIFIER_SIZE, VaultMeta,
};

use crate::{Error, Result};

const DESCRIPTION_LABEL: &[u8] = b"account.description";
const FIELDS_LABEL: &[u8] = b"account.data";
const VERIFIER_LABEL: &[u8] = b"vault.verifier";

fn context(label: &[u8], uid: Uid) -> Vec<u8> {
    [label, uid.as_bytes()].concat()
}

pub(crate) fn seal_account(
    key: &EncryptionKey,
    uid: Uid,
    account: &Account,
) -> Result<SealedAccount> {
    let mut description = account.encode_description()?;
    let description_seal =
        key.encrypt(&context(DESCRIPTION_LABEL, uid), description.as_mut_slice())?;

    let mut fields = SecretBytes::copy_from(account.encoded_fields())?;
    let fields_seal = key.encrypt(&context(FIELDS_LABEL, uid), fields.as_mut_slice())?;

    Ok(SealedAccount {
        uid,
        description: SealedDescription {
            ciphertext: description
                .as_slice()
                .try_into()
                .map_err(|_| Error::Corrupted("wrong description size"))?,
            seal: description_seal,
        },
        fields: SealedFields {
            ciphertext: fields.as_slice().to_vec(),
            seal: fields_seal,
        },
    })
}

pub(crate) fn open_account(key: &EncryptionKey, sealed: &SealedAccount) -> Result<Account> {
    let mut description = SecretBytes::zeroed(MAX_DESCRIPTION_SIZE)?;
    open_description(
        key,
        sealed.uid,
        &sealed.description,
        description.as_mut_slice(),
    )?;

    let mut fields = SecretBytes::copy_from(&sealed.fields.ciphertext)?;
    key.decrypt(
        &context(FIELDS_LABEL, sealed.uid),
        &sealed.fields.seal,
        fields.as_mut_slice(),
    )?;
    Ok(Account::decode(description.as_slice(), fields)?)
}

/// Decrypts a padded description into `out`, which must be guarded memory
/// of [`MAX_DESCRIPTION_SIZE`] bytes.
pub(crate) fn open_description(
    key: &EncryptionKey,
    uid: Uid,
    sealed: &SealedDescription,
    out: &mut [u8],
) -> Result<()> {
    if out.len() != sealed.ciphertext.len() {
        return Err(Error::Corrupted("wrong description size"));
    }
    out.copy_from_slice(&sealed.ciphertext);
    Ok(key.decrypt(&context(DESCRIPTION_LABEL, uid), &sealed.seal, out)?)
}

/// Derives a key for `password` under a new salt.
pub(crate) fn new_key(
    password: &str,
    kdf_params: KdfParams,
    key_epoch: KeyEpoch,
) -> Result<(EncryptionKey, VaultMeta)> {
    if password.is_empty() {
        return Err(Error::EmptyPassword);
    }
    let salt = Salt::random()?;
    let key = EncryptionKey::derive(password.as_bytes(), &salt, kdf_params)?;
    let mut verifier = [0; VERIFIER_SIZE];
    let verifier_seal: Seal = key.encrypt(VERIFIER_LABEL, &mut verifier)?;
    let meta = VaultMeta {
        salt,
        kdf_params,
        verifier,
        verifier_seal,
        key_epoch,
    };
    Ok((key, meta))
}

/// Derives the key of a vault, or fails with [`Error::WrongPassword`].
pub(crate) fn existing_key(password: &str, meta: &VaultMeta) -> Result<EncryptionKey> {
    let key = EncryptionKey::derive(password.as_bytes(), &meta.salt, meta.kdf_params)?;
    let mut verifier = meta.verifier;
    match key.decrypt(VERIFIER_LABEL, &meta.verifier_seal, &mut verifier) {
        Ok(()) if verifier == [0; VERIFIER_SIZE] => Ok(key),
        Ok(()) | Err(CryptoError::Authentication) => Err(Error::WrongPassword),
        Err(error) => Err(error.into()),
    }
}
