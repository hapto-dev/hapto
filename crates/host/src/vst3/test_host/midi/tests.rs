//! Tests of what the VST3 test host makes of MIDI for a plugin: notes as
//! events, controllers as points on the plugin's proxies, a registered
//! controller that the plugin ties to a parameter as points on it, SysEx as
//! data events, and a count of what VST3 has no event for.

use hapto_params::host_id;
use hapto_ump::scale::unit_of_32;
use hapto_ump::{
    Attribute, Bank, ChannelMessage, ChannelVoice, Event, Midi1Message, Midi1Voice, Origin, SysEx7,
};

use super::super::{BusEvent, EVENTS, POINTS, QUEUES};
use super::HostMidi;
use crate::RegisteredController;
use crate::engine::SYSEX_BYTES;

/// The proxy id that the tests' plugin maps to `channel`'s `controller`.
fn proxy(channel: i16, controller: i16) -> u32 {
    1000 + u32::try_from(channel * 130 + controller).expect("in range")
}

/// The translation for a plugin that maps a proxy to each controller.
fn translation() -> HostMidi {
    HostMidi::new(
        1,
        &[],
        |channel, controller| Some(proxy(channel, controller)),
        &[],
        EVENTS,
    )
}

/// A MIDI 1.0 packet of `message` on `channel`, at `offset`.
fn midi1(offset: u32, channel: u8, message: Midi1Message) -> Event {
    Midi1Voice {
        group: 0,
        channel,
        message,
    }
    .event(offset)
}

/// A MIDI 2.0 packet of `message` on `channel`, at `offset`.
fn midi2(offset: u32, channel: u8, message: ChannelMessage) -> Event {
    ChannelVoice {
        group: 0,
        channel,
        message,
    }
    .event(offset)
}

/// Each queue of a block: a parameter's id and its points.
type Queues = Vec<(u32, Vec<(i32, f64)>)>;

/// Reads `midi` and `changes` as one block, and returns its events, its
/// queues and how many packets reached the plugin in no form.
fn play<'a>(
    host: &'a mut HostMidi,
    midi: &[Event],
    changes: &[(u32, f64)],
) -> (Vec<BusEvent<'a>>, Queues, u32) {
    host.read(midi, changes);
    let dropped = host.take_dropped();
    let host: &'a HostMidi = host;
    let mut sysex: &[u8] = &host.sysex;
    let events = host
        .events()
        .filter_map(|event| BusEvent::from_vst(&event, &mut sysex))
        .collect();
    let queues = host
        .queues()
        .map(|(id, points)| (id, points.to_vec()))
        .collect();
    (events, queues, dropped)
}

#[test]
fn midi_1_notes_reach_the_plugin_divided_by_127_and_a_note_on_at_velocity_0_ends_the_note() {
    let mut host = translation();
    let midi = [
        midi1(
            1,
            2,
            Midi1Message::NoteOn {
                note: 60,
                velocity: 100,
            },
        ),
        midi1(
            2,
            2,
            Midi1Message::NoteOn {
                note: 60,
                velocity: 0,
            },
        ),
        midi1(
            3,
            2,
            Midi1Message::NoteOff {
                note: 62,
                velocity: 64,
            },
        ),
        midi1(
            4,
            2,
            Midi1Message::PolyPressure {
                note: 62,
                value: 127,
            },
        ),
    ];
    let (events, queues, dropped) = play(&mut host, &midi, &[]);
    assert_eq!(
        events,
        [
            BusEvent::NoteOn {
                offset: 1,
                channel: 2,
                pitch: 60,
                velocity: 100.0 / 127.0,
                tuning: 0.0,
                id: -1
            },
            BusEvent::NoteOff {
                offset: 2,
                channel: 2,
                pitch: 60,
                velocity: 0.0,
                id: -1
            },
            BusEvent::NoteOff {
                offset: 3,
                channel: 2,
                pitch: 62,
                velocity: 64.0 / 127.0,
                id: -1
            },
            BusEvent::Pressure {
                offset: 4,
                channel: 2,
                pitch: 62,
                pressure: 1.0,
                id: -1
            },
        ]
    );
    assert!(queues.is_empty());
    assert_eq!(dropped, 0);
}

