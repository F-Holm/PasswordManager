//! A text being typed, kept in guarded memory.

use std::ops::Range;

use pm_core::SecretBytes;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;

use zeroize::Zeroizing;

use crate::{page, text};

/// Smallest buffer. It doubles as the text grows.
const FIRST_SIZE: usize = 256;

/// An editable text. Nothing it held is left behind in ordinary memory.
pub(crate) struct Input {
    /// `None` until something is typed.
    buffer: Option<SecretBytes>,
    len: usize,
    /// In bytes, always between two characters.
    cursor: usize,
    /// Longest text, in bytes.
    limit: usize,
}

/// What a key did to an [`Input`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Edit {
    /// The key means nothing to it.
    Ignored,
    Moved,
    Changed,
    /// The text would be too long, or have several lines. It is unchanged:
    /// a password cut short would be worse than none.
    Rejected,
}

impl Input {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            buffer: None,
            len: 0,
            cursor: 0,
            limit,
        }
    }

    /// Starts with a text, or empty if it does not fit.
    pub(crate) fn with_text(limit: usize, text: &str) -> Self {
        let mut input = Self::new(limit);
        input.insert(text);
        input
    }

    pub(crate) fn text(&self) -> &str {
        self.buffer
            .as_ref()
            .and_then(|buffer| buffer.as_slice().get(..self.len))
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .unwrap_or_default()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Place of the cursor, in bytes.
    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }

    /// Wipes the text.
    pub(crate) fn clear(&mut self) {
        *self = Self::new(self.limit);
    }

    pub(crate) fn handle(&mut self, key: KeyEvent) -> Edit {
        // Ctrl alone or Alt alone make a command; both together are AltGr.
        let modifiers = key.modifiers & (KeyModifiers::CONTROL | KeyModifiers::ALT);
        let types = modifiers.is_empty() || modifiers.bits().count_ones() == 2;
        match key.code {
            KeyCode::Char(c) if types => self.insert(c.encode_utf8(&mut [0; 4])),
            KeyCode::Backspace => self.remove(self.previous()..self.cursor),
            KeyCode::Delete => self.remove(self.cursor..self.next()),
            KeyCode::Left => self.move_to(self.previous()),
            KeyCode::Right => self.move_to(self.next()),
            KeyCode::Home => self.move_to(0),
            KeyCode::End => self.move_to(self.len),
            _ => Edit::Ignored,
        }
    }

    /// Inserts a pasted text. The line break that often ends one is left out.
    pub(crate) fn paste(&mut self, pasted: &str) -> Edit {
        let pasted = pasted.trim_end_matches(['\r', '\n']);
        if pasted.contains(['\r', '\n']) {
            return Edit::Rejected;
        }
        self.insert(pasted)
    }

    /// Inserts a pasted text that may have several lines.
    pub(crate) fn paste_lines(&mut self, pasted: &str) -> Edit {
        // Terminals send line breaks the way the Enter key does.
        let lines = Zeroizing::new(pasted.replace("\r\n", "\n").replace('\r', "\n"));
        self.insert(&lines)
    }

    /// Starts a new line.
    pub(crate) fn break_line(&mut self) -> Edit {
        self.insert("\n")
    }

    fn insert(&mut self, inserted: &str) -> Edit {
        let len = self.len + inserted.len();
        // NUL is what pads the texts of an account.
        if len > self.limit || inserted.contains('\0') || self.grow(len).is_none() {
            return Edit::Rejected;
        }
        let end = self.len;
        let Some(bytes) = self.buffer.as_mut().map(SecretBytes::as_mut_slice) else {
            return Edit::Moved;
        };
        let after = self.cursor + inserted.len();
        bytes.copy_within(self.cursor..end, after);
        if let Some(gap) = bytes.get_mut(self.cursor..after) {
            gap.copy_from_slice(inserted.as_bytes());
        }
        (self.len, self.cursor) = (len, after);
        Edit::Changed
    }

    /// Makes room for `len` bytes, or returns `None` if there is no memory.
    fn grow(&mut self, len: usize) -> Option<()> {
        if self.buffer.as_ref().map_or(0, SecretBytes::len) >= len {
            return Some(());
        }
        let mut larger = SecretBytes::zeroed(len.max(FIRST_SIZE).next_power_of_two()).ok()?;
        larger
            .as_mut_slice()
            .get_mut(..self.len)?
            .copy_from_slice(self.text().as_bytes());
        self.buffer = Some(larger);
        Some(())
    }

    fn remove(&mut self, range: Range<usize>) -> Edit {
        let Some(buffer) = self.buffer.as_mut().filter(|_| !range.is_empty()) else {
            return Edit::Moved;
        };
        let bytes = buffer.as_mut_slice();
        bytes.copy_within(range.end..self.len, range.start);
        let len = self.len - range.len();
        if let Some(freed) = bytes.get_mut(len..self.len) {
            freed.fill(0);
        }
        (self.len, self.cursor) = (len, range.start);
        Edit::Changed
    }

    fn move_to(&mut self, cursor: usize) -> Edit {
        self.cursor = cursor;
        Edit::Moved
    }

    fn previous(&self) -> usize {
        let before = self.text().get(..self.cursor).unwrap_or_default();
        before.char_indices().next_back().map_or(0, |(at, _)| at)
    }

    fn next(&self) -> usize {
        let after = self.text().get(self.cursor..).unwrap_or_default();
        self.cursor + after.chars().next().map_or(0, char::len_utf8)
    }

    /// Draws the text in one row, scrolled so that the cursor is in view.
    /// A `masked` text is shown as dots.
    pub(crate) fn draw(&self, frame: &mut Frame<'_>, area: Rect, masked: bool, focused: bool) {
        let columns = usize::from(area.width);
        let columns_of = |c| if masked { 1 } else { text::char_width(c) };
        let before = self.text().get(..self.cursor).unwrap_or_default();
        let mut column: usize = before.chars().map(columns_of).sum();
        let mut start = 0;
        for c in before.chars() {
            // The cursor itself takes the last column.
            if column < columns {
                break;
            }
            column -= columns_of(c);
            start += c.len_utf8();
        }
        let mut left = columns;
        let shown: String = self
            .text()
            .get(start..)
            .unwrap_or_default()
            .chars()
            .take_while(|&c| {
                let fits = columns_of(c) <= left;
                left = left.saturating_sub(columns_of(c));
                fits
            })
            .map(|c| if masked { '•' } else { text::visible(c) })
            .collect();
        frame.render_widget(Line::from(shown), area);
        let style = Style::new().underlined();
        frame
            .buffer_mut()
            .set_style(area, if focused { style } else { style.dim() });
        if focused {
            frame.set_cursor_position((area.x + page::length(column), area.y));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(input: &mut Input, code: KeyCode) -> Edit {
        input.handle(KeyEvent::from(code))
    }

    #[test]
    fn edits_whole_characters() {
        let mut input = Input::with_text(100, "añb");
        press(&mut input, KeyCode::Left);
        assert_eq!(press(&mut input, KeyCode::Backspace), Edit::Changed);
        assert_eq!(input.text(), "ab");
        press(&mut input, KeyCode::Char('é'));
        press(&mut input, KeyCode::Home);
        press(&mut input, KeyCode::Delete);
        assert_eq!(input.text(), "éb");
        press(&mut input, KeyCode::End);
        press(&mut input, KeyCode::Char('!'));
        assert_eq!(input.text(), "éb!");
    }

    #[test]
    fn grows_up_to_the_limit_and_never_cuts() {
        let mut input = Input::new(1000);
        for _ in 0..999 {
            assert_eq!(press(&mut input, KeyCode::Char('x')), Edit::Changed);
        }
        assert_eq!(input.paste("yz"), Edit::Rejected);
        assert_eq!(input.text(), "x".repeat(999));
    }

    #[test]
    fn removed_text_is_wiped() {
        let mut input = Input::with_text(100, "secret");
        for _ in 0..6 {
            press(&mut input, KeyCode::Backspace);
        }
        let bytes = input.buffer.as_ref().unwrap().as_slice();
        assert!(bytes.iter().all(|&byte| byte == 0));
    }

    #[test]
    fn pastes_one_line() {
        let mut input = Input::new(100);
        assert_eq!(input.paste("secret\r\n"), Edit::Changed);
        assert_eq!(input.text(), "secret");
        assert_eq!(input.paste("a\nb"), Edit::Rejected);
    }

    #[test]
    fn pastes_several_lines_only_where_they_belong() {
        let mut input = Input::new(100);
        assert_eq!(input.paste_lines("a\r\nb\rc\n"), Edit::Changed);
        assert_eq!(input.text(), "a\nb\nc\n");
    }

    #[test]
    fn commands_are_not_typed_but_altgr_is() {
        let mut input = Input::new(100);
        let key = |modifiers| KeyEvent::new(KeyCode::Char('@'), modifiers);
        assert_eq!(input.handle(key(KeyModifiers::CONTROL)), Edit::Ignored);
        assert_eq!(input.handle(key(KeyModifiers::ALT)), Edit::Ignored);
        let altgr = KeyModifiers::CONTROL | KeyModifiers::ALT;
        assert_eq!(input.handle(key(altgr)), Edit::Changed);
        assert_eq!(input.text(), "@");
    }
}
