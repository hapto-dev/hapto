//! Where a binding listens.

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

use std::fmt;

use hapto_midi::Key;

use crate::field::Field;
use crate::parse::Message;

/// The kind of message a binding listens to, and its number.
///
/// # Examples
///
/// ```
/// use hapto_learn::{Control, Source};
///
/// // The kinds a binding can listen to.
/// let knob = Control::Cc(74);
/// let fine_knob = Control::Nrpn(300);
/// let key = Control::Note(60);
/// assert!(Source::any(knob).is_valid() && Source::any(fine_knob).is_valid());
/// assert!(Source::any(key).is_valid());
/// // A controller number is 7 bits.
/// assert!(!Source::any(Control::Cc(200)).is_valid());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Control {
    /// A control change, 0 to 127, from MIDI 1.0 or MIDI 2.0.
    ///
    /// Controllers 96 to 101 are never bound. The upgrade to MIDI 2.0 takes
    /// the address bytes, 98 to 101, to select an RPN or NRPN, and increment
    /// and decrement, 96 and 97, step a number's value rather than set a
    /// position, so a binding on them would jump its target.
    ///
    /// Data entry, 6 and 38, is part of an RPN or NRPN while a number is
    /// selected on its channel. With none selected the upgrade passes it on
    /// as controllers, as a fader box may send them, so it binds as any
    /// other. That departs from MIDI 2.0's Default Translation, which drops
    /// it.
    ///
    /// Controllers 0 and 32 select the bank the next program change carries.
    /// MIDI 2.0 tells a receiver to ignore them, since its program change
    /// carries the bank, and Hapto does not: the upgrade passes MIDI 1.0's on
    /// as controllers too, so a fader or a button a controller sends on them
    /// learns and plays as any other.
    ///
    /// A binding reads only its own controller, so a MIDI 1.0 14-bit pair
    /// plays at 7 bits through the bound byte. In the cases that
    /// [`Learn::poll`](crate::Learn::poll) names, that is the high byte (below
    /// 32). Open: now that the exporters deliver MIDI, a binding could read
    /// both bytes.
    Cc(u8),
    /// A non-registered (assignable) parameter number, 0 to 16383. In MIDI
    /// 1.0 it is an NRPN, assembled from controllers 99, 98, 6 and 38. In
    /// MIDI 2.0 it is an assignable controller numbered bank × 128 + index.
    Nrpn(u16),
    /// A note, 0 to 127.
    ///
    /// A note-on writes its velocity and a note-off writes nothing. A MIDI 1.0
    /// note-on at velocity 0 is a note-off; a MIDI 2.0 one is a note-on, as
    /// the MIDI 2.0 specification reads it, and writes 0.0.
    Note(u8),
}

impl Control {
    /// The kind's number in a packed word, a dispatch key or a staged
    /// capture.
    pub(crate) fn kind(self) -> u64 {
        match self {
            Control::Cc(_) => 0,
            Control::Nrpn(_) => 1,
            Control::Note(_) => 2,
        }
    }

    /// The control of the kind [`kind`](Self::kind) numbers `kind`, with
    /// `number`; `None` for a number no kind has or one too large for it.
    pub(crate) fn from_kind(kind: u64, number: u16) -> Option<Control> {
        match kind {
            0 => u8::try_from(number).ok().map(Control::Cc),
            1 => Some(Control::Nrpn(number)),
            2 => u8::try_from(number).ok().map(Control::Note),
            _ => None,
        }
    }

    pub(crate) fn number(self) -> u16 {
        match self {
            Control::Cc(number) | Control::Note(number) => u16::from(number),
            Control::Nrpn(number) => number,
        }
    }

    fn in_range(self) -> bool {
        match self {
            Control::Cc(number) | Control::Note(number) => number <= 127,
            Control::Nrpn(number) => number <= 16383,
        }
    }

    /// Returns whether this is a controller that is never bound, as
    /// [`Control::Cc`] says.
    pub(crate) const fn never_binds(self) -> bool {
        matches!(self, Control::Cc(96..=101))
    }
}

/// Names the control as a musician does: "CC 20", "NRPN 300", or a note by its
/// key, with middle C as "note C4".
impl fmt::Display for Control {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Control::Cc(number) => write!(f, "CC {number}"),
            Control::Nrpn(number) => write!(f, "NRPN {number}"),
            Control::Note(number) => match Key::new(number) {
                Some(key) => write!(f, "note {key}"),
                None => write!(f, "note {number}"),
            },
        }
    }
}

