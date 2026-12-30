//! Showing a secret without leaving copies of it behind.
//!
//! The terminal library keeps everything it draws in ordinary memory. A
//! revealed value goes around it: the library only draws the blank room, and
//! the value is then written over it straight from guarded memory.

use std::io::{self, Write};
use std::ops::Range;

use pm_core::SecretBytes;
use ratatui::layout::Rect;

use crate::text;

/// A value ready to be written to the terminal.
pub(crate) struct Revealed {
    area: Rect,
    /// The text along with the sequences that place it.
    output: SecretBytes,
    len: usize,
}

impl Revealed {
    /// Prepares the given lines of `value`, or returns `None` if there is no
    /// memory for them.
    pub(crate) fn new(area: Rect, value: &str, lines: &[Range<usize>]) -> Option<Self> {
        /// More than what it takes to place a line.
        const PLACE: usize = 32;
        /// The longest stand-in for a character, in bytes.
        const STAND_IN: usize = 3;
        let columns = usize::from(area.width);
        let shown = lines.iter().take(usize::from(area.height));
        let bytes: usize = shown.clone().map(ExactSizeIterator::len).sum();
        let rows = usize::from(area.height);
        let size = bytes * STAND_IN + (PLACE + columns) * rows + PLACE;
        let mut output = SecretBytes::zeroed(size).ok()?;

        let mut rest = output.as_mut_slice();
        let mut shown = shown;
        // Saves the place of the cursor and the style, and restores them.
        rest.write_all(b"\x1b7\x1b[m").ok()?;
        for row in area.rows() {
            write!(rest, "\x1b[{};{}H", row.y + 1, row.x + 1).ok()?;
            let line = shown.next().and_then(|line| value.get(line.clone()));
            let mut left = columns;
            for c in line.unwrap_or_default().chars() {
                left = match left.checked_sub(text::char_width(c)) {
                    Some(left) => left,
                    None => break,
                };
                let mut encoded = [0; 4];
                rest.write_all(text::visible(c).encode_utf8(&mut encoded).as_bytes())
                    .ok()?;
            }
            write!(rest, "{:left$}", "").ok()?;
        }
        rest.write_all(b"\x1b8").ok()?;
        let unused = rest.len();
        Some(Self {
            area,
            len: output.len() - unused,
            output,
        })
    }

    /// The part of the terminal it covers completely.
    pub(crate) fn area(&self) -> Rect {
        self.area
    }

    pub(crate) fn write(&self, output: &mut impl Write) -> io::Result<()> {
        output.write_all(self.bytes())?;
        output.flush()
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        self.output.as_slice().get(..self.len).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(width: u16, height: u16, value: &str) -> String {
        let area = Rect::new(2, 4, width, height);
        let lines = text::wrap(value, usize::from(width));
        let revealed = Revealed::new(area, value, &lines).unwrap();
        let mut output = Vec::new();
        revealed.write(&mut output).unwrap();
        String::from_utf8(output).unwrap()
    }

    #[test]
    fn covers_its_whole_area() {
        assert_eq!(
            written(4, 3, "ab\ncdef"),
            "\x1b7\x1b[m\x1b[5;3Hab  \x1b[6;3Hcdef\x1b[7;3H    \x1b8"
        );
    }

    #[test]
    fn a_value_cannot_control_the_terminal() {
        let output = written(20, 1, "\x1b[2J\u{9b}\u{202e}\u{0}");
        assert!(output.contains("␛[2J\u{fffd}\u{fffd}␀"), "{output:?}");
    }

    #[test]
    fn there_is_room_for_any_value() {
        for value in ["\u{1}".repeat(500), "日".repeat(500), "🔑".repeat(500)] {
            assert!(written(100, 10, &value).ends_with("\x1b8"));
        }
    }
}
