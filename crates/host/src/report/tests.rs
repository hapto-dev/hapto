//! Tests of where each message goes in a report:
//! - Each of the fourteen kinds has the rank of its bit, a system message's
//!   among the system bitmap's and a channel's or a note's among theirs, and
//!   the report keeps it only while its kind is asked for.
//! - A typed message and the packet that it encodes to report the same kind.
//! - The report leaves out bank select, data entry, the parameter numbers,
//!   the control changes that act, note-offs, per-note management, relative
//!   controllers, SysEx and MIDI 1.0's packets.
//! - Control changes 0 to 63 keep the order sent, and 64 to 127 go by number.
//! - `MidiReport` keeps only what the request covers, so the rest takes no
//!   room.

use hapto_ci::{Address, ReportKinds, ReportRequest, report};
use hapto_midi::{Centred, Channel, Group, Key, Message, NoteKey, NoteOn, Pitch, Program};
use hapto_ump::{Attribute, ChannelMessage, ChannelVoice, Event, EventList};

use super::{MidiReport, Place, kind_of, place, rank};

/// Returns a MIDI 2.0 packet of `message` on channel 1 of group 1.
fn voice(message: ChannelMessage) -> Event {
    ChannelVoice {
        group: 0,
        channel: 0,
        message,
    }
    .event(0)
}

/// Returns a full report at the function block of `kinds`.
fn asking(kinds: ReportKinds) -> ReportRequest {
    ReportRequest::new(Address::FunctionBlock, report::FULL, kinds)
}

/// One packet of each kind that a report carries, with the kind and the
/// rank that it reports, in the order of the bitmaps' bits.
fn every_kind() -> [(Event, ReportKinds, u8); 14] {
    let on = ChannelMessage::NoteOn {
        note: 60,
        velocity: 1,
        attribute: Attribute::NONE,
    };
    [
        (
            Event::new(0, [0x10F1_1200, 0, 0, 0]),
            ReportKinds::MTC_QUARTER_FRAME,
            0,
        ),
        (
            Event::new(0, [0x10F2_0102, 0, 0, 0]),
            ReportKinds::SONG_POSITION,
            1,
        ),
        (
            Event::new(0, [0x10F3_0400, 0, 0, 0]),
            ReportKinds::SONG_SELECT,
            2,
        ),
        (
            voice(ChannelMessage::PitchBend { value: 1 }),
            ReportKinds::PITCH_BEND,
            0,
        ),
        (
            voice(ChannelMessage::ControlChange {
                controller: 7,
                value: 1,
            }),
            ReportKinds::CONTROL_CHANGE,
            1,
        ),
        (
            voice(ChannelMessage::RegisteredController {
                bank: 0,
                index: 0,
                value: 1,
            }),
            ReportKinds::REGISTERED,
            2,
        ),
        (
            voice(ChannelMessage::AssignableController {
                bank: 1,
                index: 2,
                value: 1,
            }),
            ReportKinds::ASSIGNABLE,
            3,
        ),
        (
            voice(ChannelMessage::ProgramChange {
                program: 3,
                bank: None,
            }),
            ReportKinds::PROGRAM,
            4,
        ),
        (
            voice(ChannelMessage::ChannelPressure { value: 1 }),
            ReportKinds::CHANNEL_PRESSURE,
            5,
        ),
        (voice(on), ReportKinds::NOTES, 6),
        (
            voice(ChannelMessage::PolyPressure { note: 60, value: 1 }),
            ReportKinds::POLY_PRESSURE,
            7,
        ),
        (
            voice(ChannelMessage::PerNotePitchBend { note: 60, value: 1 }),
            ReportKinds::NOTE_PITCH_BEND,
            8,
        ),
        (
            voice(ChannelMessage::RegisteredPerNoteController {
                note: 60,
                index: 74,
                value: 1,
            }),
            ReportKinds::NOTE_REGISTERED,
            9,
        ),
        (
            voice(ChannelMessage::AssignablePerNoteController {
                note: 60,
                index: 1,
                value: 1,
            }),
            ReportKinds::NOTE_ASSIGNABLE,
            10,
        ),
    ]
}

#[test]
fn each_kind_has_the_rank_of_its_bit_and_goes_only_where_it_is_asked_for() {
    for (index, (event, kind, rank)) in every_kind().into_iter().enumerate() {
        let system = index < 3;
        let place = place(&event, &asking(kind)).expect("asked for");
        assert_eq!(place.rank, rank, "{kind:?}");
        assert_eq!(place.lane, if system { 0 } else { 1 }, "{kind:?}");
        let others = ReportKinds {
            system: ReportKinds::ALL.system & !kind.system,
            channel: ReportKinds::ALL.channel & !kind.channel,
            note: ReportKinds::ALL.note & !kind.note,
        };
        assert_eq!(super::place(&event, &asking(others)), None, "{kind:?}");
    }
}

