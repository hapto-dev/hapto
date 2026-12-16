//! Tests of the checks of a plugin's registered controllers. They cover a
//! controller alone and the list, which an exporter checks while compiling,
//! and the keys, which the engine checks as it builds an instance.

use std::sync::Arc;

use hapto_params::{Kind, ParamDecl, ParamSet};

use super::*;

// An exporter evaluates `check_info` while compiling, and a plugin's `INFO`
// calls `RegisteredController::new` there, so these panics fail the build,
// as the doc tests in `registered_refusals.rs` show for each kind of panic.

#[test]
#[should_panic(expected = "bank and index are each from 0 to 127")]
fn a_bank_past_127_is_refused() {
    let _ = RegisteredController::new(128, 0, "fine");
}

#[test]
#[should_panic(expected = "bank and index are each from 0 to 127")]
fn an_index_past_127_is_refused() {
    let _ = RegisteredController::new(0, 128, "fine");
}

#[test]
fn a_bank_or_an_index_of_127_beside_the_null_function_is_taken() {
    let last = [
        RegisteredController::new(127, 126, "fine"),
        RegisteredController::new(126, 127, "azimuth"),
    ];
    assert_eq!((last[0].bank(), last[0].index()), (127, 126));
    assert_eq!((last[1].bank(), last[1].index()), (126, 127));
}

#[test]
#[should_panic(expected = "MIDI 1.0's null function")]
fn the_null_function_is_refused() {
    let _ = RegisteredController::new(127, 127, "fine");
}

#[test]
#[should_panic(expected = "the MPE Profile's bipolar pressure and third dimension")]
fn mpe_s_bipolar_pressure_is_refused() {
    let _ = RegisteredController::new(0x20, 0x20, "pressure");
}

#[test]
#[should_panic(expected = "the MPE Profile's bipolar pressure and third dimension")]
fn mpe_s_third_dimension_is_refused() {
    let _ = RegisteredController::new(0x20, 0x21, "timbre");
}

#[test]
fn the_mpe_bank_s_other_indexes_are_taken() {
    let beside = [
        RegisteredController::new(0x20, 0x1F, "below"),
        RegisteredController::new(0x20, 0x22, "above"),
    ];
    assert_eq!(beside.map(|tied| tied.index()), [0x1F, 0x22]);
}

#[test]
#[should_panic(expected = "give the key that the parameter is declared under")]
fn a_registered_controller_without_a_key_is_refused() {
    let _ = RegisteredController::new(0, 1, "");
}

#[test]
fn a_registered_controller_keeps_its_bank_index_and_key() {
    let azimuth = RegisteredController::new(0x3D, 0, "azimuth");
    assert_eq!(
        (azimuth.bank(), azimuth.index(), azimuth.key()),
        (0x3D, 0, "azimuth")
    );
}

#[test]
#[should_panic(expected = "so set `midi_input`")]
fn registered_controllers_without_midi_input_are_refused() {
    check_registered(false, &[RegisteredController::new(0, 1, "fine")]);
}

#[test]
#[should_panic(expected = "the same registered controller twice")]
fn a_registered_controller_declared_twice_is_refused() {
    // The two are the last pair, side by side.
    let twice = [
        RegisteredController::new(0x3D, 0, "azimuth"),
        RegisteredController::new(0, 1, "fine"),
        RegisteredController::new(0, 1, "detune"),
    ];
    check_registered(true, &twice);
}

#[test]
#[should_panic(expected = "two registered controllers to one parameter")]
fn two_registered_controllers_tied_to_one_parameter_are_refused() {
    let shared = [
        RegisteredController::new(0, 1, "fine"),
        RegisteredController::new(0x3D, 1, "elevation"),
        RegisteredController::new(0x3D, 0, "fine"),
    ];
    check_registered(true, &shared);
}

#[test]
fn one_index_in_two_banks_and_keys_that_differ_in_any_byte_are_two() {
    let distinct = [
        RegisteredController::new(0, 1, "fine"),
        RegisteredController::new(0x3D, 1, "fine tuning"),
    ];
    check_registered(true, &distinct);
    // Keys of one length that differ only in their last byte.
    let last_byte = [
        RegisteredController::new(0, 1, "gain1"),
        RegisteredController::new(0x3D, 2, "gain2"),
    ];
    check_registered(true, &last_byte);
}

#[test]
fn a_plugin_that_takes_no_midi_may_declare_no_registered_controller() {
    check_registered(false, &[]);
}

/// A set with a fine tuning and an azimuth.
fn placed() -> Arc<ParamSet> {
    let cents = Kind::continuous(-100.0, 100.0, 0.0, None);
    let degrees = Kind::continuous(-180.0, 180.0, 0.0, None);
    ParamSet::from_decls([
        ParamDecl::new("fine", "Fine Tuning", cents, 0.0),
        ParamDecl::new("azimuth", "Azimuth", degrees, 0.0),
    ])
    .expect("declared")
}

#[test]
fn registered_controllers_tied_to_declared_keys_pass() {
    let tied = [
        RegisteredController::new(0, 1, "fine"),
        RegisteredController::new(0x3D, 0, "azimuth"),
    ];
    assert_eq!(check_keys(&tied, &placed()), Ok(()));
    assert_eq!(check_keys(&[], &placed()), Ok(()));
}

#[test]
fn a_registered_controller_tied_to_an_undeclared_key_is_refused_and_named() {
    let untied = [
        RegisteredController::new(0, 1, "fine"),
        RegisteredController::new(0x3D, 1, "elevation"),
    ];
    let refused = check_keys(&untied, &placed()).unwrap_err();
    assert_eq!(refused, Untied(vec![untied[1]]));
    assert_eq!(
        refused.to_string(),
        "no declared parameter has the key \"elevation\" (registered controller bank 0x3D, \
         index 0x01)"
    );
}

#[test]
fn every_undeclared_key_is_named_after_a_declared_one() {
    let untied = [
        RegisteredController::new(0x3D, 0, "azimuth"),
        RegisteredController::new(0x3D, 1, "elevation"),
        RegisteredController::new(0x3D, 2, "gain"),
        RegisteredController::new(0x3D, 3, "distance"),
    ];
    let refused = check_keys(&untied, &placed()).unwrap_err();
    assert_eq!(refused, Untied(untied[1..].to_vec()));
    assert_eq!(
        refused.to_string(),
        "no declared parameter has the key \"elevation\" (registered controller bank 0x3D, \
         index 0x01), \"gain\" (registered controller bank 0x3D, index 0x02) or \"distance\" \
         (registered controller bank 0x3D, index 0x03)"
    );
}
