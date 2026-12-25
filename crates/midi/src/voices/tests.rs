use hapto_audio::AudioBuf;
use hapto_audio::Status;
use hapto_audio::layout::Mono;
use hapto_ump::{Event, EventList};

use super::tuning::Tuning;
use super::{Expression, Poly, Voice, VoiceAudio};
use crate::controller::{self, number};
use crate::{
    Centred, Channel, Group, Key, Message, MidiList, NoteId, NoteKey, NoteOff, NoteOn, Pitch,
};

/// A voice that records its calls and the last expression it rendered.
#[derive(Debug, Default)]
struct Probe {
    note: Option<NoteOn>,
    released: Option<NoteOff>,
    starts: usize,
    pitch: f32,
    pressure: f32,
    timbre: f32,
    damper: f32,
    volume: f32,
    wheel: f32,
    expression: f32,
    done: bool,
}

impl Voice<Mono> for Probe {
    fn start(&mut self, note: &NoteOn) {
        *self = Probe {
            note: Some(*note),
            starts: self.starts + 1,
            ..Probe::default()
        };
    }

    fn release(&mut self, note: &NoteOff) {
        assert!(self.released.is_none(), "released twice");
        self.released = Some(*note);
    }

    fn render(&mut self, expression: &Expression<'_>, out: &mut VoiceAudio<'_, Mono>) {
        self.pitch = expression.pitch.semitones();
        self.pressure = expression.pressure;
        self.timbre = expression.timbre.get();
        self.damper = expression.damper;
        self.volume = expression.get(controller::VOLUME);
        self.wheel = expression.get(controller::MOD_WHEEL);
        self.expression = expression.get(controller::EXPRESSION);
        for frame in out.frames_mut() {
            frame.add(1.0);
        }
    }

    fn is_done(&self) -> bool {
        self.done
    }
}

fn poly(count: usize) -> Poly<Probe, Mono> {
    Poly::new(count, Probe::default)
}

fn on(key: u8, id: u32) -> Message<'static> {
    Message::NoteOn(NoteOn::new(Key::from_wire(key), 1.0).with_id(NoteId::own(id)))
}

fn off(key: u8, id: u32) -> Message<'static> {
    let note = NoteOn::new(Key::from_wire(key), 1.0).with_id(NoteId::own(id));
    Message::NoteOff(note.off(0.5))
}

fn control(controller: u8, value: f32) -> Message<'static> {
    Message::Control {
        group: Group::FIRST,
        channel: Channel::FIRST,
        controller,
        value,
    }
}

fn key(key: u8, id: Option<NoteId>) -> NoteKey {
    NoteKey {
        group: Group::FIRST,
        channel: Channel::FIRST,
        key: Key::from_wire(key),
        id,
    }
}

