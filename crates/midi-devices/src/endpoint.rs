//! The app's own UMP endpoint, which other apps on the computer list and open
//! as a MIDI 2.0 device.
//!
//! [`EndpointInfo`] says what the endpoint declares, and
//! [`VirtualEndpoint::new`] makes it through the system's MIDI API. The
//! endpoint's [`input`](VirtualEndpoint::input) and
//! [`output`](VirtualEndpoint::output) are devices that [`Inputs`] and
//! [`Outputs`] open as they open the computer's devices. The app's own lists
//! leave the endpoint out, so the app never reads back what it sends there.
//!
//! The endpoint replies to the UMP Stream messages that other apps send it,
//! and none of them reaches an input as MIDI.
//!
//! [`Inputs`]: crate::Inputs
//! [`Outputs`]: crate::Outputs

// Only the backends that make an endpoint read and reply to its stream
// messages.
#[cfg(any(windows, all(target_os = "macos", hapto_backend), test))]
pub(crate) mod stream;
#[cfg(test)]
mod tests;

use std::error::Error;
use std::fmt;

pub use hapto_ci::Identity;

use crate::ApiError;
use crate::backend;
use crate::id::{Device, DeviceId, Direction};

/// The start of the key of an endpoint's devices, which tells them apart
/// from the computer's devices.
const KEY_PREFIX: &str = "app:";

/// The longest endpoint name, in bytes of UTF-8.
const NAME_BYTES: usize = 98;

/// The longest function block name, in bytes of UTF-8.
const BLOCK_NAME_BYTES: usize = 91;

/// The longest product instance id, in characters.
const PRODUCT_INSTANCE_ID_BYTES: usize = 42;

/// The most function blocks that an endpoint declares.
const MAX_BLOCKS: usize = 32;

/// What the app's own UMP endpoint declares to the apps that discover it.
///
/// The endpoint declares the MIDI 2.0 Protocol alone, no jitter-reduction
/// timestamps, and blocks that never change.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::{BlockDirection, EndpointInfo, FunctionBlock, Identity};
///
/// let identity = Identity {
///     manufacturer: [0x7D, 0, 0],
///     family: 1,
///     model: 1,
///     revision: [0, 1, 0, 0],
/// };
/// // One block that takes and sends MIDI on group 1.
/// let info = EndpointInfo::new("My Synth", "my-synth", identity).with_block(FunctionBlock::new(
///     "My Synth",
///     0,
///     1,
///     BlockDirection::Bidirectional,
/// ));
/// assert_eq!(info.blocks.len(), 1);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct EndpointInfo {
    /// The endpoint's name, which other apps show, 1 to 98 bytes of UTF-8
    /// with no NUL.
    pub name: String,
    /// The product instance id, 1 to 42 printable ASCII characters, which
    /// tells this endpoint apart from others of the same identity, as a
    /// serial number does.
    ///
    /// Windows MIDI Services takes only ASCII letters, digits, `-` and `_`.
    /// It keeps the first 32 characters, in lower case, and refuses a second
    /// endpoint whose id it keeps the same as one that it has. So on Windows
    /// two ids that differ only past the 32nd character, or only in case,
    /// are one id. A second endpoint with an id that one has is
    /// [`EndpointError::Taken`] on every system.
    pub product_instance_id: String,
    /// Who the device is, as the endpoint's Device Identity Notification
    /// says.
    pub identity: Identity,
    /// The function blocks, up to 32, numbered from 0 in this order.
    pub blocks: Vec<FunctionBlock>,
}

impl EndpointInfo {
    /// Returns an endpoint named `name` with no function block yet.
    pub fn new(
        name: impl Into<String>,
        product_instance_id: impl Into<String>,
        identity: Identity,
    ) -> EndpointInfo {
        EndpointInfo {
            name: name.into(),
            product_instance_id: product_instance_id.into(),
            identity,
            blocks: Vec::new(),
        }
    }

    /// Returns the endpoint with `block` after its blocks.
    #[must_use]
    pub fn with_block(mut self, block: FunctionBlock) -> EndpointInfo {
        self.blocks.push(block);
        self
    }

