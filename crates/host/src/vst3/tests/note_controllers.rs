//! Tests of the per-note controllers that a plugin declares, which the VST3
//! exporter lists as note expressions after VST3's six, under VST3's types
//! for MIDI 2.0's per-note controllers, and sends back out under those types.

use ::vst3::Steinberg::{kInvalidArgument, kResultOk};
use hapto_midi::{Message, NoteId, NoteKey};
use hapto_ump::scale::unit_to_32;

use super::super::{BusEvent, TestHost};
use super::{Sender, Table, note_on, play, playing};
use crate::info::NoteAddress;
use crate::layout::Stereo;
use crate::{Block, NoteController, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};

/// VST3's first type for an assignable per-note controller.
const ASSIGNABLE: u32 = 201_000;
/// VST3's first type for a registered per-note controller.
const REGISTERED: u32 = 202_000;

/// What a bowed string reads: its own bow pressure, its bow position, which
/// rests at the centre, and its bow noise, which rests at full and whose
/// index is the volume's number, then MIDI 2.0's playing position and
/// balance. It declares the volume too, which one of VST3's six stands for.
const BOWED: &[NoteController] = &[
    NoteController::assignable(0, "Bow Pressure"),
    NoteController::assignable(1, "Bow Position").with_default(0.5),
    NoteController::assignable(7, "Bow Noise").with_default(1.0),
    NoteController::registered(12),
    NoteController::registered(7),
    NoteController::registered(8),
];

/// A processor that plays nothing.
#[derive(Default)]
struct Quiet;

impl Processor for Quiet {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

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

/// A processor that sends these per-note controllers for each note-on, at
/// its frame:
///
/// - Bow pressure at 0.25 and playing position at 0.75, which the plugin
///   declares.
/// - Assignable controller 5 and the modulation, which it doesn't.
/// - Bow pressure for every note on the key, which names no note.
#[derive(Default)]
struct Bows;

impl Processor for Bows {
    type Layout = Stereo;

    fn process(&mut self, block: Block<'_, Stereo>) -> Status {
        let Block {
            midi, mut midi_out, ..
        } = block;
        for (frame, message) in midi.iter() {
            let Message::NoteOn(on) = message else {
                continue;
            };
            let Some(note) = message.note() else {
                continue;
            };
            let key = NoteKey::new(on.key);
            for answer in [
                Message::NoteAssignable {
                    note,
                    index: 0,
                    value: 0.25,
                },
                Message::NoteControl {
                    note,
                    controller: 12,
                    value: 0.75,
                },
                Message::NoteAssignable {
                    note,
                    index: 5,
                    value: 0.5,
                },
                Message::NoteControl {
                    note,
                    controller: 1,
                    value: 0.5,
                },
                Message::NoteAssignable {
                    note: key,
                    index: 0,
                    value: 0.5,
                },
            ] {
                midi_out.send(frame, answer);
            }
        }
        Status::Continue
    }
}

/// A plugin around processor `R` that declares [`BOWED`], and sends MIDI if
/// `SENDS`.
struct Bowed<R, const SENDS: bool>(R);

impl<R: Processor<Layout = Stereo> + Default, const SENDS: bool> Plugin for Bowed<R, SENDS> {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.bowed",
        vst3_class_id: [12; 16],
        note_controllers: BOWED,
        ..<Sender<R, SENDS> as Plugin>::INFO
    };
    type Params = Table;
    type Processor = R;

    fn new(_: Table, _parts: Parts) -> Self {
        Bowed(R::default())
    }

    fn activate(&mut self, _: &ProcessSetup) -> R {
        R::default()
    }
}

/// A bowed string that plays nothing.
type Listener = Bowed<Quiet, false>;

/// An expression of type `kind` at `value` for the note that the host named
/// 3, at frame 4.
fn expression(kind: u32, value: f64) -> BusEvent<'static> {
    BusEvent::Expression {
        offset: 4,
        id: 3,
        kind,
        value,
    }
}

