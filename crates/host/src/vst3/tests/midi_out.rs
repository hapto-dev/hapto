//! Tests of MIDI output through the VST3 exporter, for notes as note events
//! under the host's ids, a note's expressions, controllers as MIDI 1.0,
//! whole SysEx messages, and a count of what VST3 has no event for. A plugin
//! with a MIDI-CI identity sends no Discovery of its own and replies to
//! none, because a VST3 host answers MIDI-CI for it. The last tests read the
//! plugin's events back into packets through an audio side, as the dev host
//! does.

use ::vst3::Steinberg::int8;

use super::super::BusEvent;
use super::{Sender, note_on, play, playing};
use crate::ci::{Address, Body, Categories, Discovery, Identity, Message as CiMessage, Muid};
use crate::layout::Stereo;
use crate::{Block, Event, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};
use hapto_midi::{Group, Message};

/// A MIDI thru, which sends on every packet as it came.
#[derive(Default)]
struct Thru;

impl Processor for Thru {
    type Layout = Stereo;

    fn process(&mut self, block: Block<'_, Stereo>) -> Status {
        let Block {
            midi, mut midi_out, ..
        } = block;
        midi_out.thru(midi);
        Status::Continue
    }
}

/// A processor that sends packets it builds itself:
///
/// - A MIDI 1.0 note-on, and a controller past the block's end.
/// - A note's pitch bend and a timing clock, which VST3 has no event for.
/// - A start, a song position and a MIDI 2.0 note-on at the lowest nonzero
///   velocity.
#[derive(Default)]
struct Raw;

impl Processor for Raw {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        for (frame, words) in [
            (0, [0x2090_3C64, 0]),
            (100, [0x20B0_0740, 0]),
            (1, [0x4060_3C00, 0x8000_0000]),
            (2, [0x10F8_0000, 0]),
            (3, [0x10FA_0000, 0]),
            (4, [0x10F2_1020, 0]),
            (5, [0x4090_4000, 0x0001_0000]),
        ] {
            block
                .midi_out
                .send_packet(Event::new(frame, [words[0], words[1], 0, 0]));
        }
        Status::Continue
    }
}

/// A processor that sends a SysEx of one byte each block, its count of
/// blocks.
#[derive(Default)]
struct Counting {
    blocks: u8,
}

impl Processor for Counting {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        self.blocks = self.blocks.wrapping_add(1);
        let count = Message::SysEx {
            group: Group::FIRST,
            data: &[self.blocks],
        };
        block.midi_out.send(0, count);
        Status::Continue
    }
}

fn near(value: f64, expected: f64) -> bool {
    (value - expected).abs() < 1e-4
}

/// A plugin around [`Thru`] that names a MIDI-CI identity.
struct Identified;

impl Plugin for Identified {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.identified",
        vst3_class_id: [6; 16],
        ..<Sender<Thru, true> as Plugin>::INFO
    };
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 1,
        revision: [0, 1, 0, 0],
    });
    type Params = ();
    type Processor = Thru;

    fn new(_: (), _: Parts) -> Self {
        Identified
    }

    fn activate(&mut self, _: &ProcessSetup) -> Thru {
        Thru
    }
}

#[test]
fn a_plugin_with_an_identity_sends_no_discovery_and_replies_to_none() {
    let mut host = playing::<Identified>();
    for _ in 0..3 {
        play(&mut host, &[], &[]);
        assert_eq!(host.sent(), [], "no Discovery of its own");
        host.tick();
    }
    // A Discovery from an initiator reaches the processor as any SysEx, and
    // gets no reply, because the host answers MIDI-CI for the plugin.
    let initiator = Muid::new(0x0A1B_2C3D).expect("28 bits");
    let asking = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    let body = Body::Discovery(asking);
    let message = CiMessage::new(0, Address::FunctionBlock, initiator, Muid::BROADCAST, body);
    let mut bytes = vec![0xF0];
    message.write(&mut bytes).expect("a Discovery");
    bytes.push(0xF7);
    let discovery = [BusEvent::SysEx {
        offset: 0,
        bytes: &bytes,
    }];
    play(&mut host, &discovery, &[]);
    assert_eq!(host.sent(), discovery, "the processor's thru alone");
    for _ in 0..3 {
        host.tick();
        play(&mut host, &[], &[]);
        assert_eq!(host.sent(), [], "no reply");
    }
}

