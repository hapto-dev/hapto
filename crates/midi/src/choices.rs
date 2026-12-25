//! A key and a channel as the values of a choice parameter.

use hapto_params::{Choices, Labels};

use crate::{Channel, Key};

/// Every key by name, C-1 to G9, so that a parameter can be a
/// `Choice<Key>`, which a host shows as a menu of keys. A key's index is its
/// MIDI number.
///
/// Typed text is read only as one of these names, in any ASCII case, so "C#4"
/// is read and "Db4" and "61" are not.
///
/// # Examples
///
/// A sampler's root key, which starts at middle C:
///
/// ```
/// use hapto_midi::Key;
/// use hapto_params::{Choice, ChoiceDecl, Declarer, ParamSet, Params};
///
/// struct Sampler {
///     root: Choice<Key>,
/// }
///
/// impl Params for Sampler {
///     fn declare(p: &mut Declarer) -> Self {
///         let middle_c = Key::C4;
///         Sampler {
///             root: p.add(ChoiceDecl::new("root", "Root key", middle_c)),
///         }
///     }
/// }
///
/// let (set, sampler) = ParamSet::declare::<Sampler>()?;
/// assert_eq!(sampler.root.get(), Key::C4);
/// let root = set.decl(sampler.root.id());
/// assert_eq!(root.format_real(61.0), "C#4");
/// assert_eq!(root.parse_real("a4", 60.0), Some(69.0));
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
#[cfg_attr(docsrs, doc(cfg(feature = "params")))]
impl Choices for Key {
    const LABELS: Labels = Labels::from_fn(128, |index| Key::from_index(index).to_string());

    fn from_index(index: usize) -> Self {
        Key::from_wire(index.min(127) as u8)
    }

    fn index(self) -> usize {
        usize::from(self.wire())
    }
}

/// The 16 channels, "1" to "16", so that a parameter can be a
/// `Choice<Channel>`.
///
/// # Examples
///
/// ```
/// use hapto_midi::Channel;
/// use hapto_params::{Choices, Kind, ParamDecl};
///
/// const CHANNEL: ParamDecl =
///     ParamDecl::new("channel", "Channel", Kind::Choice(Channel::LABELS), 0.0);
/// assert_eq!(CHANNEL.format_real(9.0), "10");
/// assert_eq!(Channel::from_index(9), Channel::number(10));
/// ```
#[cfg_attr(docsrs, doc(cfg(feature = "params")))]
impl Choices for Channel {
    const LABELS: Labels = Labels::from_fn(16, |index| Channel::from_index(index).to_string());

    fn from_index(index: usize) -> Self {
        Channel::from_wire(index.min(15) as u8)
    }

    fn index(self) -> usize {
        Channel::index(self)
    }
}

#[cfg(test)]
mod tests {
    use hapto_params::{Kind, ParamDecl, ParamSet};

    use super::*;
    use crate::key_name;

    #[test]
    fn a_key_s_labels_are_the_names_that_key_name_gives() {
        let labels: Vec<String> = Key::LABELS.iter().map(Into::into).collect();
        let names: Vec<String> = (0..128u8).map(|key| key_name(f32::from(key))).collect();
        assert_eq!(labels, names);
        assert_eq!((names[0].as_str(), names[127].as_str()), ("C-1", "G9"));
    }

    #[test]
    fn a_channel_s_labels_count_from_1_to_16() {
        let labels: Vec<String> = Channel::LABELS.iter().map(Into::into).collect();
        let numbers: Vec<String> = (1..=16).map(|number| number.to_string()).collect();
        assert_eq!(labels, numbers);
    }

    /// Checks that `E`'s index and its value lead back to each other, and
    /// that an index past the last label gives the last value.
    fn maps_both_ways<E: Choices + PartialEq + std::fmt::Debug>() {
        let last = E::LABELS.len() - 1;
        for index in 0..=last {
            assert_eq!(E::from_index(index).index(), index);
        }
        for past in [last + 1, 255, 256, usize::MAX] {
            assert_eq!(E::from_index(past), E::from_index(last));
        }
    }

    #[test]
    fn an_index_and_its_value_lead_back_to_each_other() {
        maps_both_ways::<Key>();
        maps_both_ways::<Channel>();
    }

    #[test]
    fn a_set_takes_the_labels_and_binds_the_types() {
        let set = ParamSet::from_decls([
            ParamDecl::new("key", "Key", Kind::Choice(Key::LABELS), 60.0),
            ParamDecl::new("channel", "Channel", Kind::Choice(Channel::LABELS), 9.0),
        ])
        .expect("labels that keep the rules");
        let key: hapto_params::Choice<Key> = set.bind("key").expect("a key");
        let channel: hapto_params::Choice<Channel> = set.bind("channel").expect("a channel");
        assert_eq!((key.get(), channel.get()), (Key::C4, Channel::number(10)));
    }
}
