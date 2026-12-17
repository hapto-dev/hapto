//! The offers as the processor was last told of them, and the Set Profile On
//! and Off that a block passes to the processor at their frames.
//!
//! A block reads each Set Profile On or Off that the take kept whole
//! ([`Found`]) for the responder's MUID, for a profile that the processor
//! knows of at the request's address, and calls
//! [`Processor::profile`](crate::Processor::profile) at the request's frame,
//! between the pieces of the block that come before and after it. A Set
//! Profile On for a profile that is on already reaches the processor too,
//! because a profile's rules may reset at it. A Set Profile Off for one that
//! is off doesn't.
//!
//! The block numbers each request that it passes and pushes its offer to
//! [`Passed`]. The main thread's tick still hands the request to the plugin,
//! through the responder, and then sends the offer at each place that
//! `Passed` names as it stands ([`changes`](super::changes)). A block passes
//! a change on only where it differs from what the processor was told, and
//! drops one that is older than a request that the processor took since
//! ([`Told::pass`]). So a request that the processor took at its frame
//! doesn't reach it again, one that the plugin refused or never read is
//! undone, and the processor ends with the plugin's offers.

use std::sync::atomic::{AtomicU32, Ordering};

use hapto_ci::{Address, Body, Message, Muid, Offer, ProfileId};

use super::CHANGES;
use super::changes::{Kind, decode, encode, is_after, same_place};
use super::take::Found;
use crate::Processor;
use crate::boundary::queue::Queue;

/// The most Set Profile On and Off that a block's take keeps whole, and so
/// the most that the block passes at their frames.
const AT_FRAMES: usize = 16;

/// The offers as the processor was told of them, and the block's Set
/// Profile On and Off at their frames. Its lists have their room from the
/// activation, so a block allocates nothing. The default, for a plugin
/// without MIDI-CI, has no room and finds nothing.
#[derive(Debug, Default)]
pub(crate) struct Told {
    offers: Vec<Known>,
    /// The messages that the block's take kept whole.
    found: Vec<Found>,
    /// The block's Set Profile On and Off, at their frames, in order.
    at: Vec<(u32, Offer)>,
    /// How many of `at` have reached the processor.
    reached: usize,
    /// Whether the list had no room for an offer since the processor was
    /// built. From then on, a change to an offer that the list doesn't know
    /// of reaches the processor as the tick sent it, because the processor
    /// may have been told of the offer.
    overflowed: bool,
}

/// An offer as the processor was told of it.
#[derive(Debug, Clone, Copy)]
struct Known {
    offer: Offer,
    /// The number of the last Set Profile On or Off that reached the
    /// processor at its frame for this offer, if one has.
    request: Option<u32>,
}

impl Told {
    /// Returns the offers that a new processor read from its plugin, with
    /// room for more. Allocates.
    pub(in crate::engine) fn new(offers: Vec<Offer>) -> Told {
        let mut known = Vec::with_capacity(offers.len().max(CHANGES));
        known.extend(offers.into_iter().map(|offer| Known {
            offer,
            request: None,
        }));
        Told {
            offers: known,
            found: Vec::with_capacity(AT_FRAMES),
            at: Vec::with_capacity(AT_FRAMES),
            reached: 0,
            overflowed: false,
        }
    }

    /// Returns the list that a block's start keeps the block's Set Profile
    /// On and Off in. Thread: audio.
    pub(in crate::engine) fn found(&mut self) -> &mut Vec<Found> {
        &mut self.found
    }

