//! One open WinMM output, with the thread that sends what the audio thread
//! hands it, each message at its frame's time, and its close.
//!
//! The audio thread never calls WinMM. It pushes events, each stamped with
//! its due time, into the output's ring and sets the output's signal. The
//! output's thread sleeps until the next event is due or the signal wakes
//! it, then sends what is due through the shared [`Feed`]. It runs at a
//! raised priority, so it wakes on time.
//!
//! A SysEx is joined from its packets and sent whole, a piece at a time.
//! The thread waits while the driver sends each piece, so a slow port holds
//! up only its own output, and a close waits for one piece at most.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use windows::Win32::Media::Audio::{
    CALLBACK_EVENT, HMIDIOUT, MHDR_DONE, MIDIERR_NODEVICE, MIDIERR_NOTREADY, MIDIHDR, midiOutClose,
    midiOutLongMsg, midiOutOpen, midiOutPrepareHeader, midiOutReset, midiOutShortMsg,
    midiOutUnprepareHeader,
};
use windows::Win32::Media::{MMSYSERR_NODRIVER, MMSYSERR_NOERROR};
use windows::core::PSTR;

use super::{CLOSE_TRIES, UNPREPARE_TRIES, Waits, check};
use crate::Instant;
use crate::error::OpenError;
use crate::id::{Device, DeviceId, Direction};
use crate::outputs::{ByteSink, Feed, Next, Takes};
use crate::ring::{Consumer, Reading};
use crate::thread::{Join, Thread};
use crate::windows_backend::{EventHandle, Signal, Timer, raise_priority};

/// How long the output's thread waits at a time for the driver to send a
/// SysEx.
const SYSEX_WAIT_MS: u32 = 10;
/// The most bytes of a SysEx that one call sends, about 80 ms on a MIDI
/// cable, so a close never waits long for a piece under way.
const PIECE: usize = 256;
/// How long the thread waits, once a close has reset the device, for the
/// driver to hand a SysEx back, before leaving the SysEx's buffer to the
/// driver.
///
/// It is at most half of [`CLOSE_WAIT`], because the close starts its own
/// wait first, and after this one the thread still sends the messages that
/// end the device's notes. So a driver that keeps the buffer still lets the
/// thread end in time, and the close closes the device.
const RESET_WAIT: Duration = Duration::from_millis(500);
/// How long a close waits for the output's thread to end, before it leaves
/// the thread behind with the device.
///
/// It is at least twice [`RESET_WAIT`], so the thread's own wait after a
/// reset, and the messages it sends after it, fit inside this one.
const CLOSE_WAIT: Duration = Duration::from_secs(1);
const _: () = assert!(RESET_WAIT.as_millis() * 2 <= CLOSE_WAIT.as_millis());

/// A WinMM output handle, which any thread can use.
#[derive(Clone, Copy)]
struct Handle(HMIDIOUT);

// SAFETY: a WinMM handle is a token that the system resolves, so it is valid
// on any thread. The output closes it only after its thread is done with it.
unsafe impl Send for Handle {}

/// What the output shares with its thread.
struct Shared {
    /// Tells the thread to end, resetting the device if a SysEx is in
    /// progress.
    stop: AtomicBool,
    /// Set when a send found the device gone, because it left.
    left: AtomicBool,
    /// The event that the output's thread waits on, which WinMM sets when it
    /// finishes with a SysEx.
    done: EventHandle,
}

/// A SysEx header, aligned for its pointers and its flags because WinMM
/// packs its structs.
#[repr(C, align(8))]
struct Header(MIDIHDR);

/// What the output's thread sends with: the device's handle, and the
/// header that a SysEx goes out with.
struct Sender<'a> {
    handle: Handle,
    shared: &'a Shared,
    header: Box<Header>,
}

