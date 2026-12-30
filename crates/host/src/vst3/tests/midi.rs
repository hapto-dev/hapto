//! Tests of MIDI input through the VST3 exporter, for notes under the host's
//! ids, a note's tuning and expressions, SysEx, and controllers through the
//! hidden proxies a host maps them to, in time order with the notes.

use hapto_midi::{Centred, Message, NoteId, controller};
use hapto_ump::Origin;
use hapto_ump::scale::up_7_to_32;

use super::super::component::midi::NOTES;
use super::super::{BusEvent, TestHost};
use super::{Sender, note_on, play, playing};
use crate::engine::EVENTS;
use crate::layout::Stereo;
use crate::{Block, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};

/// How many packets that end no sound a block holds, 1,792, which is its room
/// of 2,048 less the eighth kept for what ends one. Miri's room is smaller.
const OPEN: usize = EVENTS - EVENTS / 8;

/// A plugin that takes MIDI and does nothing with it, so a test reads what
/// the block decoded.
type Listener = Sender<Listening, false>;

#[derive(Default)]
struct Listening;

impl Processor for Listening {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

fn running() -> TestHost<Listener> {
    playing()
}

/// Returns each message the last block decoded, as text with its frame.
fn heard(host: &TestHost<Listener>) -> Vec<(usize, String)> {
    host.component()
        .heard(|midi| {
            midi.iter()
                .map(|(frame, message)| (frame, message.to_string()))
                .collect()
        })
        .expect("active")
}

#[test]
fn a_note_reaches_the_plugin_as_midi_2_named_by_the_hosts_id() {
    let mut host = running();
    let off = BusEvent::NoteOff {
        offset: 5,
        channel: 0,
        pitch: 60,
        velocity: 0.5,
        id: 7,
    };
    // Two notes on middle C, as VST3 allows, and a note-off with the first's
    // id, which ends only that note.
    play(
        &mut host,
        &[
            note_on(2, 60, 1.0, 0.0, 7),
            note_on(2, 60, 0.5, 0.0, 9),
            off,
        ],
        &[],
    );
    let notes = host.component().heard(|midi| {
        midi.iter()
            .map(|(frame, message)| match message {
                Message::NoteOn(on) => (frame, "on", on.id, on.velocity),
                Message::NoteOff(off) => (frame, "off", off.id, off.velocity),
                other => panic!("not a note: {other}"),
            })
            .collect::<Vec<_>>()
    });
    let notes = notes.expect("active");
    let ids: Vec<(usize, &str, NoteId)> = notes.iter().map(|n| (n.0, n.1, n.2)).collect();
    assert_eq!(
        ids,
        [
            (2, "on", NoteId::hosts(7)),
            (2, "on", NoteId::hosts(9)),
            (5, "off", NoteId::hosts(7))
        ]
    );
    let velocities: Vec<f32> = notes.iter().map(|n| n.3).collect();
    assert_eq!(velocities[0], 1.0);
    assert!(velocities[1..].iter().all(|v| (v - 0.5).abs() < 1e-4));
}

#[test]
fn a_note_on_at_velocity_0_ends_the_note_sounding_on_its_key() {
    let mut host = running();
    play(&mut host, &[note_on(0, 60, 1.0, 0.0, 5)], &[]);
    // A host that turned MIDI 1.0's release into a note-on at velocity 0,
    // under an id of its own.
    play(&mut host, &[note_on(3, 60, 0.0, 0.0, 6)], &[]);
    let notes = host
        .component()
        .heard(|midi| {
            midi.iter()
                .map(|(frame, message)| match message {
                    Message::NoteOff(off) => (frame, off.id, off.velocity),
                    other => panic!("not a note-off: {other}"),
                })
                .collect::<Vec<_>>()
        })
        .expect("active");
    let [(frame, id, velocity)] = notes[..] else {
        panic!("one note-off: {notes:?}");
    };
    assert_eq!((frame, id), (3, NoteId::hosts(5)), "the note it ends");
    assert!((velocity - 0.5).abs() < 1e-4, "{velocity}");
}

#[test]
fn a_note_on_s_tuning_is_its_pitch_and_its_expressions_name_it() {
    let mut host = running();
    // A4 a quarter tone sharp, then tuned two semitones up and brightened.
    let on = BusEvent::NoteOn {
        offset: 0,
        channel: 0,
        pitch: 69,
        velocity: 1.0,
        tuning: 50.0,
        id: 3,
    };
    let expression = |kind, value| BusEvent::Expression {
        offset: 4,
        id: 3,
        kind,
        value,
    };
    let unknown = BusEvent::Expression {
        offset: 4,
        id: 42,
        kind: 5,
        value: 1.0,
    };
    play(
        &mut host,
        &[
            on,
            expression(2, 0.5 + 2.0 / 240.0),
            expression(5, 1.0),
            unknown,
        ],
        &[],
    );
    let read = host.component().heard(|midi| {
        let mut found = (None, None, None);
        for (_, message) in midi {
            match message {
                Message::NoteOn(on) => found.0 = Some(on.pitch().semitones()),
                Message::NotePitch { note, pitch } => {
                    found.1 = Some((note.id, pitch.semitones()));
                }
                Message::NoteControl {
                    note,
                    controller,
                    value,
                } => found.2 = Some((note.id, controller, value)),
                other => panic!("unexpected: {other}"),
            }
        }
        found
    });
    let (pitch, tuned, bright) = read.expect("active");
    assert_eq!(pitch, Some(69.5));
    let (id, semitones) = tuned.expect("a note's pitch");
    assert_eq!(id, Some(NoteId::hosts(3)));
    assert!((semitones - 71.5).abs() < 1e-4, "{semitones}");
    assert_eq!(
        bright,
        Some((Some(NoteId::hosts(3)), controller::number::BRIGHTNESS, 1.0)),
        "the unknown note's expression is dropped"
    );
}

#[test]
fn a_volume_expression_reads_on_controller_7_s_curve() {
    let mut host = running();
    let on = note_on(0, 60, 1.0, 0.0, 3);
    // 0 dB, then -12 dB, then VST3's boost past 0 dB.
    let volume = |offset, value| BusEvent::Expression {
        offset,
        id: 3,
        kind: 0,
        value,
    };
    play(
        &mut host,
        &[on, volume(1, 0.25), volume(2, 0.0625), volume(3, 1.0)],
        &[],
    );
    let volumes = host.component().heard(|midi| {
        midi.iter()
            .filter_map(|(_, message)| match message {
                Message::NoteControl {
                    controller, value, ..
                } if controller == controller::number::VOLUME => Some(value),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    let volumes = volumes.expect("active");
    assert_eq!(volumes.len(), 3);
    let expected = [1.0, 0.5, 1.0];
    for (volume, expected) in volumes.iter().zip(expected) {
        assert!((volume - expected).abs() < 1e-6, "{volumes:?}");
    }
}

#[test]
fn a_sysex_reaches_the_plugin_whole() {
    let mut host = running();
    let long: Vec<u8> = [0xF0].into_iter().chain(0..20).chain([0xF7]).collect();
    let events = [
        BusEvent::SysEx {
            offset: 1,
            bytes: &[0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7],
        },
        BusEvent::SysEx {
            offset: 3,
            bytes: &long,
        },
    ];
    play(&mut host, &events, &[]);
    let data = host.component().heard(|midi| {
        midi.iter()
            .map(|(frame, message)| match message {
                Message::SysEx { data, .. } => (frame, data.to_vec()),
                other => panic!("not a SysEx: {other}"),
            })
            .collect::<Vec<_>>()
    });
    let expected: Vec<u8> = (0..20).collect();
    assert_eq!(
        data.expect("active"),
        [(1, vec![0x7E, 0x7F, 0x06, 0x01]), (3, expected)]
    );
}

#[test]
fn a_sysex_with_a_status_byte_inside_stays_one_message() {
    let mut host = running();
    // 0x90 is a note-on's status, which a byte stream would read as one.
    let events = [BusEvent::SysEx {
        offset: 2,
        bytes: &[0xF0, 0x7E, 0x90, 0x3C, 0x7F, 0xF7],
    }];
    play(&mut host, &events, &[]);
    let heard = host.component().heard(|midi| {
        midi.iter()
            .map(|(frame, message)| match message {
                Message::SysEx { data, .. } => (frame, data.to_vec()),
                other => panic!("not a SysEx: {other}"),
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(
        heard.expect("active"),
        [(2, vec![0x7E, 0x10, 0x3C, 0x7F])],
        "one message, each byte held to 7 bits"
    );
}

#[test]
fn a_controller_comes_through_its_proxy_as_midi_1_upgraded_and_before_a_note_at_its_frame() {
    let mut host = running();
    let volume = host.midi_mapping(0, 7).expect("mapped");
    let pressure = host.midi_mapping(0, 128).expect("mapped");
    let bend = host.midi_mapping(0, 129).expect("mapped");
    // Volume 100, full pressure and the pitch bend centred, each divided as
    // a host divides a MIDI 1.0 controller.
    let queues: [(u32, &[(i32, f64)]); 3] = [
        (volume, &[(3, 100.0 / 127.0)]),
        (pressure, &[(3, 1.0)]),
        (bend, &[(0, 8192.0 / 16383.0)]),
    ];
    play(&mut host, &[note_on(3, 60, 1.0, 0.0, -1)], &queues);
    let read = host.component().heard(|midi| {
        let messages: Vec<(usize, String)> = midi
            .iter()
            .map(|(frame, message)| {
                let kind = match message {
                    Message::Bend { value, .. } => {
                        assert_eq!(value, Centred::CENTRE, "exactly at rest");
                        "bend"
                    }
                    Message::Control {
                        controller: controller::number::VOLUME,
                        value,
                        ..
                    } => {
                        let sent = up_7_to_32(100);
                        assert_eq!(value, (f64::from(sent) / f64::from(u32::MAX)) as f32);
                        "volume"
                    }
                    Message::Pressure { value: 1.0, .. } => "pressure",
                    Message::NoteOn(_) => "note",
                    other => panic!("unexpected: {other}"),
                };
                (frame, kind.to_owned())
            })
            .collect();
        let origins: Vec<Origin> = midi.packets().map(|packet| packet.origin).collect();
        (messages, origins)
    });
    let (messages, origins) = read.expect("active");
    let kinds: Vec<(usize, &str)> = messages.iter().map(|(f, k)| (*f, k.as_str())).collect();
    assert_eq!(
        kinds,
        [(0, "bend"), (3, "volume"), (3, "pressure"), (3, "note")]
    );
    assert_eq!(
        origins,
        [Origin::Midi1, Origin::Midi1, Origin::Midi1, Origin::Midi2],
        "a controller is MIDI 1.0 upgraded, so learn narrows it exactly"
    );
}

#[test]
fn a_parameter_s_address_comes_before_its_data_entry_at_one_frame_whatever_the_queues_order() {
    let mut host = running();
    let proxy = |controller| host.midi_mapping(0, controller).expect("mapped");
    let (entry, high, low) = (proxy(6), proxy(101), proxy(100));
    // The bend range of 12 semitones, all at frame 4, with the host listing
    // the data entry's queue before the address's.
    let queues: [(u32, &[(i32, f64)]); 3] = [
        (entry, &[(4, 12.0 / 127.0)]),
        (high, &[(4, 0.0)]),
        (low, &[(4, 0.0)]),
    ];
    play(&mut host, &[], &queues);
    let ranges = host.component().heard(|midi| {
        midi.iter()
            .map(|(frame, message)| match message {
                Message::BendRange { semitones, .. } => (frame, semitones),
                other => panic!("unexpected: {other}"),
            })
            .collect::<Vec<_>>()
    });
    // With no low byte, the entry goes out at once, at its own frame.
    assert_eq!(ranges.expect("active"), [(4, 12.0)]);
}

#[test]
fn a_data_entry_high_byte_sent_alone_reaches_the_plugin_before_what_the_host_sent_after_it() {
    let mut host = running();
    let proxy = |controller| host.midi_mapping(0, controller).expect("mapped");
    let (high, low, entry, bend) = (proxy(101), proxy(100), proxy(6), proxy(129));
    // The bend range set to 12 semitones by its high byte alone, then a note
    // and a bend that rely on it.
    let queues: [(u32, &[(i32, f64)]); 4] = [
        (high, &[(0, 0.0)]),
        (low, &[(0, 0.0)]),
        (entry, &[(0, 12.0 / 127.0)]),
        (bend, &[(2, 1.0)]),
    ];
    play(&mut host, &[note_on(1, 60, 1.0, 0.0, -1)], &queues);
    let kinds = host.component().heard(|midi| {
        midi.iter()
            .map(|(frame, message)| match message {
                Message::BendRange { semitones, .. } => (frame, format!("range {semitones}")),
                Message::NoteOn(_) => (frame, "note".to_owned()),
                Message::Bend { .. } => (frame, "bend".to_owned()),
                other => panic!("unexpected: {other}"),
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(
        kinds.expect("active"),
        [
            (0, "range 12".to_owned()),
            (1, "note".to_owned()),
            (2, "bend".to_owned())
        ]
    );
}

#[test]
fn a_data_entry_s_high_byte_comes_before_its_low_byte_at_one_frame_whatever_the_queues_order() {
    let mut host = running();
    let proxy = |controller| host.midi_mapping(0, controller).expect("mapped");
    let (high, low, entry, fine) = (proxy(101), proxy(100), proxy(6), proxy(38));
    let range = |host: &TestHost<Listener>| {
        host.component().heard(|midi| {
            midi.iter()
                .map(|(frame, message)| match message {
                    Message::BendRange { semitones, .. } => (frame, semitones),
                    other => panic!("unexpected: {other}"),
                })
                .collect::<Vec<_>>()
        })
    };
    // The bend range of 2 semitones.
    let first: [(u32, &[(i32, f64)]); 4] = [
        (high, &[(0, 0.0)]),
        (low, &[(0, 0.0)]),
        (entry, &[(0, 2.0 / 127.0)]),
        (fine, &[(0, 0.0)]),
    ];
    play(&mut host, &[], &first);
    assert_eq!(range(&host).expect("active"), [(0, 2.0)]);
    // Then 12.5, with the low byte's queue listed first. It refines its own
    // high byte, not the one before.
    let next: [(u32, &[(i32, f64)]); 2] =
        [(fine, &[(4, 50.0 / 127.0)]), (entry, &[(4, 12.0 / 127.0)])];
    play(&mut host, &[], &next);
    assert_eq!(range(&host).expect("active"), [(4, 12.5)]);
}

/// Returns each bend range the last block decoded, with its frame.
fn ranges(host: &TestHost<Listener>) -> Vec<(usize, f32)> {
    host.component()
        .heard(|midi| {
            midi.iter()
                .filter_map(|(frame, message)| match message {
                    Message::BendRange { semitones, .. } => Some((frame, semitones)),
                    _ => None,
                })
                .collect()
        })
        .expect("active")
}

#[test]
fn a_bend_range_set_and_then_closed_with_the_null_number_at_one_frame_arrives() {
    let mut host = running();
    let proxy = |controller| host.midi_mapping(0, controller).expect("mapped");
    let (high, low, entry, fine) = (proxy(101), proxy(100), proxy(6), proxy(38));
    // A General MIDI setup at one frame: RPN 0/0, its value 12/0, then the
    // null number, which a host keeps as a second point in each address's
    // queue.
    let queues: [(u32, &[(i32, f64)]); 4] = [
        (high, &[(3, 0.0), (3, 1.0)]),
        (low, &[(3, 0.0), (3, 1.0)]),
        (entry, &[(3, 12.0 / 127.0)]),
        (fine, &[(3, 0.0)]),
    ];
    play(&mut host, &[], &queues);
    assert_eq!(ranges(&host), [(3, 12.0)]);
}

/// Plays each controller's `values`, in a queue of its own, all at the block's
/// first frame, and returns what the plugin gets, without its channel.
fn set_at_once(host: &mut TestHost<Listener>, controllers: &[(i16, &[u8])]) -> Vec<String> {
    let queues: Vec<(u32, Vec<(i32, f64)>)> = controllers
        .iter()
        .map(|&(controller, values)| {
            let proxy = host.midi_mapping(0, controller).expect("mapped");
            let points = values.iter().map(|&value| (0, f64::from(value) / 127.0));
            (proxy, points.collect())
        })
        .collect();
    let queues: Vec<(u32, &[(i32, f64)])> = queues
        .iter()
        .map(|(proxy, points)| (*proxy, points.as_slice()))
        .collect();
    play(host, &[], &queues);
    heard(host)
        .into_iter()
        .map(|(_, message)| message.split(',').next().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn two_parameters_set_and_closed_with_the_null_number_at_one_frame_arrive() {
    // As a MIDI file's first tick holds them: a bend range of 12 semitones and
    // a coarse tuning of an octave up, each closed with the null number.
    let setup: [(i16, &[u8]); 4] = [
        (101, &[0, 127, 0, 127]),
        (100, &[0, 127, 2, 127]),
        (6, &[12, 76]),
        (38, &[0, 0]),
    ];
    assert_eq!(
        set_at_once(&mut running(), &setup),
        [
            "pitch bend range 12.00 semitones",
            "registered controller 0:2 0.594"
        ]
    );
}

#[test]
fn an_assignable_parameter_closed_with_the_null_number_at_one_frame_arrives() {
    let knob: [(i16, &[u8]); 5] = [
        (99, &[1]),
        (98, &[8]),
        (6, &[100]),
        (101, &[127]),
        (100, &[127]),
    ];
    assert_eq!(
        set_at_once(&mut running(), &knob),
        ["assignable controller 1:8 0.781"]
    );
}

#[test]
fn a_value_that_comes_with_the_null_number_a_block_after_its_address_arrives() {
    let mut host = running();
    assert!(set_at_once(&mut host, &[(101, &[0]), (100, &[0])]).is_empty());
    let rest: [(i16, &[u8]); 3] = [(101, &[127]), (100, &[127]), (6, &[12])];
    assert_eq!(
        set_at_once(&mut host, &rest),
        ["pitch bend range 12.00 semitones"]
    );
    // The null number closed the bend range after it.
    assert_eq!(
        set_at_once(&mut host, &[(6, &[13])]),
        ["controller 6 (Data Entry) 0.102"]
    );
}

#[test]
fn a_null_number_before_an_address_at_one_frame_leaves_the_parameter_selected() {
    let mut host = running();
    let first: [(i16, &[u8]); 3] = [(101, &[127, 0]), (100, &[127, 0]), (6, &[12])];
    assert_eq!(
        set_at_once(&mut host, &first),
        ["pitch bend range 12.00 semitones"]
    );
    // The next value comes without the address.
    assert_eq!(
        set_at_once(&mut host, &[(6, &[13])]),
        ["pitch bend range 13.00 semitones"]
    );
}

#[test]
fn the_null_number_comes_after_every_data_entry_at_its_frame() {
    // The host lists the data entry's queues last, its low byte's first.
    let knob: [(i16, &[u8]); 6] = [
        (99, &[1]),
        (98, &[8]),
        (101, &[127]),
        (100, &[127]),
        (38, &[0, 64]),
        (6, &[100, 101]),
    ];
    assert_eq!(
        set_at_once(&mut running(), &knob),
        [
            "assignable controller 1:8 0.781",
            "assignable controller 1:8 0.793"
        ]
    );
}

#[test]
fn a_reset_comes_before_what_is_set_at_its_frame() {
    // Two tracks that each reset their channel and then set it up.
    let setup: [(i16, &[u8]); 4] = [(1, &[100]), (11, &[40]), (64, &[127]), (121, &[0, 0])];
    assert_eq!(
        set_at_once(&mut running(), &setup),
        [
            "controller 121 (Reset All Controllers) 0.000",
            "controller 121 (Reset All Controllers) 0.000",
            "controller 1 (Modulation Wheel) 0.786",
            "controller 11 (Expression) 0.312",
            "controller 64 (Sustain Pedal) 1.000",
        ]
    );
}

#[test]
fn a_controller_s_high_byte_comes_before_its_low_byte_at_one_frame_whatever_the_queues_order() {
    let mut host = running();
    let proxy = |controller| host.midi_mapping(0, controller).expect("mapped");
    let (wheel, fine) = (proxy(1), proxy(33));
    // The mod wheel's two bytes at frame 2, with the low byte's queue listed
    // first.
    let queues: [(u32, &[(i32, f64)]); 2] =
        [(fine, &[(2, 5.0 / 127.0)]), (wheel, &[(2, 64.0 / 127.0)])];
    play(&mut host, &[], &queues);
    let controllers = host.component().heard(|midi| {
        midi.iter()
            .map(|(frame, message)| match message {
                Message::Control { controller, .. } => (frame, controller),
                other => panic!("unexpected: {other}"),
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(controllers.expect("active"), [(2, 1), (2, 33)]);
}

/// Plays `events` at frame 4, where the sustain pedal goes down and the pitch
/// bend moves, and returns the order in which the plugin reads them all.
fn beside_controllers(
    host: &mut TestHost<Listener>,
    events: &[BusEvent<'_>],
) -> Vec<(usize, String)> {
    let proxy = |controller| host.midi_mapping(0, controller).expect("mapped");
    let queues: [(u32, &[(i32, f64)]); 2] = [(proxy(64), &[(4, 1.0)]), (proxy(129), &[(4, 1.0)])];
    play(host, events, &queues);
    in_order(host)
}

/// Returns what each of the last block's messages does, with its frame.
fn in_order(host: &TestHost<Listener>) -> Vec<(usize, String)> {
    host.component()
        .heard(|midi| {
            midi.iter()
                .map(|(frame, message)| match message {
                    Message::NoteOn(on) => (frame, format!("{} on", on.key)),
                    Message::NoteOff(off) => (frame, format!("{} off", off.key)),
                    Message::Control { .. } => (frame, "pedal".to_owned()),
                    Message::Bend { .. } => (frame, "bend".to_owned()),
                    other => panic!("unexpected: {other}"),
                })
                .collect()
        })
        .expect("active")
}

fn at_4<const N: usize>(order: [&str; N]) -> [(usize, String); N] {
    order.map(|what| (4, what.to_owned()))
}

#[test]
fn a_note_that_ends_at_a_controller_s_frame_ends_before_it() {
    let mut host = running();
    let chord = [note_on(0, 60, 1.0, 0.0, 1), note_on(0, 64, 1.0, 0.0, 2)];
    play(&mut host, &chord, &[]);
    // The chord ends where both keys are struck again, E4 on the next channel,
    // as MPE does. The pedal and the bend are for the new notes, so neither may
    // reach the old ones first. The host lists E4's end last.
    let next_channel = BusEvent::NoteOn {
        offset: 4,
        channel: 1,
        pitch: 64,
        velocity: 1.0,
        tuning: 0.0,
        id: 4,
    };
    let events = [
        note_off(4, 60, 1),
        note_on(4, 60, 1.0, 0.0, 3),
        next_channel,
        note_off(4, 64, 2),
    ];
    assert_eq!(
        beside_controllers(&mut host, &events),
        at_4(["C4 off", "E4 off", "pedal", "bend", "C4 on", "E4 on"])
    );
}

#[test]
fn a_note_ends_before_another_channel_s_controller_in_the_block_that_it_starts_in() {
    // MPE's pedal is on the master channel, and its notes are on the others.
    let on = BusEvent::NoteOn {
        offset: 0,
        channel: 1,
        pitch: 60,
        velocity: 1.0,
        tuning: 0.0,
        id: 1,
    };
    let off = BusEvent::NoteOff {
        offset: 4,
        channel: 1,
        pitch: 60,
        velocity: 0.0,
        id: 1,
    };
    let order = beside_controllers(&mut running(), &[on, off]);
    assert_eq!(order[0], (0, "C4 on".to_owned()));
    assert_eq!(order[1..], at_4(["C4 off", "pedal", "bend"]));
}

#[test]
fn a_note_that_ends_at_a_reset_s_frame_ends_before_the_pedal_there() {
    let mut host = running();
    play(&mut host, &[note_on(0, 60, 1.0, 0.0, 1)], &[]);
    let proxy = |controller| host.midi_mapping(0, controller).expect("mapped");
    let queues: [(u32, &[(i32, f64)]); 2] = [(proxy(121), &[(4, 0.0)]), (proxy(64), &[(4, 1.0)])];
    play(&mut host, &[note_off(4, 60, 1)], &queues);
    assert_eq!(in_order(&host)[0], (4, "C4 off".to_owned()));
}

#[test]
fn a_note_that_starts_and_ends_at_a_controller_s_frame_keeps_its_order() {
    // Its note-off comes under its own id, under none, or under the id of the
    // key's last note, as Cubase sends one under the pedal.
    for id in [3, -1, 1] {
        let mut host = running();
        let last = [note_on(0, 60, 1.0, 0.0, 1), note_off(2, 60, 1)];
        play(&mut host, &last, &[]);
        let events = [note_on(4, 60, 1.0, 0.0, 3), note_off(4, 60, id)];
        assert_eq!(
            beside_controllers(&mut host, &events),
            at_4(["pedal", "bend", "C4 on", "C4 off"]),
            "with its note-off under {id}"
        );
    }
}

#[test]
fn notes_with_no_controller_at_their_frame_keep_the_host_s_order() {
    let mut host = running();
    play(&mut host, &[note_on(0, 60, 1.0, 0.0, 1)], &[]);
    // The pedal goes down a frame before the second note takes over.
    let pedal = host.midi_mapping(0, 64).expect("mapped");
    let events = [note_on(4, 64, 1.0, 0.0, 2), note_off(4, 60, 1)];
    play(&mut host, &events, &[(pedal, &[(3, 1.0)])]);
    let order = in_order(&host);
    assert_eq!(order[0], (3, "pedal".to_owned()));
    assert_eq!(order[1..], at_4(["E4 on", "C4 off"]));
}

#[test]
fn a_legacy_controller_event_reaches_the_plugin_as_the_midi_1_it_carries() {
    let mut host = running();
    let legacy = |offset, controller, value, value2| BusEvent::Controller {
        offset,
        channel: 0,
        controller,
        value,
        value2,
    };
    // A program change, the volume and the pitch bend at its top, as a host
    // built on JUCE sends them, then the transport's start and a note.
    let events = [
        legacy(0, 130, 5, 0),
        legacy(1, 7, 100, 0),
        legacy(2, 129, 0x7F, 0x7F),
        legacy(3, 137, 0, 0),
        note_on(4, 60, 1.0, 0.0, -1),
    ];
    play(&mut host, &events, &[]);
    let heard = heard(&host);
    let lines: Vec<(usize, &str)> = heard
        .iter()
        .map(|(frame, line)| (*frame, line.split(',').next().unwrap_or_default()))
        .collect();
    assert_eq!(
        lines,
        [
            (0, "program 6"),
            (1, "controller 7 (Channel Volume) 0.786"),
            (2, "pitch bend +1.000"),
            (4, "note on C4")
        ]
    );
    let start = host.component().heard(|midi| {
        midi.packets()
            .any(|packet| packet.offset == 3 && packet.words[0] == 0x10FA_0000)
    });
    assert_eq!(start, Some(true), "the start, a packet of no message");
}

#[test]
fn every_channel_s_controllers_map_to_hidden_proxies_listed_after_the_plugin_s_own() {
    let host = running();
    let first = *hapto_params::RESERVED_HOST_IDS.start();
    assert_eq!(host.midi_mapping(0, 0), Some(first));
    assert_eq!(host.midi_mapping(15, 129), Some(first + 16 * 130 - 1));
    assert_eq!(host.midi_mapping(16, 0), None, "no 17th channel");
    assert_eq!(
        host.midi_mapping(0, 130),
        None,
        "no controller past the bend"
    );
    // The listener has no parameter of its own, so it lists the grid and
    // then the pool alone.
    assert_eq!(host.parameter_count(), 16 * 130 + 128);
    let volume = host.parameter(7).expect("listed");
    assert_eq!(
        (volume.id, volume.title.as_str()),
        (first + 7, "MIDI CC 7, channel 1")
    );
    assert!(volume.is_hidden && !volume.can_automate);
    let bend = host.parameter(16 * 130 - 1).expect("listed");
    assert_eq!(bend.title, "MIDI CC 129, channel 16 (Pitch Bend)");
    assert_eq!(bend.default_normalized, 0.5, "the bend at rest");
    let slot = host.parameter(16 * 130).expect("listed");
    assert_eq!(
        (slot.id, slot.title.as_str()),
        (first + 16 * 130, "MIDI 2.0 controller slot 1")
    );
    assert!(slot.is_hidden && !slot.can_automate);
    assert_eq!(slot.default_normalized, 0.0);
    assert_eq!(host.parameter(16 * 130 + 128), None);
    // A proxy takes a write and keeps nothing.
    assert_eq!(host.set_normalized(first + 7, 1.0), Ok(()));
    assert_eq!(host.normalized(first + 7), 0.0);
}

/// Ardour sends a plugin back the value of each parameter that it lists, and
/// a proxy keeps none, so a preset would set the volume to 0. Ardour leaves
/// out the parameters whose titles hold "MIDI CC ".
#[test]
fn every_controller_s_proxy_has_a_title_that_ardour_leaves_out() {
    let host = running();
    // Under Miri, one controller of each channel, never the same one twice.
    let stride = if cfg!(miri) { 131 } else { 1 };
    for index in (0..16 * 130).step_by(stride) {
        let title = host.parameter(index).expect("listed").title;
        assert!(title.contains("MIDI CC "), "{title}");
    }
}

#[test]
fn the_grid_follows_the_plugin_s_own_parameters_under_ids_of_its_own() {
    let host = playing::<Parametered>();
    let first = *hapto_params::RESERVED_HOST_IDS.start();
    // Gain, mode and bypass, then the grid and the pool.
    assert_eq!(host.parameter_count(), 3 + 16 * 130 + 128);
    let bypass = host.parameter(2).expect("listed");
    assert_eq!(bypass.title, "Bypass");
    assert!(!bypass.is_hidden);
    let volume = host.parameter(3 + 7).expect("listed");
    assert_eq!(
        (volume.id, volume.title.as_str()),
        (first + 7, "MIDI CC 7, channel 1")
    );
    assert!(volume.is_hidden);
    let bend = host.parameter(3 + 16 * 130 - 1).expect("listed");
    assert_eq!(
        (bend.id, bend.title.as_str()),
        (first + 16 * 130 - 1, "MIDI CC 129, channel 16 (Pitch Bend)")
    );
    let last = host.parameter(3 + 16 * 130 + 127).expect("listed");
    assert_eq!(
        (last.id, last.title.as_str()),
        (first + 16 * 130 + 127, "MIDI 2.0 controller slot 128")
    );
    assert_eq!(host.parameter(3 + 16 * 130 + 128), None);
    assert_eq!(host.midi_mapping(0, 7), Some(first + 7));
}

#[test]
fn pan_vibrato_and_expression_reach_the_plugin_on_their_controllers() {
    let mut host = running();
    let expression = |kind, value| BusEvent::Expression {
        offset: 4,
        id: 3,
        kind,
        value,
    };
    play(
        &mut host,
        &[
            note_on(0, 69, 1.0, 0.0, 3),
            expression(1, 0.25),
            expression(3, 0.5),
            expression(4, 0.75),
        ],
        &[],
    );
    let read = host
        .component()
        .heard(|midi| {
            midi.iter()
                .filter_map(|(frame, message)| match message {
                    Message::NoteControl {
                        note,
                        controller,
                        value,
                    } => Some((frame, note.id, controller, value)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .expect("active");
    // Pan on controller 10, vibrato depth on 77 and expression on 11, each
    // as the host's value.
    let expected = [(10, 0.25), (77, 0.5), (11, 0.75)];
    assert_eq!(read.len(), expected.len(), "{read:?}");
    for (&(frame, id, controller, value), (number, sent)) in read.iter().zip(expected) {
        assert_eq!((frame, id, controller), (4, Some(NoteId::hosts(3)), number));
        assert!((value - sent).abs() < 1e-6, "{controller}: {value}");
    }
}

#[test]
fn every_channel_offers_the_note_expressions_a_plugin_reads() {
    let host = running();
    let titles: Vec<(u32, String)> = host.note_expressions(0);
    let titles: Vec<(u32, &str)> = titles.iter().map(|(id, t)| (*id, t.as_str())).collect();
    assert_eq!(
        titles,
        [
            (0, "Volume"),
            (1, "Pan"),
            (2, "Tuning"),
            (3, "Vibrato"),
            (4, "Expression"),
            (5, "Brightness")
        ]
    );
    assert_eq!(host.note_expressions(15).len(), 6);
    assert_eq!(host.note_expressions(16), []);
}

#[test]
fn a_note_expression_reads_as_text_and_back_by_its_curve() {
    let host = running();
    let (volume, tuning) = (0, 2);
    // The tuning reads in semitones, up to 120 either way, and the rest in
    // percent.
    assert_eq!(
        host.expression_text(0, tuning, 0.5).as_deref(),
        Some("+0.00")
    );
    assert_eq!(
        host.expression_text(0, tuning, 0.55).as_deref(),
        Some("+12.00")
    );
    assert_eq!(
        host.expression_text(0, volume, 0.25).as_deref(),
        Some("25%")
    );
    let near = |read: Option<f64>, value: f64| read.is_some_and(|read| (read - value).abs() < 1e-9);
    assert!(near(host.expression_value(0, tuning, "+12"), 0.55));
    assert!(near(host.expression_value(0, volume, "50%"), 0.5));
    assert!(
        near(host.expression_value(0, volume, "300"), 1.0),
        "held to 1"
    );
    assert_eq!(host.expression_value(0, volume, "loud"), None);
    // A channel past the event bus's 16 has no note expressions.
    assert_eq!(host.expression_text(16, volume, 0.25), None);
}

#[test]
fn a_plugin_that_takes_no_midi_maps_no_controller_and_lists_no_proxy() {
    let host = super::running(64);
    assert_eq!(host.midi_mapping(0, 7), None);
    assert_eq!(host.note_expressions(0), []);
    assert_eq!(host.parameter_count(), 3, "the probe's own");
    let input = ::vst3::Steinberg::Vst::BusDirections_::kInput;
    assert_eq!(host.midi1_mappings(input), []);
    assert_eq!(host.midi2_mappings(input), []);
    let knob = ::vst3::Steinberg::Vst::Midi2Controller { byte1: 0, byte2: 9 };
    assert_eq!(host.live_midi2(0, 0, knob), ::vst3::Steinberg::kResultFalse);
}

#[test]
fn a_host_claiming_more_than_the_block_has_room_for_is_read_as_far_as_there_is_room() {
    let mut host = running();
    let volume = host.midi_mapping(0, 7).expect("mapped");
    let points: Vec<(i32, f64)> = (0..2 * EVENTS as i32)
        .map(|point| (point % 16, 0.5))
        .collect();
    play(
        &mut host,
        &[note_on(0, 60, 1.0, 0.0, 1)],
        &[(volume, &points)],
    );
    let (count, dropped, note) = host
        .component()
        .heard(|midi| {
            let note = midi
                .iter()
                .any(|(_, message)| matches!(message, Message::NoteOn(_)));
            (midi.len(), midi.dropped().messages, note)
        })
        .expect("active");
    // The block leaves room for the note, and counts the controller's other
    // points as dropped.
    let taken = OPEN - 1;
    assert_eq!(
        (count, dropped, note),
        (OPEN, (2 * EVENTS - taken) as u64, true)
    );
}

#[test]
fn past_the_room_each_controller_s_last_point_arrives_and_a_pedal_is_released() {
    let mut host = running();
    let (wheel, sustain) = (
        host.midi_mapping(0, 1).expect("mapped"),
        host.midi_mapping(0, 64).expect("mapped"),
    );
    // One point of the mod wheel more than a block's room, the last at 100,
    // then the sustain pedal's release in a later queue.
    let room = EVENTS as i32;
    let mut points: Vec<(i32, f64)> = (0..room).map(|point| (point * 14 / room, 0.5)).collect();
    points.push((14, 100.0 / 127.0));
    play(&mut host, &[], &[(wheel, &points), (sustain, &[(15, 0.0)])]);
    let (count, last) = host
        .component()
        .heard(|midi| {
            let last: Vec<_> = midi
                .iter()
                .skip(OPEN - 2)
                .map(|(frame, message)| (frame, message.to_string()))
                .collect();
            (midi.len(), last)
        })
        .expect("active");
    assert_eq!(count, OPEN, "the room for what ends no sound");
    assert_eq!(
        last,
        [
            (
                14,
                "controller 1 (Modulation Wheel) 0.786, channel 1, group 1".to_owned()
            ),
            (
                15,
                "controller 64 (Sustain Pedal) 0.000, channel 1, group 1".to_owned()
            )
        ]
    );
}

#[test]
#[cfg_attr(miri, ignore = "fills a block's room, whose limit is safe code")]
fn a_pedal_s_release_arrives_when_the_host_s_notes_claim_the_whole_room() {
    let mut host = running();
    let sustain = host.midi_mapping(0, 64).expect("mapped");
    // More notes than the room holds, which leave the controllers no room of
    // their own, and the pedal's release.
    let notes: Vec<BusEvent<'_>> = (0..1_800)
        .map(|index| note_on(index % 16, (index % 128) as i16, 1.0, 0.0, -1))
        .collect();
    play(&mut host, &notes, &[(sustain, &[(15, 0.0)])]);
    let (heard, dropped) = host
        .component()
        .heard(|midi| {
            let released = midi
                .iter()
                .any(|(_, message)| message.to_string().starts_with("controller 64"));
            (released, midi.dropped().messages)
        })
        .expect("active");
    assert!(
        heard,
        "the release takes the part kept for what ends a sound"
    );
    assert_eq!(dropped, 1_800 - 1_791, "the notes past the room");
}

#[test]
fn a_host_whose_reads_fail_is_read_no_further_than_the_block_has_room() {
    let mut host = running();
    let volume = host.midi_mapping(0, 7).expect("mapped");
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    // The queue holds one point but reports as many as an `int32` holds.
    let reads = host
        .process_claiming(
            &mut [&mut left[..], &mut right[..]],
            16,
            (volume, &[(0, 0.5)]),
            i32::MAX,
        )
        .expect("played");
    assert_eq!(reads, OPEN, "a failed read uses up the room too");
    let (count, dropped) = host
        .component()
        .heard(|midi| (midi.len(), midi.dropped().messages))
        .expect("active");
    assert_eq!(
        (count, dropped),
        (1, u64::from(i32::MAX.unsigned_abs()) - OPEN as u64)
    );
}

#[test]
fn a_proxy_shows_its_midi_value_as_text_and_reads_one_back() {
    let host = running();
    let volume = host.midi_mapping(0, 7).expect("mapped");
    let bend = host.midi_mapping(0, 129).expect("mapped");
    assert_eq!(host.text(volume, 100.0 / 127.0).as_deref(), Some("100"));
    assert_eq!(host.text(bend, 0.5).as_deref(), Some("8192"));
    assert_eq!(host.parse(volume, "64"), Some(64.0 / 127.0));
    assert_eq!(host.parse(volume, " 300 "), Some(1.0), "held to its range");
    assert_eq!(host.parse(bend, "0"), Some(0.0));
    assert_eq!(host.parse(volume, "loud"), None);
}

#[test]
fn a_proxy_s_value_is_the_same_plain_and_normalized() {
    let host = running();
    let volume = host.midi_mapping(0, 7).expect("mapped");
    assert_eq!(host.plain(volume, 0.5), 0.5);
    assert_eq!(host.normalize(volume, 0.5), 0.5, "both ways");
    assert_eq!(host.normalize(volume, 2.0), 1.0, "held to its range");
}

#[test]
fn a_note_expression_from_before_an_activation_names_no_note() {
    let mut host = running();
    play(&mut host, &[note_on(0, 60, 1.0, 0.0, 5)], &[]);
    assert_eq!(host.stop(), Ok(()));
    assert_eq!(host.deactivate(), Ok(()));
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    let bright = BusEvent::Expression {
        offset: 0,
        id: 5,
        kind: 5,
        value: 1.0,
    };
    play(&mut host, &[bright], &[]);
    assert_eq!(heard(&host), []);
}

fn note_off(offset: i32, pitch: i16, id: i32) -> BusEvent<'static> {
    BusEvent::NoteOff {
        offset,
        channel: 0,
        pitch,
        velocity: 0.5,
        id,
    }
}

fn brighten(offset: i32, id: i32) -> BusEvent<'static> {
    BusEvent::Expression {
        offset,
        id,
        kind: 5,
        value: 1.0,
    }
}

/// Returns the key and note that each of the last block's per-note
/// messages names.
fn named_notes(host: &TestHost<Listener>) -> Vec<(u8, Option<NoteId>)> {
    host.component()
        .heard(|midi| {
            midi.iter()
                .filter_map(|(_, message)| match message {
                    Message::NoteOn(_) | Message::NoteOff(_) => None,
                    other => other.note().map(|note| (note.key.wire(), note.id)),
                })
                .collect()
        })
        .expect("active")
}

#[test]
fn a_note_s_expressions_after_its_note_off_reach_the_plugin_under_its_id() {
    let mut host = running();
    play(
        &mut host,
        &[note_on(0, 69, 1.0, 0.0, 3), note_off(4, 69, 3)],
        &[],
    );
    // In its release, the host tunes it and brightens it.
    let tune = BusEvent::Expression {
        offset: 0,
        id: 3,
        kind: 2,
        value: 0.5 + 2.0 / 240.0,
    };
    play(&mut host, &[tune, brighten(0, 3)], &[]);
    assert_eq!(
        named_notes(&host),
        [(69, Some(NoteId::hosts(3))), (69, Some(NoteId::hosts(3)))]
    );
}

#[test]
fn a_chord_held_under_many_later_notes_keeps_its_ids() {
    let mut host = running();
    play(
        &mut host,
        &[
            note_on(0, 60, 1.0, 0.0, 1),
            note_on(0, 64, 1.0, 0.0, 2),
            note_on(0, 67, 1.0, 0.0, 3),
        ],
        &[],
    );
    // Fast notes, each on and off, more than the exporter keeps.
    let run: Vec<BusEvent<'_>> = (0..NOTES as i32 + 44)
        .flat_map(|index| {
            let id = 100 + index;
            [note_on(1, 72, 1.0, 0.0, id), note_off(2, 72, id)]
        })
        .collect();
    play(&mut host, &run, &[]);
    play(&mut host, &[brighten(0, 1)], &[]);
    assert_eq!(named_notes(&host), [(60, Some(NoteId::hosts(1)))]);
}

#[test]
fn past_the_exporter_s_room_the_oldest_sounding_note_gives_its_place_up() {
    let mut host = running();
    let notes: Vec<BusEvent<'_>> = (0..=NOTES as i32)
        .map(|id| note_on(0, (id % 128) as i16, 1.0, 0.0, id))
        .collect();
    play(&mut host, &notes, &[]);
    play(&mut host, &[brighten(0, 0), brighten(0, 1)], &[]);
    assert_eq!(named_notes(&host), [(1, Some(NoteId::hosts(1)))]);
}

#[test]
fn an_id_used_again_names_its_new_note() {
    let mut host = running();
    play(
        &mut host,
        &[note_on(0, 60, 1.0, 0.0, 3), note_off(1, 60, 3)],
        &[],
    );
    play(
        &mut host,
        &[note_on(0, 64, 1.0, 0.0, 3), brighten(1, 3)],
        &[],
    );
    assert_eq!(named_notes(&host), [(64, Some(NoteId::hosts(3)))]);
}

#[test]
fn an_expression_for_an_id_never_seen_is_dropped_uncounted() {
    let mut host = running();
    play(&mut host, &[brighten(0, 42)], &[]);
    let (count, dropped) = host
        .component()
        .heard(|midi| (midi.len(), midi.dropped().messages))
        .expect("active");
    assert_eq!((count, dropped), (0, 0));
}

#[test]
fn a_stale_note_off_under_the_pedal_ends_the_note_sounding_on_its_key() {
    let mut host = running();
    let sustain = host.midi_mapping(0, 64).expect("mapped");
    // With the pedal down and a key played twice, Cubase 12 and 13 on
    // Windows send the second note-off under the first note's id.
    play(
        &mut host,
        &[
            note_on(1, 60, 1.0, 0.0, 203),
            note_off(2, 60, 203),
            note_on(3, 60, 1.0, 0.0, 220),
        ],
        &[(sustain, &[(0, 1.0)])],
    );
    play(&mut host, &[note_off(0, 60, 203)], &[]);
    let ended = host
        .component()
        .heard(|midi| {
            midi.iter()
                .map(|(_, message)| match message {
                    Message::NoteOff(off) => off.id,
                    other => panic!("unexpected: {other}"),
                })
                .collect::<Vec<_>>()
        })
        .expect("active");
    assert_eq!(ended, [NoteId::hosts(220)]);
}

#[test]
fn a_stale_note_off_ends_the_key_s_sounding_note_in_the_exporter_s_table_too() {
    let mut host = running();
    // Cubase's stale note-off, beside a note on another key that ends.
    play(
        &mut host,
        &[
            note_on(0, 60, 1.0, 0.0, 203),
            note_off(1, 60, 203),
            note_on(2, 60, 1.0, 0.0, 220),
            note_on(3, 62, 1.0, 0.0, 300),
            note_off(4, 62, 300),
            note_off(5, 60, 203),
        ],
        &[],
    );
    // Sounding notes that fill the table, and one that ends after the stale
    // note-off.
    let mut fill: Vec<BusEvent<'_>> = (0..NOTES as i32 - 4)
        .map(|index| note_on(0, 70, 1.0, 0.0, 1_000 + index))
        .collect();
    fill.extend([note_on(1, 64, 1.0, 0.0, 2_000), note_off(2, 64, 2_000)]);
    play(&mut host, &fill, &[]);
    // Three more notes take the places of the three ended notes whose
    // note-offs are oldest: 203, 300, then 220, which ended at the stale
    // note-off.
    let more = [72, 73, 74].map(|key| note_on(0, key, 1.0, 0.0, 3_000 + i32::from(key)));
    play(&mut host, &more, &[]);
    play(&mut host, &[brighten(0, 220), brighten(0, 2_000)], &[]);
    assert_eq!(named_notes(&host), [(64, Some(NoteId::hosts(2_000)))]);
}

/// Returns a SysEx of `length` data bytes, framed by F0 and F7.
fn sysex_of(length: usize) -> Vec<u8> {
    // Copied in runs, because Miri takes minutes to write a mebibyte one
    // byte at a time.
    let run: [u8; 128] = std::array::from_fn(|index| index as u8);
    let data = run.repeat(length.div_ceil(run.len()));
    [&[0xF0], &data[..length], &[0xF7]].concat()
}

/// Returns the lengths of the last block's SysEx and how many notes it
/// heard, with its drops.
fn sysex_and_notes(host: &TestHost<Listener>) -> (Vec<usize>, usize, hapto_midi::Dropped) {
    host.component()
        .heard(|midi| {
            let lengths = midi
                .iter()
                .filter_map(|(_, message)| match message {
                    Message::SysEx { data, .. } => Some(data.len()),
                    _ => None,
                })
                .collect();
            let notes = midi
                .iter()
                .filter(|(_, message)| matches!(message, Message::NoteOn(_) | Message::NoteOff(_)))
                .count();
            (lengths, notes, midi.dropped())
        })
        .expect("active")
}

#[test]
fn a_sysex_too_long_is_dropped_whole_and_the_note_off_after_it_arrives() {
    let mut host = running();
    play(&mut host, &[note_on(0, 60, 1.0, 0.0, 1)], &[]);
    let long = sysex_of(13_000);
    let events = [
        BusEvent::SysEx {
            offset: 0,
            bytes: &long,
        },
        note_off(1, 60, 1),
    ];
    play(&mut host, &events, &[]);
    let (lengths, notes, dropped) = sysex_and_notes(&host);
    assert_eq!((lengths, notes), (vec![], 1), "the note-off arrives");
    assert_eq!((dropped.sysex, dropped.messages), (1, 0), "counted once");
}

#[test]
fn a_synth_s_bank_dump_arrives_and_the_longest_sysex_does_too() {
    let mut host = running();
    // A DX7's bank of 32 voices is 4,104 bytes between F0 and F7. Miri's
    // room for a block holds neither.
    let lengths = if cfg!(miri) {
        [500, 1_000]
    } else {
        [4_104, hapto_midi::SYSEX_BYTES]
    };
    for length in lengths {
        let dump = sysex_of(length);
        let events = [BusEvent::SysEx {
            offset: 0,
            bytes: &dump,
        }];
        play(&mut host, &events, &[]);
        assert_eq!(sysex_and_notes(&host).0, [length]);
    }
    let over = sysex_of(hapto_midi::SYSEX_BYTES + 1);
    play(
        &mut host,
        &[BusEvent::SysEx {
            offset: 0,
            bytes: &over,
        }],
        &[],
    );
    let (lengths, _, dropped) = sysex_and_notes(&host);
    assert_eq!((lengths, dropped.sysex), (vec![], 1));
}

#[test]
#[cfg_attr(miri, ignore = "fills a block's room, whose limit is safe code")]
fn a_sysex_that_leaves_no_room_for_the_events_after_it_is_dropped_and_they_arrive() {
    let mut host = running();
    let dump = sysex_of(4_104);
    let mut events = vec![BusEvent::SysEx {
        offset: 0,
        bytes: &dump,
    }];
    events.extend((0..1_500).map(|id| note_on(1, (id % 128) as i16, 1.0, 0.0, id)));
    play(&mut host, &events, &[]);
    let (lengths, notes, dropped) = sysex_and_notes(&host);
    assert_eq!((lengths, notes), (vec![], 1_500));
    assert_eq!((dropped.sysex, dropped.messages), (1, 0));
}

#[test]
fn a_sysex_of_a_mebibyte_is_refused_before_a_packet_is_built() {
    let mut host = running();
    let huge = sysex_of(1 << 20);
    let events = [BusEvent::SysEx {
        offset: 0,
        bytes: &huge,
    }];
    play(&mut host, &events, &[]);
    // Had its packets been built, those past the room would count as lost
    // messages.
    let (lengths, _, dropped) = sysex_and_notes(&host);
    assert_eq!((lengths, dropped.sysex, dropped.messages), (vec![], 1, 0));
}

#[test]
fn a_pedal_released_in_a_flush_reaches_the_next_block_at_its_first_frame() {
    let mut host = running();
    let sustain = host.midi_mapping(0, 64).expect("mapped");
    play(&mut host, &[], &[(sustain, &[(0, 1.0)])]);
    // The host flushes the pedal's release with no audio, as while stopped.
    assert_eq!(host.flush(&[], &[(sustain, &[(3, 0.0)])]), Ok(()));
    play(&mut host, &[], &[]);
    assert_eq!(
        heard(&host),
        [(
            0,
            "controller 64 (Sustain Pedal) 0.000, channel 1, group 1".to_owned()
        )]
    );
}

#[test]
fn with_midi_kept_from_a_flush_the_controllers_still_leave_a_note_off_its_room() {
    let mut host = running();
    let volume = host.midi_mapping(0, 7).expect("mapped");
    let kept: Vec<(i32, f64)> = vec![(0, 0.5); EVENTS];
    assert_eq!(host.flush(&[], &[(volume, &kept)]), Ok(()));
    let later: Vec<(i32, f64)> = vec![(1, 0.25); 100];
    play(&mut host, &[note_off(5, 60, -1)], &[(volume, &later)]);
    // The kept points fill the room for what ends no sound, so the rest of
    // them and the later 100 are dropped, and the note-off takes the part
    // kept for what ends a sound.
    let (_, notes, dropped) = sysex_and_notes(&host);
    assert_eq!(
        (notes, dropped.messages),
        (1, (EVENTS - OPEN) as u64 + 100),
        "the two blocks share one room"
    );
}

/// A plugin that takes MIDI and has the probe's parameters, for a flush that
/// carries both.
struct Parametered;

impl Plugin for Parametered {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.parametered",
        vst3_class_id: [9; 16],
        ..Listener::INFO
    };
    type Params = super::Table;
    type Processor = Listening;

    fn new(_: super::Table, _parts: Parts) -> Self {
        Parametered
    }

    fn activate(&mut self, _: &ProcessSetup) -> Listening {
        Listening
    }
}

/// Returns each message the last block decoded, as text with its frame,
/// and its count of lost messages.
fn heard_with_drops<P: Plugin>(host: &TestHost<P>) -> (Vec<(usize, String)>, u64) {
    host.component()
        .heard(|midi| {
            let messages = midi
                .iter()
                .map(|(frame, message)| (frame, message.to_string()))
                .collect();
            (messages, midi.dropped().messages)
        })
        .expect("active")
}

#[test]
fn a_flush_lands_its_parameter_at_once_and_its_pedal_at_the_next_block() {
    let mut host = playing::<Parametered>();
    let sustain = host.midi_mapping(0, 64).expect("mapped");
    play(&mut host, &[], &[(sustain, &[(0, 1.0)])]);
    // The pedal's release and a parameter change in one flush.
    let queues: [(u32, &[(i32, f64)]); 2] = [(sustain, &[(3, 0.0)]), (super::GAIN, &[(0, 0.75)])];
    assert_eq!(host.flush(&[], &queues), Ok(()));
    assert_eq!(host.normalized(super::GAIN), 0.75, "at the flush");
    play(&mut host, &[], &[]);
    let (messages, dropped) = heard_with_drops(&host);
    assert_eq!(
        messages,
        [(
            0,
            "controller 64 (Sustain Pedal) 0.000, channel 1, group 1".to_owned()
        )]
    );
    assert_eq!(dropped, 0);
}

#[test]
fn a_flush_with_more_than_the_room_holds_counts_the_rest_in_the_next_block() {
    let mut host = running();
    let volume = host.midi_mapping(0, 7).expect("mapped");
    let points: Vec<(i32, f64)> = (0..EVENTS as i32).map(|point| (point % 16, 0.5)).collect();
    assert_eq!(host.flush(&[], &[(volume, &points)]), Ok(()));
    play(&mut host, &[], &[]);
    // The room for what ends no sound, the queue's last point among them,
    // and the points before it that did not fit.
    let heard = host
        .component()
        .heard(|midi| (midi.len(), midi.dropped().messages));
    assert_eq!(heard, Some((OPEN, (EVENTS - OPEN) as u64)));
}

#[test]
fn a_flush_before_an_activation_lands_its_parameter_and_keeps_no_midi() {
    let mut host = TestHost::<Parametered>::new();
    assert_eq!(host.setup(48_000.0, 64), Ok(()));
    let sustain = host.midi_mapping(0, 64).expect("mapped");
    let queues: [(u32, &[(i32, f64)]); 2] = [(sustain, &[(0, 0.0)]), (super::GAIN, &[(0, 0.75)])];
    assert_eq!(host.flush(&[note_off(0, 60, -1)], &queues), Ok(()));
    assert_eq!(host.normalized(super::GAIN), 0.75, "landed while inactive");
    assert_eq!(host.faults(), 0);
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    play(&mut host, &[], &[]);
    assert_eq!(heard_with_drops(&host), (vec![], 0), "nothing waits");
}
