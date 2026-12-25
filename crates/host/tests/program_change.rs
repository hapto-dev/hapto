//! MIDI Program Change played through the engine: it loads the factory preset
//! of its program, with the bank that bank select chose, at the next tick,
//! for a plugin that turned Program Change on, and the processor still reads
//! it. It loads nothing for another plugin, or for a program that no preset
//! has. A Program Change without a bank stays in the bank that its channel
//! selected last. The load keeps a value that the plugin set since the last
//! tick. The program of the preset in effect loads nothing, and a project
//! that the host loads before the next tick replaces the Program Change.
//!
//! A registered controller that the plugin ties to a parameter, after a
//! Program Change in its block, keeps its value when the preset loads, and
//! one before the Program Change gives way to the preset.
//!
//! A plugin without MIDI-CI that lists programs of its own gets each
//! Program Change of a listed program at the next tick, by its place in the
//! list, the last of a block's winning, and the engine loads the factory
//! preset that the plugin returns. A program that it doesn't list selects
//! nothing.

#![cfg(feature = "test-host")]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use hapto_host::ci::{BankPc, Programs};
use hapto_host::layout::Bus;
use hapto_host::midi::{Message, Program};
use hapto_host::play::Play;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, Preset, PresetRef, Presets, ProcessSetup,
    Processor, RegisteredController, Status,
};
use hapto_params::{Declarer, Float, FloatDecl, Params, Value};
use hapto_ump::{Bank, ChannelMessage};

#[derive(Clone)]
struct Level(Float);

impl Params for Level {
    fn declare(p: &mut Declarer) -> Self {
        Level(p.add(FloatDecl::new("level", "Level", 0.0..=1.0, 0.5)))
    }
}

/// Counts the program changes that it reads.
struct Counting(Arc<AtomicU32>);

impl Processor for Counting {
    type Layout = Bus<0, 1>;

