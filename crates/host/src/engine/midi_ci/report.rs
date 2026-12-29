//! The MIDI Message Reports that a block sends for the processor.
//!
//! The main thread pushes each report that the responder accepts to
//! [`Reports`]' queue as one packet ([`encode`]), with the port that the
//! inquiry came on and a sequence number. A block takes them in order
//! ([`send_reports`]). For each, it calls [`Processor::report`] into a list
//! of its own, unless the report asks for no data, and sends the report
//! whole: the beginning, the processor's messages in MIDI-CI's order with a
//! note-off after each note-on, and the end. It sends them at frame 0 after
//! the block's replies and ahead of the plugin's own MIDI, so nothing else
//! lands between the beginning and the end, and each packet goes to the
//! port that asked.
//!
//! A report shares the replies' room, which is [`ROOM`], or the shell's
//! budget where it sets a smaller one
//! ([`CiQueues::reply_room`](super::CiQueues::reply_room)), and waits while
//! any reply waits. A message counts as many packets
//! as it takes for the block's host: as MIDI 1.0 after the downgrade for a
//! host that takes MIDI 1.0, as MIDI 2.0 for one that takes MIDI 2.0, and
//! the larger of the two where the engine doesn't know ([`OutProtocol`]). A
//! report larger than the room, or whose processor kept more than the list
//! holds, gets a NAK that ends it. A report that doesn't fit beside the
//! block's other replies stays first in the queue, with those after it, for
//! the next block, and so does a NAK that doesn't fit. So every report gets
//! its report or a NAK, in the order asked.
//!
//! The main thread cancels a queued report whose MUIDs an Invalidate MUID or
//! a collision has made stale ([`Reports::cancel`]), and a block drops it
//! with no reply, because neither MUID may take part in a transaction any
//! longer.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use hapto_ci::{Address, Message, Muid, ReportKinds, ReportRequest, nak};
use hapto_ump::{Attribute, ChannelMessage, ChannelVoice, Downgrade, Event, EventList, SysEx7};

use super::{OutProtocol, ROOM, To};
use crate::boundary::queue::{Queue, Timed};
use crate::report::{ASSIGNABLE_RANK, Place, REGISTERED_RANK, place};
use crate::{MidiReport, Processor};

/// The reports that wait for a block. The main thread refuses another with
/// a NAK while this many wait.
pub(super) const REPORTS: usize = 16;

/// The bits of a report's sequence number that its packet and
/// [`Reports::cancelled`] carry, which tell apart every report that waits.
const SEQUENCE: u32 = REPORTS as u32 - 1;

// The mask keeps the sequence number modulo `REPORTS`, and a `u32` has a bit
// for each.
const _: () = assert!(REPORTS.is_power_of_two() && REPORTS <= 32);

/// The bits of a sort key that hold a message's place in the processor's
/// list, so messages of one place keep the order sent.
const INDEX_BITS: u32 = 10;

// Every place in the list has a number in the key.
const _: () = assert!(ROOM <= 1 << INDEX_BITS);

/// The velocity of a note-off that a report sends, MIDI 1.0's 64 upgraded,
/// which a receiver without release velocity expects.
const RELEASE: u16 = 0x8000;

/// The room for the longest message that frames a report, a NAK of MIDI-CI
/// version 2 with no text, which is 23 bytes.
const LONGEST_FRAME: usize = 32;

/// The per-note kinds that MIDI 1.0 has no message for, which a report to a
/// host that takes MIDI 1.0 leaves out.
const PER_NOTE: ReportKinds = ReportKinds::NOTE_PITCH_BEND
    .union(ReportKinds::NOTE_REGISTERED)
    .union(ReportKinds::NOTE_ASSIGNABLE);

