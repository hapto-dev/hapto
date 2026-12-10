use std::sync::Arc;
use std::time::{Duration, Instant};

use hapto_host::Event;
use hapto_host::standalone::StandaloneBlock;
use hapto_midi_devices::{Device, Direction};
use hapto_ump::{ChannelMessage, ChannelVoice, Midi1Message, Midi1Voice, SysEx7, SysExForm};

use super::{DevMidi, MidiSettings, Picks, describe, note_name};
use crate::block::Render;
use crate::routing::Filters;

#[test]
fn the_settings_read_back_as_they_were_written_and_a_line_they_cant_read_is_passed_over() {
    let mut settings = MidiSettings {
        upgrade: true,
        ..MidiSettings::default()
    };
    settings
        .picks
        .insert((Direction::Input, "Keystation 49 MK3".to_owned()), false);
    settings
        .picks
        .insert((Direction::Output, "Synth".to_owned()), true);
    let text = settings.write();
    assert_eq!(
        text,
        "upgrade on\ninput off Keystation 49 MK3\noutput on Synth\n"
    );
    let noisy = format!("{text}input maybe Pad\nchannel on Pad\noutput on \n");
    assert_eq!(MidiSettings::read(&noisy), settings);
    assert_eq!(MidiSettings::read(""), MidiSettings::default());
}

#[test]
fn the_author_s_choice_of_a_device_wins_over_the_plugin_s_filter() {
    let plugin = Filters {
        inputs: Arc::new(|device: &Device| device.name() == "Keys"),
        outputs: Arc::new(|_| false),
    };
    let picks = Picks::default();
    let filters = picks.over(&plugin);
    let keys = Device::for_tests("Keys", Direction::Input);
    let pad = Device::for_tests("Pad", Direction::Input);
    let synth = Device::for_tests("Synth", Direction::Output);
    assert!(
        (filters.inputs)(&keys) && !(filters.inputs)(&pad),
        "the plugin's filter"
    );
    picks.set(Direction::Input, "Keys", false);
    picks.set(Direction::Input, "Pad", true);
    picks.set(Direction::Output, "Synth", true);
    assert!(!(filters.inputs)(&keys), "switched off");
    assert!((filters.inputs)(&pad), "switched on");
    assert!((filters.outputs)(&synth), "an output switched on");
    assert!(
        !(filters.outputs)(&Device::for_tests("Pad", Direction::Output)),
        "a choice names one direction"
    );
}

#[test]
fn a_plugin_s_kept_settings_come_back_with_its_midi() {
    let mut kept = MidiSettings {
        upgrade: true,
        ..MidiSettings::default()
    };
    kept.picks
        .insert((Direction::Input, "Pad".to_owned()), true);
    // A plugin that neither takes nor sends MIDI reads no list.
    let mut midi = DevMidi::new("Test", false, false, &Filters::default(), None, &kept)
        .expect("no devices to reach");
    assert_eq!(midi.settings(), kept);
    assert!(midi.play().upgrades());
    midi.set_upgrade(false);
    midi.pick(Direction::Output, "Synth", true);
    let settings = midi.settings();
    assert!(!settings.upgrade);
    assert_eq!(
        settings.picks.get(&(Direction::Output, "Synth".to_owned())),
        Some(&true)
    );
    assert!(
        midi.shown().is_empty(),
        "no devices for a plugin with no MIDI"
    );
}

/// A render that sends a controller back for each message it gets.
struct Echo;

impl Render for Echo {
    fn render(&mut self, block: StandaloneBlock<'_, '_>, sent: &mut dyn FnMut(&[Event])) {
        let message = Midi1Message::ControlChange {
            controller: 1,
            value: 2,
        };
        let back: Vec<Event> = block
            .midi
            .iter()
            .map(|event| {
                Midi1Voice {
                    group: 0,
                    channel: 0,
                    message,
                }
                .event(event.offset)
            })
            .collect();
        sent(&back);
    }
}

