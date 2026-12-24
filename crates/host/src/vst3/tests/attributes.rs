//! Tests of a note's MIDI 2.0 attribute through the VST3 exporter, which
//! VST 3.8 carries as an integer note expression for the note's id, and
//! which a note-on's attribute may also come in as a note expression's value
//! from 0 to 1.

use hapto_midi::{Message, NoteId};
use hapto_ump::Attribute;

use super::super::component::midi::NOTES;
use super::super::{BusEvent, TestHost};
use super::{Sender, note_on, play, playing};
use crate::layout::Stereo;
use crate::{Block, Plugin, Processor, Status};

/// VST3's type for a note-on's attribute of type 0.
const ON: u32 = 203_000;
/// VST3's type for a note-off's attribute of type 0.
const OFF: u32 = 204_000;
/// The attribute type of a pitch, in 7.9 fixed point.
const PITCH: u32 = 3;
/// VST3's type for a tuning expression.
const TUNING: u32 = 2;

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

/// A processor that sends each note-on again under an id of its own, which
/// no host named.
#[derive(Default)]
struct Owns;

impl Processor for Owns {
    type Layout = Stereo;

    fn process(&mut self, block: Block<'_, Stereo>) -> Status {
        let Block {
            midi, mut midi_out, ..
        } = block;
        for (frame, message) in midi.iter() {
            if let Message::NoteOn(on) = message {
                midi_out.send(frame, Message::NoteOn(on.with_id(NoteId::own(1))));
            }
        }
        Status::Continue
    }
}

/// An integer note expression of VST3's type `kind` at `value`, for the note
/// that the host named `id`, at frame 4.
fn int(id: i32, kind: u32, value: u64) -> BusEvent<'static> {
    BusEvent::IntExpression {
        offset: 4,
        id,
        kind,
        value,
    }
}

/// A note-off on key `pitch` at frame 4, for the note that the host named
/// `id`.
fn note_off(pitch: i16, id: i32) -> BusEvent<'static> {
    BusEvent::NoteOff {
        offset: 4,
        channel: 0,
        pitch,
        velocity: 0.5,
        id,
    }
}

/// An attribute in the Orchestral Articulation Profile's classification
/// `classification`, counted from 0, which is attribute type 0x10 plus it,
/// with `data`.
fn orchestral(classification: u8, data: u16) -> Option<Attribute> {
    Some(Attribute {
        kind: 0x10 + classification,
        data,
    })
}

/// What the plugin heard of a note.
#[derive(Debug, PartialEq)]
enum Heard {
    /// A note-on, with its id and attribute.
    On(NoteId, Option<Attribute>),
    /// A note-off, with its id and attribute.
    Off(NoteId, Option<Attribute>),
    /// A note's own pitch, with its note's id and the pitch in semitones.
    Pitch(Option<NoteId>, f32),
}

/// Returns what the plugin heard of its notes in the last block, after
/// checking that each came at frame 4.
fn heard<P: Plugin>(host: &TestHost<P>) -> Vec<Heard> {
    host.component()
        .heard(|midi| {
            midi.iter()
                .filter_map(|(frame, message)| {
                    let heard = match message {
                        Message::NoteOn(on) => Heard::On(on.id, on.attribute()),
                        Message::NoteOff(off) => Heard::Off(off.id, off.attribute()),
                        Message::NotePitch { note, pitch } => {
                            Heard::Pitch(note.id, pitch.semitones())
                        }
                        _ => return None,
                    };
                    assert_eq!(frame, 4, "{message}");
                    Some(heard)
                })
                .collect()
        })
        .expect("active")
}

/// Returns how many messages the last block dropped.
fn dropped<P: Plugin>(host: &TestHost<P>) -> Option<u64> {
    host.component().heard(|midi| midi.dropped().messages)
}

