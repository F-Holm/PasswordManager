//! Terminal interface of the password manager.

mod accounts;
mod app;
mod args;
mod clipboard;
mod clock;
mod detail;
mod dialog;
mod editor;
mod form;
mod generator;
mod input;
mod last_vault;
mod menu;
mod mover;
mod page;
mod paths;
mod revealed;
mod terminal;
#[cfg(test)]
mod testing;
mod text;
mod wipe;

use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use app::App;
use args::Command;
use clipboard::SystemClipboard;
use clock::Moment;
use last_vault::LastVault;
use ratatui::crossterm::event;
use terminal::Screen;

#[global_allocator]
static ALLOCATOR: wipe::WipingAllocator = wipe::WipingAllocator;

/// How often to look for something to do when no key is pressed.
const TICK: Duration = Duration::from_millis(200);
/// The same while an operation is about to end.
const BUSY_TICK: Duration = Duration::from_millis(50);

fn main() -> ExitCode {
    let result = match args::parse(std::env::args_os().skip(1)) {
        Ok(Command::Help) => io::stdout().write_all(args::HELP.as_bytes()),
        Ok(Command::Version) => writeln!(io::stdout(), "pm {}", env!("CARGO_PKG_VERSION")),
        Ok(Command::Open(vault)) => run(vault),
        Err(error) => {
            let _ = writeln!(io::stderr(), "pm: {error}\nTry 'pm --help'.");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "pm: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(vault: Option<String>) -> io::Result<()> {
    let hardened = pm_core::harden_process();
    let terminated = termination_flag()?;
    let mut app = App::new(
        vault,
        LastVault::of_user(),
        Box::new(SystemClipboard::default()),
        Moment::now(),
    );
    if let Err(error) = hardened {
        app.show_error(format!("This program could not be hardened: {error}"));
    }
    let mut screen = Screen::open()?;
    while !app.should_quit() && !terminated.load(Ordering::Relaxed) {
        if app.take_wipe_request() {
            screen.wipe()?;
        }
        screen.draw(|frame| app.render(frame))?;
        if event::poll(if app.is_busy() { BUSY_TICK } else { TICK })? {
            app.handle(event::read()?, Moment::now());
        }
        app.tick(Moment::now());
    }
    Ok(())
}

/// Becomes true when the system asks the program to end, so that it can
/// leave the terminal as it was.
fn termination_flag() -> io::Result<Arc<AtomicBool>> {
    let flag = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    for signal in [
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGHUP,
        signal_hook::consts::SIGINT,
    ] {
        signal_hook::flag::register(signal, Arc::clone(&flag))?;
    }
    Ok(flag)
}
