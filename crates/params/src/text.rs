//! Formats and parses for a parameter's own text, in pairs, for
//! [`FloatDecl::with_format`](crate::FloatDecl::with_format) and
//! [`with_parse`](crate::FloatDecl::with_parse).
//!
//! Each format is named for the unit that its parameter holds, and it
//! switches to a larger unit where the value needs one, so [`milliseconds`]
//! writes "1.50 s". Each parse reads what its format writes, and a plain
//! number in the parameter's own units. A format whose unit changes with the
//! value, such as [`hertz`], writes the unit itself, so its parameter is
//! declared with no unit. [`decibels`] writes only the number, so its
//! parameter is declared with the unit "dB". `hapto_midi::key_name` and
//! `parse_key_name` show and read a key's name, for a parameter whose value
//! is a key's number.
//!
//! # Examples
//!
//! ```
//! use hapto_params::{Declarer, Float, FloatDecl, ParamSet, Params, text};
//!
//! struct Delay {
//!     time: Float,
//! }
//!
//! impl Params for Delay {
//!     fn declare(p: &mut Declarer) -> Self {
//!         Delay {
//!             time: p.add(
//!                 FloatDecl::new("time", "Time", 1.0..=4_000.0, 250.0)
//!                     .with_skew_centre(250.0)
//!                     .with_format(text::milliseconds)
//!                     .with_parse(text::parse_milliseconds),
//!             ),
//!         }
//!     }
//! }
//!
//! let (set, delay) = ParamSet::declare::<Delay>()?;
//! let time = set.decl(delay.time.id());
//! assert_eq!(time.format_real(250.0), "250 ms");
//! assert_eq!(time.format_real(1_500.0), "1.50 s");
//! assert_eq!(time.parse_real("1.2 s", 250.0), Some(1_200.0));
//! # Ok::<(), hapto_params::DeclError>(())
//! ```

use crate::meta::{trim_zeros, unsigned_zero};

/// Returns `hz` in hertz below 1 kHz, with up to two decimals below 10 Hz,
/// up to one below 100 Hz and none from there, and in kilohertz with two
/// decimals from 1 kHz.
///
/// Below 1 kHz trailing zeros are trimmed, so a whole number of hertz shows
/// none. Its text has the unit, so its parameter is declared with none.
/// [`parse_hertz`] reads it back.
///
/// # Examples
///
/// ```
/// use hapto_params::text::hertz;
///
/// assert_eq!(hertz(12_000.0), "12.00 kHz");
/// assert_eq!(hertz(440.0), "440 Hz");
/// assert_eq!(hertz(75.0), "75 Hz");
/// assert_eq!(hertz(75.5), "75.5 Hz");
/// assert_eq!(hertz(0.25), "0.25 Hz");
/// assert_eq!(hertz(999.7), "1.00 kHz"); // what 1000 Hz would round to
/// ```
pub fn hertz(hz: f32) -> String {
    scaled(hz, "Hz", "kHz")
}

/// Returns the hertz that `text` names: a number, then "Hz", "kHz" or "k" in
/// any case, or nothing for hertz. `None` for other text, and for a number
/// that isn't finite.
///
/// A number alone is hertz, even while the value shows in kilohertz.
///
/// # Examples
///
/// ```
/// use hapto_params::text::parse_hertz;
///
/// assert_eq!(parse_hertz("12.00 kHz"), Some(12_000.0));
/// assert_eq!(parse_hertz("1.5k"), Some(1_500.0));
/// assert_eq!(parse_hertz("440 hz"), Some(440.0));
/// assert_eq!(parse_hertz("440"), Some(440.0));
/// assert_eq!(parse_hertz("loud"), None);
/// ```
pub fn parse_hertz(text: &str) -> Option<f32> {
    parse_scaled(text, &[("khz", 1_000.0), ("hz", 1.0), ("k", 1_000.0)])
}

/// Returns `ms` in milliseconds below 1 s, with up to two decimals below
/// 10 ms, up to one below 100 ms and none from there, and in seconds with two
/// decimals from 1 s.
///
/// Below 1 s trailing zeros are trimmed, so a whole number of milliseconds
/// shows none. Its text has the unit, so its parameter is declared with none.
/// [`parse_milliseconds`] reads it back.
///
/// # Examples
///
/// ```
/// use hapto_params::text::milliseconds;
///
/// assert_eq!(milliseconds(250.0), "250 ms");
/// assert_eq!(milliseconds(12.5), "12.5 ms");
/// assert_eq!(milliseconds(1_500.0), "1.50 s");
/// ```
pub fn milliseconds(ms: f32) -> String {
    scaled(ms, "ms", "s")
}

/// Returns the milliseconds that `text` names: a number, then "ms" or "s" in
/// any case, or nothing for milliseconds. `None` for other text, and for a
/// number that isn't finite.
///
/// A number alone is milliseconds, even while the value shows in seconds.
///
/// # Examples
///
/// ```
/// use hapto_params::text::parse_milliseconds;
///
/// assert_eq!(parse_milliseconds("1.50 s"), Some(1_500.0));
/// assert_eq!(parse_milliseconds("250ms"), Some(250.0));
/// assert_eq!(parse_milliseconds("250"), Some(250.0));
/// assert_eq!(parse_milliseconds("soon"), None);
/// ```
pub fn parse_milliseconds(text: &str) -> Option<f32> {
    parse_scaled(text, &[("ms", 1.0), ("s", 1_000.0)])
}

