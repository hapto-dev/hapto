//! CoreMIDI's timestamps, which count the host clock's ticks, and their
//! conversion to the crate's own clock.

use std::sync::OnceLock;
use std::time::Duration;

use objc2_core_midi::MIDITimeStamp;

use crate::Instant;

/// The length of the host clock's tick in nanoseconds, as the fraction
/// `numer / denom`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Timebase {
    numer: u32,
    denom: u32,
}

// Declared here, because libc marks its own declarations of these
// deprecated in favour of the `mach2` crate.
unsafe extern "C" {
    fn mach_absolute_time() -> u64;
    fn mach_timebase_info(info: *mut Timebase) -> i32;
}

/// Returns the host clock's tick length, read once.
fn timebase() -> Timebase {
    static TIMEBASE: OnceLock<Timebase> = OnceLock::new();
    *TIMEBASE.get_or_init(|| {
        let mut info = Timebase { numer: 0, denom: 0 };
        // SAFETY: `info` is a place for the result, which lives through the
        // call.
        let status = unsafe { mach_timebase_info(&raw mut info) };
        if status == 0 && info.numer > 0 && info.denom > 0 {
            info
        } else {
            Timebase { numer: 1, denom: 1 }
        }
    })
}

/// Returns the host clock now, in the units of CoreMIDI's timestamps.
pub(super) fn host_now() -> MIDITimeStamp {
    // SAFETY: the call takes nothing and only reads the clock.
    unsafe { mach_absolute_time() }
}

/// How far ahead of now a stamp may lie. What came after a message in its
/// ring waits for it, so one stamped further ahead plays at once.
const AHEAD: Duration = Duration::from_secs(1);

/// Returns when a packet stamped `stamp` came or is to play, on the crate's
/// clock. An app that sends ahead of time stamps a packet with a later time,
/// which is kept up to a second ahead. A stamp of 0, which means no stamp,
/// and one further ahead return now.
pub(super) fn instant(stamp: MIDITimeStamp) -> Instant {
    let now = host_now();
    if stamp > now {
        let ahead = Duration::from_nanos(nanos(stamp - now, timebase()));
        let ahead = if ahead <= AHEAD {
            ahead
        } else {
            Duration::ZERO
        };
        return Instant::now().after(ahead);
    }
    Instant::nanos_ago(match stamp {
        0 => 0,
        stamp => nanos(now - stamp, timebase()),
    })
}

/// Returns how many of the host clock's ticks `wait` lasts.
#[cfg(test)]
pub(super) fn ticks_in(wait: std::time::Duration) -> u64 {
    ticks(wait, timebase())
}

fn nanos(ticks: u64, base: Timebase) -> u64 {
    let nanos = u128::from(ticks) * u128::from(base.numer) / u128::from(base.denom);
    u64::try_from(nanos).unwrap_or(u64::MAX)
}

#[cfg(test)]
fn ticks(wait: std::time::Duration, base: Timebase) -> u64 {
    let ticks = wait.as_nanos() * u128::from(base.denom) / u128::from(base.numer);
    u64::try_from(ticks).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_and_nanoseconds_convert_at_the_hosts_rate() {
        // Apple silicon's clock ticks 24 million times a second.
        let apple_silicon = Timebase {
            numer: 125,
            denom: 3,
        };
        assert_eq!(nanos(24, apple_silicon), 1000);
        assert_eq!(ticks(Duration::from_micros(1), apple_silicon), 24);
        // An Intel Mac's ticks are nanoseconds.
        let intel = Timebase { numer: 1, denom: 1 };
        assert_eq!(nanos(1500, intel), 1500);
        assert_eq!(ticks(Duration::from_millis(2), intel), 2_000_000);
    }

    #[test]
    fn a_packet_with_no_stamp_came_now_and_a_later_one_keeps_its_time() {
        let before = Instant::now();
        assert!(instant(0) >= before);
        let wait = Duration::from_millis(500);
        let later = instant(host_now() + ticks_in(wait));
        assert!(later >= before.after(wait), "{later:?} {before:?}");
        // One further ahead than a second plays now.
        let far = instant(host_now() + ticks_in(Duration::from_secs(60)));
        assert!(far < before.after(Duration::from_secs(30)), "{far:?}");
        // The crate's clock starts at its first read, so the test waits
        // before it converts a stamp from 10 ms ago, which would otherwise
        // fall before the clock's start.
        std::thread::sleep(Duration::from_millis(30));
        let then = instant(host_now() - ticks_in(Duration::from_millis(10)));
        let now = Instant::now();
        assert!(
            now.since(then) >= Duration::from_millis(10),
            "{then:?} {now:?}"
        );
        assert!(then > before, "{then:?} {before:?}");
    }
}
