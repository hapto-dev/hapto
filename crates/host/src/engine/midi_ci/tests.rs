//! Tests of MIDI-CI's queues on each thread:
//! - The take of MIDI-CI from a block: a message split across blocks, a
//!   real-time message inside one, another message that cuts one, a first
//!   packet of fewer than three bytes, other SysEx and other groups, a
//!   packet that doesn't fit the inbox, and the port that each message
//!   keeps, port 0 where the block names none.
//! - A reply's destination through the replies' queue, every port for a
//!   message to the broadcast MUID, the port that a message's destination
//!   last came in on, whether in reply or not, every port for a destination
//!   not heard from, and a list of destinations that stops at its room.
//! - Replies that don't fit the queue wait in order, and a block continues
//!   until they have gone out. Past the outbox's room, a reply is dropped,
//!   and a reply in several chunks is dropped whole.
//! - The take keeps a Set Profile On or Off of up to 24 bytes whole, at its
//!   last packet's frame, once every packet of it is in the inbox, across
//!   blocks too, and not one that is longer, lost a packet or finds no room,
//!   nor another short message, nor packets that no start began.
//! - The offers that reach the processor: the first at each place, only the
//!   changes that it acts on, and a change that waits for room. An offer
//!   that stays off is listed or gone and reaches no processor. The tick
//!   sends the offer at each place where a block passed a request as it
//!   stands, or as gone, ahead of its other changes, each with the number
//!   of the last request that it read, and keeps a place whose offer
//!   doesn't fit for the next tick.
//! - A tick that runs between a block's take and its processor passes a
//!   request that the plugin grants once, and undoes one that it refuses.
//!   The `protocol` module tries every order of blocks and ticks.
//! - A block's status while MIDI-CI waits for the tick or its replies wait
//!   for a block.
//! - The first tick after a block whose host carries MIDI-CI sends the
//!   plugin's Discovery to every port, after the replies to that block's
//!   MIDI-CI, and no tick before or after it sends one. A block may not
//!   sleep before that tick. A collision that the first block brings is
//!   resolved with a new MUID and a reply from it, before the Discovery.
//! - The replies that each block sends under a budget: a burst of them, each
//!   whole in one block, and a reply longer than the budget over several
//!   blocks, read back whole and with its destination in each. Without a
//!   budget, one block sends them all. The room that a block keeps for them.
//! - A MIDI Message Report waits while a reply that a budget sends over
//!   several blocks goes out, and follows it in the block that ends it.

use super::changes::{Kind, decode, encode};
use super::*;
use hapto_ci::ProfileChange;
use hapto_ci::{Address, Body, Categories, Discovery, Identity, Message, ProfileId, ReportRequest};
use hapto_ump::SysEx7;

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const MPE: ProfileId = ProfileId::standard(0x31, 0x00, 0x01, 0x01);
const DRUMS: ProfileId = hapto_ci::profiles::drum_map::ID;

/// A Discovery's first 14 bytes, which take three packets.
const CI: [u8; 14] = [
    0x7E, 0x7F, 0x0D, 0x70, 0x02, 1, 2, 3, 4, 0x7F, 0x7F, 0x7F, 0x7F, 0,
];

/// A Reply to Discovery's first 14 bytes, from MUID 9 9 9 9 to MUID 1 2 3
/// 4, which take three packets.
const REPLY: [u8; 14] = [0x7E, 0x7F, 0x0D, 0x71, 0x02, 9, 9, 9, 9, 1, 2, 3, 4, 0];

/// A MIDI 2.0 note-on on group 1.
const NOTE: Event = Event::new(0, [0x4090_3C00, 0xFFFF_0000, 0, 0]);

/// A timing clock, a real-time message, on group 1.
const CLOCK: Event = Event::new(0, [0x10F8_0000, 0, 0, 0]);

/// Returns a SysEx7 packet on `group` whose status is `status`, 0 for a
/// whole SysEx, 1 a start, 2 a continue and 3 an end, with up to six
/// `bytes`.
fn packet(group: u8, status: u32, bytes: &[u8]) -> Event {
    let mut data = [0_u8; 6];
    data[..bytes.len()].copy_from_slice(bytes);
    let head = 0x3000_0000
        | u32::from(group) << 24
        | status << 20
        | (bytes.len() as u32) << 16
        | u32::from(data[0]) << 8
        | u32::from(data[1]);
    Event::new(
        0,
        [
            head,
            u32::from_be_bytes([data[2], data[3], data[4], data[5]]),
            0,
            0,
        ],
    )
}

/// Returns `bytes` as SysEx7 packets on `group`, six bytes each.
fn packets(group: u8, bytes: &[u8]) -> Vec<Event> {
    let mut packets = Vec::new();
    SysEx7::packets(group, bytes, |words| packets.push(Event::new(0, words)));
    packets
}

fn words(events: &[Event]) -> Vec<[u32; 4]> {
    events.iter().map(|event| event.words).collect()
}

/// The audio thread's side of the take, with an inbox of `N` packets, and
/// room for two short messages a block.
struct Take<const N: usize> {
    taking: Taking,
    inbox: Queue<N>,
    taken: AtomicU32,
    found: Vec<Found>,
}

impl<const N: usize> Take<N> {
    fn new() -> Self {
        Take {
            taking: Taking::default(),
            inbox: Queue::new(),
            taken: AtomicU32::new(0),
            found: Vec::with_capacity(2),
        }
    }

    /// Takes MIDI-CI out of a block of `events`, and returns what stayed.
    fn block(&mut self, events: &[Event]) -> Vec<[u32; 4]> {
        let mut list = EventList::with_capacity(64);
        for &event in events {
            list.push(event);
        }
        self.found.clear();
        take_ci(
            &mut list,
            &[],
            &mut self.taking,
            &self.inbox,
            &self.taken,
            &mut self.found,
        );
        words(list.as_slice())
    }

    /// Returns the frame and bytes of each short message that the last
    /// block kept whole.
    fn found(&self) -> Vec<(u32, Vec<u8>)> {
        self.found
            .iter()
            .map(|found| (found.frame, found.bytes().to_vec()))
            .collect()
    }

    /// Returns the packets that wait in the inbox.
    fn drain(&self) -> Vec<[u32; 4]> {
        let mut words = Vec::new();
        let _ = self.inbox.drain(|packet| words.push(packet.words));
        words
    }
}

#[test]
fn a_midi_ci_message_split_across_two_blocks_is_taken_whole() {
    let mut take = Take::<16>::new();
    let ci = packets(0, &CI);
    assert_eq!(ci.len(), 3);
    assert!(take.block(&ci[..2]).is_empty());
    assert_eq!(take.block(&[ci[2], NOTE]), words(&[NOTE]));
    assert_eq!(take.drain(), words(&ci));
    assert_eq!(take.taken.load(Ordering::Relaxed), 3);
}

