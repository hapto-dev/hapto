//! A block's MIDI through the C interface: the caller's packets in, each SysEx
//! whole or not at all, and the plugin's packets out into the caller's room,
//! each message whole or not at all.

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
/// A SysEx goes in whole or not at all, by the rule that
/// [`MidiIn::admit_sysex`] applies for every exporter. A scan finds its
/// length before its first packet goes in, so `packets` may hold more than
/// the block's room: a long SysEx is dropped whole while the messages after
/// it still fit. A SysEx is judged by its packets in this block.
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
            let (count, bytes) = extent(part, rest, into.room());
            if !into.admit_sysex(bytes, count, after.saturating_add(owed)) {
                if !part.form.ends() {
                    skipping |= group;
                }
                continue;
            }
            owed = owed.saturating_add(count.saturating_sub(1));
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
/// Each message is written whole or not at all, so the caller never gets a
/// part of one. A SysEx is written only when it fits to its end, and for a
/// caller that takes only MIDI 1.0, a message is downgraded first, which
/// drops what MIDI 1.0 has no message for, as [`Downgrade`] says. A message
/// that does not fit is dropped, and a later, shorter one may still be
/// written. The caller gets no count of either, because its host could not
/// take them.
///
/// # Safety
///
/// `block.midi_out` is null or valid for writing `block.midi_out_capacity`
/// packets until the call that lends them returns.
#[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
pub(super) unsafe fn send_out(block: &HaptoProcess, sent: &[Event]) -> u32 {
    // SAFETY: the caller's contract above.
    let room = unsafe { lent_mut(block.midi_out, block.midi_out_capacity) };
    let mut out = Out { room, written: 0 };
    let midi_1 = block.flags & MIDI_OUT_1 != 0;
    let downgrade = Downgrade::new();
    // The groups whose SysEx did not fit, one bit each, skipped to its end.
    let mut skipping = 0_u16;
    for (index, &event) in sent.iter().enumerate() {
        let Some(part) = event.sysex7() else {
            if cuts(event) {
                skipping &= !bit(event.group());
            }
            if midi_1 {
                let mut parts = [Event::new(0, [0; 4]); MOST_DOWNGRADED];
                let mut count = 0_usize;
                downgrade.translate(&event, |downgraded| {
                    if let Some(slot) = parts.get_mut(count) {
                        *slot = downgraded;
                        count = count.saturating_add(1);
                    }
                });
                out.put_whole(parts.get(..count).unwrap_or_default());
            } else {
                out.put_whole(&[event]);
            }
            continue;
        };
        let group = bit(part.group);
        if part.form.begins() {
            skipping &= !group;
            let rest = sent.get(index.saturating_add(1)..).unwrap_or_default();
            let (count, _) = extent(part, rest, out.left());
            if count > out.left() {
                if !part.form.ends() {
                    skipping |= group;
                }
                continue;
            }
        } else if skipping & group != 0 {
            if part.form.ends() {
                skipping &= !group;
            }
            continue;
        }
        // A 7-bit SysEx packet is MIDI 1.0 too, so it goes out unchanged.
        out.put_whole(&[event]);
    }
    u32::try_from(out.written).unwrap_or(u32::MAX)
}

/// The caller's room for a block's MIDI out, and how much of it is written.
struct Out<'a> {
    room: &'a mut [HaptoPacket],
    written: usize,
}

impl Out<'_> {
    /// Returns how many more packets fit.
    fn left(&self) -> usize {
        self.room.len().saturating_sub(self.written)
    }

    /// Writes `packets` if all of them fit, or none.
    fn put_whole(&mut self, packets: &[Event]) {
        if packets.len() > self.left() {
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

/// Returns how many packets and data bytes the SysEx that `first` starts
/// has, with `rest` the packets after it.
///
/// They are its packets on its group up to its end, past anything that may
/// arrive inside it. The count stops at a message on its group that cuts it
/// short, or once the SysEx is longer than [`SYSEX_BYTES`] or `most`
/// packets, since it no longer fits by then.
fn extent<T: Copy + Into<Event>>(first: SysEx7, rest: &[T], most: usize) -> (usize, usize) {
    let mut count = 1_usize;
    let mut bytes = first.data().len();
    if first.form.ends() {
        return (count, bytes);
    }
    for &packet in rest {
        let event: Event = packet.into();
        match event.sysex7() {
            Some(part) if part.group == first.group => {
                if part.form.begins() {
                    break;
                }
                count = count.saturating_add(1);
                bytes = bytes.saturating_add(part.data().len());
                if part.form.ends() || bytes > SYSEX_BYTES || count > most {
                    break;
                }
            }
            Some(_) => {}
            None if cuts(event) && event.group() == first.group => break,
            None => {}
        }
    }
    (count, bytes)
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

    use super::{bit, extent};
    use crate::Event;

    fn part(group: u8, form: SysExForm, bytes: &[u8]) -> Event {
        SysEx7::new(group, form, bytes).event(0)
    }

    #[test]
    fn a_sysex_s_extent_skips_what_may_arrive_inside_it_and_stops_where_it_is_cut() {
        let first = SysEx7::new(0, SysExForm::Start, &[1; 6]);
        let clock = Event::new(0, [0x10F8_0000, 0, 0, 0]);
        let other = part(1, SysExForm::Complete, &[2; 3]);
        let rest = [clock, other, part(0, SysExForm::End, &[3; 4])];
        assert_eq!(extent(first, &rest, 100), (2, 10));
        // A note on its group cuts it short.
        let note = Event::new(0, [0x2090_3C7F, 0, 0, 0]);
        let cut = [
            part(0, SysExForm::Continue, &[3; 6]),
            note,
            part(0, SysExForm::End, &[3; 6]),
        ];
        assert_eq!(extent(first, &cut, 100), (2, 12));
        // The count stops once it passes the room.
        let long = [part(0, SysExForm::Continue, &[3; 6]); 8];
        assert_eq!(extent(first, &long, 3).0, 4);
    }

    #[test]
    fn a_group_s_bit_is_its_own_and_a_bad_group_has_none() {
        assert_eq!((bit(0), bit(15), bit(16)), (1, 1 << 15, 0));
    }
}
