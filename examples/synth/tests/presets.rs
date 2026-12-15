//! The synth's three factory presets: each loads, each file is what a save
//! of that preset writes, each one's level and octave reach the sound, a VST3
//! host lists them as its program list, and MIDI Program Change plays the
//! one that it names. An instance that loads none saves no preset section.
//! The guide quotes the first test.

use hapto_example_synth::Synth;
use hapto_host::midi::Key;
use hapto_host::play::Play;
use hapto_host::{Driver, Parts, Plugin, Preset, PresetRef, check_presets};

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
    play.midi1(64, &[0x90, 69, 127]);
    play.midi1(4_864, &[0x80, 69, 0]);
    let sound = play.render(14_400);
    assert!(sound.peak(0..4_800) > 0.1);
    // Init's release of 0.2 s would still sound 0.1 s after the release.
    assert!(
        sound.is_silent(9_600..14_400),
        "the pluck faded 0.1 s after the release"
    );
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

/// The files are written in the form that a save of the user's preset
/// writes, so a factory preset saved again is the same file.
#[test]
fn each_preset_file_is_what_a_save_of_it_writes() {
    let folder = std::env::temp_dir().join(format!("hapto-synth-files-{}", std::process::id()));
    let shipped = [
        include_str!("../presets/init.json"),
        include_str!("../presets/warm-pad.json"),
        include_str!("../presets/pluck.json"),
    ];
    for (preset, shipped) in Synth::PRESETS.factory().iter().zip(shipped) {
        let (params, parts) = Parts::for_plugin::<Synth>().expect("declared");
        let driver = Driver::of(&parts);
        let library = parts.presets().clone();
        library.set_folder(folder.clone());
        let _synth = Synth::new(params, parts);
        driver.tick();
        library
            .load(&PresetRef::Factory(preset.name().into()))
            .expect("loaded");
        driver.tick();
        library.save("Again").expect("saved");
        let saved = std::fs::read_to_string(folder.join("Again.json")).expect("written");
        // A checkout may end the shipped file's lines with CR LF.
        assert_eq!(saved, shipped.replace('\r', ""), "{}", preset.name());
    }
    let _ = std::fs::remove_dir_all(&folder);
}

/// Renders a note at full velocity with key pressure `pressure`, once the
/// preset of the MIDI program `program` has loaded, which `release` names.
fn note(program: u8, release: f32, pressure: f32) -> Vec<Vec<f32>> {
    let mut play = Play::<Synth>::new(48_000.0);
    play.midi1(0, &[0xC0, program]);
    play.render(64);
    play.tick_until("the preset's load", |synth| {
        synth.params().release.get() == release
    });
    let note = play.note_on(64, Key::new(69).expect("a key"), 1.0);
    play.pressure(64, note, pressure);
    play.render(4_800).channels().to_vec()
}

/// The peak of `sound`.
fn peak(sound: &[Vec<f32>]) -> f32 {
    sound
        .iter()
        .flatten()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()))
}

#[test]
fn each_presets_level_and_octave_reach_the_sound() {
    // The pad: level 0.2, octave 0. The pluck: level 0.35, octave 1.
    let pad = note(1, 2.0, 0.0);
    let pluck = note(2, 0.05, 0.0);
    let ratio = peak(&pluck) / peak(&pad);
    assert!(
        (ratio - 0.35 / 0.2).abs() < 0.05,
        "the levels' ratio: {ratio}"
    );
    assert_eq!(note(1, 2.0, 1.0), pad, "the pad adds no octave");
    assert_ne!(note(2, 0.05, 1.0), pluck, "the pluck adds the octave above");
}

/// A plugin with presets that loads none saves no section of Hapto's.
#[test]
fn an_instance_that_loads_no_preset_saves_no_preset_section() {
    let (params, parts) = Parts::for_plugin::<Synth>().expect("declared");
    let driver = Driver::of(&parts);
    let saved = std::sync::Arc::clone(parts.saved());
    let _synth = Synth::new(params, parts);
    driver.tick();
    driver.tick();
    let block = String::from_utf8(saved.save()).expect("UTF-8");
    assert!(!block.contains("extra"), "{block}");
}
