//! MIDI-CI for a plugin that names an identity ([`Plugin::MIDI_CI`]) and
//! takes MIDI: the profiles that it offers, and the responder that replies
//! for it when the block's host passes it MIDI-CI's SysEx and sends its
//! replies on.
//!
//! Four queues join the threads:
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
//!   ([`CiQueues::send_replies`]). A reply that doesn't fit the queue waits
//!   on the main thread ([`outbox`]) for a later tick.
//! - **Changes.** A block passes each Set Profile On or Off that it took for
//!   a profile that the plugin offers to
//!   [`Processor::profile`](crate::Processor::profile) at the request's
//!   frame ([`told`]). After the responder, the main thread reads the
//!   plugin's profiles again and pushes each offer that turned on or off,
//!   or changed its channels, to [`CiQueues::changes`], and the offer as it
//!   stands after each Set Profile On or Off that the responder read. The
//!   next block passes each before `process` when it differs from what the
//!   processor was told, so a change that the processor took at its frame
//!   doesn't reach it again, and one that the plugin refused is undone.
//! - **Reports.** The responder hands each MIDI Message Report that it
//!   accepts to [`CiQueues::reports`], for a plugin that declares kinds to
//!   report. A block writes the report whole after the replies, from
//!   [`Processor::report`](crate::Processor::report), or the NAK that
//!   refuses it, as the `report` module says. A report that doesn't fit
//!   waits for the next block.
//!
//! A host with several MIDI ports, such as the standalone app with each of
//! the computer's devices, says the port of each packet ([`Ports`]). A take
//! gives each message the port of its first packet, and the inbox keeps it.
//! The [`outbox`] says where each reply goes. A host with one port leaves
//! every packet on port 0.
//!
//! A queue that is full drops what doesn't fit. When a packet doesn't fit
//! the inbox, the block drops the rest of its message too, and the main
//! thread's join drops the part that came through at the message's next
//! start, so the responder never reads a message with a packet missing. An
//! initiator that gets no reply can send its message again. A change that
//! doesn't fit waits on the main thread, which sends it again at the next
//! tick. A reply is never larger than [`MAX_SYSEX`], so one fits the empty
//! queue, and a reply of Property Exchange that needs more comes in chunks
//! of that size. A reply that doesn't fit behind the replies in the queue
//! waits in the [`outbox`].
//!
//! A block that took MIDI-CI, or whose replies or reports haven't all gone
//! out yet, returns [`Status::Continue`], so a host that stops calling a
//! plugin that sleeps still sends them.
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
use std::time::Instant;

use hapto_ci::{
    Address, Body, Config, Device, Message, Muid, Offer, ProfileChange, ProfileId,
    PropertyExchange, ReportKinds, ReportRequest, Responder,
};
use hapto_ump::{Event, EventList, SysExJoin};

use crate::boundary::queue::{Queue, Timed};
use crate::{Plugin, PluginInfo, Processor, Status};

mod outbox;
mod report;
mod take;
mod told;

use outbox::Outbox;
pub(super) use report::ReportRoom;
use report::{Queued, Reports, send_reports};
pub(super) use take::Taking;
use take::{Found, take_ci};
pub(super) use told::Told;
use told::{Kind, names};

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
    /// The port that the last message from the reply's destination came in
    /// on, which for a reply is the message that it replies to.
    Port(u8),
    /// Every port, for a message to the broadcast MUID, such as a Profile
    /// Enabled Report, and for one to a MUID that hasn't been heard from.
    Every,
}

/// What a block's host takes out, as far as the engine knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum OutProtocol {
    /// Either protocol, as where the standalone app's outputs may take
    /// MIDI 1.0 or MIDI 2.0.
    Either = 0,
    /// MIDI 1.0, which the host downgrades the block's MIDI to.
    Midi1 = 1,
    /// MIDI 2.0.
    Midi2 = 2,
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
    /// The kinds that the plugin reports: those that it declares, or none
    /// where the shell turned reports off.
    report: ReportKinds,
    /// Whether the last block's host passed MIDI-CI's SysEx and sent the
    /// replies on, which the shell says for each block.
    in_band: AtomicBool,
    /// The most packets of replies that one block sends, which the shell's
    /// `HostLink::MIDI_CI_REPLY_BUDGET` sets.
    budget: Option<NonZeroUsize>,
    pub(super) inbox: Queue<ROOM>,
    /// The packets of the replies, each reply's pushed whole. They go out at
    /// frame 0, so each packet's offset holds its destination and how many
    /// packets of its reply are left from it, itself included
    /// ([`reply_offset`]), for [`send_replies`](Self::send_replies) to read.
    pub(super) replies: Queue<ROOM>,
    pub(super) changes: Queue<CHANGES>,
    /// The MIDI Message Reports that wait for a block.
    pub(super) reports: Reports,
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
    /// The responder's MUID as the main thread last set it, for a block to
    /// read a Set Profile On or Off for it, or [`NO_MUID`].
    muid: AtomicU32,
}

