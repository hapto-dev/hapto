//! The factory presets as an Audio Units host sees them: the factory presets
//! property, which outlives the instances that listed it, a present preset
//! from 0 that loads one, a preset that the page loads or saves becoming the
//! present one and telling the host the state changed, MIDI Program Change
//! naming its preset present, at once in an offline render, unless the host
//! sets the present preset before the tick, and a component without factory
//! presets that has no such property.

use std::cell::RefCell;
use std::ptr::NonNull;

use objc2_audio_toolbox::{
    AUPreset, kAudioUnitErr_InvalidProperty, kAudioUnitErr_InvalidPropertyValue,
    kAudioUnitProperty_ClassInfo, kAudioUnitProperty_FactoryPresets,
    kAudioUnitProperty_OfflineRender, kAudioUnitProperty_PresentPreset,
};
use objc2_core_foundation::{CFArray, CFRetained, CFString};

use super::{Effect, GAIN, GLOBAL, Player, Refused, Table, TestHost, Told, text_of};
use crate::{
    AuCodes, Parts, Plugin, PluginInfo, Preset, PresetLibrary, PresetRef, Presets, ProcessSetup,
};

const FACTORY: &[Preset] = &[
    Preset::new(
        "Init",
        r#"{"haptoStateVersion":1,"parameters":{"gain":0.0}}"#,
    ),
    Preset::new(
        "Loud",
        r#"{"haptoStateVersion":1,"parameters":{"gain":12.0}}"#,
    ),
    Preset::new(
        "Quiet",
        r#"{"haptoStateVersion":1,"parameters":{"gain":-12.0}}"#,
    ),
];

thread_local! {
    /// The library of the plugin that the test made last.
    static LIBRARY: RefCell<Option<PresetLibrary>> = const { RefCell::new(None) };
}

/// An effect with three factory presets.
struct Presetted {
    parts: Parts,
}