/// Returns `db` with one decimal, or "-inf" at or below `floor`, the gain
/// where the plugin mutes.
///
/// Its text has no unit, so its parameter is declared with the unit "dB". A
/// format is given the value alone, so a closure that captures nothing passes
/// the floor, and the declaration stays a `const`. [`parse_decibels`] reads
/// it back.
///
/// # Examples
///
/// ```
/// use hapto_params::{FloatDecl, text};
///
/// assert_eq!(text::decibels(-6.0, -60.0), "-6.0");
/// assert_eq!(text::decibels(-60.0, -60.0), "-inf");
///
/// // The gain where the plugin mutes, which the range starts at too.
/// const FLOOR: f32 = -60.0;
///
/// const GAIN: FloatDecl = FloatDecl::new("gain", "Gain", FLOOR..=12.0, 0.0)
///     .with_unit("dB")
///     .with_format(|db| text::decibels(db, FLOOR))
///     .with_parse(text::parse_decibels)
///     .checked();
/// ```
pub fn decibels(db: f32, floor: f32) -> String {
    if db <= floor {
        return "-inf".to_owned();
    }
    unsigned_zero(format!("{db:.1}"))
}

/// Returns the decibels that `text` names: a number, then "dB" in any case
/// or nothing. "-inf", "-infinity" and "-∞" read as negative infinity, which
/// a parameter reads as the bottom of its range. `None` for other text, and
/// for positive infinity or NaN.
///
/// # Examples
///
/// ```
/// use hapto_params::text::parse_decibels;
///
/// assert_eq!(parse_decibels("-6.0 dB"), Some(-6.0));
/// assert_eq!(parse_decibels("-INF"), Some(f32::NEG_INFINITY));
/// assert_eq!(parse_decibels("loud"), None);
/// ```
pub fn parse_decibels(text: &str) -> Option<f32> {
    let text = text.trim();
    let number = strip_unit(text, "db").unwrap_or(text).trim();
    if number == "-∞" {
        return Some(f32::NEG_INFINITY);
    }
    number
        .parse::<f32>()
        .ok()
        .filter(|db| db.is_finite() || *db == f32::NEG_INFINITY)
}

/// `value` in `small` units below a thousand of them, with up to two, one
/// and no decimals from 1, 10 and 100 of them and trailing zeros trimmed,
/// and in `large` units, a thousand of them each, with two decimals from
/// there.
fn scaled(value: f32, small: &str, large: &str) -> String {
    // Each band starts where the band below would round up into it.
    let magnitude = value.abs();
    if magnitude >= 999.5 {
        let large_value = value / 1_000.0;
        let number = unsigned_zero(format!("{large_value:.2}"));
        return format!("{number} {large}");
    }
    let decimals = if magnitude >= 99.95 {
        0
    } else if magnitude >= 9.995 {
        1
    } else {
        2
    };
    let number = unsigned_zero(trim_zeros(format!("{value:.decimals$}")));
    format!("{number} {small}")
}

/// The number in `text` times the factor of the first of `units` that ends
/// it, as [`strip_unit`] reads it, or the number itself when none does.
fn parse_scaled(text: &str, units: &[(&str, f32)]) -> Option<f32> {
    let text = text.trim();
    let (number, factor) = units
        .iter()
        .find_map(|&(unit, factor)| Some((strip_unit(text, unit)?, factor)))
        .unwrap_or((text, 1.0));
    let value = number.trim().parse::<f32>().ok()? * factor;
    value.is_finite().then_some(value)
}

/// `text` without `unit` at its end, compared in any ASCII case. `None` when
/// it doesn't end in `unit`, when the character before the unit is a letter,
/// as "ms" ends in "s", and for an empty unit.
pub(crate) fn strip_unit<'a>(text: &'a str, unit: &str) -> Option<&'a str> {
    if unit.is_empty() {
        return None;
    }
    let cut = text.len().checked_sub(unit.len())?;
    let (rest, end) = (text.get(..cut)?, text.get(cut..)?);
    let in_a_word = rest.chars().next_back().is_some_and(char::is_alphabetic);
    (end.eq_ignore_ascii_case(unit) && !in_a_word).then_some(rest)
}

/// Whether `text` ends in `unit`, in any ASCII case, with at most one letter
/// right before it. So "12.00 kHz" ends in "Hz", and "2 bars" doesn't end in
/// "s".
pub(crate) fn ends_with_unit(text: &str, unit: &str) -> bool {
    if unit.is_empty() {
        return false;
    }
    let Some(cut) = text.len().checked_sub(unit.len()) else {
        return false;
    };
    let (Some(rest), Some(end)) = (text.get(..cut), text.get(cut..)) else {
        return false;
    };
    let mut before = rest.chars().rev();
    let in_a_word = before.next().is_some_and(char::is_alphabetic)
        && before.next().is_some_and(char::is_alphabetic);
    end.eq_ignore_ascii_case(unit) && !in_a_word
}
