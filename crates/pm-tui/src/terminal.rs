//! Taking over the terminal and giving it back.

use std::io::{self, IsTerminal, Stdout, Write, stdout};
use std::panic;
use std::thread;

use ratatui::crossterm::event::{DisableBracketedPaste, EnableBracketedPaste};
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::crossterm::{cursor, execute};
use ratatui::prelude::CrosstermBackend;
use ratatui::{Frame, Terminal};

/// The terminal while the program uses it. Dropping it restores it.
pub(crate) struct Screen {
    terminal: Terminal<CrosstermBackend<Stdout>>,
}

impl Screen {
    pub(crate) fn open() -> io::Result<Self> {
        if !io::stdin().is_terminal() || !stdout().is_terminal() {
            return Err(io::Error::other("this program needs a terminal"));
        }
        restore_on_panic();
        let terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
        enable_raw_mode()?;
        // From here on, dropping it undoes whatever was done.
        let screen = Self { terminal };
        execute!(stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
        Ok(screen)
    }

    pub(crate) fn draw(&mut self, render: impl FnOnce(&mut Frame<'_>)) -> io::Result<()> {
        self.terminal.draw(render)?;
        Ok(())
    }

    /// Clears the screen, so that the next frame is drawn whole.
    ///
    /// `Terminal::clear` would ask the terminal where the cursor is first,
    /// and fail if it does not answer.
    fn clear(&mut self) -> io::Result<()> {
        let size = self.terminal.size()?;
        self.terminal.resize(size.into())
    }

    /// Clears the screen and gets rid of the copies of what it showed.
    pub(crate) fn wipe(&mut self) -> io::Result<()> {
        // The buffers of the old one are wiped as they are freed.
        self.terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
        self.clear()?;
        wipe_output_buffer()
    }
}

/// Overwrites the last text sent to the terminal, which stays in the buffer
/// of the standard output after flushing it.
fn wipe_output_buffer() -> io::Result<()> {
    /// Does nothing to the terminal.
    const HARMLESS: &[u8] = b"\x1b[m";
    /// Fills the 1024 bytes of the buffer without overflowing it, which
    /// would write around it.
    const TIMES: usize = 1024 / HARMLESS.len();
    let mut output = stdout().lock();
    output.flush()?;
    output.write_all(&HARMLESS.repeat(TIMES))?;
    output.flush()
}

impl Drop for Screen {
    fn drop(&mut self) {
        restore();
    }
}

fn restore() {
    // There is nobody left to tell if this fails.
    let _ = execute!(
        stdout(),
        DisableBracketedPaste,
        LeaveAlternateScreen,
        cursor::Show
    );
    let _ = disable_raw_mode();
}

/// Reports where the program failed, but not the message of the panic: it
/// may quote the text that was being handled.
fn restore_on_panic() {
    let main = thread::current().id();
    panic::set_hook(Box::new(move |info| {
        // The interface survives the other threads and reports it itself.
        if thread::current().id() != main {
            return;
        }
        restore();
        let place = info.location().map_or_default(ToString::to_string);
        let _ = writeln!(io::stderr(), "pm: internal error at {place}");
    }));
}
