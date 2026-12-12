//! MIDI-CI for a plugin that names an identity ([`Plugin::MIDI_CI`]) and
//! takes MIDI: the profiles that it offers, and the responder that replies
//! for it in a format whose host passes it SysEx.
//!
//! Three queues join the threads:
//!
//! - **In.** The audio thread takes each MIDI-CI SysEx on the group that the
//!   responder replies on out of the block, before learn and the processor
//!   read it, and pushes its packets to [`CiQueues::inbox`] unread
//!   ([`take_ci`]).
//! - **Replies.** The main thread joins the packets at the tick, passes each
//!   message to the responder, and pushes each reply whole to
//!   [`CiQueues::replies`]. The next block sends them at frame 0, ahead of
//!   the plugin's own MIDI.
//! - **Changes.** After the responder, the main thread reads the plugin's
//!   profiles again and pushes each offer that turned on or off, or changed
//!   its channels, to [`CiQueues::changes`]. The next block hands each to
//!   [`Processor::profile`](crate::Processor::profile) before `process`.
//!
//! A queue that is full drops what doesn't fit. A dropped packet of a
//! message on its way in drops that drain's messages, and the initiator
//! sends them again when it hears nothing. A reply that doesn't fit is
//! dropped whole, as is a change, which the plugin's next change of that
//! profile corrects.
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

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use hapto_ci::{Address, Config, Device, Muid, Offer, ProfileChange, ProfileId, Responder};
use hapto_ump::{Event, EventList, SysEx7, SysExJoin};

use crate::Plugin;
use crate::boundary::queue::{Queue, Timed};

/// The packets that each queue of MIDI-CI SysEx holds, 6 bytes each, so
/// room for a message of [`MAX_SYSEX`] bytes and more.
const ROOM: usize = 1024;

/// The changes that wait for the next block.
pub(super) const CHANGES: usize = 256;

/// The largest SysEx that the responder announces, with its `F0` and `F7`,
/// which [`ROOM`]'s packets carry whole.
const MAX_SYSEX: u32 = 4096;

/// The UMP groups that the responder replies on, from group 1. A plugin is
/// no UMP endpoint, so it declares no function block, and MIDI-CI then
/// treats one group as the function block.
const GROUPS: u8 = 1;

/// The queues between the threads, which the engine keeps for a plugin that
/// names a MIDI-CI identity and takes MIDI.
pub(crate) struct CiQueues {
    /// Whether the responder replies in-band, for a shell whose host passes
    /// the plugin SysEx and sends what it sends back.
    answers: bool,
    pub(super) inbox: Queue<ROOM>,
    pub(super) replies: Queue<ROOM>,
    pub(super) changes: Queue<CHANGES>,
}

impl CiQueues {
    /// Returns the queues of plugin `P`, or `None` when it names no identity
    /// or takes no MIDI. `answers` is whether its shell replies in-band.
    pub(super) fn of<P: Plugin>(answers: bool) -> Option<CiQueues> {
        (P::MIDI_CI.is_some() && P::INFO.midi_input).then(|| CiQueues {
            answers,
            inbox: Queue::new(),
            replies: Queue::new(),
            changes: Queue::new(),
        })
    }

    /// Whether the responder replies in-band, so the block makes room for
    /// its replies.
    pub(super) fn answers(&self) -> bool {
        self.answers
    }

    /// Drops what waits for the processor, as an activation builds a new one
    /// from the plugin's state. The caller holds the audio slot, so no block
    /// drains them meanwhile.
    pub(super) fn clear(&self) {
        self.replies.clear();
        self.changes.clear();
    }
}

impl std::fmt::Debug for CiQueues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CiQueues")
            .field("answers", &self.answers)
            .finish_non_exhaustive()
    }
}

