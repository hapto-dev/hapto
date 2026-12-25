//! The test host's MIDI 2.0 and MIDI out: the protocol that it sets for its
//! own MIDI, the event lists that it sends, and the output callbacks that
//! record the lists that they receive.
//!
//! A callback copies each list into memory that the host made beforehand,
//! and [`TestHost::midi_out`] reads the copies once the render has returned,
//! so a render with MIDI out allocates nothing in the host either.

use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use block2::{Block, RcBlock};
use hapto_ump::{Event, MessageType};
use objc2_audio_toolbox::{
    AudioComponentInstance, kAudioUnitProperty_AudioUnitMIDIProtocol,
    kAudioUnitProperty_HostMIDIProtocol, kAudioUnitProperty_MIDIOutputCallback,
    kAudioUnitProperty_MIDIOutputEventListCallback,
};
use objc2_core_audio_types::AudioTimeStamp;

use super::{GLOBAL, Refused, TestHost};
use crate::Plugin;
use crate::au::data::InData;
use crate::au::midi_out::{EventListFn, PacketCallback};
use crate::au::protocol::MidiProtocol;

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C-unwind" {
    /// Sends a MIDI event list, as `MusicDevice.h` declares it, with the list
    /// as a pointer of its own, so the host needs no CoreMIDI bindings.
    fn MusicDeviceMIDIEventList(
        unit: AudioComponentInstance,
        offset: u32,
        list: *const c_void,
    ) -> i32;
}

/// The bytes of a block's pointer, the value of the event list's callback.
const POINTER_BYTES: u32 = size_of::<*const c_void>() as u32;

/// The bytes of the packet list's callback and its data.
const CALLBACK_BYTES: u32 = size_of::<PacketCallback>() as u32;

/// One of the component's MIDI output callbacks, which a host sets.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../../doc/echo.rs")]
/// use hapto_host::au::{MidiOut, MidiOutCallback, TestHost};
///
/// let host = TestHost::<Echo>::new();
/// // A host that sets no protocol takes MIDI 1.0 bytes through the older
/// // callback.
/// host.record_midi_out(MidiOutCallback::PacketList)?;
/// host.feed()?;
/// host.initialize()?;
/// host.midi([0x90, 60, 100], 8)?;
/// host.render(64, 2)?;
/// let MidiOut::PacketList { packets, .. } = &host.midi_out()[0] else {
///     panic!("a packet list");
/// };
/// assert_eq!(packets[0], (8, vec![0x90, 60, 100]));
/// # Ok::<(), hapto_host::au::Refused>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiOutCallback {
    /// `kAudioUnitProperty_MIDIOutputEventListCallback`, a block that takes a
    /// MIDI event list in the host's protocol.
    EventList,
    /// `kAudioUnitProperty_MIDIOutputCallback`, a function that takes a MIDI
    /// packet list of MIDI 1.0 bytes.
    PacketList,
}

/// One list that a host's MIDI output callback received.
///
/// # Examples
///
/// ```
#[doc = include_str!("../../../doc/echo.rs")]
/// use hapto_host::au::{MidiOut, MidiOutCallback, MidiProtocol, TestHost};
/// use hapto_host::Event;
///
/// let host = TestHost::<Echo>::new();
/// host.set_host_protocol(MidiProtocol::Midi2)?;
/// host.record_midi_out(MidiOutCallback::EventList)?;
/// host.feed()?;
/// host.initialize()?;
/// // A MIDI 2.0 note-on at frame 8 comes back as it was sent.
/// let note_on = Event::new(8, [0x4090_3C00, 0xC800_0000, 0, 0]);
/// host.midi_list(MidiProtocol::Midi2, &[note_on])?;
/// host.render(64, 2)?;
/// let sent = host.midi_out();
/// let MidiOut::EventList { protocol, events, .. } = &sent[0] else {
///     panic!("an event list");
/// };
/// assert_eq!(*protocol, MidiProtocol::Midi2);
/// assert_eq!((events[0].offset, events[0].words), (8, note_on.words));
/// # Ok::<(), hapto_host::au::Refused>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub enum MidiOut {
    /// A MIDI event list, which the block of
    /// [`MidiOutCallback::EventList`] received.
    EventList {
        /// The sample time that the call passed, the render's.
        sample_time: i64,
        /// The list's protocol.
        protocol: MidiProtocol,
        /// Each UMP message of the list, at its packet's time stamp, which is
        /// its frame in the render.
        events: Vec<Event>,
    },
    /// A MIDI packet list, which the function of
    /// [`MidiOutCallback::PacketList`] received.
    PacketList {
        /// The sample time of the time stamp that the call passed, the
        /// render's.
        sample_time: f64,
        /// Each packet's time stamp, which is its frame in the render, and
        /// its MIDI 1.0 bytes.
        packets: Vec<(u64, Vec<u8>)>,
    },
}