/// What [`CiQueues::muid`] holds before a responder has a MUID, which no MUID
/// is.
const NO_MUID: u32 = u32::MAX;

/// Returns whether plugin `P` takes part in MIDI-CI, which it does when it
/// names an identity and takes MIDI.
pub(crate) const fn takes_part_in_midi_ci<P: Plugin>() -> bool {
    P::MIDI_CI.is_some() && P::INFO.midi_input
}

impl CiQueues {
    /// Returns the queues of plugin `P`, or `None` when it takes no part in
    /// MIDI-CI. `answers` is whether its shell may reply in-band, `reports`
    /// whether it may send the plugin's MIDI Message Reports, and `budget`
    /// the most packets of replies and reports that one block sends.
    pub(super) fn of<P: Plugin>(
        answers: bool,
        reports: bool,
        budget: Option<NonZeroUsize>,
    ) -> Option<CiQueues> {
        takes_part_in_midi_ci::<P>().then(|| CiQueues {
            answers,
            report: if reports {
                P::MIDI_REPORT
            } else {
                ReportKinds::NONE
            },
            in_band: AtomicBool::new(false),
            budget,
            inbox: Queue::new(),
            replies: Queue::new(),
            changes: Queue::new(),
            reports: Reports::new(),
            taken: AtomicU32::new(0),
            answered: AtomicU32::new(0),
            pushed: AtomicU32::new(0),
            sent: AtomicU32::new(0),
            muid: AtomicU32::new(NO_MUID),
        })
    }

    /// Sets the responder's MUID, which a block reads a Set Profile On or Off
    /// for. Thread: main.
    fn set_muid(&self, muid: Muid) {
        self.muid.store(muid.value(), Ordering::Release);
    }

    /// Returns the responder's MUID as the main thread last set it.
    /// Thread: audio.
    pub(super) fn muid(&self) -> Option<Muid> {
        Muid::new(self.muid.load(Ordering::Acquire))
    }

    /// Returns whether the plugin's shell may reply in-band.
    pub(super) fn answers(&self) -> bool {
        self.answers
    }

    /// Returns the room that a block's MIDI out keeps for the replies and
    /// the reports, which is the most that one block sends, or 0 when the
    /// shell may not reply in-band.
    pub(super) fn reply_room(&self) -> usize {
        match self.budget {
            _ if !self.answers => 0,
            Some(budget) => budget.get().min(ROOM),
            None => ROOM,
        }
    }

    /// Returns whether replies that the main thread has pushed, or that wait
    /// in its outbox, haven't all gone out yet. Thread: audio.
    fn replies_waiting(&self) -> bool {
        self.pushed.load(Ordering::Acquire) != self.sent.load(Ordering::Relaxed)
    }