#[test]
fn a_real_time_message_inside_midi_ci_stays_in_the_block_and_doesn_t_end_it() {
    let mut take = Take::<16>::new();
    let ci = packets(0, &CI);
    assert_eq!(take.block(&[ci[0], CLOCK, ci[1], ci[2]]), words(&[CLOCK]));
    assert_eq!(take.drain(), words(&ci));
}

#[test]
fn another_message_on_the_group_ends_midi_ci_and_the_rest_of_it_is_dropped() {
    let mut take = Take::<16>::new();
    let ci = packets(0, &CI);
    assert_eq!(take.block(&[ci[0], NOTE, ci[1]]), words(&[NOTE]));
    // The rest is dropped in the next block too, and the next message is
    // taken.
    let next = packets(0, &CI);
    let block: Vec<Event> = [ci[2]].iter().chain(&next).copied().collect();
    assert!(take.block(&block).is_empty());
    let both: Vec<Event> = [ci[0]].iter().chain(&next).copied().collect();
    assert_eq!(take.drain(), words(&both));
}

#[test]
fn other_sysex_and_midi_ci_on_another_group_stay_in_the_block() {
    let mut take = Take::<16>::new();
    let identity = packets(0, &[0x7E, 0x7F, 0x06, 0x01]);
    let thirteen = packets(0, &[0x7D, 0x00, 0x0D, 1, 2, 3, 4, 5]);
    let elsewhere = packets(1, &CI);
    // A packet after a whole message belongs to none.
    let ci = packets(0, &CI);
    let stray = packet(0, 3, &[1, 2]);
    let block: Vec<Event> = identity
        .iter()
        .chain(&thirteen)
        .chain(&elsewhere)
        .copied()
        .collect();
    assert_eq!(take.block(&block), words(&block));
    let after: Vec<Event> = ci.iter().chain([&stray]).copied().collect();
    assert_eq!(take.block(&after), words(&[stray]));
    assert_eq!(take.drain(), words(&ci));
}

#[test]
fn a_first_packet_of_fewer_than_three_bytes_is_read_on_through_the_next() {
    let mut take = Take::<16>::new();
    // MIDI-CI in packets of two bytes, as a converter of MIDI 1.0's USB
    // packets may send it, between two Identity Requests.
    let ci = [
        packet(0, 1, &[0x7E, 0x7F]),
        packet(0, 2, &[0x0D, 0x70]),
        packet(0, 3, &[0x02]),
    ];
    let identity = [packet(0, 1, &[0x7E, 0x7F]), packet(0, 3, &[0x06, 0x01])];
    let block: Vec<Event> = identity
        .iter()
        .chain(&ci)
        .chain(&identity)
        .copied()
        .collect();
    let kept: Vec<Event> = identity.iter().chain(&identity).copied().collect();
    assert_eq!(take.block(&block), words(&kept));
    assert_eq!(take.drain(), words(&ci));
    // First bytes that come in two blocks stay, as any other SysEx does.
    assert_eq!(take.block(&ci[..1]), words(&ci[..1]));
    assert_eq!(take.block(&ci[1..]), words(&ci[1..]));
    // So does a first packet that another message cuts before its third
    // byte, with the rest of it.
    let cut = [ci[0], NOTE, ci[1], ci[2]];
    assert_eq!(take.block(&cut), words(&cut));
    assert!(take.drain().is_empty());
}

#[test]
fn a_packet_that_doesn_t_fit_the_inbox_drops_the_rest_of_its_message() {
    let mut take = Take::<4>::new();
    let long = packets(0, &[CI.as_slice(), &[0; 30]].concat());
    assert_eq!(long.len(), 8);
    // Four fit and the fifth doesn't.
    assert!(take.block(&long[..5]).is_empty());
    let first = take.drain();
    assert_eq!(first, words(&long[..4]));
    // The rest is dropped, though the inbox has room again, and the next
    // message is taken whole.
    let next = packets(0, &CI);
    let block: Vec<Event> = long[5..].iter().chain(&next).copied().collect();
    assert!(take.block(&block).is_empty());
    let second = take.drain();
    assert_eq!(second, words(&next));
    assert_eq!(take.taken.load(Ordering::Relaxed), 7);
    // The main thread's join drops the part that came through.
    let mut join = SysExJoin::with_room(64);
    let whole: Vec<Vec<u8>> = first
        .iter()
        .chain(&second)
        .filter_map(|&words| {
            let joined = join.push(&Event::new(0, words));
            joined.whole.map(|message| message.data().to_vec())
        })
        .collect();
    assert_eq!(whole, [CI.to_vec()]);
}

#[test]
fn an_offer_goes_through_a_queue_s_packet_unchanged() {
    for offer in [
        Offer {
            channels: 300,
            max_channels: 0x3FFF,
            ..Offer::channel(MPE, 3, 15, true)
        },
        Offer::group(MPE, 15, false),
        Offer::function_block(MPE, true),
    ] {
        let packet = encode(&offer, Kind::State, 7).expect("an address on the wire");
        assert_eq!(decode(&packet), Some(offer));
        assert_eq!(decode_kind(&packet), Some((offer, Kind::State, 7)));
    }
    assert_eq!(
        encode(&Offer::channel(MPE, 0, 16, true), Kind::State, 0),
        None
    );
}

#[test]
fn the_first_offer_at_each_place_is_kept_and_one_off_the_wire_is_removed() {
    let piano = Offer::channel(PIANO, 0, 0, true);
    let other_group = Offer::channel(PIANO, 1, 0, false);
    let block = Offer::function_block(MPE, true);
    let mut offers = vec![
        piano,
        Offer { on: false, ..piano },
        other_group,
        Offer::channel(DRUMS, 0, 16, true),
        block,
        // A function block's offer has one place, whatever its group.
        Offer {
            group: 1,
            on: false,
            ..block
        },
    ];
    keep_first(&mut offers);
    assert_eq!(offers, [piano, other_group, block]);
}

/// Returns the offers that `changes` holds.
fn passed(changes: &Queue<CHANGES>) -> Vec<Offer> {
    kinds(changes)
        .into_iter()
        .filter(|&(_, kind)| kind != Kind::Listed)
        .map(|(offer, _)| offer)
        .collect()
}

/// Returns each offer in `changes` with its kind.
fn kinds(changes: &Queue<CHANGES>) -> Vec<(Offer, Kind)> {
    numbered(changes)
        .into_iter()
        .map(|(offer, kind, _)| (offer, kind))
        .collect()
}

/// Returns each offer in `changes` with its kind and number.
fn numbered(changes: &Queue<CHANGES>) -> Vec<(Offer, Kind, u32)> {
    let mut packets = Vec::new();
    let _ = changes.drain(|packet| packets.extend(decode_kind(&packet)));
    packets
}