/// An integer expression of type `kind` at `value` for the note that the host
/// named 3, at frame 4.
fn int_expression(kind: u32, value: u64) -> BusEvent<'static> {
    BusEvent::IntExpression {
        offset: 4,
        id: 3,
        kind,
        value,
    }
}

/// Returns the two words of each message past the note-on that the last block
/// decoded.
fn words_after_the_note<P: Plugin>(host: &TestHost<P>) -> Vec<[u32; 2]> {
    host.component()
        .heard(|midi| {
            midi.packets()
                .skip(1)
                .map(|packet| [packet.words[0], packet.words[1]])
                .collect()
        })
        .expect("active")
}

/// Returns each per-note controller that the last block decoded, with its
/// value and its note's id, after checking that it came at frame 4.
fn per_note<P: Plugin>(host: &TestHost<P>) -> Vec<(NoteAddress, f32, Option<NoteId>)> {
    host.component()
        .heard(|midi| {
            midi.iter()
                .filter_map(|(frame, message)| {
                    let read = match message {
                        Message::NoteControl {
                            note,
                            controller,
                            value,
                        } => (NoteAddress::Registered(controller), value, note.id),
                        Message::NoteAssignable { note, index, value } => {
                            (NoteAddress::Assignable(index), value, note.id)
                        }
                        _ => return None,
                    };
                    assert_eq!(frame, 4, "{message}");
                    Some(read)
                })
                .collect()
        })
        .expect("active")
}

/// Returns how many messages the last block decoded.
fn heard_count<P: Plugin>(host: &TestHost<P>) -> usize {
    host.component()
        .heard(|midi| midi.iter().count())
        .expect("active")
}

#[test]
fn a_plugin_s_note_controllers_are_listed_after_the_six_under_vst3_s_types_for_them() {
    let host = TestHost::<Listener>::new();
    let listed = host.note_expressions(0);
    let listed: Vec<(u32, &str)> = listed.iter().map(|(id, t)| (*id, t.as_str())).collect();
    assert_eq!(
        listed,
        [
            (0, "Volume"),
            (1, "Pan"),
            (2, "Tuning"),
            (3, "Vibrato"),
            (4, "Expression"),
            (5, "Brightness"),
            (ASSIGNABLE, "Bow Pressure"),
            (ASSIGNABLE + 1, "Bow Position"),
            (ASSIGNABLE + 7, "Bow Noise"),
            (REGISTERED + 12, "Playing Position"),
            (REGISTERED + 8, "Balance"),
        ],
        "the volume is listed once, as VST3's own, and assignable 7 is listed"
    );
    assert_eq!(host.note_expressions(15).len(), 11);
    assert_eq!(host.note_expressions(16), []);
}

#[test]
fn a_declared_controller_rests_where_it_says_and_is_bipolar_at_the_centre() {
    let host = TestHost::<Listener>::new();
    let rests = host.note_expression_rests(0);
    assert_eq!(
        rests[6..],
        [
            (ASSIGNABLE, 0.0, false),
            (ASSIGNABLE + 1, 0.5, true),
            (ASSIGNABLE + 7, 1.0, false),
            (REGISTERED + 12, 0.5, true),
            (REGISTERED + 8, 0.5, true),
        ]
    );
}

#[test]
fn a_host_asking_past_the_list_or_off_the_event_bus_is_refused() {
    let host = TestHost::<Listener>::new();
    assert_eq!(host.note_expression_answer(0, 0, 10, true), kResultOk);
    for (bus, channel, index) in [(0, 0, 11), (0, 0, -1), (1, 0, 0), (0, 16, 0)] {
        assert_eq!(
            host.note_expression_answer(bus, channel, index, true),
            kInvalidArgument,
            "bus {bus}, channel {channel}, index {index}"
        );
    }
    assert_eq!(
        host.note_expression_answer(0, 0, 0, false),
        kInvalidArgument,
        "no room for the info"
    );
}

