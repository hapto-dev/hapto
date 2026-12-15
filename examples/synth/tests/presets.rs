//! The synth's three factory presets: each loads, a VST3 host lists them as
//! its program list, and MIDI Program Change plays the one that it names. The
//! guide quotes the first test.

use hapto_example_synth::Synth;
use hapto_host::play::Play;
use hapto_host::{Plugin, Preset, check_presets};

#[test]
fn every_factory_preset_loads() {
    check_presets::<Synth>().expect("each preset loads");
}

#[test]
fn the_synth_ships_three_presets() {
    let names: Vec<_> = Synth::PRESETS.factory().iter().map(Preset::name).collect();
    assert_eq!(names, ["Init", "Warm pad", "Pluck"]);
}

#[test]
fn a_program_change_plays_the_preset_that_it_names() {
    let mut play = Play::<Synth>::new(48_000.0);
    // Program 3 is the third preset, the pluck.
    play.midi1(0, &[0xC0, 2]);
    play.render(64);
    play.tick_until("the pluck's load", |synth| {
        synth.params().release.get() == 0.05
    });
}

#[cfg(feature = "vst3")]
#[test]
fn a_vst3_host_lists_the_presets_as_its_programs() {
    use hapto_host::vst3::TestHost;

    let host = TestHost::<Synth>::new();
    assert_eq!(host.programs(), ["Init", "Warm pad", "Pluck"]);
    host.select_program(1).expect("chosen");
    assert_eq!(host.program(), Some(1));
}
