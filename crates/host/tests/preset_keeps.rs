//! What a preset's load keeps of the instance's state: a run-time parameter
//! that the plugin keeps by its path, a run-time parameter's learned mapping
//! when the preset doesn't list its path, learn and the kept sections when
//! its `extra` or `runTime` isn't an object, and nothing at all for a block
//! without `parameters`, which a host's load refuses too. The bypass, which
//! every preset keeps, marks none modified, and a deleted user's preset
//! stays current. The page's bindings name `usePresets` only for a plugin
//! with presets.

mod preset_rig;

use hapto_host::{
    Driver, LoadError, Parts, Plugin, PluginInfo, Preset, PresetError, Presets, ProcessSetup,
    page_bindings,
};
use hapto_learn::{Control, Mapping, Source};
use hapto_params::{Float, FloatDecl};
use preset_rig::{Rig, Silent, Synth, SynthParams, factory, user};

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

/// A plugin whose presets keep `drive`, a parameter made at run time, by its
/// path.
struct Driven {
    drive: Float,
}

impl Plugin for Driven {
    const INFO: PluginInfo = Synth::INFO;
    const PRESETS: Presets = Presets::new(&[Preset::new(
        "Hot",
        r#"{"haptoStateVersion":1,"parameters":{},"runTime":{"drive":{"value":0.75}}}"#,
    )])
    .with_kept(&["drive"]);
    type Params = SynthParams;
    type Processor = Silent;

    fn new(_: SynthParams, parts: Parts) -> Self {
        let drive = parts.add("", FloatDecl::new("drive", "Drive", 0.0..=1.0, 0.0));
        Driven { drive }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

#[test]
fn a_kept_run_time_parameter_stays_as_it_is() {
    let (params, parts) = Parts::for_plugin::<Driven>().expect("declared");
    let driver = Driver::of(&parts);
    let library = parts.presets().clone();
    let ui = parts.ui().clone();
    let plugin = Driven::new(params, parts);
    driver.tick();
    ui.write(&plugin.drive, 0.25);
    driver.tick();
    library.load(&factory("Hot")).expect("loaded");
    driver.tick();
    driver.tick();
    assert_eq!(plugin.drive.get(), 0.25);
    assert!(!library.current().expect("current").modified);
}

#[test]
fn the_bypass_after_a_load_leaves_the_preset_unmodified() {
    let rig = Rig::new();
    rig.library.load(&factory("Bright")).expect("loaded");
    ticks(&rig);
    rig.ui.write(&rig.synth.params.bypass, true);
    ticks(&rig);
    assert!(!rig.current().expect("current").modified);
    // A parameter that the preset doesn't keep marks it modified.
    rig.ui.write(&rig.synth.params.cutoff, 300.0);
    ticks(&rig);
    assert!(rig.current().expect("current").modified);
}

/// As a document stays open when its file goes.
#[test]
fn a_deleted_users_preset_stays_current() {
    let rig = Rig::new();
    rig.library.save("Mine").expect("saved");
    rig.library.delete("Mine").expect("deleted");
    assert!(rig.library.user().is_empty());
    let current = rig.current().expect("current");
    assert_eq!((current.preset, current.modified), (user("Mine"), false));
}

#[test]
fn the_page_bindings_name_use_presets_only_for_a_plugin_with_presets() {
    assert!(page_bindings::<Synth>("").contains("usePresets"));
    assert!(page_bindings::<Driven>("").contains("usePresets"));
    assert!(!page_bindings::<Plain>("").contains("usePresets"));
}

/// The test synth without presets.
struct Plain;

impl Plugin for Plain {
    const INFO: PluginInfo = Synth::INFO;
    type Params = SynthParams;
    type Processor = Silent;

    fn new(_: SynthParams, _: Parts) -> Self {
        Plain
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}
