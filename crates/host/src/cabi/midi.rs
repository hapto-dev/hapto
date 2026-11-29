//! A block's MIDI through the C interface. The caller's packets go in, each
//! 7-bit SysEx whole or not at all. The plugin's go out into the caller's room,
//! each message and 7-bit SysEx whole or not at all, and a SysEx gives way to
//! the messages that arrive inside it.

// A panic in audio-path code ends the host, so these lints reject indexing,
// unwrap, expect, panic and unchecked arithmetic. A provably safe site gives
// its reason in an `#[expect]`.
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

use hapto_ump::{Downgrade, MessageType, SysEx7};

use super::abi::{HaptoPacket, HaptoProcess, MIDI_OUT_1};
use super::instance::lent_mut;
use crate::Event;
use crate::engine::{MidiIn, SYSEX_BYTES};

/// The most MIDI 1.0 packets that the downgrade makes of one message: a
/// registered or assignable controller's four controllers.
const MOST_DOWNGRADED: usize = 4;

/// Hands the caller's `packets` to the block, after counting the `lost`
/// messages that its host lost before them.
///
/// A SysEx goes in whole or not at all, by the rule of
/// [`MidiIn::admit_sysex`], which the VST3 exporter applies too. A scan finds
/// its length before its first packet goes in, so `packets` may hold more
/// than the block's room, and a long SysEx is dropped whole while the
/// messages after it still fit. A SysEx is judged by its packets in this
/// block.
#[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
pub(super) fn read_in(packets: &[HaptoPacket], lost: u32, into: &mut MidiIn<'_>) {
    into.add_dropped(lost);
    // The messages still to read after the current one, which a SysEx leaves
    // a packet's room for each.
    let mut after = packets
        .iter()
        .filter(|&&packet| starts(packet.into()))
        .count();
    // The packets still to come of the SysEx that went in, which a SysEx
    // begun inside it leaves room for too.
    let mut owed = 0_usize;
    // The groups whose SysEx was refused, one bit each, skipped to its end.
    let mut skipping = 0_u16;
    for (index, &packet) in packets.iter().enumerate() {
        let event = Event::from(packet);
        if starts(event) {
            after = after.saturating_sub(1);
        }
        let Some(part) = event.sysex7() else {
            if cuts(event) {
                skipping &= !bit(event.group());
            }
            into.push(event);
            continue;
        };
        let group = bit(part.group);
        if part.form.begins() {
            skipping &= !group;
            let rest = packets.get(index.saturating_add(1)..).unwrap_or_default();
            let length = extent(part, rest, into.room(), SYSEX_BYTES);
            if !into.admit_sysex(length.bytes, length.packets, after.saturating_add(owed)) {
                if !part.form.ends() {
                    skipping |= group;
                }
                continue;
            }
            owed = owed.saturating_add(length.packets.saturating_sub(1));
        } else if skipping & group != 0 {
            if part.form.ends() {
                skipping &= !group;
            }
            continue;
        } else {
            owed = owed.saturating_sub(1);
        }
        into.push(event);
    }
}

