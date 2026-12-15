//! Decibels as a gain factor.

/// Returns the gain factor for `db` decibels, which is `10^(db / 20)`.
///
/// 0 dB is a factor of 1, and [`f32::NEG_INFINITY`] is 0, so a range's lowest
/// value can stand for silence.
///
/// # Examples
///
/// ```
/// use hapto_audio::db_to_gain;
///
/// assert_eq!(db_to_gain(0.0), 1.0);
/// assert!((db_to_gain(-6.0) - 0.501).abs() < 0.001);
/// assert_eq!(db_to_gain(f32::NEG_INFINITY), 0.0);
/// ```
#[must_use]
pub fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}