/// The most bytes of lists that the host keeps between two reads of what
/// it received.
const RECORDED_BYTES: usize = 4 * 1024 * 1024;

/// What the host's MIDI output callbacks received since the host last read
/// it.
#[derive(Debug)]
pub(super) struct Recorder(Mutex<Recorded>);

#[derive(Debug)]
struct Recorded {
    /// For each call, its callback, its sample time, the list's length and
    /// the list, one after another.
    bytes: Vec<u8>,
    /// The calls whose list didn't fit what the host made room for.
    lost: u32,
}

/// The bytes of a record before its list: its callback, its sample time and
/// the list's length.
const RECORD_HEAD: usize = 1 + 8 + 4;

impl Recorder {
    pub(super) fn new() -> Recorder {
        Recorder(Mutex::new(Recorded {
            bytes: Vec::with_capacity(RECORDED_BYTES),
            lost: 0,
        }))
    }

    /// Copies a list of `length` bytes at `list`, which `callback` received
    /// with the sample time whose bits are `sample_time`, without allocating.
    ///
    /// # Safety
    ///
    /// `list` is valid for reading `length` bytes.
    unsafe fn record(
        &self,
        callback: MidiOutCallback,
        sample_time: u64,
        list: *const u8,
        length: usize,
    ) {
        let mut recorded = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if recorded.bytes.len() + RECORD_HEAD + length > recorded.bytes.capacity() {
            recorded.lost += 1;
            return;
        }
        let kind = u8::from(callback == MidiOutCallback::PacketList);
        let length_bytes = u32::try_from(length).expect("a short list").to_ne_bytes();
        recorded.bytes.push(kind);
        recorded.bytes.extend_from_slice(&sample_time.to_ne_bytes());
        recorded.bytes.extend_from_slice(&length_bytes);
        // SAFETY: the caller's.
        let list = unsafe { std::slice::from_raw_parts(list, length) };
        recorded.bytes.extend_from_slice(list);
    }

    /// Returns what was recorded since the last call, and forgets it.
    fn take(&self) -> Vec<MidiOut> {
        let mut recorded = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            recorded.lost, 0,
            "the host had room for {RECORDED_BYTES} bytes of MIDI out between two reads"
        );
        let mut read = Vec::new();
        let mut rest = recorded.bytes.as_slice();
        while let Some((&kind, after)) = rest.split_first() {
            let (sample_time, after) = after.split_first_chunk::<8>().expect("a sample time");
            let (length, after) = after.split_first_chunk::<4>().expect("a length");
            let (list, after) = after.split_at(u32::from_ne_bytes(*length) as usize);
            let sample_time = u64::from_ne_bytes(*sample_time);
            read.push(if kind == 0 {
                event_list(sample_time.cast_signed(), list)
            } else {
                packet_list(f64::from_bits(sample_time), list)
            });
            rest = after;
        }
        recorded.bytes.clear();
        read
    }
}

/// Reads a word of `bytes` at `at`, in the machine's order.
fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

/// Reads a time stamp of `bytes` at `at`, in the machine's order.
fn stamp(bytes: &[u8], at: usize) -> u64 {
    u64::from_ne_bytes(bytes[at..at + 8].try_into().expect("eight bytes"))
}

/// Returns the length in bytes of the event list at `list`, up to the end of
/// its last packet.
///
/// # Safety
///
/// `list` is a whole event list.
unsafe fn event_list_length(list: *const u8) -> usize {
    // SAFETY: the caller's. Every read is of a field inside the list.
    unsafe {
        let count = list.add(4).cast::<u32>().read_unaligned();
        let mut at = 8;
        for _ in 0..count {
            let words = list.add(at + 8).cast::<u32>().read_unaligned() as usize;
            at += 12 + 4 * words;
        }
        at
    }
}

/// Whether a packet of a packet list starts at a multiple of four bytes.
const ALIGNED: bool = cfg!(any(target_arch = "aarch64", target_arch = "arm"));

/// Returns the length in bytes of the packet list at `list`, up to the end
/// of its last packet.
///
/// # Safety
///
/// `list` is a whole packet list, at a multiple of four bytes.
unsafe fn packet_list_length(list: *const u8) -> usize {
    // SAFETY: the caller's. Every read is of a field inside the list.
    unsafe {
        let count = list.cast::<u32>().read_unaligned();
        let mut end = 4_usize;
        for _ in 0..count {
            let start = if ALIGNED {
                end.next_multiple_of(4)
            } else {
                end
            };
            let length = list.add(start + 8).cast::<u16>().read_unaligned();
            end = start + 10 + usize::from(length);
        }
        end
    }
}

