//! Tests of the rules that a plugin's registered controllers keep: those of
//! a controller alone, those of the list, which an exporter checks while
//! compiling, and the keys, which the engine checks as it builds an
//! instance.

use std::sync::Arc;

use hapto_params::{Kind, ParamDecl, ParamSet};

use super::*;

// An exporter evaluates `check_info` while compiling, and a plugin's info
// builds its controllers there, so these panics fail the build, as the doc
// tests in `registered_refusals.rs` show.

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
        RegisteredController::new(0, 2, "coarse"),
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
        RegisteredController::new(0, 2, "coarse"),
        RegisteredController::new(0x3D, 0, "fine"),
    ];
    check_registered(true, &shared);
}

#[test]
fn one_index_in_two_banks_and_two_keys_that_share_a_start_are_two() {
    let distinct = [
        RegisteredController::new(0, 1, "fine"),
        RegisteredController::new(0x3D, 1, "fine tuning"),
    ];
    check_registered(true, &distinct);
}

#[test]
fn a_plugin_that_takes_no_midi_may_declare_no_registered_controller() {
    check_registered(false, &[]);
}

/// A set with a fine and a coarse tuning.
fn tuning() -> Arc<ParamSet> {
    let cents = Kind::continuous(-100.0, 100.0, 0.0, None);
    let semitones = Kind::continuous(-64.0, 63.0, 1.0, None);
    ParamSet::from_decls([
        ParamDecl::new("fine", "Fine Tuning", cents, 0.0),
        ParamDecl::new("coarse", "Coarse Tuning", semitones, 0.0),
    ])
    .expect("declared")
}

#[test]
fn registered_controllers_tied_to_declared_keys_pass() {
    let tied = [
        RegisteredController::new(0, 1, "fine"),
        RegisteredController::new(0, 2, "coarse"),
    ];
    assert_eq!(check_keys(&tied, &tuning()), Ok(()));
    assert_eq!(check_keys(&[], &tuning()), Ok(()));
}

#[test]
fn a_registered_controller_tied_to_an_undeclared_key_is_refused_and_named() {
    let untied = [
        RegisteredController::new(0, 1, "fine"),
        RegisteredController::new(0x3D, 0, "azimuth"),
    ];
    let refused = check_keys(&untied, &tuning()).unwrap_err();
    assert_eq!(refused, Untied(untied[1]));
    assert_eq!(
        refused.to_string(),
        "registered controller 61:0 is tied to key \"azimuth\", which no declared parameter has"
    );
}
