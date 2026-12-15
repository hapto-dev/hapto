//! The section that records the current preset, read from any shape and
//! written only when it has something to say, and the rules for a user
//! preset's file name.

use serde_json::json;

use super::files::{checked, same_name};
use super::{Mark, PresetRef};

#[test]
fn a_mark_writes_no_section_until_it_has_a_preset_or_a_program() {
    assert_eq!(Mark::default().section(), json!(null));
    let program = Mark {
        program: 3,
        ..Mark::default()
    };
    assert_eq!(program.section(), json!({"program": 3}));
    let current = Mark {
        current: Some(PresetRef::User("Pad".into())),
        modified: true,
        program: 0,
    };
    assert_eq!(
        current.section(),
        json!({"preset": {"user": "Pad"}, "modified": true})
    );
    assert_eq!(Mark::read(Some(&current.section())), current);
}

#[test]
fn a_section_of_the_wrong_shape_reads_as_its_defaults() {
    assert_eq!(Mark::read(None), Mark::default());
    assert_eq!(Mark::read(Some(&json!([1, 2]))), Mark::default());
    let odd = json!({"preset": {"other": "Pad"}, "modified": true, "program": -1});
    assert_eq!(
        Mark::read(Some(&odd)),
        Mark::default(),
        "no preset, so not modified"
    );
    let big = json!({"program": u64::from(u32::MAX) + 1});
    assert_eq!(Mark::read(Some(&big)).program, 0);
}

#[test]
fn a_name_is_a_file_name_on_every_system_or_refused() {
    for name in ["Pad", "Warm pad 2", "Café", "a.b", "-", "CONSOLE", "com10"] {
        assert!(checked(name).is_ok(), "{name:?}");
    }
    for name in [
        "",
        " a",
        "a ",
        ".a",
        "a.",
        "a:b",
        "a|b",
        "a\u{7}",
        "nul",
        "Lpt9.json",
        "AUX .x",
    ] {
        assert!(checked(name).is_err(), "{name:?}");
    }
    assert!(same_name("Pad", "pAD"));
    assert!(same_name("Ärger", "ärger"));
    assert!(!same_name("Pad", "Pads"));
}
