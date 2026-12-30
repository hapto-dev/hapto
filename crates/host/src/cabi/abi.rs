//! The C interface's types and constants, each declared once. Every type
//! spells itself in C ([`CType`]), so the header [`header`](fn@super::header)
//! writes cannot disagree with the Rust it comes from.

use std::ffi::{c_char, c_void};
use std::marker::{PhantomData, PhantomPinned};

use crate::Event;

/// A struct as the header declares it.
#[derive(Debug)]
pub(super) struct CStruct {
    pub(super) name: &'static str,
    pub(super) doc: &'static [&'static str],
    pub(super) size: usize,
    pub(super) fields: Vec<CField>,
}

/// One field of a [`CStruct`].
#[derive(Debug)]
pub(super) struct CField {
    pub(super) name: &'static str,
    /// Its C declaration, spelled from its Rust type.
    pub(super) declaration: String,
    pub(super) doc: &'static [&'static str],
    pub(super) offset: usize,
}

/// A constant as the header defines it.
#[derive(Debug)]
pub(super) struct CConst {
    pub(super) name: &'static str,
    pub(super) value: u32,
    pub(super) doc: &'static [&'static str],
}

/// A type as C spells it.
pub(super) trait CType {
    /// A declaration of `name` with this type, or the type alone when
    /// `name` is empty. A function pointer names its parameters `args`,
    /// when there are any.
    fn declare(name: &str, args: &[&str]) -> String;
}

/// A function pointer's type, which `Option` may wrap as a nullable one.
pub(super) trait CFunction: CType {}

fn named(base: &str, name: &str) -> String {
    if name.is_empty() {
        base.to_owned()
    } else {
        format!("{base} {name}")
    }
}

macro_rules! c_scalars {
    ($($rust:ty => $c:literal),* $(,)?) => {
        $(
            impl CType for $rust {
                fn declare(name: &str, _: &[&str]) -> String {
                    named($c, name)
                }
            }
        )*
    };
}

c_scalars! {
    () => "void",
    c_void => "void",
    bool => "bool",
    CChar => "char",
    u8 => "uint8_t",
    u32 => "uint32_t",
    usize => "size_t",
    f32 => "float",
    f64 => "double",
}

impl<T: CType> CType for *const T {
    fn declare(name: &str, _: &[&str]) -> String {
        let pointee = T::declare("", &[]);
        let constant = if pointee.ends_with('*') {
            format!("{pointee} const")
        } else {
            format!("const {pointee}")
        };
        named(&format!("{constant}*"), name)
    }
}

impl<T: CType, const N: usize> CType for [T; N] {
    fn declare(name: &str, _: &[&str]) -> String {
        format!("{}[{N}]", T::declare(name, &[]))
    }
}

impl<T: CType> CType for *mut T {
    fn declare(name: &str, _: &[&str]) -> String {
        named(&format!("{}*", T::declare("", &[])), name)
    }
}

impl<F: CFunction> CType for Option<F> {
    fn declare(name: &str, args: &[&str]) -> String {
        F::declare(name, args)
    }
}

macro_rules! c_functions {
    ($(($($arg:ident),*)),* $(,)?) => {
        $(
            impl<R: CType, $($arg: CType),*> CType for unsafe extern "C" fn($($arg),*) -> R {
                fn declare(name: &str, args: &[&str]) -> String {
                    let parameters: &[fn(&str) -> String] =
                        &[$(|name: &str| $arg::declare(name, &[])),*];
                    assert!(
                        args.is_empty() || args.len() == parameters.len(),
                        "{name}: {} names for {} parameters",
                        args.len(),
                        parameters.len()
                    );
                    let list: Vec<String> = parameters
                        .iter()
                        .enumerate()
                        .map(|(index, declare)| declare(args.get(index).copied().unwrap_or("")))
                        .collect();
                    let list = if list.is_empty() {
                        "void".to_owned()
                    } else {
                        list.join(", ")
                    };
                    format!("{} (*{name})({list})", R::declare("", &[]))
                }
            }

            impl<R: CType, $($arg: CType),*> CFunction for unsafe extern "C" fn($($arg),*) -> R {}
        )*
    };
}

c_functions! {
    (),
    (A),
    (A, B),
    (A, B, C),
    (A, B, C, D),
    (A, B, C, D, E),
}

