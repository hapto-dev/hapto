//! Tests of the reports that a block sends:
//! - A request goes through the queue's packet whole, with its port and its
//!   sequence number, at every address and with every field at its widest.
//! - A message's key sorts a group's system messages first, then each
//!   channel in turn, its kinds in the order of their bits, and leaves out a
//!   channel, a group or an address that the request doesn't cover.
//! - A note-on's note-off names its note, and no other message has one.
//! - A message counts the packets that it takes for the block's host: as
//!   MIDI 1.0, as MIDI 2.0, or the larger where the host may take either. A
//!   report to MIDI 1.0 leaves out the per-note kinds, and counts the null
//!   parameter number after each channel's run of registered or assignable
//!   controllers.
//! - The main thread cancels a queued report from a MUID that the responder
//!   no longer has, or to an initiator that an Invalidate MUID named, and no
//!   other, and forgets the reports that blocks have answered.
//! - Under a shell's budget of reply packets, a report larger than the budget
//!   gets NAK 0x20, and one within it goes out whole.

use super::*;
use crate::layout::AnyLayout;
use crate::{Block, Status};

/// Returns a request at `address` on group 1 for `kinds`, on groups 1 and 2,
/// of channels 1 to 4.
fn request(address: Address, kinds: ReportKinds) -> ReportRequest {
    let mut request = ReportRequest::new(address, hapto_ci::report::FULL, kinds);
    request.group = 1;
    request.responder = Muid::from_random(0x0123_4567);
    request.initiator = Muid::new(0x0FFF_FFFE).expect("28 bits");
    (request.first_group, request.groups, request.channels) = (1, 2, 0x000F);
    request
}

/// Returns a MIDI 2.0 packet of `message` on `channel` of `group`.
fn voice(group: u8, channel: u8, message: ChannelMessage) -> Event {
    ChannelVoice {
        group,
        channel,
        message,
    }
    .event(0)
}

fn control(group: u8, channel: u8, controller: u8) -> Event {
    voice(
        group,
        channel,
        ChannelMessage::ControlChange {
            controller,
            value: 1,
        },
    )
}

/// Returns the key of `event` in a report for `asked`, if it keeps it.
fn key_of(event: &Event, asked: &ReportRequest) -> Option<u32> {
    place(event, asked).map(key)
}

#[test]
fn a_request_goes_through_its_packet_whole() {
    for address in [Address::Channel(15), Address::Group, Address::FunctionBlock] {
        for control in [0x00, 0x01, 0x7F] {
            let mut sent = request(address, ReportKinds::ALL);
            sent.control = control;
            (sent.channels, sent.first_group, sent.groups) = (0x8421, 15, 16);
            let packet = encode(&sent, 0xFF, 31).expect("an address on the wire");
            assert_eq!(decode(&packet), Some((sent, 0xFF, 31 & SEQUENCE)));
        }
    }
    let past = request(Address::Channel(16), ReportKinds::ALL);
    assert_eq!(encode(&past, 0, 0), None);
}

#[test]
fn a_key_sorts_system_messages_then_each_channel_s_kinds_in_order() {
    let asked = request(Address::FunctionBlock, ReportKinds::ALL);
    let song_position = Event::new(0, [0x11F2_0000, 0, 0, 0]);
    let on = ChannelMessage::NoteOn {
        note: 60,
        velocity: 1,
        attribute: Attribute::NONE,
    };
    let in_order = [
        song_position,
        voice(1, 0, ChannelMessage::PitchBend { value: 0 }),
        control(1, 0, 39),
        control(1, 0, 64),
        voice(1, 0, on),
        control(1, 3, 1),
        Event::new(0, [0x12F3_0100, 0, 0, 0]),
        control(2, 0, 1),
    ];
    let mut keys: Vec<u32> = in_order
        .iter()
        .map(|event| key_of(event, &asked).expect("covered"))
        .collect();
    let sorted = {
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        sorted
    };
    assert_eq!(keys, sorted);
    keys.dedup();
    assert_eq!(keys.len(), in_order.len(), "each a place of its own");
    // Control changes below 64 share a place, which the index orders.
    let (first, second) = (control(1, 0, 33), control(1, 0, 1));
    assert_eq!(key_of(&first, &asked), key_of(&second, &asked));
}

