//! A SysEx joined from what an output sends, for its thread to send whole.

use hapto_ump::{Event, SysExJoin};

use crate::ring::Consumer;

/// The longest SysEx that an output sends whole. A longer one is dropped
/// and counted.
pub(crate) const SYSEX_BYTES: usize = 64 * 1024;

/// A SysEx being joined from the MIDI 1.0 packets that an output sends.
///
/// Every packet is joined, not only a SysEx's, so a message on a SysEx's
/// group ends that SysEx, as [`SysExJoin`] describes.
pub(crate) struct OutgoingSysex {
    /// The framed SysEx to send, once [`join`](Self::join) returns `true`.
    /// Its capacity is allocated once and never grows, so the system's API
    /// can read it in place while it sends.
    pub(crate) bytes: Vec<u8>,
    join: SysExJoin,
}

impl OutgoingSysex {
    /// Returns a join with room for a SysEx of [`SYSEX_BYTES`], allocated
    /// here, on the output's thread.
    pub(crate) fn new() -> OutgoingSysex {
        OutgoingSysex {
            bytes: Vec::with_capacity(SYSEX_BYTES),
            join: SysExJoin::with_room(SYSEX_BYTES.saturating_sub(2)),
        }
    }

    /// Joins `event`, a packet that the output sends, and returns whether a
    /// whole SysEx is now in [`bytes`](Self::bytes) to send.
    ///
    /// Each message that it drops is counted on `ring`.
    pub(crate) fn join(&mut self, event: &Event, ring: &Consumer) -> bool {
        let joined = self.join.push(event);
        let mut dropped = joined.dropped;
        let mut whole = false;
        if let Some(message) = joined.whole {
            let framed = message.framed();
            // The WinMM output leaks the bytes to a driver that hung while
            // sending them, which leaves no capacity, so nothing fits from
            // then on.
            if framed.len() > self.bytes.capacity() {
                dropped = dropped.saturating_add(1);
            } else {
                self.bytes.clear();
                self.bytes.extend_from_slice(framed);
                whole = true;
            }
        }
        for _ in 0..dropped {
            ring.count_dropped();
        }
        whole
    }

    /// Drops a SysEx under way, as after a loss in the ring, which may have
    /// taken one of its packets. Its later packets then end nothing whole.
    pub(crate) fn cut(&mut self) {
        self.join.reset();
    }
}

#[cfg(test)]
mod tests {
    use hapto_ump::SysEx7;
    use hapto_ump::SysExForm::{self, Complete, Continue, End, Start};

    use super::*;
    use crate::ring::ring;

    /// Joins a SysEx packet on `group`.
    fn join_on(
        sysex: &mut OutgoingSysex,
        ring: &Consumer,
        group: u8,
        form: SysExForm,
        bytes: &[u8],
    ) -> bool {
        sysex.join(&SysEx7::new(group, form, bytes).event(0), ring)
    }

    fn join(sysex: &mut OutgoingSysex, ring: &Consumer, form: SysExForm, bytes: &[u8]) -> bool {
        join_on(sysex, ring, 0, form, bytes)
    }

    #[test]
    fn a_sysex_is_joined_whole_from_its_packets() {
        let (_producer, ring) = ring(1);
        let mut sysex = OutgoingSysex::new();
        assert!(join(&mut sysex, &ring, Complete, &[0x7E, 0x7F]));
        assert_eq!(sysex.bytes, [0xF0, 0x7E, 0x7F, 0xF7]);
        assert!(!join(&mut sysex, &ring, Start, &[1, 2, 3, 4, 5, 6]));
        assert!(!join(&mut sysex, &ring, Continue, &[7, 8, 9, 10, 11, 12]));
        assert!(join(&mut sysex, &ring, End, &[13]));
        let expected: Vec<u8> = [0xF0].into_iter().chain(1..=13).chain([0xF7]).collect();
        assert_eq!(sysex.bytes, expected);
        assert_eq!(ring.dropped(), 0);
    }

    #[test]
    fn a_sysex_begun_before_the_output_opened_or_past_its_room_is_dropped() {
        let (_producer, ring) = ring(1);
        let mut sysex = OutgoingSysex::new();
        // Its start was sent before the output opened.
        assert!(!join(&mut sysex, &ring, Continue, &[1, 2, 3]));
        assert!(!join(&mut sysex, &ring, End, &[4]));
        assert_eq!(ring.dropped(), 1);
        // A SysEx longer than the join's room.
        assert!(!join(&mut sysex, &ring, Start, &[1; 6]));
        for _ in 0..SYSEX_BYTES / 6 {
            join(&mut sysex, &ring, Continue, &[2; 6]);
        }
        assert!(!join(&mut sysex, &ring, End, &[3]));
        assert_eq!(ring.dropped(), 2);
        // The next is whole again.
        assert!(join(&mut sysex, &ring, Complete, &[9]));
        assert_eq!(sysex.bytes, [0xF0, 9, 0xF7]);
    }

    #[test]
    fn another_groups_sysex_is_dropped_and_the_one_under_way_goes_on() {
        let (_producer, ring) = ring(1);
        let mut sysex = OutgoingSysex::new();
        assert!(!join_on(&mut sysex, &ring, 0, Start, &[1; 6]));
        assert!(!join_on(&mut sysex, &ring, 1, Complete, &[7]));
        assert_eq!(ring.dropped(), 1);
        assert!(join_on(&mut sysex, &ring, 0, End, &[2]));
        let expected: Vec<u8> = [0xF0].into_iter().chain([1; 6]).chain([2, 0xF7]).collect();
        assert_eq!(sysex.bytes, expected);
    }

    #[test]
    fn a_cut_drops_the_sysex_under_way_and_its_rest_ends_nothing() {
        let (_producer, ring) = ring(1);
        let mut sysex = OutgoingSysex::new();
        assert!(!join(&mut sysex, &ring, Start, &[1; 6]));
        sysex.cut();
        assert!(!join(&mut sysex, &ring, Continue, &[2; 6]));
        assert!(!join(&mut sysex, &ring, End, &[3]));
        assert!(join(&mut sysex, &ring, Complete, &[9]));
        assert_eq!(sysex.bytes, [0xF0, 9, 0xF7]);
    }
}
