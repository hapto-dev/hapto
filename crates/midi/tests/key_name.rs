//! A key's name as a parameter's text: `key_name` writes what `Key` shows,
//! and `parse_key_name` reads it back, with flats, in any case.

use hapto_midi::{Key, key_name, parse_key_name};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

#[test]
fn every_key_s_name_reads_back_as_its_number() {
    for number in 0..=127_u8 {
        let key = Key::new(number).expect("a key");
        let name = key_name(f32::from(number));
        assert_eq!(name, key.to_string());
        assert_eq!(parse_key_name(&name), Some(f32::from(number)), "{name}");
        for case in [name.to_lowercase(), name.to_uppercase()] {
            assert_eq!(parse_key_name(&case), Some(f32::from(number)), "{case}");
        }
    }
}

#[test]
fn a_flat_names_the_key_below_and_a_sharp_the_key_above() {
    assert_eq!(parse_key_name("Db4"), parse_key_name("C#4"));
    assert_eq!(parse_key_name("D♭4"), Some(61.0));
    assert_eq!(parse_key_name("C♯4"), Some(61.0));
    assert_eq!(parse_key_name("Cb4"), Some(59.0));
    assert_eq!(parse_key_name("B#3"), Some(60.0));
    assert_eq!(parse_key_name("bb-1"), Some(10.0));
    // A capital B after the letter is a flat too, because an octave follows.
    assert_eq!(parse_key_name("DB4"), Some(61.0));
    assert_eq!(parse_key_name("EB4"), Some(63.0));
    assert_eq!(parse_key_name("BB3"), Some(58.0));
    assert_eq!(parse_key_name(" A4 "), Some(69.0));
}

#[test]
fn a_name_past_the_keys_or_other_text_reads_as_no_value() {
    for refused in [
        "Cb-1", "G#9", "C10", "H4", "C", "4C", "C#", "", "inf", "C4.5",
    ] {
        assert_eq!(parse_key_name(refused), None, "{refused:?}");
    }
    // A number reads as itself, and the write that takes it clamps it.
    assert_eq!(parse_key_name("60"), Some(60.0));
    assert_eq!(parse_key_name("200"), Some(200.0));
}

#[test]
fn a_number_rounds_to_its_key_and_one_that_no_key_has_shows_as_itself() {
    assert_eq!(key_name(59.6), "C4");
    assert_eq!(key_name(127.4), "G9");
    assert_eq!(key_name(127.6), "128");
    assert_eq!(key_name(-0.4), "C-1");
    assert_eq!(key_name(-1.0), "-1");
}

proptest! {
    // Integration tests have no lib.rs for proptest to sit a regressions
    // folder beside, so name the file.
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/key_name.proptest-regressions",
        ))),
        ..ProptestConfig::default()
    })]

    /// No text of up to 40 characters makes the parse panic.
    #[test]
    fn no_text_makes_the_parse_panic(typed in "(?s).{0,40}") {
        let _ = parse_key_name(&typed);
    }

    /// Every `f32` shows as a key's name or a number, without a panic.
    #[test]
    fn every_value_shows_without_a_panic(value in any::<u32>()) {
        let _ = key_name(f32::from_bits(value));
    }
}
