//! A parameter's own text: a declaration's format and parse in place of
//! Hapto's, what they are given, what the builder refuses, and the pairs in
//! `hapto_params::text`.

use std::cell::Cell;

use hapto_params::{
    DeclError, Declarer, Float, FloatDecl, Kind, ParamDecl, ParamSet, Params, text,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

fn stepped(start: f32, end: f32, interval: f32) -> Kind {
    Kind::continuous(start, end, interval, None)
}

/// A note's name for a key's number, written here so the test needs no
/// other crate.
fn note(number: f32) -> String {
    format!("key {number}")
}

/// Reads "key 60" as 60.
fn parse_note(text: &str) -> Option<f32> {
    text.strip_prefix("key ")?.parse().ok()
}

#[test]
fn a_format_and_a_parse_take_the_place_of_hapto_s_own_text() {
    let decl = ParamDecl::new("key", "Key", stepped(0.0, 127.0, 1.0), 60.0)
        .with_format(note)
        .with_parse(parse_note);
    assert_eq!(decl.format_real(60.0), "key 60");
    assert_eq!(decl.parse_real("key 61", 0.0), Some(61.0));
    // Hapto's own reading of a number is gone with it.
    assert_eq!(decl.parse_real("61", 0.0), None);
}

thread_local! {
    static GIVEN: Cell<f32> = const { Cell::new(f32::NAN) };
}

/// Keeps the value it was given, for the test to read.
fn keep(value: f32) -> String {
    GIVEN.with(|given| given.set(value));
    String::new()
}

fn given(decl: &ParamDecl, value: f32) -> f32 {
    let _ = decl.format_real(value);
    GIVEN.with(Cell::get)
}

#[test]
fn a_format_is_given_the_value_snapped_and_the_start_for_one_that_is_not_finite() {
    let decl = ParamDecl::new("p", "P", stepped(-10.0, 10.0, 0.5), 0.0).with_format(keep);
    assert_eq!(given(&decl, 1.3), 1.5, "snapped to the step");
    assert_eq!(given(&decl, 99.0), 10.0, "clamped to the range");
    assert_eq!(given(&decl, f32::NAN), -10.0);
    assert_eq!(given(&decl, f32::NEG_INFINITY), -10.0);
}

thread_local! {
    static READ: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// Keeps the text it was given, which a test leaks to keep.
fn keep_text(text: &str) -> Option<f32> {
    READ.with(|read| read.set(Some(String::leak(text.to_owned()))));
    Some(0.0)
}

#[test]
fn a_parse_reads_the_text_trimmed_and_without_the_unit() {
    let decl = ParamDecl::new("p", "P", stepped(0.0, 4.0, 0.0), 1.0)
        .with_unit("beats")
        .with_parse(keep_text);
    for typed in ["  1/4 beats ", "1/4beats", "1/4 BEATS", "1/4"] {
        let _ = decl.parse_real(typed, 0.0);
        assert_eq!(READ.with(Cell::get), Some("1/4"), "{typed:?}");
    }
}

#[test]
fn the_unit_is_removed_only_where_no_letter_comes_before_it() {
    // Unit "s": "250 ms" ends in "s", but inside the word "ms", so the parse
    // gets it whole.
    let seconds = ParamDecl::new("p", "P", stepped(0.0, 10.0, 0.0), 1.0)
        .with_unit("s")
        .with_parse(keep_text);
    for (typed, read) in [
        ("250 ms", "250 ms"),
        ("2 s", "2"),
        ("2S", "2"),
        ("2 bars", "2 bars"),
    ] {
        let _ = seconds.parse_real(typed, 0.0);
        assert_eq!(READ.with(Cell::get), Some(read), "{typed:?}");
    }
    // Hapto's own reading removes it the same way.
    let plain = ParamDecl::new("p", "P", stepped(0.0, 10.0, 0.0), 1.0).with_unit("s");
    assert_eq!(plain.parse_real("2 S", 0.0), Some(2.0));
    assert_eq!(plain.parse_real("250 ms", 0.0), None);
    let milliseconds = ParamDecl::new("p", "P", stepped(0.0, 100.0, 0.0), 1.0).with_unit("ms");
    assert_eq!(milliseconds.parse_real("10 MS", 0.0), Some(10.0));
    let gain = ParamDecl::new("p", "P", stepped(-60.0, 12.0, 0.1), 0.0)
        .with_unit("dB")
        .with_parse(text::parse_decibels);
    assert_eq!(gain.parse_real("-6 DB", 0.0), Some(-6.0));
}

#[test]
fn an_infinity_from_a_parse_reads_as_its_end_and_nan_as_no_value() {
    fn reads(text: &str) -> Option<f32> {
        match text {
            "top" => Some(f32::INFINITY),
            "bottom" => Some(f32::NEG_INFINITY),
            "nothing" => Some(f32::NAN),
            "far" => Some(1_000.0),
            _ => None,
        }
    }
    let decl = ParamDecl::new("p", "P", stepped(-60.0, 12.0, 0.1), 0.0).with_parse(reads);
    assert_eq!(decl.parse_real("top", 0.0), Some(12.0));
    assert_eq!(decl.parse_real("bottom", 0.0), Some(-60.0));
    assert_eq!(decl.parse_real("nothing", 0.0), None);
    assert_eq!(decl.parse_real("other", 0.0), None);
    // Outside the range but finite: as Hapto's own reading, the write snaps.
    assert_eq!(decl.parse_real("far", 0.0), Some(1_000.0));
    assert_eq!(decl.edit_value(1_000.0), Some(12.0));
}

#[test]
fn a_format_without_a_parse_leaves_hapto_s_reading_which_refuses_its_text() {
    let decl = ParamDecl::new("freq", "Frequency", stepped(20.0, 20_000.0, 1.0), 1_000.0)
        .with_format(text::hertz);
    assert_eq!(decl.format_real(12_000.0), "12.00 kHz");
    // Hapto reads a number in hertz, and refuses the format's own text
    // rather than reading it as 12 Hz.
    assert_eq!(decl.parse_real("12000", 0.0), Some(12_000.0));
    assert_eq!(decl.parse_real("12.00 kHz", 0.0), None);
}

#[test]
fn a_parse_without_a_format_leaves_hapto_s_text() {
    let decl = ParamDecl::new("freq", "Frequency", stepped(20.0, 20_000.0, 1.0), 1_000.0)
        .with_unit("Hz")
        .with_parse(text::parse_hertz);
    assert_eq!(decl.format_real(12_000.0), "12000");
    // The parse gets "12 k", without the unit.
    assert_eq!(decl.parse_real("12 kHz", 0.0), Some(12_000.0));
    assert_eq!(decl.parse_real("12000 Hz", 0.0), Some(12_000.0));
}

#[test]
fn a_bool_or_a_choice_with_a_format_or_a_parse_is_refused() {
    let on = ParamDecl::new("on", "On", Kind::Bool, 0.0).with_format(note);
    assert_eq!(
        ParamSet::from_decls([on]).map(|_| ()),
        Err(DeclError::TextNotContinuous("on"))
    );
    let mode =
        ParamDecl::new("mode", "Mode", Kind::Choice(&["A", "B"]), 0.0).with_parse(parse_note);
    let refused = ParamSet::from_decls([mode]).map(|_| ()).unwrap_err();
    assert_eq!(refused, DeclError::TextNotContinuous("mode"));
    assert_eq!(
        refused.to_string(),
        "parameter \"mode\" is a bool or a choice, so it can't have a format or a parse"
    );

    // A table declared through a struct is refused the same way.
    struct Table;
    impl Params for Table {
        fn declare(p: &mut Declarer) -> Self {
            p.extend([ParamDecl::new("on", "On", Kind::Bool, 0.0).with_parse(parse_note)]);
            Table
        }
    }
    assert_eq!(
        ParamSet::declare::<Table>().map(|_| ()).unwrap_err(),
        DeclError::TextNotContinuous("on")
    );
}

/// Writes the value with " %" after it, as a unit would, but only at the
/// top, 100.
fn percent_at_the_top(value: f32) -> String {
    if value >= 100.0 {
        format!("{value} %")
    } else {
        format!("{value}")
    }
}

/// "Off" at the bottom, and the value elsewhere.
fn off_or_value(value: f32) -> String {
    if value <= 0.0 {
        "Off".to_owned()
    } else {
        format!("{value}")
    }
}

/// A count of bars, which ends in "s" inside a word.
fn bars(value: f32) -> String {
    format!("{value} bars")
}

#[test]
fn a_unit_that_the_format_already_writes_is_refused() {
    let hertz = ParamDecl::new("freq", "Frequency", stepped(20.0, 20_000.0, 1.0), 1_000.0)
        .with_unit("Hz")
        .with_format(text::hertz);
    let refused = ParamSet::from_decls([hertz]).map(|_| ()).unwrap_err();
    assert_eq!(refused, DeclError::UnitInText("freq"));
    assert_eq!(
        refused.to_string(),
        "parameter \"freq\" has a unit, and its format's text already ends with it"
    );
    // At one of the values checked alone, here the end.
    let mix = ParamDecl::new("mix", "Mix", stepped(0.0, 100.0, 1.0), 50.0)
        .with_unit("%")
        .with_format(percent_at_the_top);
    assert_eq!(
        ParamSet::from_decls([mix]).map(|_| ()),
        Err(DeclError::UnitInText("mix"))
    );

    // After a prefix of one letter too, so a range that shows only kilohertz
    // is refused as one that shows hertz is.
    let high = ParamDecl::new("high", "High", stepped(1_000.0, 9_000.0, 1.0), 3_000.0)
        .with_unit("Hz")
        .with_format(text::hertz);
    assert_eq!(
        ParamSet::from_decls([high]).map(|_| ()),
        Err(DeclError::UnitInText("high"))
    );

    // Each of these writes the number alone, or a unit of its own inside a
    // word, so its declaration is accepted.
    const FLOOR: f32 = -60.0;
    let accepted = [
        ParamDecl::new("gain", "Gain", stepped(FLOOR, 12.0, 0.1), 0.0)
            .with_unit("dB")
            .with_format(|db| text::decibels(db, FLOOR)),
        ParamDecl::new("length", "Length", stepped(1.0, 8.0, 1.0), 1.0)
            .with_unit("s")
            .with_format(bars),
        ParamDecl::new("amount", "Amount", stepped(0.0, 100.0, 1.0), 50.0)
            .with_unit("%")
            .with_format(note),
        ParamDecl::new("freq", "Frequency", stepped(20.0, 20_000.0, 1.0), 1_000.0)
            .with_format(text::hertz),
    ];
    assert!(ParamSet::from_decls(accepted).is_ok());
    // A word before the unit is not seen, so such a format declares no unit.
    let blind = ParamDecl::new("tone", "Tone", stepped(0.0, 100.0, 1.0), 50.0)
        .with_unit("%")
        .with_format(off_or_value);
    assert!(ParamSet::from_decls([blind]).is_ok());
}

#[test]
fn a_typed_float_whose_format_writes_its_unit_is_refused_in_a_set_and_at_run_time() {
    struct Filter;
    impl Params for Filter {
        fn declare(p: &mut Declarer) -> Self {
            p.add(
                FloatDecl::new("freq", "Frequency", 20.0..=20_000.0, 1_000.0)
                    .with_unit("Hz")
                    .with_format(text::hertz),
            );
            Filter
        }
    }
    assert_eq!(
        ParamSet::declare::<Filter>().map(|_| ()).unwrap_err(),
        DeclError::UnitInText("freq")
    );
    let (set, ()) = ParamSet::declare::<()>().expect("an empty set");
    let decl = FloatDecl::new("freq", "Frequency", 20.0..=20_000.0, 1_000.0)
        .with_unit("Hz")
        .with_format(text::hertz);
    hapto_testkit::contract::expect_contract_panic("its format's text already ends", || {
        drop(Declarer::run_time_one(&set, Box::new(|_| None), decl));
    });
}

#[test]
fn a_float_s_format_and_parse_reach_its_set_s_declaration() {
    struct Filter {
        cutoff: Float,
    }
    impl Params for Filter {
        fn declare(p: &mut Declarer) -> Self {
            Filter {
                cutoff: p.add(
                    FloatDecl::new("cutoff", "Cutoff", 20.0..=20_000.0, 1_000.0)
                        .with_format(text::hertz)
                        .with_parse(text::parse_hertz)
                        .checked(),
                ),
            }
        }
    }
    let (set, filter) = ParamSet::declare::<Filter>().expect("valid declarations");
    let decl = set.decl(filter.cutoff.id());
    assert_eq!(decl.unit, "");
    assert_eq!(decl.format_real(1_000.0), "1.00 kHz");
    assert_eq!(decl.parse_real("2k", 0.0), Some(2_000.0));
}

#[test]
fn a_float_made_at_run_time_keeps_its_format_and_parse() {
    let (set, ()) = ParamSet::declare::<()>().expect("an empty set");
    let decl = FloatDecl::new("cutoff", "Cutoff", 20.0..=20_000.0, 1_000.0)
        .with_format(text::hertz)
        .with_parse(text::parse_hertz);
    let (cutoff, made) = Declarer::run_time_one(&set, Box::new(|_| None), decl);
    let [made] = &made[..] else {
        panic!("one parameter made");
    };
    assert_eq!(made.listed(), None, "in no set");
    assert_eq!(made.decl().format_real(cutoff.get()), "1.00 kHz");
    assert_eq!(made.decl().parse_real("2k", 0.0), Some(2_000.0));
}

#[test]
fn declarations_are_equal_with_the_same_functions_and_unequal_with_others() {
    let plain = FloatDecl::new("f", "F", 20.0..=20_000.0, 1_000.0);
    let hertz = plain.with_format(text::hertz);
    assert_eq!(hertz, plain.with_format(text::hertz));
    assert_ne!(hertz, plain);
    assert_ne!(hertz, plain.with_format(text::milliseconds));
    assert_ne!(
        hertz.with_parse(text::parse_hertz),
        hertz.with_parse(text::parse_milliseconds)
    );

    let decl = ParamDecl::new("f", "F", stepped(20.0, 20_000.0, 0.0), 1_000.0);
    assert_eq!(decl.with_format(text::hertz), decl.with_format(text::hertz));
    assert_ne!(decl.with_format(text::hertz), decl);
    assert_ne!(decl.with_parse(text::parse_hertz), decl);
}

#[cfg(debug_assertions)]
#[test]
fn text_is_never_made_or_read_on_the_audio_thread() {
    let decl = ParamDecl::new("freq", "Frequency", stepped(20.0, 20_000.0, 1.0), 1_000.0)
        .with_format(text::hertz)
        .with_parse(text::parse_hertz);
    let plain = ParamDecl::new("gain", "Gain", stepped(-60.0, 12.0, 0.1), 0.0);
    let _audio = hapto_params::audio_thread::enter();
    for decl in [decl, plain] {
        hapto_testkit::contract::expect_contract_panic(
            "ParamDecl::format_real must not run on the audio thread",
            || drop(decl.format_real(0.0)),
        );
        hapto_testkit::contract::expect_contract_panic(
            "ParamDecl::parse_real must not run on the audio thread",
            || {
                let _ = decl.parse_real("1", 0.0);
            },
        );
    }
}

#[test]
fn hertz_switches_to_kilohertz_where_it_would_round_to_a_thousand() {
    for (hz, shown) in [
        (0.0, "0 Hz"),
        (0.5, "0.5 Hz"),
        (0.25, "0.25 Hz"),
        (9.994, "9.99 Hz"),
        (9.996, "10 Hz"),
        (16.4, "16.4 Hz"),
        (75.0, "75 Hz"),
        (99.96, "100 Hz"),
        (440.0, "440 Hz"),
        (999.4, "999 Hz"),
        (999.5, "1.00 kHz"),
        (1_500.0, "1.50 kHz"),
        (12_000.0, "12.00 kHz"),
        (20_000.0, "20.00 kHz"),
        (-0.001, "0 Hz"),
        (-0.5, "-0.5 Hz"),
        (-75.0, "-75 Hz"),
        (-1_500.0, "-1.50 kHz"),
    ] {
        assert_eq!(text::hertz(hz), shown, "{hz}");
    }
    assert_eq!(text::milliseconds(-2_000.0), "-2.00 s");
    assert_eq!(text::milliseconds(10.0), "10 ms");
}

#[test]
fn each_parse_reads_back_what_its_format_writes() {
    let points = [
        0.5_f32, 16.0, 75.0, 440.0, 1_000.0, 1_500.0, 12_000.0, 16_000.0,
    ];
    for value in points {
        let read = text::parse_hertz(&text::hertz(value)).expect("its own text");
        assert!(
            (read - value).abs() <= value * 0.005,
            "{value} read as {read}"
        );
        let read = text::parse_milliseconds(&text::milliseconds(value)).expect("its own text");
        assert!(
            (read - value).abs() <= value * 0.005,
            "{value} read as {read}"
        );
    }
    for db in [-59.9_f32, -6.0, 0.0, 12.0] {
        let read = text::parse_decibels(&text::decibels(db, -60.0)).expect("its own text");
        assert!((read - db).abs() < 0.051, "{db} read as {read}");
    }
    assert_eq!(
        text::parse_decibels(&text::decibels(-60.0, -60.0)),
        Some(f32::NEG_INFINITY)
    );
}

#[test]
fn the_parses_take_their_units_in_any_case_and_refuse_other_text() {
    assert_eq!(text::parse_hertz("1.5KHZ"), Some(1_500.0));
    assert_eq!(text::parse_hertz(" 2 K "), Some(2_000.0));
    assert_eq!(text::parse_hertz("50 HZ"), Some(50.0));
    for refused in ["", "k", "Hz", "1.5 MHz", "inf", "NaN", "fast"] {
        assert_eq!(text::parse_hertz(refused), None, "{refused:?}");
    }
    assert_eq!(text::parse_milliseconds("2S"), Some(2_000.0));
    assert_eq!(text::parse_milliseconds("12.5 MS"), Some(12.5));
    assert_eq!(text::parse_milliseconds("ms"), None);
    for minus_infinity in ["-inf", "-INF dB", "-infinity", "-∞", " -inf db "] {
        assert_eq!(
            text::parse_decibels(minus_infinity),
            Some(f32::NEG_INFINITY),
            "{minus_infinity:?}"
        );
    }
    for refused in ["inf", "+inf", "NaN", "dB", "loud"] {
        assert_eq!(text::parse_decibels(refused), None, "{refused:?}");
    }
    assert_eq!(text::parse_decibels("3dB"), Some(3.0));
}

#[test]
fn decibels_shows_minus_infinity_at_or_below_the_floor_and_no_sign_on_zero() {
    assert_eq!(text::decibels(-60.0, -60.0), "-inf");
    assert_eq!(text::decibels(-70.0, -60.0), "-inf");
    assert_eq!(text::decibels(-59.96, -60.0), "-60.0");
    assert_eq!(text::decibels(-0.01, -60.0), "0.0");
    assert_eq!(text::decibels(6.04, -60.0), "6.0");
}

/// Half the last place that `text::hertz` or `text::milliseconds` shows
/// `value` with, in the value's own units, and a little more for the
/// `f32`s.
fn resolution(value: f32) -> f32 {
    let magnitude = value.abs();
    let half_place = if magnitude >= 999.5 {
        5.0
    } else if magnitude >= 99.95 {
        0.5
    } else if magnitude >= 9.995 {
        0.05
    } else {
        0.005
    };
    half_place + magnitude * 1e-6
}

/// A declaration of each kind of text: Hapto's own with a unit, a format
/// and a parse with and without a unit, a bool and a choice.
fn every_kind() -> [ParamDecl; 6] {
    [
        ParamDecl::new("a", "A", stepped(-60.0, 12.0, 0.1), 0.0).with_unit("dB"),
        ParamDecl::new("b", "B", stepped(0.0, 1.0, 0.0), 0.0).with_unit("s"),
        ParamDecl::new("c", "C", stepped(20.0, 20_000.0, 1.0), 1_000.0)
            .with_format(text::hertz)
            .with_parse(text::parse_hertz),
        ParamDecl::new("d", "D", stepped(-60.0, 12.0, 0.1), 0.0)
            .with_unit("dB")
            .with_format(|db| text::decibels(db, -60.0))
            .with_parse(text::parse_decibels),
        ParamDecl::new("e", "E", Kind::Bool, 0.0),
        ParamDecl::new("f", "F", Kind::Choice(&["Low", "High"]), 0.0),
    ]
}

proptest! {
    // Integration tests have no lib.rs for proptest to sit a regressions
    // folder beside, so name the file.
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/text.proptest-regressions",
        ))),
        ..ProptestConfig::default()
    })]

    /// Hertz and milliseconds read back within the last place they show.
    #[test]
    fn hertz_and_milliseconds_read_back_within_their_resolution(
        value in -30_000.0_f32..30_000.0,
    ) {
        let shown = [text::hertz(value), text::milliseconds(value)];
        let read = [
            text::parse_hertz(&shown[0]),
            text::parse_milliseconds(&shown[1]),
        ];
        for (shown, read) in shown.iter().zip(read) {
            prop_assert!(
                read.is_some_and(|read| (read - value).abs() <= resolution(value)),
                "{value} shows as {shown:?} and reads as {read:?}"
            );
        }
    }

    /// Decibels read back within a twentieth above any floor, and as minus
    /// infinity at or below it.
    #[test]
    fn decibels_read_back_within_a_twentieth_or_as_minus_infinity(
        db in -200.0_f32..200.0,
        floor in -200.0_f32..200.0,
    ) {
        let shown = text::decibels(db, floor);
        let read = text::parse_decibels(&shown).expect("its own text");
        if db <= floor {
            prop_assert_eq!(read, f32::NEG_INFINITY);
        } else {
            prop_assert!(
                (read - db).abs() <= 0.05 + db.abs() * 1e-6,
                "{db} shows as {shown:?} and reads as {read}"
            );
        }
    }

    /// No text of up to 40 characters makes a parse panic.
    #[test]
    fn no_text_makes_a_parse_panic(typed in "(?s).{0,40}") {
        let _ = text::parse_hertz(&typed);
        let _ = text::parse_milliseconds(&typed);
        let _ = text::parse_decibels(&typed);
        for decl in every_kind() {
            let _ = decl.parse_real(&typed, 0.0);
        }
    }

    /// Every `f32` formats without a panic, whatever the floor.
    #[test]
    fn every_value_formats(value in any::<u32>(), floor in any::<u32>()) {
        let (value, floor) = (f32::from_bits(value), f32::from_bits(floor));
        let _ = text::hertz(value);
        let _ = text::milliseconds(value);
        let _ = text::decibels(value, floor);
        for decl in every_kind() {
            let _ = decl.format_real(value);
        }
    }
}
