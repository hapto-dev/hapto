//! A synth written as a plugin's author would write it, with the public
//! API alone, whose MIDI Message Report sets a second instance to its state:
//! - It keeps each channel's bend, pressure, program and five control
//!   changes, and its voices' notes, and reports them in a few lines, all of
//!   them in a full report and those away from their defaults in a report of
//!   what changed.
//! - Either report, played into a second instance, leaves both with the same
//!   controllers, and each note-on keeps its velocity and attribute.
//! - Through a host that takes MIDI 1.0, a MIDI 1.0 keyboard's state comes
//!   back as MIDI 1.0, and sets a second instance to the same controllers.
//! - A report at one channel holds that channel alone.

#![cfg(all(feature = "cabi", feature = "test-host"))]

mod reporting;

use hapto_ci::{Address, Identity, ReportKinds, report};
use hapto_host::cabi::{HaptoPacket, TestHost};
use hapto_host::layout::StereoOut;
use hapto_host::midi::controller::{self, Controller, number};
use hapto_host::midi::{
    Centred, Channel, Expression, Group, Message, NoteOff, NoteOn, PerChannel, Poly, Program,
    Voice, VoiceAudio,
};
use hapto_host::{Block, MidiReport, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};
use hapto_ump::{Attribute, Bank, ChannelMessage, ChannelVoice};
use reporting::{IDENTITY, INFO, Sent, exchange, inquiry, instance, play, read, report_of, voice};

/// A voice that sounds nothing, for a synth whose sound the test ignores.
struct Beep {
    on: bool,
}

impl Voice for Beep {
    fn start(&mut self, _: &NoteOn) {
        self.on = true;
    }

    fn release(&mut self, _: &NoteOff) {
        self.on = false;
    }

    fn render(&mut self, _: &Expression<'_>, _: &mut VoiceAudio<'_>) {}

    fn is_done(&self) -> bool {
        !self.on
    }
}

/// The control changes that the synth reads, each at its default.
const CONTROLS: [Controller<f32>; 5] = [
    controller::MOD_WHEEL,
    controller::VOLUME,
    Controller::control(number::PAN, 0.5),
    controller::EXPRESSION,
    Controller::control(number::SUSTAIN, 0.0),
];

/// What a channel's messages set.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Strip {
    bend: Centred,
    pressure: f32,
    program: Option<(Program, Option<u16>)>,
    controls: [f32; 5],
}

/// A channel that no message has reached.
const AT_REST: Strip = Strip {
    bend: Centred::CENTRE,
    pressure: 0.0,
    program: None,
    controls: [
        CONTROLS[0].default(),
        CONTROLS[1].default(),
        CONTROLS[2].default(),
        CONTROLS[3].default(),
        CONTROLS[4].default(),
    ],
};

/// A synth that reports its channels' controllers and its notes.
struct Simple;

impl Plugin for Simple {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.simple-reporter",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    const MIDI_REPORT: ReportKinds = ReportKinds::PITCH_BEND
        .union(ReportKinds::CONTROL_CHANGE)
        .union(ReportKinds::PROGRAM)
        .union(ReportKinds::CHANNEL_PRESSURE)
        .union(ReportKinds::NOTES);
    type Params = ();
    type Processor = SimpleSynth;

    fn new(_: (), _: Parts) -> Self {
        Simple
    }

    fn activate(&mut self, _: &ProcessSetup) -> SimpleSynth {
        SimpleSynth {
            voices: Poly::new(16, || Beep { on: false }),
            strips: PerChannel::new(AT_REST),
        }
    }
}

/// The synth's processor, which keeps what each channel's messages set.
struct SimpleSynth {
    voices: Poly<Beep>,
    strips: PerChannel<Strip>,
}

impl Processor for SimpleSynth {
    type Layout = StereoOut;