/// Where a binding listens: a control, and the UMP group and channel it
/// must arrive on, each `None` for any. Two controllers on different
/// groups stay apart.
///
/// # Examples
///
/// ```
/// use hapto_learn::{Control, Source};
///
/// // Controller 7 on the second channel of the first group only.
/// let source = Source { control: Control::Cc(7), group: Some(0), channel: Some(1) };
/// assert!(source.is_valid());
/// assert_ne!(source, Source::any(Control::Cc(7)));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Source {
    /// What it listens to.
    pub control: Control,
    /// The UMP group, 0 to 15, or `None` for any. In VST3 the group is the
    /// event bus index.
    pub group: Option<u8>,
    /// The channel, 0 to 15, or `None` for any.
    pub channel: Option<u8>,
}

impl Source {
    /// `control` on any group and any channel.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Control, Source};
    ///
    /// let source = Source::any(Control::Cc(7));
    /// assert_eq!((source.group, source.channel), (None, None));
    /// ```
    pub fn any(control: Control) -> Self {
        Source {
            control,
            group: None,
            channel: None,
        }
    }

    /// Whether every number is in range: a control's number for its kind,
    /// a group and a channel 0 to 15.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Control, Source};
    ///
    /// // A hand-edited number is checked before it becomes a mapping.
    /// let source = Source { control: Control::Cc(7), group: None, channel: Some(16) };
    /// assert!(!source.is_valid());
    /// assert!(Source { channel: Some(15), ..source }.is_valid());
    /// ```
    pub fn is_valid(&self) -> bool {
        self.control.in_range()
            && self.group.is_none_or(|group| group < 16)
            && self.channel.is_none_or(|channel| channel < 16)
    }

    pub(crate) fn key(&self) -> u64 {
        key(self.control, self.group, self.channel)
    }

    /// Returns whether it listens to `message`.
    pub(crate) fn hears(&self, message: &Message) -> bool {
        self.control == message.control && self.is_on(message.group, message.channel)
    }

    /// Returns whether it listens to `channel` of `group`, each from 0 to 15.
    pub(crate) fn is_on(&self, group: u8, channel: u8) -> bool {
        self.group.is_none_or(|ours| ours == group)
            && self.channel.is_none_or(|ours| ours == channel)
    }

    /// Returns whether a message could reach both it and `other`.
    pub(crate) fn overlaps(&self, other: &Source) -> bool {
        let meets = |ours: Option<u8>, theirs: Option<u8>| match (ours, theirs) {
            (Some(ours), Some(theirs)) => ours == theirs,
            _ => true,
        };
        self.control == other.control
            && meets(self.group, other.group)
            && meets(self.channel, other.channel)
    }
}

/// Names the source as a musician does: its control, then its channel and its
/// group, counted from 1, where it has them.
///
/// The first group goes unnamed, because MIDI from a device without groups
/// arrives there. A capture always takes its message's group, so almost every
/// name would otherwise end in "group 1".
///
/// # Examples
///
/// ```
/// use hapto_learn::{Control, Source};
///
/// let any = Source::any(Control::Cc(20));
/// assert_eq!(any.to_string(), "CC 20");
///
/// // The second channel of the first group, then of the third.
/// let second = Source { group: Some(0), channel: Some(1), ..any };
/// assert_eq!(second.to_string(), "CC 20 on channel 2");
/// let third = Source { group: Some(2), ..second };
/// assert_eq!(third.to_string(), "CC 20 on channel 2, group 3");
///
/// // A note goes by its key's name.
/// assert_eq!(Source::any(Control::Note(60)).to_string(), "note C4");
/// ```
impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let from_one = |number: u8| u16::from(number) + 1;
        let channel = self.channel.map(from_one);
        let group = self.group.filter(|&group| group != 0).map(from_one);
        write!(f, "{}", self.control)?;
        match (channel, group) {
            (None, None) => Ok(()),
            (Some(channel), None) => write!(f, " on channel {channel}"),
            (None, Some(group)) => write!(f, " on group {group}"),
            (Some(channel), Some(group)) => write!(f, " on channel {channel}, group {group}"),
        }
    }
}

