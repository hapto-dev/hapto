//! The suite's checks of Profile Configuration.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::{NOBODY_S, Outcome, Port, Suite, read};
use crate::profiles::{CHANNELS, Channels};
use crate::{Address, Body, ProfileId};

/// A rule that the suite checks, and where the specifications state it.
type Rule = (&'static str, &'static str);

const INQUIRY: Rule = (
    "A Profile Inquiry at the function block gets the channels' replies, then the groups', \
     then the function block's",
    "the common rules for profiles, section 2.4",
);
const LISTS: Rule = (
    "A Reply to Profile Inquiry lists each profile once, as enabled or as disabled",
    "MIDI-CI section 7.3",
);
const CHANNEL_COUNT: Rule = (
    "A Profile Details Inquiry for the number of channels gets 4 bytes that agree with the \
     profile's state, or a NAK",
    "the common rules for profiles, sections 2.4 and 2.5.1",
);
const UNOFFERED: Rule = (
    "Set Profile On for a profile that the device doesn't offer gets a NAK",
    "the common rules for profiles, section 2.6",
);
const ON_AND_OFF: Rule = (
    "Set Profile On and Off each get a Profile Enabled or Disabled Report",
    "the common rules for profiles, sections 2.6 and 2.7",
);

/// A profile that a device listed in a Reply to Profile Inquiry.
#[derive(Clone, Copy, Debug)]
struct Listed {
    group: u8,
    address: Address,
    profile: ProfileId,
    on: bool,
    /// The channels that it plays on at a channel, as a Profile Details
    /// Inquiry read them, or 1 until one does.
    channels: u16,
}

impl Listed {
    /// Returns whether `other` is the same profile at the same place.
    fn same_place(&self, other: &Listed) -> bool {
        let group = self.address == Address::FunctionBlock || self.group == other.group;
        group && self.address == other.address && self.profile.same_profile(other.profile)
    }
}