/// The MIDI Message Reports between the threads, and the protocol of the
/// block's host, for a plugin with a MIDI-CI identity that takes MIDI.
pub(crate) struct Reports {
    queue: Queue<REPORTS>,
    /// The reports that the main thread has queued. Only the main thread
    /// writes it.
    asked: AtomicU32,
    /// The reports that blocks have answered, with the report or a NAK, or
    /// dropped as cancelled. Only the audio thread writes it.
    answered: AtomicU32,
    /// A bit for each queued report that the main thread cancelled, at its
    /// sequence number modulo [`REPORTS`].
    cancelled: AtomicU32,
    /// What the last block's host takes out, an [`OutProtocol`].
    protocol: AtomicU8,
}

/// A report that the main thread has queued, which it may cancel until a
/// block has answered it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Queued {
    seq: u32,
    responder: Muid,
    initiator: Muid,
}

impl Reports {
    /// Returns an empty queue. Allocates.
    pub(super) fn new() -> Reports {
        Reports {
            queue: Queue::new(),
            asked: AtomicU32::new(0),
            answered: AtomicU32::new(0),
            cancelled: AtomicU32::new(0),
            protocol: AtomicU8::new(OutProtocol::Either as u8),
        }
    }

    /// Queues `request` from `port` for the next block and notes it in
    /// `queued`, or returns `false` when [`REPORTS`] wait. Thread: main.
    pub(super) fn push(&self, request: &ReportRequest, port: u8, queued: &mut Vec<Queued>) -> bool {
        let seq = self.asked.load(Ordering::Relaxed);
        let Some(packet) = encode(request, port, seq) else {
            return false;
        };
        // The report that held this bit has left the queue, as the queue
        // had room.
        queued.retain(|old| bit(old.seq) != bit(seq));
        self.cancelled.fetch_and(!bit(seq), Ordering::Relaxed);
        if !self.queue.push_whole(&[packet]) {
            return false;
        }
        self.asked.store(seq.wrapping_add(1), Ordering::Release);
        queued.push(Queued {
            seq,
            responder: request.responder,
            initiator: request.initiator,
        });
        true
    }

    /// Cancels each queued report in `queued` that isn't from `responder`,
    /// the responder's MUID now, or that goes to `invalidated`, an
    /// initiator's MUID that an Invalidate MUID named, and forgets those
    /// that blocks have answered. Thread: main.
    pub(super) fn cancel(
        &self,
        queued: &mut Vec<Queued>,
        responder: Muid,
        invalidated: Option<Muid>,
    ) {
        let answered = self.answered.load(Ordering::Acquire);
        queued.retain(|report| {
            let waiting = report.seq.wrapping_sub(answered) <= SEQUENCE;
            let stale = report.responder != responder || Some(report.initiator) == invalidated;
            if waiting && stale {
                self.cancelled.fetch_or(bit(report.seq), Ordering::Release);
            }
            waiting && !stale
        });
    }

    /// Returns whether a report waits for a block. Thread: audio.
    pub(super) fn waiting(&self) -> bool {
        self.asked.load(Ordering::Acquire) != self.answered.load(Ordering::Relaxed)
    }

    /// Sets what this block's host takes out. Thread: audio.
    #[cfg_attr(
        not(any(
            feature = "cabi",
            all(feature = "vst3", any(test, feature = "test-host"))
        )),
        expect(
            dead_code,
            reason = "only the C interface's caller and VST3's test host say it"
        )
    )]
    pub(super) fn set_protocol(&self, protocol: OutProtocol) {
        self.protocol.store(protocol as u8, Ordering::Relaxed);
    }

    /// Returns what the last block's host takes out.
    fn protocol(&self) -> OutProtocol {
        match self.protocol.load(Ordering::Relaxed) {
            1 => OutProtocol::Midi1,
            2 => OutProtocol::Midi2,
            _ => OutProtocol::Either,
        }
    }
}

/// Returns the bit of `cancelled` that the report numbered `seq` holds.
fn bit(seq: u32) -> u32 {
    1_u32.checked_shl(seq & SEQUENCE).unwrap_or(0)
}

/// What the audio thread keeps to send reports, for a plugin that declares
/// kinds to report. Each list has its room from the start, so a block
/// allocates nothing.
#[derive(Debug)]
pub(crate) struct ReportRoom {
    /// What the processor sent for one report and the report kept.
    written: EventList,
    /// The order to send them in, a sort key for each.
    order: Vec<u32>,
}

