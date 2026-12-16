//! The controllers that learn shares with the plugin instead of taking them.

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

use hapto_midi::{Channel, Group};

use crate::Control;
use crate::parse::Message;

/// The control changes that learn shares with the plugin on the channels of
/// the groups that it names, so that they reach the plugin whatever the user
/// has learned.
///
/// A MIDI-CI profile can require a plugin to respond to some controllers,
/// such as the Piano Profile's sustain pedal (64), while the user's mappings
/// use them too. Learn takes a controller that it uses out of the block in
/// some cases, such as a mapped one while
/// [`Config::exclusive`](crate::Config::exclusive) is on, one that it captures
/// while a remap is armed, and a remap's own controller once the user has
/// taught the remap another. A shared controller stays in the block, and learn
/// still does what it does with it:
///
/// - A message that drives a target moves the target, and the plugin reads it
///   too, even while learn is exclusive.
/// - A message that learn captures while a target is armed stays too. Learn
///   still captures it, so the user can learn a shared controller as any
///   other.
/// - A [`Remap`](crate::Remap)'s own controller still plays the remap after
///   the user teaches it another, so both controllers play it.
/// - A message that plays a remap on another controller reaches the plugin as
///   itself, and then as the remap's own controller, at the same frame. So an
///   expression pedal (11) that the user teaches to the sustain pedal still
///   moves the expression too. While a target is armed, a message that learn
///   captures gets no copy, unless the copy is a footswitch's release, as
///   before. The block's room is fixed, so when it's short, the earliest
///   copies are dropped and counted, as any message that finds no room is. So
///   a remap that gets a copy ends the block at its latest value, and a block
///   with no room left drops every copy.
/// - A message of a remap on its own controller, such as a pedal reversed on
///   it, plays the remap as before, with no copy. It plays the remap while
///   learn captures it too.
///
/// Only the channels named here change. Learn treats a shared controller on
/// any other channel as it treats any controller.
///
/// A plugin on `hapto-host` names them in `Plugin::shared_controllers`, which
/// the engine reads at each tick, so the list can follow a profile as it turns
/// on and off. There the engine's read at the next tick replaces a list that
/// the plugin sets itself. Elsewhere
/// [`Learn::set_shared`](crate::Learn::set_shared) sets it. Nothing is shared
/// by default. With an empty list, learn's audio side takes the same early
/// return as before, and where it goes on to remove or rewrite messages, each
/// message gets one more check, which finds the list empty.
///
/// # Examples
///
/// A piano that keeps the Piano Profile's controllers on channel 1 of group 1
/// while its user teaches the expression pedal (11) to a parameter:
///
/// ```
/// use hapto_learn::{Config, Control, Learn, Mapping, SharedControllers, Source};
/// use hapto_midi::{Channel, Group};
#[doc = include_str!("../doc/setup.rs")]
/// let mut config = Config::default();
/// config.exclusive = true;
/// let (mut learn, mut audio) = Learn::new(&set, config);
/// learn.map(gain, Mapping::new(Source::any(Control::Cc(11))))?;
///
/// let mut shared = SharedControllers::new();
/// shared.share(Group::FIRST, Channel::FIRST, [7, 11, 64, 66, 67, 72, 74]);
/// learn.set_shared(&shared);
///
/// // The pedal moves the gain, and the plugin reads it too.
/// let mut events = block(&[(11, 127)]);
/// audio.process(&mut events);
/// assert_eq!(set.value(gain), 1.0);
/// assert_eq!(events.as_slice().len(), 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SharedControllers {
    /// Each channel that shares a controller, by its place among the 256,
    /// with a bit for each controller that it shares. In the order of their
    /// places, and none without a bit, so two lists that share the same
    /// controllers are equal.
    channels: Vec<(u8, u128)>,
}

impl SharedControllers {
    /// Creates a list that shares nothing.
    ///
    /// The [`SharedControllers`] example fills one.
    pub const fn new() -> Self {
        SharedControllers {
            channels: Vec::new(),
        }
    }

    /// Shares `controllers` on `channel` of `group`, beside those that it
    /// shares already.
    ///
    /// # Panics
    ///
    /// When a controller is past 127, the last control change.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::SharedControllers;
    /// use hapto_midi::{Channel, Group};
    ///
    /// // The footswitches, 64 to 69, on channel 10 of group 2.
    /// let mut shared = SharedControllers::new();
    /// shared.share(Group::number(2), Channel::number(10), 64..=69);
    /// assert!(shared.contains(Group::number(2), Channel::number(10), 66));
    /// assert!(!shared.contains(Group::number(2), Channel::number(9), 66));
    /// ```
    pub fn share(
        &mut self,
        group: Group,
        channel: Channel,
        controllers: impl IntoIterator<Item = u8>,
    ) {
        let mut bits = 0_u128;
        for controller in controllers {
            assert!(
                controller < 128,
                "controller {controller} is past 127, the last control change, so share only \
                 control changes"
            );
            bits |= bit(controller).unwrap_or(0);
        }
        if bits == 0 {
            return;
        }
        let place = place(group, channel);
        match self.channels.binary_search_by_key(&place, |&(at, _)| at) {
            Ok(found) => {
                if let Some((_, held)) = self.channels.get_mut(found) {
                    *held |= bits;
                }
            }
            Err(at) => self.channels.insert(at, (place, bits)),
        }
    }

    /// Returns whether `controller` is shared on `channel` of `group`.
    pub fn contains(&self, group: Group, channel: Channel, controller: u8) -> bool {
        bit(controller).is_some_and(|bit| self.bits(place(group, channel)) & bit != 0)
    }

    /// Returns whether it shares nothing.
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    /// Shares nothing again, and keeps its room, so a list that is filled
    /// again at each tick allocates nothing until it grows.
    pub fn clear(&mut self) {
        self.channels.clear();
    }

    /// Returns whether `message` is a control change that it shares.
    pub(crate) fn holds(&self, message: &Message) -> bool {
        let Control::Cc(controller) = message.control else {
            return false;
        };
        let (group, channel) = (
            Group::from_wire(message.group),
            Channel::from_wire(message.channel),
        );
        self.contains(group, channel, controller)
    }

    /// The bits of the controllers that the channel at `place` shares.
    fn bits(&self, place: u8) -> u128 {
        let found = self.channels.binary_search_by_key(&place, |&(at, _)| at);
        found
            .ok()
            .and_then(|found| self.channels.get(found))
            .map_or(0, |&(_, bits)| bits)
    }
}

/// Returns a channel's place among the 256, which is below 256 because a
/// group and a channel are each below 16.
fn place(group: Group, channel: Channel) -> u8 {
    group.wire().wrapping_mul(16).wrapping_add(channel.wire())
}

/// Returns the bit of `controller`, or `None` past 127.
fn bit(controller: u8) -> Option<u128> {
    1_u128.checked_shl(u32::from(controller))
}