#[test]
fn a_note_goes_back_out_under_its_hosts_id_and_one_made_up_under_none() {
    let mut host = playing::<Sender<Thru, true>>();
    let off = BusEvent::NoteOff {
        offset: 5,
        channel: 0,
        pitch: 60,
        velocity: 0.25,
        id: 7,
    };
    // Middle C a quarter tone sharp with the host's id 7, then a note
    // without a host id.
    play(
        &mut host,
        &[
            note_on(2, 60, 1.0, 50.0, 7),
            note_on(3, 64, 0.5, 0.0, -1),
            off,
        ],
        &[],
    );
    let sent = host.sent();
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert!(matches!(
        sent[0],
        BusEvent::NoteOn {
            offset: 2,
            channel: 0,
            pitch: 60,
            velocity: 1.0,
            tuning: 50.0,
            id: 7
        }
    ));
    assert!(matches!(
        sent[1],
        BusEvent::NoteOn { offset: 3, pitch: 64, velocity, tuning: 0.0, id: -1, .. }
            if near(f64::from(velocity), 0.5)
    ));
    assert!(matches!(
        sent[2],
        BusEvent::NoteOff { offset: 5, pitch: 60, velocity, id: 7, .. }
            if near(f64::from(velocity), 0.25)
    ));
}

#[test]
fn controllers_go_back_out_as_the_midi_1_values_they_came_in_as() {
    let mut host = playing::<Sender<Thru, true>>();
    let proxy = |controller| host.midi_mapping(0, controller).expect("mapped");
    let (volume, pressure, bend) = (proxy(7), proxy(128), proxy(129));
    let (high, low, entry) = (proxy(101), proxy(100), proxy(6));
    // The pitch bend at 12345 of 16383, volume 100, full pressure and a bend
    // range of 12 semitones, divided as a host divides them.
    let queues: [(u32, &[(i32, f64)]); 6] = [
        (bend, &[(0, 12_345.0 / 16_383.0)]),
        (volume, &[(1, 100.0 / 127.0)]),
        (pressure, &[(3, 1.0)]),
        (entry, &[(4, 12.0 / 127.0)]),
        (high, &[(4, 0.0)]),
        (low, &[(4, 0.0)]),
    ];
    play(&mut host, &[], &queues);
    let sent: Vec<(i32, u8, int8, int8)> = host
        .sent()
        .iter()
        .map(|event| match *event {
            BusEvent::Controller {
                offset,
                channel: 0,
                controller,
                value,
                value2,
            } => (offset, controller, value, value2),
            ref other => panic!("not a controller: {other:?}"),
        })
        .collect();
    // The pitch bend's low 7 bits go first. The range's data entry has no
    // low byte, so it goes out at once, at its own frame, as four
    // controllers.
    assert_eq!(
        sent,
        [
            (0, 129, 57, 96),
            (1, 7, 100, 0),
            (3, 128, 127, 0),
            (4, 101, 0, 0),
            (4, 100, 0, 0),
            (4, 6, 12, 0),
            (4, 38, 0, 0),
        ]
    );
}

#[test]
fn pan_vibrato_and_expression_go_back_out_as_they_came() {
    let mut host = playing::<Sender<Thru, true>>();
    let expression = |kind, value| BusEvent::Expression {
        offset: 4,
        id: 3,
        kind,
        value,
    };
    let expected = [(1, 0.25), (3, 0.5), (4, 0.75)];
    let mut events = vec![note_on(0, 69, 1.0, 0.0, 3)];
    events.extend(expected.map(|(kind, value)| expression(kind, value)));
    play(&mut host, &events, &[]);
    let sent = host.sent();
    assert_eq!(sent.len(), 4, "{sent:?}");
    for (sent, (kind, value)) in sent[1..].iter().zip(expected) {
        assert!(
            matches!(
                *sent,
                BusEvent::Expression { offset: 4, id: 3, kind: back, value: out }
                    if back == kind && near(out, value)
            ),
            "{sent:?}"
        );
    }
    assert_eq!(host.component().lost_out(), 0);
}