#[test]
fn a_message_and_the_packet_that_it_encodes_to_report_the_same_kind() {
    let (group, channel) = (Group::FIRST, Channel::FIRST);
    let note = NoteKey::new(Key::A4);
    let messages = [
        Message::NoteOn(NoteOn::new(Key::A4, 0.5)),
        Message::NotePressure { note, value: 0.5 },
        Message::NoteBend {
            note,
            value: Centred::CENTRE,
        },
        Message::NotePitch {
            note,
            pitch: Pitch::new(69.5),
        },
        Message::NoteControl {
            note,
            controller: 74,
            value: 0.5,
        },
        Message::NoteAssignable {
            note,
            index: 1,
            value: 0.5,
        },
        Message::Bend {
            group,
            channel,
            value: Centred::CENTRE,
        },
        Message::BendRange {
            group,
            channel,
            semitones: 12.0,
        },
        Message::Pressure {
            group,
            channel,
            value: 0.5,
        },
        Message::Control {
            group,
            channel,
            controller: 7,
            value: 0.5,
        },
        Message::Registered {
            group,
            channel,
            bank: 0,
            index: 1,
            value: 0.5,
        },
        Message::Assignable {
            group,
            channel,
            bank: 0,
            index: 1,
            value: 0.5,
        },
        Message::Program {
            group,
            channel,
            program: Program::from_wire(3),
            bank: Some(2),
        },
    ];
    for message in messages {
        let (kind, ..) = kind_of(&message).expect("a kind");
        let packets = hapto_midi::packets_of([(0, message)]);
        let voice = packets[0].channel_voice().expect("MIDI 2.0");
        assert_eq!(
            rank(&voice.message).map(|(_, kind, _)| kind),
            Some(kind),
            "{message:?}"
        );
    }
}

#[test]
fn a_report_leaves_out_what_holds_no_state_that_it_carries() {
    let all = asking(ReportKinds::ALL);
    for controller in [0, 6, 32, 38, 98, 99, 100, 101, 120, 121, 123] {
        let control = voice(ChannelMessage::ControlChange {
            controller,
            value: 1,
        });
        assert_eq!(place(&control, &all), None, "{controller}");
    }
    for controller in [1, 7, 31, 33, 64, 97, 102, 119, 122, 124, 125, 126, 127] {
        let control = voice(ChannelMessage::ControlChange {
            controller,
            value: 1,
        });
        assert!(place(&control, &all).is_some(), "{controller}");
    }
    let others = [
        voice(ChannelMessage::NoteOff {
            note: 60,
            velocity: 1,
            attribute: Attribute::NONE,
        }),
        voice(ChannelMessage::PerNoteManagement {
            note: 60,
            detach: true,
            reset: true,
        }),
        voice(ChannelMessage::RelativeRegisteredController {
            bank: 0,
            index: 0,
            change: 1,
        }),
        Event::new(0, [0x3016_7E7F, 0x0D70_0200, 0, 0]),
        Event::new(0, [0x20B0_0740, 0, 0, 0]),
        Event::new(0, [0x10F8_0000, 0, 0, 0]),
    ];
    for event in others {
        assert_eq!(place(&event, &all), None, "{event:x?}");
    }
}

#[test]
fn control_changes_below_64_keep_the_order_sent_and_the_rest_go_by_number() {
    let all = asking(ReportKinds::ALL);
    let number = |controller| {
        let control = voice(ChannelMessage::ControlChange {
            controller,
            value: 1,
        });
        place(&control, &all).map(|place: Place| place.number)
    };
    assert_eq!([1, 33, 7, 39, 63].map(number), [Some(0); 5]);
    assert_eq!([64, 74, 127].map(number), [Some(64), Some(74), Some(127)]);
}

#[test]
fn a_report_keeps_only_what_its_request_covers_so_the_rest_takes_no_room() {
    let kinds = ReportKinds::CONTROL_CHANGE | ReportKinds::NOTES;
    let request = ReportRequest::new(Address::Channel(1), report::FULL, kinds);
    let mut kept = EventList::with_capacity(2);
    let mut report = MidiReport::new(&request, &mut kept);
    let group = Group::FIRST;
    let at = |number| Channel::number(number);
    for number in 1..=16 {
        let channel = at(number);
        report.send(Message::Control {
            group,
            channel,
            controller: 7,
            value: 0.5,
        });
        report.send(Message::Pressure {
            group,
            channel,
            value: 0.5,
        });
    }
    let mut off = NoteOn::new(Key::A4, 0.5);
    off.channel = at(2);
    report.send(Message::NoteOff(off.off(0.5)));
    report.send(Message::SysEx {
        group,
        data: &[0x7D, 1],
    });
    // Song Position, which a report at a channel doesn't ask for, and MIDI
    // 1.0's control change on channel 2.
    report.send_packet(Event::new(0, [0x10F2_0102, 0, 0, 0]));
    report.send_packet(Event::new(0, [0x20B1_0740, 0, 0, 0]));
    report.send(off);
    assert!(!report.covers_group(group), "no system message asked for");
    assert_eq!(
        kept.dropped(),
        0,
        "the list's room of two held what it kept"
    );
    let kept: Vec<u32> = kept.as_slice().iter().map(|event| event.words[0]).collect();
    assert_eq!(kept, [0x40B1_0700, 0x4091_4500]);
    let system = ReportRequest::new(Address::FunctionBlock, report::FULL, ReportKinds::ALL);
    let mut sent = EventList::with_capacity(1);
    assert!(MidiReport::new(&system, &mut sent).covers_group(group));
}
