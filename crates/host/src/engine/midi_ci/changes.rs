//! The packets that carry the plugin's offers to the audio thread, and what
//! each tick pushes to [`CiQueues::changes`](super::CiQueues::changes): each
//! change to the plugin's list, and the offer as it stands at each place
//! where a block passed a Set Profile On or Off at its frame.
//!
//! A packet's `offset`, which a queue's MIDI-CI packet doesn't use for a
//! frame, holds the number of the last request that the tick had read from
//! [`Passed`] when it pushed the packet. A block drops a packet that is older
//! than a request that the processor took since ([`Told::pass`]).
//!
//! [`Passed`]: super::told::Passed
//! [`Told::pass`]: super::Told::pass

use hapto_ci::{Address, Offer, ProfileId};

use super::CHANGES;
use crate::boundary::queue::{Queue, Timed};

/// What a block is to do with the offer in a change's packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// The offer as it now stands, which reaches the processor when it
    /// turned on or off, or changed its channels while on, since the
    /// processor was told of it.
    State,
    /// An offer that the plugin lists, which the processor takes no action
    /// on, such as a profile that it listed while off.
    Listed,
    /// An offer that left the plugin's list, which reaches the processor as
    /// off when it was on.
    Gone,
}

impl Kind {
    /// Returns the kind as a packet's last word.
    pub(super) const fn word(self) -> u32 {
        match self {
            Kind::State => 0,
            Kind::Listed => 1,
            Kind::Gone => 2,
        }
    }

    /// Returns the kind that a packet's last word holds.
    pub(super) const fn of(word: u32) -> Kind {
        match word {
            1 => Kind::Listed,
            2 => Kind::Gone,
            _ => Kind::State,
        }
    }
}

/// Returns whether request number `a` came after number `b`. The numbers
/// wrap past `u32::MAX`, so `a` is after `b` when it is less than half the
/// range ahead of it.
pub(super) const fn is_after(a: u32, b: u32) -> bool {
    let ahead = a.wrapping_sub(b);
    ahead != 0 && ahead < 1 << 31
}

/// Returns whether two offers are one profile at one place.
pub(super) fn same_place(a: &Offer, b: &Offer) -> bool {
    a.profile == b.profile
        && a.address == b.address
        && (a.address == Address::FunctionBlock || a.group == b.group)
}

/// Removes each offer that has no address on the wire, such as a channel
/// past 16, and each one at a place that an earlier offer holds, as the
/// responder does, so the processor is sent the offers that MIDI-CI's peers
/// read.
pub(in crate::engine) fn keep_first(offers: &mut Vec<Offer>) {
    let mut index = 0_usize;
    while let Some(&offer) = offers.get(index) {
        let earlier = offers.iter().take(index).any(|was| same_place(was, &offer));
        if offer.address.to_byte().is_none() || earlier {
            offers.remove(index);
        } else {
            index = index.saturating_add(1);
        }
    }
}

/// Pushes to `changes` the offer at each place in `passed` as it stands in
/// `fresh`, or as gone when the plugin no longer lists it, so a block undoes
/// a request that it passed at its frame and the plugin refused or never
/// read. `seen` is the number of the last request that the tick read. Each
/// place whose packet fits goes to `settled`, emptied first, and a place
/// whose packet doesn't fit stays in `passed` for the next tick. The tick
/// pushes these before its other changes, so a full queue keeps them.
pub(super) fn settle(
    passed: &mut Vec<Offer>,
    fresh: &[Offer],
    changes: &Queue<CHANGES>,
    seen: u32,
    settled: &mut Vec<Offer>,
) {
    settled.clear();
    passed.retain(|place| {
        let packet = match fresh.iter().find(|now| same_place(now, place)) {
            Some(now) => encode(now, Kind::State, seen),
            None => encode(
                &Offer {
                    on: false,
                    ..*place
                },
                Kind::Gone,
                seen,
            ),
        };
        let sent = packet.is_some_and(|packet| changes.push_whole(&[packet]));
        if sent {
            settled.push(*place);
        }
        packet.is_some() && !sent
    });
}