/// What the main thread keeps for MIDI-CI.
pub(crate) struct CiMain {
    /// `None` for a shell that doesn't reply in-band.
    responder: Option<Responder>,
    join: SysExJoin,
    /// The packets of one drain of the inbox.
    drained: Vec<Timed>,
    /// The packets of one reply.
    reply: Vec<Timed>,
    /// The offers as the processor last heard of them.
    offers: Vec<Offer>,
    /// The room that each tick reads the offers into.
    fresh: Vec<Offer>,
}

impl std::fmt::Debug for CiMain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CiMain")
            .field("responder", &self.responder.as_ref().map(Responder::muid))
            .field("offers", &self.offers)
            .finish_non_exhaustive()
    }
}

impl CiMain {
    /// Returns the main thread's state for `plugin`, whose queues are
    /// `queues`, with the offers that it lists at creation.
    ///
    /// # Panics
    ///
    /// When the plugin's identity is one that the wire can't carry, such as a
    /// family past 14 bits, which `midi_ci!` refuses while compiling.
    #[expect(
        clippy::panic,
        reason = "an identity that the wire can't carry is a mistake in the plugin's source, which the engine's build refuses as it refuses its other declarations"
    )]
    pub(super) fn new<P: Plugin>(plugin: &P, queues: &CiQueues) -> CiMain {
        let responder = match P::MIDI_CI {
            Some(identity) if queues.answers => {
                let mut config = Config::new(identity);
                config.max_sysex = MAX_SYSEX;
                config.groups = GROUPS;
                Some(Responder::new(config, random()).unwrap_or_else(|error| {
                    panic!(
                        "{}: MIDI-CI refuses the plugin's identity, {error}: check its `midi-ci` \
                         key",
                        P::INFO.name
                    )
                }))
            }
            _ => None,
        };
        let mut offers = Vec::new();
        plugin.profiles(&mut offers);
        CiMain {
            responder,
            join: SysExJoin::with_room(MAX_SYSEX as usize),
            drained: Vec::with_capacity(ROOM),
            reply: Vec::with_capacity(ROOM),
            fresh: Vec::with_capacity(offers.len()),
            offers,
        }
    }

    /// Replies to the MIDI-CI that came since the last tick, reports what
    /// the plugin's profiles did, and passes each change to the processor's
    /// queue. Main thread.
    pub(super) fn tick<P: Plugin>(&mut self, plugin: &mut P, queues: &CiQueues) {
        let CiMain {
            responder,
            join,
            drained,
            reply,
            offers,
            fresh,
        } = self;
        drained.clear();
        let dropped = queues.inbox.drain(|packet| drained.push(packet));
        if dropped > 0 {
            // A message lost a packet somewhere in this drain, and none says
            // which, so none of them is read.
            join.reset();
            drained.clear();
        }
        let mut device = PluginDevice(plugin);
        let mut send = |group: u8, bytes: &[u8]| push_reply(&queues.replies, reply, group, bytes);
        if let Some(responder) = responder {
            for packet in drained.iter() {
                let joined = join.push(&Event::new(0, packet.words));
                if let Some(message) = joined.whole {
                    responder.receive(message.group, message.data(), &mut device, &mut send);
                }
            }
            responder.tick(&device, &mut send);
        }
        fresh.clear();
        device.0.profiles(fresh);
        for now in fresh.iter() {
            let was = offers.iter().find(|was| same_place(was, now));
            let changed = match was {
                Some(was) => was.on != now.on || (now.on && was.channels != now.channels),
                None => now.on,
            };
            if changed {
                queues.changes.push(encode(now));
            }
        }
        for gone in offers.iter() {
            if gone.on && !fresh.iter().any(|now| same_place(gone, now)) {
                queues.changes.push(encode(&Offer { on: false, ..*gone }));
            }
        }
        std::mem::swap(offers, fresh);
    }
}

/// Pushes the reply `bytes` on `group` to `replies` as SysEx7 packets, whole
/// or not at all, building them in `packets`.
fn push_reply(replies: &Queue<ROOM>, packets: &mut Vec<Timed>, group: u8, bytes: &[u8]) {
    packets.clear();
    SysEx7::packets(group, bytes, |words| {
        packets.push(Timed { offset: 0, words })
    });
    // A reply that doesn't fit is lost, and the initiator asks again.
    let _ = replies.push_whole(packets);
}

