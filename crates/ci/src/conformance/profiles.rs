//! The suite's checks of Profile Configuration.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::{NOBODY_S, Outcome, Port, Suite, read};
use crate::{Address, Body, ProfileId, nak};

/// A profile that a device listed in a Reply to Profile Inquiry.
#[derive(Clone, Copy, Debug)]
struct Listed {
    group: u8,
    address: Address,
    profile: ProfileId,
    on: bool,
}

impl<P: Port + ?Sized> Suite<'_, P> {
    /// Runs the checks of Profile Configuration, or records them as skipped
    /// for a device that doesn't announce it.
    pub(super) fn profiles(&mut self, announced: bool) {
        if !announced {
            return self.skip_profiles();
        }
        let listed = self.profile_inquiry();
        self.channel_counts(&listed);
        self.unoffered_profile();
        self.on_and_off(&listed);
    }

    /// Sends a Profile Inquiry to the function block, and returns the
    /// profiles that the replies list.
    fn profile_inquiry(&mut self) -> Vec<Listed> {
        let replies = self.exchange(Address::FunctionBlock, self.them, Body::ProfileInquiry);
        let me = self.me;
        let mut listed = Vec::new();
        let mut order = Vec::new();
        for message in replies.iter().filter_map(read) {
            let Body::ProfileReply { enabled, disabled } = message.body else {
                continue;
            };
            if message.destination != me {
                continue;
            }
            order.push((message.group, message.address));
            for (on, ids) in [(true, enabled), (false, disabled)] {
                listed.extend(ids.iter().map(|profile| Listed {
                    group: message.group,
                    address: message.address,
                    profile,
                    on,
                }));
            }
        }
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
        self.record(
            "A Profile Inquiry at the function block gets the channels' replies, then the \
             groups', then the function block's",
            "the common rules for profiles, section 2.4",
            outcome,
        );
        listed
    }

    /// Asks for the number of channels of each profile at a channel.
    fn channel_counts(&mut self, listed: &[Listed]) {
        const RULE: &str = "A Profile Details Inquiry for the number of channels gets 4 \
                            bytes that agree with the profile's state";
        const SOURCE: &str = "the common rules for profiles, section 2.5.1";
        let mut outcome = Outcome::Skipped("the device offers no profile at a channel".into());
        for profile in listed
            .iter()
            .filter(|listed| matches!(listed.address, Address::Channel(_)))
        {
            let found = self.channel_count(profile);
            match (&outcome, found) {
                (Outcome::Failed(_), _) => {}
                (Outcome::Warned(_), Outcome::Passed) => {}
                (_, found) => outcome = found,
            }
        }
        self.record(RULE, SOURCE, outcome);
    }

    /// Asks for the number of channels of one profile.
    fn channel_count(&mut self, listed: &Listed) -> Outcome {
        let body = Body::DetailsInquiry {
            profile: listed.profile,
            target: 0,
        };
        let replies = self.exchange_at(listed.group, listed.address, body);
        let me = self.me;
        let answer = replies.iter().filter_map(read).find(|message| {
            message.destination == me
                && matches!(
                    message.body,
                    Body::DetailsReply { target: 0, .. } | Body::Nak(_)
                )
        });
        let name = describe(listed);
        let Some(answer) = answer else {
            return Outcome::Warned(format!("{name}: neither a reply nor a NAK came back"));
        };
        let Body::DetailsReply { data, .. } = answer.body else {
            return Outcome::Warned(format!(
                "{name}: a NAK, though a profile of several channels must answer"
            ));
        };
        let [a, b, c, d] = data else {
            return Outcome::Failed(format!("{name}: {} bytes instead of 4", data.len()));
        };
        let in_use = u16::from(*a) | u16::from(*b) << 7;
        let most = u16::from(*c) | u16::from(*d) << 7;
        if in_use > most {
            Outcome::Failed(format!(
                "{name}: {in_use} channels in use of at most {most}"
            ))
        } else if listed.on == (in_use == 0) {
            let state = if listed.on { "on" } else { "off" };
            Outcome::Failed(format!("{name}: {state} with {in_use} channels in use"))
        } else {
            Outcome::Passed
        }
    }

    /// Asks the device to turn on a profile that no device offers.
    fn unoffered_profile(&mut self) {
        let body = Body::SetProfileOn {
            profile: NOBODY_S,
            channels: 1,
        };
        let replies = self.exchange(Address::Channel(0), self.them, body);
        let enabled = replies.iter().filter_map(read).any(|message| {
            matches!(message.body, Body::ProfileEnabled { profile, .. } if profile == NOBODY_S)
        });
        let outcome = if enabled {
            Outcome::Failed("the device reported the profile on".into())
        } else {
            self.expect_nak(&replies, 0x22, nak::PROFILE_NOT_SUPPORTED, false)
        };
        self.record(
            "Set Profile On for a profile that the device doesn't offer gets NAK 0x04",
            "the common rules for profiles, section 2.6",
            outcome,
        );
    }

    /// Turns each listed profile off and on again, or on and off, and checks
    /// that each request gets a report.
    fn on_and_off(&mut self, listed: &[Listed]) {
        let mut outcome = Outcome::Skipped("the device offers no profile".into());
        for profile in listed {
            let found = match self.turn(profile, !profile.on) {
                Ok(true) => self.turn(profile, profile.on).map(|_| ()),
                // The device couldn't turn it, so it's still as it was.
                Ok(false) => Ok(()),
                Err(reason) => Err(reason),
            };
            match found {
                Err(reason) => {
                    outcome = Outcome::Failed(reason);
                    break;
                }
                Ok(()) => outcome = Outcome::Passed,
            }
        }
        self.record(
            "Set Profile On and Off each get a Profile Enabled or Disabled Report",
            "the common rules for profiles, sections 2.6 and 2.7",
            outcome,
        );
    }

    /// Asks the device to turn a profile on or off, and returns whether its
    /// report says that it did.
    fn turn(&mut self, listed: &Listed, on: bool) -> Result<bool, String> {
        let channels = match listed.address {
            Address::Channel(_) => 1,
            Address::Group | Address::FunctionBlock => 0,
        };
        let profile = listed.profile;
        let body = if on {
            Body::SetProfileOn { profile, channels }
        } else {
            Body::SetProfileOff { profile }
        };
        let replies = self.exchange_at(listed.group, listed.address, body);
        let them = self.them;
        let report = replies.iter().filter_map(read).find_map(|message| {
            let at = message.source == them && message.address == listed.address;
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

    /// Records each profile check as skipped, for a device that doesn't
    /// announce Profile Configuration.
    fn skip_profiles(&mut self) {
        let reason = "the device doesn't announce Profile Configuration";
        for (rule, source) in [
            (
                "A Profile Inquiry at the function block gets the channels' replies, then \
                 the groups', then the function block's",
                "the common rules for profiles, section 2.4",
            ),
            (
                "Set Profile On and Off each get a Profile Enabled or Disabled Report",
                "the common rules for profiles, sections 2.6 and 2.7",
            ),
        ] {
            self.record(rule, source, Outcome::Skipped(reason.into()));
        }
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
