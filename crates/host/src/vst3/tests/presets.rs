//! The factory presets as a VST3 host sees them: a program list on the root
//! unit and a program parameter that the host can't automate, a host's choice
//! that loads a preset and asks the host to read the values again, a block's
//! program change that loads nothing, a host's load that restores the program
//! that it names, a preset that the page loads moving the program, and Program
//! Change routed to the list only for a plugin that turned it on.

use std::cell::RefCell;

use super::super::{HostCall, RESTART_VALUES, TestHost};
use super::{Probe, ShapedProcessor, Table};
use crate::{Parts, Plugin, PluginInfo, Preset, PresetLibrary, PresetRef, Presets, ProcessSetup};

/// A block of the test plugins' state, with `gain` in dB.
macro_rules! gain {
    ($gain:literal) => {
        concat!(
            r#"{"haptoStateVersion":1,"parameters":{"gain":"#,
            $gain,
            "}}"
        )
    };
}

const FACTORY: &[Preset] = &[
    Preset::new("Init", gain!("0.0")),
    Preset::new("Loud", gain!("12.0")),
    Preset::new("Quiet", gain!("-12.0")),
];

thread_local! {
    /// The library of the plugin that the test made last.
    static LIBRARY: RefCell<Option<PresetLibrary>> = const { RefCell::new(None) };
}

/// Returns the library of the plugin that the test made last.
fn library() -> PresetLibrary {
    LIBRARY.with_borrow(|library| library.clone().expect("a plugin was made"))
}

/// Declares a test plugin with `$presets`, which keeps its library for the
/// test.
macro_rules! presets_plugin {
    ($name:ident, $presets:expr) => {
        struct $name;

        impl Plugin for $name {
            // MIDI in, which a host routes Program Change through.
            const INFO: PluginInfo = PluginInfo {
                midi_input: true,
                ..Probe::INFO
            };
            const PRESETS: Presets = $presets;
            type Params = Table;
            type Processor = ShapedProcessor;

            fn new(_: Table, parts: Parts) -> Self {
                LIBRARY.set(Some(parts.presets().clone()));
                $name
            }

            fn activate(&mut self, _: &ProcessSetup) -> ShapedProcessor {
                ShapedProcessor
            }
        }
    };
}

presets_plugin!(Three, Presets::new(FACTORY));
presets_plugin!(Changed, Presets::new(FACTORY).with_program_change());
presets_plugin!(One, Presets::new(&[Preset::new("Init", gain!("0.0"))]));
presets_plugin!(Plain, Presets::NONE);

/// Returns the gain's value in dB, as the host reads it.
fn gain<P: Plugin>(host: &TestHost<P>) -> f64 {
    let id = host.parameter(0).expect("listed").id;
    host.plain(id, host.normalized(id))
}

/// Returns the program parameter's id.
fn program_id<P: Plugin>(host: &TestHost<P>) -> u32 {
    host.parameters()
        .iter()
        .find(|info| info.is_program_change)
        .expect("a program parameter")
        .id
}

#[test]
fn the_program_list_holds_the_factory_presets_and_its_parameter_is_a_list_of_them() {
    let host = TestHost::<Three>::new();
    assert_eq!(host.programs(), ["Init", "Loud", "Quiet"]);
    let info = host
        .parameters()
        .into_iter()
        .find(|info| info.is_program_change)
        .expect("a program parameter");
    assert_eq!((info.title.as_str(), info.step_count), ("Program", 2));
    assert!(info.is_list && !info.can_automate && !info.is_hidden);
    assert_eq!(info.id, 0x7FFF_FFFF);
    assert_eq!(host.text(info.id, 0.5).as_deref(), Some("Loud"));
    assert_eq!(host.parse(info.id, "Quiet"), Some(1.0));
    assert_eq!(host.parse(info.id, "Nothing"), None);
    assert_eq!(host.plain(info.id, 1.0), 2.0);
    assert_eq!(host.normalize(info.id, 1.0), 0.5);
    assert_eq!(host.program(), Some(0), "the first until one loads");
}

