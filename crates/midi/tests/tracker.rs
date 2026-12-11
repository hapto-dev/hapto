//! A note tracker on its own: what it reports of its notes, which of them are
//! held, what they play at, and the dampers of its keys. `Poly` follows its
//! notes with one, so its voices' tests cover a tracker's rules too.

use hapto_midi::controller::{self, number};
use hapto_midi::{
    Centred, Channel, Group, Key, Message, NoteEvent, NoteId, NoteKey, NoteOn, NoteTracker, Pitch,
    TrackedId, TrackedNote,
};
use proptest::prelude::*;

/// What a tracker reported of the note on a key, with a note-off's velocity.
#[derive(Debug, Clone, PartialEq)]
enum Told {
    Start(u8),
    KeyUp(u8, f32),
    Release(u8, f32),
    Cut(u8),
}

use Told::{Cut, KeyUp, Release, Start};

fn key_of(note: TrackedNote<'_>) -> u8 {
    note.on.key.wire()
}

/// Returns what `notes` reports of `messages`.
fn tell(notes: &mut NoteTracker, messages: &[Message<'_>]) -> Vec<Told> {
    let mut told = Vec::new();
    for message in messages {
        notes.handle(message, |event| {
            told.push(match event {
                NoteEvent::Start { note } => {
                    assert!(note.is_held() && note.is_key_down());
                    Start(key_of(note))
                }
                NoteEvent::KeyUp { note, off } => {
                    assert!(note.is_held() && !note.is_key_down());
                    assert_eq!((note.on.id, note.on.key), (off.id, off.key));
                    KeyUp(key_of(note), off.velocity)
                }
                NoteEvent::Release { note, off } => {
                    assert!(!note.is_held() && !note.is_key_down());
                    assert_eq!((note.on.id, note.on.key), (off.id, off.key));
                    Release(key_of(note), off.velocity)
                }
                NoteEvent::Cut { note } => Cut(key_of(note)),
            });
        });
    }
    told
}

/// Returns the keys of the notes held, oldest first.
fn held(notes: &NoteTracker) -> Vec<u8> {
    notes.held().map(key_of).collect()
}

/// Returns the note on `key`, of which there is one.
fn on_key(notes: &NoteTracker, key: u8) -> TrackedNote<'_> {
    let mut found = notes.notes().filter(|note| key_of(*note) == key);
    let note = found.next().expect("a note on the key");
    assert!(found.next().is_none(), "one note on the key");
    note
}

fn note(channel: u8, key: u8) -> NoteOn {
    let mut note = NoteOn::new(Key::from_wire(key), 1.0);
    note.channel = Channel::number(channel);
    note
}

fn on_at(channel: u8, key: u8) -> Message<'static> {
    Message::NoteOn(note(channel, key))
}

fn off_at(channel: u8, key: u8) -> Message<'static> {
    Message::NoteOff(note(channel, key).off(0.25))
}

fn on(key: u8) -> Message<'static> {
    on_at(1, key)
}

fn off(key: u8) -> Message<'static> {
    off_at(1, key)
}

/// Returns a note with an id of its own, for a key with two notes.
fn own(key: u8, id: u32) -> NoteOn {
    note(1, key).with_id(NoteId::own(id))
}

fn control_at(channel: u8, controller: u8, value: f32) -> Message<'static> {
    Message::Control {
        group: Group::FIRST,
        channel: Channel::number(channel),
        controller,
        value,
    }
}

fn sustain(value: f32) -> Message<'static> {
    control_at(1, number::SUSTAIN, value)
}

fn sostenuto(value: f32) -> Message<'static> {
    control_at(1, number::SOSTENUTO, value)
}

fn all_notes_off(channel: u8) -> Message<'static> {
    control_at(channel, number::ALL_NOTES_OFF, 0.0)
}

fn bend_at(channel: u8, value: f32) -> Message<'static> {
    Message::Bend {
        group: Group::FIRST,
        channel: Channel::number(channel),
        value: Centred::new(value),
    }
}