fn send(voices: &mut Poly<Probe, Mono>, messages: &[Message<'_>]) {
    for message in messages {
        voices.handle(message);
    }
}

/// Renders a frame, so every sounding voice reads its expression.
fn render(voices: &mut Poly<Probe, Mono>) {
    let mut buffer = AudioBuf::<Mono>::new(1);
    voices.render(&mut buffer.audio());
}

/// Returns the voice playing note `id`.
fn playing(voices: &mut Poly<Probe, Mono>, id: u32) -> &Probe {
    render(voices);
    let mut found = voices
        .voices_mut()
        .filter(|voice| voice.note.is_some_and(|note| note.id == NoteId::own(id)));
    let voice = found.next().expect("a voice plays the note");
    assert!(found.next().is_none(), "one voice plays it");
    voice
}

fn sounding(voices: &Poly<Probe, Mono>) -> Vec<u8> {
    voices.notes().map(|note| note.key.wire()).collect()
}

#[test]
fn a_note_takes_an_idle_voice_and_its_note_off_releases_it() {
    let mut voices = poly(2);
    send(&mut voices, &[on(60, 1)]);
    assert_eq!(sounding(&voices), [60]);
    assert!(playing(&mut voices, 1).released.is_none());
    send(&mut voices, &[off(60, 1)]);
    assert_eq!(
        playing(&mut voices, 1).released.map(|off| off.velocity),
        Some(0.5)
    );
    // It sounds until it is done.
    voices.voices_mut().for_each(|voice| voice.done = true);
    render(&mut voices);
    assert!(voices.is_silent());
}

#[test]
fn a_full_poly_takes_a_released_voice_then_a_pedal_held_one_then_the_oldest() {
    let mut voices = poly(3);
    send(&mut voices, &[on(60, 1), on(62, 2), on(64, 3), off(62, 2)]);
    send(&mut voices, &[control(number::SUSTAIN, 1.0), off(64, 3)]);
    // 62 is released, 64 held by the pedal, 60 held by its key.
    send(&mut voices, &[on(65, 4)]);
    assert_eq!(sounding(&voices), [60, 65, 64]);
    send(&mut voices, &[on(67, 5)]);
    assert_eq!(sounding(&voices), [60, 65, 67]);
    // Every key is held now, so the oldest goes.
    send(&mut voices, &[on(69, 6)]);
    assert_eq!(sounding(&voices), [69, 65, 67]);
    assert_eq!(
        voices.voices_mut().map(|voice| voice.starts).sum::<usize>(),
        6
    );
}

#[test]
fn the_same_key_twice_sounds_twice_and_each_note_off_ends_its_own() {
    let mut voices = poly(4);
    send(&mut voices, &[on(60, 1), on(60, 2)]);
    assert_eq!(sounding(&voices), [60, 60]);
    send(&mut voices, &[off(60, 1)]);
    assert!(playing(&mut voices, 1).released.is_some());
    assert!(playing(&mut voices, 2).released.is_none());
}

#[test]
fn a_note_only_the_pedal_holds_lets_go_when_its_key_is_struck_again() {
    let mut voices = poly(4);
    send(
        &mut voices,
        &[control(number::SUSTAIN, 1.0), on(60, 1), off(60, 1)],
    );
    assert!(playing(&mut voices, 1).released.is_none());
    send(&mut voices, &[on(60, 2)]);
    assert!(playing(&mut voices, 1).released.is_some());
    assert!(playing(&mut voices, 2).released.is_none());
}

#[test]
fn the_sustain_pedal_holds_until_it_comes_up_and_the_damper_follows_half_pedal() {
    let mut voices = poly(2);
    send(&mut voices, &[on(60, 1)]);
    assert_eq!(playing(&mut voices, 1).damper, 0.0, "its key holds it");
    send(&mut voices, &[control(number::SUSTAIN, 1.0), off(60, 1)]);
    let voice = playing(&mut voices, 1);
    assert!((voice.released, voice.damper) == (None, 0.0));
    // Half pedal is still down, with the damper halfway to the string.
    send(&mut voices, &[control(number::SUSTAIN, 0.5)]);
    let voice = playing(&mut voices, 1);
    assert!((voice.released, voice.damper) == (None, 0.5));
    send(&mut voices, &[control(number::SUSTAIN, 0.25)]);
    let voice = playing(&mut voices, 1);
    assert!(voice.released.is_some());
    assert_eq!(voice.damper, 0.75);
}

#[test]
fn the_sostenuto_pedal_holds_only_the_notes_whose_keys_were_down_as_it_went_down() {
    let mut voices = poly(4);
    send(
        &mut voices,
        &[on(60, 1), control(number::SOSTENUTO, 1.0), on(64, 2)],
    );
    send(&mut voices, &[off(60, 1), off(64, 2)]);
    assert!(playing(&mut voices, 1).released.is_none());
    assert_eq!(playing(&mut voices, 1).damper, 0.0);
    assert!(playing(&mut voices, 2).released.is_some());
    send(&mut voices, &[control(number::SOSTENUTO, 0.0)]);
    assert!(playing(&mut voices, 1).released.is_some());
}

/// A key that the sostenuto pedal holds, struck again, rings on while the
/// pedal stays down, as a piano's does.
#[test]
fn a_key_the_sostenuto_holds_rings_on_when_struck_again() {
    let mut voices = poly(4);
    send(
        &mut voices,
        &[
            on(60, 1),
            control(number::SOSTENUTO, 1.0),
            off(60, 1),
            on(60, 2),
            off(60, 2),
        ],
    );
    assert!(playing(&mut voices, 1).released.is_some(), "let go of");
    assert!(playing(&mut voices, 2).released.is_none());
    send(&mut voices, &[control(number::SOSTENUTO, 0.0)]);
    assert!(playing(&mut voices, 2).released.is_some());
}

/// The damper falls on a note whose key is struck again, so that a voice that
/// damps by it doesn't pile up under a pedal that is down.
#[test]
fn a_note_whose_key_is_struck_again_is_damped_whatever_its_pedals_do() {
    for pedal in [number::SUSTAIN, number::SOSTENUTO] {
        let mut voices = poly(4);
        send(
            &mut voices,
            &[on(60, 1), control(pedal, 1.0), off(60, 1), on(60, 2)],
        );
        let voice = playing(&mut voices, 1);
        assert!(voice.released.is_some());
        assert_eq!(voice.damper, 1.0, "pedal {pedal} is down");
        assert_eq!(playing(&mut voices, 2).damper, 0.0);
        // The pedal pressed again catches only the note that its key let go.
        send(
            &mut voices,
            &[
                off(60, 2),
                control(pedal, 0.0),
                control(number::SUSTAIN, 1.0),
            ],
        );
        assert_eq!(playing(&mut voices, 1).damper, 1.0);
        assert_eq!(playing(&mut voices, 2).damper, 0.0);
    }
}

/// The same with the pedal changed on each note: the key comes up with the
/// pedal up, and the pedal goes down before the key is struck again.
#[test]
fn repeats_with_the_pedal_changed_between_them_leave_one_voice_ringing() {
    let mut voices = poly(16);
    for id in 1..=8 {
        send(
            &mut voices,
            &[
                on(60, id),
                control(number::SUSTAIN, 0.0),
                off(60, id),
                control(number::SUSTAIN, 1.0),
            ],
        );
    }
    render(&mut voices);
    let ringing = voices
        .voices_mut()
        .filter(|voice| voice.note.is_some() && voice.damper == 0.0)
        .count();
    assert_eq!(ringing, 1);
}

#[test]
fn all_sound_off_frees_the_channel_at_once_and_all_notes_off_leaves_the_pedal_its_notes() {
    let mut voices = poly(4);
    send(
        &mut voices,
        &[on(60, 1), on(62, 2), control(number::ALL_SOUND_OFF, 0.0)],
    );
    assert!(voices.is_silent());
    send(
        &mut voices,
        &[on(60, 3), control(number::ALL_NOTES_OFF, 0.0)],
    );
    assert!(playing(&mut voices, 3).released.is_some());
    send(&mut voices, &[control(number::SUSTAIN, 1.0), on(62, 4)]);
    // Mono Mode On (126) ends notes too, but the pedal still holds this one.
    send(&mut voices, &[control(126, 0.0)]);
    assert!(playing(&mut voices, 4).released.is_none());
    send(&mut voices, &[control(number::SUSTAIN, 0.0)]);
    assert!(playing(&mut voices, 4).released.is_some());
}

#[test]
fn reset_all_controllers_resets_the_bend_pressure_and_pedals_but_not_the_volume() {
    let mut voices = poly(2);
    let channel = (Group::FIRST, Channel::FIRST);
    send(
        &mut voices,
        &[
            Message::Bend {
                group: channel.0,
                channel: channel.1,
                value: Centred::new(1.0),
            },
            Message::Pressure {
                group: channel.0,
                channel: channel.1,
                value: 0.5,
            },
            control(number::VOLUME, 0.25),
            control(number::SUSTAIN, 1.0),
            on(60, 1),
            Message::NotePressure {
                note: key(60, None),
                value: 0.75,
            },
            off(60, 1),
        ],
    );
    let voice = playing(&mut voices, 1);
    assert_eq!(
        (voice.pitch, voice.pressure, voice.volume),
        (62.0, 0.75, 0.25)
    );
    send(&mut voices, &[control(number::RESET_ALL_CONTROLLERS, 0.0)]);
    let voice = playing(&mut voices, 1);
    assert_eq!(
        (voice.pitch, voice.pressure, voice.volume),
        (60.0, 0.0, 0.25)
    );
    assert!(voice.released.is_some(), "the pedal came up");
}

#[test]
fn a_key_s_per_note_controllers_carry_to_its_next_note_until_it_is_reset() {
    let mut voices = poly(4);
    send(&mut voices, &[on(60, 1)]);
    let note = key(60, Some(NoteId::own(1)));
    send(
        &mut voices,
        &[Message::NoteControl {
            note,
            controller: number::BRIGHTNESS,
            value: 1.0,
        }],
    );
    assert_eq!(playing(&mut voices, 1).timbre, 1.0);
    send(&mut voices, &[off(60, 1), on(60, 2)]);
    assert_eq!(playing(&mut voices, 2).timbre, 1.0);
    // A reset with a detach keeps the sounding note's values but not the
    // next note's.
    send(
        &mut voices,
        &[Message::NoteManagement {
            note: key(60, Some(NoteId::own(2))),
            detach: true,
            reset: true,
        }],
    );
    assert_eq!(playing(&mut voices, 2).timbre, 1.0);
    send(&mut voices, &[on(60, 3)]);
    assert_eq!(playing(&mut voices, 3).timbre, 0.0);
}

/// Pressure is the one per-note value that a key doesn't keep, because a
/// drum module chokes a cymbal at full pressure and never sends a 0 after it.
#[test]
fn a_key_s_next_note_starts_unpressed() {
    let mut voices = poly(4);
    let note = key(60, None);
    send(
        &mut voices,
        &[on(60, 1), Message::NotePressure { note, value: 1.0 }],
    );
    assert_eq!(playing(&mut voices, 1).pressure, 1.0);
    send(&mut voices, &[off(60, 1), on(60, 2)]);
    assert_eq!(playing(&mut voices, 2).pressure, 0.0);
}

#[test]
fn a_note_on_s_own_pitch_beats_the_one_its_key_was_left_at() {
    let mut voices = poly(4);
    send(
        &mut voices,
        &[
            on(60, 1),
            Message::NotePitch {
                note: key(60, Some(NoteId::own(1))),
                pitch: Pitch::new(60.5),
            },
            off(60, 1),
        ],
    );
    let own_pitch = NoteOn::new(Key::C4, 1.0)
        .with_id(NoteId::own(2))
        .with_pitch(Pitch::new(59.75));
    send(&mut voices, &[Message::NoteOn(own_pitch)]);
    assert_eq!(playing(&mut voices, 2).pitch, 59.75);
    // A note-on with no pitch of its own starts from its key's.
    send(&mut voices, &[on(60, 3)]);
    assert_eq!(playing(&mut voices, 3).pitch, 60.5);
}

#[test]
fn a_reset_without_a_detach_resets_the_sounding_note_too() {
    let mut voices = poly(2);
    let note = key(60, Some(NoteId::own(1)));
    send(
        &mut voices,
        &[on(60, 1), Message::NotePressure { note, value: 0.5 }],
    );
    send(
        &mut voices,
        &[Message::NoteManagement {
            note,
            detach: false,
            reset: true,
        }],
    );
    assert_eq!(playing(&mut voices, 1).pressure, 0.0);
}

/// A per-note message that names no note, as a MIDI 1.0 keyboard's poly
/// aftertouch and a MIDI 2.0 source without note ids send, is for every note
/// on its key, a releasing one included, but not for a note on another key or
/// one that its host names.
#[test]
fn a_per_note_message_that_names_no_note_reaches_every_note_on_its_key() {
    let mut voices = poly(4);
    let named = NoteOn::new(Key::C4, 1.0).with_id(NoteId::hosts(7));
    send(
        &mut voices,
        &[
            on(60, 1),
            off(60, 1),
            on(60, 2),
            on(62, 3),
            Message::NoteOn(named),
        ],
    );
    let note = key(60, None);
    send(&mut voices, &[Message::NotePressure { note, value: 0.5 }]);
    assert_eq!(playing(&mut voices, 1).pressure, 0.5, "the releasing note");
    assert_eq!(playing(&mut voices, 2).pressure, 0.5);
    assert_eq!(playing(&mut voices, 3).pressure, 0.0, "another key's note");
    let host_s = voices
        .voices_mut()
        .find(|voice| voice.note.is_some_and(|note| note.id == NoteId::hosts(7)))
        .expect("the note its host names");
    assert_eq!(host_s.pressure, 0.0, "the note its host names");
}

/// Per-note management's detach leaves a note as it is when its key's
/// per-note controllers change, and the key's next note starts from them.
#[test]
fn a_detached_note_keeps_its_values_when_its_key_s_change() {
    let mut voices = poly(4);
    let note = key(60, None);
    send(&mut voices, &[on(60, 1), brightness(note, 0.75)]);
    send(
        &mut voices,
        &[
            Message::NoteManagement {
                note,
                detach: true,
                reset: false,
            },
            brightness(note, 1.0),
        ],
    );
    assert_eq!(playing(&mut voices, 1).timbre, 0.5);
    send(&mut voices, &[on(60, 2)]);
    assert_eq!(playing(&mut voices, 2).timbre, 1.0);
}

/// A reset that names no note resets its key and every note on it, but not a
/// note that a detach in the same message leaves as it is.
#[test]
fn a_reset_that_names_no_note_resets_the_notes_on_its_key() {
    let mut voices = poly(4);
    let note = key(60, None);
    let reset = |detach| Message::NoteManagement {
        note,
        detach,
        reset: true,
    };
    send(&mut voices, &[on(60, 1), brightness(note, 1.0)]);
    send(&mut voices, &[reset(false)]);
    assert_eq!(playing(&mut voices, 1).timbre, 0.0);
    send(&mut voices, &[brightness(note, 1.0), reset(true)]);
    assert_eq!(playing(&mut voices, 1).timbre, 1.0, "detached first");
    send(&mut voices, &[on(60, 2)]);
    assert_eq!(playing(&mut voices, 2).timbre, 0.0, "the key was reset");
}

/// Returns a note's own brightness (74), which its key keeps for its next
/// note.
fn brightness(note: NoteKey, value: f32) -> Message<'static> {
    Message::NoteControl {
        note,
        controller: number::BRIGHTNESS,
        value,
    }
}

