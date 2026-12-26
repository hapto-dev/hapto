//! A smoother's moves: each arrives after its time at any sample rate and
//! never passes its target, the first target and a snap are jumps, and a
//! value that is not finite is never taken.

use hapto_audio::Smoother;

/// Steps `smoother` `frames` times and returns the values.
fn steps(smoother: &mut Smoother, frames: usize) -> Vec<f32> {
    (0..frames).map(|_| smoother.step()).collect()
}

/// A linear smoother at 1.0, moving to 2.0 over 10 ms.
fn linear_from_one(sample_rate: f64) -> Smoother {
    let mut smoother = Smoother::linear(0.010, sample_rate);
    smoother.set(1.0);
    smoother.set(2.0);
    smoother
}

#[test]
fn a_linear_move_arrives_after_its_time_at_any_sample_rate() {
    for (sample_rate, frames) in [(44_100.0, 441), (48_000.0, 480), (96_000.0, 960)] {
        let mut smoother = linear_from_one(sample_rate);
        let ramp = steps(&mut smoother, frames - 1);
        assert!(!smoother.is_settled(), "{sample_rate}: one frame early");
        assert!(ramp.iter().all(|value| (1.0..2.0).contains(value)));
        assert_eq!(smoother.step(), 2.0, "{sample_rate}");
        assert!(smoother.is_settled(), "{sample_rate}");
        assert_eq!(smoother.step(), 2.0, "it stays at its target");
    }
}

#[test]
fn a_linear_move_adds_the_same_amount_each_frame() {
    let mut smoother = linear_from_one(48_000.0);
    let ramp = steps(&mut smoother, 480);
    let amount = 1.0 / 480.0;
    assert!((ramp[0] - (1.0 + amount)).abs() < 1e-6, "{}", ramp[0]);
    assert!((ramp[239] - 1.5).abs() < 1e-4, "{}", ramp[239]);
    // The last frame lands on the target, so it also takes up the rounding
    // of the frames before it.
    for pair in ramp.windows(2) {
        assert!((pair[1] - pair[0] - amount).abs() < 1e-4, "{pair:?}");
    }
}

#[test]
fn a_small_move_in_a_large_value_takes_its_whole_time() {
    // A delay's time in frames. Each step is less than such a value can hold.
    for (from, to) in [
        (18_000.0_f32, 17_995.5_f32),
        (72_000.0, 71_940.05),
        (288_000.0, 288_480.8),
    ] {
        let mut smoother = Smoother::linear(0.1, 192_000.0);
        smoother.set(from);
        smoother.set(to);
        let ramp = steps(&mut smoother, 19_200);
        let amount = (to - from) / 19_200.0;
        let largest = ramp
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max);
        // One step, and the rounding of the two values that it's between.
        assert!(
            largest <= amount.abs() + 2.0 * from * f32::EPSILON,
            "{from} to {to}: a step of {largest}"
        );
        assert_eq!(ramp.last(), Some(&to));
    }
}

#[test]
fn an_exponential_move_that_rounding_brings_to_its_target_early_stays_there() {
    // Over so many frames, the rounding of each of these ratios carries the
    // value past its target.
    for (from, to) in [(2.0_f32, 1.0_f32), (1.0, 0.5), (0.9, 1.0), (0.3, 1.0)] {
        let mut smoother = Smoother::exponential(1.0, 192_000.0);
        smoother.set(from);
        smoother.set(to);
        let ramp = steps(&mut smoother, 192_000);
        let (low, high) = (from.min(to), from.max(to));
        assert!(
            ramp.iter().all(|value| (low..=high).contains(value)),
            "{from} to {to}"
        );
    }
}