impl ByteSink for Sender<'_> {
    fn short(&mut self, bytes: &[u8]) -> bool {
        let (handle, message) = (self.handle, pack(bytes));
        // SAFETY: the handle is open.
        let sent = again_if_busy(|| unsafe { midiOutShortMsg(handle.0, message) });
        note_gone(self.shared, sent);
        sent == MMSYSERR_NOERROR
    }

    /// Sends the SysEx a piece at a time, and returns whether all of it was
    /// sent.
    ///
    /// A close is seen between two pieces, and what is left of the SysEx is
    /// not sent, so the close waits for one piece at most. A device that
    /// takes it in pieces still has one SysEx, because only its last piece
    /// holds its end.
    fn sysex(&mut self, bytes: &mut Vec<u8>) -> bool {
        for range in pieces(bytes.len()) {
            if self.shared.stop.load(Ordering::Acquire) {
                return false;
            }
            let Some(piece) = bytes.get_mut(range) else {
                return false;
            };
            match self.piece(piece) {
                Piece::Sent => {}
                Piece::Refused => return false,
                Piece::Kept => {
                    // A driver that never hands the header back might still
                    // read the bytes, so they are leaked to it, and the
                    // device is marked as left. This doesn't help for a
                    // device unplugged during a SysEx, because the WDM driver
                    // then never returns from the send, as the open note on
                    // `Outputs` says.
                    std::mem::take(bytes).leak();
                    self.shared.left.store(true, Ordering::Release);
                    return false;
                }
            }
        }
        true
    }

    fn has_left(&self) -> bool {
        self.shared.left.load(Ordering::Acquire)
    }
}

/// What came of sending one piece of a SysEx.
enum Piece {
    Sent,
    /// The driver refused it, and is done with it.
    Refused,
    /// The driver kept it past a close's reset, so its bytes must stay where
    /// they are.
    Kept,
}

impl Sender<'_> {
    /// Sends `piece`, part of a SysEx, and waits until the driver is done
    /// with it or a close resets the device.
    fn piece(&mut self, piece: &mut [u8]) -> Piece {
        let (handle, shared) = (self.handle, self.shared);
        let size = size_of::<MIDIHDR>() as u32;
        let length = u32::try_from(piece.len()).unwrap_or(u32::MAX);
        self.header.0 = MIDIHDR {
            lpData: PSTR(piece.as_mut_ptr()),
            dwBufferLength: length,
            dwBytesRecorded: length,
            ..MIDIHDR::default()
        };
        let header = &raw mut self.header.0;
        // SAFETY: the handle is open, and the header points at the piece's
        // bytes. Neither moves until it is unprepared below, or leaked.
        let prepared = unsafe { midiOutPrepareHeader(handle.0, header, size) };
        if prepared != MMSYSERR_NOERROR {
            note_gone(shared, prepared);
            return Piece::Refused;
        }
        // SAFETY: as above, now prepared.
        let sent = unsafe { midiOutLongMsg(handle.0, header, size) };
        if sent == MMSYSERR_NOERROR {
            let mut reset: Option<Instant> = None;
            while !done(header) {
                if reset.is_none() && shared.stop.load(Ordering::Acquire) {
                    // SAFETY: the handle is open. The reset hands the header
                    // back, marked done.
                    unsafe { midiOutReset(handle.0) };
                    reset = Some(Instant::now());
                }
                if reset.is_some_and(|at| Instant::now().since(at) > RESET_WAIT) {
                    let header =
                        std::mem::replace(&mut self.header, Box::new(Header(MIDIHDR::default())));
                    Box::leak(header);
                    return Piece::Kept;
                }
                shared.done.wait(SYSEX_WAIT_MS);
            }
        } else {
            note_gone(shared, sent);
        }
        // SAFETY: the handle is open, and the driver is done with the
        // header.
        Waits(UNPREPARE_TRIES).retry(|| unsafe { midiOutUnprepareHeader(handle.0, header, size) });
        if sent == MMSYSERR_NOERROR {
            Piece::Sent
        } else {
            Piece::Refused
        }
    }
}

