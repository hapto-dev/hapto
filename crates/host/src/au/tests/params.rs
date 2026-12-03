//! The parameters as the component publishes them, and the host's reads
//! and writes of them.

use hapto_params::{Kind, ParamDecl};
use objc2_audio_toolbox::{
    AudioUnitParameterInfo, AudioUnitParameterOptions, AudioUnitParameterUnit,
    kAudioUnitErr_InvalidParameter, kAudioUnitErr_InvalidParameterValue,
    kAudioUnitErr_InvalidProperty, kAudioUnitErr_InvalidPropertyValue, kAudioUnitErr_InvalidScope,
    kAudioUnitProperty_ParameterInfo, kAudioUnitProperty_ParameterList,
    kAudioUnitProperty_ParameterStringFromValue, kAudioUnitProperty_ParameterValueFromString,
    kAudioUnitProperty_ParameterValueStrings,
};
use objc2_core_foundation::{CFRetained, CFString};

use super::{Effect, GAIN, GLOBAL, INPUT, MODE, OUTPUT, Refused, TestHost, text_of};
use crate::au::params::{StringFromValue, ValueFromString, info};

#[test]
fn parameters_are_listed_in_declaration_order_with_their_ranges_and_units() {
    let unit = TestHost::<Effect>::new();
    let list = kAudioUnitProperty_ParameterList;
    assert_eq!(unit.info(list, GLOBAL, 0), Ok((8, false)));
    assert_eq!(unit.parameters(), [GAIN, MODE]);
    assert_eq!(unit.info(list, INPUT, 0), Ok((0, false)));
    let gain: AudioUnitParameterInfo = unit
        .get(kAudioUnitProperty_ParameterInfo, GLOBAL, GAIN)
        .expect("info");
    assert_eq!(
        (gain.minValue, gain.maxValue, gain.defaultValue, gain.unit),
        (-24.0, 24.0, 0.0, AudioUnitParameterUnit::Decibels)
    );
    assert_eq!(text_of(gain.cfNameString), "Gain");
    let mode: AudioUnitParameterInfo = unit
        .get(kAudioUnitProperty_ParameterInfo, GLOBAL, MODE)
        .expect("info");
    assert_eq!(text_of(mode.cfNameString), "Mode");
    assert_eq!(
        (mode.maxValue, mode.unit),
        (2.0, AudioUnitParameterUnit::Indexed)
    );
    assert_eq!(
        unit.info(kAudioUnitProperty_ParameterValueStrings, GLOBAL, GAIN),
        Err(Refused(kAudioUnitErr_InvalidProperty)),
        "a continuous parameter has no strings"
    );
    assert!(
        unit.info(kAudioUnitProperty_ParameterValueStrings, GLOBAL, MODE)
            .is_ok()
    );
    assert_eq!(unit.parameter(MODE), Ok(1.0));
    assert_eq!(unit.set_parameter(GAIN, -6.0), Ok(()));
    assert_eq!(unit.parameter(GAIN), Ok(-6.0), "read back at once");
}

/// Returns the component's text of parameter `id` at `value`, or at its
/// current value for none.
fn string_from(unit: &TestHost<Effect>, id: u32, value: Option<f32>) -> Result<String, Refused> {
    let request = StringFromValue {
        param: id,
        value: value.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
        string: std::ptr::null(),
    };
    let answer = unit.ask(kAudioUnitProperty_ParameterStringFromValue, request)?;
    Ok(text_of(answer.string))
}

/// Returns the value of parameter `id` that the component reads `text` as.
fn value_from(unit: &TestHost<Effect>, id: u32, text: &str) -> Result<f32, Refused> {
    let text = CFString::from_str(text);
    let request = ValueFromString {
        param: id,
        string: CFRetained::as_ptr(&text).as_ptr(),
        value: f32::NAN,
    };
    Ok(unit
        .ask(kAudioUnitProperty_ParameterValueFromString, request)?
        .value)
}

#[test]
fn a_parameter_s_text_shows_a_given_value_or_the_current_one_and_text_reads_back_as_a_value() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(string_from(&unit, GAIN, Some(1.5)), Ok("1.5".to_owned()));
    assert_eq!(unit.set_parameter(GAIN, -3.0), Ok(()));
    assert_eq!(string_from(&unit, GAIN, None), Ok("-3".to_owned()));
    assert_eq!(string_from(&unit, MODE, Some(2.0)), Ok("C".to_owned()));
    assert_eq!(
        string_from(&unit, 9_999, Some(0.0)),
        Err(Refused(kAudioUnitErr_InvalidParameter))
    );

    assert_eq!(value_from(&unit, GAIN, "-6.5 dB"), Ok(-6.5));
    assert_eq!(value_from(&unit, MODE, "b"), Ok(1.0));
    assert_eq!(
        value_from(&unit, GAIN, "loud"),
        Err(Refused(kAudioUnitErr_InvalidPropertyValue))
    );
    assert_eq!(unit.parameter(GAIN), Ok(-3.0), "a read changes nothing");
}

