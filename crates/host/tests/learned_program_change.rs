//! A learned controller after a MIDI Program Change, played through the
//! engine. It keeps the value that it gave its target when the preset loads
//! at the next tick, whether the target is a parameter, one that the host
//! hears learn move, one made at run time, or a target that learn writes on
//! the main thread. The controller may come in the same block or a later one.
//!
//! A controller before the Program Change gives way to the preset. So does one
//! before a Program Change that the plugin sends to itself, however long
//! before. A Program Change that loads nothing leaves every value alone. A
//! learned controller and a registered one that the plugin ties to the same
//! parameter leave it at the value of the later one.
//!
//! A write that is newer than the controller stands. The user or the host may
//! make it before the tick, and the page's command, a handle's closure or the
//! plugin's idle in the tick itself.

#![cfg(feature = "test-host")]

use hapto_host::layout::Bus;
use hapto_host::midi::{Channel, Group, Message, Program};
use hapto_host::play::Play;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginHandle, PluginInfo, Preset, PresetRef, Presets,
    ProcessSetup, Processor, RegisteredController, Status,
};
use hapto_learn::{Config, Control, Mapping, Source, Target};
use hapto_params::{Declarer, Float, FloatDecl, Origin, Params, Value};

#[derive(Clone)]
struct Knobs {
    level: Float,
    output: Float,
}

impl Params for Knobs {
    fn declare(p: &mut Declarer) -> Self {
        Knobs {
            level: p.add(FloatDecl::new("level", "Level", 0.0..=1.0, 0.5)),
            output: p.add(FloatDecl::new("output", "Output", 0.0..=1.0, 0.5)),
        }
    }
}

struct Silent;

impl Processor for Silent {
    type Layout = Bus<0, 1>;

    fn process(&mut self, _: Block<'_, Bus<0, 1>>) -> Status {
        Status::Continue
    }
}

/// The zoom of the plugin's page, a plain value that learn writes on the main
/// thread.
struct Zoom(Value<f64>);

impl Target for Zoom {
    fn begin(&mut self) {}

    fn apply(&mut self, normalized: f64) {
        self.0.set_from(normalized, Origin::Learn);
    }

    fn end(&mut self) {}
}

const FACTORY: &[Preset] = &[
    Preset::new(
        "Low",
        r#"{"haptoStateVersion":1,"parameters":{"level":0.25,"output":0.25},"runTime":{"drive":{"value":0.25}},"extra":{"zoom":0.25}}"#,
    ),
    Preset::new(
        "High",
        r#"{"haptoStateVersion":1,"parameters":{"level":0.75,"output":0.75},"runTime":{"drive":{"value":0.75}},"extra":{"zoom":0.75}}"#,
    ),
];

/// An instrument that learns, with controller 20 taught to its level,
/// controller 21 to its drive, which it makes at run time, controller 22 to
/// its zoom, and controller 23 to its output level, which its presets leave
/// alone. It ties the registered controller 0x3D 0x00 to its level. `TOLD` is
/// learn's `Config::tell_host`.
struct Learning<const TOLD: bool> {
    level: Float,
    output: Float,
    /// What the next idle sets the level to.
    at_idle: Option<f32>,
    drive: Float,
    zoom: Value<f64>,
    parts: Parts,
}

