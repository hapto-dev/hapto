//! `#[derive(Params)]`: a derived struct declares what the same struct
//! written by hand declares, in the same order, and a struct may hold another
//! of either kind. `#[derive(Choices)]`: a derived enum maps as the same enum
//! written by hand does.

use hapto_params::{
    Bool, BoolDecl, Choice, ChoiceDecl, Choices, DeclError, Declarer, Float, FloatDecl, Kind,
    Labels, ParamDecl, ParamSet, Params, text,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Clean,
    Warm,
    Hot,
}

impl Choices for Mode {
    const LABELS: Labels = Labels::new(&["Clean", "Warm", "Hot"]);

    fn from_index(index: usize) -> Self {
        match index {
            0 => Mode::Clean,
            1 => Mode::Warm,
            _ => Mode::Hot,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// A constant as an argument, a key and a range alike.
const CUTOFF_KEY: &str = "cutoff";
const TOP: f32 = 20_000.0;

/// A type alias for a parameter type.
type Hertz = Float;

/// The first of two values, behind a call whose brackets hold a comma.
const fn first<A: Copy, B: Copy>(a: A, _: B) -> A {
    a
}

/// A gain's text, with its bottom as -inf.
fn gain_text(db: f32) -> String {
    text::decibels(db, -60.0)
}

/// Every option and the flag, each kind, an alias, constants and a nested
/// struct.
#[derive(Params)]
struct Derived {
    #[param(
        "gain", "Gain", -60.0..=12.0, first::<f32, f32>(-6.0, 0.0),
        step = 0.1, unit = "dB", format = gain_text,
    )]
    gain: Float,
    #[param(
        CUTOFF_KEY, "Cutoff", 20.0..=TOP, 1_000.0,
        skew_centre = 1_000.0, group = "Filter", learnable = false,
        format = text::hertz, parse = text::parse_hertz,
    )]
    cutoff: Hertz,
    #[param("on", "On", true, group = "Filter", learnable = false)]
    on: Bool,
    #[param("bypass", "Bypass", false, bypass)]
    bypass: Bool,
    #[param("mode", "Mode", Mode::Warm, group = "Drive", learnable = false)]
    mode: Choice<Mode>,
    band: DerivedBand,
}

#[derive(Params)]
struct DerivedBand {
    #[param("low.on", "On", true, group = "Bands/Low")]
    on: Bool,
}

/// `Derived`, written by hand.
struct ByHand {
    gain: Float,
    cutoff: Float,
    on: Bool,
    bypass: Bool,
    mode: Choice<Mode>,
    band: ByHandBand,
}

impl Params for ByHand {
    fn declare(p: &mut Declarer) -> Self {
        ByHand {
            gain: p.add(
                FloatDecl::new("gain", "Gain", -60.0..=12.0, -6.0)
                    .with_step(0.1)
                    .with_unit("dB")
                    .with_format(gain_text),
            ),
            cutoff: p.add(
                FloatDecl::new("cutoff", "Cutoff", 20.0..=20_000.0, 1_000.0)
                    .with_skew_centre(1_000.0)
                    .with_group("Filter")
                    .with_learnable(false)
                    .with_format(text::hertz)
                    .with_parse(text::parse_hertz),
            ),
            on: p.add(
                BoolDecl::new("on", "On", true)
                    .with_group("Filter")
                    .with_learnable(false),
            ),
            bypass: p.add(BoolDecl::new("bypass", "Bypass", false).as_bypass()),
            mode: p.add(
                ChoiceDecl::new("mode", "Mode", Mode::Warm)
                    .with_group("Drive")
                    .with_learnable(false),
            ),
            band: ByHandBand::declare(p),
        }
    }
}

struct ByHandBand {
    on: Bool,
}

impl Params for ByHandBand {
    fn declare(p: &mut Declarer) -> Self {
        ByHandBand {
            on: p.add(BoolDecl::new("low.on", "On", true).with_group("Bands/Low")),
        }
    }
}

/// Each declaration of `set`, in the order hosts list them.
fn decls(set: &ParamSet) -> Vec<ParamDecl> {
    set.ids().map(|id| *set.decl(id)).collect()
}

#[test]
fn a_derived_struct_declares_what_the_one_written_by_hand_declares() {
    let (derived_set, derived) = ParamSet::declare::<Derived>().expect("valid declarations");
    let (by_hand_set, by_hand) = ParamSet::declare::<ByHand>().expect("valid declarations");

    assert_eq!(decls(&derived_set), decls(&by_hand_set));
    assert_eq!(derived_set.len(), 6);
    assert_eq!(derived_set.bypass(), Some(derived.bypass.id()));
    assert_eq!(by_hand_set.bypass(), Some(by_hand.bypass.id()));
    // Learn can drive a parameter unless its declaration says otherwise.
    let learnable = |id| derived_set.decl(id).learnable;
    assert!(learnable(derived.gain.id()));
    assert!(!learnable(derived.cutoff.id()));
    assert!(!learnable(derived.on.id()));
    assert!(!learnable(derived.mode.id()));
    assert!(learnable(derived.bypass.id()));

    // Each field holds the parameter its own declaration made.
    let ids = |gain: &Float, cutoff: &Float, on: &Bool, mode: &Choice<Mode>, low: &Bool| {
        [gain.id(), cutoff.id(), on.id(), mode.id(), low.id()]
    };
    assert_eq!(
        ids(
            &derived.gain,
            &derived.cutoff,
            &derived.on,
            &derived.mode,
            &derived.band.on
        ),
        ids(
            &by_hand.gain,
            &by_hand.cutoff,
            &by_hand.on,
            &by_hand.mode,
            &by_hand.band.on
        ),
    );
    assert_eq!(derived.gain.get(), -6.0);
    assert_eq!(derived.cutoff.get(), 1_000.0);
    assert!(derived.on.get());
    assert_eq!(derived.mode.get(), Mode::Warm);
    // The format and the parse reach the declaration.
    let cutoff = derived_set.decl(derived.cutoff.id());
    assert_eq!(cutoff.format_real(12_000.0), "12.00 kHz");
    assert_eq!(cutoff.parse_real("1.5 kHz", 0.0), Some(1_500.0));
    assert_eq!(
        derived_set.decl(derived.gain.id()).format_real(-60.0),
        "-inf"
    );
}

