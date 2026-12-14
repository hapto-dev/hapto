//! The app's own MIDI 2.0 endpoint: what the author asks for, what the
//! plugin fills in, and the endpoint that the app keeps offering while it
//! runs.

// The endpoint that the app keeps offering, on the systems that the app runs
// on.
#[cfg(hapto_app)]
mod offer;
#[cfg(test)]
mod tests;

#[cfg(any(hapto_app, test))]
use hapto_host::Plugin;
#[cfg(any(hapto_app, test))]
use hapto_midi_devices::{BlockDirection, EndpointInfo};
use hapto_midi_devices::{FunctionBlock, Identity};

#[cfg(hapto_app)]
pub(crate) use offer::Offer;

/// The app's own MIDI 2.0 endpoint, which other apps on the computer, such as
/// a DAW, list and open as a device, for [`App::with_endpoint`].
///
/// A DAW that opens the endpoint plays the plugin through it and reads the
/// plugin's MIDI from it, and it reaches the plugin's MIDI-CI replies there,
/// as it would a hardware device's. What the author leaves out comes from the
/// plugin:
///
/// - The name is the app's MIDI name, which
///   [`App::with_midi_name`](crate::App::with_midi_name) sets, or else the
///   plugin's name.
/// - The product instance id is made from the plugin's id, with each
///   character other than an ASCII letter, a digit, `-` and `_` made a `-`.
///   A second copy of the app that runs at once adds `-2`, a third `-3`, and
///   so on to `-9`.
/// - The device identity is the plugin's MIDI-CI identity
///   ([`Plugin::MIDI_CI`]), or else the manufacturer ID that MIDI reserves for
///   research and development, `0x7D`, with a family, a model and a revision
///   of 0.
/// - One function block, named as the endpoint is, spans the plugin's groups
///   from group 1 ([`PluginInfo::midi_groups`](hapto_host::PluginInfo)). It
///   takes MIDI if the plugin takes MIDI, sends MIDI if the plugin sends
///   MIDI or replies to MIDI-CI, and declares MIDI-CI 1.2 if the plugin
///   replies to MIDI-CI.
///
/// [`App::with_endpoint`]: crate::App::with_endpoint
///
/// # Examples
///
/// An endpoint named apart from the app, with the rest from the plugin:
///
/// ```
/// use hapto_standalone::Endpoint;
///
/// let endpoint = Endpoint::new().with_name("My Synth (MIDI 2.0)");
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Endpoint {
    name: Option<String>,
    product_instance_id: Option<String>,
    identity: Option<Identity>,
    blocks: Vec<FunctionBlock>,
}

impl Endpoint {
    /// Returns an endpoint that takes everything it declares from the plugin,
    /// as [`Endpoint`] says.
    pub fn new() -> Endpoint {
        Endpoint::default()
    }

    /// Returns the endpoint named `name`, up to 98 bytes of UTF-8.
    #[must_use]
    pub fn with_name(mut self, name: impl Into<String>) -> Endpoint {
        self.name = Some(name.into());
        self
    }

    /// Returns the endpoint with `id` as its product instance id, which
    /// every copy of the app then declares, so a second copy that runs at
    /// once offers no endpoint.
    ///
    /// The id is 1 to 42 printable ASCII characters, and on Windows only
    /// letters, digits, `-` and `_`.
    #[must_use]
    pub fn with_product_instance_id(mut self, id: impl Into<String>) -> Endpoint {
        self.product_instance_id = Some(id.into());
        self
    }

    /// Returns the endpoint with `identity` as its device identity, in place
    /// of the plugin's MIDI-CI identity.
    #[must_use]
    pub fn with_identity(mut self, identity: Identity) -> Endpoint {
        self.identity = Some(identity);
        self
    }

    /// Returns the endpoint with `block` after its function blocks, in place
    /// of the one that the plugin would fill in.
    ///
    /// # Examples
    ///
    /// Two blocks, a synth on groups 1 and 2 and its arpeggiator's output on
    /// group 3:
    ///
    /// ```
    /// use hapto_standalone::{BlockDirection, Endpoint, FunctionBlock};
    ///
    /// let mut synth = FunctionBlock::new("Synth", 0, 2, BlockDirection::Bidirectional);
    /// // It replies to MIDI-CI 1.2.
    /// synth.midi_ci_version = 2;
    /// let endpoint = Endpoint::new()
    ///     .with_block(synth)
    ///     .with_block(FunctionBlock::new("Arpeggiator", 2, 1, BlockDirection::Output));
    /// ```
    #[must_use]
    pub fn with_block(mut self, block: FunctionBlock) -> Endpoint {
        self.blocks.push(block);
        self
    }

    /// Returns what the endpoint declares for plugin `P`, with what the
    /// author left out filled in as [`Endpoint`] says, and the product
    /// instance id of the first copy. `name` is the app's MIDI name.
    #[cfg(any(hapto_app, test))]
    pub(crate) fn info<P: Plugin>(&self, name: &str) -> EndpointInfo {
        let name = self.name.clone().unwrap_or_else(|| name.to_owned());
        let id = self
            .product_instance_id
            .clone()
            .unwrap_or_else(|| product_instance_id(P::INFO.id));
        let identity = self.identity.or(P::MIDI_CI).unwrap_or(Identity {
            manufacturer: [0x7D, 0, 0],
            ..Identity::default()
        });
        let mut info = EndpointInfo::new(name.clone(), id, identity);
        info.blocks.clone_from(&self.blocks);
        if info.blocks.is_empty() {
            let (takes, sends) = (P::INFO.midi_input, P::INFO.midi_output);
            let replies = takes && P::MIDI_CI.is_some();
            let direction = match (takes, sends || replies) {
                (true, true) => BlockDirection::Bidirectional,
                (false, _) => BlockDirection::Output,
                (true, false) => BlockDirection::Input,
            };
            let mut block = FunctionBlock::new(name, 0, P::INFO.midi_groups.max(1), direction);
            if replies {
                block.midi_ci_version = 2;
            }
            info.blocks.push(block);
        }
        info
    }

    /// Returns whether every copy of the app declares the same product
    /// instance id, because the author gave it.
    #[cfg(any(hapto_app, test))]
    pub(crate) fn fixes_its_id(&self) -> bool {
        self.product_instance_id.is_some()
    }
}

/// Returns the product instance id of the app's first copy, made from
/// `plugin_id`: each character that isn't an ASCII letter, a digit, `-` or
/// `_` becomes a `-`, cut to 38 characters, which leaves room for a later
/// copy's number. An id with no character becomes `hapto`.
#[cfg(any(hapto_app, test))]
pub(crate) fn product_instance_id(plugin_id: &str) -> String {
    let id: String = plugin_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .take(38)
        .collect();
    if id.is_empty() {
        "hapto".to_owned()
    } else {
        id
    }
}
