//! The two kinds of list that the component passes to a host's MIDI output
//! callbacks, each in 64 KiB of its own, laid out as `MIDIServices.h`
//! declares them, with one message in each packet.

// Audio-path code: a panic here ends a host, so indexing, unwrap, expect,
// panic and unchecked arithmetic are refused, and a site that is provably
// safe says why in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

use std::ffi::c_void;

use crate::au::protocol::MidiProtocol;

/// The most bytes in a list, the most that CoreMIDI takes in one.
pub(super) const LIST_BYTES: usize = 64 * 1024;

/// A MIDI event list in memory of its own: its protocol and its packet
/// count, then each packet's time stamp, word count and words, packed to
/// four bytes.
pub(super) struct EventList {
    pub(super) words: Box<[u32]>,
    /// The words that the list uses, from its protocol on.
    pub(super) used: usize,
}

/// The words of an event list before its first packet: its protocol and its
/// packet count.
pub(super) const EVENT_LIST_HEAD: usize = 2;

/// The words of an event packet before its UMP: its time stamp and its word
/// count.
const EVENT_PACKET_HEAD: usize = 3;

impl EventList {
    pub(super) fn new() -> EventList {
        EventList {
            words: vec![0; LIST_BYTES / 4].into_boxed_slice(),
            used: EVENT_LIST_HEAD,
        }
    }

    /// Empties the list, for messages in `protocol`.
    pub(super) fn start(&mut self, protocol: MidiProtocol) {
        let head = [protocol.id().cast_unsigned(), 0];
        for (word, value) in self.words.iter_mut().zip(head) {
            *word = value;
        }
        self.used = EVENT_LIST_HEAD;
    }

    /// Returns how many packets the list holds.
    pub(super) fn count(&self) -> u32 {
        self.words.get(1).copied().unwrap_or(0)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// Adds `message` in a packet of its own at frame `frame`, or returns
    /// false when the list has no room for it.
    pub(super) fn push(&mut self, frame: u32, message: &[u32]) -> bool {
        let length = message.len();
        let end = self
            .used
            .saturating_add(EVENT_PACKET_HEAD)
            .saturating_add(length);
        let Some(packet) = self.words.get_mut(self.used..end) else {
            return false;
        };
        let [low, high] = stamp_words(u64::from(frame));
        let head = [low, high, u32::try_from(length).unwrap_or(0)];
        for (word, value) in packet.iter_mut().zip(head.iter().chain(message)) {
            *word = *value;
        }
        self.used = end;
        let count = self.count().saturating_add(1);
        if let Some(word) = self.words.get_mut(1) {
            *word = count;
        }
        true
    }

    pub(super) fn as_ptr(&self) -> *const c_void {
        self.words.as_ptr().cast()
    }
}

/// Returns `stamp` as the two words that it takes in memory.
fn stamp_words(stamp: u64) -> [u32; 2] {
    let [a, b, c, d, e, f, g, h] = stamp.to_ne_bytes();
    [
        u32::from_ne_bytes([a, b, c, d]),
        u32::from_ne_bytes([e, f, g, h]),
    ]
}

/// A MIDI packet list in memory of its own: its packet count, then each
/// packet's time stamp, length and MIDI 1.0 bytes.
///
/// On Arm a packet starts at a multiple of four bytes, as `MIDIPacketNext`
/// finds it there, and elsewhere right after the packet before it.
pub(super) struct PacketList {
    /// The list's memory, as words so that it is aligned to four bytes.
    pub(super) words: Box<[u32]>,
    /// The bytes that the list uses, from its packet count on.
    pub(super) used: usize,
    count: u32,
}

/// The bytes of a packet list before its first packet: its packet count.
const PACKET_LIST_HEAD: usize = 4;

/// The bytes of a packet before its MIDI: its time stamp and its length.
const PACKET_HEAD: usize = 10;

/// Whether a packet starts at a multiple of four bytes.
pub(super) const ALIGNED: bool = cfg!(any(target_arch = "aarch64", target_arch = "arm"));

impl PacketList {
    pub(super) fn new() -> PacketList {
        PacketList {
            words: vec![0; LIST_BYTES / 4].into_boxed_slice(),
            used: PACKET_LIST_HEAD,
            count: 0,
        }
    }

    /// Empties the list.
    pub(super) fn start(&mut self) {
        self.used = PACKET_LIST_HEAD;
        self.count = 0;
        self.write_count();
    }

    /// Returns how many packets the list holds.
    pub(super) fn count(&self) -> u32 {
        self.count
    }

    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Returns the list's memory as bytes.
    fn bytes_mut(&mut self) -> &mut [u8] {
        let length = size_of_val(&*self.words);
        // SAFETY: the bytes are the words' own, which the borrow of `self`
        // keeps from anything else while the slice lives, and any byte is a
        // valid `u8`.
        unsafe { std::slice::from_raw_parts_mut(self.words.as_mut_ptr().cast::<u8>(), length) }
    }

    fn write_count(&mut self) {
        let count = self.count.to_ne_bytes();
        for (byte, value) in self.bytes_mut().iter_mut().zip(count) {
            *byte = value;
        }
    }

    /// Adds `bytes`, one message or one whole SysEx, in a packet of its own
    /// at frame `frame`, or returns false when the list has no room for it.
    pub(super) fn push(&mut self, frame: u32, bytes: &[u8]) -> bool {
        let Ok(length) = u16::try_from(bytes.len()) else {
            return false;
        };
        let start = if ALIGNED {
            self.used.next_multiple_of(4)
        } else {
            self.used
        };
        let end = start
            .saturating_add(PACKET_HEAD)
            .saturating_add(bytes.len());
        let stamp = u64::from(frame).to_ne_bytes();
        let length = length.to_ne_bytes();
        let Some(packet) = self.bytes_mut().get_mut(start..end) else {
            return false;
        };
        let values = stamp.iter().chain(&length).chain(bytes);
        for (byte, value) in packet.iter_mut().zip(values) {
            *byte = *value;
        }
        self.used = end;
        self.count = self.count.saturating_add(1);
        self.write_count();
        true
    }

    pub(super) fn as_ptr(&self) -> *const c_void {
        self.words.as_ptr().cast()
    }
}
