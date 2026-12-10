//! Tests of the orchestral articulations that a receiver declares, by
//! classification and subclass.

use hapto_midi::{Articulations, Classification};

#[test]
fn a_classification_is_the_attribute_type_that_carries_it() {
    let named = [
        Classification::CORE,
        Classification::SHORTS,
        Classification::SAME_NOTE_TRILLS,
        Classification::INTERVALLIC_TRILLS,
        Classification::ADDITIONAL_COLOURS,
        Classification::GESTURES,
        Classification::RUNS,
        Classification::EFFECTS,
    ];
    let custom = (1..=6).map(Classification::custom);
    let kinds: Vec<u8> = named
        .into_iter()
        .chain(custom)
        .map(Classification::attribute_type)
        .collect();
    let expected: Vec<u8> = (0x10..=0x17).chain(0x1A..=0x1F).collect();
    assert_eq!(kinds, expected);
    for kind in 0..=u8::MAX {
        let found = Classification::from_attribute_type(kind);
        assert_eq!(found.is_some(), expected.contains(&kind), "type {kind:#x}");
        assert!(found.is_none_or(|found| found.attribute_type() == kind));
    }
}

#[test]
fn articulations_keep_each_subclass_s_variations_in_place_of_the_number_before() {
    let shorts = Classification::SHORTS;
    let articulations = Articulations::NONE
        .with(shorts, 0x2, 3)
        .with(shorts, 0xF, 16)
        .with(shorts, 0x2, 1)
        .with(Classification::custom(6), 0x0, 5);
    assert_eq!(articulations.variations(shorts, 0x2), 1);
    assert_eq!(articulations.variations(shorts, 0xF), 16);
    assert_eq!(articulations.variations(shorts, 0x10), 0);
    let mut expected = [0; 16];
    expected[0x2] = 1;
    expected[0xF] = 16;
    assert_eq!(articulations.subclasses(shorts), expected);
    assert_eq!(articulations.variations(Classification::custom(6), 0x0), 5);
    assert_eq!(articulations.subclasses(Classification::CORE), [0; 16]);
    assert_eq!(Articulations::default(), Articulations::NONE);
}

#[test]
fn each_classification_keeps_its_own_subclasses() {
    let all: Vec<Classification> = (0..=u8::MAX)
        .filter_map(Classification::from_attribute_type)
        .collect();
    let articulations = (1..).zip(&all).fold(
        Articulations::NONE,
        |articulations, (count, &classification)| articulations.with(classification, 0x0, count),
    );
    for (count, &classification) in (1..).zip(&all) {
        assert_eq!(
            articulations.variations(classification, 0x0),
            count,
            "{classification:?}"
        );
    }
}

#[test]
fn checked_with_returns_none_where_with_panics() {
    let core = Classification::CORE;
    let none = Articulations::NONE;
    assert_eq!(none.checked_with(core, 0x10, 1), None);
    assert_eq!(none.checked_with(core, 0x0, 17), None);
    assert_eq!(
        none.checked_with(core, 0xF, 16),
        Some(none.with(core, 0xF, 16))
    );
}

#[test]
#[should_panic(expected = "custom classifications are 1 to 6")]
fn a_custom_classification_past_6_is_refused() {
    let _ = Classification::custom(7);
}

#[test]
#[should_panic(expected = "custom classifications are 1 to 6")]
fn a_custom_classification_0_is_refused() {
    let _ = Classification::custom(0);
}

#[test]
#[should_panic(expected = "subclasses are 0x0 to 0xF")]
fn a_subclass_past_0xf_is_refused() {
    let _ = Articulations::NONE.with(Classification::CORE, 0x10, 1);
}

#[test]
#[should_panic(expected = "a subclass has 0 to 16 variations")]
fn more_than_16_variations_are_refused() {
    let _ = Articulations::NONE.with(Classification::CORE, 0x0, 17);
}