#[test]
fn a_profile_turned_on_or_off_recounted_while_on_or_removed_while_on_is_passed() {
    let changes = Queue::<CHANGES>::new();
    let piano = Offer::channel(PIANO, 0, 0, true);
    let mpe = Offer {
        channels: 4,
        max_channels: 16,
        ..Offer::channel(MPE, 0, 1, true)
    };
    let drums = Offer::group(DRUMS, 0, true);
    let before = [piano, mpe, drums];
    let mut fresh = vec![
        Offer { channels: 8, ..mpe },
        Offer { on: false, ..drums },
        // The same profile on another group is another offer.
        Offer::group(DRUMS, 1, true),
    ];
    pass_changes(&before, &mut fresh, &changes, 0, &[]);
    assert_eq!(
        passed(&changes),
        [
            Offer { channels: 8, ..mpe },
            Offer { on: false, ..drums },
            Offer::group(DRUMS, 1, true),
            Offer { on: false, ..piano },
        ]
    );
}

#[test]
fn a_profile_that_stays_off_is_listed_or_gone_and_reaches_no_processor() {
    let changes = Queue::<CHANGES>::new();
    let mpe = Offer {
        max_channels: 16,
        ..Offer::channel(MPE, 0, 1, false)
    };
    let drums = Offer::channel(DRUMS, 0, 9, false);
    let before = [mpe, drums];
    // MPE changes its channels while off, a new profile comes in off, and
    // one that was off leaves.
    let mut fresh = vec![
        Offer { channels: 4, ..mpe },
        Offer::channel(PIANO, 0, 0, false),
    ];
    pass_changes(&before, &mut fresh, &changes, 0, &[]);
    let sent = kinds(&changes);
    assert_eq!(
        sent,
        [
            (Offer { channels: 4, ..mpe }, Kind::Listed),
            (Offer::channel(PIANO, 0, 0, false), Kind::Listed),
            (drums, Kind::Gone),
        ]
    );
    let mut told = Told::new(before.to_vec());
    for (offer, kind) in sent {
        assert_eq!(told.pass(offer, kind, 0), None, "{offer:?}");
    }
}

#[test]
fn a_change_that_doesn_t_fit_the_queue_is_passed_at_the_next_tick() {
    let changes = Queue::<CHANGES>::new();
    let filler =
        encode(&Offer::channel(PIANO, 0, 0, true), Kind::State, 0).expect("an address on the wire");
    while changes.push_whole(&[filler]) {}
    let mpe = Offer {
        max_channels: 16,
        ..Offer::channel(MPE, 0, 1, false)
    };
    let piano = Offer::channel(PIANO, 0, 0, true);
    let drums = Offer::channel(DRUMS, 0, 9, true);
    let before = vec![mpe, piano];
    let now = vec![
        Offer {
            on: true,
            channels: 4,
            ..mpe
        },
        drums,
    ];
    let mut fresh = now.clone();
    pass_changes(&before, &mut fresh, &changes, 0, &[]);
    // None fit, so what the processor was sent stays as it was.
    assert_eq!(fresh, [mpe, Offer { on: false, ..drums }, piano]);
    let _ = changes.drain(|_| {});
    let mut again = now.clone();
    pass_changes(&fresh, &mut again, &changes, 0, &[]);
    assert_eq!(
        passed(&changes),
        [
            Offer {
                on: true,
                channels: 4,
                ..mpe
            },
            drums,
            Offer { on: false, ..piano },
        ]
    );
    assert_eq!(again, now);
}

/// Returns empty queues of a shell that replies in-band, whose last block
/// set `in_band`, with no budget.
fn queues(in_band: bool) -> CiQueues {
    CiQueues {
        answers: true,
        report: ReportKinds::NONE,
        in_band: AtomicBool::new(in_band),
        budget: None,
        inbox: Queue::new(),
        replies: Queue::new(),
        changes: Queue::new(),
        passed: Passed::new(),
        reports: Reports::new(),
        taken: AtomicU32::new(0),
        answered: AtomicU32::new(0),
        pushed: AtomicU32::new(0),
        sent: AtomicU32::new(0),
        muid: AtomicU32::new(NO_MUID),
        // As after the Discovery that the plugin sends when it starts, so
        // the queues' own tests see no wait for it.
        announced: AtomicBool::new(true),
    }
}

/// Returns the queues of a shell that replies in-band, whose blocks each send
/// at most `budget` packets of replies.
fn replying(budget: Option<usize>) -> CiQueues {
    CiQueues {
        budget: budget.and_then(NonZeroUsize::new),
        ..queues(true)
    }
}

#[test]
fn a_block_continues_while_midi_ci_waits_for_the_tick_or_its_replies_wait_for_a_block() {
    let queues = queues(true);
    assert_eq!(queues.status(Status::Sleep), Status::Sleep);
    let mut events = EventList::with_capacity(8);
    for event in packets(0, &CI) {
        events.push(event);
    }
    let (mut found, mut changes) = (Vec::new(), Vec::new());
    queues.start(
        true,
        &mut events,
        &[],
        &mut Taking::default(),
        &mut found,
        &mut changes,
    );
    assert_eq!(queues.status(Status::Sleep), Status::Continue);
    // The tick reads what was taken and pushes a reply.
    let asked = queues.taken.load(Ordering::Acquire);
    let _ = queues.inbox.drain(|_| {});
    Outbox::default().send(&queues, &mut Vec::new(), 0, &REPLY, To::Port(0));
    queues.answered.store(asked, Ordering::Release);
    assert_eq!(queues.status(Status::Tail), Status::Continue);
    // The next block sends it.
    let mut out = EventList::with_capacity(8);
    assert_eq!(queues.send_replies(&mut out, &mut Vec::new()), 3);
    assert_eq!(queues.status(Status::Sleep), Status::Sleep);
}

/// Returns the bytes of a reply from the responder's MUID to `to`, without
/// its `F0` and `F7`.
fn reply(to: u32, body: Body<'_>) -> Vec<u8> {
    let message = Message::new(
        0,
        Address::FunctionBlock,
        Muid::new(0x0123_4567).expect("28 bits"),
        Muid::new(to).expect("28 bits"),
        body,
    );
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    bytes
}

/// Returns a Reply to Discovery to `to`, which takes six packets.
fn discovery_reply(to: u32) -> Vec<u8> {
    let device = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    let bytes = reply(
        to,
        Body::DiscoveryReply {
            device,
            function_block: None,
        },
    );
    assert_eq!(packets(0, &bytes).len(), 6);
    bytes
}

/// Sends each of `replies` for port 0 through an outbox as the tick does,
/// and returns how many packets they take.
fn push_all(queues: &CiQueues, replies: &[&[u8]]) -> usize {
    let mut room = Vec::new();
    let mut outbox = Outbox::default();
    let before = queues.pushed.load(Ordering::Relaxed);
    for bytes in replies {
        outbox.send(queues, &mut room, 0, bytes, To::Port(0));
    }
    (queues.pushed.load(Ordering::Relaxed) - before) as usize
}

/// Runs blocks until one sends no reply, and returns what each block that
/// sent one sent, with the status that it returned for `Status::Sleep`.
fn send_all(queues: &CiQueues) -> Vec<(Vec<Event>, Status)> {
    send_all_to(queues)
        .into_iter()
        .map(|(events, _, status)| (events, status))
        .collect()
}