#[test]
fn a_midi_2_note_keeps_its_velocity_and_tuning_and_velocity_0_sounds_at_the_lowest_step() {
    let mut host = translation();
    let midi = [
        midi2(
            0,
            1,
            ChannelMessage::NoteOn {
                note: 60,
                velocity: 0x8000,
                attribute: Attribute::pitch(60.25),
            },
        ),
        midi2(
            1,
            1,
            ChannelMessage::NoteOn {
                note: 61,
                velocity: 0,
                attribute: Attribute::NONE,
            },
        ),
    ];
    let (events, ..) = play(&mut host, &midi, &[]);
    let [
        BusEvent::NoteOn {
            velocity, tuning, ..
        },
        BusEvent::NoteOn {
            velocity: lowest, ..
        },
    ] = events[..]
    else {
        panic!("two notes: {events:?}");
    };
    let half = f32::from(0x8000_u16) / f32::from(u16::MAX);
    assert!((velocity - half).abs() < 1e-6, "{velocity}");
    assert!(
        (tuning - 25.0).abs() < 1e-3,
        "a quarter of a semitone up: {tuning}"
    );
    assert_eq!(lowest, 1.0 / 127.0, "a MIDI 2.0 note at 0 still sounds");
}

#[test]
fn an_attribute_of_a_note_with_no_host_id_is_counted_and_its_note_still_plays() {
    let mut host = translation();
    let note = midi2(
        0,
        0,
        ChannelMessage::NoteOn {
            note: 60,
            velocity: 0xFFFF,
            attribute: Attribute { kind: 1, data: 5 },
        },
    );
    let (events, _, dropped) = play(&mut host, &[note], &[]);
    let [BusEvent::NoteOn { id: -1, .. }] = events[..] else {
        panic!("the note alone: {events:?}");
    };
    assert_eq!(dropped, 1, "the attribute, which VST3 puts on a host id");
}

#[test]
fn an_attribute_of_a_note_with_a_host_id_follows_its_note_on_and_leads_its_note_off() {
    let mut host = translation();
    let named = |packet: Event| Event {
        origin: Origin::Note { id: 7 },
        ..packet
    };
    let midi = [
        named(midi2(
            0,
            0,
            ChannelMessage::NoteOn {
                note: 60,
                velocity: 0xFFFF,
                attribute: Attribute { kind: 1, data: 5 },
            },
        )),
        named(midi2(
            1,
            0,
            ChannelMessage::NoteOff {
                note: 60,
                velocity: 0,
                attribute: Attribute { kind: 2, data: 9 },
            },
        )),
    ];
    let (events, _, dropped) = play(&mut host, &midi, &[]);
    let [
        BusEvent::NoteOn { id: 7, .. },
        BusEvent::IntExpression {
            id: 7, value: 5, ..
        },
        BusEvent::IntExpression {
            id: 7, value: 9, ..
        },
        BusEvent::NoteOff { id: 7, .. },
    ] = events[..]
    else {
        panic!("each note event with its attribute: {events:?}");
    };
    assert_eq!(dropped, 0);
}

#[test]
fn a_note_that_a_device_sent_as_midi_1_reaches_the_plugin_as_a_midi_1_host_sends_it() {
    let mut host = translation();
    // The device layer upgrades a MIDI 1.0 note-on at velocity 64.
    let upgraded = Event {
        origin: Origin::Midi1,
        ..midi2(
            0,
            0,
            ChannelMessage::NoteOn {
                note: 60,
                velocity: 0x8000,
                attribute: Attribute::NONE,
            },
        )
    };
    let (events, ..) = play(&mut host, &[upgraded], &[]);
    let [BusEvent::NoteOn { velocity, .. }] = events[..] else {
        panic!("one note: {events:?}");
    };
    assert_eq!(velocity, 64.0 / 127.0, "as a host divides MIDI 1.0's 64");
}