    fn process(&mut self, block: Block<'_, Bus<0, 1>>) -> Status {
        for (_, message) in block.midi {
            if matches!(message, Message::Program { .. }) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        Status::Continue
    }
}

const FACTORY: &[Preset] = &[
    Preset::new(
        "Low",
        r#"{"haptoStateVersion":1,"parameters":{"level":0.25}}"#,
    ),
    Preset::new(
        "High",
        r#"{"haptoStateVersion":1,"parameters":{"level":1.0}}"#,
    ),
    Preset::new(
        "Banked",
        r#"{"haptoStateVersion":1,"parameters":{"level":0.0}}"#,
    )
    .with_program(130, Program::number(1)),
];

/// Declares a plugin whose presets are `$presets`, with a window size saved
/// in the session, and that ties the registered controllers `$tied` to its
/// parameters.
macro_rules! instrument {
    ($name:ident, $presets:expr) => {
        instrument!($name, $presets, &[]);
    };
    ($name:ident, $presets:expr, $tied:expr) => {
        #[allow(dead_code, reason = "each test reads some of the fields")]
        struct $name {
            level: Level,
            window: Value<u32>,
            parts: Parts,
            heard: Arc<AtomicU32>,
        }

        impl Plugin for $name {
            const INFO: PluginInfo = PluginInfo {
                name: stringify!($name),
                vendor: "Hapto",
                url: "",
                email: "",
                description: "",
                version: "0.1.0",
                id: "dev.hapto.program-change",
                vst3_class_id: [0; 16],
                au_codes: AuCodes {
                    subtype: *b"pgch",
                    manufacturer: *b"Hapt",
                },
                category: Category::Instrument,
                features: &[],
                layouts: &[],
                midi_input: true,
                midi_output: false,
                midi_groups: 1,
                note_controllers: &[],
                registered_controllers: $tied,
            };
            const PRESETS: Presets = $presets;
            type Params = Level;
            type Processor = Counting;

            fn new(level: Level, mut parts: Parts) -> Self {
                let heard = Arc::default();
                let window = parts.saved_value("window", 1).expect("free");
                $name {
                    level,
                    window,
                    parts,
                    heard,
                }
            }

            fn activate(&mut self, _: &ProcessSetup) -> Counting {
                Counting(Arc::clone(&self.heard))
            }
        }
    };
}

instrument!(Switched, Presets::new(FACTORY).with_program_change());
instrument!(Unswitched, Presets::new(FACTORY));
instrument!(
    Keeping,
    Presets::new(FACTORY)
        .with_kept(&["window"])
        .with_program_change()
);
instrument!(
    Tying,
    Presets::new(FACTORY).with_program_change(),
    &[RegisteredController::new(0x3D, 0, "level")]
);

/// MIDI 1.0's RPN 0x3D/0 (the azimuth) on channel 1, at three quarters of its
/// 14 bits.
const RPN: [u8; 12] = [0xB0, 101, 0x3D, 0xB0, 100, 0, 0xB0, 6, 96, 0xB0, 38, 0];

#[test]
fn a_tied_controller_after_a_program_change_keeps_its_value_through_the_load() {
    let mut play = Play::<Tying>::new(48_000.0);
    // Program 2, which loads "High" at 1, then the level.
    play.midi1(0, &[0xC0, 1]);
    play.midi1(0, &RPN);
    play.render(64);
    assert_eq!(play.with_plugin(|plugin| plugin.level.0.get()), 0.75);
    play.tick_until("the preset's load", |plugin| {
        plugin
            .parts
            .presets()
            .current()
            .map(|current| current.preset)
            == Some(PresetRef::Factory("High".into()))
    });
    for _ in 0..4 {
        play.tick_until("a tick", |_| true);
    }
    assert_eq!(play.with_plugin(|plugin| plugin.level.0.get()), 0.75);
    // The level, then program 1, which loads "Low" at a quarter.
    play.midi1(64, &RPN);
    play.midi1(64, &[0xC0, 0]);
    play.render(64);
    play.tick_until("the preset's load", |plugin| plugin.level.0.get() == 0.25);
    for _ in 0..4 {
        play.tick_until("a tick", |_| true);
    }
    assert_eq!(play.with_plugin(|plugin| plugin.level.0.get()), 0.25);
}

#[test]
fn a_program_change_loads_the_factory_preset_of_its_program_at_the_next_tick() {
    let mut play = Play::<Switched>::new(48_000.0);
    // Program 2 on channel 3, with no bank selected: bank 0.
    play.midi1(0, &[0xC2, 1]);
    play.render(64);
    assert_eq!(
        play.with_plugin(|plugin| plugin.level.0.get()),
        0.5,
        "not yet"
    );
    play.tick_until("the preset's load", |plugin| plugin.level.0.get() == 1.0);
    let current = play.with_plugin(|plugin| plugin.parts.presets().current());
    assert_eq!(
        current.map(|current| current.preset),
        Some(PresetRef::Factory("High".into()))
    );
    assert_eq!(
        play.with_plugin(|plugin| plugin.heard.load(Ordering::Relaxed)),
        1
    );

    // Bank 130 is bank select's 1 and 2, before program 1.
    play.midi1(64, &[0xB0, 0, 1, 0xB0, 32, 2, 0xC0, 0]);
    play.render(64);
    play.tick_until("the banked preset's load", |plugin| {
        plugin.level.0.get() == 0.0
    });
}

#[test]
fn a_program_change_loads_nothing_for_a_plugin_that_did_not_turn_it_on_or_of_no_program() {
    let mut play = Play::<Unswitched>::new(48_000.0);
    play.midi1(0, &[0xC0, 1]);
    play.render(64);
    play.tick_until("the processor's read", |plugin| {
        plugin.heard.load(Ordering::Relaxed) == 1
    });
    assert_eq!(play.with_plugin(|plugin| plugin.level.0.get()), 0.5);
    let current = play.with_plugin(|plugin| plugin.parts.presets().current());
    assert_eq!(current, None);

    let mut play = Play::<Switched>::new(48_000.0);
    play.midi1(0, &[0xC0, 99]);
    play.render(64);
    play.tick_until("the processor's read", |plugin| {
        plugin.heard.load(Ordering::Relaxed) == 1
    });
    assert_eq!(play.with_plugin(|plugin| plugin.level.0.get()), 0.5);
    let current = play.with_plugin(|plugin| plugin.parts.presets().current());
    assert_eq!(current, None);
}

/// A DAW sends a track's Program Change again each time playback starts.
#[test]
fn a_program_change_of_the_preset_in_effect_keeps_what_the_player_changed() {
    let mut play = Play::<Switched>::new(48_000.0);
    play.midi1(0, &[0xC0, 1]);
    play.render(64);
    play.tick_until("the preset's load", |plugin| plugin.level.0.get() == 1.0);
    play.with_plugin(|plugin| plugin.parts.ui().write(&plugin.level.0, 0.75));
    play.midi1(64, &[0xC0, 1]);
    play.render(64);
    play.tick_until("the processor's read", |plugin| {
        plugin.heard.load(Ordering::Relaxed) == 2
    });
    play.tick_until("a tick", |_| true);
    assert_eq!(play.with_plugin(|plugin| plugin.level.0.get()), 0.75);
    // Another preset's program still loads it, and so does the first one's
    // after that.
    for (frame, program, level) in [(128, 0, 0.25), (192, 1, 1.0)] {
        play.midi1(frame, &[0xC0, program]);
        play.render(64);
        play.tick_until("the preset's load", |plugin| plugin.level.0.get() == level);
    }
}

/// A host may load a project between a block with a Program Change and the
/// next tick.
#[test]
fn a_load_after_a_program_change_keeps_the_loaded_state() {
    let mut play = Play::<Switched>::new(48_000.0);
    play.midi1(0, &[0xC0, 1]);
    play.render(64);
    play.app()
        .load(br#"{"haptoStateVersion":1,"parameters":{"level":0.75}}"#)
        .expect("the project loads");
    for _ in 0..2 {
        play.tick_until("a tick", |_| true);
    }
    assert_eq!(play.with_plugin(|plugin| plugin.level.0.get()), 0.75);
    assert_eq!(current(&mut play), None);
}

/// The window reaches the session at the tick, after the engine loads the
/// preset that Program Change asked for, so the load takes it first.
#[test]
fn a_program_change_keeps_a_value_that_the_plugin_set_since_the_last_tick() {
    let mut play = Play::<Keeping>::new(48_000.0);
    play.midi1(0, &[0xC0, 1]);
    play.render(64);
    play.with_plugin(|plugin| plugin.window.set(4));
    play.tick_until("the preset's load", |plugin| plugin.level.0.get() == 1.0);
    play.tick_until("the apply", |_| true);
    assert_eq!(play.with_plugin(|plugin| plugin.window.get()), 4);
}

fn current(play: &mut Play<Switched>) -> Option<PresetRef> {
    play.with_plugin(|plugin| plugin.parts.presets().current())
        .map(|current| current.preset)
}

#[test]
fn bank_select_in_one_block_holds_for_a_program_change_in_a_later_one() {
    let mut play = Play::<Switched>::new(48_000.0);
    play.midi1(0, &[0xB0, 0, 1, 0xB0, 32, 2]);
    play.render(64);
    play.tick_until("nothing", |_| true);
    play.midi1(64, &[0xC0, 0]);
    play.render(64);
    play.tick_until("the banked preset's load", |plugin| {
        plugin.level.0.get() == 0.0
    });
    assert_eq!(
        current(&mut play),
        Some(PresetRef::Factory("Banked".into()))
    );
}

#[test]
fn bank_select_on_one_channel_does_not_reach_another() {
    let mut play = Play::<Switched>::new(48_000.0);
    // Bank 130 on channel 1, then program 1 on channel 2: bank 0 there.
    play.midi1(0, &[0xB0, 0, 1, 0xB0, 32, 2, 0xC1, 0]);
    play.render(64);
    play.tick_until("the unbanked preset's load", |plugin| {
        plugin.level.0.get() == 0.25
    });
    assert_eq!(current(&mut play), Some(PresetRef::Factory("Low".into())));
}

/// MIDI 2.0's Program Change with the bank valid bit clear changes the
/// program within the current bank, as the UMP specification says.
#[test]
fn a_midi2_program_change_without_a_bank_stays_in_the_bank_selected_before() {
    let mut play = Play::<Switched>::new(48_000.0);
    play.midi2(
        0,
        ChannelMessage::ProgramChange {
            program: 1,
            bank: Some(Bank { msb: 1, lsb: 2 }),
        },
    );
    play.render(64);
    // Program 2 of bank 130 is no preset, so nothing loads.
    play.tick_until("nothing", |_| true);
    assert_eq!(current(&mut play), None);
    play.midi2(
        64,
        ChannelMessage::ProgramChange {
            program: 0,
            bank: None,
        },
    );
    play.render(64);
    play.tick_until("the banked preset's load", |plugin| {
        plugin.level.0.get() == 0.0
    });
    assert_eq!(
        current(&mut play),
        Some(PresetRef::Factory("Banked".into()))
    );
}

/// A piano without MIDI-CI that lists its two instrument packs as programs
/// 0 and 5 of bank 2, and records each that it selects. The second pack
/// asks the engine to load the factory preset "High" as well.
struct Packs {
    level: Level,
    selected: Vec<usize>,
    heard: Arc<AtomicU32>,
}

impl Plugin for Packs {
    const INFO: PluginInfo = PluginInfo {
        name: "Packs",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.program-change-packs",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"pgpk",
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
    const PRESETS: Presets = Presets::new(FACTORY);
    type Params = Level;
    type Processor = Counting;

    fn new(level: Level, _: Parts) -> Self {
        Packs {
            level,
            selected: Vec::new(),
            heard: Arc::default(),
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Counting {
        Counting(Arc::clone(&self.heard))
    }

    fn programs(&self, programs: &mut Programs, _factory: Option<usize>) {
        let slot = |program| BankPc::new(2, program).expect("7 bits");
        programs.push("Concert grand", slot(0)).category("Piano");
        programs.push("Upright", slot(5)).category("Piano");
        if let Some(&place) = self.selected.last() {
            programs.set_current(place);
        }
    }

    fn select_program(&mut self, place: usize) -> Option<usize> {
        self.selected.push(place);
        (place == 1).then_some(1)
    }
}

#[test]
fn a_program_change_selects_a_program_that_the_plugin_lists_itself() {
    let mut play = Play::<Packs>::new(48_000.0);
    // Bank 2 is bank select's 0 and 2, before program 6, 5 on the wire.
    play.midi1(0, &[0xB0, 0, 0, 0xB0, 32, 2, 0xC0, 5]);
    play.render(64);
    play.tick_until("the selection", |plugin| plugin.selected == [1]);
    play.tick_until("the factory preset's load", |plugin| {
        plugin.level.0.get() == 1.0
    });
    // A program that the plugin doesn't list selects nothing, and of two in
    // one block the last wins.
    play.midi1(64, &[0xC0, 3]);
    play.render(64);
    play.tick_until("the processor's read", |plugin| {
        plugin.heard.load(Ordering::Relaxed) == 2
    });
    play.midi1(128, &[0xC0, 5, 0xC0, 0]);
    play.render(64);
    play.tick_until("the selection", |plugin| plugin.selected == [1, 0]);
    play.tick_until("the processor's read", |plugin| {
        plugin.heard.load(Ordering::Relaxed) == 4
    });
    assert_eq!(play.with_plugin(|plugin| plugin.selected.clone()), [1, 0]);
}

/// An instrument with two programs of its own: a sine that it sets up
/// itself, at a level of 0.25, and a pad that is the factory preset "High".
struct Own {
    level: Level,
    parts: Parts,
    selected: Vec<usize>,
    heard: Arc<AtomicU32>,
}

impl Plugin for Own {
    const INFO: PluginInfo = PluginInfo {
        name: "Own",
        id: "dev.hapto.program-change-own",
        ..Packs::INFO
    };
    const PRESETS: Presets = Presets::new(FACTORY);
    type Params = Level;
    type Processor = Counting;

    fn new(level: Level, parts: Parts) -> Self {
        Own {
            level,
            parts,
            selected: Vec::new(),
            heard: Arc::default(),
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Counting {
        Counting(Arc::clone(&self.heard))
    }

    fn programs(&self, programs: &mut Programs, _factory: Option<usize>) {
        programs.push("Sine", BankPc::new(0, 0).expect("7 bits"));
        programs.push("Pad", BankPc::new(0, 1).expect("7 bits"));
        if let Some(&place) = self.selected.last() {
            programs.set_current(place);
        }
    }

    fn select_program(&mut self, place: usize) -> Option<usize> {
        self.selected.push(place);
        if place == 0 {
            self.parts.ui().write(&self.level.0, 0.25);
        }
        (place == 1).then_some(1)
    }
}

/// Goes from the pad to the sine and back. "High" is still the current
/// preset under the sine, though the pad isn't the current program.
#[test]
fn a_program_change_back_to_a_program_with_a_preset_loads_it() {
    let mut play = Play::<Own>::new(48_000.0);
    for (frame, program, level) in [(0, 1, 1.0), (64, 0, 0.25), (128, 1, 1.0)] {
        play.midi1(frame, &[0xC0, program]);
        play.render(64);
        play.tick_until("a tick", |_| true);
        assert_eq!(
            play.with_plugin(|own| own.level.0.get()),
            level,
            "at {frame}"
        );
    }
    assert_eq!(play.with_plugin(|own| own.selected.clone()), [1, 0, 1]);
}

/// A state that doesn't load is no newer state, so the Program Change stands.
#[test]
fn a_refused_load_leaves_the_program_change_waiting() {
    let mut play = Play::<Switched>::new(48_000.0);
    play.midi1(0, &[0xC0, 1]);
    play.render(64);
    play.app().load(b"no json").expect_err("refused");
    play.tick_until("a tick", |_| true);
    assert_eq!(play.with_plugin(|plugin| plugin.level.0.get()), 1.0);
}