/// Writes what the block sent into the caller's room, and returns how many
/// packets it wrote.
///
/// For a caller that takes only MIDI 1.0, a message is downgraded first,
/// which drops what MIDI 1.0 has no message for, as [`Downgrade`] says. Then:
///
/// - A message is written whole or not at all, so the caller never gets part
///   of one that downgrades to several packets. Any packet that is not a
///   7-bit SysEx packet counts as a message, so an 8-bit SysEx or a mixed
///   data set goes out packet by packet.
/// - A 7-bit SysEx is written only when the room has space for all its
///   packets and for every message that arrives between them. If not, it is
///   dropped whole, so a SysEx never takes the room of a message that
///   arrives between its packets.
/// - A 7-bit SysEx that a message or another SysEx on its group cuts short
///   is not written, because a receiver drops a SysEx that has no end. Its
///   packets after the cut belong to no SysEx going out, so each goes out as
///   the room allows.
/// - A message that does not fit is dropped, and a later, shorter one may
///   still be written.
///
/// The caller gets no count of what is dropped, because its host could not
/// take it.
///
/// # Safety
///
/// `block.midi_out` is null or valid for writing `block.midi_out_capacity`
/// packets until the call that lends them returns.
#[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
pub(super) unsafe fn send_out(block: &HaptoProcess, sent: &[Event]) -> u32 {
    // SAFETY: the caller's contract above.
    let room = unsafe { lent_mut(block.midi_out, block.midi_out_capacity) };
    let mut out = Out {
        room,
        written: 0,
        midi_1: block.flags & MIDI_OUT_1 != 0,
        held: 0,
        held_until: 0,
        owed: [0; 16],
        skipping: 0,
    };
    for (index, &event) in sent.iter().enumerate() {
        match event.sysex7() {
            Some(part) => out.sysex(index, part, event, sent),
            None => out.message(index, event),
        }
    }
    u32::try_from(out.written).unwrap_or(u32::MAX)
}

/// The caller's room for a block's MIDI out, how much of it is written, and
/// how much is held for the 7-bit SysEx going out.
struct Out<'a> {
    room: &'a mut [HaptoPacket],
    written: usize,
    /// Whether the caller takes only MIDI 1.0, so each message is
    /// downgraded first.
    midi_1: bool,
    /// The room held for the SysEx going out, which is their packets still
    /// to come and those of the messages inside them.
    held: usize,
    /// The index in the block's list where the last SysEx going out ends.
    /// Every message before it has its room in `held`.
    held_until: usize,
    /// The packets still to come of each group's SysEx going out.
    owed: [usize; 16],
    /// The groups whose SysEx did not fit, one bit each, skipped to its end.
    skipping: u16,
}

