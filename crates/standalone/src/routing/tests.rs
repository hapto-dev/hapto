//! Tests the app's MIDI routing without a device: the default filters, and
//! what a change in the list opens and closes.

use hapto_midi_devices::Direction;

use super::*;

#[test]
fn every_input_and_no_output_by_default() {
    let filters = Filters::default();
    assert!((filters.inputs)(&Device::for_tests(
        "Keys",
        Direction::Input
    )));
    assert!(!(filters.outputs)(&Device::for_tests(
        "Synth",
        Direction::Output
    )));
}

#[test]
fn a_change_opens_what_now_passes_and_closes_what_no_longer_does() {
    // Each listed device and whether the filter passes it.
    let listed = [("keys", true), ("pads", false), ("synth", true)];
    let open = ["pads", "gone"];
    let (to_open, to_close) = plan(&listed, &open);
    assert_eq!(to_open, ["keys", "synth"]);
    assert_eq!(
        to_close,
        ["pads", "gone"],
        "one the filter refuses, one the system no longer lists"
    );
    let (to_open, to_close) = plan(&listed, &["keys", "synth"]);
    assert!(to_open.is_empty() && to_close.is_empty(), "nothing to do");
}
