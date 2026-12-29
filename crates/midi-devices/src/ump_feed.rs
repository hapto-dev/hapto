//! [`UmpFeed`], the way of a MIDI 2.0 device's packets into its input's
//! ring.

use hapto_ump::{Event, SysEx7, SysExForm};

use crate::Instant;
use crate::inputs::{inside_sysex, sysex_room};
use crate::ring::Producer;

/// The way of a MIDI 2.0 device's packets into its input's ring, each packet
/// on its own group.
///
/// A MIDI 2.0 device may send SysEx on several groups at once, and any other
/// message on one group while a SysEx is under way on another. So a SysEx
/// waits here until its end has come, and then goes into the ring in one run,
/// at its end's time, and the reader finds it whole. Every other message goes
/// into the ring as it comes.
///
/// - Another message on its group ends a SysEx, unless [`inside_sysex`] lets
///   it come inside one. What came goes into the ring ahead of it.
/// - The SysEx of every group share the room that the reader has for one in
///   the ring, and what the ring already holds counts against it. Once it is
///   full, every SysEx under way goes into the ring as it comes, in the order
///   its packets came. So what waits here always fits in the ring, and the
///   reader, which finds that room full too, holds nothing back.
pub(crate) struct UmpFeed {
    ring: Producer,
    /// The SysEx packets that wait for their end, of every group, in the
    /// order they came. A SysEx7 packet has two words.
    waiting: Vec<[u32; 2]>,
    /// How many packets may wait here and in the ring together, at least one,
    /// and the room that `waiting` was made with.
    room: usize,
    stands: [Stand; 16],
}

/// Where one group stands in a SysEx.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stand {
    /// No SysEx is under way.
    #[default]
    Idle,
    /// A SysEx began, and what came of it waits for its end.
    Waiting,
    /// A SysEx began and goes into the ring as it comes.
    Passing,
    /// The group's SysEx was cut, so the rest of it is dropped.
    Cut,
}

impl UmpFeed {
    /// Returns a feed into `ring`, with room for as long a SysEx as the
    /// reader holds in that ring. It allocates, so make it before the
    /// device's thread uses it.
    pub(crate) fn new(ring: Producer) -> UmpFeed {
        let room = sysex_room(ring.capacity()).max(1);
        UmpFeed {
            ring,
            waiting: Vec::with_capacity(room),
            room,
            stands: [Stand::default(); 16],
        }
    }

    /// Returns the ring itself, which takes a MIDI 1.0 device's packets as
    /// they come, because they are all on one group.
    pub(crate) fn ring(&mut self) -> &mut Producer {
        &mut self.ring
    }

    /// Reads the device's next packet, `words`, which came at `at`.
    ///
    /// Allocates nothing.
    pub(crate) fn push(&mut self, at: Instant, words: [u32; 4]) {
        if self.waiting.len().saturating_add(self.ring.len()) >= self.room {
            self.pass(at);
        }
        let event = Event::new(0, words);
        let group = event.group();
        let Some(packet) = SysEx7::decode(words) else {
            if !inside_sysex(words) {
                self.end(at, group);
            }
            return self.ring.push(at, words);
        };
        match (packet.form, self.stand(group)) {
            (SysExForm::Start, _) => {
                self.end(at, group);
                self.set(group, Stand::Waiting);
                self.hold(words);
            }
            (SysExForm::Continue, Stand::Waiting) => self.hold(words),
            (SysExForm::Continue | SysExForm::End, Stand::Cut) => {
                if packet.form.ends() {
                    self.set(group, Stand::Idle);
                }
            }
            (SysExForm::Continue, Stand::Idle | Stand::Passing) => self.ring.push(at, words),
            (SysExForm::End | SysExForm::Complete, _) => {
                self.end(at, group);
                self.set(group, Stand::Idle);
                self.ring.push(at, words);
            }
        }
    }

    /// Ends every SysEx under way with the part that came, at `at`, and
    /// drops the rest of it.
    ///
    /// It is for a loss before the feed, as an overrun of the system's own
    /// queue, so the reader never holds a SysEx with a gap.
    #[cfg_attr(
        not(any(target_os = "linux", test)),
        expect(dead_code, reason = "only ALSA says that it lost packets")
    )]
    pub(crate) fn cut(&mut self, at: Instant) {
        for group in 0..16 {
            if matches!(self.stand(group), Stand::Waiting | Stand::Passing) {
                self.let_go(at, group);
                let end = SysEx7::new(group, SysExForm::End, &[]).words();
                self.ring.push(at, end);
                self.set(group, Stand::Cut);
            }
        }
    }

    /// Returns the ring, as the device closes.
    ///
    /// What came of a SysEx under way goes into the ring with no end, because
    /// the close's mark that follows breaks it in the reader.
    pub(crate) fn into_ring(mut self) -> Producer {
        self.pass(Instant::now());
        self.ring
    }

    fn stand(&self, group: u8) -> Stand {
        let stand = self.stands.get(usize::from(group));
        stand.copied().unwrap_or_default()
    }

    fn set(&mut self, group: u8, stand: Stand) {
        if let Some(place) = self.stands.get_mut(usize::from(group)) {
            *place = stand;
        }
    }

    /// Ends the SysEx under way on `group`, if there is one, as another
    /// message on the group does. The rest of a cut one is still dropped.
    fn end(&mut self, at: Instant, group: u8) {
        self.let_go(at, group);
        if self.stand(group) != Stand::Cut {
            self.set(group, Stand::Idle);
        }
    }

    /// Keeps `words`, a SysEx packet, until its end comes.
    ///
    /// It never allocates, because [`push`](Self::push) lets everything go
    /// that waits before `waiting` is full.
    fn hold(&mut self, words: [u32; 4]) {
        let [first, second, ..] = words;
        self.waiting.push([first, second]);
    }

    /// Pushes everything that waits into the ring, at `at`, in the order it
    /// came, and lets the rest of each SysEx under way go in as it comes.
    fn pass(&mut self, at: Instant) {
        for [first, second] in self.waiting.drain(..) {
            self.ring.push(at, [first, second, 0, 0]);
        }
        for stand in &mut self.stands {
            if *stand == Stand::Waiting {
                *stand = Stand::Passing;
            }
        }
    }

    /// Pushes what waits of `group`'s SysEx into the ring, at `at`.
    fn let_go(&mut self, at: Instant, group: u8) {
        if self.stand(group) != Stand::Waiting {
            return;
        }
        let UmpFeed { ring, waiting, .. } = self;
        waiting.retain(|&[first, second]| {
            let words = [first, second, 0, 0];
            let passes = Event::new(0, words).group() == group;
            if passes {
                ring.push(at, words);
            }
            !passes
        });
    }
}

#[cfg(test)]
mod tests;