#[test]
fn a_per_note_controller_that_comes_before_its_note_arrives_with_it() {
    let mut voices = poly(2);
    send(
        &mut voices,
        &[
            Message::NotePitch {
                note: key(60, None),
                pitch: Pitch::new(60.5),
            },
            on(60, 1),
        ],
    );
    assert_eq!(playing(&mut voices, 1).pitch, 60.5);
}

#[test]
fn a_note_its_host_names_starts_from_the_defaults_and_keeps_its_own() {
    let mut voices = poly(4);
    let named = |id| NoteOn::new(Key::C4, 1.0).with_id(NoteId::hosts(id));
    send(&mut voices, &[Message::NoteOn(named(7))]);
    let note = key(60, Some(NoteId::hosts(7)));
    send(
        &mut voices,
        &[Message::NoteBend {
            note,
            value: Centred::new(0.5),
        }],
    );
    send(&mut voices, &[Message::NoteOff(named(7).off(0.5))]);
    send(&mut voices, &[Message::NoteOn(named(8))]);
    render(&mut voices);
    let pitches: Vec<f32> = voices
        .voices_mut()
        .filter(|v| v.note.is_some())
        .map(|v| v.pitch)
        .collect();
    assert_eq!(
        pitches,
        [84.0, 60.0],
        "a full bend of 48, halved, on the first alone"
    );
}

