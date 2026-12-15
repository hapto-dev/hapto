//! `Play` reaching the plugin itself: a call on its main thread, and ticks
//! until its work is done.

#![cfg(feature = "test-host")]

use std::time::Duration;

use hapto_host::layout::Bus;
use hapto_host::midi::{Key, NoteOn};
use hapto_host::play::Play;
use hapto_host::{
    AuCodes, Block, Category, Event, MidiSender, Parts, Plugin, PluginInfo, ProcessSetup,
    Processor, Status,
};
use hapto_learn::{Config, Takes};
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

/// An instrument with learn on that keeps its parts, as a plugin whose page
/// has a keyboard and a Learn button does. `breaks` makes its ticks panic.
struct Taught {
    level: Level,
    parts: Parts,
    keys: MidiSender,
    breaks: bool,
    /// The ticks it has had.
    ticks: u32,
}

impl Taught {
    /// Plays `key`, as the page's keyboard command does.
    fn press(&self, key: Key) {
        self.keys.send(NoteOn::new(key, 1.0));
    }
}

impl Plugin for Taught {
    const INFO: PluginInfo = PluginInfo {
        name: "Taught",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.test.taught",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"tght",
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
        parts.midi_learn(Config::default());
        let keys = parts.midi_sender();
        Taught {
            level,
            parts,
            keys,
            breaks: false,
            ticks: 0,
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Level {
        self.level.clone()
    }

    fn idle(&mut self) {
        assert!(!self.breaks, "the plugin broke");
        self.ticks += 1;
    }
}

/// The channel voice messages that the plugin sent on, each with its frame.
fn sent(events: &[Event]) -> Vec<(u32, ChannelMessage)> {
    events
        .iter()
        .filter_map(|event| Some((event.offset, event.channel_voice()?.message)))
        .collect()
}

#[test]
fn a_note_that_the_plugin_sends_itself_plays_in_the_next_render() {
    let mut play = Play::<Taught>::new(48_000.0).with_blocks(&[64]);
    play.with_plugin(|taught| taught.press(Key::A4));
    let sound = play.render(128);
    let read = sent(sound.sent());
    assert!(
        matches!(read[..], [(0, ChannelMessage::NoteOn { note: 69, .. })]),
        "{read:?}"
    );
}

#[test]
fn learn_armed_on_the_plugin_takes_the_next_controller_and_keeps_it_at_a_tick() {
    let mut play = Play::<Taught>::new(48_000.0).with_blocks(&[64]);
    let armed =
        play.with_plugin(|taught| taught.parts.learn().arm(&taught.level.0, Takes::CONTROLLER));
    assert_eq!(armed, Ok(()));

    // Controller 20 moves in a block, and a tick keeps it as the mapping.
    play.midi1(0, &[0xB0, 20, 64]);
    play.render(64);
    play.tick_until("learn to keep the controller", |taught| {
        taught.parts.learn().mapping(&taught.level.0).is_some()
    });

    // From then on the controller drives the level in the block it arrives.
    play.midi1(64, &[0xB0, 20, 127]);
    let sound = play.render(64);
    assert_eq!(sound.channels()[0][63], 1.0, "fully up");
}

#[test]
fn tick_until_ticks_until_its_work_is_done() {
    let mut play = Play::<Taught>::new(48_000.0);
    let before = play.with_plugin(|taught| taught.ticks);
    play.tick_until("a third tick", |taught| taught.ticks == before + 3);
    assert_eq!(play.with_plugin(|taught| taught.ticks), before + 3);
}

#[test]
#[should_panic(expected = "still waiting for a mapping that nothing makes after 20ms")]
fn tick_until_names_what_it_waited_for_once_its_patience_runs_out() {
    let mut play = Play::<Taught>::new(48_000.0).with_patience(Duration::from_millis(20));
    play.tick_until("a mapping that nothing makes", |taught| {
        taught.parts.learn().mapping(&taught.level.0).is_some()
    });
}

#[test]
#[should_panic(expected = "Taught had a fault in a tick")]
fn tick_until_fails_a_test_whose_plugin_panics_in_a_tick() {
    let mut play = Play::<Taught>::new(48_000.0);
    play.with_plugin(|taught| taught.breaks = true);
    play.tick_until("a tick that panics", |_| false);
}

#[test]
fn a_packet_that_the_plugin_sends_is_at_its_frame_of_its_own_render() {
    let mut play = Play::<Taught>::new(48_000.0).with_blocks(&[64]);
    // Frame 150 of the play, which is frame 30 of the second render.
    play.midi1(150, &[0xB0, 21, 64]);
    let first = play.render(120);
    let second = play.render(80);
    assert!(first.sent().is_empty());
    let read = sent(second.sent());
    let [(30, ChannelMessage::ControlChange { controller: 21, .. })] = read[..] else {
        panic!("{read:?}");
    };
}
