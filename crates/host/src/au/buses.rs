//! The component's buses: their formats, where the input comes from, and the
//! channel counts the component publishes.
//!
//! The component has one output bus, and one input bus when the plugin
//! declares a layout with inputs. Each bus takes 32-bit floats, native,
//! packed and non-interleaved, as Apple's base classes take them, and its
//! format changes only while the instance is uninitialized. An input that
//! another unit feeds takes that unit's format.

use std::ffi::c_void;

use objc2_audio_toolbox::{
    AUChannelInfo, AURenderCallbackStruct, AudioComponentInstance, AudioUnitConnection,
    kAudioUnitErr_FormatNotSupported, kAudioUnitErr_InvalidPropertyValue,
    kAudioUnitErr_PropertyNotWritable, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Output,
};
use objc2_core_audio_types::{
    AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp, kAudioFormatFlagIsBigEndian,
    kAudioFormatFlagIsFloat, kAudioFormatFlagIsNonInterleaved, kAudioFormatFlagIsPacked,
    kAudioFormatLinearPCM,
};

use super::data::{AnyBitPattern, unit_property};
use super::host::Unit;
use super::instance::{Bus, Instance};
use crate::layout::Width;
use crate::{Plugin, first_width, widths};

/// The sample rate of a bus that no host has set.
const DEFAULT_RATE: f64 = 44_100.0;

/// The bytes of one sample.
pub(super) const SAMPLE_BYTES: u32 = 4;

/// The highest sample rate a format may have, as Apple's base classes allow.
const MAX_RATE: f64 = 3_000_000.0;

/// One bus's format.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Format {
    pub(super) channels: u32,
    pub(super) rate: f64,
}

impl Format {
    /// A bus of `channels` channels at the default rate.
    pub(super) fn new(channels: usize) -> Format {
        Format {
            channels: u32::try_from(channels).unwrap_or(u32::MAX),
            rate: DEFAULT_RATE,
        }
    }

    /// Returns the format as AudioToolbox describes it.
    pub(super) fn description(self) -> AudioStreamBasicDescription {
        AudioStreamBasicDescription {
            mSampleRate: self.rate,
            mFormatID: kAudioFormatLinearPCM,
            mFormatFlags: kAudioFormatFlagIsFloat
                | kAudioFormatFlagIsPacked
                | kAudioFormatFlagIsNonInterleaved,
            mBytesPerPacket: SAMPLE_BYTES,
            mFramesPerPacket: 1,
            mBytesPerFrame: SAMPLE_BYTES,
            mChannelsPerFrame: self.channels,
            mBitsPerChannel: 32,
            mReserved: 0,
        }
    }

    /// Returns the format that `description` describes, or `None` for one the
    /// component doesn't take.
    pub(super) fn of(description: &AudioStreamBasicDescription) -> Option<Format> {
        let flags = description.mFormatFlags;
        let channels = description.mChannelsPerFrame;
        // A mono stream is the same interleaved or not.
        let separate = flags & kAudioFormatFlagIsNonInterleaved != 0 || channels == 1;
        let native = cfg!(target_endian = "big") == (flags & kAudioFormatFlagIsBigEndian != 0);
        let takes = description.mFormatID == kAudioFormatLinearPCM
            && flags & kAudioFormatFlagIsFloat != 0
            && separate
            && native
            && description.mBitsPerChannel == 32
            && description.mFramesPerPacket == 1
            && description.mBytesPerFrame == SAMPLE_BYTES
            && description.mBytesPerPacket == SAMPLE_BYTES
            && (1..=1024).contains(&channels)
            && description.mSampleRate > 0.0
            && description.mSampleRate < MAX_RATE;
        takes.then_some(Format {
            channels,
            rate: description.mSampleRate,
        })
    }
}

/// Returns the layout that the buses start with: the first that `P` declares
/// with inputs, or its first if none has inputs, so an input bus never starts
/// with no channels.
pub(super) const fn default_width<P: Plugin>() -> Width {
    let widths = widths::<P>();
    let mut index = 0;
    while index < widths.len() {
        if widths[index].inputs > 0 {
            return widths[index];
        }
        index += 1;
    }
    first_width::<P>()
}

/// Returns whether `P` has an input bus: whether any layout it declares has
/// inputs.
pub(super) const fn has_input<P: Plugin>() -> bool {
    default_width::<P>().inputs > 0
}

/// Returns the channel counts that `P` runs at, as the component publishes
/// them, in the order the plugin declares its layouts. A plugin with an input
/// bus leaves out its layouts with no inputs, because the bus always has
/// channels.
pub(super) fn channel_infos<P: Plugin>() -> Vec<AUChannelInfo> {
    let count = |channels: usize| i16::try_from(channels).unwrap_or(i16::MAX);
    let input = has_input::<P>();
    widths::<P>()
        .iter()
        .filter(|width| !input || width.inputs > 0)
        .map(|width| AUChannelInfo {
            inChannels: count(width.inputs),
            outChannels: count(width.outputs),
        })
        .collect()
}