    fn process(&mut self, block: Block<'_, StereoOut>) -> Status {
        for (_, message) in block.midi {
            let Some(channel) = message.channel() else {
                continue;
            };
            let strip = &mut self.strips[(message.group(), channel)];
            match message {
                Message::Bend { value, .. } => strip.bend = value,
                Message::Pressure { value, .. } => strip.pressure = value,
                Message::Program { program, bank, .. } => strip.program = Some((program, bank)),
                _ => {
                    for (slot, control) in strip.controls.iter_mut().zip(CONTROLS) {
                        if let Some(value) = control.read(&message) {
                            *slot = value;
                        }
                    }
                }
            }
        }
        self.voices.play(block.audio, block.midi)
    }

    /// Reports each channel that the report covers, then the notes held.
    fn report(&self, report: &mut MidiReport<'_>) {
        let (group, full) = (Group::FIRST, report.is_full());
        for number in 1..=16 {
            let channel = Channel::number(number);
            if !report.covers(group, channel) {
                continue;
            }
            let strip = &self.strips[(group, channel)];
            if full || strip.bend != AT_REST.bend {
                report.send(Message::Bend {
                    group,
                    channel,
                    value: strip.bend,
                });
            }
            if full || strip.pressure != AT_REST.pressure {
                report.send(Message::Pressure {
                    group,
                    channel,
                    value: strip.pressure,
                });
            }
            if let Some((program, bank)) = strip.program {
                report.send(Message::Program {
                    group,
                    channel,
                    program,
                    bank,
                });
            }
            for (control, value) in CONTROLS.iter().zip(strip.controls) {
                if full || value != control.default() {
                    report.send(control.message(group, channel, value));
                }
            }
        }
        for note in self.voices.tracker().held() {
            report.send(*note.on);
        }
    }
}

/// Asks `host` for a report of `control` at `address`, through a host that
/// takes MIDI 1.0 if `midi_1`, and returns the packets between its beginning
/// and its end.
fn ask(
    host: &TestHost<Simple>,
    muid: hapto_ci::Muid,
    address: Address,
    control: u8,
    midi_1: bool,
) -> Vec<[u32; 4]> {
    let sent = read(&exchange(host, &[inquiry(muid, address, control)], midi_1));
    assert!(
        !sent
            .iter()
            .any(|item| matches!(item, Sent::Ci(_, hapto_ci::Body::Nak(_))))
    );
    report_of(&sent).1
}

/// Whether a report's packet is a note-on or a note-off, in either protocol.
fn is_note(words: &[u32; 4]) -> bool {
    matches!(words[0] >> 20 & 0xF0F, 0x408 | 0x409 | 0x208 | 0x209)
}

/// The packets of a report that another instance plays.
fn replay(report: &[[u32; 4]]) -> Vec<HaptoPacket> {
    report
        .iter()
        .map(|&words| HaptoPacket { frame: 0, words })
        .collect()
}

/// Returns the controllers that a full report of `host` holds.
fn controllers(host: &TestHost<Simple>, muid: hapto_ci::Muid) -> Vec<[u32; 4]> {
    let report = ask(host, muid, Address::FunctionBlock, report::FULL, false);
    report.into_iter().filter(|words| !is_note(words)).collect()
}

/// Returns the MIDI that sets channel 1's volume, modulation, sustain, bend,
/// program and two notes, and channel 4's pan, pressure and a note.
fn simple_state() -> Vec<HaptoPacket> {
    let bank = Some(Bank { msb: 1, lsb: 3 });
    vec![
        voice(
            0,
            ChannelMessage::ControlChange {
                controller: 7,
                value: 0x6000_0000,
            },
        ),
        voice(
            0,
            ChannelMessage::ControlChange {
                controller: 1,
                value: 0x2000_0000,
            },
        ),
        voice(
            0,
            ChannelMessage::ControlChange {
                controller: 64,
                value: u32::MAX,
            },
        ),
        voice(0, ChannelMessage::PitchBend { value: 0x9000_0000 }),
        voice(0, ChannelMessage::ProgramChange { program: 12, bank }),
        voice(
            0,
            ChannelMessage::NoteOn {
                note: 60,
                velocity: 0xC123,
                attribute: Attribute::NONE,
            },
        ),
        voice(
            0,
            ChannelMessage::NoteOn {
                note: 64,
                velocity: 0x4567,
                attribute: Attribute::pitch(64.5),
            },
        ),
        voice(
            3,
            ChannelMessage::ControlChange {
                controller: 10,
                value: 0x1000_0000,
            },
        ),
        voice(3, ChannelMessage::ChannelPressure { value: 0x7000_0000 }),
        voice(
            3,
            ChannelMessage::NoteOn {
                note: 48,
                velocity: 0x8000,
                attribute: Attribute::NONE,
            },
        ),
    ]
}