impl Out<'_> {
    /// Writes `event`, which is not a 7-bit SysEx packet and is at `index` in
    /// the block's list, whole or not at all.
    fn message(&mut self, index: usize, event: Event) {
        if cuts(event) {
            self.skipping &= !bit(event.group());
        }
        let (packets, count) = self.translated(event);
        if index < self.held_until {
            // Inside a SysEx going out, which held its room.
            self.held = self.held.saturating_sub(count);
        }
        self.put_whole(packets.get(..count).unwrap_or_default());
    }

    /// Writes `event`, the 7-bit SysEx packet `part` at `index` in `sent`, if
    /// its SysEx goes out.
    fn sysex(&mut self, index: usize, part: SysEx7, event: Event, sent: &[Event]) {
        let group = bit(part.group);
        if part.form.begins() {
            self.skipping &= !group;
            if !self.admit(index, part, sent) {
                if !part.form.ends() {
                    self.skipping |= group;
                }
                return;
            }
        } else if self.skipping & group != 0 {
            if part.form.ends() {
                self.skipping &= !group;
            }
            return;
        } else if let Some(owed) = self
            .owed
            .get_mut(usize::from(part.group))
            .filter(|owed| **owed > 0)
        {
            // A packet of a SysEx going out, into the room held for it.
            *owed = owed.saturating_sub(1);
            self.held = self.held.saturating_sub(1);
        }
        // A packet of no SysEx going out, whose start never came or was cut
        // off, gets none of the held room.
        self.put_whole(&[event]);
    }

    /// Returns whether the SysEx that `first`, at `index` in `sent`, starts
    /// fits beside what is held, and if it does, holds its room.
    ///
    /// Its room is its packets and those of every message between them that
    /// has none held yet.
    fn admit(&mut self, index: usize, first: SysEx7, sent: &[Event]) -> bool {
        let after = index.saturating_add(1);
        let rest = sent.get(after..).unwrap_or_default();
        let free = self.free();
        // A plugin may send a SysEx as long as its out list's room, so only
        // the count of packets bounds it here.
        let Extent {
            packets: count,
            cut,
            ..
        } = extent(first, rest, free, usize::MAX);
        // A receiver drops a SysEx that has no end, so one that a message cut
        // short would only take that message's room.
        if cut {
            return false;
        }
        let held = self.held_until.saturating_sub(after);
        let (inside, length) = self.inside(first, rest, count, held);
        let needs = count.saturating_add(inside);
        if needs > free {
            return false;
        }
        if let Some(owed) = self.owed.get_mut(usize::from(first.group)) {
            *owed = count.saturating_sub(1);
        }
        // All of it but the first packet, which is written next.
        self.held = self.held.saturating_add(needs.saturating_sub(1));
        self.held_until = self.held_until.max(after.saturating_add(length));
        true
    }

    /// Returns how many packets go out for the messages inside the SysEx that
    /// `first` starts, which has `count` packets, and how many of `rest` it
    /// spans to its last packet.
    ///
    /// The first `held` of `rest` are inside a SysEx going out already, so
    /// their messages have their room.
    fn inside(&self, first: SysEx7, rest: &[Event], count: usize, held: usize) -> (usize, usize) {
        let mut own = count.saturating_sub(1);
        let (mut packets, mut length) = (0_usize, 0_usize);
        for (offset, &event) in rest.iter().enumerate() {
            if own == 0 {
                break;
            }
            match event.sysex7() {
                Some(part) if part.group == first.group => own = own.saturating_sub(1),
                Some(_) => {}
                None if offset >= held => {
                    packets = packets.saturating_add(self.translated(event).1);
                }
                None => {}
            }
            length = offset.saturating_add(1);
        }
        (packets, length)
    }

    /// Returns the packets that go out for `event`, which is not a 7-bit
    /// SysEx packet, and how many of them there are.
    fn translated(&self, event: Event) -> ([Event; MOST_DOWNGRADED], usize) {
        let mut packets = [event; MOST_DOWNGRADED];
        if !self.midi_1 {
            return (packets, 1);
        }
        let mut count = 0_usize;
        Downgrade::translate(&event, |downgraded| {
            if let Some(slot) = packets.get_mut(count) {
                *slot = downgraded;
                count = count.saturating_add(1);
            }
        });
        (packets, count)
    }

    /// Returns how many more packets fit beside what is held.
    fn free(&self) -> usize {
        self.room
            .len()
            .saturating_sub(self.written)
            .saturating_sub(self.held)
    }

    /// Writes `packets` if all of them fit beside what is held, or none.
    fn put_whole(&mut self, packets: &[Event]) {
        if packets.len() > self.free() {
            return;
        }
        for &packet in packets {
            if let Some(slot) = self.room.get_mut(self.written) {
                *slot = packet.into();
                self.written = self.written.saturating_add(1);
            }
        }
    }
}

/// How long a 7-bit SysEx is, as [`extent`] counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Extent {
    /// Its packets, as far as the count went.
    packets: usize,
    /// The data bytes in those packets.
    bytes: usize,
    /// Whether a message or another SysEx on its group cut it short before
    /// its end.
    cut: bool,
}

/// Returns how long the SysEx that `first` starts is, with `rest` the
/// packets after it.
///
/// It counts the SysEx's packets on its group up to its end, past anything
/// that may arrive inside it. The count stops at a message or another SysEx
/// on its group that cuts it short, or once the SysEx is longer than
/// `most_bytes` or `most_packets`, since it no longer fits by then.
fn extent<T: Copy + Into<Event>>(
    first: SysEx7,
    rest: &[T],
    most_packets: usize,
    most_bytes: usize,
) -> Extent {
    let mut length = Extent {
        packets: 1,
        bytes: first.data().len(),
        cut: false,
    };
    if first.form.ends() {
        return length;
    }
    for &packet in rest {
        let event: Event = packet.into();
        match event.sysex7() {
            Some(part) if part.group == first.group => {
                if part.form.begins() {
                    length.cut = true;
                    break;
                }
                length.packets = length.packets.saturating_add(1);
                length.bytes = length.bytes.saturating_add(part.data().len());
                if part.form.ends() || length.bytes > most_bytes || length.packets > most_packets {
                    break;
                }
            }
            Some(_) => {}
            None if cuts(event) && event.group() == first.group => {
                length.cut = true;
                break;
            }
            None => {}
        }
    }
    length
}

