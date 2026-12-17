//! The audio thread's take of MIDI-CI out of a block, for the main thread's
//! responder. The take also keeps each Set Profile On and Off whole, so the
//! block can read it at its frame.

use std::sync::atomic::{AtomicU32, Ordering};

use hapto_ump::{Event, EventList, SysEx7};

use super::GROUPS;
use crate::boundary::queue::{Queue, Timed};

/// The most bytes of a Set Profile On or Off that [`take_ci`] keeps whole.
/// A Set Profile On of MIDI-CI version 2 has 20.
pub(in crate::engine) const SHORT: usize = 24;

/// MIDI-CI's Sub-ID #2 of a Set Profile On and of a Set Profile Off, the
/// fourth byte of each.
const SET_PROFILE: [u8; 2] = [0x22, 0x23];

// `Taking` keeps the bytes of one message under way, which is right while
// the take reads one group, because SysEx on several groups may interleave.
const _: () = assert!(GROUPS == 1, "`Taking` needs its bytes for each group");

/// What [`take_ci`] keeps from one block to the next, one bit for each
/// group.
#[derive(Debug, Default, Clone, Copy)]
pub(in crate::engine) struct Taking {
    /// The groups whose MIDI-CI SysEx is under way.
    open: u16,
    /// The groups whose MIDI-CI SysEx ended early, because another message
    /// on the group cut it or a packet didn't fit the inbox. The rest of its
    /// packets are taken out of the block and dropped.
    skip: u16,
    /// The port of the message under way, its first packet's.
    port: u8,
    /// The bytes of the message under way, as far as [`SHORT`] holds them.
    bytes: [u8; SHORT],
    /// How many bytes the message under way has, which may be more than
    /// `bytes` holds.
    length: usize,
}

/// A Set Profile On or Off of at most [`SHORT`] bytes that a block took
/// whole, every packet of it in the inbox, at the frame of its last packet.
#[derive(Debug, Clone, Copy)]
pub(in crate::engine) struct Found {
    /// The frame of its last packet in the block.
    pub(in crate::engine) frame: u32,
    /// The UMP group that it came on.
    pub(in crate::engine) group: u8,
    bytes: [u8; SHORT],
    length: usize,
}

impl Found {
    /// Returns the message's SysEx bytes, without its `F0` and `F7`.
    pub(in crate::engine) fn bytes(&self) -> &[u8] {
        self.bytes.get(..self.length).unwrap_or(&[])
    }

    /// Returns `bytes` as a block found them at `frame` on `group`, as far as
    /// [`SHORT`] holds them.
    #[cfg(test)]
    pub(in crate::engine) fn of(frame: u32, group: u8, bytes: &[u8]) -> Found {
        let mut found = Found {
            frame,
            group,
            bytes: [0; SHORT],
            length: bytes.len().min(SHORT),
        };
        for (place, &byte) in found.bytes.iter_mut().zip(bytes) {
            *place = byte;
        }
        found
    }
}

