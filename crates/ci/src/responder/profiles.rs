//! The responder's replies to Profile Configuration, the reports of what
//! changed, and the details that it sends when they change.

use alloc::vec::Vec;
use core::mem;

use super::{Device, Offer, ProfileChange, Responder};
use crate::profiles::{CHANNELS, Channels, drum_map};
use crate::{Address, Body, Message, Muid, ProfileId, ProfileIds, nak};

/// What a report to every device says about a profile.
#[derive(Clone, Copy)]
enum Notice {
    Enabled,
    Disabled,
    Added,
    Removed,
}

/// Returns `now`, which is off, with `was`'s channel count when `was` was on.
/// A Profile Disabled Report counts the channels that were turned off, and a
/// device may list an offer that is off with none.
fn turned_off(was: &Offer, now: &Offer) -> Offer {
    Offer {
        channels: if was.on { was.channels } else { now.channels },
        ..*now
    }
}

/// The details of an offer as the last tick read them.
#[derive(Debug)]
pub(super) struct ReadDetails {
    offer: Offer,
    /// `None` when the device had none.
    data: Option<Vec<u8>>,
}

/// Returns the details target whose reply `profile` also defines as a
/// notification, which a device sends without an inquiry when its data
/// changes. No other published profile defines one, and the common rules
/// allow none for [`CHANNELS`].
const fn notification_target(profile: ProfileId) -> Option<u8> {
    if profile.same_profile(drum_map::ID) {
        Some(drum_map::DETAILS)
    } else {
        None
    }
}