/// Returns whether `event` starts a message, as every packet does but a
/// SysEx's continuing and last ones.
fn starts(event: Event) -> bool {
    event.sysex7().is_none_or(|part| part.form.begins())
}

/// Returns whether `event`, which is not a 7-bit SysEx packet, ends a SysEx
/// under way on its group, as any message does but a real-time one and the
/// groupless utility and stream messages.
fn cuts(event: Event) -> bool {
    let groupless = matches!(
        event.message_type(),
        MessageType::UTILITY | MessageType::STREAM
    );
    !groupless && !event.is_real_time()
}

/// Returns `group`'s bit in a mask of the 16 groups.
fn bit(group: u8) -> u16 {
    1_u16.checked_shl(u32::from(group)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use hapto_ump::{SysEx7, SysExForm};

    use super::{Extent, bit, extent};
    use crate::Event;

    fn part(group: u8, form: SysExForm, bytes: &[u8]) -> Event {
        SysEx7::new(group, form, bytes).event(0)
    }

    /// An extent that no message cut short.
    fn whole(packets: usize, bytes: usize) -> Extent {
        Extent {
            packets,
            bytes,
            cut: false,
        }
    }

    #[test]
    fn a_sysex_s_extent_skips_what_may_arrive_inside_it_and_stops_where_it_is_cut() {
        let first = SysEx7::new(0, SysExForm::Start, &[1; 6]);
        let clock = Event::new(0, [0x10F8_0000, 0, 0, 0]);
        let other = part(1, SysExForm::Complete, &[2; 3]);
        let rest = [clock, other, part(0, SysExForm::End, &[3; 4])];
        assert_eq!(extent(first, &rest, 100, 64), whole(2, 10));
        // A note on its group cuts it short.
        let note = Event::new(0, [0x2090_3C7F, 0, 0, 0]);
        let cut = [
            part(0, SysExForm::Continue, &[3; 6]),
            note,
            part(0, SysExForm::End, &[3; 6]),
        ];
        let short = Extent {
            cut: true,
            ..whole(2, 12)
        };
        assert_eq!(extent(first, &cut, 100, 64), short);
        // A note on another group does not.
        let elsewhere = Event::new(0, [0x2190_3C7F, 0, 0, 0]);
        let past = [elsewhere, part(0, SysExForm::End, &[3; 6])];
        assert_eq!(extent(first, &past, 100, 64), whole(2, 12));
        // Another SysEx on its group cuts it short too.
        let again = [
            part(0, SysExForm::Continue, &[3; 6]),
            part(0, SysExForm::Start, &[4; 6]),
            part(0, SysExForm::End, &[4; 6]),
        ];
        assert_eq!(extent(first, &again, 100, 64), short);
        // The count stops once it passes the room, or the limit of bytes.
        let long = [part(0, SysExForm::Continue, &[3; 6]); 8];
        assert_eq!(extent(first, &long, 3, 64).packets, 4);
        assert_eq!(extent(first, &long, 100, 20), whole(4, 24));
        // With no limit of bytes, it counts to the end of what it is given.
        assert_eq!(extent(first, &long, 100, usize::MAX), whole(9, 54));
    }

    #[test]
    fn a_group_s_bit_is_its_own_and_a_bad_group_has_none() {
        assert_eq!((bit(0), bit(15), bit(16)), (1, 1 << 15, 0));
    }
}