impl ReportRoom {
    /// Returns the lists, each with its room. Allocates.
    pub(crate) fn new() -> ReportRoom {
        ReportRoom {
            written: EventList::with_capacity(ROOM),
            order: Vec::with_capacity(ROOM),
        }
    }
}

/// Returns `request` as a queue's packet, with `port`, the port that its
/// inquiry came on, and `seq`, its sequence number, or `None` for an address
/// with no byte on the wire.
fn encode(request: &ReportRequest, port: u8, seq: u32) -> Option<Timed> {
    let ReportKinds {
        system,
        channel,
        note,
    } = request.kinds;
    let address = request.address.to_byte()?;
    let control = request.control;
    let seq = seq & SEQUENCE;
    Some(Timed {
        offset: u32::from(port) | seq << 8 | u32::from(request.channels) << 16,
        words: [
            request.responder.value(),
            request.initiator.value(),
            u32::from_le_bytes([request.group, address, control, request.first_group]),
            u32::from_le_bytes([request.groups, system, channel, note]),
        ],
    })
}

/// Returns the request, the port and the sequence number's bits in
/// [`SEQUENCE`] that a queue's packet carries, or `None` for one that
/// [`encode`] didn't write.
fn decode(packet: &Timed) -> Option<(ReportRequest, u8, u32)> {
    let [responder, initiator, third, fourth] = packet.words;
    let [group, address, control, first_group] = third.to_le_bytes();
    let [groups, system, channel, note] = fourth.to_le_bytes();
    let kinds = ReportKinds {
        system,
        channel,
        note,
    };
    let mut request = ReportRequest::new(Address::from_byte(address)?, control, kinds);
    request.group = group;
    request.responder = Muid::new(responder)?;
    request.initiator = Muid::new(initiator)?;
    (request.first_group, request.groups) = (first_group, groups);
    request.channels = (packet.offset >> 16) as u16;
    let [port, seq, ..] = packet.offset.to_le_bytes();
    Some((request, port, u32::from(seq)))
}

/// Sends each report that waits, in order, into `out`, with its destination
/// in `to`, in the room that `used` packets of the block's replies leave of
/// `limit`, the most that one block sends, until one doesn't fit, and returns
/// how many packets the reports took. Thread: audio.
#[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
pub(crate) fn send_reports<R: Processor>(
    reports: &Reports,
    room: &mut ReportRoom,
    processor: &R,
    out: &mut EventList,
    to: &mut Vec<To>,
    used: usize,
    limit: usize,
) -> usize {
    let protocol = reports.protocol();
    let cancelled = reports.cancelled.load(Ordering::Acquire);
    let (mut taken, mut answered) = (0_usize, 0_u32);
    reports.queue.drain_while(
        |&packet| {
            let Some((request, port, seq)) = decode(&packet) else {
                answered = answered.wrapping_add(1);
                return true;
            };
            if cancelled & bit(seq) != 0 {
                answered = answered.wrapping_add(1);
                return true;
            }
            let report = Report::new(request, To::Port(port), protocol);
            let left = limit.saturating_sub(used.saturating_add(taken));
            match report.send(processor, room, out, to, left, limit) {
                Some(count) => {
                    taken = taken.saturating_add(count);
                    answered = answered.wrapping_add(1);
                    true
                }
                None => false,
            }
        },
        |_| {},
    );
    let before = reports.answered.load(Ordering::Relaxed);
    reports
        .answered
        .store(before.wrapping_add(answered), Ordering::Release);
    taken
}

/// One report under way.
struct Report {
    request: ReportRequest,
    to: To,
    protocol: OutProtocol,
}

impl Report {
    /// Returns the report of `request` to `to`, for a host that takes
    /// `protocol`, which leaves out the per-note kinds for MIDI 1.0.
    fn new(mut request: ReportRequest, to: To, protocol: OutProtocol) -> Report {
        if protocol == OutProtocol::Midi1 {
            request.kinds.note &= !PER_NOTE.note;
        }
        Report {
            request,
            to,
            protocol,
        }
    }