    /// Takes in a change that a tick sent when it had read the requests up
    /// to number `seen`, and returns the offer that reaches the processor,
    /// if any. Thread: audio.
    ///
    /// A change reaches the processor only where it differs from what the
    /// processor was told: an offer that turned on or off, or changed its
    /// channels while on, or one that was on and left the list, as off. A
    /// change to an offer whose last request at its frame came after `seen`
    /// is dropped, because the tick that sent it hadn't read that request,
    /// and the tick that reads it sends the offer as it then stands. Once the
    /// list has overflowed, a change to an offer that it doesn't know of
    /// reaches the processor as it came.
    pub(super) fn pass(&mut self, offer: Offer, kind: Kind, seen: u32) -> Option<Offer> {
        let index = self
            .offers
            .iter()
            .position(|known| same_place(&known.offer, &offer));
        if let Some(known) = index.and_then(|index| self.offers.get_mut(index)) {
            match known.request {
                Some(request) if is_after(request, seen) => return None,
                // The tick has read the request, so no number that wraps
                // past it later can pass for it.
                Some(_) => known.request = None,
                None => {}
            }
        }
        let known = index.and_then(|index| self.offers.get_mut(index));
        match (kind, known) {
            (Kind::State, Some(known)) => {
                let told = known.offer;
                let differs = told.on != offer.on || (offer.on && told.channels != offer.channels);
                known.offer = offer;
                differs.then_some(offer)
            }
            (Kind::State, None) => {
                self.keep(offer);
                (offer.on || self.overflowed).then_some(offer)
            }
            (Kind::Listed, Some(known)) => {
                // What the processor was told of its state stands: whether
                // the offer is on, and its channels while it is.
                let told = known.offer;
                let channels = if told.on {
                    told.channels
                } else {
                    offer.channels
                };
                known.offer = Offer {
                    on: told.on,
                    channels,
                    ..offer
                };
                None
            }
            (Kind::Listed, None) => {
                self.keep(offer);
                None
            }
            (Kind::Gone, Some(known)) => {
                let was = known.offer;
                if let Some(index) = index {
                    self.offers.remove(index);
                }
                was.on.then_some(Offer { on: false, ..was })
            }
            // The list may have had no room for the offer when it turned on.
            (Kind::Gone, None) => self.overflowed.then_some(Offer { on: false, ..offer }),
        }
    }

    /// Adds `offer` as far as the list's room allows, so it never allocates,
    /// and records that the list overflowed when it has no room.
    fn keep(&mut self, offer: Offer) {
        if self.offers.len() < self.offers.capacity() {
            self.offers.push(Known {
                offer,
                request: None,
            });
        } else {
            self.overflowed = true;
        }
    }

    /// Reads the block's Set Profile On and Off for `muid`, the responder's,
    /// into the changes that reach the processor at their frames, counts
    /// them as told, and numbers each in `passed` for the tick. A request
    /// that finds no room in either reaches the processor only as the change
    /// that it makes, which the tick passes. Thread: audio.
    pub(super) fn read(&mut self, muid: Option<Muid>, passed: &Passed) {
        self.at.clear();
        self.reached = 0;
        let Some(muid) = muid else {
            return;
        };
        let Told {
            offers, found, at, ..
        } = self;
        for found in found.iter() {
            let Some(asked) = Request::read(found, muid) else {
                continue;
            };
            let mut named = offers
                .iter_mut()
                .filter(|known| names(&known.offer, asked.address, asked.group, asked.profile));
            let Some(known) = named.next() else {
                continue;
            };
            // Two levels of one standard profile at one place: the responder
            // turns the first in the plugin's order, which this list may not
            // keep, so the change waits for the tick.
            if named.next().is_some() {
                continue;
            }
            let told = known.offer;
            // A Set Profile Off for a profile that is off changes nothing.
            if !asked.on && !told.on {
                continue;
            }
            let now = Offer {
                on: asked.on,
                channels: asked.channels(&told),
                ..told
            };
            if at.len() == at.capacity() {
                break;
            }
            let Some(number) = passed.push(&now) else {
                break;
            };
            *known = Known {
                offer: now,
                request: Some(number),
            };
            at.push((found.frame, now));
        }
    }

    /// Returns the frame of the next Set Profile On or Off that hasn't
    /// reached the processor. Thread: audio.
    pub(in crate::engine) fn next_frame(&self) -> Option<u32> {
        self.at.get(self.reached).map(|&(frame, _)| frame)
    }

    /// Passes the processor each Set Profile On and Off at or before
    /// `frame`. Thread: audio.
    pub(in crate::engine) fn pass_until<R: Processor>(&mut self, frame: u32, processor: &mut R) {
        while let Some(&(at, offer)) = self.at.get(self.reached)
            && at <= frame
        {
            // Counted first, so a panic in the processor doesn't pass it
            // again.
            self.reached = self.reached.saturating_add(1);
            processor.profile(&offer);
        }
    }
}