    /// Checks the fields against the UMP specification's limits, and the
    /// product instance id against the system's, as
    /// [`VirtualEndpoint::new`] does first.
    ///
    /// # Errors
    ///
    /// Returns the first field that is past its limits: the name
    /// ([`EndpointError::Name`]), the product instance id
    /// ([`EndpointError::ProductInstanceId`]), the identity
    /// ([`EndpointError::Identity`]) or the blocks
    /// ([`EndpointError::Blocks`]).
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_midi_devices::{
    ///     BlockDirection, EndpointError, EndpointInfo, FunctionBlock, Identity,
    /// };
    ///
    /// let info = EndpointInfo::new("My Synth", "my-synth", Identity::default());
    /// assert_eq!(info.check(), Ok(()));
    /// // A block's name holds at most 91 bytes.
    /// let long = FunctionBlock::new("x".repeat(92), 0, 1, BlockDirection::Input);
    /// assert_eq!(info.with_block(long).check(), Err(EndpointError::Blocks));
    /// ```
    pub fn check(&self) -> Result<(), EndpointError> {
        if !text_fits(&self.name, NAME_BYTES) {
            return Err(EndpointError::Name);
        }
        if !product_instance_id_fits(&self.product_instance_id) {
            return Err(EndpointError::ProductInstanceId);
        }
        let identity = &self.identity;
        let seven_bits = identity
            .manufacturer
            .iter()
            .chain(&identity.revision)
            .all(|byte| *byte <= 0x7F);
        if !seven_bits || identity.family > 0x3FFF || identity.model > 0x3FFF {
            return Err(EndpointError::Identity);
        }
        if self.blocks.len() > MAX_BLOCKS || !self.blocks.iter().all(FunctionBlock::fits) {
            return Err(EndpointError::Blocks);
        }
        Ok(())
    }
}

/// Returns those of `devices` that are the inputs and outputs of another
/// app's UMP endpoint whose product instance id is one of
/// `product_instance_ids`, as the system lists them, such as the endpoints
/// of an app's other copies, which the app leaves out of what it opens so
/// that two copies never read each other's MIDI.
///
/// On Windows it reads the id that Windows MIDI Services puts in the
/// device's own id, for Windows MIDI Services' devices and WinMM's ports
/// alike, which holds the first 32 characters of the product instance id in
/// lower case, and compares as much. On macOS it reads CoreMIDI's list of
/// UMP endpoints, which may list an endpoint a moment after its source and
/// destination. Elsewhere it returns none.
///
/// Thread: main.
///
/// # Examples
///
/// ```no_run
/// use hapto_midi_devices::{Devices, endpoint_devices};
///
/// let devices = Devices::new();
/// let copies = ["my-synth-2".to_owned(), "my-synth-3".to_owned()];
/// let theirs = endpoint_devices(devices.all(), &copies);
/// let mine: Vec<_> = devices.all().iter().filter(|device| !theirs.contains(device)).collect();
/// assert!(mine.len() <= devices.all().len());
/// ```
pub fn endpoint_devices<'a>(
    devices: &'a [Device],
    product_instance_ids: &[String],
) -> Vec<&'a Device> {
    let wanted: Vec<String> = product_instance_ids
        .iter()
        .map(|id| backend::listed_id(id))
        .collect();
    devices
        .iter()
        .zip(backend::endpoint_ids(devices))
        .filter(|(_, id)| id.as_ref().is_some_and(|id| wanted.contains(id)))
        .map(|(device, _)| device)
        .collect()
}

/// Returns whether `text` is a name of 1 to `bytes` bytes with no NUL,
/// which would end the name early in the packets that carry it.
fn text_fits(text: &str, bytes: usize) -> bool {
    !text.is_empty() && text.len() <= bytes && !text.contains('\0')
}

/// Returns whether `id` is a product instance id that the system takes.
fn product_instance_id_fits(id: &str) -> bool {
    let printable = |c: char| matches!(c, ' '..='~');
    // Windows MIDI Services puts the id in the device's own id, which takes
    // fewer characters.
    let takes = |c: char| {
        if cfg!(windows) {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
        } else {
            printable(c)
        }
    };
    !id.is_empty() && id.len() <= PRODUCT_INSTANCE_ID_BYTES && id.chars().all(takes)
}