    /// Returns whether blocks send MIDI Message Reports for the plugin, which
    /// replies in-band and reports some kind, so that the block keeps the
    /// lists that a report needs.
    pub(super) fn sends_reports(&self) -> bool {
        self.answers && !self.report.intersection(ReportKinds::ALL).is_empty()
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

    /// Sets what this block's host takes out, which a report's room
    /// counts. Thread: audio.
    #[cfg_attr(
        not(feature = "cabi"),
        expect(dead_code, reason = "only the C interface's caller says it")
    )]
    pub(super) fn set_protocol(&self, protocol: OutProtocol) {
        self.reports.set_protocol(protocol);
    }

    /// Takes MIDI-CI out of `events` into the inbox, and each short message
    /// whole into `found`, as [`take_ci`] says. `ports` holds the port of
    /// each packet of `events`, or nothing for a host with one port.
    /// Thread: audio.
    pub(super) fn take(
        &self,
        events: &mut EventList,
        ports: &[u8],
        taking: &mut Taking,
        found: &mut Vec<Found>,
    ) {
        take_ci(events, ports, taking, &self.inbox, &self.taken, found);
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
    /// took waits for the tick, or its replies or reports wait for a block.
    /// Thread: audio.
    pub(super) fn status(&self, status: Status) -> Status {
        // `answered` first: the main thread stores it after the pushes that
        // `pushed` counts, so a block that reads the new value also reads
        // the pushes.
        let answered = self.answered.load(Ordering::Acquire);
        let pushed = self.pushed.load(Ordering::Acquire);
        let waiting = answered != self.taken.load(Ordering::Relaxed)
            || pushed != self.sent.load(Ordering::Relaxed)
            || self.reports.waiting();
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
    outbox: Outbox,
    /// When the responder's clock started, for Property Exchange's
    /// timeouts.
    started: Instant,
    /// The reports that wait for a block, which a later Invalidate MUID
    /// cancels.
    queued: Vec<Queued>,
    /// The profile, address and group of each Set Profile On or Off that
    /// the responder read in a tick, whose offer the tick then passes as it
    /// stands.
    requests: Vec<(ProfileId, Address, u8)>,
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
                config.property_exchange = Some(property_exchange(&P::INFO));
                config.report = queues.report;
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
        if let Some(responder) = &responder {
            queues.set_muid(responder.muid());
        }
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
            outbox: Outbox::default(),
            started: Instant::now(),
            queued: Vec::with_capacity(report::REPORTS),
            requests: Vec::new(),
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
            outbox,
            started,
            queued,
            requests,
        } = self;
        requests.clear();
        // Before the drain, so the drain holds every packet that it counts.
        let asked = queues.taken.load(Ordering::Acquire);
        drained.clear();
        // A block drops the rest of a message that lost a packet, so the
        // inbox holds no packet past a gap, and the drops need no count.
        let _ = queues.inbox.drain(|packet| drained.push(packet));
        let mut device = PluginDevice {
            plugin,
            queues,
            to: To::Port(0),
            queued,
        };
        if let Some(responder) = responder
            && queues.in_band()
        {
            outbox.flush(queues);
            responder.set_time(started.elapsed());
            for packet in drained.iter() {
                let joined = join.push(&Event::new(0, packet.words));
                if let Some(message) = joined.whole {
                    // A take gives every packet of a message its port, so
                    // the last packet's is the message's.
                    let to = To::from_offset(packet.offset);
                    outbox.heard(message.data(), to);
                    device.to = to;
                    if let Some(place) =
                        set_profile(message.group, message.data(), responder.muid())
                    {
                        requests.push(place);
                    }
                    let mut send = |group: u8, bytes: &[u8]| {
                        outbox.send(queues, reply, group, bytes, to);
                    };
                    responder.receive(message.group, message.data(), &mut device, &mut send);
                    // A report that waits from a MUID that the responder no
                    // longer has, or to one that an Invalidate MUID named,
                    // goes out no more.
                    let invalidated = invalidated(message.group, message.data());
                    let queued = &mut *device.queued;
                    queues.reports.cancel(queued, responder.muid(), invalidated);
                }
            }
            let mut send =
                |group: u8, bytes: &[u8]| outbox.send(queues, reply, group, bytes, To::Every);
            responder.tick(&device, &mut send);
            queues.set_muid(responder.muid());
        }
        // After the replies' pushes, as `CiQueues::status` reads them.
        queues.answered.store(asked, Ordering::Release);
        fresh.clear();
        device.plugin.profiles(fresh);
        keep_first(fresh);
        listed.clone_from(fresh);
        pass_changes(offers, fresh, &queues.changes);
        pass_requests(requests, offers, fresh, &queues.changes);
        std::mem::swap(offers, fresh);
    }
}

/// Returns the profile, address and group of a Set Profile On or Off in
/// `sysex` on `group` for the responder whose MUID is `muid`, which it would
/// read, or `None` for any other message.
fn set_profile(group: u8, sysex: &[u8], muid: Muid) -> Option<(ProfileId, Address, u8)> {
    let message = Message::read(group, sysex).ok()?;
    if message.destination != muid || message.source.is_broadcast() || message.source == muid {
        return None;
    }
    match message.body {
        Body::SetProfileOn { profile, .. } | Body::SetProfileOff { profile } => {
            Some((profile, message.address, message.group))
        }
        _ => None,
    }
}