#[test]
fn an_expression_of_a_declared_controller_reaches_the_plugin_as_that_per_note_controller() {
    let mut host = playing::<Listener>();
    play(
        &mut host,
        &[
            note_on(0, 60, 1.0, 0.0, 3),
            expression(ASSIGNABLE, 0.25),
            expression(REGISTERED + 12, 0.75),
            expression(ASSIGNABLE + 1, 1.0),
            expression(ASSIGNABLE + 7, 0.5),
        ],
        &[],
    );
    let note = Some(NoteId::hosts(3));
    assert_eq!(
        per_note(&host),
        [
            (NoteAddress::Assignable(0), 0.25, note),
            (NoteAddress::Registered(12), 0.75, note),
            (NoteAddress::Assignable(1), 1.0, note),
            (NoteAddress::Assignable(7), 0.5, note),
        ]
    );
    // The value comes at MIDI 2.0's full width, its low bits kept.
    let position = host.component().heard(|midi| {
        midi.packets()
            .find(|packet| packet.words[0] == 0x4000_3C0C)
            .map(|packet| packet.words[1])
    });
    assert_eq!(position, Some(Some(unit_to_32(0.75))));
    assert_eq!(unit_to_32(0.75), 0xBFFF_FFFF);
}

#[test]
fn an_expression_of_a_type_that_the_plugin_doesn_t_list_is_dropped() {
    let mut host = playing::<Listener>();
    let unlisted = [
        // An assignable controller the plugin doesn't declare.
        expression(ASSIGNABLE + 5, 0.5),
        // The volume under MIDI 2.0's type, which VST3's own volume stands
        // for.
        expression(REGISTERED + 7, 0.5),
        // A registered controller the plugin doesn't declare.
        expression(REGISTERED + 1, 0.5),
    ];
    let mut events = vec![note_on(0, 60, 1.0, 0.0, 3)];
    events.extend(unlisted);
    play(&mut host, &events, &[]);
    assert_eq!(heard_count(&host), 1, "the note-on alone");
    // A plugin that declares none lists only the six.
    let mut quiet = playing::<Sender<Quiet, false>>();
    play(
        &mut quiet,
        &[note_on(0, 60, 1.0, 0.0, 3), expression(ASSIGNABLE, 0.5)],
        &[],
    );
    assert_eq!(heard_count(&quiet), 1, "the note-on alone");
    assert_eq!(quiet.note_expressions(0).len(), 6);
}

#[test]
fn an_integer_expression_of_a_declared_controller_brings_its_32_bits_to_the_plugin() {
    let mut host = playing::<Listener>();
    play(
        &mut host,
        &[
            note_on(0, 60, 1.0, 0.0, 3),
            int_expression(ASSIGNABLE, 0x2AAA_AAC0),
            int_expression(REGISTERED + 12, 0xFFFF_FFFF),
            int_expression(REGISTERED + 8, 0),
        ],
        &[],
    );
    let note = Some(NoteId::hosts(3));
    let addresses: Vec<_> = per_note(&host)
        .into_iter()
        .map(|(address, _, id)| (address, id))
        .collect();
    assert_eq!(
        addresses,
        [
            (NoteAddress::Assignable(0), note),
            (NoteAddress::Registered(12), note),
            (NoteAddress::Registered(8), note),
        ]
    );
    assert_eq!(
        words_after_the_note(&host),
        [
            [0x4010_3C00, 0x2AAA_AAC0],
            [0x4000_3C0C, 0xFFFF_FFFF],
            [0x4000_3C08, 0],
        ]
    );
}

#[test]
fn an_integer_expression_of_one_of_the_six_holds_the_controller_s_own_bits() {
    let mut host = playing::<Listener>();
    // Middle C as MIDI 2.0's absolute pitch, and the volume, neither on the
    // curve of VST3's own type.
    let middle_c = 60 << 25;
    play(
        &mut host,
        &[
            note_on(0, 60, 1.0, 0.0, 3),
            int_expression(REGISTERED + 3, middle_c),
            int_expression(REGISTERED + 7, 0x4000_0000),
        ],
        &[],
    );
    assert_eq!(
        words_after_the_note(&host),
        [[0x4000_3C03, 60 << 25], [0x4000_3C07, 0x4000_0000]]
    );
}