/// One of an endpoint's function blocks: the groups that one function of the
/// device uses, such as a synth's.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::{BlockDirection, FunctionBlock};
///
/// // A synth that plays groups 1 and 2, and replies to MIDI-CI 1.2.
/// let mut synth = FunctionBlock::new("Synth", 0, 2, BlockDirection::Bidirectional);
/// synth.midi_ci_version = 2;
/// assert_eq!(synth.groups, 2);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct FunctionBlock {
    /// The block's name, 1 to 91 bytes of UTF-8 with no NUL.
    pub name: String,
    /// The block's first group, from 0 for group 1.
    pub first_group: u8,
    /// How many groups the block uses from its first, 1 to 16, ending at
    /// group 16 at most.
    pub groups: u8,
    /// Which way the block's MIDI flows.
    pub direction: BlockDirection,
    /// The way that a UI shows the block, as its main use: a receiver, a
    /// sender, or both. It is the direction by default, and it can only
    /// narrow it, as for a synth that sends nothing but MIDI-CI replies,
    /// whose block is bidirectional and whose hint is
    /// [`BlockDirection::Input`].
    pub ui_hint: BlockDirection,
    /// The MIDI-CI message version that the block replies with, 2 for
    /// MIDI-CI 1.2, or 0 for a block that doesn't reply to MIDI-CI. 0 by
    /// default. MIDI-CI's format keeps the bits past the low four, so it is
    /// 15 at most.
    pub midi_ci_version: u8,
}

impl FunctionBlock {
    /// Returns a block named `name` that uses `groups` groups from
    /// `first_group`, counted from 0, whose UI hint is its direction, and
    /// that doesn't reply to MIDI-CI.
    pub fn new(
        name: impl Into<String>,
        first_group: u8,
        groups: u8,
        direction: BlockDirection,
    ) -> FunctionBlock {
        FunctionBlock {
            name: name.into(),
            first_group,
            groups,
            direction,
            ui_hint: direction,
            midi_ci_version: 0,
        }
    }

    /// Returns whether the block's name, groups, hint and MIDI-CI version are
    /// within the UMP and MIDI-CI specifications' limits.
    fn fits(&self) -> bool {
        let hint_fits =
            self.ui_hint == self.direction || self.direction == BlockDirection::Bidirectional;
        text_fits(&self.name, BLOCK_NAME_BYTES)
            && self.first_group < 16
            && (1..=16).contains(&self.groups)
            && self.first_group + self.groups <= 16
            && hint_fits
            && self.midi_ci_version <= 0x0F
    }
}

/// Which way a function block's MIDI flows, from the endpoint's side.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::{BlockDirection, FunctionBlock};
///
/// // A keyboard's block, which sends what it plays.
/// let keys = FunctionBlock::new("Keys", 0, 1, BlockDirection::Output);
/// assert_eq!(keys.direction, BlockDirection::Output);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockDirection {
    /// The block takes MIDI, as a synth does.
    Input,
    /// The block sends MIDI, as a keyboard does.
    Output,
    /// The block takes and sends MIDI on each of its groups.
    Bidirectional,
}

/// Why the app's own endpoint wasn't made.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::{EndpointError, EndpointInfo, Identity, VirtualEndpoint};
///
/// let info = EndpointInfo::new("", "x", Identity::default());
/// assert_eq!(VirtualEndpoint::new(info).err(), Some(EndpointError::Name));
///
/// // A refusal says which step failed and the system's reason, for a line.
/// let refused = EndpointError::Refused("CoreMIDI didn't turn the endpoint on".to_owned());
/// assert_eq!(
///     refused.to_string(),
///     "the system refused the MIDI endpoint: CoreMIDI didn't turn the endpoint on"
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EndpointError {
    /// The crate makes no endpoint on this system, such as Linux.
    NotOnThisSystem,
    /// Windows MIDI Services can't be used, for this reason, and only it
    /// makes an endpoint on Windows.
    Api(ApiError),
    /// CoreMIDI makes an app's own endpoint on macOS 15 and later.
    OldMacOs,
    /// The name is empty, longer than 98 bytes, or holds a NUL.
    Name,
    /// The product instance id is empty, longer than 42 characters, or holds
    /// a character that the system doesn't take.
    ProductInstanceId,
    /// The identity's family or model is past 14 bits, or one of its bytes is
    /// past 7.
    Identity,
    /// There are more than 32 function blocks, or one has an empty name, a
    /// name longer than 91 bytes or with a NUL, groups past group 16, a hint
    /// wider than its direction, or a MIDI-CI version past 15.
    Blocks,
    /// Another endpoint on the computer has the product instance id.
    Taken,
    /// The system refused the endpoint. The text says which step it refused
    /// and the reason it gave, if it gave one, such as an `NSError`'s
    /// description, domain and code on macOS.
    Refused(String),
}