/// Runs blocks as [`send_all`] does, and returns the destination of each
/// packet that each block sent too.
fn send_all_to(queues: &CiQueues) -> Vec<(Vec<Event>, Vec<To>, Status)> {
    let mut blocks = Vec::new();
    loop {
        let mut out = EventList::with_capacity(ROOM);
        let mut to = Vec::with_capacity(ROOM);
        let count = queues.send_replies(&mut out, &mut to);
        assert_eq!(count, out.as_slice().len());
        assert_eq!(count, to.len());
        if count == 0 {
            return blocks;
        }
        assert!(out.as_slice().iter().all(|event| event.offset == 0));
        blocks.push((out.as_slice().to_vec(), to, queues.status(Status::Sleep)));
    }
}

/// Returns the data of each SysEx that `events` carry whole, in order.
fn whole(events: &[Event]) -> Vec<Vec<u8>> {
    let mut join = SysExJoin::with_room(MAX_SYSEX as usize);
    events
        .iter()
        .filter_map(|event| {
            let joined = join.push(event);
            assert_eq!(joined.dropped, 0, "a reply cut short");
            joined.whole.map(|message| message.data().to_vec())
        })
        .collect()
}

#[test]
#[cfg_attr(miri, ignore = "fills the queue, which is safe code")]
fn a_burst_of_replies_goes_out_at_most_the_budget_a_block_and_each_reply_that_fits_in_one() {
    let replies: Vec<Vec<u8>> = (1..=30).map(discovery_reply).collect();
    let all: Vec<&[u8]> = replies.iter().map(Vec::as_slice).collect();
    // Sixteen replies fill a budget of 96. Three fit one of 20, and a fourth
    // waits whole rather than starting in the two packets left.
    for (budget, sizes) in [(96, vec![96, 84]), (20, vec![18; 10])] {
        let queues = replying(Some(budget));
        assert_eq!(push_all(&queues, &all), 180);
        let blocks = send_all(&queues);
        let sent: Vec<usize> = blocks.iter().map(|(events, _)| events.len()).collect();
        assert_eq!(sent, sizes, "a budget of {budget}");
        for (events, _) in &blocks {
            assert_eq!(whole(events).len() * 6, events.len(), "whole replies alone");
        }
        let statuses: Vec<Status> = blocks.iter().map(|&(_, status)| status).collect();
        let mut continuing = vec![Status::Continue; sizes.len() - 1];
        continuing.push(Status::Sleep);
        assert_eq!(statuses, continuing, "until the last reply goes out");
        let events: Vec<Event> = blocks.into_iter().flat_map(|(events, _)| events).collect();
        assert_eq!(whole(&events), replies);
    }
}

#[test]
fn a_reply_longer_than_the_budget_goes_out_over_blocks_and_reads_back_whole() {
    let data: Vec<u8> = (0..1000_u32).map(|index| (index % 128) as u8).collect();
    let details = Body::DetailsReply {
        profile: PIANO,
        target: 0x40,
        data: &data,
    };
    let long = reply(1, details);
    let short = discovery_reply(1);
    let length = packets(0, &long).len();
    assert!((97..=186).contains(&length), "two blocks' worth: {length}");
    let queues = replying(Some(96));
    push_all(
        &queues,
        &[short.as_slice(), long.as_slice(), short.as_slice()],
    );
    let blocks = send_all(&queues);
    // The long reply doesn't fit beside the first short one, so it starts the
    // next block, and the second short one follows its rest.
    let sent: Vec<usize> = blocks.iter().map(|(events, _)| events.len()).collect();
    assert_eq!(sent, [6, 96, length - 96 + 6]);
    let statuses: Vec<Status> = blocks.iter().map(|&(_, status)| status).collect();
    assert_eq!(
        statuses,
        [Status::Continue, Status::Continue, Status::Sleep]
    );
    let events: Vec<Event> = blocks.into_iter().flat_map(|(events, _)| events).collect();
    let replies = whole(&events);
    assert_eq!(replies, [short.clone(), long, short]);
    let read = Message::read(0, &replies[1]).expect("a reply");
    assert_eq!(read.body, details);
}

#[test]
fn a_reply_sent_over_several_blocks_keeps_its_destination_in_each() {
    let data = [0x22; 1000];
    let long = reply(
        1,
        Body::DetailsReply {
            profile: PIANO,
            target: 0x40,
            data: &data,
        },
    );
    let length = packets(0, &long).len();
    let queues = replying(Some(96));
    let mut room = Vec::new();
    let mut outbox = Outbox::default();
    // The long reply's initiator, MUID 1, was last heard on port 9. MUID 2
    // was never heard, so its reply goes to every port.
    outbox.heard(
        &[0x7E, 0x7F, 0x0D, 0x34, 0x02, 1, 0, 0, 0, 9, 9, 9, 9],
        To::Port(9),
    );
    outbox.send(&queues, &mut room, 0, &long, To::Port(9));
    outbox.send(&queues, &mut room, 0, &discovery_reply(2), To::Every);
    let blocks = send_all_to(&queues);
    let to: Vec<Vec<To>> = blocks.into_iter().map(|(_, to, _)| to).collect();
    let mut rest = vec![To::Port(9); length - 96];
    rest.extend([To::Every; 6]);
    assert_eq!(to, [vec![To::Port(9); 96], rest]);
}

#[test]
#[cfg_attr(miri, ignore = "fills the queue, which is safe code")]
fn without_a_budget_one_block_sends_every_reply_that_waits() {
    let data = [0x11; 1000];
    let long = reply(
        1,
        Body::DetailsReply {
            profile: PIANO,
            target: 0x40,
            data: &data,
        },
    );
    let short: Vec<Vec<u8>> = (1..=30).map(discovery_reply).collect();
    let mut all: Vec<&[u8]> = short.iter().map(Vec::as_slice).collect();
    all.push(&long);
    let queues = replying(None);
    let pushed = push_all(&queues, &all);
    let blocks = send_all(&queues);
    assert_eq!(blocks.len(), 1);
    assert_eq!((blocks[0].0.len(), blocks[0].1), (pushed, Status::Sleep));
    assert_eq!(whole(&blocks[0].0), all);
}

#[test]
fn a_block_keeps_room_for_the_most_replies_that_it_sends() {
    assert_eq!(replying(None).reply_room(), ROOM);
    assert_eq!(replying(Some(96)).reply_room(), 96);
    assert_eq!(replying(Some(ROOM + 1)).reply_room(), ROOM);
    let silent = CiQueues {
        answers: false,
        ..replying(Some(96))
    };
    assert_eq!(silent.reply_room(), 0);
}