/// A host may name a new note with the id of one still in its release, so a
/// message with that id is for the newest note it names.
#[test]
fn a_host_s_id_used_again_names_its_newest_note() {
    let mut voices = poly(4);
    let named = NoteOn::new(Key::A4, 1.0).with_id(NoteId::hosts(69));
    send(
        &mut voices,
        &[
            Message::NoteOn(named),
            Message::NoteOff(named.off(0.5)),
            Message::NoteOn(named),
            Message::NoteBend {
                note: key(69, Some(NoteId::hosts(69))),
                value: Centred::new(0.5),
            },
        ],
    );
    render(&mut voices);
    let notes: Vec<(bool, f32)> = voices
        .voices_mut()
        .filter(|voice| voice.note.is_some())
        .map(|voice| (voice.released.is_some(), voice.pitch))
        .collect();
    assert_eq!(notes, [(true, 69.0), (false, 69.0 + 24.0)]);
}

/// A note-off ends the note that its id names on its key, so notes that
/// share an id, as `NoteOn::new` gives them, end one key at a time.
#[test]
fn a_note_off_ends_the_note_its_id_names_on_its_key() {
    let mut voices = poly(4);
    let middle_c = NoteOn::new(Key::C4, 1.0);
    let e4 = NoteOn::new(Key::new(64).expect("a key"), 1.0);
    send(
        &mut voices,
        &[
            Message::NoteOn(middle_c),
            Message::NoteOn(e4),
            Message::NoteOff(middle_c.off(0.5)),
        ],
    );
    let released: Vec<(u8, bool)> = voices
        .voices_mut()
        .filter_map(|voice| Some((voice.note?.key.wire(), voice.released.is_some())))
        .collect();
    assert_eq!(released, [(60, true), (64, false)]);
}

#[test]
fn the_pitch_adds_the_bends_and_tunings_to_the_key_s_pitch() {
    let mut voices = poly(1);
    let (group, channel) = (Group::FIRST, Channel::FIRST);
    let registered = |index, value| Message::Registered {
        group,
        channel,
        bank: 0,
        index,
        value,
    };
    send(
        &mut voices,
        &[
            Message::BendRange {
                group,
                channel,
                semitones: 12.0,
            },
            Message::Bend {
                group,
                channel,
                value: Centred::new(0.5),
            },
            // A note's own full bend moves 24 semitones.
            registered(7, 24.0 / 128.0),
            // Half a semitone sharp, and 2 semitones up.
            registered(1, 0.75),
            registered(2, 66.0 / 128.0),
            on(60, 1),
            Message::NoteBend {
                note: key(60, Some(NoteId::own(1))),
                value: Centred::new(-0.25),
            },
        ],
    );
    let pitch = playing(&mut voices, 1).pitch;
    assert!(
        (pitch - (60.0 + 6.0 - 6.0 + 0.5 + 2.0)).abs() < 1e-4,
        "{pitch}"
    );
}