/// Returns the ranges of a SysEx of `length` bytes that go out one call
/// each.
fn pieces(length: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
    (0..length)
        .step_by(PIECE)
        .map(move |from| from..from.saturating_add(PIECE).min(length))
}

/// Calls `send`, and once more if the device answers that it is busy with
/// other data.
fn again_if_busy(mut send: impl FnMut() -> u32) -> u32 {
    match send() {
        MIDIERR_NOTREADY => send(),
        sent => sent,
    }
}

/// Returns whether the driver is done with the SysEx that `header` holds.
fn done(header: *mut MIDIHDR) -> bool {
    // SAFETY: the output's own header, alive and writable while it sends. Its
    // flags sit on a four-byte boundary of a header aligned to eight bytes.
    // The driver writes them from its own thread when it finishes, so they
    // are read as an atomic.
    let flags = unsafe { AtomicU32::from_ptr(&raw mut (*header).dwFlags) };
    flags.load(Ordering::Relaxed) & MHDR_DONE != 0
}

/// Marks the output as left when `code` means that its device is gone.
fn note_gone(shared: &Shared, code: u32) {
    if matches!(code, MMSYSERR_NODRIVER | MIDIERR_NODEVICE) {
        shared.left.store(true, Ordering::Release);
    }
}

/// An output, which sends from its ring while open and closes when it drops.
pub(crate) struct Output {
    handle: Handle,
    /// `None` once closed.
    shared: Option<Arc<Shared>>,
    thread: Option<Thread<Consumer>>,
    /// The signal that wakes the thread, which the audio thread sets when it
    /// pushes.
    signal: Arc<Signal>,
    /// A second mark that the ring is read, which the close lets go of, so
    /// a thread that the close leaves behind is handed no more blocks.
    reading: Option<Reading>,
}

impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Output")
            .field("open", &self.shared.is_some())
            .finish_non_exhaustive()
    }
}