#[test]
fn a_note_s_expressions_go_back_out_for_a_note_its_host_named() {
    let mut host = playing::<Sender<Thru, true>>();
    let expression = |kind, value| BusEvent::Expression {
        offset: 4,
        id: 3,
        kind,
        value,
    };
    let volume = BusEvent::Expression {
        offset: 4,
        id: 3,
        kind: 0,
        value: 0.0625,
    };
    let pressure = |offset, pitch, id| BusEvent::Pressure {
        offset,
        channel: 0,
        pitch,
        pressure: 0.5,
        id,
    };
    // A4 a quarter tone sharp, tuned two semitones up and brightened, then a
    // pressed note without a host id.
    let tuned = 0.5 + 2.0 / 240.0;
    play(
        &mut host,
        &[
            note_on(0, 69, 1.0, 50.0, 3),
            expression(2, tuned),
            expression(5, 0.75),
            volume,
            pressure(6, 69, 3),
            note_on(7, 72, 1.0, 0.0, -1),
            pressure(8, 72, -1),
        ],
        &[],
    );
    let sent = host.sent();
    assert_eq!(sent.len(), 7, "{sent:?}");
    assert!(matches!(
        sent[1],
        BusEvent::Expression { offset: 4, id: 3, kind: 2, value } if near(value, tuned)
    ));
    assert!(matches!(
        sent[2],
        BusEvent::Expression { offset: 4, id: 3, kind: 5, value } if near(value, 0.75)
    ));
    assert!(
        matches!(
            sent[3],
            BusEvent::Expression { offset: 4, id: 3, kind: 0, value } if near(value, 0.0625)
        ),
        "the volume back on VST3's scale"
    );
    assert!(matches!(
        sent[4],
        BusEvent::Pressure {
            offset: 6,
            pitch: 69,
            id: 3,
            ..
        }
    ));
    assert!(matches!(
        sent[6],
        BusEvent::Pressure { offset: 8, pitch: 72, pressure, id: -1, .. }
            if near(f64::from(pressure), 0.5)
    ));
    assert_eq!(host.component().lost_out(), 0, "a pressure needs no id");
}

#[test]
fn a_sysex_goes_back_out_whole() {
    let mut host = playing::<Sender<Thru, true>>();
    let short = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];
    let long: Vec<u8> = [0xF0].into_iter().chain(0..20).chain([0xF7]).collect();
    let events = [
        BusEvent::SysEx {
            offset: 1,
            bytes: &short,
        },
        BusEvent::SysEx {
            offset: 3,
            bytes: &long,
        },
    ];
    play(&mut host, &events, &[]);
    let sent = host.sent();
    assert_eq!(sent, events);
}

#[test]
fn midi_1_a_plugin_builds_goes_out_as_note_events_and_controllers_and_the_rest_is_counted() {
    let mut host = playing::<Sender<Raw, true>>();
    play(&mut host, &[], &[]);
    let sent = host.sent();
    assert_eq!(sent.len(), 5, "{sent:?}");
    assert!(matches!(
        sent[0],
        BusEvent::NoteOn { offset: 0, pitch: 60, velocity, id: -1, .. }
            if near(f64::from(velocity), 100.0 / 127.0)
    ));
    let system = |offset, controller, value, value2| BusEvent::Controller {
        offset,
        channel: 0,
        controller,
        value,
        value2,
    };
    assert_eq!(
        sent[2..4],
        [system(3, 137, 0, 0), system(4, 134, 0x10, 0x20)],
        "a start, and a song position low 7 bits first"
    );
    assert!(
        matches!(
            sent[4],
            BusEvent::NoteOn { offset: 5, pitch: 64, velocity, .. }
                if near(f64::from(velocity), 1.0 / 127.0)
        ),
        "the least velocity a host's MIDI 1.0 keeps as a note-on"
    );
    assert_eq!(
        sent[1],
        BusEvent::Controller {
            offset: 15,
            channel: 0,
            controller: 7,
            value: 64,
            value2: 0
        },
        "past the block's end, at its last frame"
    );
    assert_eq!(
        host.component().lost_out(),
        2,
        "a note's pitch bend and a clock"
    );
}