impl<P: Port + ?Sized> Suite<'_, P> {
    /// Runs the checks of Profile Configuration, or records them as skipped
    /// for a device that doesn't announce it.
    pub(super) fn profiles(&mut self, announced: bool) {
        if !announced {
            let reason = "the device doesn't announce Profile Configuration";
            for rule in [INQUIRY, LISTS, CHANNEL_COUNT, UNOFFERED, ON_AND_OFF] {
                self.check(rule, Outcome::Skipped(reason.into()));
            }
            return;
        }
        let mut listed = self.profile_inquiry();
        self.channel_counts(&mut listed);
        self.unoffered_profile();
        self.on_and_off(&listed);
    }

    /// Records the check of `rule`.
    fn check(&mut self, rule: Rule, outcome: Outcome) {
        self.record(rule.0, rule.1, outcome);
    }

    /// Sends a Profile Inquiry to the function block, and returns the
    /// profiles that the device's replies list, with the group and the
    /// address of each reply in order.
    ///
    /// A profile that a reply lists twice is kept once, as enabled if either
    /// listing says so, and the last item says where the first one was.
    fn list(&mut self) -> (Vec<Listed>, Vec<(u8, Address)>, Option<String>) {
        let replies = self.exchange(Address::FunctionBlock, self.them, Body::ProfileInquiry);
        let mut listed: Vec<Listed> = Vec::new();
        let mut order = Vec::new();
        let mut twice = None;
        for message in self.to_me(&replies) {
            let Body::ProfileReply { enabled, disabled } = message.body else {
                continue;
            };
            order.push((message.group, message.address));
            let channels = u16::from(matches!(message.address, Address::Channel(_)));
            for (on, ids) in [(true, enabled), (false, disabled)] {
                for profile in ids {
                    let entry = Listed {
                        group: message.group,
                        address: message.address,
                        profile,
                        on,
                        channels,
                    };
                    match listed
                        .iter()
                        .find(|was| was.same_place(&entry) && was.profile == profile)
                    {
                        Some(was) => {
                            let lists = if was.on == on {
                                "twice"
                            } else {
                                "both enabled and disabled"
                            };
                            twice.get_or_insert(format!("{} is listed {lists}", describe(&entry)));
                        }
                        None => listed.push(entry),
                    }
                }
            }
        }
        (listed, order, twice)
    }

    /// Sends a Profile Inquiry to the function block, checks the order of the
    /// replies and their lists, and returns the profiles that they list.
    fn profile_inquiry(&mut self) -> Vec<Listed> {
        let (listed, order, twice) = self.list();
        let rank = |address: &Address| match address {
            Address::Channel(_) => 0,
            Address::Group => 1,
            Address::FunctionBlock => 2,
        };
        let in_order = order.windows(2).all(|pair| match pair {
            [(_, a), (_, b)] => rank(a) <= rank(b),
            _ => true,
        });
        let blocks = order
            .iter()
            .filter(|(_, address)| *address == Address::FunctionBlock);
        let outcome = match order.last() {
            None => Outcome::Failed("no Reply to Profile Inquiry came back".into()),
            Some((_, last)) if *last != Address::FunctionBlock => Outcome::Failed(
                "the last reply isn't the function block's, which ends the replies".into(),
            ),
            Some(_) if blocks.count() > 1 => {
                Outcome::Failed("more than one reply from the function block".into())
            }
            Some(_) if !in_order => Outcome::Failed(
                "the replies don't come channels first, then groups, then the function block"
                    .into(),
            ),
            Some(_) => Outcome::Passed,
        };
        self.check(INQUIRY, outcome);
        let outcome = twice.map_or(Outcome::Passed, Outcome::Failed);
        self.check(LISTS, outcome);
        listed
    }

    /// Sends a Profile Details Inquiry for the number of channels of each
    /// profile at a channel, and keeps the channels that an enabled one
    /// plays on.
    fn channel_counts(&mut self, listed: &mut [Listed]) {
        if self.version() < 2 {
            let reason = "the device sends MIDI-CI version 1, which has no Profile Details Inquiry";
            return self.check(CHANNEL_COUNT, Outcome::Skipped(reason.into()));
        }
        let mut outcome = Outcome::Skipped("the device offers no profile at a channel".into());
        for profile in listed
            .iter_mut()
            .filter(|listed| matches!(listed.address, Address::Channel(_)))
        {
            let (found, in_use) = self.channel_count(profile);
            if profile.on && in_use > 0 {
                profile.channels = in_use;
            }
            match (&outcome, found) {
                (Outcome::Failed(_), _) | (Outcome::Warned(_), Outcome::Passed) => {}
                (_, found) => outcome = found,
            }
        }
        self.check(CHANNEL_COUNT, outcome);
    }

    /// Sends a Profile Details Inquiry for the number of channels of one
    /// profile, and returns what the suite found and the channels in use.
    fn channel_count(&mut self, listed: &Listed) -> (Outcome, u16) {
        let body = Body::DetailsInquiry {
            profile: listed.profile,
            target: CHANNELS,
        };
        let replies = self.exchange_at(listed.group, listed.address, body);
        let reply = self.to_me(&replies).find(|message| {
            matches!(
                message.body,
                Body::DetailsReply {
                    target: CHANNELS,
                    ..
                } | Body::Nak(_)
            )
        });
        let name = describe(listed);
        let data = match reply.map(|reply| reply.body) {
            None => {
                let reason = format!("{name}: neither a reply nor a NAK came back");
                return (Outcome::Warned(reason), 0);
            }
            Some(Body::DetailsReply { data, .. }) => data,
            // A Profile Details Inquiry is optional, so a NAK is a reply.
            Some(_) => return (Outcome::Passed, 0),
        };
        let (in_use, most) = match Channels::read(data) {
            Ok(reply) if data.len() == Channels::LEN => (reply.in_use, reply.max),
            _ => {
                let reason = format!("{name}: {} bytes instead of 4", data.len());
                return (Outcome::Failed(reason), 0);
            }
        };
        let outcome = if in_use > most {
            Outcome::Failed(format!(
                "{name}: {in_use} channels in use of at most {most}"
            ))
        } else if listed.on == (in_use == 0) {
            let state = if listed.on { "on" } else { "off" };
            Outcome::Failed(format!("{name}: {state} with {in_use} channels in use"))
        } else {
            Outcome::Passed
        };
        (outcome, in_use)
    }

    /// Sends Set Profile On for a profile that no device offers.
    fn unoffered_profile(&mut self) {
        let body = Body::SetProfileOn {
            profile: NOBODY_S,
            channels: 1,
        };
        let replies = self.exchange(Address::Channel(0), self.them, body);
        let them = self.them;
        let enabled = replies.iter().filter_map(read).any(|message| {
            message.source == them
                && matches!(message.body, Body::ProfileEnabled { profile, .. } if profile == NOBODY_S)
        });
        let outcome = if enabled {
            Outcome::Failed("the device reported the profile on".into())
        } else {
            self.expect_nak(&replies, 0x22, None, false)
        };
        self.check(UNOFFERED, outcome);
    }

    /// Turns each listed profile off and on again, or on and off, and checks
    /// that each request gets a report. After each, it restores any profile
    /// that the device changed on its own, such as one that the other
    /// replaced.
    fn on_and_off(&mut self, listed: &[Listed]) {
        if listed.is_empty() {
            return self.check(
                ON_AND_OFF,
                Outcome::Skipped("the device offers no profile".into()),
            );
        }
        let mut outcome = Outcome::Passed;
        for profile in listed {
            let turned = match self.turn(profile, !profile.on) {
                Ok(true) => self.turn(profile, profile.on).map(|_| ()),
                // The device couldn't turn it, so it's still as it was.
                Ok(false) => Ok(()),
                Err(reason) => Err(reason),
            };
            if let Err(reason) = turned {
                outcome = Outcome::Failed(reason);
                break;
            }
            if let Some(reason) = self.restore(listed)
                && outcome == Outcome::Passed
            {
                outcome = Outcome::Warned(reason);
            }
        }
        self.check(ON_AND_OFF, outcome);
    }

    /// Turns each profile that isn't as `listed` says back, and returns why
    /// one couldn't be.
    fn restore(&mut self, listed: &[Listed]) -> Option<String> {
        let (now, _, _) = self.list();
        let mut stuck = None;
        for was in listed {
            let moved = now.iter().any(|is| is.same_place(was) && is.on != was.on);
            if moved && self.turn(was, was.on) != Ok(true) {
                let state = if was.on { "on" } else { "off" };
                stuck.get_or_insert(format!("{}: not {state} again", describe(was)));
            }
        }
        stuck
    }

    /// Sends Set Profile On or Off, and returns whether the device's report
    /// says that it made the change.
    fn turn(&mut self, listed: &Listed, on: bool) -> Result<bool, String> {
        let profile = listed.profile;
        let body = match (on, listed.address) {
            (true, Address::Channel(_)) => Body::SetProfileOn {
                profile,
                channels: listed.channels.max(1),
            },
            (true, _) => Body::SetProfileOn {
                profile,
                channels: 0,
            },
            (false, _) => Body::SetProfileOff { profile },
        };
        let replies = self.exchange_at(listed.group, listed.address, body);
        let them = self.them;
        let report = replies.iter().filter_map(read).find_map(|message| {
            let place = message.address == listed.address
                && (listed.address == Address::FunctionBlock || message.group == listed.group);
            let at = message.source == them && place;
            match message.body {
                Body::ProfileEnabled { profile: id, .. } if at && id.same_profile(profile) => {
                    Some(true)
                }
                Body::ProfileDisabled { profile: id, .. } if at && id.same_profile(profile) => {
                    Some(false)
                }
                _ => None,
            }
        });
        let verb = if on { "on" } else { "off" };
        let name = describe(listed);
        report
            .map(|now| now == on)
            .ok_or_else(|| format!("{name}: no report after Set Profile {verb}"))
    }
}

/// Returns a profile's ID and where it is, for a reason.
fn describe(listed: &Listed) -> String {
    let at = match listed.address {
        Address::Channel(channel) => format!("channel {}", channel.saturating_add(1)),
        Address::Group => "the group".into(),
        Address::FunctionBlock => "the function block".into(),
    };
    format!("{:?} at {at} of group {}", listed.profile, listed.group)
}