#[test]
fn each_message_in_and_out_reaches_the_log_at_its_frame_s_time() {
    let mut midi = DevMidi::none(Filters::default());
    let mut render = midi.logged(Box::new(Echo), 1000.0);
    let note = Midi1Voice {
        group: 0,
        channel: 0,
        message: Midi1Message::NoteOn {
            note: 60,
            velocity: 9,
        },
    }
    .event(10);
    let mut outputs: [&mut [f32]; 0] = [];
    let mut sent = Vec::new();
    let before = Instant::now();
    let packets = [note];
    render.render(
        StandaloneBlock::new(&[], &mut outputs).with_midi(16, &packets),
        &mut |events| sent.extend_from_slice(events),
    );
    assert_eq!(sent.len(), 1, "what the plugin sent goes on");
    let (seen, lines) = midi.take(100);
    assert!(lines.is_empty());
    let [into, out] = seen[..] else {
        panic!("one in and one out: {seen:?}");
    };
    assert!(into.incoming && !out.incoming);
    assert_eq!((into.frame, into.words), (10, note.words));
    let after = into.at.duration_since(before);
    assert!(
        after >= Duration::from_millis(10),
        "frame 10 at 1 kHz: {after:?}"
    );
    assert!(midi.take(100).0.is_empty(), "taken once");
}

#[test]
fn a_log_with_no_room_counts_what_it_missed_and_says_so_once() {
    let mut midi = DevMidi::none(Filters::default());
    let play = midi.play().clone();
    let event = Event::new(0, [0x2090_3C40, 0, 0, 0]);
    for _ in 0..super::LOG_ROOM + 5 {
        play.see(true, Instant::now(), 48_000.0, &event);
    }
    play.unpassed(2);
    let (seen, lines) = midi.take(usize::MAX);
    assert_eq!(seen.len(), super::LOG_ROOM);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("5 MIDI messages so far came faster"));
    assert!(lines[1].starts_with("2 MIDI messages so far had no form"));
    assert!(
        midi.take(usize::MAX).1.is_empty(),
        "each count is said once"
    );
}

#[test]
fn a_message_is_described_as_the_monitor_shows_it() {
    let on = describe(
        Midi1Voice {
            group: 2,
            channel: 9,
            message: Midi1Message::NoteOn {
                note: 60,
                velocity: 100,
            },
        }
        .words(),
    );
    assert_eq!(on.data, "22993C64");
    assert_eq!((on.group, on.channel), (Some(3), Some(10)));
    assert_eq!(on.kind, "MIDI 1.0 Note On");
    assert_eq!(
        on.fields,
        [
            ("Note".to_owned(), "60 (C4)".to_owned()),
            ("Velocity".to_owned(), "100".to_owned())
        ]
    );
    let bend = describe(
        ChannelVoice {
            group: 0,
            channel: 0,
            message: ChannelMessage::PitchBend { value: 7 },
        }
        .words(),
    );
    assert_eq!(
        bend.data, "40E00000 00000007",
        "a MIDI 2.0 message's two words"
    );
    assert_eq!(bend.kind, "MIDI 2.0 Pitch Bend");
    let sysex = describe(SysEx7::new(0, SysExForm::Complete, &[0x7E, 0x01]).words());
    assert_eq!(sysex.kind, "SysEx7 Complete");
    assert_eq!(sysex.channel, None);
    assert_eq!(sysex.fields, [("Bytes".to_owned(), "7E 01".to_owned())]);
    let clock = describe([0x10F8_0000, 0, 0, 0]);
    assert_eq!((clock.kind.as_str(), clock.group), ("System", Some(1)));
}

#[test]
fn a_note_is_named_with_middle_c_as_c4() {
    assert_eq!(note_name(60), "60 (C4)");
    assert_eq!(note_name(0), "0 (C-1)");
    assert_eq!(note_name(127), "127 (G9)");
    assert_eq!(note_name(61), "61 (C#4)");
}
