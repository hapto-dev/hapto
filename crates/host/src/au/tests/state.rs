//! The class info that a host saves and restores, the present preset, and
//! how the component tells the host that its state changed.

use std::cell::RefCell;
use std::rc::Rc;

use hapto_params::Value;
use objc2_audio_toolbox::{
    AUPreset, kAudioUnitErr_InvalidPropertyValue, kAudioUnitProperty_ClassInfo,
    kAudioUnitProperty_PresentPreset,
};
use objc2_core_foundation::{CFData, CFNumber, CFRetained, CFString};

use super::{Effect, GAIN, GLOBAL, MODE, Player, Refused, Table, TestHost, Told, seen, text_of};
use crate::au::code;
use crate::au::test_host::{class_info_of, put};
use crate::{Parts, Plugin, PluginInfo, ProcessSetup};

#[test]
fn the_class_info_restores_the_state_it_was_read_with() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.set_parameter(GAIN, 2.0), Ok(()));
    let info = unit.class_info().expect("state");
    assert_eq!(unit.set_parameter(GAIN, 0.0), Ok(()));
    assert_eq!(unit.restore(&info), Ok(()));
    assert_eq!(unit.parameter(GAIN), Ok(2.0));

    let other = class_info_of::<Effect>();
    put(
        &other,
        "subtype",
        &CFNumber::new_i32(code(*b"else").cast_signed()),
    );
    assert_eq!(
        unit.restore(&other),
        Err(Refused(kAudioUnitErr_InvalidPropertyValue)),
        "another component's state"
    );
    assert_eq!(unit.parameter(GAIN), Ok(2.0));
}

#[test]
fn a_class_info_of_version_0_or_1_restores_and_one_of_another_version_is_refused() {
    let unit = TestHost::<Effect>::new();
    let block = |gain: f32| {
        assert_eq!(unit.set_parameter(GAIN, gain), Ok(()));
        CFData::from_bytes(&unit.save().expect("saved"))
    };
    for (version, gain, restored) in [
        (1, 3.0, Ok(())),
        (2, 4.0, Err(Refused(kAudioUnitErr_InvalidPropertyValue))),
        (-1, 5.0, Err(Refused(kAudioUnitErr_InvalidPropertyValue))),
    ] {
        let info = class_info_of::<Effect>();
        put(&info, "hapto-state", &block(gain));
        put(&info, "version", &CFNumber::new_i32(version));
        assert_eq!(unit.set_parameter(GAIN, 0.0), Ok(()));
        assert_eq!(unit.restore(&info), restored, "version {version}");
        let expected = if restored.is_ok() { gain } else { 0.0 };
        assert_eq!(unit.parameter(GAIN), Ok(expected), "version {version}");
    }
}

/// The parameters' values in the layout of Apple's base classes. It holds
/// the global scope's element 0 and its count, then each parameter's id and
/// value, all big endian.
fn parameter_data(values: &[(u32, f32)]) -> Vec<u8> {
    let count = u32::try_from(values.len()).expect("few");
    [0, 0, count]
        .into_iter()
        .chain(values.iter().flat_map(|&(id, value)| [id, value.to_bits()]))
        .flat_map(u32::to_be_bytes)
        .collect()
}

/// Returns the present preset's number and name.
fn present_preset<P: Plugin>(unit: &TestHost<P>) -> (i32, String) {
    let preset: AUPreset = unit
        .get(kAudioUnitProperty_PresentPreset, GLOBAL, 0)
        .expect("a preset");
    (preset.presetNumber, text_of(preset.presetName))
}

#[test]
fn a_class_info_without_hapto_s_block_restores_the_parameter_data_as_an_untitled_preset() {
    let unit = TestHost::<Effect>::new();
    let info = class_info_of::<Effect>();
    let data = parameter_data(&[(GAIN, 4.5), (MODE, 2.0), (9_999, 1.0)]);
    put(&info, "data", &CFData::from_bytes(&data));
    assert_eq!(unit.restore(&info), Ok(()));
    assert_eq!(
        (unit.parameter(GAIN), unit.parameter(MODE)),
        (Ok(4.5), Ok(2.0))
    );
    assert_eq!(present_preset(&unit), (-1, "Untitled".to_owned()));
}

#[test]
fn a_class_info_restore_prefers_hapto_s_block_then_juce_s_then_the_parameter_data() {
    let unit = TestHost::<Effect>::new();
    let block = |gain: f32| {
        assert_eq!(unit.set_parameter(GAIN, gain), Ok(()));
        CFData::from_bytes(&unit.save().expect("saved"))
    };
    let (hapto, juce) = (block(1.0), block(2.0));
    assert_eq!(unit.set_parameter(GAIN, 0.0), Ok(()));

    let info = class_info_of::<Effect>();
    put(
        &info,
        "data",
        &CFData::from_bytes(&parameter_data(&[(GAIN, 3.0)])),
    );
    put(&info, "jucePluginState", &juce);
    put(&info, "name", &CFString::from_static_str("Drums"));
    assert_eq!(unit.restore(&info), Ok(()));
    assert_eq!(unit.parameter(GAIN), Ok(2.0), "JUCE's block");
    assert_eq!(present_preset(&unit), (-1, "Drums".to_owned()));

    put(&info, "hapto-state", &hapto);
    assert_eq!(unit.restore(&info), Ok(()));
    assert_eq!(unit.parameter(GAIN), Ok(1.0), "Hapto's block");
}