/// Returns an MPE Configuration Message for the lower zone of a group.
fn lower_zone(group: Group, members: u8) -> Message<'static> {
    Message::Registered {
        group,
        channel: Channel::FIRST,
        bank: 0,
        index: 6,
        value: f32::from(members) / 128.0,
    }
}

/// Returns the dampers of keys 60, 62 and 64.
fn dampers(notes: &NoteTracker) -> [f32; 3] {
    let dampers = notes.dampers();
    [60, 62, 64].map(|key: usize| dampers[key])
}

#[test]
fn a_note_starts_as_its_key_goes_down_and_is_released_as_it_comes_up() {
    let mut notes = NoteTracker::new(8);
    let told = tell(&mut notes, &[on(60), on(62), off(60), off(62)]);
    assert_eq!(
        told,
        [Start(60), Start(62), Release(60, 0.25), Release(62, 0.25)]
    );
}

#[test]
fn a_key_comes_up_under_a_pedal_and_its_note_is_released_when_the_pedal_does() {
    let mut notes = NoteTracker::new(8);
    let told = tell(&mut notes, &[sustain(1.0), on(60), off(60)]);
    assert_eq!(told, [Start(60), KeyUp(60, 0.25)]);
    assert_eq!(held(&notes), [60]);
    // The release carries the note-off that came under the pedal, and no
    // other note-off or All Notes Off brings the key up again.
    let again = Message::NoteOff(note(1, 60).off(0.75));
    assert_eq!(tell(&mut notes, &[again, all_notes_off(1)]), []);
    assert_eq!(tell(&mut notes, &[sustain(0.0)]), [Release(60, 0.25)]);
    assert_eq!(held(&notes), [] as [u8; 0]);
}

#[test]
fn all_notes_off_brings_each_key_up_and_releases_the_notes_that_no_pedal_holds() {
    let mut notes = NoteTracker::new(8);
    tell(&mut notes, &[on(60), sostenuto(1.0), on(62)]);
    let told = tell(&mut notes, &[all_notes_off(1)]);
    assert_eq!(told, [KeyUp(60, 0.5), Release(62, 0.5)]);
    // Local Control (122) ends nothing.
    let told = tell(&mut notes, &[on(64), control_at(1, 122, 0.0)]);
    assert_eq!(told, [Start(64)]);
}

#[test]
fn a_key_struck_again_under_the_pedal_is_released_before_it_starts() {
    let mut notes = NoteTracker::new(8);
    let told = tell(&mut notes, &[sustain(1.0), on(60), off(60), on(60)]);
    assert_eq!(
        told,
        [Start(60), KeyUp(60, 0.25), Release(60, 0.25), Start(60)]
    );
}

#[test]
fn a_full_tracker_cuts_a_released_note_then_a_pedal_held_one_then_the_oldest() {
    let mut notes = NoteTracker::new(3);
    tell(&mut notes, &[on(60), on(62), on(64), off(62)]);
    tell(&mut notes, &[sustain(1.0), off(64)]);
    for (new, old) in [(65, 62), (67, 64), (69, 60)] {
        let id = on_key(&notes, old).id;
        assert_eq!(tell(&mut notes, &[on(new)]), [Cut(old), Start(new)]);
        assert!(notes.get(id).is_none(), "{old} is dropped");
    }
    assert_eq!(held(&notes), [65, 67, 69]);
}

/// The new note takes the place of the one that its key releases.
#[test]
fn a_key_struck_again_in_a_full_tracker_cuts_the_note_that_it_releases() {
    let mut notes = NoteTracker::new(1);
    tell(&mut notes, &[sustain(1.0), on(60), off(60)]);
    let old = on_key(&notes, 60).id;
    let mut ids = Vec::new();
    notes.handle(&on(60), |event| {
        ids.push(match event {
            NoteEvent::Start { note } => ("start", note.id),
            NoteEvent::KeyUp { note, .. } => ("key up", note.id),
            NoteEvent::Release { note, .. } => ("release", note.id),
            NoteEvent::Cut { note } => ("cut", note.id),
        });
    });
    let new = on_key(&notes, 60).id;
    assert_ne!(new, old);
    assert_eq!(ids, [("release", old), ("cut", old), ("start", new)]);
}

