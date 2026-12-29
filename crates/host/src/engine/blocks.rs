//! Whether blocks play, as the audio thread tells the main thread's tick.

use std::sync::atomic::{AtomicU32, Ordering};

/// How many ticks pass with no block before blocks count as stopped: about
/// half a second's, which is longer than any block that a host plays live.
const STOPPED: u32 = 30;

/// How many ticks have run since a block last played.
///
/// It counts ticks because the audio thread never reads a clock.
#[derive(Debug)]
pub(super) struct Blocks(AtomicU32);

impl Default for Blocks {
    /// Returns a count that says stopped until the first block plays.
    fn default() -> Self {
        Blocks(AtomicU32::new(STOPPED))
    }
}

impl Blocks {
    /// Notes that a block played.
    ///
    /// Thread: audio.
    pub(super) fn played(&self) {
        self.0.store(0, Ordering::Relaxed);
    }

    /// Returns whether a block has played in the last half second.
    ///
    /// Thread: any.
    #[cfg(feature = "vst3")]
    pub(super) fn playing(&self) -> bool {
        self.0.load(Ordering::Relaxed) < STOPPED
    }

    /// Counts a tick, and returns whether a block has played in the last
    /// half second.
    ///
    /// Thread: main.
    pub(super) fn tick(&self) -> bool {
        // The count wraps after two years of ticks with no block, and blocks
        // then count as playing for half a second.
        self.0.fetch_add(1, Ordering::Relaxed) < STOPPED
    }
}

#[cfg(test)]
mod tests {
    use super::{Blocks, STOPPED};

    #[test]
    fn blocks_have_stopped_once_none_has_played_for_half_a_second() {
        let blocks = Blocks::default();
        assert!(!blocks.tick(), "none has played yet");
        for _ in 0..2 {
            blocks.played();
            for tick in 0..STOPPED {
                assert!(blocks.tick(), "tick {tick}");
            }
            assert!(!blocks.tick());
            assert!(!blocks.tick());
        }
    }
}