impl fmt::Display for EndpointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EndpointError::NotOnThisSystem => {
                f.write_str("Hapto makes no MIDI endpoint of an app's own on this system yet")
            }
            EndpointError::Api(why) => write!(f, "{why}"),
            EndpointError::OldMacOs => {
                f.write_str("CoreMIDI makes an app's own MIDI endpoint on macOS 15 and later")
            }
            EndpointError::Name => {
                f.write_str("the endpoint's name is empty, longer than 98 bytes, or holds a NUL")
            }
            EndpointError::ProductInstanceId => f.write_str(if cfg!(windows) {
                "the product instance id is empty, longer than 42 characters, or holds a character \
                 other than an ASCII letter, a digit, - or _"
            } else {
                "the product instance id is empty, longer than 42 characters, or holds a character \
                 other than printable ASCII"
            }),
            EndpointError::Identity => f.write_str(
                "the identity's family or model is past 14 bits, or one of its bytes is past 7",
            ),
            EndpointError::Blocks => f.write_str(
                "there are more than 32 function blocks, or one has an empty name, a name longer \
                 than 91 bytes or with a NUL, groups past group 16, a hint wider than its \
                 direction, or a MIDI-CI version past 15",
            ),
            EndpointError::Taken => {
                f.write_str("another MIDI endpoint on the computer has the product instance id")
            }
            EndpointError::Refused(why) => write!(f, "the system refused the MIDI endpoint: {why}"),
        }
    }
}

impl Error for EndpointError {}

/// The app's own UMP endpoint, which other apps on the computer list and open
/// as a MIDI 2.0 device while this lives.
///
/// - On Windows, it is a virtual device of Windows MIDI Services, which
///   Windows 11 25H2 and later have. Windows MIDI Services also makes MIDI
///   1.0 ports for it, which apps on WinMM open.
/// - On macOS 15 and later, it is a UMP endpoint of CoreMIDI's.
/// - Elsewhere [`new`](Self::new) returns an error.
///
/// What another app sends to the endpoint, [`Inputs`](crate::Inputs) reads
/// from [`input`](Self::input), and what [`Outputs`](crate::Outputs) sends to
/// [`output`](Self::output) reaches the apps that read the endpoint. The two
/// pair with each other ([`Device::pair_among`]), so MIDI-CI's replies to
/// what came in on the input go back out on the output. The endpoint replies
/// to UMP Stream messages itself, and none of them reaches an input.
///
/// The endpoint goes when this drops, when the app ends, and on Windows when
/// the MIDI service restarts. On Windows the service keeps it until the
/// input and output open on it have closed too, which they do at their next
/// tick after the drop. [`is_gone`](Self::is_gone) says when the service
/// removed it, and then a new one can be made in its place. On macOS
/// 15, CoreMIDI's list of UMP endpoints may keep a dropped endpoint until the
/// app quits, with no source or destination left for another app to open,
/// which matters only within one process, because on macOS the app never
/// makes its endpoint again and each copy of the app is a process of its own.
///
/// Thread: main. It stays on the thread that made it.
///
/// # Examples
///
/// ```no_run
/// use hapto_midi_devices::{
///     BlockDirection, Devices, EndpointInfo, FunctionBlock, Identity, VirtualEndpoint, inputs,
///     outputs,
/// };
///
/// let info = EndpointInfo::new("My Synth", "my-synth", Identity::default())
///     .with_block(FunctionBlock::new("My Synth", 0, 1, BlockDirection::Bidirectional));
/// let endpoint = VirtualEndpoint::new(info)?;
/// let (mut ins, _reader) = inputs(1024);
/// let (mut outs, _writer) = outputs(2 * 2048);
/// // What a DAW plays to the endpoint, and what goes back to it.
/// ins.open(endpoint.input())?;
/// outs.open(endpoint.output())?;
/// // The app's own list leaves the endpoint out.
/// let devices = Devices::new();
/// assert!(devices.all().iter().all(|device| device.name() != "My Synth"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct VirtualEndpoint {
    info: EndpointInfo,
    input: Device,
    output: Device,
    endpoint: backend::OwnEndpoint,
    _thread: crate::OnItsThread,
}