#[test]
fn a_tracker_with_no_room_tracks_nothing() {
    let mut notes = NoteTracker::new(0);
    assert_eq!(tell(&mut notes, &[on(60), off(60)]), []);
    assert_eq!(held(&notes), [] as [u8; 0]);
}

#[test]
fn a_mono_synth_goes_back_to_the_newest_note_held_or_to_the_lowest() {
    let mut notes = NoteTracker::new(8);
    let messages = [on(64), on(67), on(60), off(60), off(64), off(67)];
    let plays = messages.map(|message| {
        notes.handle(&message, |_| {});
        let lowest = notes.held().min_by_key(|note| note.on.key);
        (notes.held().next_back().map(key_of), lowest.map(key_of))
    });
    let newest = [64, 67, 60, 67, 67].map(Some);
    assert_eq!(plays.map(|(newest, _)| newest)[..5], newest);
    let lowest = [64, 64, 60, 64, 67].map(Some);
    assert_eq!(plays.map(|(_, lowest)| lowest)[..5], lowest);
    assert_eq!(plays[5], (None, None));
}

/// A note held keeps its turn when the notes before it leave and a new one
/// takes their place.
#[test]
fn the_notes_held_come_oldest_first_and_newest_first_from_the_back() {
    let mut notes = NoteTracker::new(3);
    tell(&mut notes, &[on(60), on(62), on(64), off(60), on(59)]);
    assert_eq!(held(&notes), [62, 64, 59]);
    let newest: Vec<u8> = notes.held().rev().map(key_of).collect();
    assert_eq!(newest, [59, 64, 62]);
    // From both ends at once, each comes once.
    let mut both = notes.held();
    let ends = [both.next(), both.next_back(), both.next(), both.next()];
    assert_eq!(
        ends.map(|end| end.map(key_of)),
        [Some(62), Some(59), Some(64), None]
    );
    assert!(both.next_back().is_none());
}

/// A host may give a new note the id of one still in its release, and both
/// play one key, but each has an id and a place of its own.
#[test]
fn notes_that_a_host_names_the_same_have_ids_of_their_own() {
    let mut notes = NoteTracker::new(4);
    let named = NoteOn::new(Key::C4, 1.0).with_id(NoteId::hosts(7));
    let messages = [
        Message::NoteOn(named),
        Message::NoteOff(named.off(0.5)),
        Message::NoteOn(named),
    ];
    tell(&mut notes, &messages);
    let ids: Vec<TrackedId> = notes.notes().map(|note| note.id).collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    assert_ne!(ids[0].index(), ids[1].index());
    let are_held = ids.iter().map(|&id| notes.get(id).map(|n| n.is_held()));
    assert_eq!(are_held.collect::<Vec<_>>(), [Some(false), Some(true)]);
}

/// The place of a note dropped goes to the next, whose id the old one's isn't.
#[test]
fn an_id_never_finds_the_note_that_took_its_place() {
    let mut notes = NoteTracker::new(1);
    tell(&mut notes, &[on(60)]);
    let old = on_key(&notes, 60).id;
    notes.reset();
    tell(&mut notes, &[on(62)]);
    let new = on_key(&notes, 62).id;
    assert_eq!(old.index(), new.index());
    assert!(notes.get(old).is_none());
    assert_eq!(notes.get(new).map(key_of), Some(62));
}

