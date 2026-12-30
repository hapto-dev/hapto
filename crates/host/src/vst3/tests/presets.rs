//! The factory presets as a VST3 host sees them: a program list on the root
//! unit and a program parameter that the host can't automate, a host's choice
//! that loads a preset and asks the host to read the values again, a block's
//! program change that loads nothing, a host's load that restores the program
//! that it names, a preset that the page or a Program Change event loads
//! moving the program and telling the host its project changed, a host's
//! choice that stays over an older Program Change, and Program Change routed
//! to the list only for a plugin that turned it on and whose programs are
//! their places.
//!
//! The program shows the factory preset in effect by its name, so a newer
//! list shows it at its new place. While none is in effect, on a fresh
//! instance or with a user's preset, any choice loads. The first program
//! that a host sets after it loads the state loads nothing, until blocks have
//! played for a second.

use std::cell::RefCell;

use ::vst3::Steinberg::{kResultFalse, kResultOk};

use super::super::{BusEvent, HostCall, ParamInfo, RESTART_VALUES, TestHost};
use super::{Probe, ShapedProcessor, Table};
use crate::midi::Program;
use crate::{
    MidiProgram, Parts, Plugin, PluginInfo, Preset, PresetLibrary, PresetRef, Presets, ProcessSetup,
};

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
/// test, and `$groups` MIDI groups, one by default.
macro_rules! presets_plugin {
    ($name:ident, $presets:expr) => {
        presets_plugin!($name, $presets, 1);
    };
    ($name:ident, $presets:expr, $groups:expr) => {
        pub(super) struct $name;

        impl Plugin for $name {
            // MIDI in, which a host routes Program Change through.
            const INFO: PluginInfo = PluginInfo {
                midi_input: true,
                midi_groups: $groups,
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

/// A list whose first preset isn't the plugin's default state.
const LOUD_FIRST: &[Preset] = &[
    Preset::new("Loud", gain!("12.0")),
    Preset::new("Quiet", gain!("-12.0")),
];
presets_plugin!(LoudFirst, Presets::new(LOUD_FIRST));

/// `FACTORY` with a preset inserted before "Quiet", as a later version of a
/// plugin may ship it.
const INSERTED: &[Preset] = &[
    Preset::new("Init", gain!("0.0")),
    Preset::new("Loud", gain!("12.0")),
    Preset::new("New", gain!("6.0")),
    Preset::new("Quiet", gain!("-12.0")),
];
presets_plugin!(Inserted, Presets::new(INSERTED));

/// Presets whose MIDI programs aren't their places.
const NUMBERED: &[Preset] = &[
    Preset::new("Init", gain!("0.0")).with_program(0, Program::number(1)),
    Preset::new("Loud", gain!("12.0")).with_program(0, Program::number(3)),
    Preset::new("Quiet", gain!("-12.0")).with_program(0, Program::number(2)),
];
presets_plugin!(Numbered, Presets::new(NUMBERED).with_program_change());
presets_plugin!(Grouped, Presets::new(FACTORY).with_program_change(), 3);

/// A list with a preset that doesn't load.
const BROKEN: &[Preset] = &[
    Preset::new("Init", gain!("0.0")),
    Preset::new("Broken", "{"),
];
presets_plugin!(Broken, Presets::new(BROKEN));

/// A folder of its own for the user's presets of the test `test`.
fn folder(test: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("hapto-vst3-{test}-{}", std::process::id()))
}

/// Returns the gain's value in dB, as the host reads it.
pub(super) fn gain<P: Plugin>(host: &TestHost<P>) -> f64 {
    let id = host.parameter(0).expect("listed").id;
    host.plain(id, host.normalized(id))
}

/// Returns the program parameter's id.
fn program_id<P: Plugin>(host: &TestHost<P>) -> u32 {
    program(host).id
}

/// Returns the program parameter. The host lists it after the 2,080 hidden
/// proxies, so this looks from the end.
fn program<P: Plugin>(host: &TestHost<P>) -> ParamInfo {
    (0..host.parameter_count())
        .rev()
        .filter_map(|index| host.parameter(index))
        .find(|info| info.is_program_change)
        .expect("a program parameter")
}

#[test]
fn the_info_of_each_kind_of_parameter_is_filled_without_a_read() {
    let host = TestHost::<Three>::new();
    // The plugin's own first, a controller's proxy, the pool's last of 128
    // proxies, and the program parameter.
    let program = host.parameter_count() - 1;
    for index in [0, program - 129, program - 1, program] {
        assert_eq!(host.parameter_answer(index), kResultOk, "{index}");
    }
}

#[test]
fn the_program_list_holds_the_factory_presets_and_its_parameter_is_a_list_of_them() {
    let host = TestHost::<Three>::new();
    assert_eq!(host.programs(), ["Init", "Loud", "Quiet"]);
    let info = program(&host);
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
#[cfg_attr(miri, ignore = "it reads a folder, which the interpreter refuses")]
fn a_preset_that_the_page_loads_moves_the_program_and_a_users_keeps_it() {
    let host = TestHost::<Three>::new();
    let library = library();
    library
        .load(&PresetRef::Factory("Quiet".into()))
        .expect("loaded");
    assert_eq!(host.program(), Some(2));
    host.tick();
    assert!(host.calls().contains(&HostCall::Restart(RESTART_VALUES)));

    let folder = folder("moves");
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

/// The host shows the first preset while the defaults play, and choosing
/// it loads it.
#[test]
fn a_fresh_instance_loads_the_first_program_that_the_host_chooses() {
    let host = TestHost::<LoudFirst>::new();
    assert_eq!(host.program(), Some(0));
    assert_eq!(gain(&host), 0.0, "the defaults");
    host.select_program(0).expect("chosen");
    assert_eq!(gain(&host), 12.0);
    let current = library().current().expect("current");
    assert_eq!(current.preset, PresetRef::Factory("Loud".into()));
}

/// While a user's preset is current, the host still shows the factory
/// preset loaded last, and choosing it loads it.
#[test]
#[cfg_attr(miri, ignore = "it reads a folder, which the interpreter refuses")]
fn after_a_users_preset_the_program_that_the_host_shows_loads() {
    let host = TestHost::<Three>::new();
    let library = library();
    host.select_program(2).expect("chosen");
    let folder = folder("after-user");
    library.set_folder(folder.clone());
    let id = host.parameter(0).expect("listed").id;
    host.set_normalized(id, 0.75).expect("set");
    library.save("Mine").expect("saved");
    library
        .load(&PresetRef::User("Mine".into()))
        .expect("loaded");
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(host.program(), Some(2), "the host still shows Quiet");
    let mine = gain(&host);
    assert_ne!(mine, -12.0);

    host.select_program(2).expect("chosen");
    assert_eq!(gain(&host), -12.0);
    let current = library.current().expect("current");
    assert_eq!(current.preset, PresetRef::Factory("Quiet".into()));
}

/// A newer build inserted "New" before "Quiet". The host sends back the
/// place that it stored, which loads nothing, and a later choice of that
/// place loads the preset there now.
#[test]
fn a_block_from_an_older_list_shows_the_preset_that_it_names_at_its_new_place() {
    let host = TestHost::<Three>::new();
    host.select_program(2).expect("chosen");
    let saved = host.save().expect("saved");

    let newer = TestHost::<Inserted>::new();
    newer.load(&saved).expect("loaded");
    let current = library().current().expect("current");
    assert_eq!(current.preset, PresetRef::Factory("Quiet".into()));
    assert_eq!(newer.program(), Some(3), "Quiet, at its new place");

    newer.select_program(2).expect("adopted");
    assert_eq!(gain(&newer), -12.0, "the restored state stands");
    assert_eq!(newer.program(), Some(3));
    newer.select_program(2).expect("chosen");
    assert_eq!(gain(&newer), 6.0, "the user chose New");
}

/// A host that sends back its stored program after it restores a project
/// with a user's preset current replaces nothing. The user's next choice
/// loads.
#[test]
#[cfg_attr(miri, ignore = "it reads a folder, which the interpreter refuses")]
fn the_first_program_after_a_hosts_load_loads_nothing() {
    let host = TestHost::<Three>::new();
    let first = library();
    host.select_program(1).expect("chosen");
    let id = host.parameter(0).expect("listed").id;
    host.set_normalized(id, 0.75).expect("set");
    let folder = folder("adopt");
    first.set_folder(folder.clone());
    first.save("Mine").expect("saved");
    let _ = std::fs::remove_dir_all(&folder);
    host.tick();
    let saved = host.save().expect("saved");
    let mine = gain(&host);

    let other = TestHost::<Three>::new();
    other.load(&saved).expect("loaded");
    assert_eq!(other.program(), Some(1), "the place that it stored");
    other.select_program(1).expect("adopted");
    assert_eq!(gain(&other), mine, "the restored state stands");
    let current = library().current().expect("current");
    assert_eq!(current.preset, PresetRef::User("Mine".into()));

    other.select_program(1).expect("chosen");
    assert_eq!(gain(&other), 12.0, "the user chose Loud");
}

/// The host's list shows the program that it set, so the host reads the
/// values again, unless the plugin shows that program too.
#[test]
fn a_program_taken_as_sent_back_asks_the_host_to_read_the_values_again() {
    let first = TestHost::<Three>::new();
    first.select_program(1).expect("chosen");
    let saved = first.save().expect("saved");
    for (sent, asked) in [(1, false), (2, true)] {
        let host = TestHost::<Three>::new();
        host.load(&saved).expect("loaded");
        host.select_program(sent).expect("taken as sent back");
        host.tick();
        let reads = host.calls().contains(&HostCall::Restart(RESTART_VALUES));
        assert_eq!(reads, asked, "program {sent}");
        assert_eq!(host.program(), Some(1), "what the host reads");
    }
}

/// A host may take long to open the rest of a project, so a tick counts only
/// while blocks play.
#[test]
fn once_blocks_have_played_for_a_second_the_first_program_after_a_load_loads() {
    let first = TestHost::<Three>::new();
    first.select_program(1).expect("chosen");
    let saved = first.save().expect("saved");
    let cases = [(59, 12.0), (60, -12.0), (61, -12.0)];
    // Miri takes a minute for all three.
    let cases = if cfg!(miri) { &cases[1..2] } else { &cases[..] };
    for &(ticks, expected) in cases {
        let mut host = TestHost::<Three>::new();
        host.load(&saved).expect("loaded");
        host.setup(48_000.0, 4).expect("set up");
        host.activate().expect("active");
        host.start().expect("started");
        for _ in 0..61 {
            host.tick();
        }
        for _ in 0..ticks {
            let (mut left, mut right) = ([0.0_f32; 4], [0.0_f32; 4]);
            let block = &mut [&mut left[..], &mut right[..]];
            host.process_events(block, 4, &[], &[]).expect("played");
            host.tick();
        }
        host.select_program(2).expect("taken");
        assert_eq!(gain(&host), expected, "after {ticks} ticks");
    }
}

/// A refused load expects no program, and the program in effect counts as the
/// one sent back, so the user's next choice loads after both.
#[test]
fn a_choice_after_a_refused_load_or_after_the_program_in_effect_loads() {
    let host = TestHost::<Three>::new();
    host.load(b"no block").expect_err("refused");
    host.select_program(1).expect("chosen");
    assert_eq!(gain(&host), 12.0, "after a refused load");

    let saved = host.save().expect("saved");
    host.load(&saved).expect("loaded");
    host.select_program(1).expect("sent back");
    host.select_program(2).expect("chosen");
    assert_eq!(gain(&host), -12.0, "after the program in effect");
}

#[test]
#[cfg_attr(miri, ignore = "it reads a folder, which the interpreter refuses")]
fn a_preset_that_the_page_loads_or_saves_tells_the_host_its_project_changed() {
    let host = TestHost::<Three>::new();
    host.tick();
    let _ = host.calls();
    library()
        .load(&PresetRef::Factory("Quiet".into()))
        .expect("loaded");
    host.tick();
    let calls = host.calls();
    assert!(calls.contains(&HostCall::Dirty(true)), "{calls:?}");
    assert!(calls.contains(&HostCall::Restart(RESTART_VALUES)));

    // A save of the user's preset names another preset.
    let folder = folder("tells");
    library().set_folder(folder.clone());
    let _ = host.calls();
    library().save("Mine").expect("saved");
    let _ = std::fs::remove_dir_all(&folder);
    host.tick();
    let calls = host.calls();
    assert!(calls.contains(&HostCall::Dirty(true)), "{calls:?}");

    // The host's own choice is no news to it.
    let _ = host.calls();
    host.select_program(1).expect("chosen");
    host.tick();
    let calls = host.calls();
    assert!(!calls.contains(&HostCall::Dirty(true)), "{calls:?}");
    assert!(calls.contains(&HostCall::Restart(RESTART_VALUES)));
}

#[test]
fn a_program_whose_preset_does_not_load_is_refused() {
    let host = TestHost::<Broken>::new();
    host.select_program(0).expect("chosen");
    let refused = host.select_program(1).expect_err("refused");
    assert_eq!(refused.0, kResultFalse);
    let current = library().current().expect("current");
    assert_eq!(current.preset, PresetRef::Factory("Init".into()));
    assert_eq!(host.program(), Some(0));
}

/// Returns a Program Change to the program that is `program` on the wire, as a
/// host built on JUCE sends it: as a legacy controller event.
fn program_change(program: i8) -> BusEvent<'static> {
    BusEvent::Controller {
        offset: 0,
        channel: 0,
        controller: 130,
        value: program,
        value2: 0,
    }
}

/// The engine loads the preset at the next tick.
#[test]
fn a_program_change_event_loads_its_preset_and_moves_the_program() {
    let mut host = TestHost::<Changed>::new();
    host.setup(48_000.0, 4).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
    let (mut left, mut right) = ([0.0_f32; 4], [0.0_f32; 4]);
    let block = &mut [&mut left[..], &mut right[..]];
    // Quiet, by its place.
    let change = program_change(2);
    host.process_events(block, 4, &[change], &[])
        .expect("played");
    assert_eq!(gain(&host), 0.0, "not before the tick");
    host.tick();
    assert_eq!(gain(&host), -12.0);
    assert_eq!(host.program(), Some(2));
    let calls = host.calls();
    assert!(calls.contains(&HostCall::Restart(RESTART_VALUES)));
    assert!(calls.contains(&HostCall::Dirty(true)), "{calls:?}");

    // Another preset loads at once, and is a change to save that the host hears
    // of a second after the last one.
    let change = program_change(1);
    host.process_events(block, 4, &[change], &[])
        .expect("played");
    host.tick();
    assert_eq!(host.program(), Some(1));
    assert_eq!(host.calls(), [HostCall::Restart(RESTART_VALUES)]);
    for _ in 2..60 {
        host.tick();
    }
    assert_eq!(host.calls(), []);
    host.tick();
    assert_eq!(host.calls(), [HostCall::Dirty(true)]);

    // A DAW sends the track's Program Change again as it starts to play.
    host.process_events(block, 4, &[change], &[])
        .expect("played");
    for _ in 0..60 {
        host.tick();
    }
    assert_eq!(host.calls(), [], "the preset in effect loads nothing");
}

/// The player may pick a program between a block with a Program Change and
/// the next tick. The pick is newer, also when its preset is in effect.
#[test]
fn a_program_that_the_host_chooses_after_a_program_change_stays() {
    let mut host = TestHost::<Changed>::new();
    host.setup(48_000.0, 4).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
    let (mut left, mut right) = ([0.0_f32; 4], [0.0_f32; 4]);
    let block = &mut [&mut left[..], &mut right[..]];
    for what in ["loads", "is in effect"] {
        host.process_events(block, 4, &[program_change(2)], &[])
            .expect("played");
        host.select_program(1).expect("taken");
        host.tick();
        assert_eq!(host.program(), Some(1), "a choice that {what}");
    }
}

#[test]
fn only_a_plugin_whose_programs_are_their_places_routes_program_change_to_its_list() {
    assert_eq!(TestHost::<Three>::new().unit_of_event_input(0), None);
    assert_eq!(TestHost::<Changed>::new().unit_of_event_input(0), Some(0));
    assert_eq!(TestHost::<Changed>::new().unit_of_event_input(1), None);
    let grouped = TestHost::<Grouped>::new();
    for bus in 0..3 {
        assert_eq!(grouped.unit_of_event_input(bus), Some(0), "bus {bus}");
    }
    assert_eq!(grouped.unit_of_event_input(3), None);

    // Program Change 2, 1 on the wire, is Quiet's program, which a host
    // routing it to the list would load as Loud, at place 1.
    let wanted = MidiProgram {
        bank: 0,
        program: Program::from_wire(1),
    };
    assert_eq!(Numbered::PRESETS.by_program(wanted), Some(2));
    let mut host = TestHost::<Numbered>::new();
    assert_eq!(host.unit_of_event_input(0), None);
    host.setup(48_000.0, 4).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
    let (mut left, mut right) = ([0.0_f32; 4], [0.0_f32; 4]);
    let block = &mut [&mut left[..], &mut right[..]];
    let change = BusEvent::Controller {
        offset: 0,
        channel: 0,
        controller: 130,
        value: 1,
        value2: 0,
    };
    host.process_events(block, 4, &[change], &[])
        .expect("played");
    host.tick();
    assert_eq!(gain(&host), -12.0, "Quiet, by its program");
}

#[test]
fn a_plugin_with_fewer_than_two_presets_has_no_program_list() {
    fn check<P: Plugin>() -> TestHost<P> {
        let host = TestHost::<P>::new();
        assert!(host.programs().is_empty());
        // The plugin's own three, then the proxies. A program parameter
        // would come after them.
        let count = host.parameter_count();
        assert_eq!(count, 3 + 16 * 130 + 128);
        assert!(host.parameter(count - 1).expect("listed").is_hidden);
        host
    }
    check::<Plain>();
    let one = check::<One>();
    // Choosing one looks through all 2,211 parameters for the program's,
    // which Miri takes a minute for.
    if !cfg!(miri) {
        assert!(one.select_program(0).is_err());
    }
}