#[test]
fn a_synth_s_report_played_into_a_second_instance_sets_the_same_state() {
    let (first, first_muid) = instance::<Simple>();
    let (second, second_muid) = instance::<Simple>();
    play(&first, &simple_state());
    for control in [report::FULL, report::CHANGED] {
        let sent = ask(&first, first_muid, Address::FunctionBlock, control, false);
        // The note-ons keep their velocity and attribute as they came.
        let ons: Vec<_> = sent
            .iter()
            .filter_map(|words| match ChannelVoice::decode(*words)?.message {
                ChannelMessage::NoteOn {
                    note,
                    velocity,
                    attribute,
                } => Some((note, velocity, attribute)),
                _ => None,
            })
            .collect();
        assert_eq!(
            ons,
            [
                (60, 0xC123, Attribute::NONE),
                (64, 0x4567, Attribute::pitch(64.5)),
                (48, 0x8000, Attribute::NONE)
            ]
        );
        if control == report::FULL {
            // 16 channels, each with its bend, its pressure and five
            // controllers, a program on one, and three notes and their
            // note-offs.
            assert_eq!(sent.len(), 16 * 7 + 1 + 6, "{sent:x?}");
        } else {
            // The volume, modulation, sustain, bend and program on channel
            // 1, the pan and pressure on channel 4, and the notes.
            assert_eq!(sent.len(), 5 + 2 + 6, "{sent:x?}");
        }
        play(&second, &replay(&sent));
    }
    assert_eq!(
        controllers(&first, first_muid),
        controllers(&second, second_muid)
    );
    assert_eq!(first.faults() + second.faults(), 0);
}

#[test]
fn a_synth_s_report_through_midi_1_0_sets_the_same_state_in_a_second_instance() {
    let (first, first_muid) = instance::<Simple>();
    let (second, second_muid) = instance::<Simple>();
    let midi_1 = |words: u32| HaptoPacket {
        frame: 0,
        words: [words, 0, 0, 0],
    };
    // A MIDI 1.0 keyboard's volume, modulation, bend, bank and program and a
    // note on channel 1, and channel 2's volume and pan at their defaults.
    play(
        &first,
        &[
            midi_1(0x20B0_0750),
            midi_1(0x20B0_0140),
            midi_1(0x20E0_0050),
            midi_1(0x20B0_0001),
            midi_1(0x20B0_2002),
            midi_1(0x20C0_0500),
            midi_1(0x2090_3C64),
            midi_1(0x20B1_0764),
            midi_1(0x20B1_0A40),
        ],
    );
    let sent = ask(
        &first,
        first_muid,
        Address::FunctionBlock,
        report::CHANGED,
        true,
    );
    assert!(sent.iter().all(|words| words[0] >> 28 == 0x2), "{sent:x?}");
    // A report of what changed leaves out channel 2.
    assert!(
        sent.iter().all(|words| words[0] >> 16 & 0xF == 0),
        "{sent:x?}"
    );
    play(&second, &replay(&sent));
    assert_eq!(
        controllers(&first, first_muid),
        controllers(&second, second_muid)
    );
}

#[test]
fn a_synth_s_report_at_one_channel_holds_that_channel_alone() {
    let (host, muid) = instance::<Simple>();
    play(&host, &simple_state());
    let sent = ask(&host, muid, Address::Channel(3), report::FULL, false);
    assert!(
        sent.iter().all(|words| words[0] >> 16 & 0xF == 3),
        "{sent:x?}"
    );
    // The bend, the pressure, five controllers, and a note and its note-off.
    assert_eq!(sent.len(), 7 + 2, "{sent:x?}");
}
