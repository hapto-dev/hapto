//! The mistakes a typed declaration refuses while compiling, as doc tests.
//!
//! Each `compile_fail` example sits beside a twin with the mistake fixed,
//! which compiles: a `compile_fail` example passes on any error at all, so
//! the twin is what shows the error is the one meant.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// A range whose start is above its end.
///
/// ```compile_fail
/// const GAIN: hapto_params::FloatDecl =
///     hapto_params::FloatDecl::new("gain", "Gain", 12.0..=-60.0, 0.0).checked();
/// ```
///
/// ```
/// const GAIN: hapto_params::FloatDecl =
///     hapto_params::FloatDecl::new("gain", "Gain", -60.0..=12.0, 0.0).checked();
/// ```
struct RangeBackwards;

/// A default outside its range.
///
/// ```compile_fail
/// const GAIN: hapto_params::FloatDecl =
///     hapto_params::FloatDecl::new("gain", "Gain", -60.0..=12.0, 24.0).checked();
/// ```
///
/// ```
/// const GAIN: hapto_params::FloatDecl =
///     hapto_params::FloatDecl::new("gain", "Gain", -60.0..=12.0, 12.0).checked();
/// ```
struct DefaultOutside;

/// An empty key.
///
/// ```compile_fail
/// const ON: hapto_params::BoolDecl = hapto_params::BoolDecl::new("", "On", true).checked();
/// ```
///
/// ```
/// const ON: hapto_params::BoolDecl = hapto_params::BoolDecl::new("on", "On", true).checked();
/// ```
struct EmptyKey;

/// A key with a `/`.
///
/// ```compile_fail
/// const ON: hapto_params::BoolDecl = hapto_params::BoolDecl::new("fx/on", "On", true).checked();
/// ```
///
/// ```
/// const ON: hapto_params::BoolDecl = hapto_params::BoolDecl::new("fx.on", "On", true).checked();
/// ```
struct KeyWithSlash;

/// A key over 31 bytes.
///
/// ```compile_fail
/// const ON: hapto_params::BoolDecl =
///     hapto_params::BoolDecl::new("a_key_that_runs_to_thirty_two_by", "On", true).checked();
/// ```
///
/// ```
/// const ON: hapto_params::BoolDecl =
///     hapto_params::BoolDecl::new("a_key_that_runs_to_thirty_one_b", "On", true).checked();
/// ```
struct KeyTooLong;

/// A choice with one label.
///
/// ```compile_fail
/// # use hapto_params::{ChoiceDecl, Choices, Labels};
/// #[derive(Debug, Clone, Copy)]
/// struct Only;
///
/// impl Choices for Only {
///     const LABELS: Labels = Labels::new(&["Only"]);
///     fn from_index(_: usize) -> Self { Only }
///     fn index(self) -> usize { 0 }
/// }
///
/// const MODE: ChoiceDecl<Only> = ChoiceDecl::new("mode", "Mode", Only).checked();
/// ```
///
/// ```
/// # use hapto_params::{ChoiceDecl, Choices, Labels};
/// #[derive(Debug, Clone, Copy)]
/// struct Only;
///
/// impl Choices for Only {
///     const LABELS: Labels = Labels::new(&["Only", "Other"]);
///     fn from_index(_: usize) -> Self { Only }
///     fn index(self) -> usize { 0 }
/// }
///
/// const MODE: ChoiceDecl<Only> = ChoiceDecl::new("mode", "Mode", Only).checked();
/// ```
struct OneLabel;

/// A choice with one label, which a function returns.
///
/// ```compile_fail
/// # use hapto_params::{ChoiceDecl, Choices, Labels};
/// #[derive(Debug, Clone, Copy)]
/// struct Only;
///
/// impl Choices for Only {
///     const LABELS: Labels = Labels::from_fn(1, |index| format!("Label {index}"));
///     fn from_index(_: usize) -> Self { Only }
///     fn index(self) -> usize { 0 }
/// }
///
/// const MODE: ChoiceDecl<Only> = ChoiceDecl::new("mode", "Mode", Only).checked();
/// ```
///
/// ```
/// # use hapto_params::{ChoiceDecl, Choices, Labels};
/// #[derive(Debug, Clone, Copy)]
/// struct Only;
///
/// impl Choices for Only {
///     const LABELS: Labels = Labels::from_fn(2, |index| format!("Label {index}"));
///     fn from_index(_: usize) -> Self { Only }
///     fn index(self) -> usize { 0 }
/// }
///
/// const MODE: ChoiceDecl<Only> = ChoiceDecl::new("mode", "Mode", Only).checked();
/// ```
struct OneLabelFromAFunction;

