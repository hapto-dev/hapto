//! Learn's audio entry.

// Audio-path code: a panic here ends a host, so indexing, unwrap, expect,
// panic and unchecked arithmetic are refused, and a site that is provably
// safe says why in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

use hapto_params::{AudioParams, audio_thread};
use hapto_ump::{Event, EventList};

use crate::Control;
use crate::capture::Stager;
use crate::parse::{self, Value};
use crate::remap::Fate;
use crate::snapshot::Reader;
use crate::table::Route;

/// The audio thread's side of learn: [`process`](Self::process) runs once
/// per block.
///
/// Drop it off the audio thread: it may hold the last reference to the
/// published tables and to the parameters.
///
/// # Panics
///
/// In a build with `debug_assertions`, dropping it panics while the thread
/// holds an [`audio_thread`] mark.
///
/// # Examples
///
/// ```
/// use hapto_learn::{Control, Mapping, Source};
#[doc = include_str!("../doc/setup.rs")]
/// # use hapto_learn::Config;
/// # use hapto_learn::Learn;
/// # let (mut learn, mut audio) = Learn::new(&set, Config::default());
/// learn.map(gain, Mapping::new(Source::any(Control::Cc(7))))?;
///
/// // Whoever holds it calls this once per block, before the parameters
/// // are read: here a block that moves controller 7 to 127.
/// audio.process(&mut block(&[(7, 127)]));
/// assert_eq!(set.value(gain), 1.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct LearnAudio {
    params: AudioParams,
    reader: Reader,
    stager: Stager,
    /// [`Config::exclusive`](crate::Config::exclusive).
    exclusive: bool,
}

impl Drop for LearnAudio {
    fn drop(&mut self) {
        audio_thread::assert_not_here("dropping LearnAudio");
    }
}

impl LearnAudio {
    pub(crate) fn new(
        params: AudioParams,
        reader: Reader,
        stager: Stager,
        exclusive: bool,
    ) -> Self {
        LearnAudio {
            params,
            reader,
            stager,
            exclusive,
        }
    }

    /// Runs learn over one block's MIDI in order, so a target that several
    /// messages reach ends the block at the last one's value.
    ///
    /// - Takes the newest table that the UI side published, without waiting,
    ///   locking, allocating or freeing.
    /// - Writes each mapped parameter in the block that its message arrived
    ///   in, as a learned write, with no gesture and no undo step. The host
    ///   hears of it only if [`Config::tell_host`](crate::Config::tell_host)
    ///   is on.
    /// - Stages a mapped UI-tier target's newest value for
    ///   [`Learn::poll`](crate::Learn::poll), and while a target is armed,
    ///   the newest legal message for the poll to learn.
    /// - Removes the messages that it uses from `events` if
    ///   [`Config::exclusive`](crate::Config::exclusive) is on.
    /// - Rewrites the messages of a controller that the user taught to a
    ///   [`Remap`](crate::Remap), and removes those of the remap's own one. It
    ///   leaves every other message unchanged.
    ///
    /// Learn reads only MIDI 2.0, so MIDI 1.0 must go through
    /// [`Upgrade`](hapto_ump::Upgrade) first, as the exporters' engine does.
    ///
    /// Thread: audio.
    ///
    /// # Panics
    ///
    /// In a build with `debug_assertions`, when a packet is a MIDI 1.0
    /// channel voice message, which learn would skip without a sign.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Control, Learn, Mapping, Source};
    #[doc = include_str!("../doc/setup.rs")]
    /// let (mut learn, mut audio) = Learn::new(&set, Config::default());
    /// learn.map(gain, Mapping::new(Source::any(Control::Cc(7))))?;
    ///
    /// // Controller 7 moves twice in one block, so the gain ends at the last.
    /// let mut events = block(&[(7, 0), (7, 127)]);
    /// audio.process(&mut events);
    /// assert_eq!(set.value(gain), 1.0);
    /// // The plugin reads both messages too, because `exclusive` is off.
    /// assert_eq!(events.as_slice().len(), 2);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn process(&mut self, events: &mut EventList) {
        debug_assert!(
            events
                .as_slice()
                .iter()
                .all(|event| event.midi1_voice().is_none()),
            "learn reads MIDI 2.0 alone: upgrade MIDI 1.0 with hapto_ump::Upgrade \
             before LearnAudio::process"
        );
        self.stager.block(|offers| {
            // Read after `block` has read the arm. The poll publishes a new
            // mapping before it disarms, so a block that finds nothing armed
            // finds the mapping, and an exclusive learn removes the
            // controller from every block.
            let table = self.reader.read();
            for event in events.as_slice() {
                let Some(message) = parse::parse(event) else {
                    continue;
                };
                offers.offer(&message);
                table.dispatch(&message, |route, value| match route {
                    Route::Param(target) => self.params.learned_write(*target, value),
                    Route::Told(target) => self.params.learned_edit(*target, value),
                    Route::Staged(staging) => staging.stage(value),
                    Route::RunTime(param) => param.learned_write(value),
                });
            }
            let teaching = self.exclusive || offers.teach_a_remap();
            if !teaching && table.fates().is_empty() {
                return;
            }
            events.retain_mut(|event| {
                let Some(message) = parse::parse(event) else {
                    return true;
                };
                let fate = table.fates().of(&message);
                // What plays a remap is removed whenever it's captured, because
                // the target that learns it may take it from the remap, which
                // would then read a press with no release.
                let plays = matches!(fate, Some(Fate::Plays(_)));
                let teaches = (teaching || plays) && offers.captures(&message);
                let drives = self.exclusive && table.matches(&message);
                match fate {
                    Some(Fate::Displaced) => return false,
                    Some(Fate::Plays(play)) => match play.event(event, &message) {
                        Some(played) => *event = played,
                        None => return false,
                    },
                    None => {}
                }
                !(teaches || drives) || always_stays(event)
            });
        });
    }

    /// Moves to the newest table the UI side published, as
    /// [`process`](Self::process) does at each block, and returns how many
    /// slots it holds: one per mapped target.
    ///
    /// A hook for tests, which have no other way to see the table the audio
    /// side holds.
    #[doc(hidden)]
    pub fn refresh_slots(&mut self) -> usize {
        self.reader.read().len()
    }
}

/// Returns whether learn leaves `event` in the block though it used it, by
/// what the plugin reads it as.
///
/// - A footswitch at 0, which is controllers 64 to 69: the sustain pedal,
///   portamento, the sostenuto and soft pedals, legato and hold 2. A plugin
///   that read one as down would keep it down for good.
/// - A channel mode message, 120 to 127, such as All Notes Off. A plugin that
///   never read it would leave a hanging note sounding.
fn always_stays(event: &Event) -> bool {
    parse::parse(event).is_some_and(|message| match message.control {
        Control::Cc(64..=69) => matches!(message.value, Value::Seven(0) | Value::ThirtyTwo(0)),
        Control::Cc(120..=127) => true,
        _ => false,
    })
}
