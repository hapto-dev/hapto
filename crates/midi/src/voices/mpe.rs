//! MPE's zones, for a [`NoteTracker`](super::NoteTracker) that opts in to
//! them.

use crate::values::{Channel, Group};

/// One group's MPE zones, each a count of member channels.
///
/// A zone of none is off. The lower zone's master is channel 1, with its
/// members above, and the upper zone's master is channel 16, with its
/// members below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Zones {
    lower: u8,
    upper: u8,
}

impl Zones {
    /// MPE's default, a lower zone of all 15 other channels.
    pub(super) const LOWER_15: Zones = Zones {
        lower: 15,
        upper: 0,
    };

    /// Returns the master channel of the zone that `channel` is a member of,
    /// if any.
    pub(super) fn master(self, channel: Channel) -> Option<Channel> {
        let index = channel.index();
        if (1..=usize::from(self.lower)).contains(&index) {
            Some(Channel::FIRST)
        } else if (15_usize.saturating_sub(usize::from(self.upper))..15).contains(&index) {
            Some(LAST)
        } else {
            None
        }
    }

    /// Returns the member channels of the zone whose master is `master`, or
    /// none if it is no zone's master.
    pub(super) fn members(self, master: Channel) -> impl Iterator<Item = Channel> {
        let indices = if master == Channel::FIRST {
            1..self.lower.saturating_add(1)
        } else if master == LAST {
            15_u8.saturating_sub(self.upper)..15
        } else {
            0..0
        };
        indices.map(Channel::from_wire)
    }

    /// Sets the zone whose master is `channel` to `members` member channels,
    /// as an MPE Configuration Message does, and shrinks the other zone if
    /// the two would overlap.
    ///
    /// Returns whether `channel` is a zone's master.
    pub(super) fn configure(&mut self, channel: Channel, members: u8) -> bool {
        let members = members.min(15);
        let room = 14_u8.saturating_sub(members);
        if channel == Channel::FIRST {
            self.lower = members;
            if members > 0 {
                self.upper = self.upper.min(room);
            }
        } else if channel == LAST {
            self.upper = members;
            if members > 0 {
                self.lower = self.lower.min(room);
            }
        } else {
            return false;
        }
        true
    }

    /// Returns whether going from these zones to `new` changes a zone that
    /// holds `channel`, as its master or a member, before or after.
    pub(super) fn changes(self, new: Zones, channel: Channel) -> bool {
        let index = channel.index();
        let lower = |zones: Zones| zones.lower > 0 && index <= usize::from(zones.lower);
        let upper = |zones: Zones| {
            zones.upper > 0 && index >= 15_usize.saturating_sub(usize::from(zones.upper))
        };
        (self.lower != new.lower && (lower(self) || lower(new)))
            || (self.upper != new.upper && (upper(self) || upper(new)))
    }
}

const LAST: Channel = Channel::number(16);

/// Every group's zones, for a tracker that follows MPE.
pub(super) type Mpe = [Zones; 16];

/// Returns the master channel of the zone that `channel` of `group` is a
/// member of, when MPE is on.
pub(super) fn master_of(mpe: Option<&Mpe>, group: Group, channel: Channel) -> Option<Channel> {
    mpe?.get(group.index())?.master(channel)
}

#[cfg(test)]
mod tests {
    use super::Zones;
    use crate::Channel;

    fn members(zones: Zones) -> Vec<(u8, Option<u8>)> {
        (1..=16)
            .map(|number| {
                let master = zones.master(Channel::number(number));
                (number, master.map(|channel| channel.wire() + 1))
            })
            .filter(|(_, master)| master.is_some())
            .collect()
    }

    #[test]
    fn the_default_zone_is_the_lower_with_every_other_channel() {
        let zones = members(Zones::LOWER_15);
        assert_eq!(zones.len(), 15);
        assert_eq!(zones.first(), Some(&(2, Some(1))));
        assert_eq!(zones.last(), Some(&(16, Some(1))));
    }

    #[test]
    fn a_configuration_message_shrinks_the_zone_it_would_overlap() {
        let mut zones = Zones::LOWER_15;
        assert!(zones.configure(Channel::number(16), 3), "the upper master");
        let members: Vec<u8> = zones
            .members(Channel::number(16))
            .map(Channel::wire)
            .collect();
        assert_eq!(members, [12, 13, 14], "channels 13 to 15");
        assert_eq!(zones.master(Channel::number(13)), Some(Channel::number(16)));
        assert_eq!(zones.master(Channel::number(12)), Some(Channel::FIRST));
        assert_eq!(zones.master(Channel::number(14)), Some(Channel::number(16)));
        assert_eq!(
            zones,
            Zones {
                lower: 11,
                upper: 3
            }
        );
        // A zone of no members is off.
        zones.configure(Channel::FIRST, 0);
        assert_eq!(zones.master(Channel::number(2)), None);
        assert_eq!(zones.members(Channel::FIRST).count(), 0);
        assert!(!zones.configure(Channel::number(5), 4));
        assert_eq!(zones.members(Channel::number(5)).count(), 0);
    }

    #[test]
    fn a_change_touches_the_channels_of_the_zone_it_changes_before_and_after() {
        let old = Zones { lower: 7, upper: 0 };
        let touched = |new: Zones| -> Vec<u8> {
            let channels = (1..=16).filter(|&n| old.changes(new, Channel::number(n)));
            channels.collect()
        };
        assert_eq!(touched(old), [] as [u8; 0]);
        assert_eq!(touched(Zones { lower: 7, upper: 3 }), [13, 14, 15, 16]);
        assert_eq!(
            touched(Zones { lower: 3, upper: 0 }),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert_eq!(
            touched(Zones { lower: 0, upper: 0 }),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
    }
}