#[test]
fn an_integer_expression_that_names_no_listed_controller_is_dropped() {
    let mut host = playing::<Listener>();
    let mut events = vec![note_on(0, 60, 1.0, 0.0, 3)];
    events.extend(
        [
            // Controllers that the plugin doesn't declare.
            ASSIGNABLE + 5,
            REGISTERED + 1,
            // The numbers either side of MIDI 2.0's two ranges.
            ASSIGNABLE - 1,
            ASSIGNABLE + 256,
            REGISTERED - 1,
            REGISTERED + 256,
            // VST3's own volume, which has no integer form.
            0,
        ]
        .map(|kind| int_expression(kind, 0x8000_0000)),
    );
    // A note that the host never named.
    events.push(BusEvent::IntExpression {
        offset: 4,
        id: 9,
        kind: ASSIGNABLE,
        value: 0x8000_0000,
    });
    play(&mut host, &events, &[]);
    assert_eq!(heard_count(&host), 1, "the note-on alone");
}

/// Returns each note expression in what the plugin sent, as its type, its
/// note's id and its value, after checking that it came at frame 4.
fn sent_expressions<P: Plugin>(host: &mut TestHost<P>) -> Vec<(u32, i32, f64)> {
    host.sent()
        .into_iter()
        .filter_map(|event| match event {
            BusEvent::Expression {
                offset,
                id,
                kind,
                value,
            } => {
                assert_eq!(offset, 4, "{event:?}");
                Some((kind, id, value))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_declared_controller_that_the_plugin_sends_on_goes_back_out_as_its_note_expression() {
    let mut host = playing::<Bowed<Thru, true>>();
    play(
        &mut host,
        &[
            note_on(0, 60, 1.0, 0.0, 3),
            expression(ASSIGNABLE, 0.25),
            expression(REGISTERED + 12, 0.75),
            expression(ASSIGNABLE + 7, 1.0),
            // The volume, which the plugin declares, goes out under VST3's
            // own type, not MIDI 2.0's.
            expression(0, 0.0625),
        ],
        &[],
    );
    let sent = sent_expressions(&mut host);
    assert_eq!(
        sent.iter()
            .map(|&(kind, id, _)| (kind, id))
            .collect::<Vec<_>>(),
        [
            (ASSIGNABLE, 3),
            (REGISTERED + 12, 3),
            (ASSIGNABLE + 7, 3),
            (0, 3)
        ]
    );
    for ((_, _, out), sent) in sent.iter().zip([0.25, 0.75, 1.0, 0.0625]) {
        assert!((out - sent).abs() < 1e-9, "{out} for {sent}");
    }
    assert_eq!(host.component().lost_out(), 0);
}

#[test]
fn only_a_listed_controller_for_a_note_that_its_host_named_goes_out() {
    let mut host = playing::<Bowed<Bows, true>>();
    // VST3 lets a host name a note 0, like any other id that isn't
    // negative.
    let mut on = note_on(0, 60, 1.0, 0.0, 0);
    if let BusEvent::NoteOn { offset, .. } = &mut on {
        *offset = 4;
    }
    play(&mut host, &[on], &[]);
    let sent: Vec<(u32, i32)> = sent_expressions(&mut host)
        .into_iter()
        .map(|(kind, id, _)| (kind, id))
        .collect();
    assert_eq!(sent, [(ASSIGNABLE, 0), (REGISTERED + 12, 0)]);
    assert_eq!(
        host.component().lost_out(),
        3,
        "assignable 5, the modulation, and bow pressure for the key"
    );
}

#[test]
fn a_declared_controller_reads_as_text_in_percent_and_back() {
    let host = TestHost::<Listener>::new();
    assert_eq!(
        host.expression_text(0, ASSIGNABLE, 0.25).as_deref(),
        Some("25%")
    );
    let near = |read: Option<f64>, value: f64| read.is_some_and(|read| (read - value).abs() < 1e-9);
    assert!(near(host.expression_value(0, REGISTERED + 12, "50%"), 0.5));
    assert_eq!(host.expression_text(0, ASSIGNABLE + 5, 0.25), None);
    assert_eq!(host.expression_text(16, ASSIGNABLE, 0.25), None);
}