/// The Set Profile On and Off that blocks passed to the processor at their
/// frames, numbered from 1, for the tick to send the offer at each place as
/// it stands once the plugin has had them.
pub(crate) struct Passed {
    queue: Queue<CHANGES>,
    /// The number of the last request pushed. Only the audio thread writes
    /// it.
    last: AtomicU32,
}

impl Passed {
    /// Returns an empty queue. Allocates.
    pub(super) fn new() -> Passed {
        Passed {
            queue: Queue::new(),
            last: AtomicU32::new(0),
        }
    }

    /// Numbers the request that makes `offer` and pushes the offer for the
    /// tick, and returns its number, or `None` when the queue is full.
    /// Thread: audio.
    fn push(&self, offer: &Offer) -> Option<u32> {
        let number = self.last.load(Ordering::Relaxed).wrapping_add(1);
        let packet = encode(offer, Kind::State, number)?;
        self.queue.push_whole(&[packet]).then(|| {
            self.last.store(number, Ordering::Relaxed);
            number
        })
    }

    /// Adds the place of each request that blocks pushed to `places`, once
    /// each, and sets `seen` to the last one's number. A block pushes a
    /// request's packets to the inbox before it numbers the request, so an
    /// inbox drained after this holds every request that it names.
    /// Thread: main.
    pub(super) fn drain(&self, places: &mut Vec<Offer>, seen: &mut u32) {
        let _ = self.queue.drain(|packet| {
            *seen = packet.offset;
            if let Some(offer) = decode(&packet)
                && !places.iter().any(|place| same_place(place, &offer))
            {
                places.push(offer);
            }
        });
    }
}

impl std::fmt::Debug for Passed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Passed")
            .field("last", &self.last)
            .finish_non_exhaustive()
    }
}

/// A Set Profile On or Off, as a block reads it.
struct Request {
    /// The profile as the request names it, at any level.
    profile: ProfileId,
    address: Address,
    group: u8,
    /// Whether it asks to turn the profile on.
    on: bool,
    /// The channels that a Set Profile On asks for, or 0.
    channels: u16,
}

impl Request {
    /// Returns the Set Profile On or Off in `found` for the responder whose
    /// MUID is `muid`, or `None` for any other message, or one that the
    /// responder ignores: to another MUID or to every device, from the
    /// broadcast MUID or from its own.
    fn read(found: &Found, muid: Muid) -> Option<Request> {
        let message = Message::read(found.group, found.bytes()).ok()?;
        if message.destination != muid || message.source.is_broadcast() || message.source == muid {
            return None;
        }
        let (profile, on, channels) = match message.body {
            Body::SetProfileOn { profile, channels } => (profile, true, channels),
            Body::SetProfileOff { profile } => (profile, false, 0),
            _ => return None,
        };
        Some(Request {
            profile,
            address: message.address,
            group: message.group,
            on,
            channels,
        })
    }

    /// Returns the channels that the processor is told of for `told` after
    /// this request. A Set Profile On at a channel gives the number that it
    /// asks for, from 1 to the offer's most, or the offer's own number when
    /// it asks for none, as MIDI-CI version 1 does. The tick then passes
    /// the number that the plugin grants. Any other request keeps the
    /// offer's number.
    fn channels(&self, told: &Offer) -> u16 {
        if !self.on || !matches!(self.address, Address::Channel(_)) {
            return told.channels;
        }
        let asked = if self.channels == 0 {
            told.channels
        } else {
            self.channels
        };
        asked.clamp(1, told.max_channels.max(1))
    }
}

/// Returns whether `offer` is the one that a request for `requested` at
/// `address` on `group` names, as the responder finds it: the same profile
/// at any level of a standard one, at the same address, and on the same
/// group unless it's the function block's.
fn names(offer: &Offer, address: Address, group: u8, requested: ProfileId) -> bool {
    offer.address == address
        && (address == Address::FunctionBlock || offer.group == group)
        && offer.profile.same_profile(requested)
}

#[cfg(test)]
mod tests;
