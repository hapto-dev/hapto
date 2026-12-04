//! CoreMIDI's event lists, which the backend reads from a source and builds
//! for an output.
//!
//! A list holds its protocol and its number of packets, followed by the
//! packets. Each packet holds a 64-bit timestamp, a word count and that many
//! words of UMP, and the next packet starts right after those words, aligned
//! to four bytes. CoreMIDI's type gives a packet room for 64 words, but a
//! list that CoreMIDI hands a block may hold longer packets, so
//! `for_each_packet` reads each packet by its word count.

use std::ptr::NonNull;

use hapto_ump::MessageType;
use objc2_core_midi::{MIDIEventList, MIDIEventPacket, MIDITimeStamp};

use super::endpoint::Protocol;

/// The most words that the backend puts in one packet.
const PACKET_WORDS: usize = 64;

/// The most words in a list that the backend builds, which make the 64 KiB
/// that CoreMIDI takes in one list.
const LIST_WORDS: usize = 64 * 1024 / 4;

/// The words of a list before its first packet, which hold its protocol and
/// its number of packets.
const LIST_HEAD: usize = 2;

/// The words of a packet before its UMP, which hold its timestamp and its
/// word count.
const PACKET_HEAD: usize = 3;

/// Calls `each` with the timestamp and words of every packet in `list`.
///
/// # Safety
///
/// `list` points at a whole event list that lives through the call, as one
/// that CoreMIDI hands a receive block does.
pub(super) unsafe fn for_each_packet(
    list: NonNull<MIDIEventList>,
    mut each: impl FnMut(MIDITimeStamp, &[u32]),
) {
    let list = list.as_ptr();
    // SAFETY: the caller's list holds `numPackets` packets, one after
    // another, each with its count of words, so every read stays inside it.
    // A packet is packed to four bytes, so its timestamp and count are read
    // unaligned, and its words are four bytes aligned.
    unsafe {
        let count = (&raw const (*list).numPackets).read_unaligned();
        let mut packet = (&raw const (*list).packet).cast::<MIDIEventPacket>();
        for _ in 0..count {
            let stamp = (&raw const (*packet).timeStamp).read_unaligned();
            let length = (&raw const (*packet).wordCount).read_unaligned() as usize;
            let words = (&raw const (*packet).words).cast::<u32>();
            each(stamp, std::slice::from_raw_parts(words, length));
            packet = words.add(length).cast();
        }
    }
}

/// Returns the packet `words` moved to group 1 if its message type has a
/// group, as a host merges MIDI 1.0 devices.
pub(super) fn on_group_1(mut words: [u32; 4]) -> [u32; 4] {
    let kind = MessageType::of(words[0]);
    if kind != MessageType::UTILITY && kind != MessageType::STREAM {
        words[0] &= !0x0F00_0000;
    }
    words
}

/// An event list that an output builds and sends, in a buffer of the most
/// that CoreMIDI takes, allocated once.
///
/// A message joins the packet that the list ends with while that packet has
/// the message's stamp and room for it.
pub(super) struct Outgoing {
    protocol: Protocol,
    /// The list as words, from its protocol on.
    words: Box<[u32]>,
    /// How many of the words are used.
    used: usize,
    /// Where the packet that the next message may join starts, and its
    /// stamp.
    open: Option<(usize, MIDITimeStamp)>,
}

impl Outgoing {
    /// Makes an empty list of `protocol`.
    pub(super) fn new(protocol: Protocol) -> Outgoing {
        let mut list = Outgoing {
            protocol,
            words: vec![0; LIST_WORDS].into_boxed_slice(),
            used: 0,
            open: None,
        };
        list.clear();
        list
    }

    /// Empties the list.
    pub(super) fn clear(&mut self) {
        self.words[0] = self.protocol.id().0.cast_unsigned();
        self.words[1] = 0;
        self.used = LIST_HEAD;
        self.open = None;
    }

    /// Returns whether the list holds no packet.
    pub(super) fn is_empty(&self) -> bool {
        self.words[1] == 0
    }

    /// Returns whether a message `words` long fits, in a packet of its own.
    pub(super) fn has_room(&self, words: usize) -> bool {
        self.used + PACKET_HEAD + words <= self.words.len()
    }