#[test]
fn a_taken_message_keeps_its_first_packets_port_across_blocks() {
    let mut take = Take::<16>::new();
    let ci = packets(0, &CI);
    // The message starts on port 5 in one block and ends in the next, whose
    // packets are on port 2, and a note after it stays in the block.
    let (taking, inbox, taken) = (&mut take.taking, &take.inbox, &take.taken);
    let mut list = EventList::with_capacity(8);
    list.push(ci[0]);
    list.push(ci[1]);
    take_ci(&mut list, &[5, 5], taking, inbox, taken, &mut Vec::new());
    let mut list = EventList::with_capacity(8);
    list.push(ci[2]);
    list.push(NOTE);
    take_ci(&mut list, &[2, 2], taking, inbox, taken, &mut Vec::new());
    assert_eq!(words(list.as_slice()), words(&[NOTE]));
    let mut ports = Vec::new();
    let _ = take.inbox.drain(|packet| ports.push(packet.offset));
    assert_eq!(ports, [5, 5, 5], "each packet on its message's port");
}

/// Has `outbox` hear a message from the MUID `first` 2 3 4 on `port`.
fn hear(outbox: &mut Outbox, first: u8, port: u8) {
    let from = [0x7E, 0x7F, 0x0D, 0x34, 0x02, first, 2, 3, 4, 9, 9, 9, 9];
    outbox.heard(&from, To::Port(port));
}

#[test]
fn a_reply_comes_out_of_its_queue_with_its_destination() {
    let queues = queues(true);
    let mut outbox = Outbox::default();
    hear(&mut outbox, 1, 7);
    outbox.send(&queues, &mut Vec::new(), 0, &REPLY, To::Port(7));
    outbox.send(&queues, &mut Vec::new(), 0, &CI, To::Port(7));
    let mut out = EventList::with_capacity(8);
    let mut to = Vec::with_capacity(8);
    assert_eq!(queues.send_replies(&mut out, &mut to), 6);
    let mut expected = vec![To::Port(7); 3];
    expected.extend([To::Every; 3]);
    assert_eq!(to, expected);
    assert!(out.as_slice().iter().all(|event| event.offset == 0));
}

#[test]
fn random_bits_differ_from_one_call_to_the_next() {
    let draws: Vec<u32> = (0..8).map(|_| random()).collect();
    assert!(draws.windows(2).all(|pair| pair[0] != pair[1]));
}

#[test]
fn a_packet_past_the_ports_is_on_port_0() {
    let mut take = Take::<16>::new();
    let ci = packets(0, &CI);
    let mut list = EventList::with_capacity(8);
    for &event in &ci {
        list.push(event);
    }
    take_ci(
        &mut list,
        &[],
        &mut take.taking,
        &take.inbox,
        &take.taken,
        &mut Vec::new(),
    );
    let mut ports = Vec::new();
    let _ = take.inbox.drain(|packet| ports.push(packet.offset));
    assert_eq!(ports, vec![0; ci.len()]);
}

#[test]
fn the_destinations_stop_at_their_room() {
    let queues = queues(true);
    Outbox::default().send(&queues, &mut Vec::new(), 0, &REPLY, To::Port(7));
    let mut out = EventList::with_capacity(8);
    let mut to = Vec::with_capacity(2);
    assert_eq!(queues.send_replies(&mut out, &mut to), 3);
    assert_eq!((to.len(), to.capacity()), (2, 2), "no allocation");
}

#[test]
fn a_message_to_the_broadcast_muid_goes_to_every_port() {
    // A Profile Enabled Report's header, to the broadcast MUID, then one to
    // the MUID 1 2 3 4.
    let mut report = vec![0x7E, 0x7F, 0x0D, 0x24, 0x02, 9, 9, 9, 9];
    report.extend([0x7F; 4]);
    let mut outbox = Outbox::default();
    assert_eq!(outbox.destination(&report, To::Port(3)), To::Every);
    let mut reply = report.clone();
    reply.splice(9..13, [1, 2, 3, 4]);
    assert_eq!(
        outbox.destination(&reply, To::Port(3)),
        To::Every,
        "not heard from"
    );
    let from: Vec<u8> = [0x7E, 0x7F, 0x0D, 0x34, 0x02, 1, 2, 3, 4, 9, 9, 9, 9].into();
    outbox.heard(&from, To::Port(3));
    assert_eq!(outbox.destination(&reply, To::Port(3)), To::Port(3));
    assert_eq!(
        outbox.destination(&[0x7E], To::Port(3)),
        To::Port(3),
        "too short"
    );
}

#[test]
fn a_message_goes_to_the_port_that_its_destination_last_came_in_on() {
    let mut outbox = Outbox::default();
    // A notify to MUID 1 2 3 4, before and after a message from that MUID
    // on port 5, then on port 6.
    let notify: Vec<u8> = [0x7E, 0x7F, 0x0D, 0x38, 0x02, 9, 9, 9, 9, 1, 2, 3, 4].into();
    let from = |port: u8| {
        (
            [0x7E, 0x7F, 0x0D, 0x34, 0x02, 1, 2, 3, 4, 9, 9, 9, 9],
            To::Port(port),
        )
    };
    assert_eq!(
        outbox.destination(&notify, To::Every),
        To::Every,
        "not heard yet"
    );
    let (sysex, port) = from(5);
    outbox.heard(&sysex, port);
    assert_eq!(outbox.destination(&notify, To::Every), To::Port(5));
    let (sysex, port) = from(6);
    outbox.heard(&sysex, port);
    assert_eq!(outbox.destination(&notify, To::Every), To::Port(6));
    // A notify sent while the responder replies to a message from port 2,
    // such as another initiator's Get, still goes to its subscriber's port.
    assert_eq!(outbox.destination(&notify, To::Port(2)), To::Port(6));
    // Every port heard of none.
    outbox.heard(&sysex, To::Every);
    assert_eq!(outbox.destination(&notify, To::Every), To::Port(6));
}

#[test]
#[cfg_attr(miri, ignore = "fills the queue, which is safe code")]
fn replies_past_the_queue_s_room_wait_in_order_and_a_block_continues_until_they_go_out() {
    let queues = queues(true);
    let mut outbox = Outbox::default();
    // Three replies of 400 packets each, to initiators on ports 1 to 3, of
    // which the queue holds two.
    let mut big = REPLY.to_vec();
    big.resize(2_400, 0x55);
    for port in [1_u8, 2, 3] {
        hear(&mut outbox, port, port);
        big[9] = port;
        outbox.send(&queues, &mut Vec::new(), 0, &big, To::Port(port));
    }
    // A fourth goes after the third, though it would fit beside it.
    hear(&mut outbox, 4, 4);
    let mut fourth = REPLY;
    fourth[9] = 4;
    outbox.send(&queues, &mut Vec::new(), 0, &fourth, To::Port(4));
    let mut out = EventList::with_capacity(ROOM);
    let mut to = Vec::with_capacity(ROOM);
    assert_eq!(queues.send_replies(&mut out, &mut to), 800);
    assert_eq!(
        queues.status(Status::Sleep),
        Status::Continue,
        "two replies wait"
    );
    outbox.flush(&queues);
    out.clear();
    assert_eq!(queues.send_replies(&mut out, &mut to), 403);
    assert_eq!(to.first(), Some(&To::Port(3)));
    assert_eq!(to.last(), Some(&To::Port(4)));
    assert_eq!(queues.status(Status::Sleep), Status::Sleep, "all went out");
}

