//! The MIDI 2.0 registered controllers that a plugin ties to its parameters,
//! and the checks of their declaration.

use std::fmt;

use hapto_params::ParamSet;

/// A MIDI 2.0 registered controller that a plugin reads through one of its
/// parameters, which it declares in its info's
/// [`registered_controllers`](crate::PluginInfo::registered_controllers).
///
/// A registered controller is one that MIDI defines, by a bank and an index
/// in it, such as the 3D sound controllers' azimuth (bank 0x3D, index 0).
/// MIDI 1.0 sends one as an RPN. The declaration ties it to the parameter
/// that the plugin declares under `key`, so the controller moves that
/// parameter in every format.
///
/// The VST3 exporter lists each one through `IMidiMapping2`, on every
/// channel of each of the plugin's event buses, so a host that reads the
/// list can send the controller to its parameter at full resolution. One that
/// a profile claims lists only where the profile is on, once the plugin
/// offers it, as [`Plugin::profiles`](crate::Plugin::profiles) says. Such a
/// host is expected to send the controller's 32 bits as the parameter's 0 to
/// 1, which the parameter takes as it takes the host's automation. Cubase 16
/// sends an RPN there and doesn't update its own display of the parameter, so
/// a host that has read the list is shown each value that it writes to such a
/// parameter in a block. MIDI 2.0's centre (`0x8000_0000`) is then just past
/// the middle of the parameter's normalized range, which is the centre of a
/// linear range and the skew centre of a skewed one.
///
/// The controller's value moves the parameter along its range, so the
/// controller suits a parameter only when its value is a position in a
/// range, as the azimuth's is. Some registered controllers hold a number or
/// an entry of a list in their bits instead, such as the coarse tuning, the
/// pitch bend range or a profile's list of tunings. A parameter reads one of
/// these correctly only if its range matches the controller's encoding, so a
/// plugin usually leaves such a controller out of the list and reads it from
/// its MIDI as [`Message::Registered`].
///
/// Wherever the controller reaches the plugin's MIDI from the host instead,
/// as MIDI 2.0's registered controller or as MIDI 1.0's RPN at 14 bits, which
/// the engine upgrades to 32, the engine moves the parameter in the block
/// that it arrives in, before the processor reads the block, and takes the
/// message out of the block, as a VST3 host's mapping does. The processor
/// reads the controller only through the parameter. That is every format but
/// VST3, and VST3 too when its host sends the RPN through the controller
/// proxies. A relative registered controller, and the MIDI that the plugin
/// sends to its own processor, stay in the block and move nothing.
///
/// - The engine writes the parameter as the plugin's own
///   [`sync`](hapto_params::AudioParams::sync), so the host shows the value
///   and records no automation, because it recorded the message.
/// - A learned controller of the same parameter writes after the route, so
///   learn's value wins in a block that holds both.
/// - A tied controller that follows a Program Change keeps its value when
///   the preset that the Program Change loads arrives at the next tick.
/// - `hapto-midi`'s [`Poly`] reads the fine and coarse tuning (bank 0,
///   indexes 1 and 2), the pitch bend range (index 0), MPE's configuration
///   (index 6) and the per-note pitch bend range (index 7) itself. One that
///   the plugin ties reaches `Poly` only through the parameter, so a voice
///   that should follow it reads the parameter.
///
/// A bool, a choice, or a linear range of at most 4,096 even steps takes the
/// bins of MIDI 2.0's bit scaling: of `n` steps, step `k` is every value from
/// `k * 2^32 / n` up to the next, so each of the Piano Profile's five lid
/// positions owns a fifth of the range. Any other parameter takes the 32 bits
/// as its 0 to 1, as the VST3 host sends them. MIDI 1.0's RPN of index 0 to
/// 31 scales up to 32 bits by zero extension, so its top value is just
/// under the most. A controller that a profile claims moves its parameter
/// only where the profile is on, as the VST3 exporter lists it.
///
/// A plugin with a MIDI-CI identity names each one in MIDI-CI's controller
/// lists, titled as its parameter is, resting at its default, and stepped
/// as the engine steps it, with a choice's labels, as
/// [`Plugin::CONTROLLERS`](crate::Plugin::CONTROLLERS) says.
///
/// [`Message::Registered`]: crate::Message::Registered
/// [`Poly`]: hapto_midi::Poly
///
/// # Examples
///
/// ```
/// use hapto_host::{AuCodes, Category, PluginInfo, RegisteredController};
///
/// // A synth that pans its voices by the 3D sound controllers' azimuth (bank
/// // 0x3D, index 0) through its parameter "azimuth".
/// const INFO: PluginInfo = PluginInfo {
///     name: "Tone",
///     vendor: "Example",
///     url: "",
///     email: "",
///     description: "",
///     version: "0.1.0",
///     id: "com.example.tone",
///     vst3_class_id: [0; 16],
///     au_codes: AuCodes { subtype: *b"tone", manufacturer: *b"Exmp" },
///     category: Category::Instrument,
///     features: &[],
///     layouts: &[],
///     midi_input: true,
///     midi_output: false,
///     midi_groups: 1,
///     note_controllers: &[],
///     registered_controllers: &[RegisteredController::new(0x3D, 0, "azimuth")],
/// };
/// let azimuth = INFO.registered_controllers[0];
/// assert_eq!((azimuth.bank(), azimuth.index(), azimuth.key()), (0x3D, 0, "azimuth"));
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
    /// In a plugin's `INFO` each panic is a compile error. It panics:
    ///
    /// - If `bank` or `index` is past 127.
    /// - For bank 127, index 127, which is MIDI 1.0's null function, so it
    ///   selects no controller.
    /// - For the MPE Profile's bipolar pressure and third dimension (bank
    ///   0x20, indexes 0x20 and 0x21). They carry each note's expression on
    ///   the note's own channel, which one parameter can't hold, so a plugin
    ///   reads them from its MIDI.
    /// - If `key` is empty.
    pub const fn new(bank: u8, index: u8, key: &'static str) -> RegisteredController {
        if bank > 127 || index > 127 {
            panic!("a registered controller's bank and index are each from 0 to 127");
        }
        if bank == 127 && index == 127 {
            panic!(
                "bank 127, index 127 is MIDI 1.0's null function, which selects no \
                 registered controller"
            );
        }
        if bank == 0x20 && (index == 0x20 || index == 0x21) {
            panic!(
                "the MPE Profile's bipolar pressure and third dimension carry each \
                 note's expression on its own channel, which one parameter can't hold, \
                 so read them from MIDI"
            );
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

/// Checks `controllers` by the rules of the info's
/// [`registered_controllers`](crate::PluginInfo::registered_controllers) that
/// hold while compiling, for a plugin that takes MIDI input if `midi_input`.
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
/// Returns every controller whose key names no parameter of `set`, in the
/// order declared. A parameter made at run time is in no set, so a host
/// can't send to it, and its key is refused too.
pub(crate) fn check_keys(
    controllers: &[RegisteredController],
    set: &ParamSet,
) -> Result<(), Untied> {
    let untied: Vec<RegisteredController> = controllers
        .iter()
        .filter(|tied| set.id(tied.key).is_none())
        .copied()
        .collect();
    if untied.is_empty() {
        Ok(())
    } else {
        Err(Untied(untied))
    }
}

/// The registered controllers tied to keys that no declared parameter has,
/// at least one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Untied(pub(crate) Vec<RegisteredController>);

impl fmt::Display for Untied {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("no declared parameter has the key ")?;
        let last = self.0.len().saturating_sub(1);
        for (at, RegisteredController { bank, index, key }) in self.0.iter().enumerate() {
            let join = match at {
                0 => "",
                _ if at == last => " or ",
                _ => ", ",
            };
            write!(
                f,
                "{join}\"{key}\" (registered controller bank {bank:#04X}, index {index:#04X})"
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for Untied {}

#[cfg(test)]
mod tests;
