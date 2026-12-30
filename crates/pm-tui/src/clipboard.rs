//! Copying secrets for a short while.

use arboard::Error;
use zeroize::Zeroizing;

/// Where copied values go. A trait so that the tests leave the clipboard of
/// the user alone.
pub(crate) trait Clipboard {
    /// Copies a text, or says why it could not.
    fn copy(&mut self, text: &str) -> Result<(), String>;

    /// Clears the clipboard if it still holds `text`. Returns whether that
    /// is settled; otherwise it is worth trying again.
    fn clear(&mut self, text: &str) -> bool;
}

/// The clipboard of the system.
#[derive(Default)]
pub(crate) struct SystemClipboard {
    /// Opened when first needed, and kept: on Linux, what was copied is gone
    /// once this is dropped.
    clipboard: Option<arboard::Clipboard>,
}

impl SystemClipboard {
    fn open(&mut self) -> Result<&mut arboard::Clipboard, Error> {
        match &mut self.clipboard {
            Some(clipboard) => Ok(clipboard),
            closed => Ok(closed.insert(arboard::Clipboard::new()?)),
        }
    }
}

impl Clipboard for SystemClipboard {
    fn copy(&mut self, text: &str) -> Result<(), String> {
        self.open()
            .and_then(|clipboard| private(clipboard.set()).text(text))
            .map_err(|error| error.to_string())
    }

    fn clear(&mut self, text: &str) -> bool {
        let Some(clipboard) = &mut self.clipboard else {
            return true;
        };
        match clipboard.get_text().map(Zeroizing::new) {
            // Something else was copied since.
            Ok(current) if current.as_str() != text => true,
            Err(Error::ContentNotAvailable) => true,
            // When in doubt, losing what was copied is the lesser evil.
            _ => clipboard.clear().is_ok(),
        }
    }
}

/// Asks clipboard managers not to keep the text. They may not listen.
#[cfg(all(unix, not(target_os = "macos")))]
fn private(set: arboard::Set<'_>) -> arboard::Set<'_> {
    use arboard::SetExtLinux;
    set.exclude_from_history()
}

/// Asks clipboard managers not to keep the text. They may not listen.
#[cfg(target_os = "macos")]
fn private(set: arboard::Set<'_>) -> arboard::Set<'_> {
    use arboard::SetExtApple;
    set.exclude_from_history()
}

/// Keeps the text out of the history and the cloud clipboard of Windows.
#[cfg(windows)]
fn private(set: arboard::Set<'_>) -> arboard::Set<'_> {
    use arboard::SetExtWindows;
    set.exclude_from_monitoring()
        .exclude_from_cloud()
        .exclude_from_history()
}
