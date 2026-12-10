//! Tests of the per-note controllers that a plugin declares, which the VST3
//! exporter lists as note expressions after VST3's six, under VST3's types
//! for MIDI 2.0's per-note controllers.

use ::vst3::Steinberg::{kInvalidArgument, kResultOk};
use hapto_midi::{Message, NoteId};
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
fn a_declared_controller_that_the_plugin_sends_on_is_lost_and_counted() {
    let mut host = playing::<Bowed<Thru, true>>();
    play(
        &mut host,
        &[
            note_on(0, 60, 1.0, 0.0, 3),
            expression(ASSIGNABLE, 0.25),
            expression(REGISTERED + 12, 0.75),
        ],
        &[],
    );
    let sent = host.sent();
    assert!(
        matches!(sent[..], [BusEvent::NoteOn { id: 3, .. }]),
        "{sent:?}"
    );
    assert_eq!(host.component().lost_out(), 2);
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