#[test]
#[cfg_attr(miri, ignore = "fills the outbox, which is safe code")]
fn a_reply_past_the_outbox_s_room_is_dropped_and_not_waited_for() {
    let queues = queues(true);
    let mut outbox = Outbox::default();
    let mut big = REPLY.to_vec();
    big.resize(4_096, 0x55);
    // One reply fills most of the queue, as many more as fit fill the
    // outbox's room, and the rest are dropped.
    for _ in 0..300 {
        outbox.send(&queues, &mut Vec::new(), 0, &big, To::Port(1));
    }
    let each = big.len().div_ceil(6);
    let kept = 1 + super::outbox::WAITING / each;
    assert!(kept < 300);
    let pushed = u32::try_from(each * kept).expect("a count");
    assert_eq!(queues.pushed.load(Ordering::Acquire), pushed);
}

/// Returns the bytes of chunk `number` of `count` of a Reply to Get with
/// request id `request`, of 4,096 bytes, to MUID 1 2 3 4.
fn chunk(request: u8, count: u16, number: u16) -> Vec<u8> {
    let header: &[u8] = if number == 1 { b"{}" } else { b"" };
    let data = vec![b'a'; 4_096 - 24 - header.len()];
    let chunk = hapto_ci::PropertyChunk {
        request,
        header,
        chunks: count,
        chunk: number,
        data: &data,
    };
    let message = hapto_ci::Message::new(
        0,
        hapto_ci::Address::FunctionBlock,
        Muid::from_random(9),
        Muid::from_bytes([1, 2, 3, 4]).expect("a MUID"),
        hapto_ci::Body::PropertyGetReply(chunk),
    );
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a chunk");
    bytes
}

#[test]
#[cfg_attr(miri, ignore = "fills the outbox, which is safe code")]
fn a_reply_in_chunks_without_room_to_wait_whole_is_dropped_whole() {
    let queues = queues(true);
    let mut outbox = Outbox::default();
    let mut big = REPLY.to_vec();
    big.resize(chunk(0, 1, 1).len(), 0x55);
    let each = big.len().div_ceil(6);
    // The queue takes one message of a chunk's size, and the outbox fills to
    // two chunks short of its room.
    for _ in 0..super::outbox::WAITING / each - 1 {
        outbox.send(&queues, &mut Vec::new(), 0, &big, To::Port(1));
    }
    let before = queues.pushed.load(Ordering::Acquire);
    // A reply of three chunks doesn't fit whole, so none of it goes, though
    // its first two would fit.
    for number in 1..=3 {
        outbox.send(
            &queues,
            &mut Vec::new(),
            0,
            &chunk(7, 3, number),
            To::Port(1),
        );
    }
    assert_eq!(queues.pushed.load(Ordering::Acquire), before);
    // A reply of two chunks fits.
    for number in 1..=2 {
        outbox.send(
            &queues,
            &mut Vec::new(),
            0,
            &chunk(8, 2, number),
            To::Port(1),
        );
    }
    let two = u32::try_from(2 * each).expect("a count");
    assert_eq!(queues.pushed.load(Ordering::Acquire), before + two);
}

/// A processor that reports nothing of its own, so a report holds its
/// beginning and end alone.
struct Quiet;

impl Processor for Quiet {
    type Layout = crate::layout::AnyLayout;

    fn process(&mut self, _: crate::Block<'_, crate::layout::AnyLayout>) -> Status {
        Status::Sleep
    }
}

#[test]
fn a_report_waits_while_a_reply_that_a_budget_splits_goes_out() {
    let queues = replying(Some(96));
    let data = [0x33; 1000];
    let long = reply(
        1,
        Body::DetailsReply {
            profile: PIANO,
            target: 0x40,
            data: &data,
        },
    );
    let length = packets(0, &long).len();
    assert!(length > 96 && length - 96 < 96, "two blocks");
    Outbox::default().send(&queues, &mut Vec::new(), 0, &long, To::Port(0));
    let mut asked = ReportRequest::new(
        Address::FunctionBlock,
        hapto_ci::report::FULL,
        ReportKinds::ALL,
    );
    asked.responder = Muid::from_random(1);
    asked.initiator = Muid::from_random(2);
    assert!(queues.reports.push(&asked, 0, &mut Vec::new()));
    let mut room = ReportRoom::new();
    let mut told = Told::default();
    let mut block = || {
        let mut out = EventList::with_capacity(ROOM);
        let (mut to, mut changes) = (Vec::with_capacity(ROOM), Vec::with_capacity(CHANGES));
        let lists = CiLists {
            to: &mut to,
            changes: &mut changes,
            reports: Some(&mut room),
            told: &mut told,
        };
        before_process(&queues, true, &mut Quiet, &mut out, lists)
    };
    assert_eq!(block(), 96, "the reply's first part alone");
    assert!(queues.reports.waiting());
    let second = block();
    assert!(second > length - 96, "the reply's rest, then the report");
    assert!(second <= 96);
    assert!(!queues.reports.waiting());
}

/// A Set Profile On's 20 bytes, from MUID 1 2 3 4 to MUID 9 9 9 9, which
/// take four packets.
const SET_ON: [u8; 20] = [
    0x7E, 0x00, 0x0D, 0x22, 0x02, 1, 2, 3, 4, 9, 9, 9, 9, 0x20, 0x00, 0x01, 0x01, 0x01, 1, 0,
];

/// Returns `bytes` as SysEx7 packets on group 1 at `frames`, one each.
fn at_frames(bytes: &[u8], frames: &[u32]) -> Vec<Event> {
    packets(0, bytes)
        .into_iter()
        .zip(frames)
        .map(|(event, &frame)| Event::new(frame, event.words))
        .collect()
}

#[test]
fn the_take_keeps_a_short_message_whole_at_its_last_packet_s_frame() {
    let mut take = Take::<16>::new();
    let set_on = at_frames(&SET_ON, &[3, 5, 7, 9]);
    assert_eq!(set_on.len(), 4);
    assert!(take.block(&set_on).is_empty());
    assert_eq!(take.found(), [(9, SET_ON.to_vec())]);
    // Across two blocks, at the frame of its last packet in the second.
    take.block(&set_on[..2]);
    assert_eq!(take.found(), []);
    take.block(&[
        Event::new(1, set_on[2].words),
        Event::new(2, set_on[3].words),
    ]);
    assert_eq!(take.found(), [(2, SET_ON.to_vec())]);
    assert_eq!(take.drain().len(), 8, "every packet went to the responder");
}