#[test]
fn a_host_s_attribute_reaches_its_note_on_before_or_after_it_from_the_value_s_low_bits() {
    let mut host = playing::<Sender<Quiet, false>>();
    play(
        &mut host,
        &[
            note_on(4, 60, 1.0, 0.0, 3),
            int(3, ON + 0x10, 0xFFFF_0000_1234),
            int(4, ON + 0x11, 0x0042),
            note_on(4, 62, 1.0, 0.0, 4),
        ],
        &[],
    );
    assert_eq!(
        heard(&host),
        [
            Heard::On(NoteId::hosts(3), orchestral(0, 0x1234)),
            Heard::On(NoteId::hosts(4), orchestral(1, 0x0042)),
        ]
    );
}

/// A note expression of VST3's type `kind` at `value`, from 0 to 1, for the
/// note that the host named `id`, at frame 4.
fn valued(id: i32, kind: u32, value: f64) -> BusEvent<'static> {
    BusEvent::Expression {
        offset: 4,
        id,
        kind,
        value,
    }
}

#[test]
fn a_note_on_s_attribute_as_a_value_from_0_to_1_reaches_it_as_the_data_of_its_nearest_step() {
    let mut host = playing::<Sender<Quiet, false>>();
    play(
        &mut host,
        &[
            note_on(4, 60, 1.0, 0.0, 3),
            valued(3, ON + 0x10, f64::from(0x1234) / 65_535.0),
            // Just short of the next step's middle, so it rounds down.
            valued(4, ON + 0x11, (f64::from(0x0042) + 0.49) / 65_535.0),
            note_on(4, 62, 1.0, 0.0, 4),
            valued(5, ON + 0x1F, 1.0),
            note_on(4, 64, 1.0, 0.0, 5),
            // A value past either end is clamped, and the last one for a
            // note wins, whichever event carries it.
            valued(6, ON + 0x10, -2.0),
            int(6, ON + 0x11, 0x0007),
            valued(6, ON + 0x12, 2.0),
            note_on(4, 65, 1.0, 0.0, 6),
        ],
        &[],
    );
    assert_eq!(
        heard(&host),
        [
            Heard::On(NoteId::hosts(3), orchestral(0, 0x1234)),
            Heard::On(NoteId::hosts(4), orchestral(1, 0x0042)),
            Heard::On(NoteId::hosts(5), orchestral(0xF, 0xFFFF)),
            Heard::On(NoteId::hosts(6), orchestral(2, 0xFFFF)),
        ]
    );
}

#[test]
fn a_note_off_s_attribute_or_type_0_as_a_value_is_skipped() {
    let mut host = playing::<Sender<Quiet, false>>();
    play(
        &mut host,
        &[
            note_on(4, 60, 1.0, 0.0, 3),
            valued(3, OFF + 0x10, 0.5),
            valued(3, ON, 0.5),
            note_off(60, 3),
        ],
        &[],
    );
    assert_eq!(
        heard(&host),
        [
            Heard::On(NoteId::hosts(3), None),
            Heard::Off(NoteId::hosts(3), None),
        ]
    );
}

#[test]
fn the_last_attribute_for_a_note_wins_and_type_0_another_type_or_no_id_is_skipped() {
    let mut host = playing::<Sender<Quiet, false>>();
    play(
        &mut host,
        &[
            int(5, ON + 0x10, 1),
            int(5, ON + 0x11, 2),
            note_on(4, 60, 1.0, 0.0, 5),
            // Type 0 is a note-on without an attribute, and is skipped, so it
            // leaves the attribute before it.
            int(6, ON + 0x10, 1),
            int(6, ON, 7),
            note_on(4, 61, 1.0, 0.0, 6),
            // An assignable per-note controller's type, and a type past the
            // end of the note-on's and of the note-off's, each 256 past type
            // 0x10.
            int(7, 201_000, 9),
            int(7, ON + 256 + 0x10, 9),
            int(7, OFF + 256 + 0x10, 9),
            note_on(4, 62, 1.0, 0.0, 7),
            note_off(62, 7),
            // An attribute for a note that this block doesn't start.
            int(8, ON + 0x10, 3),
            // An attribute for no id, beside a note-on without one.
            int(-1, ON + 0x10, 4),
            note_on(4, 63, 1.0, 0.0, -1),
        ],
        &[],
    );
    let heard = heard(&host);
    assert_eq!(
        heard[..4],
        [
            Heard::On(NoteId::hosts(5), orchestral(1, 2)),
            Heard::On(NoteId::hosts(6), orchestral(0, 1)),
            Heard::On(NoteId::hosts(7), None),
            Heard::Off(NoteId::hosts(7), None),
        ]
    );
    assert!(
        matches!(heard[4..], [Heard::On(id, None)] if !id.is_hosts()),
        "{heard:?}"
    );
    assert_eq!(dropped(&host), Some(0));
}