    /// Sends the report whole in `left` packets, or the NAK that refuses
    /// it, and returns how many packets it took, or `None` when neither fits,
    /// so the report waits for the next block. A report larger than `limit`,
    /// the most that one block sends, never fits and gets the NAK.
    fn send<R: Processor>(
        &self,
        processor: &R,
        room: &mut ReportRoom,
        out: &mut EventList,
        to: &mut Vec<To>,
        left: usize,
        limit: usize,
    ) -> Option<usize> {
        let ReportRoom { written, order } = room;
        written.clear();
        // A report of no data takes its beginning and end alone.
        if !self.request.is_empty() {
            processor.report(&mut MidiReport::new(&self.request, written));
        }
        let needed = self.order(written, order);
        if written.dropped() > 0 || needed > limit {
            let refusal = self.request.nak(nak::TERMINATE);
            let size = refusal.wire_len().map_or(LONGEST_FRAME, SysEx7::count);
            return (size <= left).then(|| self.frame(&refusal, out, to));
        }
        if needed > left {
            return None;
        }
        let mut sent = self.frame(&self.request.begin(), out, to);
        let events = written.as_slice();
        let mut lane_starts = 0_usize;
        for (at, &key) in order.iter().enumerate() {
            let Some(&event) = events.get(index_of(key)) else {
                continue;
            };
            sent = sent.saturating_add(self.push(event, out, to));
            let next = order.get(at.saturating_add(1));
            if next.is_none_or(|&next| run_of(next) != run_of(key)) {
                sent = sent.saturating_add(self.after_run(rank_of(key), &event, out, to));
            }
            // A channel's note-offs end its messages.
            if next.is_none_or(|&next| lane_of(next) != lane_of(key)) {
                let lane = order.get(lane_starts..=at).unwrap_or_default();
                for event in lane.iter().filter_map(|&key| events.get(index_of(key))) {
                    if let Some(off) = note_off(event) {
                        sent = sent.saturating_add(self.push(off, out, to));
                    }
                }
                lane_starts = at.saturating_add(1);
            }
        }
        Some(sent.saturating_add(self.frame(&self.request.end(), out, to)))
    }

    /// Puts a key for each message of `written` that the report keeps in
    /// `order`, sorted, and returns the packets that the report takes with
    /// its beginning, its note-offs, its null parameter numbers and its end.
    fn order(&self, written: &EventList, order: &mut Vec<u32>) -> usize {
        order.clear();
        let framing = [self.request.begin(), self.request.end()]
            .map(|message| message.wire_len().map_or(LONGEST_FRAME, SysEx7::count));
        let mut needed = framing
            .iter()
            .fold(0_usize, |sum, &n| sum.saturating_add(n));
        for (index, event) in written.as_slice().iter().enumerate() {
            let Some(place) = place(event, &self.request) else {
                continue;
            };
            let Ok(index) = u32::try_from(index) else {
                continue;
            };
            if order.len() < order.capacity() {
                order.push(key(place) | index);
            }
            let ends = usize::from(note_off(event).is_some());
            needed = needed
                .saturating_add(self.packets(event))
                .saturating_add(ends);
        }
        order.sort_unstable();
        if self.protocol == OutProtocol::Midi1 {
            let runs = order
                .iter()
                .zip(order.iter().skip(1).map(Some).chain([None]));
            let nulls = runs
                .filter(|&(&key, next)| {
                    null_number(rank_of(key)).is_some()
                        && next.is_none_or(|&next| run_of(next) != run_of(key))
                })
                .count();
            needed = needed.saturating_add(nulls.saturating_mul(2));
        }
        needed
    }

    /// Returns how many packets `event` takes for the block's host.
    fn packets(&self, event: &Event) -> usize {
        let mut downgraded = 0_usize;
        Downgrade::translate(event, |_| downgraded = downgraded.saturating_add(1));
        match self.protocol {
            OutProtocol::Midi2 => 1,
            OutProtocol::Midi1 => downgraded,
            OutProtocol::Either => downgraded.max(1),
        }
    }