#[test]
fn a_hosts_choice_loads_the_preset_and_asks_the_host_to_read_the_values_again() {
    let host = TestHost::<Three>::new();
    host.select_program(1).expect("chosen");
    assert_eq!(gain(&host), 12.0, "at once");
    assert_eq!(host.program(), Some(1));
    host.tick();
    assert!(host.calls().contains(&HostCall::Restart(RESTART_VALUES)));
    let current = library().current().expect("current");
    assert_eq!(current.preset, PresetRef::Factory("Loud".into()));

    // The same program again, which some hosts send with each block or after
    // a load, reloads nothing.
    let id = host.parameter(0).expect("listed").id;
    host.set_normalized(id, 0.5).expect("set");
    host.select_program(1).expect("chosen");
    assert_eq!(gain(&host), 0.0, "the user's change stands");
    host.tick();
    assert!(!host.calls().contains(&HostCall::Restart(RESTART_VALUES)));
}

#[test]
fn a_program_change_in_a_block_loads_nothing() {
    let mut host = TestHost::<Three>::new();
    let program = program_id(&host);
    host.setup(48_000.0, 4).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
    let (mut left, mut right) = ([0.0_f32; 4], [0.0_f32; 4]);
    let block = &mut [&mut left[..], &mut right[..]];
    let queues: [(u32, &[(i32, f64)]); 1] = [(program, &[(0, 1.0)])];
    host.process_queues(block, 4, &queues).expect("played");
    host.tick();
    assert_eq!(gain(&host), 0.0);
    assert_eq!(host.program(), Some(0));
}

#[test]
fn a_hosts_load_restores_the_program_that_its_block_names() {
    let host = TestHost::<Three>::new();
    host.select_program(2).expect("chosen");
    host.tick();
    let saved = host.save().expect("saved");

    let other = TestHost::<Three>::new();
    other.load(&saved).expect("loaded");
    assert_eq!(other.program(), Some(2), "before any tick");
    assert_eq!(gain(&other), -12.0);
    // A host that sends the program it read back changes nothing.
    let id = other.parameter(0).expect("listed").id;
    other.set_normalized(id, 0.75).expect("set");
    other.select_program(2).expect("chosen");
    assert_eq!(gain(&other), 12.0, "the user's change stands");
}

#[test]
fn a_preset_that_the_page_loads_moves_the_program_and_a_users_keeps_it() {
    let host = TestHost::<Three>::new();
    let library = library();
    library
        .load(&PresetRef::Factory("Quiet".into()))
        .expect("loaded");
    assert_eq!(host.program(), Some(2));
    host.tick();
    assert!(host.calls().contains(&HostCall::Restart(RESTART_VALUES)));

    let folder = std::env::temp_dir().join(format!("hapto-vst3-presets-{}", std::process::id()));
    library.set_folder(folder.clone());
    library.save("Mine").expect("saved");
    library
        .load(&PresetRef::Factory("Init".into()))
        .expect("loaded");
    library
        .load(&PresetRef::User("Mine".into()))
        .expect("loaded");
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(host.program(), Some(0), "the last factory preset's");
    assert_eq!(gain(&host), -12.0);
}

#[test]
fn only_a_plugin_with_program_change_on_routes_program_change_to_its_list() {
    assert_eq!(TestHost::<Three>::new().unit_of_event_input(), None);
    assert_eq!(TestHost::<Changed>::new().unit_of_event_input(), Some(0));
}

#[test]
fn a_plugin_with_fewer_than_two_presets_has_no_program_list() {
    for (programs, listed) in [
        (
            TestHost::<One>::new().programs(),
            TestHost::<One>::new().parameters(),
        ),
        (
            TestHost::<Plain>::new().programs(),
            TestHost::<Plain>::new().parameters(),
        ),
    ] {
        assert!(programs.is_empty());
        assert_eq!(listed.len(), 3, "the plugin's own parameters alone");
    }
    let host = TestHost::<One>::new();
    assert!(host.parameters().iter().all(|info| !info.is_program_change));
    assert!(host.select_program(0).is_err());
}