#[test]
fn a_released_note_follows_its_controllers_until_the_plugin_drops_it() {
    let mut notes = NoteTracker::new(4);
    tell(&mut notes, &[on(60), on(64), off(60)]);
    let id = on_key(&notes, 60).id;
    let pitch = Message::NotePitch {
        note: NoteKey::new(Key::C4),
        pitch: Pitch::new(61.5),
    };
    tell(&mut notes, &[pitch, control_at(1, number::VOLUME, 0.25)]);
    let expression = notes.get(id).expect("still tracked").expression();
    assert_eq!(expression.pitch.semitones(), 61.5);
    assert_eq!(expression.damper, 1.0);
    assert_eq!(expression.get(controller::VOLUME), 0.25);

    notes.retain(|note| note.is_held());
    assert!(notes.get(id).is_none());
    assert_eq!(notes.notes().map(key_of).collect::<Vec<_>>(), [64]);
}

#[test]
fn all_sound_off_cuts_the_channel_s_notes_held_and_released() {
    let mut notes = NoteTracker::new(8);
    tell(&mut notes, &[on_at(2, 67), on(60), on(64), off(60)]);
    let told = tell(&mut notes, &[control_at(1, number::ALL_SOUND_OFF, 0.0)]);
    assert_eq!(told, [Cut(60), Cut(64)]);
    assert_eq!(notes.notes().map(key_of).collect::<Vec<_>>(), [67]);
}

#[test]
fn a_reset_drops_every_note_and_keeps_what_a_sender_sets_once() {
    let mut notes = NoteTracker::new(8);
    let volume = control_at(1, number::VOLUME, 0.25);
    tell(
        &mut notes,
        &[
            volume,
            bend_at(1, 1.0),
            sustain(1.0),
            on(60),
            on(62),
            off(62),
        ],
    );
    notes.reset();
    assert_eq!(notes.notes().count(), 0);
    assert_eq!(dampers(&notes), [1.0, 1.0, 1.0]);
    let told = tell(&mut notes, &[on(60), off(60)]);
    assert_eq!(told, [Start(60), Release(60, 0.25)]);
    let expression = on_key(&notes, 60).expression();
    assert_eq!(expression.pitch.semitones(), 60.0);
    assert_eq!(expression.get(controller::VOLUME), 0.25);
}

/// Returns the notes that `message` releases.
fn released(notes: &mut NoteTracker, message: &Message<'_>) -> Vec<NoteOn> {
    let mut released = Vec::new();
    notes.handle(message, |event| {
        if let NoteEvent::Release { note, .. } = event {
            released.push(*note.on);
        }
    });
    released
}

#[test]
fn a_message_reaches_only_the_notes_of_its_own_group_and_channel() {
    // One key on two channels, and on the first of them in another group.
    let mut places = [note(2, 60), note(3, 60), note(2, 60)];
    places[2].group = Group::number(2);
    let ons = places.map(Message::NoteOn);
    let offs = places.map(|note| Message::NoteOff(note.off(0.25)));
    let pedals = |value| {
        places.map(|note| Message::Control {
            group: note.group,
            channel: note.channel,
            controller: number::SUSTAIN,
            value,
        })
    };
    let under_pedals = [pedals(1.0), ons, offs].concat();
    for (before, message) in [
        (ons.to_vec(), offs[0]),
        (ons.to_vec(), all_notes_off(2)),
        (under_pedals.clone(), ons[0]),
        (under_pedals, pedals(0.0)[0]),
    ] {
        let mut notes = NoteTracker::new(8);
        tell(&mut notes, &before);
        assert_eq!(released(&mut notes, &message), places[..1], "{message}");
    }

    // The sostenuto pedal catches one of the three.
    let mut notes = NoteTracker::new(8);
    tell(&mut notes, &ons);
    tell(&mut notes, &[control_at(2, number::SOSTENUTO, 1.0)]);
    tell(&mut notes, &offs);
    let held: Vec<NoteOn> = notes.held().map(|note| *note.on).collect();
    assert_eq!(held, places[..1]);

    // Every group starts with a zone, and a message changes one of them.
    let mut notes = NoteTracker::new(8).with_mpe();
    tell(&mut notes, &ons);
    let zone = lower_zone(Group::FIRST, 1);
    assert_eq!(released(&mut notes, &zone), places[..2]);
}

