//! Tests of MIDI-CI's queues on each thread:
//! - The take of MIDI-CI from a block: a message split across blocks, a
//!   real-time message inside one, another message that cuts one, a first
//!   packet of fewer than three bytes, other SysEx and other groups, a
//!   packet that doesn't fit the inbox, and the port that each message
//!   keeps, port 0 where the block names none.
//! - A reply's destination through the replies' queue, every port for a
//!   message to the broadcast MUID, and a list of destinations that stops
//!   at its room.
//! - The offers that reach the processor: the first at each place, only the
//!   changes that it acts on, and a change that waits for room.
//! - A block's status while MIDI-CI waits for the tick or its replies wait
//!   for a block.

use super::*;
use hapto_ci::ProfileId;

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const MPE: ProfileId = ProfileId::standard(0x31, 0x00, 0x01, 0x01);
const DRUMS: ProfileId = ProfileId::standard(0x22, 0x00, 0x01, 0x01);

/// A Discovery's first 14 bytes, which take three packets.
const CI: [u8; 14] = [
    0x7E, 0x7F, 0x0D, 0x70, 0x02, 1, 2, 3, 4, 0x7F, 0x7F, 0x7F, 0x7F, 0,
];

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

/// The audio thread's side of the take, with an inbox of `N` packets.
struct Take<const N: usize> {
    taking: Taking,
    inbox: Queue<N>,
    taken: AtomicU32,
}

impl<const N: usize> Take<N> {
    fn new() -> Self {
        Take {
            taking: Taking::default(),
            inbox: Queue::new(),
            taken: AtomicU32::new(0),
        }
    }

    /// Takes MIDI-CI out of a block of `events`, and returns what stayed.
    fn block(&mut self, events: &[Event]) -> Vec<[u32; 4]> {
        let mut list = EventList::with_capacity(64);
        for &event in events {
            list.push(event);
        }
        take_ci(&mut list, &[], &mut self.taking, &self.inbox, &self.taken);
        words(list.as_slice())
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
        let packet = encode(&offer).expect("an address on the wire");
        assert_eq!(decode(&packet), Some(offer));
    }
    assert_eq!(encode(&Offer::channel(MPE, 0, 16, true)), None);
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
    let mut offers = Vec::new();
    let _ = changes.drain(|packet| offers.extend(decode(&packet)));
    offers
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
    pass_changes(&before, &mut fresh, &changes);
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
fn a_profile_that_stays_off_is_not_passed() {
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
    pass_changes(&before, &mut fresh, &changes);
    assert!(passed(&changes).is_empty());
}

#[test]
fn a_change_that_doesn_t_fit_the_queue_is_passed_at_the_next_tick() {
    let changes = Queue::<CHANGES>::new();
    let filler = encode(&Offer::channel(PIANO, 0, 0, true)).expect("an address on the wire");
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
    pass_changes(&before, &mut fresh, &changes);
    // None fit, so what the processor was sent stays as it was.
    assert_eq!(fresh, [mpe, Offer { on: false, ..drums }, piano]);
    let _ = changes.drain(|_| {});
    let mut again = now.clone();
    pass_changes(&fresh, &mut again, &changes);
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
/// set `in_band`.
fn queues(in_band: bool) -> CiQueues {
    CiQueues {
        answers: true,
        in_band: AtomicBool::new(in_band),
        inbox: Queue::new(),
        replies: Queue::new(),
        changes: Queue::new(),
        taken: AtomicU32::new(0),
        answered: AtomicU32::new(0),
        pushed: AtomicU32::new(0),
        sent: AtomicU32::new(0),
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
    queues.take(&mut events, &[], &mut Taking::default());
    assert_eq!(queues.status(Status::Sleep), Status::Continue);
    // The tick reads what was taken and pushes a reply.
    let asked = queues.taken.load(Ordering::Acquire);
    let _ = queues.inbox.drain(|_| {});
    push_reply(&queues, &mut Vec::new(), 0, &CI, To::Port(0));
    queues.answered.store(asked, Ordering::Release);
    assert_eq!(queues.status(Status::Tail), Status::Continue);
    // The next block sends it.
    let mut out = EventList::with_capacity(8);
    assert_eq!(queues.send_replies(&mut out, &mut Vec::new()), 3);
    assert_eq!(queues.status(Status::Sleep), Status::Sleep);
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
    take_ci(&mut list, &[5, 5], taking, inbox, taken);
    let mut list = EventList::with_capacity(8);
    list.push(ci[2]);
    list.push(NOTE);
    take_ci(&mut list, &[2, 2], taking, inbox, taken);
    assert_eq!(words(list.as_slice()), words(&[NOTE]));
    let mut ports = Vec::new();
    let _ = take.inbox.drain(|packet| ports.push(packet.offset));
    assert_eq!(ports, [5, 5, 5], "each packet on its message's port");
}

#[test]
fn a_reply_comes_out_of_its_queue_with_its_destination() {
    let queues = queues(true);
    push_reply(&queues, &mut Vec::new(), 0, &CI, To::Port(7));
    push_reply(&queues, &mut Vec::new(), 0, &CI, To::Every);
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
    take_ci(&mut list, &[], &mut take.taking, &take.inbox, &take.taken);
    let mut ports = Vec::new();
    let _ = take.inbox.drain(|packet| ports.push(packet.offset));
    assert_eq!(ports, vec![0; ci.len()]);
}

#[test]
fn the_destinations_stop_at_their_room() {
    let queues = queues(true);
    push_reply(&queues, &mut Vec::new(), 0, &CI, To::Port(7));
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
    assert_eq!(destination(&report, To::Port(3)), To::Every);
    let mut reply = report.clone();
    reply.splice(9..13, [1, 2, 3, 4]);
    assert_eq!(destination(&reply, To::Port(3)), To::Port(3));
    assert_eq!(destination(&[0x7E], To::Port(3)), To::Port(3), "too short");
}
