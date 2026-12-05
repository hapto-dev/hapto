//! The service's timestamps, which count the ticks of its clock, and their
//! conversion to the crate's own clock.
//!
//! The service's clock is the performance counter, which the crate's clock
//! reads too but from a start of its own, so a timestamp converts by how long
//! before now it was.

use std::sync::OnceLock;

use super::detect::Detected;
use crate::Instant;

/// Returns when a message stamped `stamp` came, on the crate's clock. A stamp
/// of 0, which means none, and a stamp later than now both return now.
///
/// Thread: any. Allocates nothing.
pub(super) fn instant(detected: Detected, stamp: u64) -> Instant {
    Instant::nanos_ago(match stamp {
        0 => 0,
        stamp => nanos(
            detected.clock_now().saturating_sub(stamp),
            frequency(detected),
        ),
    })
}

/// Returns how many ticks the service's clock counts in a second, read once.
fn frequency(detected: Detected) -> u64 {
    static FREQUENCY: OnceLock<u64> = OnceLock::new();
    *FREQUENCY.get_or_init(|| detected.clock_frequency().max(1))
}

/// Returns how many of the service's ticks `wait` lasts.
#[cfg(test)]
pub(super) fn ticks_in(detected: Detected, wait: std::time::Duration) -> u64 {
    let ticks = wait.as_nanos() * u128::from(frequency(detected)) / 1_000_000_000;
    u64::try_from(ticks).unwrap_or(u64::MAX)
}

/// Returns how many nanoseconds `ticks` last at `frequency` ticks a second.
fn nanos(ticks: u64, frequency: u64) -> u64 {
    let nanos = u128::from(ticks) * 1_000_000_000 / u128::from(frequency);
    u64::try_from(nanos).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_become_nanoseconds_at_the_clocks_frequency() {
        // The performance counter's usual frequency on Windows 10 and 11.
        assert_eq!(nanos(10_000_000, 10_000_000), 1_000_000_000);
        assert_eq!(nanos(1, 10_000_000), 100);
        assert_eq!(nanos(3, 3), 1_000_000_000);
    }
}