#[test]
fn an_exponential_move_multiplies_by_the_same_ratio_and_never_passes_its_target() {
    for (from, to) in [(0.25_f32, 4.0_f32), (4.0, 0.25)] {
        let mut smoother = Smoother::exponential(0.010, 48_000.0);
        smoother.set(from);
        smoother.set(to);
        let ramp = steps(&mut smoother, 480);
        let ratio = (to / from).powf(1.0 / 480.0);
        assert!((ramp[0] / from - ratio).abs() < 1e-5, "{}", ramp[0]);
        // Halfway in time is the geometric middle, 1.0, not 2.125.
        assert!((ramp[239] - 1.0).abs() < 1e-2, "{}", ramp[239]);
        let (low, high) = (from.min(to), from.max(to));
        assert!(ramp.iter().all(|value| (low..=high).contains(value)));
        assert_eq!(ramp[479], to);
        assert!(smoother.is_settled());
    }
}

#[test]
fn an_exponential_move_to_or_from_zero_is_a_straight_line() {
    let mut smoother = Smoother::exponential(0.010, 48_000.0);
    smoother.set(1.0);
    smoother.set(0.0);
    let down = steps(&mut smoother, 480);
    assert!((down[239] - 0.5).abs() < 1e-3, "{}", down[239]);
    assert!(down.iter().all(|value| (0.0..=1.0).contains(value)));
    assert_eq!(down[479], 0.0);

    smoother.set(1.0);
    let up = steps(&mut smoother, 480);
    assert!((up[239] - 0.5).abs() < 1e-3, "{}", up[239]);
    assert_eq!(up[479], 1.0);
}

#[test]
fn the_first_target_and_a_snap_are_jumps() {
    let mut smoother = Smoother::linear(0.010, 48_000.0);
    assert!(smoother.is_settled());
    smoother.set(0.5);
    assert!(smoother.is_settled());
    assert_eq!(smoother.step(), 0.5);

    smoother.set(1.0);
    assert!(!smoother.is_settled());
    smoother.snap(0.25);
    assert!(smoother.is_settled());
    assert_eq!(smoother.step(), 0.25);
}

#[test]
fn a_value_that_is_not_finite_is_dropped() {
    let mut smoother = Smoother::linear(0.010, 48_000.0);
    smoother.set(f32::NAN);
    smoother.set(0.5);
    assert_eq!(smoother.step(), 0.5, "the NaN was not the first target");

    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        smoother.set(bad);
        assert!(smoother.is_settled(), "{bad} started no move");
        smoother.snap(bad);
        assert_eq!(smoother.step(), 0.5, "{bad}");
    }
}

#[test]
fn a_new_target_starts_from_the_value_now_and_takes_the_whole_time() {
    let mut smoother = linear_from_one(48_000.0);
    let halfway = *steps(&mut smoother, 240).last().expect("240 values");
    assert!((halfway - 1.5).abs() < 1e-4, "{halfway}");

    smoother.set(1.0);
    let back = steps(&mut smoother, 480);
    assert!(back[0] < halfway && back[0] > 1.49, "{}", back[0]);
    assert!(back[478] > 1.0, "{}", back[478]);
    assert_eq!(back[479], 1.0);
}

#[test]
fn the_same_target_again_does_not_start_the_move_again() {
    let mut smoother = linear_from_one(48_000.0);
    let _ = steps(&mut smoother, 240);
    smoother.set(2.0);
    let rest = steps(&mut smoother, 240);
    assert_eq!(rest[239], 2.0);
    assert!(smoother.is_settled());
}

#[test]
fn a_time_of_nothing_makes_every_target_a_jump() {
    for seconds in [0.0, -1.0, f32::NAN] {
        let mut smoother = Smoother::exponential(seconds, 48_000.0);
        smoother.set(0.5);
        smoother.set(2.0);
        assert!(smoother.is_settled(), "{seconds}");
        assert_eq!(smoother.step(), 2.0, "{seconds}");
    }
}

#[test]
fn fill_writes_what_step_returns() {
    let mut filled = linear_from_one(48_000.0);
    let mut stepped = filled.clone();
    let mut out = [0.0_f32; 500];
    filled.fill(&mut out);
    assert_eq!(out.to_vec(), steps(&mut stepped, 500));
    assert_eq!(filled, stepped);
}