#[test]
fn the_sostenuto_pedal_holds_only_the_keys_that_are_down_as_it_goes_down() {
    let mut notes = NoteTracker::new(8);
    // The sustain pedal alone holds 60 as the sostenuto goes down.
    tell(&mut notes, &[sustain(1.0), on(60), off(60), on(62)]);
    tell(&mut notes, &[sostenuto(1.0), on(64)]);
    // The pedal moves while it's down, which catches nothing more.
    tell(&mut notes, &[sostenuto(0.75)]);
    let told = tell(&mut notes, &[sustain(0.0), off(62), off(64)]);
    assert_eq!(
        told,
        [Release(60, 0.25), KeyUp(62, 0.25), Release(64, 0.25)]
    );
    let reset = control_at(1, number::RESET_ALL_CONTROLLERS, 0.0);
    assert_eq!(tell(&mut notes, &[reset]), [Release(62, 0.25)]);
}

/// A key struck again keeps the sostenuto pedal's hold, whichever of the
/// notes that it lets go had it.
#[test]
fn a_key_struck_again_keeps_the_sostenuto_pedal_s_hold_from_any_of_its_notes() {
    let mut notes = NoteTracker::new(8);
    let (first, second) = (own(60, 1), own(60, 2));
    tell(
        &mut notes,
        &[
            sustain(1.0),
            Message::NoteOn(first),
            sostenuto(1.0),
            Message::NoteOn(second),
            Message::NoteOff(first.off(0.25)),
            Message::NoteOff(second.off(0.25)),
        ],
    );
    let told = tell(&mut notes, &[on(60), sustain(0.0), off(60)]);
    assert_eq!(
        told,
        [
            Release(60, 0.25),
            Release(60, 0.25),
            Start(60),
            KeyUp(60, 0.25)
        ]
    );
    let told = tell(&mut notes, &[sostenuto(0.0)]);
    assert_eq!(told, [Release(60, 0.25)]);
}

/// A note-off ends every note held on its key that it names.
#[test]
fn a_note_off_releases_both_of_a_key_s_notes_with_its_id() {
    let mut notes = NoteTracker::new(8);
    let told = tell(&mut notes, &[on(60), on(60), off(60)]);
    assert_eq!(
        told,
        [Start(60), Start(60), Release(60, 0.25), Release(60, 0.25)]
    );
}

#[test]
fn a_note_that_its_host_names_starts_from_none_of_its_key_s_controllers() {
    let mut notes = NoteTracker::new(8);
    let pitch = Message::NotePitch {
        note: NoteKey::new(Key::C4),
        pitch: Pitch::new(61.5),
    };
    let named = NoteOn::new(Key::C4, 1.0).with_id(NoteId::hosts(7));
    tell(&mut notes, &[pitch, Message::NoteOn(named)]);
    let expression = on_key(&notes, 60).expression();
    assert_eq!(expression.pitch.semitones(), 60.0);
}

#[test]
fn a_member_s_note_follows_mpe_and_a_zone_change_releases_it() {
    let mut notes = NoteTracker::new(8).with_mpe();
    let messages = [on_at(2, 60), bend_at(2, 0.5), bend_at(1, 1.0)];
    tell(&mut notes, &messages);
    let pitch = |notes: &NoteTracker, key| on_key(notes, key).expression().pitch.semitones();
    assert_eq!(pitch(&notes, 60), 60.0 + 24.0 + 2.0);

    // Its master's pedal holds it, and its channel goes to another note.
    let told = tell(
        &mut notes,
        &[sustain(1.0), off_at(2, 60), bend_at(2, 0.0), on_at(2, 64)],
    );
    assert_eq!(told, [KeyUp(60, 0.25), Start(64)]);
    assert_eq!(pitch(&notes, 60), 60.0 + 24.0 + 2.0, "its bend stays");
    assert_eq!(pitch(&notes, 64), 64.0 + 2.0);

    let told = tell(&mut notes, &[lower_zone(Group::FIRST, 0)]);
    assert_eq!(told, [Release(60, 0.25), Release(64, 0.5)]);
}

