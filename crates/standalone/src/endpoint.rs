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
use hapto_midi_devices::{BlockDirection, EndpointError, EndpointInfo};
use hapto_midi_devices::{FunctionBlock, Identity};

/// The MIDI-CI version that the block holding group 1 declares when the
/// plugin replies to MIDI-CI: 1.2.
#[cfg(any(hapto_app, test))]
const MIDI_CI_VERSION: u8 = 2;

/// The longest product instance id that the app makes, which leaves room
/// for each copy's `_1` to `_9` within the 32 characters that Windows MIDI
/// Services keeps.
#[cfg(any(hapto_app, test))]
const MADE_ID_CHARACTERS: usize = 30;

/// The longest function block name, in bytes of UTF-8.
#[cfg(any(hapto_app, test))]
const BLOCK_NAME_BYTES: usize = 91;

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
///   character other than an ASCII letter, a digit and `-` made a `-`, and
///   `_1` after it. One longer than 30 characters is cut and ends in a hash of
///   the plugin's id. A second copy of the app that runs at once has `_2`, a
///   third `_3`, and so on to `_9`. Windows MIDI Services keeps 32 characters
///   of an id, in lower case, so each copy's id stays its own there.
/// - The device identity is the plugin's MIDI-CI identity
///   ([`Plugin::MIDI_CI`]), or else the manufacturer ID that MIDI reserves for
///   research and development, `0x7D`, with a family, a model and a revision
///   of 0. MIDI keeps that ID off products that ship, so the app then says
///   so in a line.
/// - One function block, named as the endpoint is, cut to the 91 bytes that
///   a block's name holds, spans the plugin's groups from group 1
///   ([`PluginInfo::midi_groups`](hapto_host::PluginInfo)). It takes MIDI if
///   the plugin takes MIDI, and sends MIDI if the plugin sends MIDI or
///   replies to MIDI-CI. A UI shows it as a receiver when it sends nothing
///   but MIDI-CI's replies.
/// - The block that holds group 1, where the plugin's MIDI-CI responder
///   replies, declares MIDI-CI 1.2 if the plugin replies to MIDI-CI, unless
///   the author's block declares a version itself.
///
/// The app's other copies' endpoints, whose product instance ids differ in
/// the number alone, stay out of the app's lists, so two copies never read
/// each other's MIDI.
///
/// # Panics
///
/// [`App::run`](crate::App::run) panics, with what to change, when what the
/// author gave can't be declared: a name of more than 98 bytes, a product
/// instance id that the system doesn't take, an identity past its widths, a
/// block past the UMP specification's limits, an identity other than the
/// plugin's MIDI-CI identity, a block other than the one that holds group 1
/// that declares MIDI-CI, or, for a plugin that replies to MIDI-CI, no block
/// that holds group 1.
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
    /// letters, digits, `-` and `_`. Windows MIDI Services keeps its first 32
    /// characters, in lower case. When an endpoint goes, the service also
    /// removes every other endpoint whose id begins with that endpoint's id,
    /// so choose one that no other product's id begins with.
    #[must_use]
    pub fn with_product_instance_id(mut self, id: impl Into<String>) -> Endpoint {
        self.product_instance_id = Some(id.into());
        self
    }

    /// Returns the endpoint with `identity` as its device identity, for a
    /// plugin that names no MIDI-CI identity.
    ///
    /// MIDI-CI's Reply to Discovery declares the plugin's own identity, so a
    /// plugin that names one declares the same here, and
    /// [`App::run`](crate::App::run) panics if `identity` differs from it.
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
    ///
    /// # Panics
    ///
    /// Panics, with what to change, when what the author gave can't be
    /// declared, as [`Endpoint`] lists.
    #[cfg(any(hapto_app, test))]
    pub(crate) fn info<P: Plugin>(&self, name: &str) -> EndpointInfo {
        let plugin = P::INFO.name;
        let name = self.name.clone().unwrap_or_else(|| name.to_owned());
        let id = self
            .product_instance_id
            .clone()
            .unwrap_or_else(|| product_instance_id(P::INFO.id));
        if let (Some(given), Some(own)) = (self.identity, P::MIDI_CI) {
            assert!(
                given == own,
                "{plugin}: Endpoint::with_identity gives an identity other than the plugin's \
                 MIDI-CI identity, which MIDI-CI's Reply to Discovery declares; leave it out, or \
                 give the same"
            );
        }
        let identity = self.identity.or(P::MIDI_CI).unwrap_or(RESEARCH);
        let mut info = EndpointInfo::new(name.clone(), id, identity);
        info.blocks.clone_from(&self.blocks);
        let (takes, sends) = (P::INFO.midi_input, P::INFO.midi_output);
        let replies = takes && P::MIDI_CI.is_some();
        if info.blocks.is_empty() {
            let direction = match (takes, sends || replies) {
                (true, true) => BlockDirection::Bidirectional,
                (false, _) => BlockDirection::Output,
                (true, false) => BlockDirection::Input,
            };
            let mut block = FunctionBlock::new(
                cut(&name, BLOCK_NAME_BYTES),
                0,
                P::INFO.midi_groups.max(1),
                direction,
            );
            if takes && !sends && replies {
                block.ui_hint = BlockDirection::Input;
            }
            info.blocks.push(block);
        }
        declare_midi_ci(plugin, &mut info.blocks, replies);
        if let Err(why) = info.check() {
            panic!(
                "{plugin}: the MIDI 2.0 endpoint can't declare what Endpoint gives: {why}; {}",
                what_to_change(&why)
            );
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

/// The identity of an endpoint whose plugin names no MIDI-CI identity and
/// whose author gives none: the manufacturer ID that MIDI reserves for
/// research and development, with zeros.
#[cfg(any(hapto_app, test))]
pub(crate) const RESEARCH: Identity = Identity {
    manufacturer: [0x7D, 0, 0],
    family: 0,
    model: 0,
    revision: [0; 4],
};

/// Sets the MIDI-CI version of the first of `blocks` that holds group 1,
/// where the plugin's responder replies, if the plugin `replies` and the
/// block declares none.
///
/// # Panics
///
/// Panics if another block declares MIDI-CI, which no responder replies on,
/// or if the plugin replies and no block holds group 1.
#[cfg(any(hapto_app, test))]
fn declare_midi_ci(plugin: &str, blocks: &mut [FunctionBlock], replies: bool) {
    let first = blocks.iter().position(|block| block.first_group == 0);
    for (number, block) in blocks.iter_mut().enumerate() {
        if Some(number) == first && replies {
            if block.midi_ci_version == 0 {
                block.midi_ci_version = MIDI_CI_VERSION;
            }
        } else {
            assert!(
                block.midi_ci_version == 0,
                "{plugin}: the endpoint's block {number}, {:?}, declares MIDI-CI, which only the \
                 block that holds group 1 of a plugin that replies to MIDI-CI may; set its \
                 midi_ci_version to 0",
                block.name
            );
        }
    }
    assert!(
        !replies || first.is_some(),
        "{plugin}: the plugin replies to MIDI-CI on group 1, and no block of the endpoint holds \
         group 1; add one whose first_group is 0"
    );
}

/// Returns what the author changes for `why`, a check of the endpoint that
/// failed.
#[cfg(any(hapto_app, test))]
fn what_to_change(why: &EndpointError) -> &'static str {
    match why {
        EndpointError::Name => {
            "give Endpoint::with_name, or App::with_midi_name, a name of 1 to 98 bytes with no NUL"
        }
        EndpointError::ProductInstanceId => {
            "give Endpoint::with_product_instance_id 1 to 42 ASCII letters, digits, - and _"
        }
        EndpointError::Identity => {
            "give Endpoint::with_identity, or the plugin's MIDI-CI identity, a family and a model \
             of 14 bits and bytes of 7"
        }
        _ => {
            "give Endpoint::with_block at most 32 blocks, each named with 1 to 91 bytes, on groups \
             1 to 16, with a hint within its direction and a MIDI-CI version up to 15"
        }
    }
}

/// Returns `text` cut to `bytes` bytes at most, on a character's boundary.
#[cfg(any(hapto_app, test))]
fn cut(text: &str, bytes: usize) -> String {
    let mut end = text.len().min(bytes);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Returns what the product instance ids of the app's copies begin with, made
/// from `plugin_id`: each character that isn't an ASCII letter, a digit or `-`
/// becomes a `-`. An id longer than [`MADE_ID_CHARACTERS`] is cut and ends in a
/// hash of the whole, so two plugins whose long ids begin alike don't share
/// one. An id with no character becomes `hapto`.
#[cfg(any(hapto_app, test))]
pub(crate) fn product_instance_id(plugin_id: &str) -> String {
    let mut id: String = plugin_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    if id.is_empty() {
        return "hapto".to_owned();
    }
    if id.len() > MADE_ID_CHARACTERS {
        let hash = format!("-{:08x}", fnv1a(plugin_id.as_bytes()));
        id.truncate(MADE_ID_CHARACTERS - hash.len());
        id.push_str(&hash);
    }
    id
}

/// Returns the 32-bit FNV-1a hash of `bytes`. DAWs store the id made from it,
/// and the standard library's hash may change from one release to the next.
#[cfg(any(hapto_app, test))]
fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash, byte| {
        (hash ^ u32::from(*byte)).wrapping_mul(0x0100_0193)
    })
}