#[test]
fn a_tuned_note_on_with_an_attribute_reaches_the_plugin_with_its_tuning_as_its_own_pitch() {
    let mut host = playing::<Sender<Quiet, false>>();
    play(
        &mut host,
        &[
            note_on(4, 60, 1.0, 50.0, 3),
            int(3, ON + 0x10, 0x1000),
            note_on(4, 62, 1.0, -25.0, 4),
        ],
        &[],
    );
    assert_eq!(
        heard(&host),
        [
            Heard::On(NoteId::hosts(3), orchestral(0, 0x1000)),
            Heard::Pitch(Some(NoteId::hosts(3)), 60.5),
            // Without the host's attribute, the tuning is the note-on's own.
            Heard::On(NoteId::hosts(4), Some(Attribute::pitch(61.75))),
        ]
    );
}

#[test]
fn a_note_s_expressions_move_it_from_the_pitch_that_the_host_s_attribute_gives_it() {
    let mut host = playing::<Sender<Quiet, false>>();
    let pitch = Attribute::pitch(60.5);
    play(
        &mut host,
        &[
            note_on(4, 60, 1.0, 0.0, 3),
            int(3, ON + PITCH, u64::from(pitch.data)),
            // A tuning at the centre, which leaves the note where it is.
            BusEvent::Expression {
                offset: 4,
                id: 3,
                kind: TUNING,
                value: 0.5,
            },
        ],
        &[],
    );
    assert_eq!(
        heard(&host),
        [
            Heard::On(NoteId::hosts(3), Some(pitch)),
            Heard::Pitch(Some(NoteId::hosts(3)), 60.5),
        ]
    );
}

#[test]
fn a_note_on_and_its_note_off_each_take_their_own_attribute() {
    let mut host = playing::<Sender<Quiet, false>>();
    play(
        &mut host,
        &[
            note_on(4, 60, 1.0, 0.0, 3),
            note_off(60, 3),
            int(3, OFF + 0x10, 0x2300),
            int(3, ON + 0x11, 0x0005),
        ],
        &[],
    );
    assert_eq!(
        heard(&host),
        [
            Heard::On(NoteId::hosts(3), orchestral(1, 0x0005)),
            Heard::Off(NoteId::hosts(3), orchestral(0, 0x2300)),
        ]
    );
}

#[test]
fn a_note_on_at_velocity_0_ends_its_note_with_the_host_s_note_off_attribute() {
    let mut host = playing::<Sender<Quiet, false>>();
    play(
        &mut host,
        &[
            note_on(4, 60, 1.0, 0.0, 3),
            int(3, ON + 0x10, 1),
            note_on(4, 60, 0.0, 0.0, 3),
            int(3, OFF + 0x10, 2),
        ],
        &[],
    );
    assert_eq!(
        heard(&host),
        [
            Heard::On(NoteId::hosts(3), orchestral(0, 1)),
            Heard::Off(NoteId::hosts(3), orchestral(0, 2)),
        ]
    );
}

