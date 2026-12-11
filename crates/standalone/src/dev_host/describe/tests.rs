use hapto_ump::{ChannelMessage, ChannelVoice, Midi1Message, Midi1Voice, SysEx7, SysExForm};

use super::describe;

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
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
    assert_eq!((on.group, on.channel), (some("3"), some("10")));
    assert_eq!(on.kind, "MIDI 1.0 Note On");
    assert_eq!(
        on.fields,
        [
            ("Note", "60 (C4)".to_owned()),
            ("Velocity", "100".to_owned())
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
    assert_eq!(sysex.fields, [("Bytes", "7E 01".to_owned())]);
    let clock = describe([0x10F8_0000, 0, 0, 0]);
    assert_eq!((clock.kind.as_str(), clock.group), ("System", some("1")));
}

#[test]
fn a_key_is_named_with_middle_c_in_octave_4() {
    let key = |note| {
        let message = Midi1Message::NoteOff { note, velocity: 0 };
        let words = Midi1Voice {
            group: 0,
            channel: 0,
            message,
        }
        .words();
        describe(words).fields[0].1.clone()
    };
    assert_eq!(key(60), "60 (C4)");
    assert_eq!(key(0), "0 (C-1)");
    assert_eq!(key(127), "127 (G9)");
    assert_eq!(key(61), "61 (C#4)");
}

#[test]
fn a_program_is_shown_from_1_in_either_protocol() {
    let midi_1 = Midi1Voice {
        group: 0,
        channel: 0,
        message: Midi1Message::ProgramChange { program: 0 },
    };
    let midi_2 = ChannelVoice {
        group: 0,
        channel: 0,
        message: ChannelMessage::ProgramChange {
            program: 127,
            bank: None,
        },
    };
    assert_eq!(
        describe(midi_1.words()).fields,
        [("Program", "1".to_owned())]
    );
    assert_eq!(
        describe(midi_2.words()).fields,
        [("Program", "128".to_owned())]
    );
}