impl<const TOLD: bool> Plugin for Learning<TOLD> {
    const INFO: PluginInfo = PluginInfo {
        name: "Learning",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.learned-program-change",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"lpch",
            manufacturer: *b"Hapt",
        },
        category: Category::Instrument,
        features: &[],
        layouts: &[],
        midi_input: true,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[RegisteredController::new(0x3D, 0, "level")],
    };
    const PRESETS: Presets = Presets::new(FACTORY)
        .with_kept(&["output"])
        .with_program_change();
    type Params = Knobs;
    type Processor = Silent;

    fn new(knobs: Knobs, mut parts: Parts) -> Self {
        let zoom = parts.saved_value("zoom", 0.5).expect("free");
        let drive = parts.add("", FloatDecl::new("drive", "Drive", 0.0..=1.0, 0.5));
        let mut config = Config::default();
        config.tell_host = TOLD;
        parts.midi_learn(config);
        {
            let mut learn = parts.learn();
            let any = |number| Mapping::new(Source::any(Control::Cc(number)));
            let custom = learn
                .register("zoom", Box::new(Zoom(zoom.clone())))
                .expect("free");
            learn.map(&knobs.level, any(20)).expect("legal");
            learn.map(&drive, any(21)).expect("legal");
            learn.map(custom, any(22)).expect("legal");
            learn.map(&knobs.output, any(23)).expect("legal");
        }
        Learning {
            level: knobs.level,
            output: knobs.output,
            at_idle: None,
            drive,
            zoom,
            parts,
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn idle(&mut self) {
        if let Some(level) = self.at_idle.take() {
            let ui = self.parts.ui().clone();
            ui.write(&self.level, level);
        }
    }
}

/// MIDI 1.0's Program Change on channel 1 to "Low" and to "High", and to a
/// program that no preset has.
const LOW: [u8; 2] = [0xC0, 0];
const HIGH: [u8; 2] = [0xC0, 1];
const UNLISTED: [u8; 2] = [0xC0, 99];

/// MIDI 1.0's RPN 0x3D/0 on channel 1, at the bottom of its 14 bits.
const TIED_BOTTOM: [u8; 12] = [0xB0, 101, 0x3D, 0xB0, 100, 0, 0xB0, 6, 0, 0xB0, 38, 0];

/// MIDI 1.0's bank select of bank 0 and Program Change on channel 1 to "Low",
/// which one MIDI 2.0 message carries.
const LOW_IN_BANK_0: [u8; 8] = [0xB0, 0, 0, 0xB0, 32, 0, 0xC0, 0];

/// Moves the learned controllers to their tops, or those that the presets
/// change to their bottoms.
const TOP: [u8; 12] = [0xB0, 20, 127, 0xB0, 21, 127, 0xB0, 22, 127, 0xB0, 23, 127];
const BOTTOM: [u8; 9] = [0xB0, 20, 0, 0xB0, 21, 0, 0xB0, 22, 0];

/// An instance of [`Learning`], and how many frames it has played.
struct Rig<const TOLD: bool> {
    play: Play<Learning<TOLD>>,
    frames: usize,
}

impl<const TOLD: bool> Rig<TOLD> {
    fn new() -> Self {
        Rig {
            play: Play::new(48_000.0),
            frames: 0,
        }
    }

    /// Plays `sent` in one block, each message in turn at its start.
    fn block(&mut self, sent: &[&[u8]]) {
        for bytes in sent {
            self.play.midi1(self.frames, bytes);
        }
        self.play.render(64);
        self.frames += 64;
    }

    /// Has the plugin send itself a Program Change of program `number`, which
    /// the next block plays first.
    fn send_program(&mut self, number: u8) {
        self.play.with_plugin(|plugin| {
            plugin.parts.midi_sender().send(Message::Program {
                group: Group::FIRST,
                channel: Channel::FIRST,
                program: Program::number(number),
                bank: None,
            });
        });
    }

    /// Ticks until the factory preset `name` is the current one, and then a
    /// few more times.
    fn loaded(&mut self, name: &str) {
        self.play.tick_until("the preset's load", |plugin| {
            let current = plugin.parts.presets().current();
            current.map(|current| current.preset) == Some(PresetRef::Factory(name.into()))
        });
        self.settle();
    }

    /// Ticks a few times.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.play.tick_until("a tick", |_| true);
        }
    }

    /// Returns the level, the drive and the zoom.
    fn values(&mut self) -> (f32, f32, f64) {
        self.play
            .with_plugin(|plugin| (plugin.level.get(), plugin.drive.get(), plugin.zoom.get()))
    }

    /// Returns the output level, which the presets leave alone.
    fn output(&mut self) -> f32 {
        self.play.with_plugin(|plugin| plugin.output.get())
    }

    /// Sets the listed parameters as the user does.
    fn edit(&mut self, value: f32) {
        self.play.with_plugin(|plugin| {
            let ui = plugin.parts.ui().clone();
            ui.write(&plugin.level, value);
            ui.write(&plugin.output, value);
        });
    }

    /// Writes the listed parameters as the host's automation does.
    fn automate(&mut self, value: f64) {
        let set = self.play.app().params().clone();
        for id in set.ids() {
            set.audio().host_write(id, value);
        }
    }

    /// Has `closure` run in the next tick, as a page's command does.
    fn post(&mut self, closure: impl FnOnce(&mut Learning<TOLD>) + Send + 'static) {
        let handle = self
            .play
            .with_plugin(|plugin| PluginHandle::<Learning<TOLD>>::of(&plugin.parts));
        handle.post(closure).expect("the plugin is alive");
    }
}