/// A choice with two labels that differ only in case.
///
/// ```compile_fail
/// # use hapto_params::{ChoiceDecl, Choices, Labels};
/// #[derive(Debug, Clone, Copy)]
/// struct Fast;
///
/// impl Choices for Fast {
///     const LABELS: Labels = Labels::new(&["Fast", "FAST"]);
///     fn from_index(_: usize) -> Self { Fast }
///     fn index(self) -> usize { 0 }
/// }
///
/// const SPEED: ChoiceDecl<Fast> = ChoiceDecl::new("speed", "Speed", Fast).checked();
/// ```
///
/// ```
/// # use hapto_params::{ChoiceDecl, Choices, Labels};
/// #[derive(Debug, Clone, Copy)]
/// struct Fast;
///
/// impl Choices for Fast {
///     const LABELS: Labels = Labels::new(&["Fast", "Faster"]);
///     fn from_index(_: usize) -> Self { Fast }
///     fn index(self) -> usize { 0 }
/// }
///
/// const SPEED: ChoiceDecl<Fast> = ChoiceDecl::new("speed", "Speed", Fast).checked();
/// ```
struct LabelsDifferInCase;

/// A `Float` field given a `BoolDecl`.
///
/// ```compile_fail
/// use hapto_params::{BoolDecl, Declarer, Float, Params};
///
/// struct Gain {
///     gain: Float,
/// }
///
/// impl Params for Gain {
///     fn declare(p: &mut Declarer) -> Self {
///         Gain { gain: p.add(BoolDecl::new("gain", "Gain", false)) }
///     }
/// }
/// ```
///
/// ```
/// use hapto_params::{Declarer, Float, FloatDecl, Params};
///
/// struct Gain {
///     gain: Float,
/// }
///
/// impl Params for Gain {
///     fn declare(p: &mut Declarer) -> Self {
///         Gain { gain: p.add(FloatDecl::new("gain", "Gain", -60.0..=12.0, 0.0)) }
///     }
/// }
/// ```
struct FloatGivenBool;

/// A `Choice<A>` field given a `ChoiceDecl<B>`, though the two enums have
/// the same labels.
///
/// ```compile_fail
/// use hapto_params::{Choice, ChoiceDecl, Choices, Declarer, Labels, Params};
///
/// #[derive(Debug, Clone, Copy)]
/// enum A { One, Two }
/// #[derive(Debug, Clone, Copy)]
/// enum B { One, Two }
///
/// impl Choices for A {
///     const LABELS: Labels = Labels::new(&["One", "Two"]);
///     fn from_index(index: usize) -> Self { if index == 0 { A::One } else { A::Two } }
///     fn index(self) -> usize { self as usize }
/// }
///
/// impl Choices for B {
///     const LABELS: Labels = Labels::new(&["One", "Two"]);
///     fn from_index(index: usize) -> Self { if index == 0 { B::One } else { B::Two } }
///     fn index(self) -> usize { self as usize }
/// }
///
/// struct Pick {
///     pick: Choice<A>,
/// }
///
/// impl Params for Pick {
///     fn declare(p: &mut Declarer) -> Self {
///         Pick { pick: p.add(ChoiceDecl::new("pick", "Pick", B::One)) }
///     }
/// }
/// ```
///
/// ```
/// use hapto_params::{Choice, ChoiceDecl, Choices, Declarer, Labels, Params};
///
/// #[derive(Debug, Clone, Copy)]
/// enum A { One, Two }
/// #[derive(Debug, Clone, Copy)]
/// enum B { One, Two }
///
/// impl Choices for A {
///     const LABELS: Labels = Labels::new(&["One", "Two"]);
///     fn from_index(index: usize) -> Self { if index == 0 { A::One } else { A::Two } }
///     fn index(self) -> usize { self as usize }
/// }
///
/// impl Choices for B {
///     const LABELS: Labels = Labels::new(&["One", "Two"]);
///     fn from_index(index: usize) -> Self { if index == 0 { B::One } else { B::Two } }
///     fn index(self) -> usize { self as usize }
/// }
///
/// struct Pick {
///     pick: Choice<A>,
/// }
///
/// impl Params for Pick {
///     fn declare(p: &mut Declarer) -> Self {
///         Pick { pick: p.add(ChoiceDecl::new("pick", "Pick", A::One)) }
///     }
/// }
/// ```
struct ChoiceGivenOtherEnum;

