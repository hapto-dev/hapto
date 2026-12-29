//! Which control changes have another function, or none, because of the user's
//! mappings.

use hapto_midi::{Channel, Group};

use super::Learn;
use crate::{Control, TargetId};

impl Learn {
    /// Returns each control change on `channel` of `group` that the user's
    /// mappings give another function, with the target whose mapping does it.
    ///
    /// - A mapping reassigns the controller that it listens to, even if the
    ///   plugin still reads that controller too.
    /// - A [`Remap`](crate::Remap)'s own controller is reassigned once the user
    ///   teaches the remap another control, because it no longer plays the
    ///   remap. While the plugin shares it, as [`shared`](Self::shared)
    ///   returns, it still does, so it isn't reassigned.
    /// - A remap that the user teaches its own controller reassigns it only if
    ///   a curve changes its values, as a reversed pedal's does.
    ///
    /// Notes and NRPNs aren't control changes, so it returns none of them. A
    /// mapping that waits for a target not registered yet reassigns nothing. A
    /// controller that several mappings reassign comes once for each. Bank
    /// select (0 and 32) and data entry (6 and 38) are returned as any other
    /// controller is, although learn still lets a program change's bank and an
    /// RPN's value through.
    ///
    /// Unmapping each target that it returns gives every controller there its
    /// function back.
    ///
    /// The examples of `Plugin::profiles` in `hapto-host` include a synth that
    /// turns MIDI-CI's Default Control Change Mapping Profile off with it.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Control, Learn, Mapping, Remap, Source};
    /// use hapto_midi::{Channel, Group};
    #[doc = include_str!("../../doc/setup.rs")]
    /// const SUSTAIN: Remap = Remap::new("sustain", 64);
    ///
    /// let mut config = Config::default();
    /// config.remaps = vec![SUSTAIN];
    /// let (mut learn, _audio) = Learn::new(&set, config);
    /// let reassigned = |learn: &Learn| -> Vec<_> {
    ///     learn.reassigned_controllers(Group::FIRST, Channel::FIRST).collect()
    /// };
    /// learn.map(gain, Mapping::new(Source::any(Control::Cc(7))))?;
    /// assert_eq!(reassigned(&learn), [(gain.into(), 7)]);
    ///
    /// // Controller 4 plays the sustain pedal, so 64 plays nothing.
    /// learn.map(SUSTAIN, Mapping::new(Source::any(Control::Cc(4))))?;
    /// let (gain, pedal) = (gain.into(), SUSTAIN.into());
    /// assert_eq!(reassigned(&learn), [(gain, 7), (pedal, 4), (pedal, 64)]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn reassigned_controllers(
        &self,
        group: Group,
        channel: Channel,
    ) -> impl Iterator<Item = (TargetId, u8)> {
        let here = self
            .mappings()
            .filter(move |(_, mapping)| mapping.source.is_on(group.wire(), channel.wire()));
        here.flat_map(move |(target, mapping)| {
            let taught = match mapping.source.control {
                Control::Cc(controller) => Some(controller),
                Control::Nrpn(_) | Control::Note(_) => None,
            };
            let (taught, own) = match target {
                TargetId::Remap(remap) if taught == Some(remap.controller()) => {
                    (taught.filter(|_| !mapping.curve.is_identity()), None)
                }
                TargetId::Remap(remap) => {
                    let own = remap.controller();
                    let shared = self.shared.contains(group, channel, own);
                    (taught, (!shared).then_some(own))
                }
                TargetId::Param(_) | TargetId::Custom(_) | TargetId::RunTime(_) => (taught, None),
            };
            [taught, own]
                .into_iter()
                .flatten()
                .map(move |controller| (target, controller))
        })
    }
}