impl Responder {
    /// Replies to a Profile Inquiry. One at the function block gets a reply
    /// for each channel and group that has offers, each on its own group, and
    /// then the function block's, which always goes out and ends the replies.
    pub(super) fn profile_inquiry<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        device: &D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        self.tick(device, out);
        let offers = mem::take(&mut self.offers);
        if message.address == Address::FunctionBlock {
            let mut places = mem::take(&mut self.scratch.places);
            places.clear();
            places.extend(
                offers
                    .iter()
                    .filter(|offer| offer.address != Address::FunctionBlock)
                    .map(|offer| (offer.group, offer.address)),
            );
            // Channels first, then groups, each in order.
            places.sort_unstable_by_key(|&(group, address)| {
                (address == Address::Group, group, address.to_byte())
            });
            places.dedup();
            for &(group, address) in &places {
                self.profile_reply(message, group, address, &offers, out);
            }
            self.scratch.places = places;
        }
        self.profile_reply(message, message.group, message.address, &offers, out);
        self.offers = offers;
        self.inquired = true;
    }

    /// Sends a Reply to Profile Inquiry with the offers at `address` on
    /// `group`.
    fn profile_reply(
        &mut self,
        inquiry: &Message<'_>,
        group: u8,
        address: Address,
        offers: &[Offer],
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let mut enabled = mem::take(&mut self.scratch.enabled);
        let mut disabled = mem::take(&mut self.scratch.disabled);
        enabled.clear();
        disabled.clear();
        for offer in offers.iter().filter(|offer| offer.is_at(group, address)) {
            if offer.on {
                enabled.push(offer.profile);
            } else {
                disabled.push(offer.profile);
            }
        }
        let reply = Message::new(
            group,
            address,
            self.muid,
            inquiry.source,
            Body::ProfileReply {
                enabled: ProfileIds::new(&enabled),
                disabled: ProfileIds::new(&disabled),
            },
        );
        self.emit(&reply, out);
        self.scratch.enabled = enabled;
        self.scratch.disabled = disabled;
    }

    /// Replies to Set Profile On or Off with the reports of what the device
    /// did.
    ///
    /// Another profile that the change turned on or off is reported first,
    /// so a profile that another replaces is reported off before the new one
    /// is reported on. The requested profile is reported last, on or off as
    /// the device left it, even if that didn't change. A function block's
    /// profile is reported on the request's group, because MIDI-CI sends the
    /// replies to a message at the function block on its group.
    pub(super) fn set_profile<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        profile: ProfileId,
        on: bool,
        channels: u16,
        device: &mut D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        self.tick(&*device, out);
        let Some(offer) = self.find(message, profile) else {
            return self.refuse(message, nak::PROFILE_NOT_SUPPORTED, profile.0, out);
        };
        device.set_profile(&ProfileChange {
            offer,
            requested: profile,
            on,
            channels,
            from: message.source,
        });
        let before = self.reread(&*device);
        let after = mem::take(&mut self.offers);
        self.report_changes(&before, &after, Some(&offer), message.group, out);
        if let Some(now) = after.iter().find(|now| now.same_place(&offer)) {
            if now.on {
                self.report(now, Notice::Enabled, message.group, out);
            } else {
                self.report(
                    &turned_off(&offer, now),
                    Notice::Disabled,
                    message.group,
                    out,
                );
            }
        }
        self.offers = after;
        self.scratch.offers = before;
    }

    /// Replies to a Profile Details Inquiry. Target `0x00` gets the number of
    /// channels in use and the most, as [`Channels`], and the device replies
    /// to the rest. A count that can't be written gets a NAK.
    pub(super) fn details<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        profile: ProfileId,
        target: u8,
        device: &D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        self.tick(device, out);
        let Some(offer) = self.find(message, profile) else {
            return self.refuse(message, nak::PROFILE_NOT_SUPPORTED, profile.0, out);
        };
        let mut data = mem::take(&mut self.scratch.data);
        data.clear();
        let found = if target == CHANNELS {
            // A group's profile plays on its 16 channels, and a function
            // block's on every group's.
            let most = match offer.address {
                Address::Channel(_) => offer.max_channels,
                Address::Group => 16,
                Address::FunctionBlock => u16::from(self.config.groups).saturating_mul(16),
            };
            let in_use = match (offer.on, offer.address) {
                (false, _) => 0,
                (true, Address::Channel(_)) => offer.channels,
                (true, _) => most,
            };
            let reply = Channels { in_use, max: most };
            reply.to_bytes().map(|bytes| data.extend(bytes)).is_ok()
        } else {
            device.details(&offer, target, &mut data)
        };
        if found {
            let reply = self.reply_to(
                message,
                message.address,
                Body::DetailsReply {
                    profile,
                    target,
                    data: &data,
                },
            );
            self.emit(&reply, out);
        } else {
            self.refuse(message, nak::NAK, profile.0, out);
        }
        self.scratch.data = data;
    }

    /// Passes Profile Specific Data to the device, and sends back what it
    /// writes.
    pub(super) fn profile_data<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        profile: ProfileId,
        data: &[u8],
        device: &mut D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        self.tick(&*device, out);
        let Some(offer) = self.find(message, profile) else {
            return self.refuse(message, nak::PROFILE_NOT_SUPPORTED, profile.0, out);
        };
        let mut reply = mem::take(&mut self.scratch.data);
        reply.clear();
        device.profile_data(&offer, data, message.source, &mut reply);
        if !reply.is_empty() {
            let back = self.reply_to(
                message,
                message.address,
                Body::ProfileData {
                    profile,
                    data: &reply,
                },
            );
            self.emit(&back, out);
        }
        self.scratch.data = reply;
    }

    /// Reports each offer that changed from `before` to `after`, except the
    /// one that a Set Profile On or Off named. A function block's offers are
    /// reported on `block`.
    ///
    /// Profile Added and Removed Reports go out only after the responder has
    /// replied to a Profile Inquiry, and Enabled and Disabled Reports always.
    /// An offer that stays on with another channel count gets an Enabled
    /// Report with the new count, because no other message carries it.
    pub(super) fn report_changes(
        &mut self,
        before: &[Offer],
        after: &[Offer],
        named: Option<&Offer>,
        block: u8,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let lists = self.inquired;
        let is_named = |offer: &Offer| named.is_some_and(|named| named.same_place(offer));
        for gone in before
            .iter()
            .filter(|was| !after.iter().any(|is| is.same_place(was)))
        {
            if gone.on {
                self.report(gone, Notice::Disabled, block, out);
            }
            if lists {
                self.report(gone, Notice::Removed, block, out);
            }
        }
        // Off before on, so that a profile that another replaces is reported
        // off first.
        for turn_on in [false, true] {
            for is in after.iter().filter(|is| is.on == turn_on && !is_named(is)) {
                let Some(was) = before.iter().find(|was| was.same_place(is)) else {
                    continue;
                };
                let recounted = turn_on && was.on && was.channels != is.channels;
                if was.on == turn_on && !recounted {
                    continue;
                }
                if turn_on {
                    self.report(is, Notice::Enabled, block, out);
                } else {
                    self.report(&turned_off(was, is), Notice::Disabled, block, out);
                }
            }
        }
        for new in after
            .iter()
            .filter(|is| !before.iter().any(|was| was.same_place(is)))
        {
            if lists {
                self.report(new, Notice::Added, block, out);
            }
            if new.on && !is_named(new) {
                self.report(new, Notice::Enabled, block, out);
            }
        }
    }

    /// Reads the details that a profile also defines as a notification
    /// ([`notification_target`]) for each such offer, and sends those that
    /// changed since the last tick to each initiator that supports them.
    ///
    /// Details that the device has now and didn't have before count as
    /// changed, and so do those of an offer that comes, because a program that
    /// brings the profile back may play another kit. Details that are gone
    /// send nothing, because no message says so. Without an initiator that
    /// supports details it reads nothing and keeps nothing. The first tick
    /// after one comes only keeps what it reads, because nothing changed.
    pub(super) fn report_details<D: Device + ?Sized>(
        &mut self,
        device: &D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        if self.peers.with_details().next().is_none() {
            self.details = None;
            return;
        }
        let first = self.details.is_none();
        let offers = &self.offers;
        self.details.get_or_insert_default().retain(|read| {
            offers
                .iter()
                .any(|offer| offer.same_place_at_any_level(&read.offer))
        });
        for index in 0..self.offers.len() {
            let Some(offer) = self.offers.get(index).copied() else {
                break;
            };
            let Some(target) = notification_target(offer.profile) else {
                continue;
            };
            // An inquiry finds the first of two levels at one place, so no
            // initiator can read the details of the second.
            let mut earlier = self.offers.iter().take(index);
            if earlier.any(|earlier| earlier.same_place_at_any_level(&offer)) {
                continue;
            }
            let mut data = mem::take(&mut self.scratch.data);
            data.clear();
            let found = device.details(&offer, target, &mut data);
            let now = found.then_some(data.as_slice());
            let changed = self.details_changed(&offer, now);
            if changed
                && !first
                && let Some(now) = now
            {
                self.notify_details(&offer, target, now, out);
            }
            self.scratch.data = data;
        }
    }

    /// Keeps `now` as the details of `offer`, and returns whether the last
    /// tick read others, or didn't read any.
    fn details_changed(&mut self, offer: &Offer, now: Option<&[u8]>) -> bool {
        let details = self.details.get_or_insert_default();
        let read = details
            .iter_mut()
            .find(|read| read.offer.same_place_at_any_level(offer));
        match read {
            Some(read) if read.data.as_deref() == now => false,
            Some(read) => {
                read.data = now.map(<[u8]>::to_vec);
                true
            }
            None => {
                details.push(ReadDetails {
                    offer: *offer,
                    data: now.map(<[u8]>::to_vec),
                });
                true
            }
        }
    }

    /// Sends a Reply to Profile Details Inquiry that nobody asked for to each
    /// initiator that supports it. One that can't be written, or that is
    /// larger than an initiator takes, is left out, because a NAK would refuse
    /// an inquiry that the initiator never sent.
    fn notify_details(
        &mut self,
        offer: &Offer,
        target: u8,
        data: &[u8],
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let group = offer.group_or(self.config.first_group);
        for index in 0.. {
            let Some(to) = self.peers.with_details().nth(index) else {
                break;
            };
            let body = Body::DetailsReply {
                profile: offer.profile,
                target,
                data,
            };
            let details = Message::new(group, offer.address, self.muid, to, body);
            self.emit_if_it_fits(&details, out);
        }
    }

    /// Sends a report about `offer` to every device, on `block` for a
    /// function block's offer.
    fn report(
        &mut self,
        offer: &Offer,
        notice: Notice,
        block: u8,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let profile = offer.profile;
        let channels = match offer.address {
            Address::Channel(_) => offer.channels,
            Address::Group | Address::FunctionBlock => 0,
        };
        let body = match notice {
            Notice::Enabled => Body::ProfileEnabled { profile, channels },
            Notice::Disabled => Body::ProfileDisabled { profile, channels },
            Notice::Added => Body::ProfileAdded { profile },
            Notice::Removed => Body::ProfileRemoved { profile },
        };
        let group = offer.group_or(block);
        let report = Message::new(group, offer.address, self.muid, Muid::BROADCAST, body);
        self.emit(&report, out);
    }
}
