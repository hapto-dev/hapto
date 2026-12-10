use hapto_host::Event;
use hapto_host::vst3::BusEvent;
use hapto_ump::{
    Attribute, ChannelMessage, ChannelVoice, Midi1Message, Midi1Voice, SysEx7, SysExForm,
};

use super::{ROOM, ToVst3, from_vst3};

/// A translation for a plugin whose proxy for channel `c`'s controller `n`
/// is `1000 + c * 130 + n`, and that has none for controller 99.
fn translation() -> ToVst3 {
    ToVst3::new(|channel, controller| {
        (controller != 99).then(|| 1000 + u32::from(channel) * 130 + u32::from(controller))
    })
}

fn midi1(offset: u32, channel: u8, message: Midi1Message) -> Event {
    Midi1Voice {
        group: 0,
        channel,
        message,
    }
    .event(offset)
}

fn midi2(offset: u32, channel: u8, message: ChannelMessage) -> Event {
    ChannelVoice {
        group: 0,
        channel,
        message,
    }
    .event(offset)
}

/// What one block makes of `midi` and `changes`: its events and its queues.
type Played = (Vec<BusEvent<'static>>, Vec<(u32, Vec<(i32, f64)>)>);

fn play(to: &mut ToVst3, midi: &[Event], changes: &[(u32, f64)]) -> Played {
    to.block(midi, changes, |events, queues| {
        let events = events
            .iter()
            .map(|event| match *event {
                // A test reads a SysEx message's length alone.
                BusEvent::SysEx { offset, bytes } => BusEvent::Controller {
                    offset,
                    channel: -1,
                    controller: 0,
                    value: i8::try_from(bytes.len()).unwrap_or(i8::MAX),
                    value2: 0,
                },
                other => other_static(other),
            })
            .collect();
        let queues = queues
            .iter()
            .map(|&(id, points)| (id, points.to_vec()))
            .collect();
        (events, queues)
    })
}

/// `event`, which holds no bytes, with any lifetime.
fn other_static(event: BusEvent<'_>) -> BusEvent<'static> {
    match event {
        BusEvent::NoteOn {
            offset,
            channel,
            pitch,
            velocity,
            tuning,
            id,
        } => BusEvent::NoteOn {
            offset,
            channel,
            pitch,
            velocity,
            tuning,
            id,
        },
        BusEvent::NoteOff {
            offset,
            channel,
            pitch,
            velocity,
            id,
        } => BusEvent::NoteOff {
            offset,
            channel,
            pitch,
            velocity,
            id,
        },
        BusEvent::Pressure {
            offset,
            channel,
            pitch,
            pressure,
            id,
        } => BusEvent::Pressure {
            offset,
            channel,
            pitch,
            pressure,
            id,
        },
        BusEvent::Expression {
            offset,
            id,
            kind,
            value,
        } => BusEvent::Expression {
            offset,
            id,
            kind,
            value,
        },
        BusEvent::Controller {
            offset,
            channel,
            controller,
            value,
            value2,
        } => BusEvent::Controller {
            offset,
            channel,
            controller,
            value,
            value2,
        },
        BusEvent::SysEx { .. } => unreachable!("mapped above"),
    }
}

#[test]
fn midi_1_notes_become_events_and_a_note_on_at_velocity_0_ends_the_note() {
    let mut to = translation();
    let midi = [
        midi1(
            0,
            2,
            Midi1Message::NoteOn {
                note: 60,
                velocity: 127,
            },
        ),
        midi1(
            5,
            2,
            Midi1Message::PolyPressure {
                note: 60,
                value: 127,
            },
        ),
        midi1(
            9,
            2,
            Midi1Message::NoteOn {
                note: 60,
                velocity: 0,
            },
        ),
    ];
    let (events, queues) = play(&mut to, &midi, &[]);
    assert_eq!(
        events,
        [
            BusEvent::NoteOn {
                offset: 0,
                channel: 2,
                pitch: 60,
                velocity: 1.0,
                tuning: 0.0,
                id: -1
            },
            BusEvent::Pressure {
                offset: 5,
                channel: 2,
                pitch: 60,
                pressure: 1.0,
                id: -1
            },
            BusEvent::NoteOff {
                offset: 9,
                channel: 2,
                pitch: 60,
                velocity: 0.0,
                id: -1
            },
        ]
    );
    assert!(queues.is_empty());
    assert_eq!(to.take_dropped(), 0);
}

#[test]
fn a_midi_2_note_keeps_its_velocity_and_its_pitch_attribute_as_tuning() {
    let mut to = translation();
    let on = ChannelMessage::NoteOn {
        note: 69,
        velocity: u16::MAX / 2,
        attribute: Attribute::pitch(69.5),
    };
    let (events, _) = play(&mut to, &[midi2(3, 0, on)], &[]);
    let [
        BusEvent::NoteOn {
            velocity, tuning, ..
        },
    ] = events[..]
    else {
        panic!("one note-on: {events:?}");
    };
    assert!((velocity - 0.5).abs() < 1e-4, "{velocity}");
    assert!(
        (tuning - 50.0).abs() < 1e-3,
        "50 cents above the key: {tuning}"
    );
}

#[test]
fn controllers_pressure_and_the_bend_move_their_proxies_at_their_frames() {
    let mut to = translation();
    let midi = [
        midi1(
            7,
            1,
            Midi1Message::ControlChange {
                controller: 7,
                value: 127,
            },
        ),
        midi1(
            2,
            1,
            Midi1Message::ControlChange {
                controller: 7,
                value: 0,
            },
        ),
        midi1(4, 0, Midi1Message::ChannelPressure { value: 127 }),
        midi1(4, 0, Midi1Message::PitchBend { value: 16383 }),
        midi2(
            6,
            0,
            ChannelMessage::ControlChange {
                controller: 1,
                value: u32::MAX,
            },
        ),
    ];
    let (events, queues) = play(&mut to, &midi, &[(5, 0.25)]);
    assert!(events.is_empty());
    assert_eq!(
        queues,
        [
            (5, vec![(0, 0.25)]),
            (1000 + 1, vec![(6, 1.0)]),
            (1000 + 128, vec![(4, 1.0)]),
            (1000 + 129, vec![(4, 1.0)]),
            (1000 + 130 + 7, vec![(2, 0.0), (7, 1.0)]),
        ],
        "a queue for each parameter, its points in frame order, the settings' at the start"
    );
}

#[test]
fn a_controller_with_no_proxy_and_a_midi_2_controller_with_no_vst3_form_are_counted() {
    let mut to = translation();
    let midi = [
        midi1(
            0,
            0,
            Midi1Message::ControlChange {
                controller: 99,
                value: 1,
            },
        ),
        midi2(
            0,
            0,
            ChannelMessage::AssignableController {
                bank: 0,
                index: 1,
                value: 2,
            },
        ),
        // A timing clock has no VST3 event, and no host passes one on.
        Event::new(0, [0x10F8_0000, 0, 0, 0]),
    ];
    let (events, queues) = play(&mut to, &midi, &[]);
    assert!(events.is_empty() && queues.is_empty());
    assert_eq!(to.take_dropped(), 2, "the clock is not counted");
    assert_eq!(to.take_dropped(), 0, "the count starts again");
}

#[test]
fn a_sysex_message_joined_from_its_packets_is_one_data_event() {
    let mut to = translation();
    let data: Vec<u8> = (0..10).collect();
    let midi = [
        SysEx7::new(0, SysExForm::Start, &data[..6]).event(1),
        SysEx7::new(0, SysExForm::End, &data[6..]).event(3),
    ];
    let (events, _) = play(&mut to, &midi, &[]);
    assert_eq!(
        events,
        [BusEvent::Controller {
            offset: 3,
            channel: -1,
            controller: 0,
            value: 12,
            value2: 0
        }],
        "framed by 0xF0 and 0xF7, at its last packet's frame"
    );
}

#[test]
fn events_go_in_frame_order_and_those_at_one_frame_keep_their_order() {
    let mut to = translation();
    let midi = [
        midi1(
            8,
            0,
            Midi1Message::NoteOn {
                note: 62,
                velocity: 64,
            },
        ),
        midi1(
            1,
            0,
            Midi1Message::NoteOn {
                note: 60,
                velocity: 64,
            },
        ),
        midi1(
            1,
            0,
            Midi1Message::NoteOff {
                note: 61,
                velocity: 0,
            },
        ),
    ];
    let (events, _) = play(&mut to, &midi, &[]);
    let pitches: Vec<i16> = events
        .iter()
        .map(|event| match *event {
            BusEvent::NoteOn { pitch, .. } | BusEvent::NoteOff { pitch, .. } => pitch,
            _ => -1,
        })
        .collect();
    assert_eq!(pitches, [60, 61, 62]);
}

#[test]
fn a_block_past_the_room_drops_and_counts_the_rest() {
    let mut to = translation();
    let midi: Vec<Event> = (0..ROOM + 3)
        .map(|_| {
            midi1(
                0,
                0,
                Midi1Message::NoteOn {
                    note: 60,
                    velocity: 1,
                },
            )
        })
        .collect();
    let (events, _) = play(&mut to, &midi, &[]);
    assert_eq!(events.len(), ROOM);
    assert_eq!(to.take_dropped(), 3);
}

/// Returns the packets that `event` becomes, or `None` for one with no MIDI
/// message.
fn out(event: BusEvent<'_>) -> Option<Vec<Event>> {
    let mut sent = Vec::new();
    from_vst3(event, |packet| sent.push(packet)).then_some(sent)
}

#[test]
fn the_plugin_s_notes_go_out_as_midi_2_and_its_controllers_as_midi_1() {
    let on = out(BusEvent::NoteOn {
        offset: 4,
        channel: 3,
        pitch: 64,
        velocity: 1.0,
        tuning: 0.0,
        id: 9,
    });
    let note = ChannelMessage::NoteOn {
        note: 64,
        velocity: u16::MAX,
        attribute: Attribute::NONE,
    };
    assert_eq!(on, Some(vec![midi2(4, 3, note)]));
    let bend = out(BusEvent::Controller {
        offset: 2,
        channel: 0,
        controller: 129,
        value: 0x7F,
        value2: 0x40,
    });
    assert_eq!(
        bend,
        Some(vec![midi1(2, 0, Midi1Message::PitchBend { value: 0x207F })])
    );
    let program = out(BusEvent::Controller {
        offset: 0,
        channel: 1,
        controller: 130,
        value: 5,
        value2: 0,
    });
    assert_eq!(
        program,
        Some(vec![midi1(
            0,
            1,
            Midi1Message::ProgramChange { program: 5 }
        )])
    );
}

#[test]
fn the_plugin_s_sysex_goes_out_as_sysex7_packets_and_a_note_expression_has_no_message() {
    let framed = [0xF0, 1, 2, 3, 4, 5, 6, 7, 0xF7];
    let packets = out(BusEvent::SysEx {
        offset: 6,
        bytes: &framed,
    })
    .expect("a message");
    let mut expected = Vec::new();
    SysEx7::packets(0, &framed[1..8], |words| {
        expected.push(Event::new(6, words))
    });
    assert_eq!(packets, expected);
    assert_eq!(packets.len(), 2, "seven bytes take two packets");
    assert_eq!(
        out(BusEvent::Expression {
            offset: 0,
            id: 1,
            kind: 0,
            value: 0.5
        }),
        None
    );
}