impl Output {
    /// Opens `device` to send what `consumer`'s ring holds, with `reading`
    /// marking the ring as read and `signal` waking its thread.
    ///
    /// On an error, the consumer comes back, unless the thread failed to
    /// start and took it.
    pub(crate) fn open(
        device: &Device,
        consumer: Consumer,
        reading: Reading,
        signal: Arc<Signal>,
    ) -> Result<Output, (OpenError, Option<Consumer>)> {
        let Some(index) = super::index_of(Direction::Output, device.id()) else {
            return Err((OpenError::Gone, Some(consumer)));
        };
        let Some(done) = EventHandle::new() else {
            return Err((OpenError::NoMemory, Some(consumer)));
        };
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            left: AtomicBool::new(false),
            done,
        });
        let mut handle = HMIDIOUT::default();
        // SAFETY: the call writes the handle. WinMM sets the event when it
        // finishes with a SysEx, and the event outlives the device, because
        // `Shared` holds it until the close.
        let opened = unsafe {
            midiOutOpen(
                &raw mut handle,
                index,
                Some(shared.done.raw().0 as usize),
                None,
                CALLBACK_EVENT,
            )
        };
        if let Err(why) = check(opened) {
            return Err((why, Some(consumer)));
        }
        let handle = Handle(handle);
        // An index moves when a device comes or goes, so another device may
        // have had this one by the time it opened.
        if super::index_of(Direction::Output, device.id()) != Some(index) {
            // SAFETY: the handle is open, and nothing else has it.
            unsafe { midiOutClose(handle.0) };
            return Err((OpenError::Gone, Some(consumer)));
        }
        let (thread_shared, thread_signal) = (Arc::clone(&shared), Arc::clone(&signal));
        let until_close = consumer.reading();
        let id = device.id().clone();
        let started = Thread::spawn("hapto midi out", move || {
            // The ring is read until the thread ends, however it ends, so
            // the writer never pushes into a ring that nobody reads.
            let _reading = reading;
            send(id, handle, &thread_shared, &thread_signal, consumer)
        });
        let mut output = Output {
            handle,
            shared: Some(shared),
            thread: None,
            signal,
            reading: Some(until_close),
        };
        match started {
            Some(thread) => {
                output.thread = Some(thread);
                Ok(output)
            }
            None => {
                output.shut();
                Err((OpenError::NoMemory, None))
            }
        }
    }

    /// Returns whether the device left while open.
    pub(crate) fn has_left(&self) -> bool {
        self.shared
            .as_ref()
            .is_some_and(|shared| shared.left.load(Ordering::Acquire))
    }

    /// Tells the thread to end, which [`close`](Self::close) then waits for.
    pub(crate) fn begin_close(&mut self) {
        if let Some(thread) = &mut self.thread {
            thread.ask();
        }
        if let Some(shared) = &self.shared {
            shared.stop.store(true, Ordering::Release);
            // The writer hands the ring no more, whatever the thread does.
            drop(self.reading.take());
            // Wakes the thread, waiting for an event or on a SysEx.
            self.signal.set();
            shared.done.set();
        }
    }

    /// Closes the device, dropping what it hadn't sent, and returns its
    /// ring's consumer.
    pub(crate) fn close(mut self) -> Option<Consumer> {
        self.shut()
    }

    /// Stops the thread, which ends the notes the device holds down, then
    /// closes the device.
    ///
    /// - A thread that hasn't ended a second after it was told to, because
    ///   the driver holds it in a send, is left behind, with its shared state,
    ///   the handle and its SysEx's buffer. A call on the handle would wait
    ///   behind the stuck send, so the device stays open and the room is
    ///   lost.
    /// - If the device doesn't close, the event that it sets is leaked,
    ///   because the driver might still set it.
    fn shut(&mut self) -> Option<Consumer> {
        self.begin_close();
        let shared = self.shared.take()?;
        // The thread ends the device's notes before it returns.
        let consumer = match self
            .thread
            .take()
            .map(|thread| thread.join_within(CLOSE_WAIT))
        {
            Some(Join::StillRunning) => {
                std::mem::forget(shared);
                return None;
            }
            Some(Join::Ended(consumer)) => consumer,
            None => None,
        };
        let handle = self.handle.0;
        // SAFETY: the handle is open and closed once, and the stopped thread
        // no longer uses it.
        if !Waits(CLOSE_TRIES).retry(|| unsafe { midiOutClose(handle) }) {
            std::mem::forget(shared);
        }
        consumer
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.shut();
    }
}

/// Runs the output's thread, which sends each event when it is due, ends
/// what the device holds down when the output stops it, and returns the
/// ring's consumer.
///
/// The thread waits for `signal` while nothing is waiting to be sent, and on
/// its own timer for an event due later, which the signal also ends.
fn send(
    device: DeviceId,
    handle: Handle,
    shared: &Shared,
    signal: &Signal,
    mut ring: Consumer,
) -> Consumer {
    raise_priority();
    let timer = Timer::new();
    let mut sender = Sender {
        handle,
        shared,
        header: Box::new(Header(MIDIHDR::default())),
    };
    let mut feed = Feed::new(device, Takes::Midi1);
    while !shared.stop.load(Ordering::Acquire) {
        match feed.step(&mut ring, Instant::now(), &mut sender) {
            Next::Now => {}
            Next::Signal => timer.wait(signal, None),
            Next::After(wait) => timer.wait(signal, Some(wait)),
        }
    }
    // A close or a reset turns no note off on some drivers, Windows MIDI
    // Services' among them, so the thread ends them itself.
    feed.close(&ring, &mut sender);
    ring
}

/// Packs up to three bytes of a message as WinMM takes them, with the first,
/// the status, in the low byte.
fn pack(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .take(3)
        .rev()
        .fold(0_u32, |packed, &byte| packed << 8 | u32::from(byte))
}

#[cfg(test)]
mod tests;