/// Reads a recorded event list.
fn event_list(sample_time: i64, list: &[u8]) -> MidiOut {
    let protocol = MidiProtocol::of(word(list, 0).cast_signed()).expect("a protocol");
    let mut events = Vec::new();
    let mut at = 8;
    for _ in 0..word(list, 4) {
        let frame = u32::try_from(stamp(list, at)).expect("a frame");
        let count = word(list, at + 8) as usize;
        let words: Vec<u32> = (0..count)
            .map(|index| word(list, at + 12 + 4 * index))
            .collect();
        let mut rest = words.as_slice();
        while let Some(&first) = rest.first() {
            let (message, after) = rest.split_at(MessageType::of(first).words());
            let mut packet = [0; 4];
            packet[..message.len()].copy_from_slice(message);
            events.push(Event::new(frame, packet));
            rest = after;
        }
        at += 12 + 4 * count;
    }
    MidiOut::EventList {
        sample_time,
        protocol,
        events,
    }
}

/// Reads a recorded packet list.
fn packet_list(sample_time: f64, list: &[u8]) -> MidiOut {
    let mut packets = Vec::new();
    let mut end = 4_usize;
    for _ in 0..word(list, 0) {
        let start = if ALIGNED {
            end.next_multiple_of(4)
        } else {
            end
        };
        let length = usize::from(u16::from_ne_bytes([list[start + 8], list[start + 9]]));
        let data = list[start + 10..start + 10 + length].to_vec();
        packets.push((stamp(list, start), data));
        end = start + 10 + length;
    }
    MidiOut::PacketList {
        sample_time,
        packets,
    }
}

/// The host's packet list callback, which records each list in the
/// [`Recorder`] at `data`.
unsafe extern "C-unwind" fn record_packets(
    data: *mut c_void,
    time: *const AudioTimeStamp,
    _output: u32,
    list: *const c_void,
) -> i32 {
    // SAFETY: the host's own recorder, which outlives the instance, and the
    // component's time stamp and whole list, valid for the call.
    unsafe {
        let recorder = &*data.cast::<Recorder>();
        let sample_time = (*time).mSampleTime.to_bits();
        let list = list.cast::<u8>();
        let length = packet_list_length(list);
        recorder.record(MidiOutCallback::PacketList, sample_time, list, length);
    }
    0
}

impl<P: Plugin> TestHost<P> {
    /// Sets the protocol of the host's own MIDI, as a host sets it before it
    /// initializes the instance.
    ///
    /// # Errors
    ///
    /// What AudioToolbox refused it with. AudioToolbox on macOS 26.3 returns no
    /// error, even when the component refuses the value. The component reports
    /// a protocol that is set while the instance is initialized from
    /// `Uninitialize` on.
    pub fn set_host_protocol(&self, protocol: MidiProtocol) -> Result<(), Refused> {
        self.handle().set(
            kAudioUnitProperty_HostMIDIProtocol,
            GLOBAL,
            0,
            &protocol.id(),
        )
    }

    /// Returns the protocol that the component reports.
    ///
    /// AudioToolbox on macOS 26.3 reads it at each `Initialize` and converts
    /// the MIDI of this host to it. Before the first `Initialize` it converts
    /// to MIDI 1.0, whatever the component reports.
    ///
    /// # Errors
    ///
    /// What the component refused the read with, such as
    /// `kAudioUnitErr_InvalidProperty` for an effect that takes no MIDI.
    ///
    /// # Panics
    ///
    /// When the component reports a protocol that CoreMIDI doesn't have.
    pub fn midi_protocol(&self) -> Result<MidiProtocol, Refused> {
        let id: i32 = self
            .handle()
            .get(kAudioUnitProperty_AudioUnitMIDIProtocol, GLOBAL, 0)?;
        Ok(MidiProtocol::of(id).expect("a protocol that CoreMIDI has"))
    }

    /// Sends `events` to be played at their frames of the next render, in a
    /// MIDI event list of `protocol`, each event in a packet of its own.
    ///
    /// # Errors
    ///
    /// What the component or AudioToolbox refused it with. An effect that
    /// takes no MIDI has no MIDI selectors, so AudioToolbox refuses it with
    /// `kAudio_UnimplementedError`.
    pub fn midi_list(&self, protocol: MidiProtocol, events: &[Event]) -> Result<(), Refused> {
        let mut list = vec![protocol.id().cast_unsigned(), 0];
        for event in events {
            let words = event.message_type().words();
            let [a, b, c, d, e, f, g, h] = u64::from(event.offset).to_ne_bytes();
            let stamp = [
                u32::from_ne_bytes([a, b, c, d]),
                u32::from_ne_bytes([e, f, g, h]),
            ];
            list.extend(stamp);
            list.push(words as u32);
            list.extend(event.words.iter().take(words));
            list[1] += 1;
        }
        // SAFETY: an open instance, and a whole list.
        Refused::check(unsafe { MusicDeviceMIDIEventList(self.unit, 0, list.as_ptr().cast()) })
    }

