//! Tests the app's MIDI routing without a device: what a change in the
//! list opens and closes.

use super::*;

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