/// Whether two offers are one profile at one place.
fn same_place(a: &Offer, b: &Offer) -> bool {
    a.profile == b.profile
        && a.address == b.address
        && (a.address == Address::FunctionBlock || a.group == b.group)
}

/// Returns an offer as a queue's packet.
fn encode(offer: &Offer) -> Timed {
    let [a, b, c, d, e] = offer.profile.0;
    let address = offer.address.to_byte().unwrap_or(0x7F);
    Timed {
        offset: 0,
        words: [
            u32::from_le_bytes([a, b, c, d]),
            u32::from_le_bytes([e, offer.group, address, u8::from(offer.on)]),
            u32::from(offer.channels) | u32::from(offer.max_channels) << 16,
            0,
        ],
    }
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

/// Moves each MIDI-CI SysEx on the groups that the responder replies on out
/// of `events`, and pushes its packets to `inbox` unread. Audio thread.
///
/// A SysEx is MIDI-CI when its first packet starts with `7E`, a Device ID
/// and `0D`, which a first packet of three bytes or more shows. `open` holds
/// a bit for each group whose MIDI-CI SysEx is under way, across blocks. A
/// packet that isn't SysEx ends one on its group, as it ends any SysEx.
#[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
pub(super) fn take_ci(events: &mut EventList, open: &mut u16, inbox: &Queue<ROOM>) {
    events.retain(|event| {
        let group = event.group();
        if group >= GROUPS || !event.message_type().has_group() {
            return true;
        }
        let bit = 1_u16 << group;
        let Some(packet) = event.sysex7() else {
            if !event.is_real_time() {
                *open &= !bit;
            }
            return true;
        };
        let ci = if packet.form.begins() {
            let starts = matches!(packet.data(), [0x7E, _, 0x0D, ..]);
            if starts && !packet.form.ends() {
                *open |= bit;
            } else {
                *open &= !bit;
            }
            starts
        } else {
            let under_way = *open & bit != 0;
            if packet.form.ends() {
                *open &= !bit;
            }
            under_way
        };
        if ci {
            inbox.push(Timed {
                offset: 0,
                words: event.words,
            });
        }
        !ci
    });
}

/// A plugin as the responder's device.
struct PluginDevice<'p, P>(&'p mut P);

impl<P: Plugin> Device for PluginDevice<'_, P> {
    fn offers(&self, offers: &mut Vec<Offer>) {
        self.0.profiles(offers);
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.0.set_profile(change);
    }

    fn details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        self.0.profile_details(offer, target, reply)
    }

    fn profile_data(&mut self, offer: &Offer, data: &[u8], from: Muid, reply: &mut Vec<u8>) {
        self.0.profile_data(offer, data, from, reply);
    }
}

/// Returns 32 random bits for a MUID, from the standard library's hashing
/// keys, which the system's randomness seeds for each process and which
/// change from one instance to the next.
fn random() -> u32 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(0x4D49_4449);
    let bits = hasher.finish();
    (bits ^ bits >> 32) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use hapto_ci::ProfileId;

    #[test]
    fn an_offer_goes_through_a_queue_s_packet_unchanged() {
        let mpe = ProfileId::standard(0x31, 0x00, 0x01, 0x01);
        for offer in [
            Offer {
                channels: 300,
                max_channels: 0x3FFF,
                ..Offer::channel(mpe, 3, 15, true)
            },
            Offer::group(mpe, 15, false),
            Offer::function_block(mpe, true),
        ] {
            assert_eq!(decode(&encode(&offer)), Some(offer));
        }
    }

    #[test]
    fn random_bits_differ_from_one_call_to_the_next() {
        let draws: Vec<u32> = (0..8).map(|_| random()).collect();
        assert!(draws.windows(2).any(|pair| pair[0] != pair[1]));
    }
}