#[test]
fn the_present_preset_is_a_name_the_host_sets_and_a_factory_preset_is_refused() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(present_preset(&unit), (-1, "Untitled".to_owned()));
    let name = CFString::from_static_str("Mine");
    let preset = |number| AUPreset {
        presetNumber: number,
        presetName: CFRetained::as_ptr(&name).as_ptr(),
    };
    let property = kAudioUnitProperty_PresentPreset;
    assert_eq!(unit.set(property, GLOBAL, 0, &preset(-1)), Ok(()));
    assert_eq!(unit.told(), [Told::Property(property)]);
    assert_eq!(present_preset(&unit), (-1, "Mine".to_owned()));
    let saved = unit
        .class_info()
        .expect("state")
        .get(&CFString::from_static_str("name"))
        .expect("a name");
    assert_eq!(
        saved.downcast::<CFString>().expect("text").to_string(),
        "Mine",
        "the class info carries it"
    );

    assert_eq!(
        unit.set(property, GLOBAL, 0, &preset(0)),
        Err(Refused(kAudioUnitErr_InvalidPropertyValue)),
        "the component has no factory presets"
    );
    assert_eq!(present_preset(&unit), (-1, "Mine".to_owned()));
}

/// What [`Gesturing`] hands the test, which reaches in between ticks, as
/// an editor's code would.
struct Kit {
    parts: Rc<Parts>,
    /// A value that the host doesn't list, saved under `label`.
    label: Value<String>,
}

thread_local! {
    static KIT: RefCell<Option<Kit>> = const { RefCell::new(None) };
}

fn kit<R>(f: impl FnOnce(&Kit) -> R) -> R {
    KIT.with(|kit| f(kit.borrow().as_ref().expect("a plugin was made")))
}

/// An effect that keeps its parts, with a saved value that the host
/// doesn't list.
struct Gesturing {
    parts: Rc<Parts>,
}

impl Plugin for Gesturing {
    const INFO: PluginInfo = PluginInfo {
        name: "Gesturing",
        id: "dev.hapto.au.gesturing",
        ..Effect::INFO
    };
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, mut parts: Parts) -> Self {
        seen(|seen| *seen = super::Seen::default());
        let label = parts
            .saved_value("label", String::from("Untitled"))
            .expect("a free key");
        let parts = Rc::new(parts);
        KIT.set(Some(Kit {
            parts: Rc::clone(&parts),
            label,
        }));
        Gesturing { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// Splits what the host's listeners heard into the parameter events and the
/// properties.
fn split(told: Vec<Told>) -> (Vec<Told>, Vec<u32>) {
    let mut properties = Vec::new();
    let events = told
        .into_iter()
        .filter(|told| match told {
            Told::Property(id) => {
                properties.push(*id);
                false
            }
            _ => true,
        })
        .collect();
    (events, properties)
}

/// Returns `told` in an order of its own, for a comparison that ignores
/// the order.
fn sorted(mut told: Vec<Told>) -> Vec<Told> {
    told.sort_by_key(|told| format!("{told:?}"));
    told
}

#[test]
fn a_change_of_state_during_the_plugin_s_own_gestures_is_announced_as_the_last_one_ends() {
    let unit = TestHost::<Gesturing>::new();
    unit.tick();
    assert_eq!(unit.told(), [], "a new instance tells nothing");
    let id = |key| kit(|kit| kit.parts.set().id(key).expect("declared"));
    let (gain, mode) = (id("gain"), id("mode"));
    let gain_drag = kit(|kit| kit.parts.ui().begin(gain));
    let mode_drag = kit(|kit| kit.parts.ui().begin(mode));
    assert!(gain_drag.write(3.0) && mode_drag.write(2.0));
    kit(|kit| kit.label.set(String::from("Drums")));
    unit.tick();
    let (events, properties) = split(unit.told());
    let opened = [
        Told::Begin(GAIN),
        Told::Value(GAIN),
        Told::Begin(MODE),
        Told::Value(MODE),
    ];
    assert_eq!(sorted(events), sorted(opened.to_vec()));
    assert_eq!(
        properties,
        Vec::<u32>::new(),
        "the change of state waits while a gesture is open"
    );

    drop(gain_drag);
    unit.tick();
    assert_eq!(
        split(unit.told()),
        (vec![Told::End(GAIN)], vec![]),
        "one gesture is still open"
    );

    drop(mode_drag);
    unit.tick();
    // The property listeners are called during the tick and the event
    // listener later, on the run loop, so the two are compared apart.
    assert_eq!(
        split(unit.told()),
        (
            vec![Told::End(MODE)],
            vec![
                kAudioUnitProperty_ClassInfo,
                kAudioUnitProperty_PresentPreset
            ]
        ),
        "announced as the last gesture ends, to the class info's listeners and the preset's"
    );
    unit.tick();
    assert_eq!(unit.told(), [], "once");
}
