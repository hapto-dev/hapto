//! MIDI learn as a plugin turns it on, played through the engine.

#![cfg(feature = "test-host")]

use hapto_host::layout::Bus;
use hapto_host::play::Play;
use hapto_host::{
    AuCodes, Block, Category, Driver, Event, Parts, Plugin, PluginInfo, ProcessSetup, Processor,
    Status,
};
use hapto_learn::{Config, Control, LearnError, Mapping, Remap, Source, Takes};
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
        registered_controllers: &[],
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

const SUSTAIN: Remap = Remap::new("sustain", 64);
const SOFT: Remap = Remap::new("soft", 67);

/// An instrument whose pedals are remaps, with controller 4 taught to the
/// sustain pedal.
struct Pedals(Level);

impl Plugin for Pedals {
    const INFO: PluginInfo = Exclusive::INFO;
    const REMAPS: &'static [Remap] = &[SUSTAIN, SOFT];
    type Params = Level;
    type Processor = Level;

    fn new(level: Level, mut parts: Parts) -> Self {
        parts.midi_learn(Config::default());
        let pedal = Mapping::new(Source::any(Control::Cc(4)));
        parts.learn().map(SUSTAIN, pedal).expect("legal");
        Pedals(level)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Level {
        self.0.clone()
    }
}

#[test]
fn a_controller_taught_to_a_remap_reaches_the_processor_as_the_remap_s_own() {
    // Blocks of 64 frames, so the second message comes in a later one.
    let mut play = Play::<Pedals>::new(48_000.0).with_blocks(&[64]);
    play.midi1(10, &[0xB1, 4, 127]);
    // The sustain pedal's own controller plays nothing, and the soft pedal's
    // plays it.
    play.midi1(70, &[0xB1, 64, 127]);
    play.midi1(100, &[0xB1, 67, 30]);
    let sound = play.render(128);
    let read: Vec<_> = sound
        .sent()
        .iter()
        .map(|event| (event.offset, event.channel_voice()))
        .collect();
    let [(10, Some(sustain)), (100, Some(soft))] = read[..] else {
        panic!("{read:?}");
    };
    assert_eq!((sustain.channel, soft.channel), (1, 1));
    let full = ChannelMessage::ControlChange {
        controller: 64,
        value: u32::MAX,
    };
    assert_eq!(sustain.message, full);
    assert!(matches!(
        soft.message,
        ChannelMessage::ControlChange { controller: 67, .. }
    ));
}

#[test]
fn learn_takes_the_remaps_that_the_plugin_names_and_no_other() {
    let (level, parts) = Parts::for_plugin::<Pedals>().expect("valid declarations");
    let driver = Driver::of(&parts);
    let _plugin = Pedals::new(level, parts);
    let arm = |remap| driver.with_learn(|learn| learn.arm(remap, Takes::CONTROLLER));
    assert_eq!(arm(SOFT), Some(Ok(())));
    let other = Remap::new("sostenuto", 66);
    let unknown = LearnError::UnknownTarget(other.into());
    assert_eq!(arm(other), Some(Err(unknown)));
}

#[test]
#[should_panic(expected = "name them in Plugin::REMAPS")]
fn a_config_that_names_remaps_is_refused() {
    let (_, mut parts) = Parts::for_plugin::<Pedals>().expect("valid declarations");
    let mut config = Config::default();
    config.remaps = vec![SUSTAIN];
    parts.midi_learn(config);
}