/// Pushes to `changes` the offer that each of `requests` names as it now
/// stands in `fresh`, or as gone when only `offers` held it, so a block
/// undoes a change that it passed at its frame and the plugin refused. A
/// block passes on only what differs from what the processor was told, so
/// one that the processor has already is no change to it.
fn pass_requests(
    requests: &[(ProfileId, Address, u8)],
    offers: &[Offer],
    fresh: &[Offer],
    changes: &Queue<CHANGES>,
) {
    for &(profile, address, group) in requests {
        let named = |offer: &&Offer| names(offer, address, group, profile);
        let packet = match (fresh.iter().find(named), offers.iter().find(named)) {
            (Some(now), _) => encode(now, Kind::State),
            (None, Some(gone)) => encode(&Offer { on: false, ..*gone }, Kind::Gone),
            (None, None) => None,
        };
        if let Some(packet) = packet {
            // A packet that doesn't fit is lost, and the processor keeps
            // what it took at the request's frame until the profile's next
            // change. The queue holds far more packets than a tick's
            // requests.
            let _fits = changes.push_whole(&[packet]);
        }
    }
}

/// Removes each offer that has no address on the wire, such as a channel
/// past 16, and each one at a place that an earlier offer holds, as the
/// responder does, so the processor is sent the offers that MIDI-CI's peers
/// read.
pub(super) fn keep_first(offers: &mut Vec<Offer>) {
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
/// changed its channels while on, since `offers`, each one that is new or
/// changed otherwise as listed, and each one that left the list as gone. A
/// change that doesn't fit is undone in `fresh`, which becomes what the
/// processor was sent, so the next tick sends it again, and so is the
/// removal of one that was on.
fn pass_changes(offers: &[Offer], fresh: &mut Vec<Offer>, changes: &Queue<CHANGES>) {
    let mut index = 0_usize;
    while let Some(&now) = fresh.get(index) {
        let was = offers.iter().find(|was| same_place(was, &now)).copied();
        let changed = match was {
            Some(was) => was.on != now.on || (now.on && was.channels != now.channels),
            None => now.on,
        };
        if changed {
            if !encode(&now, Kind::State).is_some_and(|packet| changes.push_whole(&[packet]))
                && let Some(slot) = fresh.get_mut(index)
            {
                *slot = was.unwrap_or(Offer { on: false, ..now });
            }
        } else if was != Some(now) {
            // Only so a block knows of the offer, which a Set Profile On may
            // then name. One that doesn't fit is read again at the offer's
            // next change.
            let _fits =
                encode(&now, Kind::Listed).is_some_and(|packet| changes.push_whole(&[packet]));
        }
        index = index.saturating_add(1);
    }
    for gone in offers {
        let off = Offer { on: false, ..*gone };
        if !fresh.iter().any(|now| same_place(gone, now))
            && !encode(&off, Kind::Gone).is_some_and(|packet| changes.push_whole(&[packet]))
            && gone.on
        {
            fresh.push(*gone);
        }
    }
}

/// Returns what a plugin's `DeviceInfo` names: its vendor as the
/// manufacturer, its name as both the family and the model, and its
/// version. `DeviceInfo` has no empty name, so an empty vendor gives way to
/// the name, and an empty name to "Unnamed".
fn property_exchange(info: &PluginInfo) -> PropertyExchange {
    let or = |text: &'static str, instead: &'static str| {
        if text.is_empty() { instead } else { text }
    };
    let model = or(info.name, "Unnamed");
    let version = or(info.version, "0.0.0");
    PropertyExchange::new(or(info.vendor, model), model, model, version)
}

/// Returns whether two offers are one profile at one place.
fn same_place(a: &Offer, b: &Offer) -> bool {
    a.profile == b.profile
        && a.address == b.address
        && (a.address == Address::FunctionBlock || a.group == b.group)
}

/// Returns an offer and what the processor is to do with it as a queue's
/// packet, or `None` for one whose address has no byte on the wire, which
/// [`keep_first`] removes.
fn encode(offer: &Offer, kind: Kind) -> Option<Timed> {
    let [a, b, c, d, e] = offer.profile.0;
    let address = offer.address.to_byte()?;
    Some(Timed {
        offset: 0,
        words: [
            u32::from_le_bytes([a, b, c, d]),
            u32::from_le_bytes([e, offer.group, address, u8::from(offer.on)]),
            u32::from(offer.channels) | u32::from(offer.max_channels) << 16,
            kind.word(),
        ],
    })
}

/// Returns the offer that a queue's packet carries and what the processor
/// is to do with it, or `None` for one that [`encode`] didn't write.
fn decode_kind(packet: &Timed) -> Option<(Offer, Kind)> {
    let [.., kind] = packet.words;
    Some((decode(packet)?, Kind::of(kind)))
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

/// Returns the MUID that `sysex` invalidates, if it's an Invalidate MUID.
fn invalidated(group: u8, sysex: &[u8]) -> Option<Muid> {
    match Message::read(group, sysex).ok()?.body {
        Body::InvalidateMuid { target } => Some(target),
        _ => None,
    }
}

/// A plugin as the responder's device, with the queue that its reports wait
/// in.
struct PluginDevice<'p, P> {
    plugin: &'p mut P,
    queues: &'p CiQueues,
    /// Where the replies to the message that the responder reads go.
    to: To,
    /// The reports that wait for a block.
    queued: &'p mut Vec<Queued>,
}

impl<P: Plugin> Device for PluginDevice<'_, P> {
    fn offers(&self, offers: &mut Vec<Offer>) {
        self.plugin.profiles(offers);
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.plugin.set_profile(change);
    }

    fn details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        self.plugin.profile_details(offer, target, reply)
    }

    fn profile_data(&mut self, offer: &Offer, data: &[u8], from: Muid, reply: &mut Vec<u8>) {
        self.plugin.profile_data(offer, data, from, reply);
    }

    /// Queues the report for a block, which sends it to the port that
    /// asked, or returns `false` when the queue is full.
    fn report(&mut self, request: &ReportRequest) -> bool {
        let To::Port(port) = self.to else {
            return false;
        };
        self.queues.reports.push(request, port, self.queued)
    }
}