/// Declares `#[repr(C)]` structs and `structs()`, which lists them for the
/// header.
///
/// Each field's C declaration is spelled from its Rust type; a function
/// pointer's parameter names come from an `#[args(...)]` before it.
macro_rules! c_structs {
    ($(
        $(#[doc = $doc:expr])*
        pub struct $name:ident {
            $(
                $(#[doc = $field_doc:literal])*
                $(#[args($($arg:ident),* $(,)?)])?
                pub $field:ident: $rust:ty,
            )*
        }
    )*) => {
        $(
            $(#[doc = $doc])*
            #[repr(C)]
            #[derive(Debug, Clone, Copy)]
            pub struct $name {
                $(
                    $(#[doc = $field_doc])*
                    pub $field: $rust,
                )*
            }

            impl CType for $name {
                fn declare(name: &str, _: &[&str]) -> String {
                    named(stringify!($name), name)
                }
            }
        )*

        /// Every struct, in the order the header declares them.
        pub(super) fn structs() -> Vec<CStruct> {
            vec![$(
                CStruct {
                    name: stringify!($name),
                    doc: &[$($doc),*],
                    size: ::std::mem::size_of::<$name>(),
                    fields: vec![$(
                        CField {
                            name: stringify!($field),
                            declaration: <$rust as CType>::declare(
                                stringify!($field),
                                &[$($(stringify!($arg)),*)?],
                            ),
                            doc: &[$($field_doc),*],
                            offset: ::std::mem::offset_of!($name, $field),
                        },
                    )*],
                },
            )*]
        }
    };
}

/// Declares `u32` constants, each with its C name, and `consts()`, which
/// lists them for the header.
macro_rules! c_consts {
    ($(
        $(#[doc = $doc:literal])*
        pub const $name:ident = $value:expr => $c:literal;
    )*) => {
        $(
            $(#[doc = $doc])*
            pub const $name: u32 = $value;
        )*

        /// Every constant, in the order the header defines them.
        pub(super) fn consts() -> Vec<CConst> {
            vec![$(
                CConst {
                    name: $c,
                    value: $name,
                    doc: &[$($doc),*],
                },
            )*]
        }
    };
}

c_consts! {
    /// The interface's version: the adapter refuses a plugin built against
    /// another. The header and the plugin are built from one commit, so it
    /// moves only when the interface does.
    pub const ABI_VERSION = 6 => "HAPTO_ABI_VERSION";
    /// A `HaptoProcess` flag for a caller that takes only MIDI 1.0 out, as
    /// JUCE's `MidiBuffer` does.
    ///
    /// The plugin then downgrades what it sends with the specification's
    /// Default Translation, to channel and system messages and 7-bit SysEx,
    /// and sizes and ends a MIDI Message Report for MIDI 1.0. A caller that
    /// does not set it accepts any packet type, MIDI 2.0's and those that
    /// MIDI 1.0 has no bytes for, such as utility and flex data.
    pub const MIDI_OUT_1 = 1 => "HAPTO_MIDI_OUT_1";
    /// A `HaptoProcess` flag for a caller that passes the plugin MIDI-CI's
    /// SysEx and sends what the plugin writes to `midi_out` on to the port
    /// that `midi_in` came from, as MIDI-CI pairs each input with an output.
    ///
    /// A plugin that names a MIDI-CI identity and takes MIDI then replies to
    /// MIDI-CI itself. It takes each MIDI-CI SysEx on its first group out of
    /// the block, so its processor never reads one, and writes the replies
    /// to `midi_out` at frame 0 of a later block, ahead of its own MIDI, in
    /// up to `HAPTO_MIDI_CI_EVENTS` packets beside `HAPTO_MAX_EVENTS`. So a
    /// caller that sets it gives `midi_out` room for both.
    ///
    /// The plugin also writes a Discovery from its MUID to every device that
    /// nobody asked for, the same way. It writes one once when it starts, in
    /// the block after the first tick at which the last block had this flag,
    /// and one from each new MUID that an Invalidate MUID gives it.
    ///
    /// For a plugin that reports its state, the replies include MIDI-CI's
    /// MIDI Message Report. Its beginning and end are SysEx, and between
    /// them go channel messages, such as notes and controllers, that
    /// describe the plugin's state to the initiator that asked. A caller
    /// that sends `midi_out` anywhere but to that initiator's port, such as
    /// to a track or to another plugin, plays those messages there.
    ///
    /// A caller that handles MIDI-CI for its plugins, as a VST3 host does,
    /// or that sends the plugin's MIDI elsewhere, leaves it clear, and the
    /// processor then receives MIDI-CI as any other SysEx.
    pub const MIDI_CI = 2 => "HAPTO_MIDI_CI";
    /// The most packets that a block writes to `midi_out` under
    /// `HAPTO_MIDI_CI` for MIDI-CI's replies, a MIDI Message Report's
    /// channel messages included, beside `HAPTO_MAX_EVENTS`.
    pub const MIDI_CI_EVENTS = 1024 => "HAPTO_MIDI_CI_EVENTS";
    /// A `HaptoHost` flag for a caller that sets `HAPTO_MIDI_CI` but can't
    /// show that what it sends on from `midi_out` reaches the port that
    /// asked, as the JUCE adapter's Audio Units builds can't.
    ///
    /// The plugin then answers MIDI-CI as one that reports nothing: its
    /// Reply to Discovery doesn't announce Process Inquiry, it refuses both
    /// of Process Inquiry's inquiries with a NAK, and no MIDI Message Report
    /// reaches `midi_out`. So none of a report's notes and controllers can
    /// play into a track. Its other replies, such as its profiles', don't
    /// change.
    pub const HOST_NO_MIDI_REPORT = 1 => "HAPTO_HOST_NO_MIDI_REPORT";
    /// A `HaptoHost` flag for a caller whose host may have it call
    /// `activate` and `deactivate` on another thread than the one that
    /// called `create`, as macOS does when it hosts an Audio Unit in a
    /// process of its own.
    ///
    /// A plugin that cannot move between threads then runs the call on the
    /// process's main thread, if that thread called `create`, while the
    /// calling thread waits. The main thread has two seconds to start the
    /// call. After that the call is refused, because the main thread may be
    /// waiting for the calling thread. A plugin that can move takes the
    /// call where it arrives, as without the flag.
    ///
    /// A caller that may make these calls on a render thread, as JUCE's AAX
    /// wrapper does, leaves it clear, because that thread must not wait. The
    /// flag changes nothing outside macOS.
    pub const HOST_WAITS_FOR_MAIN = 2 => "HAPTO_HOST_WAITS_FOR_MAIN";
    /// A parameter whose value is a number in a range, continuous or
    /// stepped; a stepped range stays continuous to the host.
    pub const KIND_CONTINUOUS = 0 => "HAPTO_KIND_CONTINUOUS";
    /// A parameter that is off or on.
    pub const KIND_BOOL = 1 => "HAPTO_KIND_BOOL";
    /// A parameter that is one of a list of labels.
    pub const KIND_CHOICE = 2 => "HAPTO_KIND_CHOICE";
    /// The parameter is the plugin's bypass, for the host to drive as such.
    pub const PARAM_BYPASS = 1 => "HAPTO_PARAM_BYPASS";
    /// The host should re-read every parameter's value: a preset, or the
    /// plugin's own sync from another thread than the audio thread, changed
    /// values without a gesture. A `load` that the caller makes doesn't lead
    /// to this, so the caller reads every value after it.
    ///
    /// The caller also gets this in place of the values that `HaptoHost`'s
    /// `show_value` describes, at most about twice a second, while it takes
    /// them neither there nor in a block's `shown`, or while `shown` has no
    /// room for all of them.
    pub const RESTART_VALUES = 1 => "HAPTO_RESTART_VALUES";
    /// The latency changed; read it again with `latency`.
    pub const RESTART_LATENCY = 2 => "HAPTO_RESTART_LATENCY";
    /// State that `save` writes changed and no edit was told for it: a
    /// value that is no parameter, a parameter the plugin does not list, or
    /// one that MIDI changed. Count the project as changed. `save` already
    /// writes the new state. It always comes alone, in a call of its own. MIDI
    /// that keeps moving parameters brings it at most about once a second.
    pub const RESTART_STATE = 4 => "HAPTO_RESTART_STATE";
    /// Keep processing, whatever the input.
    pub const STATUS_CONTINUE = 0 => "HAPTO_STATUS_CONTINUE";
    /// Keep processing while the input or the output is not silent.
    pub const STATUS_CONTINUE_IF_NOT_QUIET = 1 => "HAPTO_STATUS_CONTINUE_IF_NOT_QUIET";
    /// Keep processing for the tail once the input is silent.
    pub const STATUS_TAIL = 2 => "HAPTO_STATUS_TAIL";
    /// Nothing to do until input or events arrive again.
    pub const STATUS_SLEEP = 3 => "HAPTO_STATUS_SLEEP";
    /// The most frames `activate` builds for. A larger block size builds for
    /// this many, and one of 0 for 1,024 frames; a longer block plays in
    /// pieces.
    pub const MAX_FRAMES = crate::MAX_FRAMES as u32 => "HAPTO_MAX_FRAMES";
    /// The most MIDI packets that the plugin takes in one block, and sends.
    ///
    /// `midi_in` may hold more, so a SysEx too long for the room left is
    /// dropped whole while the messages after it still fit, as
    /// `HaptoProcess` says. Under `HAPTO_MIDI_OUT_1` a block may write up to
    /// four times as many packets out, since one message can downgrade to
    /// four.
    pub const MAX_EVENTS = crate::MAX_EVENTS as u32 => "HAPTO_MAX_EVENTS";
    /// `tail` answers this when the output falls silent with the input.
    pub const TAIL_NONE = 0 => "HAPTO_TAIL_NONE";
    /// `tail` answers this when the output may never fall silent.
    pub const TAIL_INFINITE = u32::MAX => "HAPTO_TAIL_INFINITE";
}

/// A C `char`, whichever of `i8` and `u8` it is on the target, so its C
/// spelling is `char` everywhere.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::cabi::{CChar, plugin};
///
/// let table = plugin::<Gain>();
/// // SAFETY: a host's calls, all on this thread, with a buffer valid for
/// // the call.
/// unsafe {
///     let instance = (table.create)(&hapto_host::cabi::HaptoHost::NONE);
///     // The plugin writes the parameter's text into a buffer of `CChar`.
///     let mut buffer = [CChar(0); 16];
///     let whole = (table.text)(instance, 0, 0.0, buffer.as_mut_ptr(), buffer.len());
///     let text: Vec<u8> = buffer[..whole].iter().map(|c| c.0 as u8).collect();
///     assert_eq!(text, b"-24.00");
///     (table.destroy)(instance);
/// }
/// ```
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CChar(pub c_char);

/// One instance of the plugin, opaque to C.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use hapto_host::cabi::{HaptoHost, HaptoInstance, plugin};
///
/// let table = plugin::<Gain>();
/// // SAFETY: a host's calls, all on this thread; the instance lives until
/// // `destroy`.
/// unsafe {
///     let instance: *mut HaptoInstance = (table.create)(&HaptoHost::NONE);
///     assert!(!instance.is_null());
///     assert_eq!((table.param_count)(instance), 1);
///     (table.destroy)(instance);
/// }
/// ```
#[repr(C)]
#[derive(Debug)]
pub struct HaptoInstance {
    _opaque: [u8; 0],
    /// Not `Send`, `Sync` or `Unpin`, as the Rustonomicon spells an opaque C
    /// type: which threads may use an instance is the header's rule, and an
    /// instance never moves.
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

impl CType for HaptoInstance {
    fn declare(name: &str, _: &[&str]) -> String {
        named("HaptoInstance", name)
    }
}

/// What the plugin hands `save`'s writer: the context, then the block.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// use std::ffi::c_void;
///
/// use hapto_host::cabi::{HaptoHost, WriteFn, plugin};
///
/// /// The host's side of a save: keeps a copy of the block, which lives only
/// /// for the call.
/// unsafe extern "C" fn keep(
///     context: *mut c_void,
///     data: *const u8,
///     length: usize,
/// ) {
///     // SAFETY: the context is the `Vec` below, and `data` holds `length`
///     // bytes for the call.
///     unsafe {
///         let block = std::slice::from_raw_parts(data, length);
///         (*context.cast::<Vec<u8>>()).extend_from_slice(block);
///     }
/// }
///
/// let write: WriteFn = keep;
/// let mut saved: Vec<u8> = Vec::new();
/// let table = plugin::<Gain>();
/// // SAFETY: a host's calls, all on this thread; the writer and its context
/// // are valid for the call.
/// unsafe {
///     let instance = (table.create)(&HaptoHost::NONE);
///     assert!((table.save)(instance, (&raw mut saved).cast(), Some(write)));
///     (table.destroy)(instance);
/// }
/// assert_eq!(saved.first(), Some(&b'{'), "one JSON object");
/// ```
pub type WriteFn = unsafe extern "C" fn(context: *mut c_void, data: *const u8, length: usize);

c_structs! {
    /// UTF-8 text, not terminated. The plugin's own points into its
    /// declarations and lives as long as it is loaded; the host's lives for
    /// the call it is passed to.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/gain.rs")]
    /// use hapto_host::cabi::{HaptoHost, HaptoStr, plugin};
    ///
    /// let table = plugin::<Gain>();
    /// // SAFETY: a host's calls, all on this thread; `normalized` is valid
    /// // for the call.
    /// unsafe {
    ///     let instance = (table.create)(&HaptoHost::NONE);
    ///     let mut normalized = 0.0;
    ///     // A user types 6 into the host's field.
    ///     assert!((table.parse)(instance, 0, HaptoStr::new("6"), &mut normalized));
    ///     assert_eq!(normalized, 0.625);
    ///     (table.destroy)(instance);
    /// }
    /// ```
    pub struct HaptoStr {
        /// The first byte; any value when `length` is 0.
        pub data: *const CChar,
        /// How many bytes.
        pub length: usize,
    }

    /// A parameter, as the host lists it.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/gain.rs")]
    /// use hapto_host::cabi::{HaptoHost, HaptoParamInfo, HaptoStr, plugin};
    ///
    /// let table = plugin::<Gain>();
    /// let empty = HaptoStr::new("");
    /// let mut info = HaptoParamInfo {
    ///     key: empty,
    ///     name: empty,
    ///     unit: empty,
    ///     group: empty,
    ///     host_id: 0,
    ///     kind: 0,
    ///     steps: 0,
    ///     flags: 0,
    ///     default_normalized: 0.0,
    /// };
    /// // SAFETY: a host's calls, all on this thread; `info` is valid for the
    /// // call, and the plugin's text lives while the library is loaded.
    /// unsafe {
    ///     let instance = (table.create)(&HaptoHost::NONE);
    ///     assert!((table.param_info)(instance, 0, &mut info));
    ///     let key = std::slice::from_raw_parts(info.key.data.cast::<u8>(), info.key.length);
    ///     assert_eq!(key, b"gain");
    ///     assert_eq!(info.default_normalized, 0.5);
    ///     (table.destroy)(instance);
    /// }
    /// ```
    pub struct HaptoParamInfo {
        /// Its key: the identity saved states and the page use. The JUCE
        /// adapter names the parameter to JUCE by it.
        pub key: HaptoStr,
        /// The name a host shows.
        pub name: HaptoStr,
        /// The unit shown after the value; empty for none.
        pub unit: HaptoStr,
        /// The group path, `/`-separated; empty for the top level.
        pub group: HaptoStr,
        /// The id Hapto's own exporters give hosts, a hash of the key.
        pub host_id: u32,
        /// `HAPTO_KIND_CONTINUOUS`, `HAPTO_KIND_BOOL` or `HAPTO_KIND_CHOICE`.
        pub kind: u32,
        /// How many values a bool or choice has; 0 for a continuous one.
        pub steps: u32,
        /// `HAPTO_PARAM_BYPASS`, or 0.
        pub flags: u32,
        /// The default, as the host's 0..1.
        pub default_normalized: f64,
    }

    /// A main bus layout: channels in, channels out.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/gain.rs")]
    /// use hapto_host::cabi::{HaptoLayout, plugin};
    ///
    /// let table = plugin::<Gain>();
    /// let mut layout = HaptoLayout { inputs: 0, outputs: 0 };
    /// // SAFETY: `layout` is valid for the call, which takes no instance.
    /// unsafe {
    ///     assert_eq!((table.layout_count)(), 1);
    ///     assert!((table.layout)(0, &mut layout)); // the first is the default
    /// }
    /// assert_eq!((layout.inputs, layout.outputs), (2, 2));
    /// ```
    pub struct HaptoLayout {
        /// Input channels; 0 for an instrument.
        pub inputs: u32,
        /// Output channels.
        pub outputs: u32,
    }

    /// A Universal MIDI Packet at a frame of a block.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_host::cabi::HaptoPacket;
    ///
    /// // A MIDI 1.0 note-on at frame 16, which a MIDI 1.0 host's bytes 0x90
    /// // 0x3C 0x7F become.
    /// let note = HaptoPacket { frame: 16, words: [0x2090_3C7F, 0, 0, 0] };
    /// assert_eq!(note.words[0] >> 28, 2, "message type 2: MIDI 1.0");
    /// ```
    pub struct HaptoPacket {
        /// The packet's frame in the block, from 0.
        pub frame: u32,
        /// The packet's words, the first of which holds its message type. A
        /// packet shorter than four words leaves the rest 0.
        pub words: [u32; 4],
    }

    /// A value that the host should show and not record, which a block hands
    /// the caller in `HaptoProcess`'s `shown`.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/gain.rs")]
    /// use hapto_host::cabi::{HaptoHost, HaptoProcess, HaptoShown, plugin};
    ///
    /// let table = plugin::<Gain>();
    /// // Room for the plugin's one parameter.
    /// let mut shown = [HaptoShown::NONE; 1];
    /// let mut count = u32::MAX;
    /// let block = HaptoProcess {
    ///     shown: shown.as_mut_ptr(),
    ///     shown_count: &mut count,
    ///     shown_capacity: 1,
    ///     ..HaptoProcess::NONE
    /// };
    /// // SAFETY: a host's calls, all on this thread; the list and the count
    /// // are valid for the call, and nothing else touches them.
    /// unsafe {
    ///     let instance = (table.create)(&HaptoHost::NONE);
    ///     (table.process)(instance, &block);
    ///     (table.destroy)(instance);
    /// }
    /// // No MIDI moved the gain, so there is nothing to show.
    /// assert_eq!(count, 0);
    /// ```
    pub struct HaptoShown {
        /// The parameter's index.
        pub index: u32,
        /// The value that it has now, as 0..1.
        pub normalized: f64,
    }

    /// One block of audio and MIDI.
    ///
    /// A host that processes in place passes the same buffers in both lists.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/gain.rs")]
    /// use hapto_host::cabi::{
    ///     STATUS_CONTINUE, HaptoHost, HaptoLayout, HaptoProcess, plugin,
    /// };
    ///
    /// let table = plugin::<Gain>();
    /// let input = [[1.0_f32; 4]; 2];
    /// let (mut left, mut right) = ([0.0_f32; 4], [0.0_f32; 4]);
    /// let inputs = [input[0].as_ptr(), input[1].as_ptr()];
    /// let outputs = [left.as_mut_ptr(), right.as_mut_ptr()];
    /// let block = HaptoProcess {
    ///     inputs: inputs.as_ptr(),
    ///     outputs: outputs.as_ptr(),
    ///     input_count: 2,
    ///     output_count: 2,
    ///     frames: 4,
    ///     ..HaptoProcess::NONE // no MIDI either way
    /// };
    /// // SAFETY: a host's calls, all on this thread; both lists hold two
    /// // channels of four frames that nothing else touches during the call.
    /// unsafe {
    ///     let instance = (table.create)(&HaptoHost::NONE);
    ///     assert!((table.activate)(instance, 48_000.0, 4, HaptoLayout { inputs: 2, outputs: 2 }));
    ///     assert_eq!((table.process)(instance, &block), STATUS_CONTINUE);
    ///     (table.destroy)(instance);
    /// }
    /// assert_eq!(left, [1.0; 4], "0 dB leaves the level alone");
    /// ```
    pub struct HaptoProcess {
        /// `input_count` channels, each `frames` long; any may be null.
        pub inputs: *const *const f32,
        /// `output_count` channels, each `frames` long; any may be null.
        pub outputs: *const *mut f32,
        /// How many input channels.
        pub input_count: u32,
        /// How many output channels. Any past the plugin's outputs are
        /// zeroed.
        pub output_count: u32,
        /// The frames in this block. A block longer than the activation
        /// promised plays in pieces.
        ///
        /// A block of 0 frames plays nothing and writes no MIDI out, and its
        /// `midi_in` is kept, in order:
        ///
        /// - Kept packets play at frame 0 of the next block that has frames,
        ///   before that block's own, as do those of several such blocks in a
        ///   row.
        /// - They take room from that block's `HAPTO_MAX_EVENTS`, and their
        ///   drops, `midi_in_dropped` included, count in that block.
        /// - `reset` leaves them alone and runs before them. `activate`,
        ///   `deactivate` and `destroy` drop them, uncounted.
        /// - With no processor, before `activate` or after a block panicked,
        ///   a block of 0 frames drops its MIDI, uncounted.
        pub frames: u32,
        /// How many packets `midi_in` holds.
        pub midi_in_count: u32,
        /// The block's MIDI in, as `midi_in_count` packets of MIDI 1.0 or
        /// MIDI 2.0, or null for none.
        ///
        /// The plugin upgrades MIDI 1.0. The packets may come in any order,
        /// but those at one frame are read in the order given. A packet at or
        /// past the block's end plays at the last frame.
        ///
        /// It may hold more packets than `HAPTO_MAX_EVENTS`. The plugin takes
        /// each 7-bit SysEx whole or not at all, judged by its packets in this
        /// block. It drops one longer than its limit of 8,192 data bytes, or
        /// one whose packets would leave no room for a packet of each message
        /// after it, and counts it once. Other packets past the room are
        /// dropped and counted. The last eighth of the room, 256 packets,
        /// takes only what ends a sound: a note-off, a MIDI 1.0 note-on at
        /// velocity 0, a pedal's release and controllers 120 to 127. So pass a
        /// SysEx whole in one block, and pass a block's messages even past the
        /// room, so a note-off behind a long SysEx or dense MIDI arrives. A
        /// SysEx that the caller splits across blocks is not protected. It may
        /// arrive cut, or count twice.
        pub midi_in: *const HaptoPacket,
        /// Room for the block's MIDI out, as `midi_out_capacity` packets, or
        /// null for none.
        ///
        /// The plugin writes them in the order that it sent them, each at a
        /// frame of the block. Under `HAPTO_MIDI_CI`, a plugin that names a
        /// MIDI-CI identity and takes MIDI also writes MIDI-CI's replies
        /// here, at frame 0, even when it declares no MIDI output of its own.
        /// Under `HAPTO_MIDI_OUT_1` a message may become
        /// as many as four packets, so a block may write up to four times
        /// `HAPTO_MAX_EVENTS`. What is whole, and what gives way:
        ///
        /// - A message that downgrades to several packets and a 7-bit SysEx
        ///   are written whole or not at all.
        /// - A 7-bit SysEx is written only when the room has space for it and
        ///   for every message that arrives between its packets. So a SysEx
        ///   never takes the room of a message that arrives between its
        ///   packets.
        /// - A 7-bit SysEx that a message or another SysEx on its group cuts
        ///   short is not written, since a receiver drops a SysEx with no
        ///   end. Its packets after the cut go out one by one, as the room
        ///   allows.
        /// - To a caller without `HAPTO_MIDI_OUT_1`, an 8-bit SysEx or a
        ///   mixed data set goes out packet by packet, so the room can cut
        ///   one. With the flag, neither goes out at all.
        pub midi_out: *mut HaptoPacket,
        /// Where the plugin writes how many packets it wrote to `midi_out`
        /// each block, or null if `midi_out` is.
        ///
        /// It counts the packets written, so a message dropped for room is
        /// not in it, and the caller reads that many from the first slot.
        pub midi_out_count: *mut u32,
        /// How many packets `midi_out` has room for. A message or a 7-bit
        /// SysEx that does not fit as `midi_out` says is dropped, uncounted,
        /// and a later, shorter one may still be written.
        pub midi_out_capacity: u32,
        /// `HAPTO_MIDI_OUT_1` for a caller that takes only MIDI 1.0 out, and
        /// `HAPTO_MIDI_CI` for one that lets the plugin reply to MIDI-CI,
        /// both, or 0.
        pub flags: u32,
        /// How many messages, of any kind, the caller's side lost before
        /// `midi_in`, such as those past its own room.
        ///
        /// The plugin adds them to its block's lost messages. No one can read
        /// what they were, so a note-off may be among them. A caller that lost
        /// none passes 0.
        pub midi_in_dropped: u32,
        /// How many values `shown` has room for. A value that has no room
        /// waits for the next block.
        pub shown_capacity: u32,
        /// Room for the values that the host should show and not record, as
        /// `shown_capacity` of them, or null for none.
        ///
        /// It is for a caller that can pass such a value on only from the
        /// thread that processes, as a VST3 host takes it. `HaptoHost`'s
        /// `show_value` says what the values are, and a caller that passes
        /// this list leaves that callback null. The plugin writes each
        /// parameter that moved once, with the value that it has as the block
        /// ends. A caller gives it room for every parameter, because one that
        /// finds none may wait until the plugin calls `restart` for it. A
        /// block of 0 frames writes them too.
        pub shown: *mut HaptoShown,
        /// Where the plugin writes how many values it wrote to `shown` each
        /// block, or null if `shown` is.
        pub shown_count: *mut u32,
    }

    /// What the plugin calls back, only inside `idle` or `destroy`, on the
    /// thread that made that call, and the flags that `create` reads. Any
    /// callback may be null. `context` and the callbacks stay valid until
    /// `destroy` returns.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/gain.rs")]
    /// use std::ffi::c_void;
    ///
    /// use hapto_host::cabi::{HaptoHost, plugin};
    ///
    /// /// The host's side of an edit: records the parameter index and 0..1
    /// /// value.
    /// unsafe extern "C" fn perform_edit(
    ///     context: *mut c_void,
    ///     index: u32,
    ///     normalized: f64,
    /// ) {
    ///     // SAFETY: the context is the `Vec` below, alive until `destroy` returns.
    ///     unsafe { (*context.cast::<Vec<(u32, f64)>>()).push((index, normalized)) };
    /// }
    ///
    /// let mut edits: Vec<(u32, f64)> = Vec::new();
    /// let host = HaptoHost {
    ///     context: (&raw mut edits).cast(),
    ///     perform_edit: Some(perform_edit),
    ///     ..HaptoHost::NONE // the other callbacks are null: the host ignores them
    /// };
    ///
    /// let table = plugin::<Gain>();
    /// // The plugin's UI drags the gain to +6 dB.
    /// EDIT.store(true, Ordering::Relaxed);
    /// // SAFETY: a host's calls, all on this thread; `host` is copied by
    /// // `create`.
    /// unsafe {
    ///     let instance = (table.create)(&host);
    ///     (table.idle)(instance); // the callbacks run inside the tick
    ///     (table.destroy)(instance);
    /// }
    /// assert_eq!(edits, [(0, 0.625)]);
    /// ```
    pub struct HaptoHost {
        /// Handed back to every callback.
        pub context: *mut c_void,
        /// A gesture on the parameter at `index` began, which is a user's
        /// drag, the plugin's own edit, or a relayed burst.
        #[args(context, index)]
        pub begin_edit: Option<unsafe extern "C" fn(*mut c_void, u32)>,
        /// The parameter at `index` now holds `normalized`, already stored:
        /// tell the host, and do not write it back.
        #[args(context, index, normalized)]
        pub perform_edit: Option<unsafe extern "C" fn(*mut c_void, u32, f64)>,
        /// The parameter at `index` now holds `normalized`, already stored,
        /// because of MIDI that the host records itself: a learned
        /// controller, a controller that the plugin ties to the parameter, or
        /// the plugin's own sync of that one parameter.
        ///
        /// Have the host show the value and record no automation of it. If it
        /// did record it, the project would hold the movement twice, and the
        /// automation would play against the controller. A parameter that
        /// moved several times since the last `idle` comes once, with its
        /// newest value, and never inside a gesture on it.
        ///
        /// Null for a caller that can't do so from `idle`. The plugin then
        /// writes these values to `HaptoProcess`'s `shown`. For a caller that
        /// takes them in neither way, or that isn't processing, it calls
        /// `restart` with `HAPTO_RESTART_VALUES` after half a second instead,
        /// and a host may record what it then re-reads.
        #[args(context, index, normalized)]
        pub show_value: Option<unsafe extern "C" fn(*mut c_void, u32, f64)>,
        /// The gesture on the parameter at `index` ended.
        #[args(context, index)]
        pub end_edit: Option<unsafe extern "C" fn(*mut c_void, u32)>,
        /// `flags` holds `HAPTO_RESTART_VALUES` and `HAPTO_RESTART_LATENCY`,
        /// or'd together, or `HAPTO_RESTART_STATE` alone. One `idle` calls it
        /// at most twice: with the first two, then with the third.
        #[args(context, flags)]
        pub restart: Option<unsafe extern "C" fn(*mut c_void, u32)>,
        /// `HAPTO_HOST_` flags, or'd together, which hold for the
        /// instance's life, or 0 for none.
        pub flags: u32,
    }

    /// The plugin, as `hapto_plugin` returns it: its facts and every call
    /// into it, each with the threads it may run on.
    ///
    /// A call marked "main thread" runs where the plugin's type says:
    ///
    /// - A plugin that cannot move between threads (one that is not
    ///   `Send`) keeps the thread that calls `create` as its main thread,
    ///   for good. Such a plugin refuses those calls from any other thread,
    ///   but `HAPTO_HOST_WAITS_FOR_MAIN` has two of them wait for it instead.
    /// - A plugin that can move has no main thread. Each such call, `idle`
    ///   and `destroy` included, takes the plugin on loan for its length,
    ///   from any thread, for the instance's whole life. One that arrives
    ///   while a call on another thread has it waits its turn, up to 50 ms,
    ///   and is refused past that. The bound keeps a host that holds a lock
    ///   of its own across both threads from deadlocking. Two do not wait:
    ///   an `idle` skips, counting nothing, and a `destroy` is refused, as
    ///   `destroy` says.
    ///
    /// A call made from inside another on the same thread shares its loan,
    /// as one from a host callback inside `idle` does. A refused call does
    /// nothing, answers as refused where it answers, and counts as a fault.
    ///
    /// Open: none of these calls is the audio thread's by contract. But
    /// JUCE's AAX wrapper calls `prepareToPlay` on the render thread for a
    /// longer block, so an `activate` that meets an `idle` waits there.
    ///
    /// No call unwinds: a panic inside one is caught and answered as a
    /// refusal. A block that panicked plays silence until the next
    /// `activate`.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../../doc/gain.rs")]
    /// use hapto_host::cabi::{
    ///     STATUS_CONTINUE, HaptoHost, HaptoLayout, HaptoProcess, plugin,
    /// };
    ///
    /// // A host's whole life with the plugin: create, activate, write a value,
    /// // process, destroy.
    /// let table = plugin::<Gain>();
    /// let (mut left, mut right) = ([1.0_f32; 4], [1.0_f32; 4]);
    /// let channels = [left.as_mut_ptr(), right.as_mut_ptr()];
    /// let block = HaptoProcess {
    ///     inputs: channels.as_ptr().cast(), // in place: the same buffers in both lists
    ///     outputs: channels.as_ptr(),
    ///     input_count: 2,
    ///     output_count: 2,
    ///     frames: 4,
    ///     ..HaptoProcess::NONE
    /// };
    /// // SAFETY: all calls on this thread; the lists hold two channels of four
    /// // frames that nothing else touches during the call.
    /// unsafe {
    ///     let instance = (table.create)(&HaptoHost::NONE);
    ///     assert!((table.activate)(instance, 48_000.0, 4, HaptoLayout { inputs: 2, outputs: 2 }));
    ///     (table.set)(instance, 0, 0.0); // -24 dB
    ///     assert_eq!((table.process)(instance, &block), STATUS_CONTINUE);
    ///     (table.destroy)(instance);
    /// }
    /// assert!(left[0] < 0.1);
    /// ```
    pub struct HaptoPlugin {
        /// `HAPTO_ABI_VERSION` as the plugin was built.
        pub abi_version: u32,
        /// How many main bus layouts it runs with; at least one. Any thread.
        pub layout_count: unsafe extern "C" fn() -> u32,
        /// The layout at `index`, the first the default. Any thread.
        #[args(index, layout)]
        pub layout: unsafe extern "C" fn(u32, *mut HaptoLayout) -> bool,
        /// A new instance, or null. `host` is copied, and may be null. Any
        /// thread, which becomes the main thread of a plugin that cannot
        /// move between threads. A plugin that can move also answers null
        /// when it dropped parts that the main thread's tick must reach, and
        /// writes a line that says so.
        #[args(host)]
        pub create: unsafe extern "C" fn(*const HaptoHost) -> *mut HaptoInstance,
        /// Deactivates and frees the instance, ending every gesture the host
        /// still has open.
        ///
        /// Main thread, with no other call into the instance running but the
        /// `idle` whose host callback makes this `destroy`. From such a
        /// callback the instance leaks, deactivated, and makes no further
        /// callback. A refused `destroy` leaks the instance too, and only its
        /// processor is dropped there. For a plugin that can move, a
        /// `destroy` is refused when it meets a call on another thread, which
        /// it does not wait for. That call goes on using the instance until it
        /// returns, and may make a callback after `destroy` does.
        #[args(instance)]
        pub destroy: unsafe extern "C" fn(*mut HaptoInstance),
        /// How many parameters it has. Any thread.
        #[args(instance)]
        pub param_count: unsafe extern "C" fn(*mut HaptoInstance) -> u32,
        /// The parameter at `index`, in the order hosts list them: depth
        /// first through the groups, each in declaration order. Any
        /// thread.
        #[args(instance, index, info)]
        pub param_info: unsafe extern "C" fn(*mut HaptoInstance, u32, *mut HaptoParamInfo) -> bool,
        /// The parameter's value, as 0..1. Any thread, the audio thread
        /// included.
        #[args(instance, index)]
        pub get: unsafe extern "C" fn(*mut HaptoInstance, u32) -> f64,
        /// A host write of 0..1: the host's automation or a control.
        /// Any thread, the audio thread included.
        #[args(instance, index, normalized)]
        pub set: unsafe extern "C" fn(*mut HaptoInstance, u32, f64),
        /// Whether a write of `normalized` that the host is about to make
        /// only sends back a value that it was shown in the last half second.
        /// It forgets that value, so it returns false for the same write a
        /// second time.
        ///
        /// A host may write each value that it is shown back a few blocks
        /// later, when the parameter may have moved on. So a caller calls this
        /// before `set`, and makes no write that it returns true for. It is
        /// only for a host that sends such values back, and never for
        /// automation, which must always land. Any thread, the audio thread
        /// included.
        #[args(instance, index, normalized)]
        pub take_echo: unsafe extern "C" fn(*mut HaptoInstance, u32, f64) -> bool,
        /// The text for `normalized`, written to `text` with a terminator, cut
        /// at a character to fit `capacity`.
        ///
        /// Answers the whole text's length, so a caller can tell it was cut.
        /// With no room (a null `text` or a `capacity` of 0), it writes nothing
        /// and answers the length, so a caller can size a buffer. Any thread
        /// but audio.
        #[args(instance, index, normalized, text, capacity)]
        pub text: unsafe extern "C" fn(*mut HaptoInstance, u32, f64, *mut CChar, usize) -> usize,
        /// The 0..1 value `text` means, into `normalized`; false when it
        /// means none. Any thread but audio.
        #[args(instance, index, text, normalized)]
        pub parse: unsafe extern "C" fn(*mut HaptoInstance, u32, HaptoStr, *mut f64) -> bool,
        /// Builds the processor for a sample rate, a block size and one of the
        /// layouts, replacing any earlier one, which the plugin takes back
        /// first. If the plugin then fails to build one, blocks play silence.
        ///
        /// A block size past `HAPTO_MAX_FRAMES` builds for that many. `latency`
        /// and `tail` answer for it on return. Main thread.
        #[args(instance, sample_rate, max_frames, layout)]
        pub activate: unsafe extern "C" fn(*mut HaptoInstance, f64, u32, HaptoLayout) -> bool,
        /// Takes the processor back. Main thread.
        #[args(instance)]
        pub deactivate: unsafe extern "C" fn(*mut HaptoInstance),
        /// The main thread's tick, about 60 times a second from `create` to
        /// `destroy`. The host callbacks run inside it; a tick called
        /// from inside one of them does nothing. Main thread.
        #[args(instance)]
        pub idle: unsafe extern "C" fn(*mut HaptoInstance),
        /// The processing delay in frames, as last read. Any thread.
        #[args(instance)]
        pub latency: unsafe extern "C" fn(*mut HaptoInstance) -> u32,
        /// The tail in frames, `HAPTO_TAIL_NONE` or `HAPTO_TAIL_INFINITE`, as
        /// last read. Any thread.
        #[args(instance)]
        pub tail: unsafe extern "C" fn(*mut HaptoInstance) -> u32,
        /// Hands the saved block to `write`, once. Any thread but audio.
        #[args(instance, context, write)]
        pub save: unsafe extern "C" fn(*mut HaptoInstance, *mut c_void, Option<WriteFn>) -> bool,
        /// Loads a saved block; false when it is not one, which changes
        /// nothing, as a block longer than 64 MiB is not. Any thread but
        /// audio.
        #[args(instance, data, length)]
        pub load: unsafe extern "C" fn(*mut HaptoInstance, *const u8, usize) -> bool,
        /// Clears what the processor carries between blocks, before the
        /// next one. Any thread.
        #[args(instance)]
        pub reset: unsafe extern "C" fn(*mut HaptoInstance),
        /// Processes one block; answers a `HAPTO_STATUS_` value. Audio
        /// thread: never allocates, locks or waits. A block of 0 frames may
        /// come on another thread, as a host's flush that JUCE passes on
        /// does. No two calls overlap, and one that meets another plays
        /// nothing and loses its MIDI.
        #[args(instance, block)]
        pub process: unsafe extern "C" fn(*mut HaptoInstance, *const HaptoProcess) -> u32,
    }
}

impl HaptoStr {
    /// Lends `text` to the C interface as a string view.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_host::cabi::HaptoStr;
    ///
    /// let key = HaptoStr::new("gain");
    /// assert_eq!(key.length, 4);
    /// // SAFETY: the view points into the `'static` text it was made from.
    /// let bytes = unsafe { std::slice::from_raw_parts(key.data.cast::<u8>(), key.length) };
    /// assert_eq!(bytes, b"gain");
    /// ```
    pub fn new(text: &'static str) -> Self {
        HaptoStr {
            data: text.as_ptr().cast(),
            length: text.len(),
        }
    }
}

impl HaptoShown {
    /// Parameter 0 at 0, to fill a caller's room.
    pub const NONE: HaptoShown = HaptoShown {
        index: 0,
        normalized: 0.0,
    };
}

impl HaptoPacket {
    /// An empty packet, at frame 0 with every word 0, to fill a caller's room.
    pub const NONE: HaptoPacket = HaptoPacket {
        frame: 0,
        words: [0; 4],
    };
}

impl From<HaptoPacket> for Event {
    /// Returns the packet as an event at its frame, marked as sent unchanged.
    fn from(packet: HaptoPacket) -> Event {
        Event::new(packet.frame, packet.words)
    }
}

impl From<Event> for HaptoPacket {
    /// Returns the event's packet at its frame, without the event's origin.
    fn from(event: Event) -> HaptoPacket {
        HaptoPacket {
            frame: event.offset,
            words: event.words,
        }
    }
}

impl HaptoProcess {
    /// A block with no frames, no channels and no MIDI, for a caller to fill
    /// in.
    pub const NONE: HaptoProcess = HaptoProcess {
        inputs: std::ptr::null(),
        outputs: std::ptr::null(),
        input_count: 0,
        output_count: 0,
        frames: 0,
        midi_in_count: 0,
        midi_in: std::ptr::null(),
        midi_out: std::ptr::null_mut(),
        midi_out_count: std::ptr::null_mut(),
        midi_out_capacity: 0,
        flags: 0,
        midi_in_dropped: 0,
        shown_capacity: 0,
        shown: std::ptr::null_mut(),
        shown_count: std::ptr::null_mut(),
    };
}

impl HaptoHost {
    /// No callbacks: a host that listens to nothing.
    pub const NONE: HaptoHost = HaptoHost {
        context: std::ptr::null_mut(),
        begin_edit: None,
        perform_edit: None,
        show_value: None,
        end_edit: None,
        restart: None,
        flags: 0,
    };
}
