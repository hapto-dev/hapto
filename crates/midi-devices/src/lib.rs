//! The computer's MIDI devices as Universal MIDI Packets, for an app that
//! runs a plugin in place of a host.
//!
//! - [`Devices`] is the system's list, on the main thread. Each [`Device`]
//!   has a [`DeviceId`] that survives renumbering, and
//!   [`tick`](Devices::tick) returns what came and went.
//! - [`inputs`] makes the app's MIDI in. [`Inputs`] opens devices on the main
//!   thread, and [`InputsReader`] reads them all into each block on the
//!   audio thread, a MIDI 1.0 device's merged on group 1 as a host hands a
//!   plugin its MIDI, at frames timed by one [`Instant`] clock. The reader
//!   can name the [`InputSlot`] that each packet came from.
//! - [`outputs`] makes the app's MIDI out. [`Outputs`] opens devices on the
//!   main thread, and [`OutputsWriter`] hands each block's MIDI to all of
//!   them, or to the one in an [`OutputSlot`], on the audio thread. Each
//!   device's own thread sends each message at its frame's time.
//! - A device that closes, or a ring that drops messages, leaves no note on,
//!   because what an input's device held down ends in the next block, and an
//!   output's thread ends what it turned on.
//! - [`VirtualEndpoint`] makes the app's own UMP endpoint, which other apps
//!   list and open as a MIDI 2.0 device, and whose input and output the app
//!   opens as it opens a device. [`EndpointInfo`] says what it declares.
//!
//! A device's messages pass between the system's thread and the audio thread
//! through a ring that never waits, locks or allocates, either way.
//!
//! Every device reads and writes UMP here, whatever the system's API carries.
//! A MIDI 1.0 device's bytes become packets, upgraded to MIDI 2.0 by the
//! device's own translation, and what goes out to one is downgraded to MIDI
//! 1.0. Only an app links this crate, so a plugin in a host never sees a
//! device.
//!
//! The backends are WinMM and Windows MIDI Services on Windows, ALSA's
//! sequencer on Linux and CoreMIDI on macOS. [`Devices::new`] picks the API
//! that a list reads through, and [`Devices::with_api`] reads through the one
//! that an app asks for. WinMM carries only MIDI 1.0. ALSA's sequencer and
//! CoreMIDI send MIDI 1.0 and read both MIDI 1.0 and MIDI 2.0, on Linux only
//! where the kernel and alsa-lib support UMP. Windows MIDI Services reads and
//! sends both. Elsewhere the list is empty and no input or output opens.
//!
//! # Examples
//!
//! Every input that the computer has, read into each block:
//!
//! ```no_run
//! use hapto_midi_devices::{Devices, EventList, Instant, inputs};
//!
//! let devices = Devices::new();
//! let (mut inputs, mut reader) = inputs(1024);
//! for device in devices.inputs() {
//!     match inputs.open(device) {
//!         Ok(()) => println!("MIDI in from {}", device.name()),
//!         Err(why) => println!("{}: {why}", device.name()),
//!     }
//! }
//! std::thread::spawn(move || {
//!     let mut block = EventList::with_capacity(2048);
//!     // On the audio thread, once per block of 512 frames.
//!     loop {
//!         // `read` appends, so each block starts from an empty list.
//!         block.clear();
//!         reader.read(Instant::now(), 512, &mut block);
//!         // The plugin plays `block`.
//!     }
//! });
//! // On the main thread, many times a second.
//! loop {
//!     // Closes a device that was unplugged, which ends its notes.
//!     for device in inputs.tick() {
//!         println!("{} left", device.name());
//!     }
//!     std::thread::sleep(std::time::Duration::from_millis(16));
//! }
//! ```

// The nightly real-time sanitizer lane marks the audio thread's calls.
#![cfg_attr(hapto_rtsan, feature(sanitize))]