#[test]
fn the_take_keeps_no_message_that_is_longer_lost_a_packet_or_finds_no_room() {
    let mut take = Take::<16>::new();
    let longer = |extra: usize| -> Vec<u8> {
        SET_ON
            .iter()
            .copied()
            .chain(std::iter::repeat_n(0, extra))
            .collect()
    };
    take.block(&packets(0, &longer(4)));
    assert_eq!(take.found(), [(0, longer(4))], "24 bytes");
    take.block(&packets(0, &longer(5)));
    assert_eq!(take.found(), [], "25 bytes");
    // An inbox with room for two packets keeps the first two, and drops the
    // rest of the message.
    let mut small = Take::<2>::new();
    small.block(&packets(0, &SET_ON));
    assert_eq!(small.found(), []);
    // One with room for three drops its last.
    let mut small = Take::<3>::new();
    small.block(&packets(0, &SET_ON));
    assert_eq!(small.found(), []);
    // Three messages, and room for two.
    let mut take = Take::<16>::new();
    let three: Vec<Event> = (0..3).flat_map(|_| packets(0, &SET_ON)).collect();
    take.block(&three);
    assert_eq!(take.found().len(), 2);
    assert_eq!(take.drain().len(), 12, "the third reaches the responder");
}

#[test]
fn the_tick_sends_the_offer_at_each_passed_place_as_it_stands_and_keeps_one_that_doesn_t_fit() {
    let changes = Queue::<CHANGES>::new();
    let piano = Offer::channel(PIANO, 0, 0, true);
    let mpe = Offer {
        max_channels: 16,
        ..Offer::channel(MPE, 0, 1, true)
    };
    // Where blocks passed requests, as they made the offers. MPE has left
    // the plugin's list.
    let mut places = vec![Offer { on: false, ..piano }, mpe];
    let mut settled = Vec::new();
    settle(&mut places, &[piano], &changes, 9, &mut settled);
    assert_eq!(settled, [Offer { on: false, ..piano }, mpe], "both sent");
    assert_eq!(
        numbered(&changes),
        [
            (piano, Kind::State, 9),
            (Offer { on: false, ..mpe }, Kind::Gone, 9)
        ]
    );
    assert_eq!(places, [], "both fit");
    let filler = encode(&piano, Kind::State, 0).expect("an address on the wire");
    while changes.push_whole(&[filler]) {}
    let mut places = vec![piano];
    settle(&mut places, &[piano], &changes, 10, &mut settled);
    assert_eq!(places, [piano], "kept for the next tick");
    assert_eq!(settled, [], "none sent");
}

#[test]
fn the_take_keeps_no_other_short_message_nor_packets_that_no_start_began() {
    let mut take = Take::<16>::new();
    // A Profile Inquiry's 13 bytes.
    let inquiry = [0x7E, 0x00, 0x0D, 0x20, 0x02, 1, 2, 3, 4, 9, 9, 9, 9];
    take.block(&packets(0, &inquiry));
    assert_eq!(take.found(), []);
    // A start of another message, a whole message in one packet, then the
    // rest of a Set Profile On with no start of its own.
    let block = [
        packet(0, 1, &CI[..6]),
        packet(0, 0, &SET_ON[..6]),
        packet(0, 2, &SET_ON[6..12]),
        packet(0, 2, &SET_ON[12..18]),
        packet(0, 3, &SET_ON[18..]),
    ];
    let stayed = take.block(&block);
    // The whole packet is kept, and a block reads no request from it.
    assert_eq!(take.found(), [(0, SET_ON[..6].to_vec())]);
    assert_eq!(stayed.len(), 3, "the packets that no start began stay");
}

/// A piano that offers the Piano Profile on channel 1, off, and refuses
/// every change while `refuse` is set.
struct Refuses {
    on: bool,
    refuse: bool,
}

impl Plugin for Refuses {
    const INFO: PluginInfo = PluginInfo {
        name: "Refuses",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.refuses",
        vst3_class_id: [0; 16],
        au_codes: crate::AuCodes {
            subtype: *b"Rfse",
            manufacturer: *b"Hapt",
        },
        category: crate::Category::Instrument,
        features: &[],
        layouts: &[],
        midi_input: true,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 1,
        revision: [0, 1, 0, 0],
    });
    type Params = ();
    type Processor = Quiet;

    fn new(_: (), _: crate::Parts) -> Self {
        Refuses {
            on: false,
            refuse: false,
        }
    }

    fn activate(&mut self, _: &crate::ProcessSetup) -> Quiet {
        Quiet
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        if !self.refuse {
            self.on = change.on;
        }
    }
}

/// Keeps each state of the piano that it receives.
#[derive(Debug, Default)]
struct Turns {
    on: Vec<bool>,
}

impl Processor for Turns {
    type Layout = crate::layout::AnyLayout;

    fn process(&mut self, _: crate::Block<'_, crate::layout::AnyLayout>) -> Status {
        Status::Sleep
    }

    fn profile(&mut self, offer: &Offer) {
        self.on.push(offer.on);
    }
}

/// The audio thread's side of a block, as `Active` keeps it.
struct Audio {
    taking: Taking,
    told: Told,
    changes: Vec<Timed>,
    to: Vec<To>,
}

impl Audio {
    /// The start of a block: the changes, then the take of `events`.
    fn take(&mut self, queues: &CiQueues, events: &[Event]) {
        let mut list = EventList::with_capacity(64);
        for &event in events {
            list.push(event);
        }
        let found = self.told.found();
        queues.start(
            true,
            &mut list,
            &[],
            &mut self.taking,
            found,
            &mut self.changes,
        );
    }

    /// The rest of the block: the changes and the requests, which reach
    /// `processor`.
    fn rest(&mut self, queues: &CiQueues, processor: &mut Turns) {
        let mut out = EventList::with_capacity(ROOM);
        let lists = CiLists {
            to: &mut self.to,
            changes: &mut self.changes,
            reports: None,
            told: &mut self.told,
        };
        before_process(queues, true, processor, &mut out, lists);
        self.told.pass_until(u32::MAX, processor);
    }
}

/// Plays a block with a Set Profile On, with the tick between its take and
/// its processor, then a quiet tick and a block twice, and returns what
/// the processor received and the plugin's state.
fn tick_inside_a_block(refuse: bool) -> (Vec<bool>, bool) {
    let queues = queues(true);
    let mut plugin = Refuses { on: false, refuse };
    let mut main = CiMain::new(
        &plugin,
        &queues,
        &hapto_params::ParamSetBuilder::new().build(),
    );
    let muid = queues.muid().expect("a responder");
    let mut offers = Vec::new();
    plugin.profiles(&mut offers);
    let mut audio = Audio {
        taking: Taking::default(),
        told: Told::new(offers),
        changes: Vec::with_capacity(CHANGES),
        to: Vec::with_capacity(ROOM),
    };
    let mut bytes = Vec::new();
    Message::new(
        0,
        Address::Channel(0),
        hapto_ci::Muid::new(0x0A1B2C3).expect("28 bits"),
        muid,
        Body::SetProfileOn {
            profile: PIANO,
            channels: 1,
        },
    )
    .write(&mut bytes)
    .expect("a message");
    let mut processor = Turns::default();
    audio.take(&queues, &at_frames(&bytes, &[10; 4]));
    main.tick(&mut plugin, &queues, &no_state());
    audio.rest(&queues, &mut processor);
    for _ in 0..2 {
        main.tick(&mut plugin, &queues, &no_state());
        audio.take(&queues, &[]);
        audio.rest(&queues, &mut processor);
    }
    (processor.on, plugin.on)
}