impl fmt::Debug for VirtualEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualEndpoint")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

impl VirtualEndpoint {
    /// Makes the endpoint that `info` declares, which other apps can open once
    /// this returns.
    ///
    /// On macOS it must be called on the process's main thread, because
    /// Apple asks for every call to CoreMIDI's UMP endpoint to be made there.
    /// A test that makes an endpoint runs without libtest's harness, which
    /// runs each test on a thread of its own.
    ///
    /// Thread: main.
    ///
    /// # Errors
    ///
    /// Returns why the endpoint wasn't made, such as
    /// [`EndpointError::Taken`] when another endpoint has the product
    /// instance id, as a second copy of the app would. On macOS, a call on
    /// any thread but the main one returns [`EndpointError::Refused`], with a
    /// reason that says so.
    pub fn new(info: EndpointInfo) -> Result<VirtualEndpoint, EndpointError> {
        info.check()?;
        let endpoint = backend::OwnEndpoint::new(&info)?;
        let key = format!("{KEY_PREFIX}{}", info.product_instance_id);
        let device = |direction| {
            Device::new(
                DeviceId::new(direction, &key, 0),
                info.name.clone(),
                direction,
            )
        };
        Ok(VirtualEndpoint {
            input: device(Direction::Input),
            output: device(Direction::Output),
            info,
            endpoint,
            _thread: crate::OnItsThread::default(),
        })
    }

    /// Returns what the endpoint declares.
    pub fn info(&self) -> &EndpointInfo {
        &self.info
    }

    /// Returns the device that reads what other apps send to the endpoint,
    /// which [`Inputs::open`](crate::Inputs::open) opens.
    pub fn input(&self) -> &Device {
        &self.input
    }

    /// Returns the device that sends to the apps that read the endpoint,
    /// which [`Outputs::open`](crate::Outputs::open) opens.
    pub fn output(&self) -> &Device {
        &self.output
    }

    /// Returns whether the system has removed the endpoint, as Windows MIDI
    /// Services does when it restarts.
    ///
    /// The endpoint's input and output close at their next tick, and a new
    /// endpoint can be made in its place.
    pub fn is_gone(&self) -> bool {
        self.endpoint.is_gone()
    }

    /// Returns the devices that other apps open for the endpoint, which the
    /// app's own lists leave out, so that a test can stand in for another
    /// app.
    #[doc(hidden)]
    pub fn others_devices_for_tests(&self) -> Vec<Device> {
        self.endpoint.others_devices()
    }

    /// Returns whether CoreMIDI's endpoint holds exactly `blocks`, which is
    /// how the app checks a registration of the blocks that macOS 15 says
    /// failed without an error, or what it holds instead, so that a test can
    /// check that on any macOS.
    #[doc(hidden)]
    #[cfg(all(target_os = "macos", hapto_backend))]
    pub fn holds_blocks_for_tests(&self, blocks: &[FunctionBlock]) -> Result<(), String> {
        self.endpoint.holds_blocks(blocks)
    }

    /// Drops the endpoint, and returns what turning it off and disposing
    /// its source and destination returned, so that a test can say why an
    /// endpoint stays in other apps' lists.
    #[doc(hidden)]
    #[cfg(all(target_os = "macos", hapto_backend))]
    pub fn drop_for_tests(self) -> String {
        self.endpoint.drop_saying()
    }
}

/// Returns the product instance id of the app's own endpoint whose device
/// `id` names, or `None` for any other device.
#[cfg_attr(
    not(any(windows, all(target_os = "macos", hapto_backend), test)),
    expect(dead_code, reason = "no backend makes an endpoint here")
)]
pub(crate) fn own_key(id: &DeviceId) -> Option<&str> {
    let (_, rest) = id.as_str().split_once(':')?;
    let key = rest.strip_prefix(KEY_PREFIX)?;
    key.rsplit_once('#').map(|(key, _)| key)
}