#[test]
fn controllers_pressure_and_the_bend_move_their_proxies_at_their_frames() {
    let mut host = translation();
    let midi = [
        midi1(
            3,
            1,
            Midi1Message::ControlChange {
                controller: 7,
                value: 127,
            },
        ),
        midi1(5, 1, Midi1Message::ChannelPressure { value: 0 }),
        midi1(6, 1, Midi1Message::PitchBend { value: 0x2000 }),
        midi1(
            1,
            1,
            Midi1Message::ControlChange {
                controller: 7,
                value: 0,
            },
        ),
        // A MIDI 2.0 controller reaches its proxy at MIDI 1.0's 7 bits.
        midi2(
            8,
            1,
            ChannelMessage::ControlChange {
                controller: 7,
                value: u32::MAX / 2,
            },
        ),
    ];
    let (events, queues, dropped) = play(&mut host, &midi, &[]);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(
        queues,
        [
            (proxy(1, 7), vec![(1, 0.0), (3, 1.0), (8, 63.0 / 127.0)]),
            (proxy(1, 128), vec![(5, 0.0)]),
            (proxy(1, 129), vec![(6, 8192.0 / 16383.0)]),
        ]
    );
    assert_eq!(dropped, 0);
}

#[test]
fn an_rpn_and_an_nrpn_reach_the_proxies_of_the_four_controllers_that_carry_them() {
    let mut host = translation();
    let registered = ChannelMessage::RegisteredController {
        bank: 0,
        index: 0,
        value: 12 << 25,
    };
    let assignable = ChannelMessage::AssignableController {
        bank: 2,
        index: 5,
        value: 1 << 25,
    };
    let upgraded = Event {
        origin: Origin::Midi1,
        ..midi2(0, 0, registered)
    };
    let (events, queues, dropped) = play(&mut host, &[upgraded, midi2(1, 3, assignable)], &[]);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(dropped, 0);
    let points: Vec<(u32, (i32, f64))> = queues
        .iter()
        .flat_map(|(id, points)| points.iter().map(|&point| (*id, point)))
        .collect();
    let rpn = [
        (proxy(0, 101), (0, 0.0)),
        (proxy(0, 100), (0, 0.0)),
        (proxy(0, 6), (0, 12.0 / 127.0)),
        (proxy(0, 38), (0, 0.0)),
    ];
    let nrpn = [
        (proxy(3, 99), (1, 2.0 / 127.0)),
        (proxy(3, 98), (1, 5.0 / 127.0)),
        (proxy(3, 6), (1, 1.0 / 127.0)),
        (proxy(3, 38), (1, 0.0)),
    ];
    for point in rpn.iter().chain(&nrpn) {
        assert!(points.contains(point), "{point:?} among {points:?}");
    }
    assert_eq!(points.len(), 8);
}

/// The registered controllers that the tests' plugin ties to its
/// parameters: four that differ in their bank or their index alone.
const TIED: &[RegisteredController] = &[
    RegisteredController::new(0x3D, 2, "gain"),
    RegisteredController::new(0, 1, "fine"),
    RegisteredController::new(0x3D, 0, "azimuth"),
    RegisteredController::new(0x3D, 1, "elevation"),
];

/// The translation for a plugin that maps a proxy to each controller and
/// ties [`TIED`] to its parameters.
fn tied_translation() -> HostMidi {
    HostMidi::new(
        1,
        &[],
        |channel, controller| Some(proxy(channel, controller)),
        TIED,
        EVENTS,
    )
}

/// Registered controller `index` of `bank` at `value`.
fn registered(bank: u8, index: u8, value: u32) -> ChannelMessage {
    ChannelMessage::RegisteredController { bank, index, value }
}

#[test]
fn a_registered_controller_that_the_plugin_ties_moves_its_parameter_with_all_32_bits() {
    let mut host = tied_translation();
    // Each on its own channel, since every channel lists them all.
    let midi = [
        midi2(1, 2, registered(0x3D, 0, 0x0FA2_3E89)),
        midi2(2, 5, registered(0, 1, 0x1000_0000)),
        midi2(3, 9, registered(0x3D, 1, 0x2000_0000)),
        midi2(4, 15, registered(0x3D, 2, 0x3000_0000)),
    ];
    let (events, queues, dropped) = play(&mut host, &midi, &[]);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(dropped, 0);
    let mut expected = vec![
        (host_id("azimuth"), vec![(1, unit_of_32(0x0FA2_3E89))]),
        (host_id("fine"), vec![(2, unit_of_32(0x1000_0000))]),
        (host_id("elevation"), vec![(3, unit_of_32(0x2000_0000))]),
        (host_id("gain"), vec![(4, unit_of_32(0x3000_0000))]),
    ];
    expected.sort_by_key(|(id, _)| *id);
    assert_eq!(
        queues, expected,
        "each packet moves its own parameter alone"
    );
}

