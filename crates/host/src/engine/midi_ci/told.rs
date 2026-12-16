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
//! The main thread still calls `Plugin::set_profile` at the tick. It passes
//! each change of the offers, and the offer as it stands after each Set
//! Profile On or Off that the responder read, as a packet of [`Kind`]. A
//! block passes one on only when it differs from what the processor was
//! told, so a change that the processor took at its frame doesn't reach it
//! again, and one that the plugin refused is undone.

use hapto_ci::{Address, Body, Message, Muid, Offer, ProfileId};

use super::take::Found;
use super::{CHANGES, same_place};
use crate::Processor;

/// The Set Profile On and Off that a block passes at their frames.
const AT_FRAMES: usize = 16;

/// What the processor is to do with an offer in a change's packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// The offer as it now stands, which reaches the processor when it
    /// turned on or off, or changed its channels while on, since the
    /// processor was told of it.
    State,
    /// An offer that the plugin lists, which the processor takes no action
    /// on, such as a profile that it listed while off.
    Listed,
    /// An offer that left the plugin's list, which reaches the processor as
    /// off when it was on.
    Gone,
}

impl Kind {
    /// Returns the kind as a packet's last word.
    pub(super) const fn word(self) -> u32 {
        match self {
            Kind::State => 0,
            Kind::Listed => 1,
            Kind::Gone => 2,
        }
    }

    /// Returns the kind that a packet's last word holds.
    pub(super) const fn of(word: u32) -> Kind {
        match word {
            1 => Kind::Listed,
            2 => Kind::Gone,
            _ => Kind::State,
        }
    }
}

/// The offers as the processor was told of them, and the block's Set
/// Profile On and Off at their frames. Its lists have their room from the
/// activation, so a block allocates nothing. The default, for a plugin
/// without MIDI-CI, has no room and finds nothing.
#[derive(Debug, Default)]
pub(crate) struct Told {
    offers: Vec<Offer>,
    /// The messages that the block's take kept whole.
    found: Vec<Found>,
    /// The block's Set Profile On and Off, at their frames, in order.
    at: Vec<(u32, Offer)>,
    /// How many of `at` have reached the processor.
    passed: usize,
}

impl Told {
    /// Returns the offers that a new processor read from its plugin, with
    /// room for more. Allocates.
    pub(in crate::engine) fn new(offers: Vec<Offer>) -> Told {
        let mut room = Vec::with_capacity(offers.len().max(CHANGES));
        room.extend(offers);
        Told {
            offers: room,
            found: Vec::with_capacity(AT_FRAMES),
            at: Vec::with_capacity(AT_FRAMES),
            passed: 0,
        }
    }

    /// Returns the list that the take keeps the block's short messages in,
    /// emptied for the block. Thread: audio.
    pub(in crate::engine) fn found(&mut self) -> &mut Vec<Found> {
        self.found.clear();
        &mut self.found
    }

    /// Takes in a change that the main thread passed, and returns the offer
    /// that reaches the processor, if any. Thread: audio.
    pub(super) fn pass(&mut self, offer: Offer, kind: Kind) -> Option<Offer> {
        let index = self.offers.iter().position(|was| same_place(was, &offer));
        let told = index.and_then(|index| self.offers.get_mut(index));
        match (kind, told) {
            (Kind::State, Some(told)) => {
                let differs = told.on != offer.on || (offer.on && told.channels != offer.channels);
                *told = offer;
                differs.then_some(offer)
            }
            (Kind::State, None) => {
                self.keep(offer);
                offer.on.then_some(offer)
            }
            (Kind::Listed, Some(told)) => {
                // What the processor was told of its state stands.
                *told = Offer {
                    on: told.on,
                    channels: told.channels,
                    ..offer
                };
                None
            }
            (Kind::Listed, None) => {
                self.keep(offer);
                None
            }
            (Kind::Gone, Some(told)) => {
                let was = *told;
                if let Some(index) = index {
                    self.offers.remove(index);
                }
                was.on.then_some(Offer { on: false, ..was })
            }
            // Only a list that had no room for the offer doesn't know of it,
            // so it goes off to be safe.
            (Kind::Gone, None) => (self.offers.len() == self.offers.capacity())
                .then_some(Offer { on: false, ..offer }),
        }
    }

    /// Adds `offer` as far as the list's room allows, so it never allocates.
    fn keep(&mut self, offer: Offer) {
        if self.offers.len() < self.offers.capacity() {
            self.offers.push(offer);
        }
    }

    /// Reads the block's Set Profile On and Off for `muid`, the responder's,
    /// into the changes that reach the processor at their frames, and
    /// counts them as told. Thread: audio.
    pub(super) fn read(&mut self, muid: Option<Muid>) {
        self.at.clear();
        self.passed = 0;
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
            let Some(told) = offers
                .iter_mut()
                .find(|told| names(told, asked.address, asked.group, asked.profile))
            else {
                continue;
            };
            // A Set Profile Off for a profile that is off changes nothing.
            if !asked.on && !told.on {
                continue;
            }
            let mut now = Offer {
                on: asked.on,
                ..*told
            };
            if asked.on && asked.channels > 0 && matches!(asked.address, Address::Channel(_)) {
                now.channels = asked.channels;
            }
            if at.len() < at.capacity() {
                *told = now;
                at.push((found.frame, now));
            }
        }
    }

    /// Returns the frame of the next Set Profile On or Off that hasn't
    /// reached the processor.
    pub(in crate::engine) fn next_frame(&self) -> Option<u32> {
        self.at.get(self.passed).map(|&(frame, _)| frame)
    }

    /// Passes the processor each Set Profile On and Off at or before
    /// `frame`. Thread: audio.
    pub(in crate::engine) fn pass_until<R: Processor>(&mut self, frame: u32, processor: &mut R) {
        while let Some(&(at, offer)) = self.at.get(self.passed)
            && at <= frame
        {
            // Counted first, so a panic in the processor doesn't pass it
            // again.
            self.passed = self.passed.saturating_add(1);
            processor.profile(&offer);
        }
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
    /// The channels that a Set Profile On asks for at a channel, or 0.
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
}

/// Returns whether `offer` is the one that a request for `requested` at
/// `address` on `group` names, as the responder finds it: the same profile
/// at any level of a standard one, at the same address, and on the same
/// group unless it's the function block's.
pub(super) fn names(offer: &Offer, address: Address, group: u8, requested: ProfileId) -> bool {
    offer.address == address
        && (address == Address::FunctionBlock || offer.group == group)
        && offer.profile.same_profile(requested)
}

#[cfg(test)]
mod tests;