#[test]
fn a_host_reads_and_writes_parameters_in_the_global_scope_and_writes_only_finite_values() {
    let unit = TestHost::<Effect>::new();
    assert_eq!(unit.set_parameter(GAIN, 3.0), Ok(()));
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(
            unit.set_parameter(GAIN, value),
            Err(Refused(kAudioUnitErr_InvalidParameterValue)),
            "{value}"
        );
    }
    assert_eq!(unit.parameter(GAIN), Ok(3.0), "unchanged");
    assert_eq!(
        unit.set_parameter(9_999, 0.0),
        Err(Refused(kAudioUnitErr_InvalidParameter))
    );

    let mut value = 0.0;
    // SAFETY: an open instance, and a place for the value.
    let read = unsafe {
        objc2_audio_toolbox::AudioUnitGetParameter(
            unit.unit(),
            GAIN,
            OUTPUT,
            0,
            std::ptr::NonNull::from(&mut value),
        )
    };
    assert_eq!(read, kAudioUnitErr_InvalidScope, "the output scope");
    // SAFETY: an open instance.
    let written =
        unsafe { objc2_audio_toolbox::AudioUnitSetParameter(unit.unit(), GAIN, INPUT, 0, 1.0, 0) };
    assert_eq!(written, kAudioUnitErr_InvalidScope, "the input scope");
    assert_eq!(unit.parameter(GAIN), Ok(3.0));
}

/// Returns the display flags of the info of `decl`, and releases the info's
/// strings.
fn display_of(decl: &ParamDecl) -> AudioUnitParameterOptions {
    let info = info(decl);
    drop(text_of(info.cfNameString));
    let display = AudioUnitParameterOptions::Flag_DisplayLogarithmic
        | AudioUnitParameterOptions::Flag_DisplaySquareRoot
        | AudioUnitParameterOptions::Flag_DisplaySquared
        | AudioUnitParameterOptions::Flag_DisplayCubed
        | AudioUnitParameterOptions::Flag_DisplayCubeRoot;
    info.flags & display
}

#[test]
fn a_skewed_range_shows_on_the_display_curve_whose_middle_lies_nearest_its_own() {
    let skewed = |start, end, centre| {
        ParamDecl::new(
            "level",
            "Level",
            Kind::continuous(start, end, 0.0, centre),
            start,
        )
    };
    let curves = [
        (
            skewed(20.0, 20_000.0, Some(1_000.0)),
            AudioUnitParameterOptions::Flag_DisplayLogarithmic,
            "a frequency",
        ),
        (
            skewed(0.0, 100.0, Some(25.0)),
            AudioUnitParameterOptions::Flag_DisplaySquareRoot,
            "a quarter of the way",
        ),
        (
            skewed(0.0, 100.0, Some(12.5)),
            AudioUnitParameterOptions::Flag_DisplayCubeRoot,
            "an eighth of the way",
        ),
        (
            skewed(0.0, 100.0, Some(70.0)),
            AudioUnitParameterOptions::Flag_DisplaySquared,
            "the square root of a half of the way",
        ),
        (
            skewed(0.0, 100.0, Some(80.0)),
            AudioUnitParameterOptions::Flag_DisplayCubed,
            "the cube root of a half of the way",
        ),
        (
            skewed(0.0, 100.0, Some(50.0)),
            AudioUnitParameterOptions::empty(),
            "halfway, as a line",
        ),
        (
            skewed(0.0, 100.0, None),
            AudioUnitParameterOptions::empty(),
            "no skew",
        ),
        (
            ParamDecl::new("on", "On", Kind::Bool, 0.0),
            AudioUnitParameterOptions::empty(),
            "a switch",
        ),
    ];
    for (decl, curve, what) in curves {
        assert_eq!(display_of(&decl), curve, "{what}");
    }
}

#[test]
fn a_unit_that_audio_units_has_no_code_for_is_a_custom_unit_with_its_name() {
    let continuous = Kind::continuous(0.0, 10.0, 0.0, None);
    let units = [
        ("", AudioUnitParameterUnit::Generic),
        ("%", AudioUnitParameterUnit::Percent),
        ("s", AudioUnitParameterUnit::Seconds),
        ("ms", AudioUnitParameterUnit::Milliseconds),
        ("Hz", AudioUnitParameterUnit::Hertz),
        ("dB", AudioUnitParameterUnit::Decibels),
    ];
    for (name, unit) in units {
        let decl = ParamDecl::new("level", "Level", continuous, 0.0).with_unit(name);
        let info = info(&decl);
        drop(text_of(info.cfNameString));
        assert_eq!(
            (info.unit, info.unitName),
            (unit, std::ptr::null()),
            "{name}"
        );
    }
    let decl = ParamDecl::new("pitch", "Pitch", continuous, 0.0).with_unit("st");
    let info = info(&decl);
    drop(text_of(info.cfNameString));
    assert_eq!(info.unit, AudioUnitParameterUnit::CustomUnit);
    assert_eq!(text_of(info.unitName), "st", "the host shows the name");

    let switch = info_of(&ParamDecl::new("on", "On", Kind::Bool, 0.0));
    assert_eq!(switch.unit, AudioUnitParameterUnit::Boolean);
}

/// Returns the info of `decl`, with its strings released.
fn info_of(decl: &ParamDecl) -> AudioUnitParameterInfo {
    let info = info(decl);
    drop(text_of(info.cfNameString));
    if !info.unitName.is_null() {
        drop(text_of(info.unitName));
    }
    info
}

#[test]
fn the_c_name_holds_as_much_of_the_name_as_fits_before_its_nul() {
    const LONG: &str = "A parameter whose name is longer than the fifty-two bytes";
    let bytes = |name: &'static str| -> Vec<u8> {
        let info = info_of(&ParamDecl::new("key", name, Kind::Bool, 0.0));
        info.name.iter().map(|&byte| byte.cast_unsigned()).collect()
    };
    let long = bytes(LONG);
    assert_eq!(&long[..51], &LONG.as_bytes()[..51]);
    assert_eq!(long[51], 0, "a NUL at its end");
    assert_eq!(&bytes("Gain")[..5], b"Gain\0");
}
