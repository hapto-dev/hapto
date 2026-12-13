//! MIDI-CI for a plugin that names an identity ([`Plugin::MIDI_CI`]) and
//! takes MIDI: the profiles that it offers, and the responder that replies
//! for it when the block's host passes it MIDI-CI's SysEx and sends its
//! replies on.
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
//!   the plugin's own MIDI, in room of their own. Under the shell's budget,
//!   it sends some of them and the blocks after it send the rest
//!   ([`CiQueues::send_replies`]).
//! - **Changes.** After the responder, the main thread reads the plugin's
//!   profiles again and pushes each offer that turned on or off, or changed
//!   its channels, to [`CiQueues::changes`]. The next block passes each to
//!   [`Processor::profile`](crate::Processor::profile) before `process`.
//!
//! A host with several MIDI ports, such as the standalone app with each of
//! the computer's devices, says the port of each packet ([`Ports`]). A take
//! gives each message the port of its first packet, and the inbox keeps it.
//! Each reply goes back to the port of the message that it replies to, and
//! each message to the broadcast MUID goes to every port ([`To::Every`]).
//! That includes the reports that the responder sends at the tick or before
//! a reply, such as a Profile Enabled Report. A host with one port leaves
//! every packet on port 0.
//!
//! A queue that is full drops what doesn't fit. When a packet doesn't fit
//! the inbox, the block drops the rest of its message too, and the main
//! thread's join drops the part that came through at the message's next
//! start, so the responder never reads a message with a packet missing. An
//! initiator that gets no reply can send its message again. A change that
//! doesn't fit waits on the main thread, which sends it again at the next
//! tick. A reply is never larger than [`MAX_SYSEX`], so one fits the empty
//! queue, but one that doesn't fit behind the replies that wait is lost.
//!
//! A block that took MIDI-CI, or whose replies haven't all gone out yet,
//! returns [`Status::Continue`], so a host that stops calling a plugin that
//! sleeps still sends the replies.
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
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use hapto_ci::{Address, Config, Device, Muid, Offer, ProfileChange, ProfileId, Responder};
use hapto_ump::{Event, EventList, SysEx7, SysExJoin};

use crate::boundary::queue::{Queue, Timed};
use crate::{Plugin, Status};

/// The packets that each queue of MIDI-CI SysEx holds, 6 bytes each, so
/// room for a message of [`MAX_SYSEX`] bytes and more. A block's MIDI out
/// keeps this much room for the replies when its shell sets no budget.
pub(super) const ROOM: usize = 1024;

/// The changes that wait for the next block.
pub(super) const CHANGES: usize = 256;

/// The largest SysEx that the responder announces and the largest reply
/// that it sends, with its `F0` and `F7`, which [`ROOM`]'s packets carry
/// whole.
const MAX_SYSEX: u32 = 4096;

/// The UMP groups that the responder replies on, from group 1. A plugin is
/// no UMP endpoint, so it declares no function block, and MIDI-CI then
/// treats one group as the function block.
const GROUPS: u8 = 1;

/// Where one of MIDI-CI's replies goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum To {
    /// The port that the message it replies to came in on.
    Port(u8),
    /// Every port, for a message to the broadcast MUID, such as a report.
    Every,
}

impl To {
    /// Returns the destination as the low half of the `offset` of a packet in
    /// a queue. A MIDI-CI packet in a queue has no frame, so the field is
    /// free, and a reply's packet keeps its high half for [`reply_offset`].
    fn offset(self) -> u32 {
        match self {
            To::Port(port) => u32::from(port),
            To::Every => u32::from(u16::MAX),
        }
    }

    /// Returns the destination that [`offset`](Self::offset) wrote in the low
    /// half of `offset`.
    fn from_offset(offset: u32) -> To {
        u8::try_from(offset & u32::from(u16::MAX)).map_or(To::Every, To::Port)
    }
}

/// Returns the `offset` of a reply's packet in the replies' queue: `to` in
/// the low half, as [`To::offset`] writes it, and in the high half `rest`,
/// how many packets of the reply are left from this one, itself included.
/// A reply of [`MAX_SYSEX`] bytes takes far fewer packets than the high half
/// holds.
fn reply_offset(to: To, rest: u32) -> u32 {
    to.offset() | rest.min(u32::from(u16::MAX)) << 16
}