/// Plays a Program Change and then the learned controllers in one block, and
/// then the other way round.
fn the_later_message_wins<const TOLD: bool>() {
    let mut rig = Rig::<TOLD>::new();
    rig.block(&[&LOW, &TOP]);
    rig.loaded("Low");
    assert_eq!(rig.values(), (1.0, 1.0, 1.0), "each controller's");

    rig.block(&[&BOTTOM, &HIGH]);
    rig.loaded("High");
    assert_eq!(rig.values(), (0.75, 0.75, 0.75), "the preset's");
}

#[test]
fn a_learned_controller_after_a_program_change_keeps_its_value_through_the_load() {
    the_later_message_wins::<false>();
}

#[test]
fn a_learned_controller_that_the_host_hears_keeps_its_value_through_the_load() {
    the_later_message_wins::<true>();
}

#[test]
fn a_learned_controller_in_a_later_block_keeps_its_value_through_the_load() {
    let mut rig = Rig::<false>::new();
    // No tick runs between the blocks.
    rig.block(&[&LOW]);
    rig.block(&[&TOP]);
    rig.loaded("Low");
    assert_eq!(rig.values(), (1.0, 1.0, 1.0), "each controller's");
}

/// Of two Program Changes before one tick, the last one's preset loads, and
/// only what follows it keeps its value.
#[test]
fn a_learned_controller_between_two_program_changes_gives_way_to_the_second() {
    let mut rig = Rig::<false>::new();
    rig.block(&[&LOW, &TOP, &HIGH, &[0xB0, 20, 0]]);
    rig.loaded("High");
    assert_eq!(rig.values(), (0.0, 0.75, 0.75), "the level's alone");
}

#[test]
fn a_program_change_that_loads_nothing_leaves_the_learned_values_alone() {
    let mut rig = Rig::<false>::new();
    rig.block(&[&UNLISTED, &TOP]);
    rig.play.with_plugin(|plugin| {
        let ui = plugin.parts.ui().clone();
        ui.write(&plugin.level, 0.5);
    });
    rig.settle();
    assert_eq!(rig.values(), (0.5, 1.0, 1.0), "the user's edit stays too");
    // A later load doesn't bring back what followed it.
    rig.block(&[&LOW]);
    rig.loaded("Low");
    assert_eq!(rig.values(), (0.25, 0.25, 0.25), "the preset's");
}

/// In one block a tied controller writes first, whatever the order of the
/// messages, and in two blocks the later one writes last. The load changes
/// neither.
#[test]
fn a_learned_and_a_tied_controller_end_after_the_load_as_they_did_before_it() {
    let orders: [&[&[&[u8]]]; 3] = [
        &[&[&LOW, &TOP, &TIED_BOTTOM]],
        &[&[&LOW, &TIED_BOTTOM], &[&TOP]],
        &[&[&LOW, &TOP], &[&TIED_BOTTOM]],
    ];
    for (blocks, level) in orders.into_iter().zip([1.0, 1.0, 0.0]) {
        let mut rig = Rig::<false>::new();
        for block in blocks {
            rig.block(block);
        }
        assert_eq!(rig.values().0, level, "before the load");
        rig.loaded("Low");
        assert_eq!(rig.values().0, level, "after the load");
    }
}

#[test]
fn a_controller_after_a_program_change_with_its_bank_keeps_its_value() {
    let mut rig = Rig::<false>::new();
    rig.block(&[&BOTTOM, &LOW_IN_BANK_0, &[0xB0, 20, 127]]);
    rig.loaded("Low");
    assert_eq!(rig.values(), (1.0, 0.25, 0.25), "the level's alone");
}

/// The request to the tick carries the whole count.
#[test]
fn only_the_last_of_many_program_changes_counts() {
    let mut rig = Rig::<false>::new();
    for _ in 0..300 {
        rig.block(&[&HIGH]);
    }
    rig.loaded("High");
    rig.block(&[&BOTTOM, &LOW, &[0xB0, 20, 127]]);
    rig.loaded("Low");
    assert_eq!(rig.values(), (1.0, 0.25, 0.25), "the level's alone");
}