/// MIDI 2.0 leaves the 25 bits below the semitones undefined, and a MIDI 1.0
/// sender may fill them with a data entry low byte.
#[test]
fn a_coarse_tuning_is_its_whole_semitones_whatever_the_bits_below_them() {
    let mut voices = poly(1);
    let mut tuned = |value: f32| {
        let coarse = Message::Registered {
            group: Group::FIRST,
            channel: Channel::FIRST,
            bank: 0,
            index: 2,
            value,
        };
        send(&mut voices, &[coarse, on(60, 1)]);
        playing(&mut voices, 1).pitch
    };
    assert_eq!(tuned(76.0 / 128.0), 72.0);
    assert_eq!(tuned((76.0 + 100.0 / 128.0) / 128.0), 72.0);
    assert_eq!(tuned(0.0), 60.0 - 64.0);
    assert_eq!(tuned(1.0), 60.0 + 63.0);
}

#[test]
fn a_pitch_of_the_note_s_own_overrides_the_tuning() {
    let mut voices = poly(2).with_tuning(Tuning::from_fn(|key| {
        Pitch::new(f32::from(key.wire()) + 0.25)
    }));
    send(&mut voices, &[on(60, 1)]);
    assert_eq!(playing(&mut voices, 1).pitch, 60.25);
    let attributed = NoteOn::new(Key::new(62).expect("a key"), 1.0)
        .with_id(NoteId::own(2))
        .with_pitch(Pitch::new(61.5));
    send(&mut voices, &[Message::NoteOn(attributed)]);
    assert_eq!(playing(&mut voices, 2).pitch, 61.5);
    send(
        &mut voices,
        &[Message::NotePitch {
            note: key(60, Some(NoteId::own(1))),
            pitch: Pitch::new(59.0),
        }],
    );
    assert_eq!(playing(&mut voices, 1).pitch, 59.0);
}

#[test]
fn a_controller_reads_the_note_s_own_then_its_channel_s_then_its_default() {
    let mut voices = poly(2);
    send(&mut voices, &[on(60, 1)]);
    assert_eq!(playing(&mut voices, 1).volume, controller::VOLUME.default());
    send(&mut voices, &[control(number::VOLUME, 0.5)]);
    assert_eq!(playing(&mut voices, 1).volume, 0.5);
    send(
        &mut voices,
        &[Message::NoteControl {
            note: key(60, Some(NoteId::own(1))),
            controller: number::VOLUME,
            value: 0.25,
        }],
    );
    assert_eq!(playing(&mut voices, 1).volume, 0.25);
}

#[test]
fn each_group_s_channels_are_its_own() {
    let mut voices = poly(2);
    send(
        &mut voices,
        &[
            on(60, 1),
            Message::Bend {
                group: Group::number(2),
                channel: Channel::FIRST,
                value: Centred::new(1.0),
            },
            Message::Control {
                group: Group::number(2),
                channel: Channel::FIRST,
                controller: number::ALL_SOUND_OFF,
                value: 0.0,
            },
        ],
    );
    assert_eq!(playing(&mut voices, 1).pitch, 60.0);
}

#[test]
fn play_starts_a_note_at_the_frame_it_arrives_and_sleeps_once_no_voice_sounds() {
    let mut voices = poly(2);
    let mut packets = EventList::with_capacity(2);
    packets.push(Event::new(4, [0x4090_3C00, 0xFFFF_0000, 0, 0]));
    let mut list = MidiList::new();
    list.read(&packets, 8);
    let mut buffer = AudioBuf::<Mono>::new(8);
    assert_eq!(voices.play(buffer.audio(), list.midi()), Status::Continue);
    assert_eq!(
        buffer.channels()[0],
        [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]
    );
    voices.voices_mut().for_each(|voice| voice.done = true);
    let mut quiet = AudioBuf::<Mono>::new(8);
    assert_eq!(
        voices.play(quiet.audio(), crate::Midi::default()),
        Status::Sleep
    );
}

fn on_at(channel: u8, key: u8, id: u32) -> Message<'static> {
    let mut note = NoteOn::new(Key::from_wire(key), 1.0).with_id(NoteId::own(id));
    note.channel = Channel::number(channel);
    Message::NoteOn(note)
}

fn off_at(channel: u8, key: u8, id: u32) -> Message<'static> {
    let mut note = NoteOn::new(Key::from_wire(key), 1.0).with_id(NoteId::own(id));
    note.channel = Channel::number(channel);
    Message::NoteOff(note.off(0.5))
}

fn pressure_at(channel: u8, value: f32) -> Message<'static> {
    Message::Pressure {
        group: Group::FIRST,
        channel: Channel::number(channel),
        value,
    }
}

fn bend_at(channel: u8, value: f32) -> Message<'static> {
    Message::Bend {
        group: Group::FIRST,
        channel: Channel::number(channel),
        value: Centred::new(value),
    }
}

fn control_at(channel: u8, controller: u8, value: f32) -> Message<'static> {
    Message::Control {
        group: Group::FIRST,
        channel: Channel::number(channel),
        controller,
        value,
    }
}

/// Returns an MPE Configuration Message on `channel` for `members` member
/// channels, upgraded from MIDI 1.0.
fn configuration(channel: u8, members: u8) -> Message<'static> {
    Message::Registered {
        group: Group::FIRST,
        channel: Channel::number(channel),
        bank: 0,
        index: 6,
        value: f32::from(members) / 128.0,
    }
}

#[test]
fn mpe_is_off_until_the_plugin_turns_it_on() {
    let mut voices = poly(2);
    send(&mut voices, &[configuration(1, 15), on_at(2, 60, 1)]);
    send(&mut voices, &[bend_at(2, 0.5), bend_at(1, 1.0)]);
    assert_eq!(
        playing(&mut voices, 1).pitch,
        61.0,
        "channel 2's own range of 2"
    );
}

