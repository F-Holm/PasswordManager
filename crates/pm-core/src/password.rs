use pm_crypto::{SecretBytes, SecretString, fill_random};
use zeroize::Zeroizing;

use crate::{Error, Result};

/// Longest password that can be generated.
pub const MAX_PASSWORD_LENGTH: usize = 255;

/// Every symbol a password can contain: the ASCII punctuation.
pub const ALL_SYMBOLS: &str = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

const DIGITS: &str = "0123456789";
const UPPERCASE: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const LOWERCASE: &str = "abcdefghijklmnopqrstuvwxyz";
const AMBIGUOUS: &str = "0Oo1lI|`'\"";

/// What a generated password consists of.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent checkboxes")]
pub struct PasswordOptions {
    /// Number of characters, up to [`MAX_PASSWORD_LENGTH`].
    pub length: usize,
    /// Include digits.
    pub digits: bool,
    /// Include uppercase ASCII letters.
    pub uppercase: bool,
    /// Include lowercase ASCII letters.
    pub lowercase: bool,
    /// The symbols to include, out of [`ALL_SYMBOLS`]; empty for none.
    /// Repeating one does not make it more likely.
    pub symbols: String,
    /// Leave out characters that are easily confused, such as `0` and `O`,
    /// even those listed in `symbols`.
    pub exclude_ambiguous: bool,
}

impl Default for PasswordOptions {
    /// 20 characters of every class.
    fn default() -> Self {
        Self {
            length: 20,
            digits: true,
            uppercase: true,
            lowercase: true,
            symbols: ALL_SYMBOLS.to_owned(),
            exclude_ambiguous: false,
        }
    }
}

impl PasswordOptions {
    /// The characters of each enabled class, without repetitions.
    fn classes(&self) -> Result<Vec<Vec<u8>>> {
        if !self.symbols.chars().all(|c| ALL_SYMBOLS.contains(c)) {
            return Err(Error::InvalidPasswordOptions);
        }
        let classes: Vec<Vec<u8>> = [
            (self.digits, DIGITS),
            (self.uppercase, UPPERCASE),
            (self.lowercase, LOWERCASE),
            (!self.symbols.is_empty(), self.symbols.as_str()),
        ]
        .into_iter()
        .filter(|(enabled, _)| *enabled)
        .map(|(_, characters)| self.usable(characters))
        .collect();
        // Only symbols can run out, when all the listed ones are ambiguous.
        if classes.is_empty() || classes.iter().any(Vec::is_empty) {
            return Err(Error::InvalidPasswordOptions);
        }
        Ok(classes)
    }

    fn usable(&self, characters: &str) -> Vec<u8> {
        let mut usable: Vec<u8> = characters
            .bytes()
            .filter(|byte| !self.exclude_ambiguous || !AMBIGUOUS.as_bytes().contains(byte))
            .collect();
        usable.sort_unstable();
        usable.dedup();
        usable
    }
}

/// Generates a random password with at least one character of every enabled
/// class.
///
/// ```
/// use pm_core::{PasswordOptions, generate_password};
///
/// # fn main() -> Result<(), pm_core::Error> {
/// // For a site that only accepts a few symbols.
/// let password = generate_password(&PasswordOptions {
///     length: 16,
///     symbols: "!@#$".to_owned(),
///     ..PasswordOptions::default()
/// })?;
/// assert_eq!(password.expose().len(), 16);
///
/// let pin = generate_password(&PasswordOptions {
///     length: 6,
///     uppercase: false,
///     lowercase: false,
///     symbols: String::new(),
///     ..PasswordOptions::default()
/// })?;
/// assert!(pin.expose().bytes().all(|byte| byte.is_ascii_digit()));
/// # Ok(())
/// # }
/// ```
///
/// # Errors
///
/// [`Error::InvalidPasswordOptions`] if
///
/// - no class is enabled,
/// - `symbols` has a character that is not in [`ALL_SYMBOLS`], or only
///   ambiguous ones while those are excluded, or
/// - the length is above the maximum or too short for one character of each
///   class.
pub fn generate_password(options: &PasswordOptions) -> Result<SecretString> {
    let classes = options.classes()?;
    if !(classes.len()..=MAX_PASSWORD_LENGTH).contains(&options.length) {
        return Err(Error::InvalidPasswordOptions);
    }
    let every_class = classes.concat();

    let mut password = SecretBytes::zeroed(options.length)?;
    let characters = password.as_mut_slice();
    // One character of each class, then any, then a shuffle so that the
    // guaranteed ones are not always in front.
    let alphabets = classes.iter().chain(std::iter::repeat(&every_class));
    for (character, alphabet) in characters.iter_mut().zip(alphabets) {
        *character = pick(alphabet)?;
    }
    for last in (1..characters.len()).rev() {
        characters.swap(last, random_below(last.saturating_add(1))?);
    }
    SecretString::from_utf8(password).ok_or(Error::InvalidPasswordOptions)
}

fn pick(alphabet: &[u8]) -> Result<u8> {
    alphabet
        .get(random_below(alphabet.len())?)
        .copied()
        .ok_or(Error::InvalidPasswordOptions)
}

/// A uniformly distributed number below `bound`, which must be 1 to 256.
fn random_below(bound: usize) -> Result<usize> {
    // The remainder alone would favour small numbers, so bytes past the last
    // whole multiple of `bound` are drawn again.
    let remainder = 256_usize
        .checked_rem(bound)
        .ok_or(Error::InvalidPasswordOptions)?;
    let limit = 256_usize.saturating_sub(remainder);
    // Each byte gives away a character, so it is wiped too.
    let mut byte = Zeroizing::new([0]);
    loop {
        fill_random(byte.as_mut_slice())?;
        let value = usize::from(u8::from_le_bytes(*byte));
        if value < limit {
            return value
                .checked_rem(bound)
                .ok_or(Error::InvalidPasswordOptions);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_below_a_bound_are_uniform() {
        const DRAWS: usize = 60_000;
        for bound in [1, 3, 10, 94] {
            let mut counts = vec![0_usize; bound];
            for _ in 0..DRAWS {
                counts[random_below(bound).unwrap()] += 1;
            }
            let expected = DRAWS / bound;
            // More than 7 standard deviations: a false alarm is out of the
            // question, a missing rejection step (up to 50% off) is not.
            let tolerance = 7 * expected.isqrt() + 1;
            for count in counts {
                assert!(count.abs_diff(expected) <= tolerance, "{bound}: {count}");
            }
        }
    }
}