#[test]
fn a_master_s_pedals_and_all_notes_off_reach_its_members_notes() {
    let mut notes = NoteTracker::new(8).with_mpe();
    let told = tell(
        &mut notes,
        &[
            on_at(2, 60),
            sostenuto(1.0),
            off_at(2, 60),
            sostenuto(0.0),
            on_at(2, 62),
            on_at(3, 64),
            all_notes_off(1),
        ],
    );
    assert_eq!(
        told,
        [
            Start(60),
            KeyUp(60, 0.25),
            Release(60, 0.25),
            Start(62),
            Start(64),
            Release(62, 0.5),
            Release(64, 0.5),
        ]
    );
}

#[test]
fn a_member_s_note_is_held_until_its_own_pedal_and_its_master_s_are_up() {
    let pedal = |channel, value| control_at(channel, number::SUSTAIN, value);
    for (first, last) in [(1, 2), (2, 1)] {
        let mut notes = NoteTracker::new(8).with_mpe();
        tell(&mut notes, &[pedal(1, 1.0), pedal(2, 1.0)]);
        let told = tell(
            &mut notes,
            &[on_at(2, 60), off_at(2, 60), pedal(first, 0.0)],
        );
        assert_eq!(told, [Start(60), KeyUp(60, 0.25)]);
        let told = tell(&mut notes, &[pedal(last, 0.0)]);
        assert_eq!(told, [Release(60, 0.25)]);
    }
}

#[test]
fn the_sustain_pedal_furthest_down_on_any_channel_lifts_every_key_s_damper() {
    let mut notes = NoteTracker::new(8);
    assert_eq!(notes.dampers(), [1.0; 128]);
    tell(&mut notes, &[sustain(0.25)]);
    assert_eq!(notes.dampers(), [0.75; 128], "half pedal");
    tell(&mut notes, &[control_at(16, number::SUSTAIN, 0.75)]);
    assert_eq!(notes.dampers(), [0.25; 128]);
    let full = Message::Control {
        group: Group::number(16),
        channel: Channel::number(2),
        controller: number::SUSTAIN,
        value: 1.0,
    };
    tell(&mut notes, &[full]);
    assert_eq!(notes.dampers(), [0.0; 128]);
}

#[test]
fn a_key_s_damper_is_off_its_string_while_the_key_is_down() {
    let mut notes = NoteTracker::new(8);
    tell(&mut notes, &[on(60), on_at(2, 64)]);
    assert_eq!(dampers(&notes), [0.0, 1.0, 0.0]);
    tell(&mut notes, &[off(60)]);
    assert_eq!(dampers(&notes), [1.0, 1.0, 0.0]);
    // A key that comes up under half pedal drops its damper half way.
    tell(&mut notes, &[sustain(0.5), off_at(2, 64)]);
    assert_eq!(dampers(&notes), [0.5, 0.5, 0.5]);
}

#[test]
fn a_key_with_two_notes_keeps_its_damper_off_until_both_keys_come_up() {
    let (first, second) = (own(60, 1), own(60, 2));
    for (one, other) in [(first, second), (second, first)] {
        let mut notes = NoteTracker::new(8);
        tell(&mut notes, &[first, second].map(Message::NoteOn));
        // Half pedal holds each note once its key comes up.
        tell(&mut notes, &[sustain(0.5), Message::NoteOff(one.off(0.5))]);
        assert_eq!(dampers(&notes), [0.0, 0.5, 0.5]);
        tell(&mut notes, &[Message::NoteOff(other.off(0.5))]);
        assert_eq!(dampers(&notes), [0.5, 0.5, 0.5]);
    }
}