#[test]
fn a_member_note_bends_by_its_channel_and_its_master_and_answers_its_master_s_pedal() {
    let mut voices = poly(4).with_mpe();
    send(&mut voices, &[on_at(2, 60, 1), on_at(3, 64, 2)]);
    send(&mut voices, &[bend_at(2, 0.5), bend_at(1, 1.0)]);
    assert_eq!(playing(&mut voices, 1).pitch, 60.0 + 24.0 + 2.0);
    assert_eq!(playing(&mut voices, 2).pitch, 64.0 + 2.0);
    send(
        &mut voices,
        &[control_at(1, number::SUSTAIN, 1.0), off(60, 1)],
    );
    // The note-off names the note, and the master's pedal holds it.
    let off_2 = {
        let mut off = NoteOn::new(Key::C4, 1.0).with_id(NoteId::own(1)).off(0.5);
        off.channel = Channel::number(2);
        Message::NoteOff(off)
    };
    send(&mut voices, &[off_2]);
    assert!(playing(&mut voices, 1).released.is_none());
    assert_eq!(playing(&mut voices, 1).damper, 0.0);
    send(&mut voices, &[control_at(1, number::SUSTAIN, 0.0)]);
    assert!(playing(&mut voices, 1).released.is_some());
}

#[test]
fn a_member_reads_a_controller_its_channel_has_not_set_from_its_master() {
    let mut voices = poly(2).with_mpe();
    send(
        &mut voices,
        &[on_at(2, 60, 1), control_at(1, number::VOLUME, 0.5)],
    );
    assert_eq!(playing(&mut voices, 1).volume, 0.5);
    send(&mut voices, &[control_at(2, number::VOLUME, 0.25)]);
    assert_eq!(playing(&mut voices, 1).volume, 0.25);
}

#[test]
fn the_master_s_all_notes_off_ends_the_zone_and_a_member_s_its_own_notes() {
    let mut voices = poly(4).with_mpe();
    send(
        &mut voices,
        &[on_at(2, 60, 1), on_at(3, 62, 2), on_at(4, 64, 3)],
    );
    send(&mut voices, &[control_at(3, number::ALL_NOTES_OFF, 0.0)]);
    assert!(playing(&mut voices, 1).released.is_none());
    assert!(playing(&mut voices, 2).released.is_some());
    send(&mut voices, &[control_at(1, number::ALL_SOUND_OFF, 0.0)]);
    assert!(voices.is_silent());
}

#[test]
fn a_configuration_message_moves_the_zones_and_resets_their_bend_ranges() {
    let mut voices = poly(4).with_mpe();
    let range = |channel, semitones| Message::BendRange {
        group: Group::FIRST,
        channel: Channel::number(channel),
        semitones,
    };
    send(&mut voices, &[range(2, 12.0), range(9, 12.0)]);
    // A lower zone of 7 puts channel 2 back at 48, and leaves channel 9 out
    // at MIDI 1.0's 2.
    send(&mut voices, &[configuration(1, 7)]);
    send(
        &mut voices,
        &[on_at(2, 60, 1), on_at(9, 60, 2), bend_at(1, 1.0)],
    );
    send(&mut voices, &[bend_at(2, 0.25), bend_at(9, 0.25)]);
    assert_eq!(playing(&mut voices, 1).pitch, 60.0 + 12.0 + 2.0);
    assert_eq!(playing(&mut voices, 2).pitch, 60.0 + 0.5);
    // An upper zone of 3 under channel 16 takes channels 13 to 15.
    send(
        &mut voices,
        &[configuration(16, 3), on_at(14, 60, 3), bend_at(16, 1.0)],
    );
    assert_eq!(playing(&mut voices, 3).pitch, 62.0);
}

/// MPE gives a member channel to the next note once a note's note-off has
/// come, even while a pedal still holds the note, so the note keeps the
/// channel's bend, pressure and timbre that it had then. Its master still
/// reaches it.
#[test]
fn an_mpe_note_keeps_its_channel_s_expression_from_its_note_off() {
    let mut voices = poly(4).with_mpe();
    send(
        &mut voices,
        &[
            control_at(1, number::SUSTAIN, 1.0),
            on_at(2, 60, 1),
            bend_at(2, 0.5),
            pressure_at(2, 0.5),
            control_at(2, number::BRIGHTNESS, 1.0),
            off_at(2, 60, 1),
        ],
    );
    // The controller sets the channel up for its next note.
    send(
        &mut voices,
        &[
            bend_at(2, 0.0),
            pressure_at(2, 0.0),
            control_at(2, number::BRIGHTNESS, 0.5),
            on_at(2, 64, 2),
            bend_at(1, 1.0),
        ],
    );
    let old = playing(&mut voices, 1);
    assert!(old.released.is_none(), "the master's pedal holds it");
    assert_eq!(
        (old.pitch, old.pressure, old.timbre),
        (60.0 + 24.0 + 2.0, 0.5, 1.0)
    );
    let new = playing(&mut voices, 2);
    assert_eq!(
        (new.pitch, new.pressure, new.timbre),
        (64.0 + 2.0, 0.0, 0.0)
    );
}