/// Pushes to `changes` what changed between `offers`, as the processor was
/// last sent them, and `fresh`, as the plugin lists them now:
///
/// - Each offer that turned on or off, or changed its channels while on, as
///   [`Kind::State`]. One that doesn't fit is undone in `fresh`, which
///   becomes what the processor was sent, so the next tick sends it again.
/// - Each offer that is new, or changed in another way, as [`Kind::Listed`],
///   so a block knows of it. One that doesn't fit is sent at the offer's
///   next change.
/// - Each offer that left the list, as [`Kind::Gone`]. One that doesn't fit
///   goes back into `fresh`, so the next tick sends it again.
///
/// `seen` is the number of the last request that the tick read. A place in
/// `settled`, whose offer as it stands [`settle`] sent this tick, has
/// nothing more to send, and nothing to undo when its change doesn't fit.
pub(super) fn pass_changes(
    offers: &[Offer],
    fresh: &mut Vec<Offer>,
    changes: &Queue<CHANGES>,
    seen: u32,
    settled: &[Offer],
) {
    let sent = |offer: &Offer| settled.iter().any(|place| same_place(place, offer));
    let push = |offer: &Offer, kind| {
        encode(offer, kind, seen).is_some_and(|packet| changes.push_whole(&[packet]))
    };
    let mut index = 0_usize;
    while let Some(&now) = fresh.get(index) {
        if sent(&now) {
            index = index.saturating_add(1);
            continue;
        }
        let was = offers.iter().find(|was| same_place(was, &now)).copied();
        let changed = match was {
            Some(was) => was.on != now.on || (now.on && was.channels != now.channels),
            None => now.on,
        };
        if changed {
            if !push(&now, Kind::State)
                && let Some(slot) = fresh.get_mut(index)
            {
                *slot = was.unwrap_or(Offer { on: false, ..now });
            }
        } else if was != Some(now) {
            let _fits = push(&now, Kind::Listed);
        }
        index = index.saturating_add(1);
    }
    for gone in offers {
        if !fresh.iter().any(|now| same_place(gone, now))
            && !sent(gone)
            && !push(&Offer { on: false, ..*gone }, Kind::Gone)
        {
            fresh.push(*gone);
        }
    }
}

/// Returns an offer, what a block is to do with it and the number of a
/// request as a queue's packet, or `None` for one whose address has no byte
/// on the wire, which [`keep_first`] removes.
pub(super) fn encode(offer: &Offer, kind: Kind, number: u32) -> Option<Timed> {
    let [a, b, c, d, e] = offer.profile.0;
    let address = offer.address.to_byte()?;
    Some(Timed {
        offset: number,
        words: [
            u32::from_le_bytes([a, b, c, d]),
            u32::from_le_bytes([e, offer.group, address, u8::from(offer.on)]),
            u32::from(offer.channels) | u32::from(offer.max_channels) << 16,
            kind.word(),
        ],
    })
}

/// Returns the offer that a queue's packet carries, what a block is to do
/// with it and its number, or `None` for one that [`encode`] didn't write.
pub(super) fn decode_kind(packet: &Timed) -> Option<(Offer, Kind, u32)> {
    let [.., kind] = packet.words;
    Some((decode(packet)?, Kind::of(kind), packet.offset))
}

/// Returns the offer that a queue's packet carries, or `None` for one that
/// [`encode`] didn't write.
pub(super) fn decode(packet: &Timed) -> Option<Offer> {
    let [first, second, third, _] = packet.words;
    let [a, b, c, d] = first.to_le_bytes();
    let [e, group, address, on] = second.to_le_bytes();
    Some(Offer {
        profile: ProfileId([a, b, c, d, e]),
        group,
        address: Address::from_byte(address)?,
        on: on != 0,
        channels: (third & 0xFFFF) as u16,
        max_channels: (third >> 16) as u16,
    })
}