    /// Sends what follows the last message of a kind on a channel, `event`,
    /// whose kind has `rank`, and returns how many packets it took: MIDI
    /// 1.0's null parameter number after the last registered or assignable
    /// controller, for a host that takes MIDI 1.0, as MIDI-CI asks.
    fn after_run(&self, rank: u8, event: &Event, out: &mut EventList, to: &mut Vec<To>) -> usize {
        let (Some(numbers), Some(voice)) = (null_number(rank), event.channel_voice()) else {
            return 0;
        };
        if self.protocol != OutProtocol::Midi1 {
            return 0;
        }
        let mut sent = 0_usize;
        for controller in numbers {
            let null = ChannelVoice {
                message: ChannelMessage::ControlChange {
                    controller,
                    value: u32::MAX,
                },
                ..voice
            };
            sent = sent.saturating_add(self.push(null.event(0), out, to));
        }
        sent
    }

    /// Writes `message` as SysEx7 packets, and returns how many it wrote.
    fn frame(&self, message: &Message<'_>, out: &mut EventList, to: &mut Vec<To>) -> usize {
        let mut bytes = [0_u8; LONGEST_FRAME];
        let Ok(len) = message.write_to(&mut bytes) else {
            return 0;
        };
        let data = bytes.get(..len).unwrap_or_default();
        let mut sent = 0_usize;
        SysEx7::packets(message.group, data, |words| {
            sent = sent.saturating_add(self.push(Event::new(0, words), out, to));
        });
        sent
    }

    /// Pushes `event` at frame 0, with the report's destination, and
    /// returns 1.
    fn push(&self, event: Event, out: &mut EventList, to: &mut Vec<To>) -> usize {
        out.push(Event { offset: 0, ..event });
        if to.len() < to.capacity() {
            to.push(self.to);
        }
        1
    }
}

/// Returns the key that sorts a message at `place` into its report's
/// order, without its index: from the highest bits down, the group, the
/// lane, the kind's rank and the number that orders it among its kind.
fn key(place: Place) -> u32 {
    u32::from(place.group & 0x0F) << 26
        | u32::from(place.lane & 0x1F) << 21
        | u32::from(place.rank & 0x0F) << 17
        | u32::from(place.number & 0x7F) << INDEX_BITS
}

/// Returns the place in the processor's list that `key` holds.
fn index_of(key: u32) -> usize {
    (key & ((1 << INDEX_BITS) - 1)) as usize
}

/// Returns the group and the lane that `key` holds, which a channel's
/// note-offs follow.
fn lane_of(key: u32) -> u32 {
    key >> 21
}

/// Returns the group, the lane and the rank that `key` holds, which a run of
/// one kind on one channel shares.
fn run_of(key: u32) -> u32 {
    key >> 17
}

/// Returns the rank that `key` holds.
fn rank_of(key: u32) -> u8 {
    (run_of(key) & 0x0F) as u8
}

/// Returns the control changes that make MIDI 1.0's null parameter number
/// after a run of the kind of `rank`, or `None` for a kind with none.
fn null_number(rank: u8) -> Option<[u8; 2]> {
    match rank {
        REGISTERED_RANK => Some([101, 100]),
        ASSIGNABLE_RANK => Some([99, 98]),
        _ => None,
    }
}

/// Returns the note-off that ends `event`, a note-on, or `None` for any
/// other message.
fn note_off(event: &Event) -> Option<Event> {
    let voice = event.channel_voice()?;
    let ChannelMessage::NoteOn { note, .. } = voice.message else {
        return None;
    };
    let off = ChannelVoice {
        message: ChannelMessage::NoteOff {
            note,
            velocity: RELEASE,
            attribute: Attribute::NONE,
        },
        ..voice
    };
    Some(off.event(0))
}

#[cfg(test)]
mod tests;
