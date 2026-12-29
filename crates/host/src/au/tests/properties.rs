//! The properties that a host sets a unit up with and reads back: its
//! buses' rates, formats and channel counts, a connection's hold on the
//! input, the host's callbacks and render mode, MIDI, latency and tail, and
//! the size rules of the calls that copy a property.

use std::cell::RefCell;
use std::ffi::c_void;

use objc2_audio_toolbox::{
    AudioComponentInstance, HostCallbackInfo, kAudioUnitErr_FormatNotSupported,
    kAudioUnitErr_Initialized, kAudioUnitErr_InvalidProperty, kAudioUnitErr_InvalidPropertyValue,
    kAudioUnitErr_InvalidScope, kAudioUnitErr_PropertyNotWritable,
    kAudioUnitProperty_AudioUnitMIDIProtocol, kAudioUnitProperty_ElementCount,
    kAudioUnitProperty_HostCallbacks, kAudioUnitProperty_MakeConnection,
    kAudioUnitProperty_MaximumFramesPerSlice, kAudioUnitProperty_OfflineRender,
    kAudioUnitProperty_SampleRate, kAudioUnitProperty_ShouldAllocateBuffer,
    kAudioUnitProperty_StreamFormat, kAudioUnitProperty_SupportedNumChannels,
    kMusicDeviceProperty_InstrumentCount,
};
use objc2_core_audio_types::{
    AudioStreamBasicDescription, kAudioFormatFlagIsBigEndian, kAudioFormatFlagIsNonInterleaved,
    kAudioFormatFlagIsPacked, kAudioFormatFlagIsSignedInteger,
};

use super::{
    AnyBitPattern, Effect, Format, GLOBAL, INPUT, MONO_48K, MidiEffect, OK, OUTPUT, PARAM_ERROR,
    Player, Refused, Synth, Table, TestHost, connection, listen, mono_source, seen,
};
use crate::au::code;
use crate::layout::Width;
use crate::{AuCodes, Parts, Plugin, PluginInfo, ProcessSetup, Tail};

/// An effect whose first layout has no inputs, and whose second has.
struct Late {
    parts: Parts,
}

