//! The MIDI selectors: one MIDI 1.0 message, one SysEx, or a MIDI event
//! list, each queued for the next render at its frame.
//!
//! A host may call them on any thread, so each puts packets in the queue and
//! returns, without waiting or allocating. A message and an event list are
//! taken before `Initialize` too, as JUCE's wrapper takes them, and a SysEx
//! is refused then, as Apple's base classes refuse it.
//!
//! On macOS 26.3, AudioToolbox hands a host's `MusicDeviceMIDIEvent` and
//! `MusicDeviceSysEx` to the event-list selector, one packet a call, and
//! refuses a SysEx before `Initialize` itself. The message and SysEx
//! selectors serve a caller that reaches them directly.

use std::ffi::c_void;
use std::sync::atomic::Ordering;

use hapto_params::audio_thread;
use hapto_ump::{ByteStream, Bytes, MessageType};
use objc2_audio_toolbox::kAudioUnitErr_Uninitialized;

use super::instance::{Instance, OK, PARAM_ERROR};
use crate::Plugin;
use crate::boundary::queue::Timed;
use crate::engine::{SYSEX_BYTES, sysex_data};

/// Queues one MIDI 1.0 message for the next render, at frame `offset`. A
/// data byte as the status, a SysEx's start or end, and an undefined status
/// are refused.
pub(super) extern "C-unwind" fn midi_event<P: Plugin>(
    instance: &Instance<P>,
    status: u32,
    data1: u32,
    data2: u32,
    offset: u32,
) -> i32 {
    let _audio = audio_thread::enter();
    let _entered = instance.enter();
    // Each argument holds its byte in its low eight bits.
    let ([status, ..], [data1, ..], [data2, ..]) = (
        status.to_le_bytes(),
        data1.to_le_bytes(),
        data2.to_le_bytes(),
    );
    let Some(length) = Bytes::length_of(status) else {
        return PARAM_ERROR;
    };
    let message = [status, data1 & 0x7F, data2 & 0x7F];
    let push = |words| instance.shared.midi.push(Timed { offset, words });
    ByteStream::new(0).read(message.get(..length).unwrap_or(&message), push);
    OK
}

/// Queues one whole SysEx, F0 to F7, for the start of the next render.
///
/// A SysEx longer than the engine takes whole is dropped and counted, as the
/// other formats drop it, so it can't take the room of the notes after it.
///
/// # Safety
///
/// `data` is null or valid for reading `length` bytes during the call.
pub(super) unsafe extern "C-unwind" fn sysex<P: Plugin>(
    instance: &Instance<P>,
    data: *const u8,
    length: u32,
) -> i32 {
    let _audio = audio_thread::enter();
    let _entered = instance.enter();
    if data.is_null() {
        return PARAM_ERROR;
    }
    if !instance.is_initialized() {
        return kAudioUnitErr_Uninitialized;
    }
    // SAFETY: the caller's.
    let bytes = unsafe { std::slice::from_raw_parts(data, length as usize) };
    if sysex_data(bytes).len() > SYSEX_BYTES {
        instance
            .shared
            .dropped_sysex
            .fetch_add(1, Ordering::Relaxed);
        return OK;
    }
    let push = |words| instance.shared.midi.push(Timed { offset: 0, words });
    ByteStream::new(0).read(bytes, push);
    OK
}

/// Queues the UMP of a MIDI event list for the next render, each message at
/// the list's frame plus its packet's own.
///
/// # Safety
///
/// `list` is null or a whole `MIDIEventList`, as [`read_event_list`] reads
/// it.
pub(super) unsafe extern "C-unwind" fn midi_event_list<P: Plugin>(
    instance: &Instance<P>,
    offset: u32,
    list: *const c_void,
) -> i32 {
    let _audio = audio_thread::enter();
    let _entered = instance.enter();
    if list.is_null() {
        return PARAM_ERROR;
    }
    // SAFETY: the caller's.
    unsafe {
        read_event_list(list.cast(), offset, |packet| {
            instance.shared.midi.push(packet)
        })
    };
    OK
}

/// Reads the UMP of the `MIDIEventList` at `list`, and calls `each` with each
/// message at frame `offset` plus its packet's own.
///
/// The list is read by its counts alone, because a host may back a list with
/// less memory than its declared type. Each message is as long as its type
/// says, and a message that its packet's end cuts short is dropped.
///
/// # Safety
///
/// `list` is a whole `MIDIEventList`: its protocol, its packet count, then
/// each packet's time stamp, word count and words, packed to four bytes.
pub(super) unsafe fn read_event_list(list: *const u8, offset: u32, mut each: impl FnMut(Timed)) {
    // SAFETY: the caller's. Every read below is of a field inside the list.
    unsafe {
        let count = list.add(4).cast::<u32>().read_unaligned();
        let mut packet = list.add(8);
        for _ in 0..count {
            let stamp = packet.cast::<u64>().read_unaligned();
            let length = packet.add(8).cast::<u32>().read_unaligned() as usize;
            let word = |index: usize| packet.add(12 + 4 * index).cast::<u32>().read_unaligned();
            let at = offset.saturating_add(u32::try_from(stamp).unwrap_or(u32::MAX));
            let mut index = 0;
            while index < length {
                let size = MessageType::of(word(index)).words();
                if index + size > length {
                    break;
                }
                let mut words = [0; 4];
                for (slot, place) in words.iter_mut().zip(index..index + size) {
                    *slot = word(place);
                }
                each(Timed { offset: at, words });
                index += size;
            }
            packet = packet.add(12 + 4 * length);
        }
    }
}
