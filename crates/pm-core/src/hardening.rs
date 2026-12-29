//! Protecting the memory of the whole process.
#![allow(unsafe_code)]

use std::io;

use crate::{Error, Result};

/// Makes it harder for other programs to read this one's secrets. Call it
/// once at startup, before unlocking a vault.
///
/// - Linux: no core dumps, and no other process of the user can attach to
///   this one or read its memory.
/// - Other Unix systems: no core dumps.
/// - Windows: room to keep the memory holding secrets out of the page file.
///
/// # Errors
///
/// [`Error::Io`] if the system refuses. The core still works, so a frontend
/// may warn and go on.
pub fn harden_process() -> Result<()> {
    harden().map_err(Error::Io)
}

#[cfg(unix)]
fn harden() -> io::Result<()> {
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `none` is a valid `rlimit` that outlives the call.
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &raw const none) } != 0 {
        return Err(io::Error::last_os_error());
    }
    #[cfg(target_os = "linux")]
    {
        let unused: libc::c_ulong = 0;
        // SAFETY: this option takes one integer and touches no memory.
        if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, unused, unused, unused, unused) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(windows)]
fn harden() -> io::Result<()> {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessWorkingSetSize, SetProcessWorkingSetSize,
    };

    /// Room for the key, an index and a few accounts.
    const LOCKED_MEMORY: usize = 16 << 20;

    let (mut minimum, mut maximum) = (0, 0);
    // SAFETY: always succeeds and returns a handle that needs no closing.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: both pointers are valid for writes during the call.
    if unsafe { GetProcessWorkingSetSize(process, &raw mut minimum, &raw mut maximum) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: takes only plain values.
    let resized = unsafe {
        SetProcessWorkingSetSize(
            process,
            minimum.saturating_add(LOCKED_MEMORY),
            maximum.saturating_add(LOCKED_MEMORY),
        )
    };
    if resized == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
