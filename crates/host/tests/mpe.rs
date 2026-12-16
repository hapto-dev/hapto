//! An instrument with MPE on, played as an MPE controller plays it: each note
//! on a member channel of its own, with its bend, pressure and timbre sent on
//! that channel.

#![cfg(feature = "test-host")]

use hapto_host::layout::Bus;
use hapto_host::midi::{Expression, NoteOff, NoteOn, Poly, Voice, VoiceAudio};
use hapto_host::play::Play;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};

/// Three channels out, one for each reading of what a note plays at: how far
/// its pitch is from its key, in semitones, its pressure and its timbre.
type Readings = Bus<0, 3>;

/// A voice that adds what its note plays at into the readings, for as long as
/// its key is held.
#[derive(Debug, Default)]
struct Reader {
    key: f32,
    held: bool,
}

impl Voice<Readings> for Reader {
    fn start(&mut self, note: &NoteOn) {
        (self.key, self.held) = (f32::from(note.key.wire()), true);
    }

    fn release(&mut self, _: &NoteOff) {
        self.held = false;
    }

    fn render(&mut self, expression: &Expression<'_>, out: &mut VoiceAudio<'_, Readings>) {
        let bend = expression.pitch.semitones() - self.key;
        for [pitch, pressure, timbre] in out.audio_mut().frames_mut() {
            *pitch += bend;
            *pressure += expression.pressure;
            *timbre += expression.timbre.get();
        }
    }

    fn is_done(&self) -> bool {
        !self.held
    }
}

struct Voices(Poly<Reader, Readings>);

impl Processor for Voices {
    type Layout = Readings;

    fn process(&mut self, block: Block<'_, Readings>) -> Status {
        self.0.play(block.audio, block.midi)
    }
}

/// An instrument with MPE on.
struct Mpe;

impl Plugin for Mpe {
    const INFO: PluginInfo = PluginInfo {
        name: "MPE",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.test.mpe",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"mpe ",
            manufacturer: *b"Hapt",
        },
        category: Category::Instrument,
        features: &[],
        layouts: &[],
        midi_input: true,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = ();
    type Processor = Voices;

    fn new(_: (), _: Parts) -> Self {
        Mpe
    }

    fn activate(&mut self, _: &ProcessSetup) -> Voices {
        Voices(Poly::new(4, Reader::default).with_mpe())
    }
}

#[test]
fn each_note_follows_the_member_channel_it_was_played_on() {
    let mut play = Play::<Mpe>::new(48_000.0);
    // An MPE Configuration Message on channel 1, registered parameter 6: a
    // lower zone of three member channels, 2 to 4.
    play.midi1(0, &[0xB0, 101, 0, 100, 6, 6, 3, 38, 0]);
    // A note on each of channels 2 and 3, and one on channel 5, which is in
    // no zone.
    play.midi1(10, &[0x91, 60, 100, 0x92, 64, 100, 0x94, 67, 100]);
    // Full pressure, a full bend up and full brightness on channel 2.
    play.midi1(20, &[0xD1, 127, 0xE1, 0x7F, 0x7F, 0xB1, 74, 127]);
    // A full bend up on channel 5.
    play.midi1(40, &[0xE4, 0x7F, 0x7F]);
    let sound = play.render(50);
    let at = |frame: usize| -> Vec<f32> {
        let readings = sound.channels().iter();
        readings.map(|reading| reading[frame]).collect()
    };
    assert_eq!(at(15), [0.0, 0.0, 0.0]);
    // Channel 2's note bends by a member channel's 48 semitones, and channel
    // 3's stays where it was.
    assert_eq!(at(30), [48.0, 1.0, 1.0]);
    // Channel 5's note adds MIDI 1.0's 2 semitones, not a member's 48.
    assert_eq!(at(45), [48.0 + 2.0, 1.0, 1.0]);
}