// Each backend builds where build.rs sets `hapto_backend`, and `none`
// builds elsewhere.
#[cfg(all(target_os = "linux", hapto_backend))]
#[allow(
    unsafe_code,
    reason = "a system boundary: every block says why it holds"
)]
mod alsa;
mod api;
mod app_name;
#[cfg(all(test, hapto_backend))]
mod backend_tests;
mod clock;
#[cfg(all(target_os = "macos", hapto_backend))]
#[allow(
    unsafe_code,
    reason = "a system boundary: every block says why it holds"
)]
mod coremidi;
mod devices;
mod endpoint;
mod error;
#[cfg(any(hapto_backend, test))]
mod group;
mod held;
mod id;
mod inputs;
// CoreMIDI's client and Windows MIDI Services' watchers are one for the
// whole process, so each notification marks every list of the backend.
#[cfg(all(hapto_backend, any(windows, target_os = "macos")))]
mod marks;
#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "a system boundary: every hand-written block says why it holds, and the generated bindings are windows-bindgen's"
)]
mod midi_services;
#[cfg(not(hapto_backend))]
mod none;
mod outputs;
mod ports;
mod ring;
#[cfg(any(hapto_backend, test))]
mod thread;
#[cfg(windows)]
mod windows_backend;
#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "a system boundary: every block says why it holds"
)]
mod winmm;
// The ALSA and CoreMIDI backends serve each open device from a thread of
// their own.
#[cfg(all(hapto_backend, not(windows)))]
mod worker;

#[cfg(all(target_os = "linux", hapto_backend))]
use alsa as backend;
#[cfg(all(target_os = "macos", hapto_backend))]
use coremidi as backend;
#[cfg(not(hapto_backend))]
use none as backend;
#[cfg(windows)]
use windows_backend as backend;

// Each public type is `Send` and `Sync`, or not, alike on every system, so
// no backend changes them. A marker field takes away what a type must not
// have, and these fail to compile where a backend's fields take away what it
// must have.
const _: () = {
    const fn send<T: Send>() {}
    const fn send_and_sync<T: Send + Sync>() {}
    send::<Inputs>();
    send::<Outputs>();
    send_and_sync::<InputsReader>();
    send_and_sync::<OutputsWriter>();
    send_and_sync::<Device>();
    send_and_sync::<DeviceId>();
    send_and_sync::<Direction>();
    send_and_sync::<Changes>();
    send_and_sync::<Instant>();
    send_and_sync::<MidiApi>();
    send_and_sync::<ApiError>();
    send_and_sync::<OpenError>();
    send_and_sync::<InputSlot>();
    send_and_sync::<OutputSlot>();
    send_and_sync::<EndpointInfo>();
    send_and_sync::<FunctionBlock>();
    send_and_sync::<EndpointError>();
};

/// A marker that keeps a type on the thread that made it, `Send` and `Sync`
/// neither.
type OnItsThread = std::marker::PhantomData<*const ()>;

/// A marker that lets a type move to another thread but never be shared
/// between two, `Send` and not `Sync`.
type OneThreadAtATime = std::marker::PhantomData<std::cell::Cell<()>>;

pub use api::{ApiError, MidiApi};
pub use app_name::{SetAppNameError, set_app_name};
pub use clock::Instant;
pub use devices::{Changes, Devices};
pub use endpoint::{
    BlockDirection, EndpointError, EndpointInfo, FunctionBlock, Identity, VirtualEndpoint,
    endpoint_devices,
};
pub use error::OpenError;
pub use id::{Device, DeviceId, Direction};
pub use inputs::{Inputs, InputsReader, MAX_INPUTS, inputs};
pub use outputs::{MAX_OUTPUTS, Outputs, OutputsWriter, outputs};
pub use ports::{InputSlot, OpenDevices, OutputSlot};
// Inlined: `Event` and `EventList` are `hapto_ump`'s, shown here as this
// crate's, so an app needs no `hapto_ump` import for the MIDI it reads and
// writes.
#[doc(inline)]
pub use hapto_ump::{Event, EventList};