/// `as_bypass` on a `FloatDecl`: only a bool can be the bypass.
///
/// ```compile_fail
/// const BYPASS: hapto_params::FloatDecl =
///     hapto_params::FloatDecl::new("bypass", "Bypass", 0.0..=1.0, 0.0).as_bypass();
/// ```
///
/// ```
/// const BYPASS: hapto_params::BoolDecl =
///     hapto_params::BoolDecl::new("bypass", "Bypass", false).as_bypass();
/// ```
struct BypassOnFloat;

/// `with_parse` on a `BoolDecl`: a bool's text is On and Off.
///
/// ```compile_fail,E0599
/// fn on(text: &str) -> Option<f32> {
///     (text == "yes").then_some(1.0)
/// }
///
/// const ON: hapto_params::BoolDecl =
///     hapto_params::BoolDecl::new("on", "On", false).with_parse(on);
/// ```
///
/// ```
/// fn on(text: &str) -> Option<f32> {
///     (text == "yes").then_some(1.0)
/// }
///
/// const ON: hapto_params::FloatDecl =
///     hapto_params::FloatDecl::new("on", "On", 0.0..=1.0, 0.0).with_parse(on);
/// ```
struct ParseOnBool;

/// `with_format` on a `ChoiceDecl`: a choice's text is its labels.
///
/// ```compile_fail,E0599
/// use hapto_params::{ChoiceDecl, Choices, Labels};
///
/// #[derive(Clone, Copy)]
/// enum Mode { Clean, Warm }
///
/// impl Choices for Mode {
///     const LABELS: Labels = Labels::new(&["Clean", "Warm"]);
///     fn from_index(index: usize) -> Self { if index == 0 { Mode::Clean } else { Mode::Warm } }
///     fn index(self) -> usize { self as usize }
/// }
///
/// const MODE: ChoiceDecl<Mode> =
///     ChoiceDecl::new("mode", "Mode", Mode::Clean).with_format(|index| format!("{index}"));
/// ```
///
/// ```
/// use hapto_params::{ChoiceDecl, Choices, Labels};
///
/// #[derive(Clone, Copy)]
/// enum Mode { Clean, Warm }
///
/// impl Choices for Mode {
///     const LABELS: Labels = Labels::new(&["Clean", "Warm"]);
///     fn from_index(index: usize) -> Self { if index == 0 { Mode::Clean } else { Mode::Warm } }
///     fn index(self) -> usize { self as usize }
/// }
///
/// const MODE: ChoiceDecl<Mode> = ChoiceDecl::new("mode", "Mode", Mode::Clean);
/// ```
struct FormatOnChoice;

/// A format that captures a value: a declaration holds a plain function,
/// which a closure is only when it captures nothing.
///
/// ```compile_fail,E0308
/// use hapto_params::{FloatDecl, text};
///
/// let floor = -60.0;
/// let gain = FloatDecl::new("gain", "Gain", -60.0..=12.0, 0.0)
///     .with_format(move |db| text::decibels(db, floor));
/// ```
///
/// ```
/// use hapto_params::{FloatDecl, text};
///
/// let gain = FloatDecl::new("gain", "Gain", -60.0..=12.0, 0.0)
///     .with_format(|db| text::decibels(db, -60.0));
/// ```
struct CapturingFormat;
