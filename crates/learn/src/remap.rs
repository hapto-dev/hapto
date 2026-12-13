//! Remaps, which let a user replace a controller that the plugin reads, such
//! as its sustain pedal, with another one: the type that names one, and what
//! the audio thread does with each message because of them.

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

use hapto_ump::scale::unit_to_32;
use hapto_ump::{ChannelMessage, ChannelVoice, Event, Origin};

use crate::parse::{Message, Value};
use crate::{Control, Curve, Mapping, Source, TargetId};

/// A controller that the plugin reads, such as its sustain pedal (64), and that
/// the user may replace with another one.
///
/// Learn rewrites the other one's messages into the plugin's own, so the plugin
/// reads 64 whichever controller the user's pedal sends, and needs no code for
/// it. A remap is one of learn's targets, so it's armed, mapped and saved as a
/// parameter is. A plugin names its remaps in `Plugin::REMAPS`, and a page
/// shows one with `useRemap`.
///
/// Its own controller plays a remap until the user teaches it another. Then:
///
/// - Each message of the taught controller becomes one of the remap's own
///   controller, at the same frame, on the same group and channel, and at
///   full resolution. The mapping's curve changes its value, so
///   [`inverted`](Curve::inverted) reverses a pedal.
/// - The remap's own controller is removed from the block on the groups and
///   channels that the mapping listens to. If the user taught it to another
///   remap, it plays that one, so two pedals can swap.
/// - The taught controller does nothing else. Teaching it to a remap takes it
///   from what it drove before, and teaching it to any other target takes it
///   from the remap.
///
/// Until the user teaches the remap another controller, its own one may drive
/// other targets too, unless [`Config::exclusive`](crate::Config::exclusive) is
/// on.
///
/// A controller that the plugin shares
/// ([`SharedControllers`](crate::SharedControllers)) stays in the block on
/// its channels, whichever remap it plays or is the own controller of. So
/// there a controller that the user taught to a remap also reaches the plugin
/// as itself, and two swapped pedals each play both remaps.
///
/// A pedal that's down while its controller changes stays down in the plugin
/// until the new controller moves.
///
/// # Examples
///
/// A foot pedal that sends controller 4 plays the plugin's sustain pedal:
///
/// ```
/// use hapto_learn::{Config, Control, Learn, Mapping, Remap, Source};
/// use hapto_ump::ChannelMessage;
#[doc = include_str!("../doc/setup.rs")]
/// const SUSTAIN: Remap = Remap::new("sustain", 64);
///
/// let mut config = Config::default();
/// config.remaps = vec![SUSTAIN];
/// let (mut learn, mut audio) = Learn::new(&set, config);
/// learn.map(SUSTAIN, Mapping::new(Source::any(Control::Cc(4))))?;
///
/// let mut events = block(&[(4, 127)]);
/// audio.process(&mut events);
/// let played = events.as_slice()[0].channel_voice().ok_or("a message")?;
/// let pressed = ChannelMessage::ControlChange {
///     controller: 64,
///     value: u32::MAX,
/// };
/// assert_eq!(played.message, pressed);
///
/// // Controller 64 plays nothing until the user forgets controller 4.
/// let mut events = block(&[(64, 127)]);
/// audio.process(&mut events);
/// assert!(events.as_slice().is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[doc(alias = "sustain")]
#[doc(alias = "pedal")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Remap {
    key: &'static str,
    controller: u8,
}

impl Remap {
    /// Creates a remap whose own controller is `controller`. A page and a
    /// saved project use its `key`. The [`Remap`] example makes one.
    ///
    /// # Panics
    ///
    /// When `key` is empty, or `controller` isn't a controller that learn
    /// binds: it's above 119, where the channel mode messages are, or 96 to
    /// 101, which select and step a parameter number. In a constant, the
    /// build fails.
    pub const fn new(key: &'static str, controller: u8) -> Remap {
        assert!(!key.is_empty(), "a remap needs a key");
        assert!(
            controller < 120 && !Control::Cc(controller).never_binds(),
            "a remap's own controller is from 0 to 119 and isn't one of 96 to 101, which select \
             and step a parameter number"
        );
        Remap { key, controller }
    }