/// A note keeps its channel's bend in semitones from its note-off, so a bend
/// range sent while it rings doesn't move it.
#[test]
fn a_kept_bend_stays_where_it_was_when_the_zone_s_range_changes() {
    let mut voices = poly(4).with_mpe();
    send(
        &mut voices,
        &[
            control_at(1, number::SUSTAIN, 1.0),
            on_at(2, 60, 1),
            bend_at(2, 0.5),
            off_at(2, 60, 1),
        ],
    );
    assert_eq!(playing(&mut voices, 1).pitch, 60.0 + 24.0);
    // A range of 12 on another member sets the whole zone.
    send(
        &mut voices,
        &[Message::BendRange {
            group: Group::FIRST,
            channel: Channel::number(3),
            semitones: 12.0,
        }],
    );
    let note = playing(&mut voices, 1);
    assert!(note.released.is_none(), "the master's pedal holds it");
    assert_eq!(note.pitch, 60.0 + 24.0);
}

/// A configuration message that changes the zones leaves no note where its
/// old master's pedal can't reach it.
#[test]
fn a_zone_change_ends_the_notes_that_a_master_s_pedal_holds() {
    let mut voices = poly(4).with_mpe();
    send(
        &mut voices,
        &[
            on_at(5, 60, 1),
            control_at(1, number::SUSTAIN, 1.0),
            off_at(5, 60, 1),
        ],
    );
    assert!(playing(&mut voices, 1).released.is_none());
    send(&mut voices, &[configuration(1, 3)]);
    assert!(playing(&mut voices, 1).released.is_some());
}

#[test]
fn a_zone_change_ends_the_notes_that_a_master_s_sostenuto_holds() {
    let mut voices = poly(4).with_mpe();
    send(
        &mut voices,
        &[on_at(5, 60, 1), control_at(1, number::SOSTENUTO, 1.0)],
    );
    send(&mut voices, &[configuration(1, 3)]);
    assert!(playing(&mut voices, 1).released.is_some());
    // What would have freed it before the change can't release it twice.
    send(
        &mut voices,
        &[
            control_at(1, number::SOSTENUTO, 0.0),
            off_at(5, 60, 1),
            control_at(5, number::SUSTAIN, 1.0),
            control_at(5, number::SUSTAIN, 0.0),
        ],
    );
}

/// A zone change ends the notes on the channels of the zone that it changes,
/// as they were and as they become, and leaves the others.
#[test]
fn a_zone_change_ends_the_notes_on_the_zone_it_changes() {
    let mut voices = poly(4).with_mpe();
    // A lower zone of channels 1 to 8.
    send(&mut voices, &[configuration(1, 7)]);
    send(
        &mut voices,
        &[on_at(3, 60, 1), on_at(12, 62, 2), on_at(14, 64, 3)],
    );
    // An upper zone of channels 13 to 16 takes channel 14 in.
    send(&mut voices, &[configuration(16, 3)]);
    assert!(playing(&mut voices, 3).released.is_some());
    assert!(playing(&mut voices, 1).released.is_none());
    // The same zones again change nothing.
    send(&mut voices, &[configuration(16, 3), configuration(1, 7)]);
    assert!(playing(&mut voices, 1).released.is_none());
    send(&mut voices, &[configuration(1, 3)]);
    assert!(playing(&mut voices, 1).released.is_some());
    assert!(playing(&mut voices, 2).released.is_none(), "in no zone");
}

/// A note on a member channel that a zone change ends keeps its channel's
/// bend, pressure and timbre, as at a note-off, so the channel's next note
/// doesn't move its tail.
#[test]
fn a_note_that_a_zone_change_ends_keeps_its_channel_s_expression() {
    let mut voices = poly(4).with_mpe();
    send(
        &mut voices,
        &[
            on_at(3, 60, 1),
            bend_at(3, 0.5),
            pressure_at(3, 0.5),
            control_at(3, number::BRIGHTNESS, 1.0),
            // Channel 3 stays a member of the smaller zone.
            configuration(1, 3),
        ],
    );
    // The controller sets the channel up for its next note.
    send(
        &mut voices,
        &[
            bend_at(3, 0.0),
            pressure_at(3, 1.0),
            control_at(3, number::BRIGHTNESS, 0.5),
        ],
    );
    let old = playing(&mut voices, 1);
    assert!(old.released.is_some());
    assert_eq!(
        (old.pitch, old.pressure, old.timbre),
        (60.0 + 24.0, 0.5, 1.0)
    );
}

/// A configuration message resets its zone's bend ranges to 48. A note that
/// it ends keeps its bend at the range it sounded at.
#[test]
fn a_note_that_a_zone_change_ends_keeps_its_bend_at_the_range_it_had() {
    let mut voices = poly(4).with_mpe();
    send(
        &mut voices,
        &[
            Message::BendRange {
                group: Group::FIRST,
                channel: Channel::number(2),
                semitones: 12.0,
            },
            on_at(3, 60, 1),
            bend_at(3, 0.5),
        ],
    );
    assert_eq!(playing(&mut voices, 1).pitch, 60.0 + 6.0);
    // Channel 3 stays a member of the smaller zone.
    send(&mut voices, &[configuration(1, 3)]);
    let note = playing(&mut voices, 1);
    assert!(note.released.is_some());
    assert_eq!(note.pitch, 60.0 + 6.0);
}

/// A note on a channel that leaves its zone keeps the bend that the channel
/// had before the change returned it to rest, and a plain keyboard's bend on
/// the channel doesn't move it.
#[test]
fn a_note_on_a_channel_that_leaves_a_zone_keeps_its_bend() {
    let mut voices = poly(4).with_mpe();
    send(&mut voices, &[on_at(9, 60, 1), bend_at(9, 0.5)]);
    // A lower zone of 7 leaves channel 9 out.
    send(&mut voices, &[configuration(1, 7)]);
    let note = playing(&mut voices, 1);
    assert!(note.released.is_some());
    assert_eq!(note.pitch, 60.0 + 24.0);
    send(&mut voices, &[bend_at(9, 1.0)]);
    assert_eq!(playing(&mut voices, 1).pitch, 60.0 + 24.0);
}

