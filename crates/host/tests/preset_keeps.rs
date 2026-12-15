//! What a preset's load keeps of the instance's state when the preset's
//! block is unusual: a run-time parameter's learned mapping when the preset
//! doesn't list its path, learn and the kept sections when its `extra` or
//! `runTime` isn't an object, and nothing at all for a block without
//! `parameters`, which a host's load refuses too.

mod preset_rig;

use hapto_host::{LoadError, PresetError};
use hapto_learn::{Control, Mapping, Source};
use preset_rig::{Rig, factory, user};

fn ticks(rig: &Rig) {
    rig.driver.tick();
    rig.driver.tick();
}

/// Writes `block` as the user's preset `name`.
fn write_preset(rig: &Rig, name: &str, block: &str) {
    let folder = rig.library.folder().expect("set");
    std::fs::create_dir_all(&folder).expect("made");
    std::fs::write(folder.join(format!("{name}.json")), block).expect("written");
    rig.library.refresh().expect("read");
}

/// The factory preset "Old" lists no `runTime`.
#[test]
fn a_run_time_parameters_mapping_is_kept_when_the_preset_lacks_its_path() {
    let rig = Rig::new();
    let wheel = Mapping::new(Source::any(Control::Cc(1)));
    rig.synth
        .parts
        .learn()
        .map(&rig.synth.drive, wheel)
        .expect("mapped");
    rig.library.load(&factory("Bright")).expect("loaded");
    ticks(&rig);
    assert_eq!(rig.synth.drive.get(), 0.75);

    rig.library.load(&factory("Old")).expect("loaded");
    ticks(&rig);
    assert_eq!(rig.synth.params.cutoff.get(), 300.0);
    assert_eq!(
        rig.synth.drive.get(),
        0.0,
        "the default, as the preset lacks it"
    );
    let learned = rig.synth.parts.learn().mapping(&rig.synth.drive).copied();
    assert_eq!(learned, Some(wheel));
    assert_eq!(
        rig.saved()["runTime"]["drive"]["learned"]["number"],
        1,
        "saved with it"
    );
}

#[test]
fn a_preset_without_parameters_is_refused_as_a_hosts_block_is() {
    const BARE: &str = r#"{"haptoStateVersion":1,"extra":{"window":3}}"#;
    let rig = Rig::new();
    assert!(matches!(
        rig.synth.parts.saved().load(BARE.as_bytes()),
        Err(LoadError::BadParameters)
    ));
    write_preset(&rig, "Bare", BARE);
    rig.ui.write(&rig.synth.params.cutoff, 500.0);
    let loaded = rig.library.load(&user("Bare"));
    assert!(
        matches!(
            loaded,
            Err(PresetError::Load {
                error: LoadError::BadParameters,
                ..
            })
        ),
        "{loaded:?}"
    );
    ticks(&rig);
    assert_eq!(rig.synth.params.cutoff.get(), 500.0, "nothing changed");
    assert_eq!(rig.current(), None);
}

#[test]
fn a_preset_whose_extra_or_run_time_is_not_an_object_keeps_learn_and_the_kept_state() {
    let rig = Rig::new();
    let pedal = Mapping::new(Source::any(Control::Cc(74)));
    let wheel = Mapping::new(Source::any(Control::Cc(1)));
    {
        let mut learn = rig.synth.parts.learn();
        learn.map(&rig.synth.params.cutoff, pedal).expect("mapped");
        learn.map(&rig.synth.drive, wheel).expect("mapped");
    }
    rig.synth.window.set(4);
    ticks(&rig);
    write_preset(
        &rig,
        "Odd",
        r#"{"haptoStateVersion":1,"parameters":{"cutoff":700.0},"extra":5,"runTime":[1]}"#,
    );
    rig.library.load(&user("Odd")).expect("loaded");
    ticks(&rig);
    assert_eq!(rig.synth.params.cutoff.get(), 700.0);
    let learn = rig.synth.parts.learn();
    assert_eq!(
        learn.mapping(rig.synth.params.cutoff.id()).copied(),
        Some(pedal)
    );
    assert_eq!(learn.mapping(&rig.synth.drive).copied(), Some(wheel));
    drop(learn);
    assert_eq!(rig.synth.window.get(), 4);
}