#[test]
fn a_tick_inside_a_block_passes_a_granted_request_once_and_undoes_a_refused_one() {
    assert_eq!(tick_inside_a_block(false), (vec![true], true));
    assert_eq!(tick_inside_a_block(true), (vec![true, false], false));
}

#[test]
fn the_first_tick_after_a_block_with_midi_ci_announces_the_plugin_to_every_port_once() {
    let queues = CiQueues {
        announced: AtomicBool::new(false),
        ..queues(false)
    };
    let mut plugin = Refuses {
        on: false,
        refuse: false,
    };
    let mut main = CiMain::new(
        &plugin,
        &queues,
        &hapto_params::ParamSetBuilder::new().build(),
    );
    let muid = queues.muid().expect("a responder");
    // While no block's host carries MIDI-CI, the tick sends nothing.
    main.tick(&mut plugin, &queues, &no_state());
    assert!(send_all_to(&queues).is_empty());
    // A block whose host carries MIDI-CI, as an exporter marks it, which
    // may not sleep before the tick has made the Discovery.
    queues.in_band.store(true, Ordering::Relaxed);
    assert_eq!(queues.status(Status::Sleep), Status::Continue);
    main.tick(&mut plugin, &queues, &no_state());
    let blocks = send_all_to(&queues);
    let [(events, to, status)] = blocks.as_slice() else {
        panic!("one block: {blocks:?}");
    };
    assert!(to.iter().all(|&to| to == To::Every), "{to:?}");
    assert_eq!(*status, Status::Sleep, "nothing else waits");
    let sent = whole(events);
    let [announced] = sent.as_slice() else {
        panic!("one message: {sent:?}");
    };
    let announced = Message::read(0, announced).expect("a Discovery");
    assert!(
        matches!(announced.body, Body::Discovery(_)),
        "{announced:?}"
    );
    assert_eq!(
        (announced.source, announced.destination),
        (muid, hapto_ci::Muid::BROADCAST)
    );
    for _ in 0..2 {
        main.tick(&mut plugin, &queues, &no_state());
        assert!(send_all_to(&queues).is_empty(), "once");
    }
}

#[test]
fn a_collision_in_the_first_block_gets_a_reply_from_a_new_muid_and_then_the_discovery() {
    let queues = CiQueues {
        announced: AtomicBool::new(false),
        ..queues(true)
    };
    let mut plugin = Refuses {
        on: false,
        refuse: false,
    };
    let mut main = CiMain::new(
        &plugin,
        &queues,
        &hapto_params::ParamSetBuilder::new().build(),
    );
    let muid = queues.muid().expect("a responder");
    // The first block brings a Discovery from another device that took the
    // plugin's MUID.
    let mut bytes = Vec::new();
    let discovery = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    Message::new(
        0,
        Address::FunctionBlock,
        muid,
        hapto_ci::Muid::BROADCAST,
        Body::Discovery(discovery),
    )
    .write(&mut bytes)
    .expect("a message");
    let mut offers = Vec::new();
    plugin.profiles(&mut offers);
    let mut audio = Audio {
        taking: Taking::default(),
        told: Told::new(offers),
        changes: Vec::with_capacity(CHANGES),
        to: Vec::with_capacity(ROOM),
    };
    audio.take(&queues, &packets(0, &bytes));
    main.tick(&mut plugin, &queues, &no_state());
    let sent: Vec<Vec<u8>> = send_all_to(&queues)
        .iter()
        .flat_map(|(events, ..)| whole(events))
        .collect();
    let messages: Vec<Message<'_>> = sent
        .iter()
        .map(|bytes| Message::read(0, bytes).expect("a message"))
        .collect();
    // The MUID was still unused, so the plugin took a new one and replied
    // from it, and then announced the new one.
    let fresh = queues.muid().expect("a responder");
    assert_ne!(fresh, muid);
    let [reply, announced] = messages.as_slice() else {
        panic!("a reply, then the Discovery: {messages:?}");
    };
    assert!(
        matches!(reply.body, Body::DiscoveryReply { .. }),
        "{messages:?}"
    );
    assert_eq!((reply.source, reply.destination), (fresh, muid));
    assert!(matches!(announced.body, Body::Discovery(_)), "{messages:?}");
    assert_eq!(
        (announced.source, announced.destination),
        (fresh, hapto_ci::Muid::BROADCAST)
    );
}

#[test]
fn the_take_keeps_no_message_shorter_than_four_bytes_after_a_set_profile() {
    let mut take = Take::<16>::new();
    take.block(&packets(0, &SET_ON));
    assert_eq!(take.found().len(), 1);
    // A whole MIDI-CI SysEx of three bytes, after which the take still
    // holds the Set Profile On's fourth byte.
    take.block(&[packet(0, 0, &[0x7E, 0x7F, 0x0D])]);
    assert_eq!(take.found(), []);
}

#[test]
fn a_place_that_settle_sent_isn_t_undone_when_the_tick_s_own_copy_doesn_t_fit() {
    let changes = Queue::<CHANGES>::new();
    let filler =
        encode(&Offer::channel(MPE, 0, 1, false), Kind::Listed, 0).expect("an address on the wire");
    for _ in 1..CHANGES {
        assert!(changes.push_whole(&[filler]));
    }
    let piano_on = Offer::channel(PIANO, 0, 0, true);
    let piano_off = Offer {
        on: false,
        ..piano_on
    };
    // A block passed a Set Profile Off at its frame and the plugin granted
    // it, so the tick sends the piano off in the queue's last slot.
    let (mut places, mut settled) = (vec![piano_off], Vec::new());
    let mut fresh = vec![piano_off];
    settle(&mut places, &fresh, &changes, 1, &mut settled);
    assert_eq!(places, []);
    // The tick's own copy of the change would find no room, and the
    // processor was sent the piano off, so the next tick starts from off.
    pass_changes(&[piano_on], &mut fresh, &changes, 1, &settled);
    assert_eq!(fresh, [piano_off]);
    // The same for a profile that left the list.
    let (mut places, mut fresh) = (vec![piano_on], Vec::new());
    let _ = changes.drain(|_| {});
    for _ in 1..CHANGES {
        assert!(changes.push_whole(&[filler]));
    }
    settle(&mut places, &fresh, &changes, 2, &mut settled);
    pass_changes(&[piano_on], &mut fresh, &changes, 2, &settled);
    assert_eq!(fresh, [], "its removal was sent");
}

/// Returns the saved state of a plugin without parameters, for a tick that
/// finds no preset current.
fn no_state() -> SavedState {
    let set = hapto_params::ParamSetBuilder::new().build();
    SavedState::new(&set, &hapto_session::Session::new(&set))
}

/// Every order of blocks and ticks, one step at a time.
mod protocol;