/// Returns how many packets of its reply are left from the packet whose
/// `offset` [`reply_offset`] wrote, that packet included.
fn rest_of_reply(offset: u32) -> usize {
    usize::try_from(offset >> 16).unwrap_or(usize::MAX)
}

/// The port of each packet that a block reads, and the destination of each
/// reply that it sends, for a host with several MIDI ports. The lists have
/// room for a block from the start, so a block allocates nothing.
#[derive(Debug, Default)]
pub(crate) struct Ports {
    /// The port of each packet of the block's MIDI in, at the same index.
    pub(super) events: Vec<u8>,
    /// The port of each packet that waits from blocks of no frames.
    pub(super) waiting: Vec<u8>,
    /// The destination of each reply packet at the front of the block's MIDI
    /// out.
    pub(super) replies: Vec<To>,
}

impl Ports {
    /// Returns the lists, with room for `events` packets in and the replies'
    /// room out. Allocates.
    pub(super) fn with_room(events: usize) -> Ports {
        Ports {
            events: Vec::with_capacity(events),
            waiting: Vec::with_capacity(events),
            replies: Vec::with_capacity(ROOM),
        }
    }
}

/// Adds `count` of `port` to `ports`, as far as its room allows, so it never
/// allocates. Each list's room is that of the list that it runs beside.
pub(super) fn tag(ports: &mut Vec<u8>, port: u8, count: usize) {
    let room = ports.capacity().saturating_sub(ports.len());
    ports.extend(std::iter::repeat_n(port, count.min(room)));
}

/// The queues between the threads, which the engine keeps for a plugin that
/// names a MIDI-CI identity and takes MIDI.
pub(crate) struct CiQueues {
    /// Whether the plugin's shell may reply in-band, which the C interface's,
    /// the standalone exporter's and the Audio Units exporter's do.
    answers: bool,
    /// Whether the last block's host passed MIDI-CI's SysEx and sent the
    /// replies on, which the shell says for each block.
    in_band: AtomicBool,
    /// The most packets of replies that one block sends, from the shell's
    /// [`HostLink::MIDI_CI_REPLY_BUDGET`](super::HostLink::MIDI_CI_REPLY_BUDGET).
    budget: Option<NonZeroUsize>,
    pub(super) inbox: Queue<ROOM>,
    /// The packets of the replies, each reply's pushed whole. They go out at
    /// frame 0, so each packet's offset holds its destination and how many
    /// packets of its reply are left from it, itself included
    /// ([`reply_offset`]), for [`send_replies`](Self::send_replies) to read.
    pub(super) replies: Queue<ROOM>,
    pub(super) changes: Queue<CHANGES>,
    /// The packets that blocks have pushed to the inbox. Only the audio
    /// thread writes it.
    taken: AtomicU32,
    /// `taken` as the main thread read it before the drain whose replies it
    /// has pushed.
    answered: AtomicU32,
    /// The packets of the replies that the main thread has pushed.
    pushed: AtomicU32,
    /// The packets of the replies that blocks have sent. Only the audio
    /// thread writes it.
    sent: AtomicU32,
}

/// Returns whether plugin `P` takes part in MIDI-CI, which it does when it
/// names an identity and takes MIDI.
pub(crate) const fn takes_part_in_midi_ci<P: Plugin>() -> bool {
    P::MIDI_CI.is_some() && P::INFO.midi_input
}

impl CiQueues {
    /// Returns the queues of plugin `P`, or `None` when it takes no part in
    /// MIDI-CI. `answers` is whether its shell may reply in-band, and
    /// `budget` the most packets of replies that one block sends.
    pub(super) fn of<P: Plugin>(answers: bool, budget: Option<NonZeroUsize>) -> Option<CiQueues> {
        takes_part_in_midi_ci::<P>().then(|| CiQueues {
            answers,
            in_band: AtomicBool::new(false),
            budget,
            inbox: Queue::new(),
            replies: Queue::new(),
            changes: Queue::new(),
            taken: AtomicU32::new(0),
            answered: AtomicU32::new(0),
            pushed: AtomicU32::new(0),
            sent: AtomicU32::new(0),
        })
    }

