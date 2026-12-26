//! A value that moves to its target over a set time, so that a change to it
//! does not click.

/// How a [`Smoother`] moves to its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Curve {
    /// By the same amount each frame.
    Linear,
    /// By the same ratio each frame.
    Exponential,
}

/// What one frame does to the value.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Adds the amount.
    Add(f32),
    /// Multiplies by the ratio.
    Scale(f32),
}

/// A value that moves to its target over a set time, one step each frame.
///
/// A processor owns one for each value that would click if it jumped, such
/// as a gain or a cutoff. Each block it [sets](Self::set) the target from
/// the parameter, and each frame it takes the next value with
/// [`step`](Self::step). The move arrives after the time that the smoother
/// was made with, whatever the sample rate, and never passes its target.
///
/// The first target is jumped to, so a processor does not fade in from zero
/// on its first block. [`snap`](Self::snap) jumps at any time, as
/// a processor's `reset` wants. A smoother made with a time that is zero,
/// negative or not a number jumps to every target.
///
/// It smooths the value that the DSP uses, so give it a gain's factor and
/// not its decibels. Every call is fit for the audio thread: none allocates
/// and none panics.
///
/// # Examples
///
/// A gain that takes 10 ms to follow its parameter:
///
/// ```
/// use hapto_audio::{Smoother, db_to_gain};
///
/// let mut gain = Smoother::exponential(0.010, 48_000.0);
/// // The first target is jumped to.
/// gain.set(db_to_gain(-12.0));
/// assert!(gain.is_settled());
///
/// // The next one is moved to over 480 frames, which is 10 ms at 48 kHz.
/// gain.set(1.0);
/// let mut ramp = [0.0_f32; 480];
/// gain.fill(&mut ramp);
/// assert!(ramp.windows(2).all(|pair| pair[0] <= pair[1]));
/// assert_eq!(ramp.last(), Some(&1.0));
/// assert!(gain.is_settled());
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Smoother {
    curve: Curve,
    /// How many frames a move takes.
    length: u32,
    /// The value that the last frame took.
    value: f32,
    target: f32,
    step: Step,
    /// How many frames the move still takes.
    left: u32,
    /// Whether a target was ever set. The first one is jumped to.
    started: bool,
}

impl Smoother {
    /// Makes a smoother that moves in a straight line and arrives `seconds`
    /// after each new target, at `sample_rate` frames a second.
    #[must_use]
    pub fn linear(seconds: f32, sample_rate: f64) -> Smoother {
        Smoother::new(Curve::Linear, seconds, sample_rate)
    }

    /// Makes a smoother that moves by equal ratios and arrives `seconds`
    /// after each new target, at `sample_rate` frames a second.
    ///
    /// It suits a gain's factor or a frequency, which the ear hears in
    /// ratios. No ratio reaches zero, so a move to or from a value at or
    /// below zero is a straight line.
    #[must_use]
    pub fn exponential(seconds: f32, sample_rate: f64) -> Smoother {
        Smoother::new(Curve::Exponential, seconds, sample_rate)
    }

    fn new(curve: Curve, seconds: f32, sample_rate: f64) -> Smoother {
        // A float cast to an integer saturates, and a NaN casts to zero.
        let length = (f64::from(seconds) * sample_rate).round() as u32;
        Smoother {
            curve,
            length,
            value: 0.0,
            target: 0.0,
            step: Step::Add(0.0),
            left: 0,
            started: false,
        }
    }

    /// Sets the value to move to, starting from the value now.
    ///
    /// The first target is jumped to. A target that is not finite is
    /// dropped, and the last one stays.
    pub fn set(&mut self, target: f32) {
        if !target.is_finite() || (self.started && target == self.target) {
            return;
        }
        if !self.started || self.length == 0 || target == self.value {
            self.snap(target);
            return;
        }
        self.target = target;
        self.left = self.length;
        let frames = self.length as f32;
        self.step = match self.curve {
            Curve::Exponential if self.value > 0.0 && target > 0.0 => {
                Step::Scale((target / self.value).powf(frames.recip()))
            }
            _ => Step::Add((target - self.value) / frames),
        };
    }

    /// Jumps to `value` and stays there until the next target.
    ///
    /// A value that is not finite is dropped.
    pub fn snap(&mut self, value: f32) {
        if !value.is_finite() {
            return;
        }
        self.value = value;
        self.target = value;
        self.left = 0;
        self.started = true;
    }

    /// Returns the value for the next frame, moving one step to the target.
    ///
    /// Once the move has arrived, it returns the target each time.
    pub fn step(&mut self) -> f32 {
        match self.left {
            0 => {}
            1 => {
                self.left = 0;
                self.value = self.target;
            }
            left => {
                self.left = left.saturating_sub(1);
                self.value = match self.step {
                    // Counted back from the target. A small step added to
                    // a large value rounds to nothing, and the whole move
                    // would come in the last frame.
                    Step::Add(amount) => self.target - amount * self.left as f32,
                    // Rounding must not carry the value past its target.
                    Step::Scale(ratio) if ratio < 1.0 => (self.value * ratio).max(self.target),
                    Step::Scale(ratio) => (self.value * ratio).min(self.target),
                };
            }
        }
        self.value
    }

    /// Writes the values for the next `out.len()` frames.
    pub fn fill(&mut self, out: &mut [f32]) {
        for value in out {
            *value = self.step();
        }
    }

    /// Returns whether the move has arrived, so that a block can take one
    /// [`step`](Self::step) for all its frames.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.left == 0
    }
}