impl Plugin for Late {
    const INFO: PluginInfo = PluginInfo {
        name: "Late",
        id: "dev.hapto.au.late",
        au_codes: crate::AuCodes {
            subtype: *b"late",
            manufacturer: *b"Hapt",
        },
        layouts: &[Width::STEREO_OUT, Width::STEREO],
        ..Effect::INFO
    };
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        seen(|seen| *seen = super::Seen::default());
        Late { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// An effect whose layouts all lack inputs, which Logic and `auval` refuse.
/// No test opens it.
struct Inputless {
    parts: Parts,
}

impl Plugin for Inputless {
    const INFO: PluginInfo = PluginInfo {
        name: "Inputless",
        id: "dev.hapto.au.inputless",
        layouts: &[Width::STEREO_OUT],
        ..Effect::INFO
    };
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        Inputless { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// An effect whose AU subtype and manufacturer code are `SUBTYPE` and
/// `MANUFACTURER`, as numbers. No test opens it.
struct Coded<const SUBTYPE: u32, const MANUFACTURER: u32> {
    parts: Parts,
}

impl<const SUBTYPE: u32, const MANUFACTURER: u32> Plugin for Coded<SUBTYPE, MANUFACTURER> {
    const INFO: PluginInfo = PluginInfo {
        name: "Coded",
        id: "dev.hapto.au.coded",
        au_codes: AuCodes {
            subtype: SUBTYPE.to_be_bytes(),
            manufacturer: MANUFACTURER.to_be_bytes(),
        },
        ..Effect::INFO
    };
    type Params = Table;
    type Processor = Player;

    fn new(_: Table, parts: Parts) -> Self {
        Coded { parts }
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Player {
        Player::new(&self.parts, setup)
    }
}

/// The channel counts of one layout, as `AUChannelInfo` lays them out.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Channels {
    inputs: i16,
    outputs: i16,
}

// SAFETY: numbers.
unsafe impl AnyBitPattern for Channels {}

/// The layout of `inputs` and `outputs` channels.
fn channels(inputs: i16, outputs: i16) -> Channels {
    Channels { inputs, outputs }
}

#[test]
#[should_panic(expected = "an Audio Units effect needs a layout with inputs")]
fn the_export_check_refuses_an_effect_with_no_layout_that_has_inputs() {
    crate::au::check::<Inputless>();
}

#[test]
#[should_panic(expected = "manufacturer code is lower-case letters alone")]
fn the_export_check_refuses_a_manufacturer_code_of_lower_case_letters_alone() {
    crate::au::check::<Coded<{ code(*b"SmGn") }, { code(*b"hapt") }>>();
}

#[test]
#[should_panic(expected = "AU subtype isn't four printable ASCII characters")]
fn the_export_check_refuses_an_au_code_that_is_not_printable_ascii() {
    crate::au::check::<Coded<{ code(*b"Sm\tG") }, { code(*b"Hapt") }>>();
}

#[test]
fn the_export_check_passes_an_instrument_with_no_inputs_and_an_effect_with_some() {
    crate::au::check::<Synth>();
    crate::au::check::<Effect>();
    crate::au::check::<Late>();
}

#[test]
fn the_supported_channel_counts_leave_out_the_layouts_with_no_inputs_where_there_is_an_input_bus() {
    let supported = kAudioUnitProperty_SupportedNumChannels;
    let effect = TestHost::<Effect>::new();
    assert_eq!(effect.info(supported, GLOBAL, 0), Ok((8, false)));
    assert_eq!(
        effect.get_list(supported, GLOBAL, 0),
        Ok(vec![channels(2, 2), channels(1, 1)])
    );
    let synth = TestHost::<Synth>::new();
    assert_eq!(
        synth.get_list(supported, GLOBAL, 0),
        Ok(vec![channels(0, 2)])
    );
    let late = TestHost::<Late>::new();
    assert_eq!(
        late.get_list(supported, GLOBAL, 0),
        Ok(vec![channels(2, 2)])
    );
}

#[test]
fn an_effect_whose_first_layout_has_no_inputs_starts_its_input_bus_at_the_first_that_has() {
    let unit = TestHost::<Late>::new();
    let format = kAudioUnitProperty_StreamFormat;
    let input: AudioStreamBasicDescription = unit.get(format, INPUT, 0).expect("an input");
    assert_eq!(input.mChannelsPerFrame, 2);
    assert_eq!(
        unit.get::<u32>(kAudioUnitProperty_ElementCount, INPUT, 0),
        Ok(1)
    );
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(seen(|seen| seen.setups[0].layout), Width::STEREO);
    assert_eq!(unit.render(16, 2).map(drop), Ok(()));
}

#[test]
fn a_bus_s_sample_rate_is_its_format_s_and_changes_only_while_uninitialized() {
    let changes = RefCell::new(Vec::new());
    let unit = TestHost::<Effect>::new();
    let (rate, format) = (
        kAudioUnitProperty_SampleRate,
        kAudioUnitProperty_StreamFormat,
    );
    listen(&unit, format, &changes);
    assert_eq!(unit.info(rate, OUTPUT, 0), Ok((8, true)));
    assert_eq!(unit.set(rate, OUTPUT, 0, &48_000.0_f64), Ok(()));
    assert_eq!(
        changes.take(),
        [(format, OUTPUT, 0)],
        "the format's listeners"
    );
    let output: AudioStreamBasicDescription = unit.get(format, OUTPUT, 0).expect("a format");
    assert_eq!(
        Format::of(&output),
        Some(Format {
            channels: 2,
            rate: 48_000.0
        })
    );
    assert_eq!(
        unit.get::<f64>(rate, GLOBAL, 0),
        Ok(48_000.0),
        "the global scope names the output"
    );
    assert_eq!(unit.get::<f64>(rate, INPUT, 0), Ok(44_100.0));
    assert_eq!(unit.set(rate, INPUT, 0, &48_000.0_f64), Ok(()));
    assert_eq!(changes.take(), [(format, INPUT, 0)]);
    assert_eq!(
        unit.set(rate, OUTPUT, 0, &0.0_f64),
        Err(Refused(kAudioUnitErr_FormatNotSupported))
    );

    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(seen(|seen| seen.setups[0].sample_rate), 48_000.0);
    assert_eq!(unit.info(rate, OUTPUT, 0), Ok((8, false)));
    assert_eq!(
        unit.set(rate, OUTPUT, 0, &96_000.0_f64),
        Err(Refused(kAudioUnitErr_PropertyNotWritable))
    );
    assert_eq!(unit.set(rate, OUTPUT, 0, &48_000.0_f64), Ok(()), "the same");
    assert_eq!(changes.take(), [], "nothing changed");
    drop(unit);
}

/// Returns `description` as `change` leaves it.
fn changed(
    description: AudioStreamBasicDescription,
    change: impl FnOnce(&mut AudioStreamBasicDescription),
) -> AudioStreamBasicDescription {
    let mut changed = description;
    change(&mut changed);
    changed
}

#[test]
fn a_format_the_component_does_not_take_is_refused_and_a_layout_the_plugin_lacks_fails_initialize()
{
    let unit = TestHost::<Effect>::new();
    let format = kAudioUnitProperty_StreamFormat;
    let stereo = Format {
        channels: 2,
        rate: 48_000.0,
    }
    .description();
    let formats = [
        (
            changed(stereo, |format| format.mFormatID = code(*b"aac ")),
            "not linear PCM",
        ),
        (
            changed(stereo, |format| {
                format.mFormatFlags = kAudioFormatFlagIsSignedInteger
                    | kAudioFormatFlagIsPacked
                    | kAudioFormatFlagIsNonInterleaved;
                format.mBitsPerChannel = 16;
                format.mBytesPerFrame = 2;
                format.mBytesPerPacket = 2;
            }),
            "16-bit integers",
        ),
        (
            changed(stereo, |format| {
                format.mFormatFlags &= !kAudioFormatFlagIsNonInterleaved;
                format.mBytesPerFrame = 8;
                format.mBytesPerPacket = 8;
            }),
            "interleaved",
        ),
        (
            changed(stereo, |format| {
                format.mFormatFlags |= kAudioFormatFlagIsBigEndian
            }),
            "big endian",
        ),
        (
            changed(stereo, |format| format.mSampleRate = 0.0),
            "no rate",
        ),
        (
            changed(stereo, |format| format.mSampleRate = 3_000_000.0),
            "a rate past Apple's limit",
        ),
        (
            changed(stereo, |format| format.mChannelsPerFrame = 0),
            "no channels",
        ),
        (
            changed(stereo, |format| format.mChannelsPerFrame = 1_025),
            "more channels than Apple's limit",
        ),
    ];
    for (description, what) in formats {
        assert_eq!(
            unit.set(format, OUTPUT, 0, &description),
            Err(Refused(kAudioUnitErr_FormatNotSupported)),
            "{what}"
        );
    }
    let read: AudioStreamBasicDescription = unit.get(format, OUTPUT, 0).expect("a format");
    assert_eq!(read.mChannelsPerFrame, 2, "unchanged");

    // One channel is the same interleaved or not.
    let mono = MONO_48K.description();
    let interleaved = changed(mono, |format| {
        format.mFormatFlags &= !kAudioFormatFlagIsNonInterleaved;
    });
    assert_eq!(unit.set(format, INPUT, 0, &interleaved), Ok(()));
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(
        unit.initialize(),
        Err(Refused(kAudioUnitErr_FormatNotSupported)),
        "one input and two outputs, which the plugin doesn't declare"
    );
    assert_eq!(unit.set(format, INPUT, 0, &stereo), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
}

#[test]
fn while_a_connection_feeds_the_input_the_input_s_format_and_rate_are_the_source_s() {
    let source = mono_source();
    let unit = TestHost::<Effect>::new();
    let (format, rate) = (
        kAudioUnitProperty_StreamFormat,
        kAudioUnitProperty_SampleRate,
    );
    let connect = |from: AudioComponentInstance| {
        unit.set(
            kAudioUnitProperty_MakeConnection,
            INPUT,
            0,
            &connection(from),
        )
    };
    assert_eq!(unit.info(format, INPUT, 0), Ok((40, true)));
    assert_eq!(connect(source.unit()), Ok(()));
    assert_eq!(unit.info(format, INPUT, 0), Ok((40, false)));
    assert_eq!(unit.info(rate, INPUT, 0), Ok((8, false)));
    let not_writable = Err(Refused(kAudioUnitErr_PropertyNotWritable));
    assert_eq!(
        unit.set(format, INPUT, 0, &MONO_48K.description()),
        not_writable,
        "even the format that it has"
    );
    assert_eq!(unit.set(rate, INPUT, 0, &96_000.0_f64), not_writable);
    assert_eq!(unit.info(format, OUTPUT, 0), Ok((40, true)), "the output");

    assert_eq!(
        connect(std::ptr::null_mut()),
        Ok(()),
        "a connection to no unit ends it"
    );
    assert_eq!(unit.info(format, INPUT, 0), Ok((40, true)));
    assert_eq!(unit.set(rate, INPUT, 0, &96_000.0_f64), Ok(()));
}

#[test]
fn a_connection_that_changes_the_input_s_format_notifies_its_listeners_before_the_connection_s() {
    let changes = RefCell::new(Vec::new());
    let source = mono_source();
    let unit = TestHost::<Effect>::new();
    let (format, make) = (
        kAudioUnitProperty_StreamFormat,
        kAudioUnitProperty_MakeConnection,
    );
    listen(&unit, format, &changes);
    listen(&unit, make, &changes);
    assert_eq!(unit.set(make, INPUT, 0, &connection(source.unit())), Ok(()));
    assert_eq!(changes.take(), [(format, INPUT, 0), (make, INPUT, 0)]);
    assert_eq!(unit.set(make, INPUT, 0, &connection(source.unit())), Ok(()));
    assert_eq!(
        changes.take(),
        [(make, INPUT, 0)],
        "the same source, in the same format"
    );
    drop(unit);
}

#[test]
fn the_host_s_callbacks_read_back_as_set_with_zeros_past_what_an_older_host_passed() {
    const SIZE: usize = size_of::<HostCallbackInfo>();
    let unit = TestHost::<Synth>::new();
    let callbacks = kAudioUnitProperty_HostCallbacks;
    let read = || unit.get::<[u8; SIZE]>(callbacks, GLOBAL, 0);
    assert_eq!(unit.info(callbacks, GLOBAL, 0), Ok((SIZE as u32, true)));
    assert_eq!(read(), Ok([0; SIZE]));
    let all: [u8; SIZE] = std::array::from_fn(|index| index as u8 + 1);
    assert_eq!(unit.set(callbacks, GLOBAL, 0, &all), Ok(()));
    assert_eq!(read(), Ok(all));
    assert_eq!(unit.set(callbacks, GLOBAL, 0, &[0xAB_u8; 16]), Ok(()));
    let mut older = [0; SIZE];
    older[..16].fill(0xAB);
    assert_eq!(read(), Ok(older), "an older host passes fewer");
    // SAFETY: no data, which the call takes as clearing the property.
    let cleared = unsafe {
        unit.handle()
            .set_raw(callbacks, GLOBAL, 0, std::ptr::null(), 0)
    };
    assert_eq!(cleared, Ok(()));
    assert_eq!(read(), Ok([0; SIZE]), "a host that clears them passes none");
}

#[test]
fn offline_rendering_is_a_setting_whose_listeners_hear_each_change() {
    let changes = RefCell::new(Vec::new());
    let unit = TestHost::<Effect>::new();
    let offline = kAudioUnitProperty_OfflineRender;
    listen(&unit, offline, &changes);
    assert_eq!(unit.get::<u32>(offline, GLOBAL, 0), Ok(0));
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.info(offline, GLOBAL, 0), Ok((4, true)), "initialized");
    assert_eq!(unit.set(offline, GLOBAL, 0, &1_u32), Ok(()));
    assert_eq!(unit.get::<u32>(offline, GLOBAL, 0), Ok(1));
    assert_eq!(unit.set(offline, GLOBAL, 0, &1_u32), Ok(()), "the same");
    assert_eq!(changes.take(), [(offline, GLOBAL, 0)], "once");
    drop(unit);
}

#[test]
fn whether_the_component_keeps_buffers_of_its_own_is_set_for_each_bus_while_uninitialized() {
    let unit = TestHost::<Effect>::new();
    let allocate = kAudioUnitProperty_ShouldAllocateBuffer;
    assert_eq!(unit.get::<u32>(allocate, INPUT, 0), Ok(1));
    assert_eq!(unit.set(allocate, OUTPUT, 0, &0_u32), Ok(()));
    assert_eq!(unit.get::<u32>(allocate, OUTPUT, 0), Ok(0));
    assert_eq!(unit.get::<u32>(allocate, INPUT, 0), Ok(1), "the other bus");
    assert_eq!(
        unit.info(allocate, GLOBAL, 0),
        Err(Refused(kAudioUnitErr_InvalidScope)),
        "a bus's own"
    );
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.info(allocate, OUTPUT, 0), Ok((4, false)));
    assert_eq!(
        unit.set(allocate, OUTPUT, 0, &1_u32),
        Err(Refused(kAudioUnitErr_Initialized))
    );
}

#[test]
fn a_component_that_takes_midi_offers_midi_2_and_only_an_instrument_counts_its_instruments() {
    let effect = TestHost::<Effect>::new();
    let midi_effect = TestHost::<MidiEffect>::new();
    let synth = TestHost::<Synth>::new();
    let protocol = kAudioUnitProperty_AudioUnitMIDIProtocol;
    let midi_2 = Ok(2); // kMIDIProtocol_2_0
    assert_eq!(midi_effect.get::<i32>(protocol, GLOBAL, 0), midi_2);
    assert_eq!(synth.get::<i32>(protocol, GLOBAL, 0), midi_2);
    assert_eq!(synth.info(protocol, GLOBAL, 0), Ok((4, false)));
    let none = Err(Refused(kAudioUnitErr_InvalidProperty));
    assert_eq!(effect.info(protocol, GLOBAL, 0), none);

    let instruments = kMusicDeviceProperty_InstrumentCount;
    assert_eq!(synth.get::<u32>(instruments, GLOBAL, 0), Ok(0));
    assert_eq!(midi_effect.info(instruments, GLOBAL, 0), none);
}

#[test]
fn the_latency_and_the_tail_are_in_seconds_at_the_output_s_rate_and_an_endless_tail_is_infinity() {
    let unit = TestHost::<Effect>::new();
    seen(|seen| {
        seen.latency = 480;
        seen.tail = Some(Tail::Frames(4_800));
    });
    assert_eq!(unit.set_buses(2, 48_000.0), Ok(()));
    assert_eq!(unit.feed(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!((unit.latency(), unit.tail()), (Ok(0.01), Ok(0.1)));

    seen(|seen| seen.tail = Some(Tail::Infinite));
    assert_eq!(unit.uninitialize(), Ok(()));
    assert_eq!(unit.initialize(), Ok(()));
    assert_eq!(unit.tail(), Ok(f64::INFINITY));
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C-unwind" {
    /// `AudioUnitGetProperty`, with the host's buffer and its size as
    /// pointers that a host may pass null.
    #[link_name = "AudioUnitGetProperty"]
    fn get_property(
        unit: AudioComponentInstance,
        id: u32,
        scope: u32,
        element: u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> i32;
}

#[test]
fn a_property_read_with_no_buffer_returns_its_size_and_one_into_a_short_buffer_its_first_bytes() {
    let unit = TestHost::<Effect>::new();
    let format = kAudioUnitProperty_StreamFormat;
    let read = |data: *mut c_void, size: Option<u32>| {
        let mut size = size;
        let pointer = size
            .as_mut()
            .map_or(std::ptr::null_mut(), std::ptr::from_mut);
        // SAFETY: an open instance, a size that is null or a place for one,
        // and data that is null or holds as many bytes as the size says.
        let status = unsafe { get_property(unit.unit(), format, OUTPUT, 0, data, pointer) };
        (status, size)
    };
    assert_eq!(read(std::ptr::null_mut(), Some(0)), (OK, Some(40)));
    let mut rate = [0xFF_u8; 8];
    let data = rate.as_mut_ptr().cast();
    assert_eq!(read(data, Some(8)), (OK, Some(8)));
    assert_eq!(
        f64::from_ne_bytes(rate),
        44_100.0,
        "the rate, the format's first field"
    );
    assert_eq!(read(data, Some(0)).0, PARAM_ERROR, "a buffer of no bytes");
    assert_eq!(read(data, None).0, PARAM_ERROR, "no size");
}

#[test]
fn a_property_set_needs_data_exactly_when_it_has_a_size_and_enough_of_it() {
    let unit = TestHost::<Effect>::new();
    let frames = kAudioUnitProperty_MaximumFramesPerSlice;
    let value: *const c_void = std::ptr::from_ref(&512_u32).cast();
    let set = |data: *const c_void, size: u32| {
        // SAFETY: data that is null or holds four bytes, and no more than
        // four said.
        unsafe { unit.handle().set_raw(frames, GLOBAL, 0, data, size) }
    };
    assert_eq!(
        set(std::ptr::null(), 4),
        Err(Refused(PARAM_ERROR)),
        "a size and no data"
    );
    assert_eq!(set(value, 0), Err(Refused(PARAM_ERROR)), "data and no size");
    assert_eq!(
        set(value, 2),
        Err(Refused(kAudioUnitErr_InvalidPropertyValue)),
        "too few bytes"
    );
    assert_eq!(unit.get::<u32>(frames, GLOBAL, 0), Ok(1156), "unchanged");
    assert_eq!(set(value, 4), Ok(()));
    assert_eq!(unit.get::<u32>(frames, GLOBAL, 0), Ok(512));
}