/// The lists that a block uses for MIDI-CI before `process`.
pub(super) struct CiLists<'a> {
    /// The destination of each reply and report packet.
    pub(super) to: &'a mut Vec<To>,
    pub(super) changes: &'a mut Vec<Timed>,
    pub(super) reports: Option<&'a mut ReportRoom>,
    /// The offers as the processor was told of them, and the block's Set
    /// Profile On and Off.
    pub(super) told: &'a mut Told,
}

/// Sends the replies at frame 0 of `out` and passes the profiles' changes
/// to `processor` where they differ from what it was told, then sends the
/// reports, reads the block's Set Profile On and Off for their frames
/// ([`Told::read`]), and returns how many packets the replies and the
/// reports took. Only the changes go to a block whose host doesn't reply
/// in-band. Thread: audio.
pub(super) fn before_process<R: Processor>(
    ci: &CiQueues,
    in_band: bool,
    processor: &mut R,
    out: &mut EventList,
    lists: CiLists<'_>,
) -> usize {
    let CiLists {
        to,
        changes,
        reports,
        told,
    } = lists;
    // The replies go out at frame 0, ahead of the processor's own MIDI.
    let mut replies = if in_band { ci.send_replies(out, to) } else { 0 };
    // Drained in full before the first call to `Processor::profile`, so a
    // panic in the processor still leaves the queue empty.
    changes.clear();
    ci.changes.drain(|packet| changes.push(packet));
    for (offer, kind) in changes.iter().filter_map(decode_kind) {
        if let Some(offer) = told.pass(offer, kind) {
            processor.profile(&offer);
        }
    }
    // After the tick's changes, which a Set Profile in this block follows.
    told.read(if in_band { ci.muid() } else { None });
    // After the changes, so a report holds the state that the block starts
    // from, and ahead of the processor's own MIDI. A report waits while any
    // reply does, so it never overtakes one, nor starts inside a reply that
    // a budget sends over several blocks.
    if let Some(room) = reports
        && in_band
        && !ci.replies_waiting()
    {
        let limit = ci.reply_room();
        let taken = send_reports(&ci.reports, room, &*processor, out, to, replies, limit);
        replies = replies.saturating_add(taken);
    }
    replies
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