    /// Returns whether the plugin's shell may reply in-band.
    pub(super) fn answers(&self) -> bool {
        self.answers
    }

    /// Returns the room that a block's MIDI out keeps for the replies, which
    /// is the most that one block sends, or 0 when the shell may not reply
    /// in-band.
    pub(super) fn reply_room(&self) -> usize {
        match self.budget {
            _ if !self.answers => 0,
            Some(budget) => budget.get().min(ROOM),
            None => ROOM,
        }
    }

    /// Sets whether this block's host passes MIDI-CI's SysEx and sends the
    /// replies on. Thread: audio.
    #[cfg_attr(
        not(any(feature = "cabi", feature = "standalone", hapto_au)),
        expect(
            dead_code,
            reason = "only the C interface, the standalone app and Audio Units set it"
        )
    )]
    pub(super) fn set_in_band(&self, on: bool) {
        self.in_band.store(on, Ordering::Relaxed);
    }

    /// Returns whether the engine replies in-band, as the last block's host
    /// allowed.
    pub(super) fn in_band(&self) -> bool {
        self.answers && self.in_band.load(Ordering::Relaxed)
    }

    /// Takes MIDI-CI out of `events` into the inbox, as [`take_ci`] says.
    /// `ports` holds the port of each packet of `events`, or nothing for a
    /// host with one port. Thread: audio.
    pub(super) fn take(&self, events: &mut EventList, ports: &[u8], taking: &mut Taking) {
        take_ci(events, ports, taking, &self.inbox, &self.taken);
    }

    /// Moves the replies that wait into `out` at frame 0, and their
    /// destinations into `to`, as far as its room allows, and returns how
    /// many packets they take. Thread: audio.
    ///
    /// With a budget, the block sends at most that many packets, and the
    /// rest wait for the next block:
    ///
    /// - A reply that doesn't fit what is left of the budget waits whole.
    ///   So no reply that fits the budget spans blocks, and the plugin's own
    ///   MIDI on the replies' group never lands inside one, which would end
    ///   it at a receiver that joins SysEx as [`SysExJoin`] does.
    /// - A block that starts with a reply longer than the budget, or with the
    ///   rest of one, sends as much of it as the budget allows, because a
    ///   SysEx7 message may span blocks.
    pub(super) fn send_replies(&self, out: &mut EventList, to: &mut Vec<To>) -> usize {
        let budget = self.budget.map_or(usize::MAX, NonZeroUsize::get);
        let mut count = 0_usize;
        to.clear();
        // Whether the next packet starts a reply, or the rest of one.
        let mut starts = true;
        self.replies.drain_while(
            |packet| {
                let left = budget.saturating_sub(count);
                let rest = rest_of_reply(packet.offset);
                let wanted = left > 0 && (count == 0 || !starts || rest <= left);
                if wanted {
                    count = count.saturating_add(1);
                    starts = rest <= 1;
                }
                wanted
            },
            |packet| {
                out.push(Event::new(0, packet.words));
                if to.len() < to.capacity() {
                    to.push(To::from_offset(packet.offset));
                }
            },
        );
        let sent = self.sent.load(Ordering::Relaxed);
        let added = u32::try_from(count).unwrap_or(u32::MAX);
        self.sent.store(sent.wrapping_add(added), Ordering::Relaxed);
        count
    }

    /// Returns `status`, or [`Status::Continue`] while MIDI-CI that a block
    /// took waits for the tick or its replies wait for a block. Thread:
    /// audio.
    pub(super) fn status(&self, status: Status) -> Status {
        // `answered` first: the main thread stores it after the pushes that
        // `pushed` counts, so a block that reads the new value also reads
        // the pushes.
        let answered = self.answered.load(Ordering::Acquire);
        let pushed = self.pushed.load(Ordering::Acquire);
        let waiting = answered != self.taken.load(Ordering::Relaxed)
            || pushed != self.sent.load(Ordering::Relaxed);
        if waiting { Status::Continue } else { status }
    }

    /// Drops the changes that wait for the next block, as an activation
    /// builds a new processor from the plugin's state. The replies stay, the
    /// rest of one that a block sent in part included, because they are for
    /// MIDI-CI's peers. The caller holds the audio slot, so no block drains
    /// the queue meanwhile.
    pub(super) fn clear_changes(&self) {
        self.changes.clear();
    }
}