#[test]
fn a_key_leaves_out_what_the_request_does_not_cover() {
    let notes = request(Address::Group, ReportKinds::NOTES);
    let on = |group, channel| {
        voice(
            group,
            channel,
            ChannelMessage::NoteOn {
                note: 60,
                velocity: 1,
                attribute: Attribute::NONE,
            },
        )
    };
    assert!(key_of(&on(1, 3), &notes).is_some());
    assert_eq!(key_of(&on(1, 4), &notes), None, "a channel that isn't used");
    assert_eq!(key_of(&on(2, 0), &notes), None, "another group");
    let all = request(Address::Channel(2), ReportKinds::ALL);
    assert_eq!(key_of(&control(1, 1, 7), &all), None, "another channel");
    let system = request(Address::FunctionBlock, ReportKinds::ALL);
    assert_eq!(
        key_of(&Event::new(0, [0x13F2_0000, 0, 0, 0]), &system),
        None,
        "a group past the function block's"
    );
}

#[test]
fn a_note_on_s_note_off_names_its_note() {
    let on = voice(
        3,
        9,
        ChannelMessage::NoteOn {
            note: 61,
            velocity: 0x1234,
            attribute: Attribute::pitch(61.5),
        },
    );
    let off = note_off(&on).expect("a note-off");
    let decoded = off.channel_voice().expect("MIDI 2.0");
    assert_eq!((decoded.group, decoded.channel), (3, 9));
    assert_eq!(
        decoded.message,
        ChannelMessage::NoteOff {
            note: 61,
            velocity: RELEASE,
            attribute: Attribute::NONE,
        }
    );
    assert_eq!(note_off(&control(0, 0, 7)), None);
}

#[test]
fn a_message_counts_the_packets_that_it_takes_for_the_block_s_host() {
    let asked = request(Address::FunctionBlock, ReportKinds::ALL);
    let report = |protocol| Report::new(asked, To::Port(0), protocol);
    let registered = voice(
        0,
        0,
        ChannelMessage::RegisteredController {
            bank: 0,
            index: 0,
            value: 0,
        },
    );
    let program = voice(
        0,
        0,
        ChannelMessage::ProgramChange {
            program: 1,
            bank: Some(hapto_ump::Bank { msb: 0, lsb: 1 }),
        },
    );
    let entry = control(0, 0, 6);
    let pitch = voice(
        0,
        0,
        ChannelMessage::PerNotePitchBend { note: 60, value: 0 },
    );
    let counts = |protocol| {
        let report = report(protocol);
        [&registered, &program, &entry, &control(0, 0, 7), &pitch]
            .map(|event| report.packets(event))
    };
    assert_eq!(counts(OutProtocol::Midi1), [4, 3, 3, 1, 0]);
    assert_eq!(counts(OutProtocol::Midi2), [1; 5]);
    assert_eq!(counts(OutProtocol::Either), [4, 3, 3, 1, 1]);
    assert_eq!(
        report(OutProtocol::Midi1).request.kinds.note,
        ReportKinds::NOTES.note | ReportKinds::POLY_PRESSURE.note
    );
    assert_eq!(report(OutProtocol::Midi2).request.kinds, ReportKinds::ALL);
}