#[test]
fn attributes_past_the_256_that_a_block_keeps_are_dropped_and_counted() {
    let mut host = playing::<Sender<Quiet, false>>();
    // 256 attributes, or fewer under Miri, and one more.
    let past = NOTES as i32;
    let mut events: Vec<_> = (0..=past).map(|id| int(id, ON + 0x10, 1)).collect();
    // A note that the block already keeps takes its last attribute.
    events.push(int(0, ON + 0x11, 2));
    events.push(note_on(4, 60, 1.0, 0.0, 0));
    events.push(note_on(4, 61, 1.0, 0.0, past));
    play(&mut host, &events, &[]);
    assert_eq!(
        heard(&host),
        [
            Heard::On(NoteId::hosts(0), orchestral(1, 2)),
            Heard::On(NoteId::hosts(past.unsigned_abs()), None),
        ]
    );
    assert_eq!(dropped(&host), Some(1));
}

#[test]
fn a_note_s_attributes_go_back_out_with_it_and_a_note_on_s_pitch_as_its_tuning() {
    let mut host = playing::<Sender<Thru, true>>();
    play(
        &mut host,
        &[
            note_on(4, 60, 1.0, 0.0, 0),
            int(0, ON + 0x10, 0x1234),
            note_off(60, 0),
            int(0, OFF + 0x10, 0x2300),
            // A note-on's pitch goes out as its tuning, and a note-off's as an
            // attribute.
            note_on(4, 64, 1.0, 25.0, 5),
            note_off(64, 5),
            int(5, OFF + PITCH, 0x7800),
        ],
        &[],
    );
    let sent = host.sent();
    // A note-off's attribute goes out before it, while its note sounds.
    assert!(
        matches!(
            sent[..],
            [
                BusEvent::NoteOn { id: 0, .. },
                BusEvent::IntExpression {
                    offset: 4,
                    id: 0,
                    kind: 203_016,
                    value: 0x1234,
                },
                BusEvent::IntExpression {
                    offset: 4,
                    id: 0,
                    kind: 204_016,
                    value: 0x2300,
                },
                BusEvent::NoteOff { id: 0, .. },
                BusEvent::NoteOn { id: 5, tuning, .. },
                BusEvent::IntExpression {
                    offset: 4,
                    id: 5,
                    kind: 204_003,
                    value: 0x7800,
                },
                BusEvent::NoteOff { id: 5, .. },
            ] if (tuning - 25.0).abs() < 0.01
        ),
        "{sent:?}"
    );
    assert_eq!(host.component().lost_out(), 0);
}

#[test]
fn a_tuned_note_with_an_attribute_goes_back_out_with_its_tuning_as_an_expression() {
    let mut host = playing::<Sender<Thru, true>>();
    play(
        &mut host,
        &[note_on(4, 62, 1.0, 50.0, 4), int(4, ON + 0x10, 1)],
        &[],
    );
    let sent = host.sent();
    // VST3's tuning reaches 120 semitones either way, so half a semitone up
    // is 0.5 / 240 past the centre.
    assert!(
        matches!(
            sent[..],
            [
                BusEvent::NoteOn { id: 4, tuning, .. },
                BusEvent::IntExpression { id: 4, kind: 203_016, value: 1, .. },
                BusEvent::Expression { id: 4, kind: TUNING, value, .. },
            ] if tuning == 0.0 && (value - (0.5 + 0.5 / 240.0)).abs() < 1e-6
        ),
        "{sent:?}"
    );
    assert_eq!(host.component().lost_out(), 0);
}

#[test]
fn an_attribute_for_a_note_that_the_plugin_made_up_is_lost_and_counted() {
    let mut host = playing::<Sender<Owns, true>>();
    play(
        &mut host,
        &[note_on(4, 60, 1.0, 0.0, 3), int(3, ON + 0x10, 1)],
        &[],
    );
    let sent = host.sent();
    assert!(
        matches!(sent[..], [BusEvent::NoteOn { id: -1, .. }]),
        "{sent:?}"
    );
    assert_eq!(host.component().lost_out(), 1);
}
