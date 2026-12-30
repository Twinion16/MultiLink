//! Time for the engine: wall clock at the start, monotonic afterwards.
//!
//! Handshakes compare wall clocks, but timers must not follow every correction
//! of the system time. After a large difference (time sync at boot, a paused
//! virtual machine) the caller has to start over with a new clock.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A quarter of the clock difference that handshakes tolerate.
const MAX_DRIFT_US: u64 = 30_000_000;

#[derive(Debug, Clone, Copy)]
pub struct Clock {
    wall_start_us: u64,
    started: Instant,
}

impl Clock {
    pub fn start() -> Self {
        Self {
            wall_start_us: wall_us(),
            started: Instant::now(),
        }
    }

    /// Microseconds since the Unix epoch, never going backwards.
    pub fn now_us(&self) -> u64 {
        self.wall_start_us
            .saturating_add(micros(self.started.elapsed()))
    }

    /// Whether the system time has moved too far away from this clock.
    pub fn is_wrong(&self) -> bool {
        too_far(self.now_us(), wall_us())
    }
}

fn too_far(clock_us: u64, wall_us: u64) -> bool {
    clock_us.abs_diff(wall_us) > MAX_DRIFT_US
}

fn wall_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, micros)
}

fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_large_jump_in_either_direction_counts() {
        let now = 1_000 * MAX_DRIFT_US;
        assert!(!too_far(now, now + MAX_DRIFT_US));
        assert!(!too_far(now, now - MAX_DRIFT_US));
        assert!(too_far(now, now + MAX_DRIFT_US + 1));
        assert!(too_far(now, now - MAX_DRIFT_US - 1));
    }

    #[test]
    fn a_new_clock_agrees_with_the_system() {
        let clock = Clock::start();
        assert!(!clock.is_wrong());
        assert!(clock.now_us() <= clock.now_us());
    }
}
