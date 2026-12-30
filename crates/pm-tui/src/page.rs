//! The frame every screen shares: title, message and keys. It adapts to the
//! size of the terminal.

use ratatui::Frame;
use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Padding, Paragraph};

use crate::text;

pub(crate) const MIN_WIDTH: u16 = 30;
pub(crate) const MIN_HEIGHT: u16 = 8;
/// Longer lines are hard to read.
const MAX_WIDTH: u16 = 100;

/// A key and what it does on the current screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hint {
    pub(crate) key: &'static str,
    pub(crate) action: &'static str,
}

/// Shorthand for a [`Hint`].
pub(crate) const fn hint(key: &'static str, action: &'static str) -> Hint {
    Hint { key, action }
}

/// Stands for the keys that do not fit.
const MORE: Hint = hint("Ctrl+K", "All keys");

/// Something to tell the user, until the next key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Message {
    Info(String),
    Error(String),
}

/// Draws the frame and returns the room left for the screen, or `None` if
/// the terminal is too small to use.
pub(crate) fn draw(
    frame: &mut Frame<'_>,
    title: &str,
    message: Option<&Message>,
    hints: &[Hint],
) -> Option<Rect> {
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        draw_too_small(frame, area);
        return None;
    }
    let [area] = Layout::horizontal([Constraint::Max(MAX_WIDTH)])
        .flex(Flex::Center)
        .areas(area);

    let roomy = area.width >= 50 && area.height >= 14;
    let area = if roomy {
        let title = text::fit(title, usize::from(area.width) - 6);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().dim())
            .title(Line::from(format!(" {title} ")).bold().not_dim())
            .padding(Padding::horizontal(1));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        inner
    } else {
        area
    };
    let columns = usize::from(area.width);

    let keys = key_lines(hints, columns, if roomy { 3 } else { 2 });
    let message_lines = message.map_or_else(Vec::new, |message| message_lines(message, columns));
    let [title_area, body, message_area, key_area] = Layout::vertical([
        Constraint::Length(u16::from(!roomy)),
        Constraint::Fill(1),
        Constraint::Length(length(message_lines.len()).min(if roomy { 3 } else { 2 })),
        Constraint::Length(length(keys.len())),
    ])
    .areas(area);
    if !roomy {
        let title = Line::from(text::fit(title, columns)).bold().reversed();
        frame.render_widget(title, title_area);
    }
    frame.render_widget(Paragraph::new(message_lines), message_area);
    frame.render_widget(Paragraph::new(keys), key_area);
    Some(body)
}

fn draw_too_small(frame: &mut Frame<'_>, area: Rect) {
    let warning = format!("Enlarge the terminal to {MIN_WIDTH}x{MIN_HEIGHT}");
    draw_text(frame, area, &warning);
}

/// Shows a text wrapped to the area.
pub(crate) fn draw_text(frame: &mut Frame<'_>, area: Rect, content: &str) {
    let lines: Vec<Line<'_>> = text::wrap(content, usize::from(area.width))
        .into_iter()
        .filter_map(|line| content.get(line))
        .map(|line| Line::from(text::fit(line, usize::from(area.width))))
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}

fn message_lines(message: &Message, columns: usize) -> Vec<Line<'static>> {
    let (content, color) = match message {
        Message::Info(content) => (content, Color::Green),
        Message::Error(content) => (content, Color::Red),
    };
    text::wrap(content, columns)
        .into_iter()
        .filter_map(|line| content.get(line))
        .map(|line| Line::from(text::fit(line, columns)).fg(color))
        .collect()
}

/// As many hints as fit in `rows`, and how to see the rest.
fn key_lines(hints: &[Hint], columns: usize, rows: usize) -> Vec<Line<'static>> {
    let all = flow(hints.iter().copied(), columns);
    if all.len() <= rows {
        return all;
    }
    (0..hints.len())
        .rev()
        .map(|count| flow(hints.iter().take(count).copied().chain([MORE]), columns))
        .find(|lines| lines.len() <= rows)
        .unwrap_or_default()
}

/// Places the hints one after the other, without breaking any.
fn flow(hints: impl Iterator<Item = Hint>, columns: usize) -> Vec<Line<'static>> {
    const GAP: &str = "  ";
    let mut lines: Vec<Line<'static>> = Vec::new();
    for hint in hints {
        let spans = [
            Span::from(hint.key).bold().cyan(),
            Span::from(" "),
            Span::from(hint.action),
        ];
        let size: usize = spans.iter().map(Span::width).sum();
        match lines.last_mut() {
            Some(line) if line.width() + GAP.len() + size <= columns => {
                line.push_span(GAP);
                line.extend(spans);
            }
            _ => lines.push(Line::from_iter(spans)),
        }
    }
    lines
}

/// The first row of a list to show so that `selected` is in view.
pub(crate) fn first_visible(selected: usize, rows: u16) -> usize {
    (selected + 1).saturating_sub(usize::from(rows))
}

/// A number of rows, as the terminal counts them.
pub(crate) fn length(rows: usize) -> u16 {
    u16::try_from(rows).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    const HINTS: &[Hint] = &[
        hint("Enter", "Open"),
        hint("Ctrl+N", "New account"),
        hint("Ctrl+O", "Options"),
        hint("Ctrl+L", "Lock"),
        hint("Ctrl+Q", "Quit"),
    ];

    /// The screen as text, and the room left for the body.
    fn drawn(width: u16, height: u16) -> (String, Option<Rect>) {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut body = None;
        let message = Message::Error("it failed".into());
        terminal
            .draw(|frame| body = draw(frame, "The title", Some(&message), HINTS))
            .unwrap();
        (terminal.backend().to_string(), body)
    }

    #[test]
    fn every_part_is_there_at_any_usable_size() {
        for (width, height) in [(30, 8), (40, 12), (80, 24), (200, 60)] {
            let (screen, body) = drawn(width, height);
            let body = body.unwrap();
            assert!(screen.contains("The title"), "{screen}");
            assert!(screen.contains("it failed"), "{screen}");
            assert!(screen.contains("Enter Open"), "{screen}");
            assert!(body.height >= 3 && body.width >= 30 && body.width <= MAX_WIDTH);
        }
    }

    #[test]
    fn keys_that_do_not_fit_are_one_key_away() {
        assert!(drawn(30, 8).0.contains("Ctrl+K All keys"));
        let (screen, _) = drawn(80, 24);
        assert!(screen.contains("Ctrl+Q Quit") && !screen.contains("Ctrl+K"));
    }

    #[test]
    fn tiny_terminals_are_asked_to_grow() {
        for (width, height) in [(29, 8), (30, 7), (1, 1)] {
            assert!(drawn(width, height).1.is_none());
        }
        assert!(drawn(29, 8).0.contains("Enlarge the terminal"));
    }
}
