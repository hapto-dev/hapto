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

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use hapto_params::{AudioParams, audio_thread};
use hapto_ump::{Event, EventList};

use crate::Control;
use crate::capture::{Offers, Stager};
use crate::parse::{self, Value};
use crate::remap::Fate;
use crate::snapshot::Reader;
use crate::table::{Route, Table};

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
    /// How many Program Changes learn has read. Each audio side of one learn
    /// counts on from the one that it replaced.
    program_changes: Arc<AtomicU64>,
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
        program_changes: Arc<AtomicU64>,
        exclusive: bool,
    ) -> Self {
        LearnAudio {
            params,
            reader,
            stager,
            program_changes,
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
    /// - Keeps the controllers that the plugin shares
    ///   ([`SharedControllers`](crate::SharedControllers)), and adds the
    ///   remap's own controller after a shared one that plays a remap on
    ///   another controller.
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
            let mut program_changes = self.program_changes.load(Ordering::Relaxed);
            for event in events.as_slice() {
                let Some(message) = parse::parse(event) else {
                    if parse::is_program_change(event) {
                        program_changes = program_changes.wrapping_add(1);
                        self.program_changes
                            .store(program_changes, Ordering::Relaxed);
                    }
                    continue;
                };
                offers.offer(&message);
                table.dispatch(&message, program_changes, |route, value| match route {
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
            let rules = Rules {
                table,
                offers,
                exclusive: self.exclusive,
                teaching,
            };
            // With nothing shared, a message that plays a remap is rewritten
            // where it is. Otherwise every rewrite waits for the second pass,
            // because a message that was rewritten could read as one that
            // the second pass copies.
            let in_place = table.shared().is_empty();
            let (mut copies, mut deferred) = (0_usize, false);
            events.retain_mut(|event| match rules.verdict(event) {
                Verdict::Remove => false,
                Verdict::Keep => true,
                Verdict::Rewrite(played) if in_place => {
                    *event = played;
                    true
                }
                Verdict::Rewrite(_) => {
                    deferred = true;
                    true
                }
                Verdict::Copy(_) => {
                    copies = copies.saturating_add(1);
                    deferred = true;
                    true
                }
            });
            if deferred {
                rewrite(events, copies, |event| rules.verdict(event));
            }
        });
    }

    /// Returns how many Program Changes learn has read, in every block since
    /// learn was made. The one read last is then the Program Change that
    /// [`Learn::write_again_after`](crate::Learn::write_again_after) takes.
    ///
    /// Thread: audio.
    #[doc(hidden)]
    pub fn program_changes(&self) -> u64 {
        self.program_changes.load(Ordering::Relaxed)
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

/// What learn does with one of a block's events.
#[derive(Debug, Clone, Copy)]
enum Verdict {
    Remove,
    Keep,
    /// It becomes the remap's own controller that it plays.
    Rewrite(Event),
    /// It stays, because it's shared, and the remap's own controller that it
    /// plays comes after it.
    Copy(Event),
}

/// What learn's verdict on each of a block's events depends on, all fixed for
/// the block, so a second pass reaches the same verdicts as the first.
struct Rules<'a, 'b> {
    table: &'a Table,
    offers: &'a Offers<'b>,
    exclusive: bool,
    /// Whether learn removes what it captures, because it's exclusive or a
    /// remap is armed.
    teaching: bool,
}

impl Rules<'_, '_> {
    fn verdict(&self, event: &Event) -> Verdict {
        let Some(message) = parse::parse(event) else {
            return Verdict::Keep;
        };
        let fate = self.table.fates().of(&message);
        // What plays a remap is removed whenever it's captured, because the
        // target that learns it may take it from the remap, which would then
        // read a press with no release.
        let plays = matches!(fate, Some(Fate::Plays(_)));
        let teaches = (self.teaching || plays) && self.offers.captures(&message);
        let drives = self.exclusive && self.table.matches(&message);
        let used = teaches || drives;
        let shared = self.table.shared().holds(&message);
        match fate {
            Some(Fate::Displaced) if shared => Verdict::Keep,
            Some(Fate::Displaced) => Verdict::Remove,
            Some(Fate::Plays(play)) => {
                let Some(played) = play.event(event, &message) else {
                    return Verdict::Remove;
                };
                let plays_on = !used || always_stays(&played);
                // A remap on its own controller keeps that controller in the
                // block, so it needs no copy.
                let copied = shared && !play.is_own(&message);
                match (copied, plays_on) {
                    (true, true) => Verdict::Copy(played),
                    (true, false) => Verdict::Keep,
                    (false, true) => Verdict::Rewrite(played),
                    // A shared message stays while learn captures it, as its
                    // own remap plays it, so a reversed pedal stays reversed.
                    (false, false) if shared => Verdict::Rewrite(played),
                    (false, false) => Verdict::Remove,
                }
            }
            None if shared || !used || always_stays(event) => Verdict::Keep,
            None => Verdict::Remove,
        }
    }
}

/// Rewrites each of `events` that plays a remap, and puts the copy after each
/// one that it copies, as `verdict` says. Each of `copies` takes one more
/// place at the end of the list.
///
/// A full list counts each copy that finds no room as dropped, as it counts
/// any event that finds none. Then the copies that fit are the last ones, and
/// the earliest are dropped, so a remap that gets a copy ends the block at its
/// latest value. A list with no room left drops every copy.
///
/// It walks from the end, where the list grew, so it never writes over an
/// event that it hasn't read.
fn rewrite(events: &mut EventList, copies: usize, verdict: impl Fn(&Event) -> Verdict) {
    let kept = events.as_slice().len();
    for _ in 0..copies {
        events.push(Event::default());
    }
    let grown = events.as_slice().len();
    // The walk meets the last copies first, so they take the room.
    let mut fits = grown.saturating_sub(kept);
    let slots = events.as_mut_slice();
    let mut place = grown;
    for read in (0..kept).rev() {
        let Some(&event) = slots.get(read) else {
            continue;
        };
        let (first, second) = match verdict(&event) {
            Verdict::Rewrite(played) => (played, None),
            Verdict::Copy(played) if fits > 0 => {
                fits = fits.saturating_sub(1);
                (event, Some(played))
            }
            // A copy that found no room, which the list counted as it grew.
            Verdict::Copy(_) => (event, None),
            // The first pass removed every event that it found to remove, and
            // the verdict on an event is the same in both.
            Verdict::Keep | Verdict::Remove => (event, None),
        };
        for event in [second, Some(first)].into_iter().flatten() {
            place = place.saturating_sub(1);
            if let Some(slot) = slots.get_mut(place) {
                *slot = event;
            }
        }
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