    /// Sets `callback`, through AudioToolbox, to one of the host's own, which
    /// records each list that it receives for [`midi_out`](Self::midi_out).
    ///
    /// On macOS 26.3, AudioToolbox sets both of the component's callbacks to
    /// its own and passes on what the component sends, so the host's callback
    /// receives AudioToolbox's lists rather than the component's.
    /// [`set_midi_out_in_component`](Self::set_midi_out_in_component) sets one
    /// in the component itself.
    ///
    /// # Errors
    ///
    /// What the component or AudioToolbox refused it with, such as
    /// `kAudioUnitErr_InvalidProperty` for a plugin that sends no MIDI, or
    /// `kAudio_UnimplementedError` on macOS 26.3 for the event list's callback
    /// from a host that set no protocol of its own.
    pub fn record_midi_out(&self, callback: MidiOutCallback) -> Result<(), Refused> {
        match callback {
            MidiOutCallback::EventList => {
                let block = self.recording_block();
                let pointer = std::ptr::from_ref::<Block<EventListFn>>(&block);
                // The component copies the block, so this one may go.
                self.handle().set(
                    kAudioUnitProperty_MIDIOutputEventListCallback,
                    GLOBAL,
                    0,
                    &pointer,
                )
            }
            MidiOutCallback::PacketList => self.handle().set(
                kAudioUnitProperty_MIDIOutputCallback,
                GLOBAL,
                0,
                &self.recording_callback(),
            ),
        }
    }

    /// Sets `callback` in the component itself, past AudioToolbox, to one of
    /// the host's own, or clears it when `on` is false.
    ///
    /// On macOS 26.3, AudioToolbox refuses a host's clearing of either
    /// callback, and the component's next MIDI out then crashes in
    /// AudioToolbox's code, and AudioToolbox never sets the packet list's
    /// callback alone. So the component's handling of a cleared callback and
    /// of the packet list's alone is tested this way.
    ///
    /// # Errors
    ///
    /// What the component refused it with.
    #[doc(hidden)]
    pub fn set_midi_out_in_component(
        &self,
        callback: MidiOutCallback,
        on: bool,
    ) -> Result<(), Refused> {
        let instance = self.instance();
        let set = match callback {
            MidiOutCallback::EventList => {
                let block = self.recording_block();
                let pointer: *const Block<EventListFn> = if on {
                    std::ptr::from_ref(&*block)
                } else {
                    std::ptr::null()
                };
                // SAFETY: the pointer lives through the call.
                let data =
                    unsafe { InData::new(std::ptr::from_ref(&pointer).cast(), POINTER_BYTES) };
                instance.set_event_list_callback(data)
            }
            MidiOutCallback::PacketList => {
                let callback = if on {
                    self.recording_callback()
                } else {
                    PacketCallback {
                        proc_: None,
                        data: std::ptr::null_mut(),
                    }
                };
                // SAFETY: the callback lives through the call.
                let data =
                    unsafe { InData::new(std::ptr::from_ref(&callback).cast(), CALLBACK_BYTES) };
                instance.set_packet_callback(data)
            }
        };
        set.map_err(Refused)
    }

    /// Returns a block that records each event list that it receives.
    fn recording_block(&self) -> RcBlock<EventListFn> {
        let recorder = std::ptr::from_ref::<Recorder>(&self.recorder);
        RcBlock::new(move |sample: i64, _output: u8, list: *const c_void| {
            // SAFETY: the host's own recorder, which outlives the instance,
            // and the component's whole list, valid for the call.
            unsafe {
                let list = list.cast::<u8>();
                let length = event_list_length(list);
                let sample = sample.cast_unsigned();
                (*recorder).record(MidiOutCallback::EventList, sample, list, length);
            }
            0
        })
    }

    /// Returns a callback that records each packet list that it receives.
    fn recording_callback(&self) -> PacketCallback {
        PacketCallback {
            proc_: Some(record_packets),
            data: std::ptr::from_ref::<Recorder>(&self.recorder)
                .cast_mut()
                .cast(),
        }
    }

    /// Returns each list that the host's callbacks received since the last
    /// call, in the order that they received them.
    ///
    /// # Panics
    ///
    /// When the lists since the last call took more than the 4 MiB that the
    /// host keeps for them.
    pub fn midi_out(&self) -> Vec<MidiOut> {
        self.recorder.take()
    }

    /// Returns how many messages of the plugin's MIDI out the component has
    /// counted as lost since the instance opened.
    #[cfg(test)]
    pub(in crate::au) fn midi_out_lost(&self) -> u64 {
        self.instance()
            .shared
            .midi_out_lost
            .load(std::sync::atomic::Ordering::Relaxed)
    }
}