    /// Adds a message of at most 64 words, sent at `stamp`. The caller checks
    /// first with [`has_room`](Self::has_room) that it fits.
    pub(super) fn push(&mut self, stamp: MIDITimeStamp, words: &[u32]) {
        debug_assert!(self.has_room(words.len()), "the list has room");
        let start = match self.open {
            Some((start, open))
                if open == stamp && self.packet_len(start) + words.len() <= PACKET_WORDS =>
            {
                start
            }
            _ => self.start_packet(stamp),
        };
        self.words[self.used..self.used + words.len()].copy_from_slice(words);
        self.used += words.len();
        self.words[start + 2] += words.len() as u32;
    }

    /// Returns the list for CoreMIDI to read.
    pub(super) fn as_list(&self) -> NonNull<MIDIEventList> {
        NonNull::from(&*self.words).cast()
    }

    /// Starts a packet at `stamp`, and returns where it starts.
    fn start_packet(&mut self, stamp: MIDITimeStamp) -> usize {
        let start = self.used;
        let [low, high] = stamp_words(stamp);
        self.words[start] = low;
        self.words[start + 1] = high;
        self.words[start + 2] = 0;
        self.used += PACKET_HEAD;
        self.words[1] += 1;
        self.open = Some((start, stamp));
        start
    }

    /// Returns how many words the packet that starts at `start` holds.
    fn packet_len(&self, start: usize) -> usize {
        self.words[start + 2] as usize
    }
}

/// Returns `stamp` as the two words it takes in memory.
fn stamp_words(stamp: MIDITimeStamp) -> [u32; 2] {
    let [a, b, c, d, e, f, g, h] = stamp.to_ne_bytes();
    [
        u32::from_ne_bytes([a, b, c, d]),
        u32::from_ne_bytes([e, f, g, h]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns each packet of `list`, read by `for_each_packet`.
    fn packets(list: &Outgoing) -> Vec<(MIDITimeStamp, Vec<u32>)> {
        let mut read = Vec::new();
        // SAFETY: the list is whole and lives through the call.
        unsafe {
            for_each_packet(list.as_list(), |stamp, words| {
                read.push((stamp, words.to_vec()));
            });
        }
        read
    }

    #[test]
    fn messages_at_one_stamp_share_a_packet_and_a_later_stamp_starts_one() {
        let mut list = Outgoing::new(Protocol::Midi1);
        list.push(0, &[0x2090_3C64]);
        list.push(0, &[0x2080_3C40]);
        let later = 0x0000_0001_0000_0002;
        list.push(later, &[0x2090_3D64]);
        assert_eq!(
            packets(&list),
            [
                (0, vec![0x2090_3C64, 0x2080_3C40]),
                (later, vec![0x2090_3D64]),
            ]
        );
        list.clear();
        assert!(list.is_empty());
        assert_eq!(packets(&list), []);
    }

    #[test]
    fn a_packet_holds_at_most_64_words_and_a_list_at_most_64_kib() {
        let mut list = Outgoing::new(Protocol::Midi1);
        let mut pushed = 0;
        while list.has_room(2) {
            list.push(5, &[0x3016_0101, 0x0101_0101]);
            pushed += 1;
        }
        let read = packets(&list);
        assert!(
            read.iter()
                .all(|(stamp, words)| *stamp == 5 && words.len() <= 64)
        );
        assert_eq!(
            read.iter().map(|(_, words)| words.len()).sum::<usize>(),
            2 * pushed
        );
        // The list's words, with each packet's head, fill all but a few
        // words of 64 KiB.
        let used = LIST_HEAD
            + read
                .iter()
                .map(|(_, words)| PACKET_HEAD + words.len())
                .sum::<usize>();
        assert!(used <= LIST_WORDS, "{used}");
        assert!(used > LIST_WORDS - PACKET_HEAD - 2, "{used}");
    }

    #[test]
    fn a_message_of_a_type_with_a_group_moves_to_group_1() {
        assert_eq!(on_group_1([0x2391_3C64, 0, 0, 0])[0], 0x2091_3C64);
        assert_eq!(on_group_1([0x4F90_3C00, 1, 0, 0]), [0x4090_3C00, 1, 0, 0]);
        // A utility message and a stream message have no group.
        assert_eq!(on_group_1([0x0020_1234, 0, 0, 0])[0], 0x0020_1234);
        assert_eq!(on_group_1([0xF001_0000, 0, 0, 0])[0], 0xF001_0000);
    }
}
