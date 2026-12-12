//! The MIDI 2.0 registered controllers that a plugin ties to its parameters,
//! and the rules that their declaration keeps.

use std::fmt;

use hapto_params::ParamSet;

/// A MIDI 2.0 registered controller that a plugin reads through one of its
/// parameters, which it declares in
/// [`PluginInfo::registered_controllers`](crate::PluginInfo::registered_controllers).
///
/// A registered controller is one that MIDI defines, by a bank and an index
/// in it, such as the channel's fine tuning (bank 0, index 1). MIDI 1.0
/// sends one as an RPN. The declaration ties it to the parameter that the
/// plugin declares under `key`, so a host that routes controllers to
/// parameters moves that parameter with it.
///
/// The VST3 exporter lists each one through `IMidiMapping2`, on every
/// channel of each of the plugin's event buses, so a host that reads the
/// list sends the controller to its parameter at full resolution. The host
/// sends the controller's 32 bits as the parameter's 0 to 1, which the
/// parameter takes as it takes the host's automation. So the controller's
/// centre lands at the middle of the parameter's normalized range, which is
/// the centre of a linear range and the skew centre of a skewed one.
///
/// When a host sends the controller as MIDI 1.0's RPN instead, through the
/// controller proxies, it reaches the plugin's MIDI as
/// [`Message::Registered`](crate::Message::Registered) at 14 bits, and the
/// parameter doesn't move. The other exporters don't read the declaration
/// yet, so through them the controller arrives in the plugin's MIDI alone.
///
/// # Examples
///
/// ```
/// use hapto_host::RegisteredController;
///
/// // A synth that reads the channel's fine and coarse tuning (bank 0,
/// // indexes 1 and 2) through its parameters "fine" and "coarse".
/// const TUNING: &[RegisteredController] = &[
///     RegisteredController::new(0, 1, "fine"),
///     RegisteredController::new(0, 2, "coarse"),
/// ];
/// assert_eq!((TUNING[1].index(), TUNING[1].key()), (2, "coarse"));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegisteredController {
    bank: u8,
    index: u8,
    key: &'static str,
}

impl RegisteredController {
    /// Returns registered controller `index` of `bank`, tied to the
    /// parameter declared under `key`.
    ///
    /// # Panics
    ///
    /// If `bank` or `index` is past 127, or `key` is empty. In a plugin's
    /// `INFO` the panic is a compile error.
    pub const fn new(bank: u8, index: u8, key: &'static str) -> RegisteredController {
        if bank > 127 || index > 127 {
            panic!("a registered controller's bank and index are each from 0 to 127");
        }
        if key.is_empty() {
            panic!(
                "a registered controller is tied to a parameter by its key, \
                 so give the key that the parameter is declared under"
            );
        }
        RegisteredController { bank, index, key }
    }

    /// Returns its bank, from 0 to 127.
    pub const fn bank(&self) -> u8 {
        self.bank
    }

    /// Returns its index in its bank, from 0 to 127.
    pub const fn index(&self) -> u8 {
        self.index
    }

    /// Returns the key of the parameter that it is tied to.
    pub const fn key(&self) -> &'static str {
        self.key
    }
}

/// Checks `controllers` by the rules of
/// [`PluginInfo::registered_controllers`](crate::PluginInfo::registered_controllers)
/// that hold while compiling, for a plugin that takes MIDI input if
/// `midi_input`.
pub(super) const fn check_registered(midi_input: bool, controllers: &[RegisteredController]) {
    if !midi_input && !controllers.is_empty() {
        panic!("a plugin reads registered controllers from MIDI, so set `midi_input`");
    }
    let mut index = 0;
    while index < controllers.len() {
        let (bank, number, key) = (
            controllers[index].bank,
            controllers[index].index,
            controllers[index].key,
        );
        let mut earlier = 0;
        while earlier < index {
            let before = controllers[earlier];
            if before.bank == bank && before.index == number {
                panic!(
                    "a plugin declares the same registered controller twice, \
                     so remove one of the two from `registered_controllers`"
                );
            }
            if same(before.key, key) {
                panic!(
                    "a plugin ties two registered controllers to one parameter, \
                     so tie each to a parameter of its own"
                );
            }
            earlier += 1;
        }
        index += 1;
    }
}

/// Returns whether `one` and `two` are the same text, as `==` does where a
/// `const fn` can't call it.
const fn same(one: &str, two: &str) -> bool {
    let (one, two) = (one.as_bytes(), two.as_bytes());
    if one.len() != two.len() {
        return false;
    }
    let mut at = 0;
    while at < one.len() {
        if one[at] != two[at] {
            return false;
        }
        at += 1;
    }
    true
}

/// Checks that the key of each of `controllers` names a parameter of `set`.
/// The engine calls it as it builds an instance, because a plugin declares
/// its parameters only then.
///
/// # Errors
///
/// Returns the first controller whose key names no parameter of `set`. A
/// parameter made at run time is in no set, so a host can't send to it, and
/// its key is refused too.
pub(crate) fn check_keys(
    controllers: &[RegisteredController],
    set: &ParamSet,
) -> Result<(), Untied> {
    match controllers.iter().find(|tied| set.id(tied.key).is_none()) {
        Some(&controller) => Err(Untied(controller)),
        None => Ok(()),
    }
}

/// A registered controller tied to a key that no declared parameter has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Untied(pub(crate) RegisteredController);

impl fmt::Display for Untied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let RegisteredController { bank, index, key } = self.0;
        write!(
            f,
            "registered controller {bank}:{index} is tied to key \"{key}\", which no declared \
             parameter has"
        )
    }
}

impl std::error::Error for Untied {}

#[cfg(test)]
mod tests;