/// What the user or the host wrote after the controller stays where the
/// preset leaves the parameter alone. Elsewhere the preset replaces it, and
/// the controller's older value doesn't come back.
fn a_newer_write_stands<const TOLD: bool>() {
    let writes: [fn(&mut Rig<TOLD>); 2] = [|rig| rig.edit(0.5), |rig| rig.automate(0.5)];
    for controller in [&TOP[..], &TIED_BOTTOM[..]] {
        for write in writes {
            let mut rig = Rig::<TOLD>::new();
            rig.block(&[&LOW, controller]);
            write(&mut rig);
            rig.loaded("Low");
            assert_eq!((rig.values().0, rig.output()), (0.25, 0.5));
        }
    }
}

#[test]
fn a_write_after_the_controller_isn_t_replaced_by_the_older_controller() {
    a_newer_write_stands::<false>();
    a_newer_write_stands::<true>();
}

#[test]
fn a_kept_parameter_that_the_user_holds_stays_where_they_moved_it() {
    let mut rig = Rig::<false>::new();
    rig.block(&[&LOW, &TOP]);
    let (ui, output) = rig
        .play
        .with_plugin(|plugin| (plugin.parts.ui().clone(), plugin.output.clone()));
    let drag = ui.begin(&output);
    drag.write(0.5);
    rig.loaded("Low");
    assert_eq!(rig.output(), 0.5);
    drop(drag);
}

/// They run after the preset has loaded, so they're newer than the
/// controller.
#[test]
fn what_the_plugin_writes_in_the_tick_of_the_load_stays() {
    for controller in [&TOP[..], &TIED_BOTTOM[..]] {
        let mut rig = Rig::<false>::new();
        rig.block(&[&LOW, controller]);
        rig.post(|plugin| {
            let ui = plugin.parts.ui().clone();
            ui.write(&plugin.level, 0.5);
            ui.write(&plugin.drive, 0.5);
            plugin.zoom.set(0.5);
        });
        rig.loaded("Low");
        assert_eq!(rig.values(), (0.5, 0.5, 0.5), "the closure's");

        let mut rig = Rig::<false>::new();
        rig.block(&[&LOW, controller]);
        rig.play.with_plugin(|plugin| plugin.at_idle = Some(0.5));
        rig.loaded("Low");
        assert_eq!(rig.values().0, 0.5, "the idle's");
    }
}

#[test]
fn a_preset_that_the_plugin_loads_in_the_tick_of_the_load_is_whole() {
    let mut rig = Rig::<false>::new();
    rig.block(&[&LOW, &TOP]);
    rig.post(|plugin| {
        let high = PresetRef::Factory("High".into());
        plugin.parts.presets().load(&high).expect("it loads");
    });
    rig.loaded("High");
    assert_eq!(rig.values(), (0.75, 0.75, 0.75), "the preset's");
}

/// Neither learn nor the route of tied controllers reads what the plugin sends
/// to itself, so they can't tell which controllers follow such a Program
/// Change.
#[test]
fn a_program_change_from_the_plugin_itself_never_brings_back_an_older_controller() {
    let mut rig = Rig::<false>::new();
    rig.block(&[&LOW, &TOP]);
    rig.loaded("Low");
    assert_eq!(rig.values(), (1.0, 1.0, 1.0));

    rig.send_program(2);
    rig.block(&[]);
    rig.loaded("High");
    assert_eq!(rig.values(), (0.75, 0.75, 0.75), "the preset's");

    // One tick takes the host's Program Change, and the plugin's after it.
    rig.block(&[&HIGH, &TOP]);
    rig.send_program(1);
    rig.block(&[]);
    rig.loaded("Low");
    assert_eq!(rig.values(), (0.25, 0.25, 0.25), "the preset's");

    // What the plugin sent plays first in its block, so the host's Program
    // Change is the last one.
    rig.send_program(1);
    rig.block(&[&HIGH, &TOP]);
    rig.loaded("High");
    assert_eq!(rig.values(), (1.0, 1.0, 1.0), "each controller's");

    let mut rig = Rig::<false>::new();
    rig.block(&[&LOW, &TIED_BOTTOM]);
    rig.loaded("Low");
    assert_eq!(rig.values().0, 0.0, "the tied controller's");
    rig.send_program(2);
    rig.block(&[]);
    rig.loaded("High");
    assert_eq!(rig.values().0, 0.75, "the preset's");
}