impl std::fmt::Debug for CiQueues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CiQueues")
            .field("answers", &self.answers)
            .field("in_band", &self.in_band)
            .field("budget", &self.budget)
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
    /// The offers as the processor was last sent them.
    offers: Vec<Offer>,
    /// The offers as the plugin listed them at the last tick, before a
    /// change that didn't fit the queue was undone for the processor.
    listed: Vec<Offer>,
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
    /// The Reply to Discovery always announces Profile Configuration, even
    /// for a plugin that lists no profiles yet, because the announcement
    /// can't change without a new MUID, and a plugin may list profiles
    /// later, such as after it loads a patch.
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
                config.max_reply = Some(MAX_SYSEX);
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
        keep_first(&mut offers);
        CiMain {
            responder,
            join: SysExJoin::with_room(MAX_SYSEX as usize),
            drained: Vec::with_capacity(ROOM),
            reply: Vec::with_capacity(ROOM),
            fresh: Vec::with_capacity(offers.len()),
            listed: offers.clone(),
            offers,
        }
    }

    /// Returns the offers as the plugin listed them at the last tick, a
    /// change that didn't fit the processor's queue included.
    pub(super) fn listed(&self) -> &[Offer] {
        &self.listed
    }

    /// Replies to the MIDI-CI that came since the last tick, reports what
    /// the plugin's profiles did, and passes each change to the processor's
    /// queue. Thread: main.
    pub(super) fn tick<P: Plugin>(&mut self, plugin: &mut P, queues: &CiQueues) {
        let CiMain {
            responder,
            join,
            drained,
            reply,
            offers,
            listed,
            fresh,
        } = self;
        // Before the drain, so the drain holds every packet that it counts.
        let asked = queues.taken.load(Ordering::Acquire);
        drained.clear();
        // A block drops the rest of a message that lost a packet, so the
        // inbox holds no packet past a gap, and the drops need no count.
        let _ = queues.inbox.drain(|packet| drained.push(packet));
        let mut device = PluginDevice(plugin);
        if let Some(responder) = responder
            && queues.in_band()
        {
            for packet in drained.iter() {
                let joined = join.push(&Event::new(0, packet.words));
                if let Some(message) = joined.whole {
                    // A take gives every packet of a message its port, so
                    // the last packet's is the message's.
                    let to = To::from_offset(packet.offset);
                    let mut send = |group: u8, bytes: &[u8]| {
                        push_reply(queues, reply, group, bytes, destination(bytes, to));
                    };
                    responder.receive(message.group, message.data(), &mut device, &mut send);
                }
            }
            let mut send =
                |group: u8, bytes: &[u8]| push_reply(queues, reply, group, bytes, To::Every);
            responder.tick(&device, &mut send);
        }
        // After the replies' pushes, as `CiQueues::status` reads them.
        queues.answered.store(asked, Ordering::Release);
        fresh.clear();
        device.0.profiles(fresh);
        keep_first(fresh);
        listed.clone_from(fresh);
        pass_changes(offers, fresh, &queues.changes);
        std::mem::swap(offers, fresh);
    }
}