impl Plugin for Presetted {
    const INFO: PluginInfo = PluginInfo {
        name: "Presetted",
        id: "dev.hapto.au.presetted",
        au_codes: AuCodes {
            subtype: *b"prst",
            manufacturer: *b"Hapt",
        },
        ..Effect::INFO
    };
    const PRESETS: Presets = Presets::new(FACTORY);
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        LIBRARY.set(Some(parts.presets().clone()));
        Presetted { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// An instrument with the three presets, which MIDI Program Change loads.
struct Changed {
    parts: Parts,
}

impl Plugin for Changed {
    const INFO: PluginInfo = PluginInfo {
        name: "Changed",
        id: "dev.hapto.au.changed",
        au_codes: AuCodes {
            subtype: *b"prch",
            manufacturer: *b"Hapt",
        },
        category: crate::Category::Instrument,
        layouts: &[crate::layout::Width::STEREO_OUT],
        midi_input: true,
        ..Effect::INFO
    };
    const PRESETS: Presets = Presets::new(FACTORY).with_program_change();
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        LIBRARY.set(Some(parts.presets().clone()));
        Changed { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// Returns the library of the plugin that the test made last.
fn library() -> PresetLibrary {
    LIBRARY.with_borrow(|library| library.clone().expect("made"))
}

/// Returns a folder of its own for the user's presets of the test `test`.
fn folder(test: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("hapto-au-{test}-{}", std::process::id()))
}

/// Returns the present preset's number and name.
fn present<P: Plugin>(unit: &TestHost<P>) -> (i32, String) {
    let preset: AUPreset = unit
        .get(kAudioUnitProperty_PresentPreset, GLOBAL, 0)
        .expect("a preset");
    (preset.presetNumber, text_of(preset.presetName))
}

/// Sets the present preset to `number`, named `name`, as a host does.
fn set_present<P: Plugin>(unit: &TestHost<P>, number: i32, name: &str) -> Result<(), Refused> {
    let name = CFString::from_str(name);
    let preset = AUPreset {
        presetNumber: number,
        presetName: CFRetained::as_ptr(&name).as_ptr(),
    };
    unit.set(kAudioUnitProperty_PresentPreset, GLOBAL, 0, &preset)
}

#[test]
fn the_factory_presets_list_each_preset_by_its_place() {
    let unit = TestHost::<Presetted>::new();
    let pointer = size_of::<*const CFArray>() as u32;
    assert_eq!(
        unit.info(kAudioUnitProperty_FactoryPresets, GLOBAL, 0),
        Ok((pointer, false))
    );
    let array: *const CFArray = unit
        .get(kAudioUnitProperty_FactoryPresets, GLOBAL, 0)
        .expect("the presets");
    let array = NonNull::new(array.cast_mut()).expect("an array");
    // SAFETY: the property's copy rule hands the caller a reference, which
    // this takes and releases.
    let array = unsafe { CFRetained::from_raw(array) };
    let listed: Vec<(i32, String)> = (0..array.count())
        .map(|index| {
            // SAFETY: the index is within the array, whose values are
            // `AUPreset`s that the component keeps, with names that it owns.
            let preset = unsafe { &*array.value_at_index(index).cast::<AUPreset>() };
            // SAFETY: as above: the name is a live string, borrowed here.
            let name = unsafe { &*preset.presetName }.to_string();
            (preset.presetNumber, name)
        })
        .collect();
    let expected = [(0, "Init"), (1, "Loud"), (2, "Quiet")];
    assert_eq!(
        listed,
        expected.map(|(number, name)| (number, name.to_owned()))
    );

    assert_eq!(
        TestHost::<Effect>::new().info(kAudioUnitProperty_FactoryPresets, GLOBAL, 0),
        Err(Refused(kAudioUnitErr_InvalidProperty)),
        "a component without factory presets"
    );
}

#[test]
fn a_present_preset_from_0_loads_that_factory_preset_and_names_it() {
    let unit = TestHost::<Presetted>::new();
    assert_eq!(present(&unit), (-1, "Untitled".to_owned()));
    assert_eq!(set_present(&unit, 1, "Loud"), Ok(()));
    assert_eq!(unit.parameter(GAIN), Ok(12.0));
    assert!(
        unit.told()
            .contains(&Told::Property(kAudioUnitProperty_PresentPreset))
    );
    assert_eq!(present(&unit), (1, "Loud".to_owned()));
    let name = unit
        .class_info()
        .expect("state")
        .get(&CFString::from_static_str("name"))
        .expect("a name");
    assert_eq!(
        name.downcast::<CFString>().expect("text").to_string(),
        "Loud"
    );

    // A change keeps it present, as Apple's base classes keep it.
    assert_eq!(unit.set_parameter(GAIN, 1.0), Ok(()));
    assert_eq!(present(&unit), (1, "Loud".to_owned()));

    assert_eq!(
        set_present(&unit, 3, "Nothing"),
        Err(Refused(kAudioUnitErr_InvalidPropertyValue)),
        "past the list"
    );
    assert_eq!(set_present(&unit, -1, "Mine"), Ok(()));
    assert_eq!(present(&unit), (-1, "Mine".to_owned()));
    assert_eq!(
        unit.parameter(GAIN),
        Ok(1.0),
        "a user's preset loads nothing"
    );
}

#[test]
fn a_preset_that_the_page_loads_is_the_present_one_and_the_host_hears_of_it() {
    let unit = TestHost::<Presetted>::new();
    let library = library();
    library
        .load(&PresetRef::Factory("Quiet".into()))
        .expect("loaded");
    assert_eq!(present(&unit), (2, "Quiet".to_owned()));
    let _ = unit.told();
    unit.tick();
    assert!(
        unit.told()
            .contains(&Told::Property(kAudioUnitProperty_PresentPreset))
    );

    // A host's own preset after it is the present one, until the next load.
    assert_eq!(set_present(&unit, -1, "Mine"), Ok(()));
    assert_eq!(present(&unit), (-1, "Mine".to_owned()));
    library
        .load(&PresetRef::Factory("Init".into()))
        .expect("loaded");
    assert_eq!(present(&unit), (0, "Init".to_owned()));
}

#[test]
fn a_restored_class_info_names_the_present_preset_as_the_host_saved_it() {
    let unit = TestHost::<Presetted>::new();
    assert_eq!(set_present(&unit, 2, "Quiet"), Ok(()));
    let info = unit.class_info().expect("state");

    let other = TestHost::<Presetted>::new();
    assert_eq!(other.restore(&info), Ok(()));
    assert_eq!(other.parameter(GAIN), Ok(-12.0));
    assert_eq!(present(&other), (-1, "Quiet".to_owned()));
}

#[test]
fn a_preset_that_the_page_saves_is_the_present_one() {
    let unit = TestHost::<Presetted>::new();
    let library = library();
    let folder = folder("save");
    library.set_folder(folder.clone());
    library.save("Mine").expect("saved");
    assert_eq!(present(&unit), (-1, "Mine".to_owned()));
    library.rename("Mine", "Ours").expect("renamed");
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(present(&unit), (-1, "Ours".to_owned()));
}

/// After a project's class info, a save from the page is the present
/// preset, which the next save of the project writes.
#[test]
fn after_a_restore_a_preset_that_the_page_saves_is_the_present_one() {
    let unit = TestHost::<Presetted>::new();
    assert_eq!(set_present(&unit, 2, "Quiet"), Ok(()));
    let info = unit.class_info().expect("state");
    let other = TestHost::<Presetted>::new();
    assert_eq!(other.restore(&info), Ok(()));
    let library = library();
    let folder = folder("restore");
    library.set_folder(folder.clone());
    library.save("Mine").expect("saved");
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(present(&other), (-1, "Mine".to_owned()));
}

#[test]
fn a_preset_that_the_page_loads_tells_the_host_the_state_changed_and_one_it_sets_does_not() {
    let unit = TestHost::<Presetted>::new();
    unit.tick();
    let _ = unit.told();
    library()
        .load(&PresetRef::Factory("Quiet".into()))
        .expect("loaded");
    unit.tick();
    let told = unit.told();
    assert!(
        told.contains(&Told::Property(kAudioUnitProperty_ClassInfo)),
        "{told:?}"
    );

    assert_eq!(set_present(&unit, 1, "Loud"), Ok(()));
    let _ = unit.told();
    unit.tick();
    let told = unit.told();
    assert!(
        !told.contains(&Told::Property(kAudioUnitProperty_ClassInfo)),
        "{told:?}"
    );
}

/// An array that a host keeps after it closes the instance still points at
/// live presets with live names.
#[test]
fn the_factory_presets_outlive_the_instance_that_listed_them() {
    let unit = TestHost::<Presetted>::new();
    let array: *const CFArray = unit
        .get(kAudioUnitProperty_FactoryPresets, GLOBAL, 0)
        .expect("the presets");
    drop(unit);
    // A later instance reads the same storage, which nothing freed.
    let again = TestHost::<Presetted>::new();
    let second: *const CFArray = again
        .get(kAudioUnitProperty_FactoryPresets, GLOBAL, 0)
        .expect("the presets");
    drop(again);
    for array in [array, second] {
        let array = NonNull::new(array.cast_mut()).expect("an array");
        // SAFETY: the property's copy rule hands the caller a reference,
        // which this takes and releases.
        let array = unsafe { CFRetained::from_raw(array) };
        let names: Vec<String> = (0..array.count())
            .map(|index| {
                // SAFETY: each value is a pointer to an `AUPreset` in storage
                // that lives for the process, after the instance closed.
                let preset = unsafe { &*array.value_at_index(index).cast::<AUPreset>() };
                // SAFETY: as above, for the preset's name.
                unsafe { &*preset.presetName }.to_string()
            })
            .collect();
        assert_eq!(names, ["Init", "Loud", "Quiet"]);
    }
}

/// A Program Change that the host sends loads its preset at the next tick,
/// which names it present and tells the host, but not that the state
/// changed, since the host sent it.
#[test]
fn a_program_change_loads_its_preset_and_names_it_present() {
    let unit = TestHost::<Changed>::new();
    assert_eq!(unit.initialize(), Ok(()));
    // Program 3, 2 on the wire: Quiet, by its place.
    assert_eq!(unit.midi([0xC0, 2, 0], 0), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    let _ = unit.told();
    unit.tick();
    assert_eq!(unit.parameter(GAIN), Ok(-12.0));
    assert_eq!(present(&unit), (2, "Quiet".to_owned()));
    let told = unit.told();
    assert!(told.contains(&Told::Property(kAudioUnitProperty_PresentPreset)));
    assert!(
        !told.contains(&Told::Property(kAudioUnitProperty_ClassInfo)),
        "{told:?}"
    );
}

/// The present preset that the host sets between a block with a Program
/// Change and the next tick is newer.
#[test]
fn a_present_preset_that_the_host_sets_after_a_program_change_stays() {
    let unit = TestHost::<Changed>::new();
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.midi([0xC0, 2, 0], 0), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(set_present(&unit, 1, "Loud"), Ok(()));
    unit.tick();
    assert_eq!(present(&unit), (1, "Loud".to_owned()));
}

/// An offline render runs ahead of the ticks, so its block loads the preset.
#[test]
fn a_program_change_in_an_offline_render_has_loaded_when_the_block_returns() {
    let unit = TestHost::<Changed>::new();
    assert_eq!(unit.initialize(), Ok(()));
    let offline = kAudioUnitProperty_OfflineRender;
    assert_eq!(unit.set(offline, GLOBAL, 0, &1_u32), Ok(()));
    assert_eq!(unit.midi([0xC0, 2, 0], 0), Ok(()));
    assert!(unit.render(64, 2).is_ok());
    assert_eq!(unit.parameter(GAIN), Ok(-12.0), "with no tick");
}
