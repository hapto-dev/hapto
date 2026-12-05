//! A packet's group, which the device layer reads and changes. A MIDI 1.0
//! device's packets move to group 1, as a host merges MIDI 1.0 devices, and
//! a packet that goes out to a MIDI 1.0 cable moves to the cable's group.

use hapto_ump::MessageType;

/// The bits of a packet's first word that hold its group.
const GROUP: u32 = 0x0F00_0000;

/// Returns the group, counted from 0, of the packet whose first word is
/// `first`, or `None` for a utility or stream message, which has no group.
pub(crate) fn group_of(first: u32) -> Option<u8> {
    let [head, ..] = first.to_be_bytes();
    MessageType::of(first).has_group().then_some(head & 0x0F)
}

/// Returns the packet `words` moved to `group`, counted from 0, if it is on
/// a group.
pub(crate) fn on_group(group: u8, mut words: [u32; 4]) -> [u32; 4] {
    let [first, ..] = &mut words;
    if group_of(*first).is_some() {
        *first = *first & !GROUP | u32::from(group & 0x0F) << 24;
    }
    words
}

/// Returns the packet `words` moved to group 1 if it is on a group.
pub(crate) fn on_group_1(words: [u32; 4]) -> [u32; 4] {
    on_group(0, words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_utility_and_stream_messages_have_no_group() {
        assert_eq!(group_of(0x2391_3C64), Some(3));
        // A jitter-reduction timestamp and an endpoint discovery message.
        assert_eq!(group_of(0x0020_1234), None);
        assert_eq!(group_of(0xF000_0101), None);
    }

    #[test]
    fn a_message_of_a_type_with_a_group_moves_to_group_1() {
        assert_eq!(on_group_1([0x2391_3C64, 0, 0, 0])[0], 0x2091_3C64);
        assert_eq!(on_group_1([0x4F90_3C00, 1, 0, 0]), [0x4090_3C00, 1, 0, 0]);
        assert_eq!(on_group_1([0x0020_1234, 0, 0, 0])[0], 0x0020_1234);
        assert_eq!(on_group_1([0xF001_0000, 0, 0, 0])[0], 0xF001_0000);
    }

    #[test]
    fn a_message_moves_to_any_group() {
        assert_eq!(on_group(9, [0x2391_3C64, 0, 0, 0])[0], 0x2991_3C64);
        assert_eq!(on_group(15, [0x4090_3C00, 1, 0, 0]), [0x4F90_3C00, 1, 0, 0]);
        assert_eq!(on_group(9, [0xF001_0000, 0, 0, 0])[0], 0xF001_0000);
    }
}
