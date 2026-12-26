//! What a host says of its song: its tempo, its place and whether it plays.

/// The host's song at the first frame of a [`Block`](crate::Block).
///
/// Each field is `None` when the host doesn't say. Hosts send different parts
/// of this. The standalone app and its dev host have no song, and a plugin in
/// the JUCE adapter gets none, so there every field is `None`. A synced effect
/// needs a value of its own for a missing tempo, and `playing: None` isn't the
/// same as `playing: Some(false)`.
///
/// A beat is a quarter note in every field, whatever the time signature is, as
/// hosts count them. So a bar of 6/8 is three beats long.
///
/// A host can come to its loop's end inside a block, as Cubase does, and the
/// song then goes on from the loop's start. A processor that follows the place
/// to the frame takes it from [`after`](Self::after).
///
/// The engine passes on only values that a processor can use. A tempo is
/// a finite number above 0, a time signature has no 0, a position is finite,
/// a bar doesn't start after the position, and a loop ends after it starts.
/// A host's value outside that arrives as `None`.
///
/// # Examples
///
/// A delay whose time is an eighth note at the host's tempo:
///
/// ```
/// use hapto_host::Transport;
///
/// /// The delay's time in seconds, or `fallback` when the host sends no tempo.
/// fn eighth(transport: &Transport, fallback: f64) -> f64 {
///     match transport.tempo {
///         Some(tempo) => 0.5 * 60.0 / tempo,
///         None => fallback,
///     }
/// }
///
/// let mut transport = Transport::default();
/// assert_eq!(eighth(&transport, 0.3), 0.3);
/// transport.tempo = Some(120.0);
/// assert_eq!(eighth(&transport, 0.3), 0.25);
/// ```
///
/// The phase of an LFO that turns once a bar, at any frame of the block:
///
/// ```
/// use hapto_host::{TimeSignature, Transport};
///
/// fn phase(transport: &Transport, frame: usize, sample_rate: f64) -> Option<f64> {
///     let now = transport.after(frame, sample_rate);
///     let since_bar = now.position_beats? - now.bar_start?;
///     Some((since_bar / now.time_signature?.bar_beats()).rem_euclid(1.0))
/// }
///
/// let mut transport = Transport::default();
/// transport.playing = Some(true);
/// transport.tempo = Some(120.0);
/// transport.time_signature = Some(TimeSignature { numerator: 4, denominator: 4 });
/// transport.bar_start = Some(8.0);
/// transport.position_beats = Some(9.0);
/// // One beat into the bar, and a quarter of a second is half a beat more.
/// assert_eq!(phase(&transport, 12_000, 48_000.0), Some(0.375));
/// // A stopped song stands still, and so does the LFO.
/// transport.playing = Some(false);
/// assert_eq!(phase(&transport, 12_000, 48_000.0), Some(0.25));
/// ```
// The formats send more, such as a video frame rate, so a field can join it
// without breaking a caller.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub struct Transport {
    /// Whether the song plays. The position stands still while it's
    /// `Some(false)`.
    pub playing: Option<bool>,
    /// Whether the host records. An Audio Units host may say so while it's only
    /// ready to record, so a plugin that records with the host also reads
    /// [`playing`](Self::playing).
    pub recording: Option<bool>,
    /// Whether the host plays its loop again and again.
    pub looping: Option<bool>,
    /// The tempo in beats per minute.
    pub tempo: Option<f64>,
    /// The time signature.
    pub time_signature: Option<TimeSignature>,
    /// The place in the song in beats from its start, negative in a count-in
    /// before it.
    pub position_beats: Option<f64>,
    /// The place in the song in samples from its start, negative in a count-in
    /// before it.
    pub position_samples: Option<i64>,
    /// Where the bar at the position starts, in beats from the song's start.
    pub bar_start: Option<f64>,
    /// Where the host's loop starts and ends. A host may send it while
    /// [`looping`](Self::looping) is off.
    pub loop_points: Option<LoopPoints>,
}

/// How far after the position a bar may start, in beats. A host may round one
/// of the two to a frame, which is less than this at any tempo that is played.
const ROUNDING: f64 = 0.001;

impl Transport {
    /// Returns the transport without the values that a processor can't use,
    /// as the type's documentation says.
    pub(crate) fn checked(self) -> Transport {
        // REAPER 7 on macOS takes a bar of 7/8 as seven beats long, so all but
        // its first bar start after the position.
        let begun = |start: f64| {
            self.position_beats
                .is_none_or(|position| start <= position + ROUNDING)
        };
        Transport {
            tempo: self.tempo.filter(|tempo| tempo.is_finite() && *tempo > 0.0),
            time_signature: self
                .time_signature
                .filter(|signature| signature.numerator > 0 && signature.denominator > 0),
            position_beats: self.position_beats.filter(|beats| beats.is_finite()),
            bar_start: self
                .bar_start
                .filter(|start| start.is_finite() && begun(*start)),
            loop_points: self.loop_points.filter(|points| {
                points.start.is_finite() && points.end.is_finite() && points.start < points.end
            }),
            ..self
        }
    }