#[test]
fn midi_2_0_s_centre_moves_a_tied_parameter_just_past_its_middle() {
    let mut host = tied_translation();
    let (_, queues, _) = play(
        &mut host,
        &[midi2(0, 0, registered(0, 1, 0x8000_0000))],
        &[],
    );
    let [(id, ref points)] = queues[..] else {
        panic!("one queue: {queues:?}");
    };
    assert_eq!(id, host_id("fine"));
    let [(0, value)] = points[..] else {
        panic!("one point: {points:?}");
    };
    assert!(value > 0.5 && value - 0.5 < 1e-9, "{value}");
}

#[test]
fn a_registered_controller_sent_as_midi_1_or_not_tied_goes_through_the_proxies() {
    let mut host = tied_translation();
    let as_midi_1 = Event {
        origin: Origin::Midi1,
        ..midi2(3, 2, registered(0x3D, 0, 0x8000_0000))
    };
    // The 3D sound controllers' distance ratio, which the plugin ties to
    // nothing.
    let untied = midi2(2, 5, registered(0x3D, 3, 0));
    let (events, queues, dropped) = play(&mut host, &[untied, as_midi_1], &[]);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(dropped, 0);
    assert!(queues.contains(&(proxy(5, 101), vec![(2, 0x3D as f64 / 127.0)])));
    assert!(queues.contains(&(proxy(5, 100), vec![(2, 3.0 / 127.0)])));
    assert!(queues.contains(&(proxy(2, 101), vec![(3, 0x3D as f64 / 127.0)])));
    // The two RPNs' four controllers each, and no parameter.
    assert_eq!(queues.len(), 8, "{queues:?}");
}

#[test]
fn a_program_change_is_a_legacy_controller_event_and_its_bank_moves_the_bank_proxies() {
    let mut host = translation();
    let message = ChannelMessage::ProgramChange {
        program: 5,
        bank: Some(Bank { msb: 1, lsb: 2 }),
    };
    let (events, queues, dropped) = play(&mut host, &[midi2(4, 0, message)], &[]);
    assert_eq!(
        events,
        [BusEvent::Controller {
            offset: 4,
            channel: 0,
            controller: 130,
            value: 5,
            value2: 0
        }]
    );
    assert_eq!(
        queues,
        [
            (proxy(0, 0), vec![(4, 1.0 / 127.0)]),
            (proxy(0, 32), vec![(4, 2.0 / 127.0)]),
        ]
    );
    assert_eq!(dropped, 0);
}

#[test]
fn what_vst3_has_no_event_for_is_counted_and_a_clock_or_a_utility_message_is_not() {
    let mut host = HostMidi::new(
        1,
        &[],
        |channel, controller| (controller != 3).then(|| proxy(channel, controller)),
        &[],
        EVENTS,
    );
    let second_group = Midi1Voice {
        group: 1,
        channel: 0,
        message: Midi1Message::NoteOn {
            note: 60,
            velocity: 1,
        },
    }
    .event(0);
    let midi = [
        midi1(
            0,
            0,
            Midi1Message::ControlChange {
                controller: 3,
                value: 1,
            },
        ),
        midi2(
            0,
            0,
            ChannelMessage::PerNotePitchBend { note: 60, value: 1 },
        ),
        second_group,
        Event::new(0, [0x10F8_0000, 0, 0, 0]),
        Event::new(0, [0x0020_0001, 0, 0, 0]),
    ];
    let (events, queues, dropped) = play(&mut host, &midi, &[]);
    assert!(
        events.is_empty() && queues.is_empty(),
        "{events:?} {queues:?}"
    );
    assert_eq!(
        dropped, 3,
        "a controller with no proxy, a note's pitch bend and the second group"
    );
}

#[test]
fn a_sysex_message_joined_from_its_packets_is_one_data_event_with_its_bytes() {
    let mut host = translation();
    let data: Vec<u8> = (1..=20).collect();
    let mut midi = Vec::new();
    SysEx7::packets(0, &data, |words| midi.push(Event::new(7, words)));
    assert!(midi.len() > 1, "a message of several packets");
    let (events, _, dropped) = play(&mut host, &midi, &[]);
    let mut framed = vec![0xF0];
    framed.extend_from_slice(&data);
    framed.push(0xF7);
    assert_eq!(
        events,
        [BusEvent::SysEx {
            offset: 7,
            bytes: &framed
        }]
    );
    assert_eq!(dropped, 0);
}