#[test]
fn the_sostenuto_pedal_keeps_off_the_dampers_of_the_keys_that_it_holds() {
    let mut notes = NoteTracker::new(8);
    tell(&mut notes, &[on(60), sostenuto(1.0), on(62)]);
    tell(&mut notes, &[off(60), off(62)]);
    assert_eq!(dampers(&notes), [0.0, 1.0, 1.0]);
    // The key struck again keeps the pedal's hold.
    tell(&mut notes, &[on(60), off(60)]);
    assert_eq!(dampers(&notes), [0.0, 1.0, 1.0]);
    tell(&mut notes, &[sostenuto(0.0)]);
    assert_eq!(dampers(&notes), [1.0, 1.0, 1.0]);
}

/// A zone change lets go of the sostenuto pedal's hold on each note that it
/// releases, so that none keeps its key's damper off its string.
#[test]
fn a_zone_change_drops_the_dampers_that_a_master_s_sostenuto_pedal_held() {
    let mut notes = NoteTracker::new(8).with_mpe();
    tell(&mut notes, &[on_at(2, 60), on_at(2, 62), sostenuto(1.0)]);
    // 60 is struck again, which releases its first note.
    tell(&mut notes, &[off_at(2, 60), on_at(2, 60), off_at(2, 62)]);
    assert_eq!(dampers(&notes), [0.0, 0.0, 1.0]);
    tell(&mut notes, &[lower_zone(Group::FIRST, 0)]);
    assert_eq!(dampers(&notes), [1.0, 1.0, 1.0]);
    assert_eq!(on_key(&notes, 62).expression().damper, 1.0);
}

/// Returns any message that moves a note on a few keys and channels.
fn any_message() -> impl Strategy<Value = Message<'static>> {
    let notes = (1_u8..4, 60_u8..63, 0_u32..4, 0.0_f32..1.0);
    let note = notes.prop_map(|(channel, key, id, velocity)| {
        let id = match id {
            0 => NoteId::hosts(1),
            id => NoteId::own(id),
        };
        let mut note = note(channel, key).with_id(id);
        note.velocity = velocity;
        note
    });
    let controls = prop::sample::select(vec![
        number::SUSTAIN,
        number::SUSTAIN,
        number::SOSTENUTO,
        number::ALL_SOUND_OFF,
        number::RESET_ALL_CONTROLLERS,
        number::ALL_NOTES_OFF,
    ]);
    let members = 0_u8..3;
    prop_oneof![
        4 => note.clone().prop_map(Message::NoteOn),
        4 => note.prop_map(|note| Message::NoteOff(note.off(note.velocity))),
        3 => (1_u8..4, controls, 0.0_f32..1.0).prop_map(|(c, n, value)| control_at(c, n, value)),
        1 => members.prop_map(|members| lower_zone(Group::FIRST, members)),
    ]
}

proptest! {
    /// A plugin that keeps lists of its own from the events alone has the
    /// notes held and the keys down.
    #[test]
    fn the_events_alone_tell_which_notes_are_held(
        messages in prop::collection::vec(any_message(), 1..60),
        room in 1_usize..6,
    ) {
        let mut notes = NoteTracker::new(room).with_mpe();
        let (mut list, mut down) = (Vec::new(), Vec::new());
        for message in &messages {
            notes.handle(message, |event| match event {
                NoteEvent::Start { note } => {
                    list.push(note.id);
                    down.push(note.id);
                }
                NoteEvent::KeyUp { note, .. } => {
                    assert!(list.contains(&note.id), "its release comes later");
                    down.retain(|&id| id != note.id);
                }
                NoteEvent::Release { note, .. } => {
                    assert!(list.contains(&note.id), "released once");
                    list.retain(|&id| id != note.id);
                    down.retain(|&id| id != note.id);
                }
                NoteEvent::Cut { note } => {
                    list.retain(|&id| id != note.id);
                    down.retain(|&id| id != note.id);
                }
            });
            let held: Vec<TrackedId> = notes.held().map(|note| note.id).collect();
            prop_assert_eq!(&held, &list, "after {}", message);
            let keys = notes.held().filter(TrackedNote::is_key_down);
            let keys: Vec<TrackedId> = keys.map(|note| note.id).collect();
            prop_assert_eq!(&keys, &down, "after {}", message);
        }
    }
}