/// Returns the layout that the buses' formats make, if `P` declares it.
pub(super) fn layout<P: Plugin>(input: Format, output: Format) -> Option<Width> {
    let inputs = if has_input::<P>() { input.channels } else { 0 };
    let layout = Width::new(
        usize::try_from(inputs).ok()?,
        usize::try_from(output.channels).ok()?,
    );
    widths::<P>().contains(&layout).then_some(layout)
}

/// Sets `bus`'s format to `description`, if the component takes it. The
/// format it has may always be set again, and another one only while
/// uninitialized. Returns whether the format changed.
pub(super) fn set_format(
    bus: &mut Bus,
    description: &AudioStreamBasicDescription,
    initialized: bool,
) -> Result<bool, i32> {
    let format = Format::of(description).ok_or(kAudioUnitErr_FormatNotSupported)?;
    if format == bus.format {
        return Ok(false);
    }
    if initialized {
        return Err(kAudioUnitErr_PropertyNotWritable);
    }
    bus.format = format;
    Ok(true)
}

/// A host's render callback, as `AUComponent.h` declares it, with its
/// pointers as the host may pass them.
pub(super) type RenderProc = unsafe extern "C-unwind" fn(
    *mut c_void,
    *mut u32,
    *const AudioTimeStamp,
    u32,
    u32,
    *mut AudioBufferList,
) -> i32;

/// Where the input bus's audio comes from.
#[derive(Debug, Clone, Copy)]
pub(super) enum Source {
    /// Nowhere yet.
    None,
    /// Another unit's output bus, which the component renders.
    Connection { unit: Unit, output: u32 },
    /// A callback of the host's, which fills the component's own buffers.
    Callback {
        proc_: RenderProc,
        data: *mut c_void,
    },
}

// SAFETY: a source holds a component instance, which AudioToolbox resolves on
// any thread, or a host's callback and its data, which the host lets the
// component call on its render thread.
unsafe impl Send for Source {}
// SAFETY: as for `Send`: a source is only copied and called through.
unsafe impl Sync for Source {}

impl Source {
    /// A connection to `unit`'s output `output`, or none for a null unit.
    pub(super) fn connection(unit: AudioComponentInstance, output: u32) -> Source {
        if unit.is_null() {
            Source::None
        } else {
            Source::Connection {
                unit: Unit::new(unit),
                output,
            }
        }
    }
}

/// `AURenderCallbackStruct`, with the callback's pointers as a host may pass
/// them.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct RenderCallback {
    pub(super) proc_: Option<RenderProc>,
    pub(super) data: *mut c_void,
}

const _: () = assert!(size_of::<RenderCallback>() == size_of::<AURenderCallbackStruct>());

// SAFETY: a nullable function pointer and a raw pointer, which have no
// invalid bit pattern.
unsafe impl AnyBitPattern for RenderCallback {}
// SAFETY: a raw pointer and numbers.
unsafe impl AnyBitPattern for AudioUnitConnection {}

impl<P: Plugin> Instance<P> {
    /// Whether another unit's output feeds the input.
    pub(super) fn is_connected(&self) -> bool {
        matches!(self.shared.source.get(), Source::Connection { .. })
    }

    /// Feeds the input from another unit's output, in that output's format,
    /// or from nowhere if the connection names no unit. Returns whether the
    /// input's format changed.
    pub(super) fn connect(&self, connection: AudioUnitConnection) -> Result<bool, i32> {
        let source = Source::connection(connection.sourceAudioUnit, connection.sourceOutputNumber);
        let mut changed = false;
        if let Source::Connection { unit, output } = source {
            // A unit that pulled its input from itself would never return.
            if self.unit() == Some(unit) {
                return Err(kAudioUnitErr_InvalidPropertyValue);
            }
            // Read before the state's lock is taken, because the source may
            // be any unit, and it may call back in.
            // SAFETY: a unit that the host connects is open.
            let description: AudioStreamBasicDescription = unsafe {
                unit_property(
                    unit.get(),
                    kAudioUnitProperty_StreamFormat,
                    kAudioUnitScope_Output,
                    output,
                )
            }?;
            changed = set_format(&mut self.state().input, &description, self.is_initialized())?;
        }
        self.shared.source.set(source);
        Ok(changed)
    }

    /// Feeds the input from the host's callback, or from nowhere if it names
    /// none.
    pub(super) fn set_render_callback(&self, callback: RenderCallback) {
        self.shared.source.set(match callback.proc_ {
            Some(proc_) => Source::Callback {
                proc_,
                data: callback.data,
            },
            None => Source::None,
        });
    }
}