/// A channel that leaves a zone returns its bend, pressure and pedals to rest,
/// at MIDI 1.0's bend range of 2, so a plain keyboard on it plays as one. A
/// channel that stays keeps its bend.
#[test]
fn a_channel_that_leaves_a_zone_returns_to_rest_with_a_range_of_2() {
    let mut voices = poly(4).with_mpe();
    send(
        &mut voices,
        &[
            bend_at(2, 0.25),
            bend_at(9, 0.5),
            pressure_at(9, 0.5),
            control_at(9, number::SUSTAIN, 1.0),
            // A lower zone of 7 leaves channel 9 out.
            configuration(1, 7),
            on_at(2, 60, 1),
            on_at(9, 60, 2),
        ],
    );
    assert_eq!(playing(&mut voices, 1).pitch, 60.0 + 12.0, "still a member");
    let left = playing(&mut voices, 2);
    assert_eq!((left.pitch, left.pressure), (60.0, 0.0));
    send(&mut voices, &[bend_at(9, 1.0), off_at(9, 60, 2)]);
    let left = playing(&mut voices, 2);
    assert_eq!(left.pitch, 62.0);
    assert!(left.released.is_some(), "no pedal holds it");
}

/// A configuration message of no members turns its zone off, so each of its
/// member channels returns to rest at a bend range of 2.
#[test]
fn mpe_turned_off_returns_each_member_channel_to_rest_with_a_range_of_2() {
    let mut voices = poly(4).with_mpe();
    send(
        &mut voices,
        &[bend_at(2, 0.5), configuration(1, 0), on_at(2, 60, 1)],
    );
    assert_eq!(playing(&mut voices, 1).pitch, 60.0);
    send(&mut voices, &[bend_at(2, 1.0)]);
    assert_eq!(playing(&mut voices, 1).pitch, 62.0);
}

/// MPE keeps one bend range for a zone's members, so a range sent on one of
/// them sets them all, and not the master's.
#[test]
fn a_bend_range_on_one_member_channel_sets_its_whole_zone() {
    let mut voices = poly(4).with_mpe();
    send(
        &mut voices,
        &[
            Message::BendRange {
                group: Group::FIRST,
                channel: Channel::number(2),
                semitones: 12.0,
            },
            on_at(2, 60, 1),
            on_at(3, 60, 2),
            bend_at(2, 1.0),
            bend_at(3, 1.0),
            bend_at(1, 1.0),
        ],
    );
    assert_eq!(playing(&mut voices, 1).pitch, 60.0 + 12.0 + 2.0);
    assert_eq!(playing(&mut voices, 2).pitch, 60.0 + 12.0 + 2.0);
}

/// A reset ends every note at once and lets go of what a performance leaves
/// down or bent, a key's per-note bend among it. It keeps what a sender sets
/// once and doesn't send again, a key's other per-note controllers among it,
/// and the modulation wheel and expression, which a player leaves where they
/// are.
#[test]
fn a_reset_ends_every_note_and_keeps_what_a_sender_sets_once() {
    let mut voices = poly(4).with_mpe();
    let (group, channel) = (Group::FIRST, Channel::FIRST);
    send(
        &mut voices,
        &[
            configuration(1, 7),
            Message::BendRange {
                group,
                channel,
                semitones: 12.0,
            },
            // Two semitones up.
            Message::Registered {
                group,
                channel,
                bank: 0,
                index: 2,
                value: 66.0 / 128.0,
            },
            control(number::VOLUME, 0.25),
            control(number::MOD_WHEEL, 0.5),
            control(number::EXPRESSION, 0.75),
            Message::Bend {
                group,
                channel,
                value: Centred::new(1.0),
            },
            pressure_at(1, 0.5),
            control(number::SUSTAIN, 1.0),
            // Key 60 tuned a quarter tone up and given a brightness, as a
            // sender sets them once, and bent by a performance.
            Message::NotePitch {
                note: key(60, None),
                pitch: Pitch::new(60.5),
            },
            brightness(key(60, None), 1.0),
            Message::NoteBend {
                note: key(60, None),
                value: Centred::new(0.25),
            },
            on(60, 1),
            on(62, 2),
            control(number::SOSTENUTO, 1.0),
        ],
    );
    voices.reset();
    assert!(voices.is_silent());
    assert!(
        voices.voices_mut().all(|voice| voice.released.is_none()),
        "freed with no release"
    );
    send(&mut voices, &[on(60, 3), off(60, 3)]);
    let voice = playing(&mut voices, 3);
    assert!(voice.released.is_some(), "no pedal holds it");
    assert_eq!(
        (voice.pitch, voice.pressure, voice.timbre),
        (60.5 + 2.0, 0.0, 1.0)
    );
    assert_eq!(
        (voice.volume, voice.wheel, voice.expression),
        (0.25, 0.5, 0.75)
    );
    // The bend range stays, and so does the lower zone of channels 1 to 8,
    // so the master's bend doesn't reach channel 9.
    send(
        &mut voices,
        &[
            Message::Bend {
                group,
                channel,
                value: Centred::new(0.5),
            },
            on_at(9, 60, 4),
        ],
    );
    assert_eq!(playing(&mut voices, 3).pitch, 60.5 + 6.0 + 2.0);
    assert_eq!(playing(&mut voices, 4).pitch, 60.0, "not a member");
}

#[test]
fn a_note_keeps_every_named_per_note_controller_but_the_pitch_and_the_positions() {
    let named: Vec<u8> = (0..=255)
        .filter(|&number| controller::per_note_name(number).is_some())
        .filter(|number| !matches!(number, 3 | 12..=15))
        .collect();
    assert_eq!(named, super::state::NOTE_CONTROLS);
}