/// Moves each MIDI-CI SysEx on the groups that the responder replies on out
/// of `events`, pushes its packets to `inbox` unread, and adds how many it
/// pushed to `taken`. Thread: audio.
///
/// A SysEx is MIDI-CI when its first three bytes are `7E`, a Device ID and
/// `0D`. When its first packet holds fewer, the next packets on its group in
/// the same block show them. A SysEx whose first three bytes come in two
/// blocks stays in the block, as any other SysEx does.
///
/// `taking` holds the groups whose MIDI-CI SysEx is under way across
/// blocks. Any other packet on the group, except a real-time message, ends
/// one, as it ends any SysEx, and the rest of its packets are dropped.
///
/// `ports` holds the port of each packet of `events`, at the same index. A
/// message keeps its first packet's port, which each of its packets carries
/// into the inbox as its `offset`. A packet past `ports`, as every packet is
/// when `ports` is empty, is on port 0.
///
/// Each Set Profile On or Off of at most [`SHORT`] bytes that ends in the
/// block, with all of its packets in the inbox, goes to `found` as far as
/// its room allows, so the block can read it at its frame. One that `found`
/// has no room for reaches the responder all the same.
#[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
pub(in crate::engine) fn take_ci<const N: usize>(
    events: &mut EventList,
    ports: &[u8],
    taking: &mut Taking,
    inbox: &Queue<N>,
    taken: &AtomicU32,
    found: &mut Vec<Found>,
) {
    let short = short_starts(events.as_slice());
    let mut shorts = 0_u32;
    let mut pushed = 0_u32;
    let mut ports = ports.iter().copied();
    events.retain(|event| {
        let port = ports.next().unwrap_or(0);
        let group = event.group();
        if group >= GROUPS || !event.message_type().has_group() {
            return true;
        }
        let bit = 1_u16 << group;
        let Some(packet) = event.sysex7() else {
            if !event.is_real_time() && taking.open & bit != 0 {
                taking.open &= !bit;
                taking.skip |= bit;
            }
            return true;
        };
        if packet.form.begins() {
            taking.skip &= !bit;
            let data = packet.data();
            let starts = if data.len() >= 3 {
                matches!(data, [0x7E, _, 0x0D, ..])
            } else {
                let index = shorts;
                shorts = shorts.saturating_add(1);
                short.checked_shr(index).is_some_and(|bits| bits & 1 != 0)
            };
            if !starts {
                taking.open &= !bit;
                return true;
            }
            // A whole message in one packet ends one that was under way.
            if packet.form.ends() {
                taking.open &= !bit;
            } else {
                taking.open |= bit;
            }
            taking.port = port;
        } else if taking.open & bit != 0 {
            if packet.form.ends() {
                taking.open &= !bit;
            }
        } else if taking.skip & bit != 0 {
            if packet.form.ends() {
                taking.skip &= !bit;
            }
            return false;
        } else {
            return true;
        }
        let (offset, words) = (u32::from(taking.port), event.words);
        if inbox.push_whole(&[Timed { offset, words }]) {
            pushed = pushed.wrapping_add(1);
            keep(taking, found, event.offset, group, &packet);
        } else if taking.open & bit != 0 {
            // The rest of the message would reach the main thread with a
            // packet missing, so it is dropped too.
            taking.open &= !bit;
            taking.skip |= bit;
        }
        false
    });
    if pushed > 0 {
        let before = taken.load(Ordering::Relaxed);
        taken.store(before.wrapping_add(pushed), Ordering::Release);
    }
}

/// Adds `packet`'s bytes, at `frame` on `group`, to the message under way in
/// `taking`, which its first packet starts afresh, and puts the message in
/// `found` when its last packet completes a Set Profile On or Off within
/// [`SHORT`] bytes and `found` has room. Thread: audio.
fn keep(taking: &mut Taking, found: &mut Vec<Found>, frame: u32, group: u8, packet: &SysEx7) {
    if packet.form.begins() {
        taking.length = 0;
    }
    for &byte in packet.data() {
        if let Some(place) = taking.bytes.get_mut(taking.length) {
            *place = byte;
        }
        taking.length = taking.length.saturating_add(1);
    }
    // The fourth byte is the message's own only when it has four.
    let set_profile = taking.length > 3
        && taking
            .bytes
            .get(3)
            .is_some_and(|sub| SET_PROFILE.contains(sub));
    if packet.form.ends() && set_profile && taking.length <= SHORT && found.len() < found.capacity()
    {
        found.push(Found {
            frame,
            group,
            bytes: taking.bytes,
            length: taking.length,
        });
    }
}

/// Returns a bit for each SysEx on the responder's groups whose first packet
/// holds fewer than three bytes, in the order that they start in `events`,
/// up to 64. A bit is set when the SysEx's first three bytes, read on
/// through its next packets in `events`, mark MIDI-CI.
fn short_starts(events: &[Event]) -> u64 {
    let mut bits = 0_u64;
    let mut count = 0_u32;
    // For each group, the short start being read: its number, its first
    // bytes and how many it has.
    let mut reading: [Option<(u32, [u8; 3], usize)>; GROUPS as usize] = [None; GROUPS as usize];
    for event in events {
        let group = event.group();
        if group >= GROUPS || !event.message_type().has_group() {
            continue;
        }
        let Some(slot) = reading.get_mut(usize::from(group)) else {
            continue;
        };
        let Some(packet) = event.sysex7() else {
            if !event.is_real_time() {
                *slot = None;
            }
            continue;
        };
        if packet.form.begins() {
            *slot = None;
            if packet.data().len() < 3 {
                *slot = Some((count, [0; 3], 0));
                count = count.saturating_add(1);
            }
        }
        let Some((index, first, length)) = slot.as_mut() else {
            continue;
        };
        for &byte in packet.data() {
            if let Some(place) = first.get_mut(*length) {
                *place = byte;
                *length = length.saturating_add(1);
            }
        }
        if *length >= 3 {
            if matches!(first, [0x7E, _, 0x0D]) {
                bits |= 1_u64.checked_shl(*index).unwrap_or(0);
            }
            *slot = None;
        } else if packet.form.ends() {
            *slot = None;
        }
    }
    bits
}