    /// Returns the song `frames` frames later in the block, where `sample_rate`
    /// is the rate that the plugin was activated at.
    ///
    /// The song goes on at its tempo and into its next bars, and from its
    /// loop's end to the loop's start. A stopped song stands still, and one
    /// that doesn't say whether it plays goes on.
    ///
    /// Without a tempo, the place in beats and the bar's start aren't known
    /// there. Without a time signature, only the bar's start isn't.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_host::{LoopPoints, Transport};
    ///
    /// let mut transport = Transport::default();
    /// transport.playing = Some(true);
    /// transport.tempo = Some(120.0);
    /// transport.position_beats = Some(7.5);
    /// // Half a second is one beat.
    /// assert_eq!(transport.after(24_000, 48_000.0).position_beats, Some(8.5));
    ///
    /// // In a loop that ends at beat 8, the song goes on from beat 4.
    /// transport.looping = Some(true);
    /// transport.loop_points = Some(LoopPoints { start: 4.0, end: 8.0 });
    /// assert_eq!(transport.after(24_000, 48_000.0).position_beats, Some(4.5));
    /// ```
    #[must_use]
    pub fn after(self, frames: usize, sample_rate: f64) -> Transport {
        if frames == 0 || self.playing == Some(false) {
            return self;
        }
        // The frames that a tempo of 1 plays in a beat. Dividing by it last
        // keeps a place that is a whole beat whole.
        let minute = sample_rate * 60.0;
        let straight = self
            .position_beats
            .zip(self.tempo)
            .map(|(position, tempo)| position + frames as f64 * tempo / minute);
        let position_beats = straight.map(|beats| self.looped(beats));
        let samples_back = straight
            .zip(position_beats)
            .zip(self.tempo)
            .map_or(0, |((straight, beats), tempo)| {
                ((straight - beats) * minute / tempo).round() as i64
            });
        let bar = self.time_signature.map(TimeSignature::bar_beats);
        let bar_start = self
            .bar_start
            .zip(position_beats)
            .zip(bar)
            .map(|((start, position), bar)| start + ((position - start) / bar).floor() * bar);
        Transport {
            position_beats,
            position_samples: self
                .position_samples
                .map(|samples| samples.saturating_add_unsigned(frames as u64))
                .map(|samples| samples.saturating_sub(samples_back)),
            bar_start,
            ..self
        }
        .checked()
    }

    /// Returns where the song is once it has played from its place to `beats`,
    /// which is `beats` unless it passed its loop's end on the way. A song that
    /// is past the end already doesn't loop.
    fn looped(&self, beats: f64) -> f64 {
        match (self.looping, self.loop_points, self.position_beats) {
            (Some(true), Some(LoopPoints { start, end }), Some(from))
                if from < end && end <= beats =>
            {
                start + (beats - end) % (end - start)
            }
            _ => beats,
        }
    }
}

/// A time signature, such as 6/8.
///
/// # Examples
///
/// ```
/// use hapto_host::TimeSignature;
///
/// let signature = TimeSignature { numerator: 6, denominator: 8 };
/// // Six eighth notes are three quarter notes.
/// assert_eq!(signature.bar_beats(), 3.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimeSignature {
    /// How many notes are in a bar, the 6 of 6/8.
    pub numerator: u32,
    /// Which note is counted, the 8 of 6/8.
    pub denominator: u32,
}

impl TimeSignature {
    /// Returns a bar's length in beats, which are quarter notes.
    #[must_use]
    pub fn bar_beats(self) -> f64 {
        f64::from(self.numerator) * 4.0 / f64::from(self.denominator)
    }
}

/// Where a host's loop starts and ends, in beats from the song's start.
///
/// # Examples
///
/// ```
/// use hapto_host::LoopPoints;
///
/// // The second bar of a song in 4/4.
/// let bar = LoopPoints { start: 4.0, end: 8.0 };
/// assert_eq!(bar.end - bar.start, 4.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopPoints {
    /// The first beat of the loop.
    pub start: f64,
    /// The beat that the loop ends at, after [`start`](Self::start).
    pub end: f64,
}

#[cfg(test)]
pub(crate) mod tests;
