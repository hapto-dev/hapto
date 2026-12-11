//! MIDI learn as a plugin turns it on, played through the engine.

#![cfg(feature = "test-host")]

use hapto_host::layout::Bus;
use hapto_host::play::Play;
use hapto_host::{
    AuCodes, Block, Category, Event, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_learn::{Config, Control, Mapping, Source};
use hapto_params::{Declarer, Float, FloatDecl, Params};
use hapto_ump::ChannelMessage;

#[derive(Clone)]
struct Level(Float);

impl Params for Level {
    fn declare(p: &mut Declarer) -> Self {
        Level(p.add(FloatDecl::new("level", "Level", 0.0..=1.0, 0.5)))
    }
}

/// Plays its level, and sends on each message that it reads.
impl Processor for Level {
    type Layout = Bus<0, 1>;

    fn process(&mut self, mut block: Block<'_, Bus<0, 1>>) -> Status {
        for [sample] in block.audio.frames_mut() {
            *sample = self.0.get();
        }
        block.midi_out.thru(block.midi);
        Status::Continue
    }
}

/// A plugin that makes learn exclusive, with the expression pedal (11) taught
/// to its level.
struct Exclusive(Level);

impl Plugin for Exclusive {
    const INFO: PluginInfo = PluginInfo {
        name: "Exclusive",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.test.exclusive",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"excl",
            manufacturer: *b"Hapt",
        },
        category: Category::Instrument,
        features: &[],
        layouts: &[],
        midi_input: true,
        midi_output: true,
        midi_groups: 1,
        note_controllers: &[],
    };
    type Params = Level;
    type Processor = Level;

    fn new(level: Level, mut parts: Parts) -> Self {
        let mut config = Config::default();
        config.exclusive = true;
        parts.midi_learn(config);
        let pedal = Mapping::new(Source::any(Control::Cc(11)));
        parts.learn().map(&level.0, pedal).expect("legal");
        Exclusive(level)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Level {
        self.0.clone()
    }
}

#[test]
fn a_plugin_that_makes_learn_exclusive_never_reads_the_controller_it_learned() {
    let mut play = Play::<Exclusive>::new(48_000.0);
    // The expression pedal, then the mod wheel.
    play.midi1(0, &[0xB0, 11, 127, 1, 64]);
    let sound = play.render(64);
    assert_eq!(sound.channels()[0][0], 1.0, "the pedal moved the level");
    let read: Vec<_> = sound
        .sent()
        .iter()
        .filter_map(Event::channel_voice)
        .map(|voice| voice.message)
        .collect();
    assert!(
        matches!(
            read[..],
            [ChannelMessage::ControlChange { controller: 1, .. }]
        ),
        "{read:?}"
    );
}