    /// Returns its key.
    pub const fn key(&self) -> &'static str {
        self.key
    }

    /// Returns its own controller, which plays it until the user teaches it
    /// another.
    pub const fn controller(&self) -> u8 {
        self.controller
    }

    /// Its own controller on any group and channel, not reversed.
    pub(crate) fn own(self) -> Mapping {
        Mapping::new(Source::any(Control::Cc(self.controller)))
    }
}

/// What remaps make of a message.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Fate {
    /// It plays a remap, so it becomes the remap's own controller.
    Plays(Play),
    /// It's the own controller of a remap that another controller plays.
    Displaced,
}

/// How a message plays a remap.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Play {
    /// The remap's own controller.
    controller: u8,
    curve: Curve,
    coarse: bool,
}

impl Play {
    /// Returns whether `message` is of the remap's own controller, as the
    /// messages of a pedal reversed on its own controller are.
    pub(crate) fn is_own(self, message: &Message) -> bool {
        message.control == Control::Cc(self.controller)
    }

    /// Returns `event`, which `message` was read from, as the remap's own
    /// controller, or `None` if the mapping gets no value from it, such as a
    /// fine NRPN mapping from a high byte alone.
    pub(crate) fn event(self, event: &Event, message: &Message) -> Option<Event> {
        let learned = message.value.normalized(self.coarse)?;
        // A coarse mapping reads a high byte as the whole value.
        let coarse = self.coarse && matches!(message.value, Value::Nrpn { .. });
        let value = match event.channel_voice()?.message {
            ChannelMessage::ControlChange { value, .. }
            | ChannelMessage::AssignableController { value, .. }
                if self.curve.is_identity() && !coarse =>
            {
                value
            }
            _ => unit_to_32(self.curve.apply(learned)),
        };
        let played = ChannelVoice {
            group: message.group,
            channel: message.channel,
            message: ChannelMessage::ControlChange {
                controller: self.controller,
                value,
            },
        };
        Some(Event {
            // A control change has no low byte that may still come.
            origin: match event.origin {
                Origin::Midi1HighByte => Origin::Midi1,
                origin => origin,
            },
            ..played.event(event.offset)
        })
    }
}

/// The messages that remaps affect, in the table that the audio thread reads.
#[derive(Debug, Clone, Default)]
pub(crate) struct Fates {
    /// What becomes of each source's messages, with the sources that play a
    /// remap first. They're few, one or two for each mapped remap.
    sources: Box<[(Source, Fate)]>,
}

impl Fates {
    /// Returns what the remaps in `mappings` make of each message.
    pub(crate) fn new<'a>(mappings: impl Iterator<Item = (TargetId, &'a Mapping)>) -> Fates {
        let mut sources = Vec::new();
        let mut displaced = Vec::new();
        for (target, mapping) in mappings {
            let TargetId::Remap(remap) = target else {
                continue;
            };
            let play = Play {
                controller: remap.controller,
                curve: mapping.curve,
                coarse: mapping.coarse,
            };
            sources.push((mapping.source, Fate::Plays(play)));
            let own = Source {
                control: Control::Cc(remap.controller),
                ..mapping.source
            };
            displaced.push((own, Fate::Displaced));
        }
        sources.append(&mut displaced);
        Fates {
            sources: sources.into_boxed_slice(),
        }
    }

    /// Returns whether no remap affects any message.
    pub(crate) fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    /// Returns what remaps make of `message`, or `None` if they leave it
    /// alone.
    pub(crate) fn of(&self, message: &Message) -> Option<Fate> {
        let mut sources = self.sources.iter();
        // A remap's own controller that plays another remap is found as that.
        sources
            .find(|(source, _)| source.hears(message))
            .map(|&(_, fate)| fate)
    }
}
