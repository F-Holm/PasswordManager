//! Measuring time across suspensions of the computer.

use std::time::{Duration, Instant, SystemTime};

/// A point in time according to two clocks, because neither is enough: the
/// steady one may stop while the computer sleeps, and the one on the wall
/// can be set back.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment {
    pub(crate) steady: Instant,
    pub(crate) wall: SystemTime,
}

impl Moment {
    pub(crate) fn now() -> Self {
        Self {
            steady: Instant::now(),
            wall: SystemTime::now(),
        }
    }

    /// The time since `earlier`, according to whichever clock saw more pass.
    /// Setting the clock forward may thus lock a vault early, which is safe.
    pub(crate) fn since(self, earlier: Self) -> Duration {
        let steady = self.steady.saturating_duration_since(earlier.steady);
        let wall = self.wall.duration_since(earlier.wall).unwrap_or_default();
        steady.max(wall)
    }
}