#[test]
fn what_the_host_was_sent_keeps_its_sysex_after_a_block_on_an_audio_side() {
    let mut host = playing::<Sender<Counting, true>>();
    play(&mut host, &[], &[]);
    // A block on an audio side, whose SysEx the plugin writes where it
    // wrote the host's.
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let mut side = host.audio_side();
    let block = &mut [&mut left[..], &mut right[..]];
    assert_eq!(side.process_in_place(block, 16, &[]), Ok(()));
    drop(side);
    assert_eq!(
        host.sent(),
        [BusEvent::SysEx {
            offset: 0,
            bytes: &[0xF0, 1, 0xF7]
        }],
        "the host's own block"
    );
}

#[test]
fn a_plugin_that_declares_no_midi_out_writes_none_whatever_it_sends() {
    let mut host = playing::<Sender<Raw, false>>();
    // A debug build's block panics to tell the author, a fault.
    host.expect_faults(u64::from(cfg!(debug_assertions)));
    play(&mut host, &[], &[]);
    assert_eq!(host.sent(), []);
    assert_eq!(host.component().lost_out(), 0);
}

/// Plays `midi` through an audio side of `host` in one block of 16 frames,
/// and returns what the plugin sent as packets, and how many of `midi`'s
/// packets reached the plugin in no form.
fn play_midi<P: crate::Plugin>(
    host: &crate::vst3::TestHost<P>,
    midi: &[Event],
) -> (Vec<Event>, u32) {
    let (mut left, mut right) = ([0.0_f32; 16], [0.0_f32; 16]);
    let input = [0.0_f32; 16];
    let mut out = crate::EventList::with_capacity(crate::MAX_EVENTS);
    let mut side = host.audio_side();
    let outputs = &mut [&mut left[..], &mut right[..]];
    let dropped = side
        .process_midi(&[&input, &input], outputs, 16, &[], midi, &mut out)
        .expect("processed");
    assert_eq!(out.dropped(), 0, "the plugin's MIDI fits");
    (out.as_slice().to_vec(), dropped)
}

#[test]
fn a_note_s_tuning_goes_through_the_plugin_and_back_through_an_audio_side() {
    let host = playing::<Sender<Thru, true>>();
    let note = hapto_ump::ChannelVoice {
        group: 0,
        channel: 2,
        message: hapto_ump::ChannelMessage::NoteOn {
            note: 60,
            velocity: 0xFFFF,
            attribute: hapto_ump::Attribute::pitch(60.5),
        },
    }
    .event(3);
    let (sent, dropped) = play_midi(&host, &[note]);
    assert_eq!(dropped, 0);
    let [back] = sent[..] else {
        panic!("one note back: {sent:?}");
    };
    let voice = back.channel_voice().expect("MIDI 2.0");
    assert_eq!((back.offset, voice.channel), (3, 2));
    let hapto_ump::ChannelMessage::NoteOn {
        note: 60,
        attribute,
        ..
    } = voice.message
    else {
        panic!("a note-on: {voice:?}");
    };
    let pitch = attribute.semitones().expect("a pitch");
    assert!(near(pitch, 60.5), "a quarter tone sharp: {pitch}");
}

#[test]
fn the_system_messages_that_a_plugin_sends_come_back_through_an_audio_side() {
    let host = playing::<Sender<Raw, true>>();
    let (sent, _) = play_midi(&host, &[]);
    let system: Vec<(u32, u32)> = sent
        .iter()
        .filter(|event| event.message_type() == hapto_ump::MessageType::SYSTEM)
        .map(|event| (event.offset, event.words[0]))
        .collect();
    assert_eq!(
        system,
        [(3, 0x10FA_0000), (4, 0x10F2_1020)],
        "a start and a song position"
    );
}

#[test]
fn a_sysex_goes_through_the_plugin_and_back_whole_through_an_audio_side() {
    let host = playing::<Sender<Thru, true>>();
    let data: Vec<u8> = (1..=40).collect();
    let mut midi = Vec::new();
    hapto_ump::SysEx7::packets(0, &data, |words| midi.push(Event::new(2, words)));
    let (sent, dropped) = play_midi(&host, &midi);
    assert_eq!(dropped, 0);
    let back: Vec<u8> = sent
        .iter()
        .filter_map(|event| hapto_ump::SysEx7::decode(event.words))
        .flat_map(|packet| packet.data().to_vec())
        .collect();
    assert_eq!(back, data);
}
