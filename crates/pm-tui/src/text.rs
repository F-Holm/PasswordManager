//! Fitting text that may come from anywhere into the terminal.

use std::ops::Range;

use unicode_width::UnicodeWidthChar;

/// What to show for a character. Those that would control the terminal or
/// change the direction of the text get a visible stand-in, so an imported
/// account cannot disguise itself or tamper with the screen.
pub(crate) fn visible(c: char) -> char {
    match c {
        '\t' | '\n' => ' ',
        '\u{0}'..='\u{1f}' => char::from_u32(0x2400 + u32::from(c)).unwrap_or('\u{fffd}'),
        '\u{7f}' => '\u{2421}',
        '\u{80}'..='\u{9f}'
        | '\u{ad}'
        | '\u{61c}'
        | '\u{200b}'..='\u{200f}'
        | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' => '\u{fffd}',
        _ => c,
    }
}

/// Columns that a character takes once it is [`visible`].
pub(crate) fn char_width(c: char) -> usize {
    visible(c).width().unwrap_or(0)
}

/// Columns that a text takes.
pub(crate) fn width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

/// The text ready to be shown in at most `columns`, ending in `…` if it had
/// to be cut.
pub(crate) fn fit(text: &str, columns: usize) -> String {
    if width(text) <= columns {
        return text.chars().map(visible).collect();
    }
    let mut left = columns.saturating_sub(1);
    let mut fitted: String = text
        .chars()
        .take_while(|&c| {
            let fits = char_width(c) <= left;
            left = left.saturating_sub(char_width(c));
            fits
        })
        .map(visible)
        .collect();
    if columns > 0 {
        fitted.push('…');
    }
    fitted
}

/// Splits a text into lines of at most `columns`, preferably between words.
/// The ranges are in bytes and leave out the line breaks.
pub(crate) fn wrap(text: &str, columns: usize) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut used = 0;
    // Where the line could end, and where the next one would then start.
    let mut space = None;
    for (at, c) in text.char_indices() {
        let next = at + c.len_utf8();
        if c == '\n' {
            lines.push(start..at);
            (start, used, space) = (next, 0, None);
            continue;
        }
        if used + char_width(c) > columns && at > start {
            let (end, resume) = match space {
                _ if c == ' ' => (at, next),
                Some(space) => (space, space + 1),
                None => (at, at),
            };
            lines.push(start..end);
            (start, space) = (resume, None);
            used = text.get(start..at).map_or(0, width);
            if resume == next {
                continue;
            }
        }
        if c == ' ' {
            space = Some(at);
        }
        used += char_width(c);
    }
    lines.push(start..text.len());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrapped(text: &str, columns: usize) -> Vec<&str> {
        wrap(text, columns)
            .into_iter()
            .map(|line| &text[line])
            .collect()
    }

    #[test]
    fn nothing_that_controls_the_terminal_is_shown() {
        assert_eq!(
            fit("a\x1b[2Jb\u{202e}c\u{9b}", 20),
            "a␛[2Jb\u{fffd}c\u{fffd}"
        );
    }

    #[test]
    fn long_texts_are_cut_by_columns() {
        assert_eq!(fit("password", 8), "password");
        assert_eq!(fit("passwords", 8), "passwor…");
        assert_eq!(fit("日本語", 4), "日…");
        assert_eq!(fit("long", 0), "");
    }

    #[test]
    fn lines_break_between_words_when_possible() {
        assert_eq!(wrapped("one two three", 8), ["one two", "three"]);
        assert_eq!(wrapped("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(wrapped("one\n\ntwo", 8), ["one", "", "two"]);
        assert_eq!(wrapped("abc def", 3), ["abc", "def"]);
        assert_eq!(wrapped("", 3), [""]);
    }

    #[test]
    fn wrapping_loses_nothing_but_spaces_and_breaks() {
        let text = "a  bb ccc\n dddd eeeee ñandú 日本語 f";
        for columns in 1..20 {
            let lines = wrapped(text, columns);
            assert_eq!(
                lines.concat().replace(' ', ""),
                text.replace([' ', '\n'], "")
            );
            // A wide letter does not fit in one column.
            assert!(columns < 2 || lines.iter().all(|line| width(line) <= columns));
        }
    }
}