/// The dispatch table's sort key: kind, number, group, channel, with "any"
/// before every group and channel. Kind and number take the high bits, so
/// every key for one control is one run of the table.
pub(crate) fn key(control: Control, group: Option<u8>, channel: Option<u8>) -> u64 {
    // Low bits first. "Any" is 0 and group or channel n is n + 1, which takes
    // five bits.
    const CHANNEL: Field = Field::lowest(5);
    const GROUP: Field = Field::above(CHANNEL, 5);
    const NUMBER: Field = Field::above(GROUP, 14);
    const KIND: Field = Field::above(NUMBER, 2);
    let any_first = |field: Option<u8>| field.map_or(0, |value| u64::from(value) + 1);
    KIND.put(control.kind())
        | NUMBER.put(u64::from(control.number()))
        | GROUP.put(any_first(group))
        | CHANNEL.put(any_first(channel))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn fields() -> impl Iterator<Item = Option<u8>> + Clone {
        std::iter::once(None).chain((0..16).map(Some))
    }

    /// Edge numbers of every kind, so a shift that lets one field run into
    /// the next shows as a collision.
    fn controls() -> Vec<Control> {
        let sevens = [0, 1, 2, 63, 64, 65, 126, 127];
        let fourteens = [0, 1, 2, 127, 128, 8191, 8192, 16382, 16383];
        let mut controls: Vec<Control> = sevens.iter().map(|&n| Control::Cc(n)).collect();
        controls.extend(fourteens.iter().map(|&n| Control::Nrpn(n)));
        controls.extend(sevens.iter().map(|&n| Control::Note(n)));
        controls
    }

    #[test]
    fn a_control_goes_by_its_kind_and_number_and_a_note_by_its_key() {
        let names = [
            (Control::Cc(0), "CC 0"),
            (Control::Cc(127), "CC 127"),
            (Control::Nrpn(300), "NRPN 300"),
            (Control::Nrpn(16383), "NRPN 16383"),
            (Control::Note(0), "note C-1"),
            (Control::Note(60), "note C4"),
            (Control::Note(61), "note C#4"),
            (Control::Note(127), "note G9"),
            // Out of range, so no key has a name for it.
            (Control::Note(200), "note 200"),
        ];
        for (control, name) in names {
            assert_eq!(control.to_string(), name);
            assert_eq!(Source::any(control).to_string(), name);
        }
    }

    #[test]
    fn a_source_names_its_channel_and_its_group_but_never_the_first_group() {
        let names = [
            (None, None, "CC 20"),
            (None, Some(0), "CC 20 on channel 1"),
            (None, Some(15), "CC 20 on channel 16"),
            (Some(0), None, "CC 20"),
            (Some(0), Some(1), "CC 20 on channel 2"),
            (Some(1), None, "CC 20 on group 2"),
            (Some(15), Some(1), "CC 20 on channel 2, group 16"),
            // Out of range, where the name is only a number.
            (Some(255), Some(255), "CC 20 on channel 256, group 256"),
        ];
        for (group, channel, name) in names {
            let control = Control::Cc(20);
            let source = Source {
                control,
                group,
                channel,
            };
            assert_eq!(source.to_string(), name);
        }
    }

    #[test]
    fn keys_are_unique_and_sort_by_kind_number_then_any_first() {
        let mut seen = HashSet::new();
        let mut sources = Vec::new();
        for control in controls() {
            for group in fields() {
                for channel in fields() {
                    let source = Source {
                        control,
                        group,
                        channel,
                    };
                    assert!(source.is_valid());
                    assert!(seen.insert(source.key()), "{source:?} collides");
                    sources.push(source);
                }
            }
        }
        let order = |source: &Source| {
            let any_first = |field: Option<u8>| field.map_or(0, |value| u16::from(value) + 1);
            (
                source.control,
                any_first(source.group),
                any_first(source.channel),
            )
        };
        for pair in sources.windows(2) {
            assert_eq!(
                pair[0].key().cmp(&pair[1].key()),
                order(&pair[0]).cmp(&order(&pair[1])),
                "{:?} against {:?}",
                pair[0],
                pair[1]
            );
        }
        let mut by_key = sources.clone();
        by_key.sort_by_key(Source::key);
        let mut by_fields = sources;
        by_fields.sort_by_key(order);
        assert_eq!(by_key, by_fields);
    }
}