#[test]
fn a_report_to_midi_1_0_counts_a_null_number_after_each_run_of_parameter_numbers() {
    let asked = request(Address::FunctionBlock, ReportKinds::ALL);
    let registered = |channel, index| {
        voice(
            1,
            channel,
            ChannelMessage::RegisteredController {
                bank: 0,
                index,
                value: 0,
            },
        )
    };
    let assignable = voice(
        1,
        1,
        ChannelMessage::AssignableController {
            bank: 0,
            index: 7,
            value: 0,
        },
    );
    let needed = |events: &[Event]| {
        let mut written = EventList::with_capacity(8);
        for &event in events {
            written.push(event);
        }
        let mut order = Vec::with_capacity(8);
        Report::new(asked, To::Port(0), OutProtocol::Midi1).order(&written, &mut order)
    };
    let framing = needed(&[]);
    // Two registered controllers on channel 1 make one run, and channel 2's
    // registered and assignable controllers one run each: four control
    // changes for each controller, and two for each run's null number.
    let events = [
        registered(0, 0),
        registered(0, 1),
        registered(1, 0),
        assignable,
    ];
    assert_eq!(needed(&events), framing + 4 * 4 + 3 * 2);
}

#[test]
fn the_main_thread_cancels_a_stale_report_and_no_other() {
    let reports = Reports::new();
    let mut queued = Vec::with_capacity(REPORTS);
    let responder = Muid::from_random(1);
    let (first, second) = (Muid::from_random(2), Muid::from_random(3));
    for initiator in [first, second, second] {
        let mut asked = request(Address::FunctionBlock, ReportKinds::ALL);
        (asked.responder, asked.initiator) = (responder, initiator);
        assert!(reports.push(&asked, 0, &mut queued));
    }
    assert!(reports.waiting());
    reports.cancel(&mut queued, responder, Some(first));
    assert_eq!(reports.cancelled.load(Ordering::Relaxed), 0b001);
    assert_eq!(queued.len(), 2);
    // A block answers the first two, the first as cancelled.
    reports.answered.store(2, Ordering::Relaxed);
    reports.cancel(&mut queued, responder, None);
    assert_eq!(queued.len(), 1, "the answered one forgotten");
    // A new MUID cancels what waits from the old one.
    reports.cancel(&mut queued, Muid::from_random(4), None);
    assert_eq!(reports.cancelled.load(Ordering::Relaxed), 0b101);
    assert!(queued.is_empty());
}

/// Reports a control change for each of its controllers on channel 1 of
/// group 2, which the test's requests cover.
struct Controls(&'static [u8]);

impl Processor for Controls {
    type Layout = AnyLayout;

    fn process(&mut self, _: Block<'_, AnyLayout>) -> Status {
        Status::Sleep
    }

    fn report(&self, report: &mut MidiReport<'_>) {
        for &controller in self.0 {
            report.send_packet(control(1, 0, controller));
        }
    }
}

#[test]
fn under_a_budget_a_larger_report_gets_nak_0x20_and_a_smaller_one_goes_out_whole() {
    // Thirty controllers that hold a value, so the report keeps them all.
    const HELD: [u8; 30] = [
        20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 102, 103, 104, 105, 106, 107, 108, 109,
        110, 111, 112, 113, 114, 115, 116, 117, 118, 119,
    ];
    let asked = request(Address::FunctionBlock, ReportKinds::ALL);
    let refusal = asked.nak(nak::TERMINATE);
    let nak = SysEx7::count(refusal.wire_len().expect("a NAK"));
    for (limit, refused) in [(16, true), (96, false)] {
        let reports = Reports::new();
        let mut queued = Vec::with_capacity(REPORTS);
        assert!(reports.push(&asked, 0, &mut queued));
        let mut out = EventList::with_capacity(ROOM);
        let mut to = Vec::with_capacity(ROOM);
        let mut room = ReportRoom::new();
        let taken = send_reports(
            &reports,
            &mut room,
            &Controls(&HELD),
            &mut out,
            &mut to,
            0,
            limit,
        );
        assert!(!reports.waiting(), "answered under a budget of {limit}");
        assert_eq!(out.as_slice().len(), taken);
        assert!(taken <= limit);
        if refused {
            assert_eq!(taken, nak, "the NAK alone");
        } else {
            assert!(taken > HELD.len(), "the report whole, framed");
        }
    }
}