#[test]
fn a_mark_takes_a_closure_that_captures_nothing_as_its_format() {
    #[derive(Params)]
    struct Fader {
        #[param(
            "fader", "Fader", -96.0..=6.0, 0.0,
            unit = "dB", format = |db| text::decibels(db, -96.0), parse = text::parse_decibels,
        )]
        fader: Float,
    }

    let (set, fader) = ParamSet::declare::<Fader>().expect("valid declarations");
    let decl = set.decl(fader.fader.id());
    assert_eq!(decl.format_real(-96.0), "-inf");
    assert_eq!(decl.format_real(-6.0), "-6.0");
    assert_eq!(decl.parse_real("-inf dB", 0.0), Some(-96.0));
}

/// A derived struct that holds one written by hand.
#[derive(Params)]
struct Mixed {
    #[param("out", "Output", -24.0..=24.0, 0.0)]
    out: Float,
    band: ByHandBand,
}

/// A struct written by hand that holds a derived one.
struct Outer {
    band: DerivedBand,
    out: Float,
}

impl Params for Outer {
    fn declare(p: &mut Declarer) -> Self {
        Outer {
            band: DerivedBand::declare(p),
            out: p.add(FloatDecl::new("out", "Output", -24.0..=24.0, 0.0)),
        }
    }
}

#[test]
fn a_derived_struct_and_one_written_by_hand_hold_each_other() {
    let (mixed_set, mixed) = ParamSet::declare::<Mixed>().expect("valid declarations");
    let (outer_set, outer) = ParamSet::declare::<Outer>().expect("valid declarations");

    assert_eq!(decls(&mixed_set), decls(&outer_set));
    assert_eq!(mixed.out.id(), outer.out.id());
    assert_eq!(mixed.band.on.id(), outer.band.on.id());
}

/// A key that `DerivedBand` has too: only the whole set shows it.
#[derive(Params)]
#[expect(dead_code, reason = "declared only to be refused")]
struct Clash {
    #[param("low.on", "On again", false)]
    again: Bool,
    band: DerivedBand,
}

#[test]
fn a_key_two_structs_share_is_refused_when_the_set_is_built() {
    let refused = ParamSet::declare::<Clash>().map(|_| ()).unwrap_err();
    assert_eq!(refused, DeclError::DuplicateKey("low.on"));
}

#[derive(Params)]
struct Nothing {}

#[test]
fn a_struct_of_no_fields_declares_an_empty_set() {
    let (set, Nothing {}) = ParamSet::declare::<Nothing>().expect("valid declarations");
    assert_eq!(set.len(), 0);
}

/// `Mode`, derived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Choices)]
enum DerivedMode {
    Clean,
    Warm,
    Hot,
}

#[test]
fn a_derived_enum_maps_as_its_twin_written_by_hand() {
    assert_eq!(DerivedMode::LABELS, Mode::LABELS);
    let pairs = [
        (DerivedMode::Clean, Mode::Clean),
        (DerivedMode::Warm, Mode::Warm),
        (DerivedMode::Hot, Mode::Hot),
    ];
    for (derived, by_hand) in pairs {
        assert_eq!(derived.index(), by_hand.index());
    }
    for index in [0, 1, 2, 3, usize::MAX] {
        assert_eq!(
            DerivedMode::from_index(index).index(),
            Mode::from_index(index).index(),
            "{index}"
        );
    }
    assert_eq!(DerivedMode::from_index(usize::MAX), DerivedMode::Hot);
}

#[derive(Debug, Clone, Copy, PartialEq, Choices)]
enum Slope {
    #[choice("12 dB/oct")]
    Gentle,
    Steep,
}

#[derive(Params)]
struct Filter {
    #[param("slope", "Slope", Slope::Gentle)]
    slope: Choice<Slope>,
}

#[test]
fn a_mark_gives_a_variant_s_label_and_a_variant_without_one_shows_its_name() {
    assert_eq!(Slope::LABELS, Labels::new(&["12 dB/oct", "Steep"]));
    let (set, filter) = ParamSet::declare::<Filter>().expect("valid declarations");
    assert_eq!(
        set.decl(filter.slope.id()).kind,
        Kind::choice(&["12 dB/oct", "Steep"])
    );
}

#[test]
fn written_discriminants_that_are_the_positions_compile_and_map() {
    #[derive(Debug, Clone, Copy, PartialEq, Choices)]
    #[repr(u8)]
    enum Numbered {
        Off = 0,
        Low = 1,
        High = 2,
    }

    let all = [Numbered::Off, Numbered::Low, Numbered::High];
    for (position, value) in all.into_iter().enumerate() {
        assert_eq!(value.index(), position);
        assert_eq!(value as usize, position);
        assert_eq!(Numbered::from_index(position), value);
    }
}