/// Removes each offer that has no address on the wire, such as a channel
/// past 16, and each one at a place that an earlier offer holds, as the
/// responder does, so the processor is sent the offers that MIDI-CI's peers
/// read.
fn keep_first(offers: &mut Vec<Offer>) {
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

/// Pushes to `changes` each offer in `fresh` that turned on or off, or
/// changed its channels while on, since `offers`, and an off for each one
/// that was on and left the list. A change that doesn't fit is undone in
/// `fresh`, which becomes what the processor was sent, so the next tick
/// sends it again.
fn pass_changes(offers: &[Offer], fresh: &mut Vec<Offer>, changes: &Queue<CHANGES>) {
    let mut index = 0_usize;
    while let Some(&now) = fresh.get(index) {
        let was = offers.iter().find(|was| same_place(was, &now)).copied();
        let changed = match was {
            Some(was) => was.on != now.on || (now.on && was.channels != now.channels),
            None => now.on,
        };
        if changed
            && !encode(&now).is_some_and(|packet| changes.push_whole(&[packet]))
            && let Some(slot) = fresh.get_mut(index)
        {
            *slot = was.unwrap_or(Offer { on: false, ..now });
        }
        index = index.saturating_add(1);
    }
    for gone in offers {
        let off = Offer { on: false, ..*gone };
        if gone.on
            && !fresh.iter().any(|now| same_place(gone, now))
            && !encode(&off).is_some_and(|packet| changes.push_whole(&[packet]))
        {
            fresh.push(*gone);
        }
    }
}

/// Pushes the reply `bytes` on `group` for `to` to the replies' queue as
/// SysEx7 packets, whole or not at all, building them in `packets`, and
/// counts them. Each packet's offset holds `to` and how many of the reply's
/// packets are left from it, itself included ([`reply_offset`]).
fn push_reply(queues: &CiQueues, packets: &mut Vec<Timed>, group: u8, bytes: &[u8], to: To) {
    packets.clear();
    SysEx7::packets(group, bytes, |words| {
        packets.push(Timed { offset: 0, words })
    });
    let length = u32::try_from(packets.len()).unwrap_or(u32::MAX);
    for (packet, rest) in packets.iter_mut().zip((1..=length).rev()) {
        packet.offset = reply_offset(to, rest);
    }
    // A reply always fits the empty queue, so it is lost only when the
    // replies before it, which the blocks may send a budget at a time, leave
    // too little room, or while no block runs. The initiator can send again.
    if queues.replies.push_whole(packets) {
        let count = u32::try_from(packets.len()).unwrap_or(u32::MAX);
        queues.pushed.fetch_add(count, Ordering::Release);
    }
}

/// Returns every port for a message to the broadcast MUID, and `to` for any
/// other.
///
/// MIDI-CI meant such a message for every device. The responder sends one
/// while it replies to a message from one port, such as the Profile Enabled
/// Report after a Set Profile On, or a report of the plugin's own change
/// that was waiting.
fn destination(bytes: &[u8], to: To) -> To {
    // `7E`, the Device ID, `0D`, the Sub-ID#2 and the version come first,
    // then the source MUID and the destination MUID, four bytes each.
    if bytes.get(9..13) == Some(&[0x7F; 4][..]) {
        To::Every
    } else {
        to
    }
}

/// Returns whether two offers are one profile at one place.
fn same_place(a: &Offer, b: &Offer) -> bool {
    a.profile == b.profile
        && a.address == b.address
        && (a.address == Address::FunctionBlock || a.group == b.group)
}

/// Returns an offer as a queue's packet, or `None` for one whose address has
/// no byte on the wire, which [`keep_first`] removes.
fn encode(offer: &Offer) -> Option<Timed> {
    let [a, b, c, d, e] = offer.profile.0;
    let address = offer.address.to_byte()?;
    Some(Timed {
        offset: 0,
        words: [
            u32::from_le_bytes([a, b, c, d]),
            u32::from_le_bytes([e, offer.group, address, u8::from(offer.on)]),
            u32::from(offer.channels) | u32::from(offer.max_channels) << 16,
            0,
        ],
    })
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

/// What [`take_ci`] keeps from one block to the next, one bit for each
/// group.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Taking {
    /// The groups whose MIDI-CI SysEx is under way.
    open: u16,
    /// The groups whose MIDI-CI SysEx ended early, because another message
    /// on the group cut it or a packet didn't fit the inbox. The rest of its
    /// packets are taken out of the block and dropped.
    skip: u16,
    /// The port of the message under way, its first packet's.
    port: u8,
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
#[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
pub(super) fn take_ci<const N: usize>(
    events: &mut EventList,
    ports: &[u8],
    taking: &mut Taking,
    inbox: &Queue<N>,
    taken: &AtomicU32,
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
            if !packet.form.ends() {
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

/// Returns 32 random bits for a MUID, hashed with the standard library's
/// hashing keys, which the system's randomness seeds once for each thread
/// and which change with each call.
fn random() -> u32 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(0x4D49_4449);
    let bits = hasher.finish();
    (bits ^ bits >> 32) as u32
}

#[cfg(test)]
mod tests;
