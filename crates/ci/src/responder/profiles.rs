//! The responder's answers to Profile Configuration, and the reports of what
//! changed.

use core::mem;

use super::{Device, Offer, ProfileChange, Responder};
use crate::{Address, Body, Message, Muid, ProfileId, ProfileIds, nak};

/// A report that a responder sends to every device.
#[derive(Clone, Copy)]
enum Report {
    Enabled,
    Disabled,
    Added,
    Removed,
}

impl Responder {
    /// Answers a Profile Inquiry. One at the function block gets a reply for
    /// each channel and group that has offers, each on its own group, and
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

    /// Answers Set Profile On or Off with the reports of what the device did.
    ///
    /// Another profile that the change turned on or off is reported first,
    /// so a profile that another replaces is reported off before the new one
    /// is reported on. The requested profile is reported last, on or off as
    /// the device left it, even if that didn't change.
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
        self.report_changes(&before, &after, Some(&offer), self.inquired, out);
        if let Some(now) = after.iter().find(|now| now.same_place(&offer)) {
            let kind = if now.on {
                Report::Enabled
            } else {
                Report::Disabled
            };
            self.report(now, kind, out);
        }
        self.offers = after;
        self.scratch.offers = before;
    }

    /// Answers a Profile Details Inquiry. Target `0x00` gets the number of
    /// channels in use and the most, as the common rules for profiles lay
    /// them out, and the device answers the rest.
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
        let found = if target == 0x00 {
            let in_use = if offer.on { offer.channels } else { 0 };
            for value in [in_use, offer.max_channels] {
                data.extend([(value & 0x7F) as u8, (value >> 7 & 0x7F) as u8]);
            }
            true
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
    /// one that a Set Profile On or Off named. Added and Removed Reports go
    /// out only if `lists` is set.
    pub(super) fn report_changes(
        &mut self,
        before: &[Offer],
        after: &[Offer],
        named: Option<&Offer>,
        lists: bool,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let is_named = |offer: &Offer| named.is_some_and(|named| named.same_place(offer));
        for gone in before
            .iter()
            .filter(|was| !after.iter().any(|is| is.same_place(was)))
        {
            if gone.on {
                self.report(gone, Report::Disabled, out);
            }
            if lists {
                self.report(gone, Report::Removed, out);
            }
        }
        // Off before on, so that a profile that another replaces is reported
        // off first.
        for turn_on in [false, true] {
            for is in after.iter().filter(|is| is.on == turn_on && !is_named(is)) {
                let was = before.iter().find(|was| was.same_place(is));
                if was.is_some_and(|was| was.on != turn_on) {
                    let kind = if turn_on {
                        Report::Enabled
                    } else {
                        Report::Disabled
                    };
                    self.report(is, kind, out);
                }
            }
        }
        for new in after
            .iter()
            .filter(|is| !before.iter().any(|was| was.same_place(is)))
        {
            if lists {
                self.report(new, Report::Added, out);
            }
            if new.on && !is_named(new) {
                self.report(new, Report::Enabled, out);
            }
        }
    }

    /// Sends a report about `offer` to every device.
    fn report(&mut self, offer: &Offer, kind: Report, out: &mut impl FnMut(u8, &[u8])) {
        let profile = offer.profile;
        let channels = match offer.address {
            Address::Channel(_) => offer.channels,
            Address::Group | Address::FunctionBlock => 0,
        };
        let body = match kind {
            Report::Enabled => Body::ProfileEnabled { profile, channels },
            Report::Disabled => Body::ProfileDisabled { profile, channels },
            Report::Added => Body::ProfileAdded { profile },
            Report::Removed => Body::ProfileRemoved { profile },
        };
        let group = if offer.address == Address::FunctionBlock {
            self.config.first_group
        } else {
            offer.group
        };
        let report = Message::new(group, offer.address, self.muid, Muid::BROADCAST, body);
        self.emit(&report, out);
    }
}
