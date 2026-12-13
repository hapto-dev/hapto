//! What learn does for a remap alone: what plays it now, reversing it and
//! giving it back its own controller. A controller that the user taught to a
//! remap does nothing else, so it's here too that a mapping loses its
//! controller to another.

use super::Learn;
use crate::{Control, LearnError, Mapping, Remap, Source, TargetId};

impl Learn {
    /// Returns what plays `remap` now: the mapping that the user taught it,
    /// or its own controller on any group and channel.
    ///
    /// Returns `None` while another target keeps its own controller from it,
    /// which is another remap, or any target if
    /// [`Config::exclusive`](crate::Config::exclusive) is on. Returns `None`
    /// too for a remap that isn't in [`Config::remaps`](crate::Config::remaps).
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Control, Learn, Mapping, Remap, Source};
    #[doc = include_str!("../../doc/setup.rs")]
    /// const SUSTAIN: Remap = Remap::new("sustain", 64);
    /// const SOFT: Remap = Remap::new("soft", 67);
    ///
    /// let mut config = Config::default();
    /// config.remaps = vec![SUSTAIN, SOFT];
    /// let (mut learn, _audio) = Learn::new(&set, config);
    /// let own = Mapping::new(Source::any(Control::Cc(64)));
    /// assert_eq!(learn.played_by(SUSTAIN), Some(own));
    ///
    /// let pedal = Mapping::new(Source::any(Control::Cc(4)));
    /// learn.map(SUSTAIN, pedal)?;
    /// assert_eq!(learn.played_by(SUSTAIN), Some(pedal));
    ///
    /// // The soft pedal takes the sustain pedal's own controller.
    /// learn.unmap(SUSTAIN);
    /// learn.map(SOFT, own)?;
    /// assert_eq!(learn.played_by(SUSTAIN), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn played_by(&self, remap: Remap) -> Option<Mapping> {
        let target = TargetId::Remap(remap);
        self.takes(target).ok()?;
        if let Some(mapping) = self.mappings.get(&target) {
            return Some(*mapping);
        }
        let taken = !self.clashing(target, remap.own().source).is_empty();
        (!taken).then(|| remap.own())
    }

    /// Reverses the values of the controller that plays `remap`, for a pedal
    /// that sends its highest value while it's up, or stops reversing them. The
    /// remap stays reversed when the user teaches it another controller. While
    /// no controller plays it, this does nothing.
    ///
    /// The plugin reads the reversed value once the controller next moves. So
    /// a pedal that reads as down when it's reversed stays down until the user
    /// presses it once.
    ///
    /// # Errors
    ///
    /// Returns [`LearnError::UnknownTarget`] for a remap that isn't in
    /// [`Config::remaps`](crate::Config::remaps), and [`LearnError::Full`]
    /// when its own controller plays it and the table is full.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Learn, Remap};
    #[doc = include_str!("../../doc/setup.rs")]
    /// const SUSTAIN: Remap = Remap::new("sustain", 64);
    ///
    /// let mut config = Config::default();
    /// config.remaps = vec![SUSTAIN];
    /// let (mut learn, _audio) = Learn::new(&set, config);
    /// learn.set_reversed(SUSTAIN, true)?;
    /// let reversed = learn.played_by(SUSTAIN).ok_or("its own controller")?;
    /// assert!(reversed.curve.is_inverted());
    ///
    /// learn.set_reversed(SUSTAIN, false)?;
    /// assert!(learn.is_empty(), "its own controller, not reversed");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_reversed(&mut self, remap: Remap, reversed: bool) -> Result<(), LearnError> {
        let target = TargetId::Remap(remap);
        self.takes(target)?;
        let Some(mut mapping) = self.played_by(remap) else {
            return Ok(());
        };
        if mapping.curve.is_inverted() == reversed {
            return Ok(());
        }
        mapping.curve = mapping.curve.with_invert(reversed);
        if mapping == remap.own() {
            self.mappings.remove(&target);
        } else {
            self.check(target, &mapping)?;
            self.insert(target, mapping);
        }
        self.publish();
        self.saved_changed();
        Ok(())
    }

    /// Gives `remap` its own controller back, not reversed, and takes that
    /// controller from the targets that kept it from the remap. An arm on the
    /// remap ends.
    ///
    /// [`unmap`](Self::unmap) removes the remap's mapping alone, so no
    /// controller plays the remap while another target keeps its own one.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Control, Learn, Mapping, Remap, Source};
    #[doc = include_str!("../../doc/setup.rs")]
    /// const SUSTAIN: Remap = Remap::new("sustain", 64);
    /// const SOFT: Remap = Remap::new("soft", 67);
    ///
    /// let mut config = Config::default();
    /// config.remaps = vec![SUSTAIN, SOFT];
    /// let (mut learn, _audio) = Learn::new(&set, config);
    /// // The two pedals swap.
    /// learn.map(SUSTAIN, Mapping::new(Source::any(Control::Cc(67))))?;
    /// learn.map(SOFT, Mapping::new(Source::any(Control::Cc(64))))?;
    ///
    /// // The sustain pedal takes 64 back, so the soft pedal plays 67 again.
    /// learn.reset(SUSTAIN);
    /// assert!(learn.is_empty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn reset(&mut self, remap: Remap) {
        let target = TargetId::Remap(remap);
        if self.takes(target).is_err() {
            return;
        }
        let before = self.mappings.len();
        self.take_from_others(target, remap.own().source);
        self.mappings.remove(&target);
        if self.mappings.len() != before {
            self.publish();
            self.saved_changed();
        }
        self.edited(target);
    }

    /// The other targets that can't have their controller while `target` has
    /// `source`, because one message could reach both, and one of the two is a
    /// remap. A remap's own controller may also drive any target that isn't a
    /// remap, unless learn is exclusive.
    pub(super) fn clashing(&self, target: TargetId, source: Source) -> Vec<TargetId> {
        let doubles = |remap: Remap, source: Source| {
            let own = Control::Cc(remap.controller());
            source.control == own && !self.config.exclusive
        };
        let TargetId::Remap(remap) = target else {
            // Only the remaps, which are few, so a load of many mappings takes
            // a time in proportion to their number.
            let remaps = self.config.remaps.iter().map(|&remap| {
                let target = TargetId::Remap(remap);
                (remap, target, self.mappings.get(&target))
            });
            return remaps
                .filter(|(remap, _, mapping)| {
                    mapping.is_some_and(|mapping| {
                        !doubles(*remap, mapping.source) && mapping.source.overlaps(&source)
                    })
                })
                .map(|(_, target, _)| target)
                .collect();
        };
        let mappings = self.mappings.iter();
        mappings
            .filter(|&(&other, mapping)| {
                let doubled = doubles(remap, source) && !matches!(other, TargetId::Remap(_));
                other != target && !doubled && mapping.source.overlaps(&source)
            })
            .map(|(&other, _)| other)
            .collect()
    }

    /// Takes the controller of `target`'s mapping of `source` from each
    /// target that [`clashing`](Self::clashing) returns. Unpublished.
    pub(super) fn take_from_others(&mut self, target: TargetId, source: Source) {
        for other in self.clashing(target, source) {
            self.mappings.remove(&other);
            // The next poll closes its burst.
            if let Some(custom) = self.custom(other) {
                custom.staging = None;
            }
        }
    }
}

/// Panics if two of `remaps` have one key or one controller, because a page
/// and a block couldn't tell them apart.
pub(super) fn check(remaps: &[Remap]) {
    for (place, remap) in remaps.iter().enumerate() {
        for other in &remaps[..place] {
            assert!(
                remap.key() != other.key(),
                "two remaps have the key {:?}, so give each one a key of its own",
                remap.key()
            );
            assert!(
                remap.controller() != other.controller(),
                "two remaps, {:?} and {:?}, have controller {}, so name one of them",
                other.key(),
                remap.key(),
                remap.controller()
            );
        }
    }
}