#[test]
#[cfg_attr(miri, ignore = "the exporter's own test reads as long a SysEx")]
fn a_sysex_message_as_long_as_the_engine_takes_reaches_the_plugin_and_a_longer_one_is_counted() {
    let mut host = translation();
    let sysex = |length: usize| {
        let data = vec![0x11; length];
        let mut midi = Vec::new();
        SysEx7::packets(0, &data, |words| midi.push(Event::new(0, words)));
        midi
    };
    let (events, _, dropped) = play(&mut host, &sysex(SYSEX_BYTES), &[]);
    assert_eq!((events.len(), dropped), (1, 0), "a DX7 bulk dump fits");
    let (events, _, dropped) = play(&mut host, &sysex(SYSEX_BYTES + 1), &[]);
    assert_eq!((events.len(), dropped), (0, 1), "counted once");
}

#[test]
fn events_and_points_go_in_frame_order_and_those_at_one_frame_keep_their_order() {
    let mut host = translation();
    // More than 20 of each, out of order, so a sort that kept order only by
    // chance would show it.
    let mut midi = Vec::new();
    for index in 0..30_u8 {
        let frame = u32::from(index % 3);
        midi.push(midi1(
            frame,
            0,
            Midi1Message::NoteOn {
                note: index,
                velocity: 1,
            },
        ));
        midi.push(midi1(
            frame,
            0,
            Midi1Message::ControlChange {
                controller: 7,
                value: index,
            },
        ));
    }
    let (events, queues, _) = play(&mut host, &midi, &[]);
    let keys: Vec<(i32, i16)> = events
        .iter()
        .map(|event| match *event {
            BusEvent::NoteOn { offset, pitch, .. } => (offset, pitch),
            _ => panic!("{event:?}"),
        })
        .collect();
    let mut expected: Vec<(i32, i16)> = (0..30_i16).map(|key| (i32::from(key % 3), key)).collect();
    expected.sort_by_key(|&(offset, _)| offset);
    assert_eq!(keys, expected);
    let [(_, points)] = &queues[..] else {
        panic!("one proxy: {queues:?}");
    };
    let values: Vec<(i32, u8)> = points
        .iter()
        .map(|&(offset, value)| (offset, (value * 127.0).round() as u8))
        .collect();
    let mut expected: Vec<(i32, u8)> = (0..30).map(|value| (i32::from(value % 3), value)).collect();
    expected.sort_by_key(|&(offset, _)| offset);
    assert_eq!(values, expected);
}

#[test]
fn the_settings_changes_go_first_at_the_block_s_start() {
    let mut host = translation();
    let midi = [midi1(
        0,
        0,
        Midi1Message::ControlChange {
            controller: 1,
            value: 127,
        },
    )];
    let (_, queues, _) = play(&mut host, &midi, &[(proxy(0, 1), 0.25), (7, 0.5)]);
    assert_eq!(
        queues,
        [
            (7, vec![(0, 0.5)]),
            (proxy(0, 1), vec![(0, 0.25), (0, 1.0)]),
        ]
    );
}

#[test]
fn points_and_queues_past_the_room_are_dropped_and_counted() {
    let mut host = translation();
    let changes: Vec<(u32, f64)> = (0..u32::try_from(QUEUES).expect("small") + 2)
        .map(|id| (id, 0.5))
        .collect();
    let (_, queues, dropped) = play(&mut host, &[], &changes);
    assert_eq!(
        (queues.len(), dropped),
        (QUEUES, 2),
        "two parameters past the queues"
    );
    let changes: Vec<(u32, f64)> = vec![(1, 0.5); POINTS + 3];
    let (_, queues, dropped) = play(&mut host, &[], &changes);
    assert_eq!(queues[0].1.len(), POINTS);
    assert_eq!(dropped, 3, "three points past the room");
}

#[test]
fn a_block_has_room_for_as_many_events_as_the_engine_takes() {
    let mut host = translation();
    let midi: Vec<Event> = (0..EVENTS + 1)
        .map(|_| {
            midi1(
                0,
                0,
                Midi1Message::NoteOn {
                    note: 1,
                    velocity: 1,
                },
            )
        })
        .collect();
    let (events, _, dropped) = play(&mut host, &midi, &[]);
    assert_eq!((events.len(), dropped), (EVENTS, 1));
}
