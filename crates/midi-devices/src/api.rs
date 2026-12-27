//! The system APIs that the crate reaches MIDI devices through, and why one
//! can't be used.

use std::error::Error;
use std::fmt;

/// A system API that the crate reaches MIDI devices through.
///
/// [`Devices::new`](crate::Devices::new) reads the list through the best API
/// that the computer has, and [`Devices::with_api`](crate::Devices::with_api)
/// reads it through the one that an app asks for.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::Devices;
///
/// match Devices::new().api() {
///     Some(api) => println!("MIDI devices through {api}"),
///     None => println!("no MIDI devices on this system"),
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MidiApi {
    /// WinMM, the MIDI 1.0 API that every Windows has.
    ///
    /// A process that has used it can hang for good when it exits just as a
    /// device leaves, because the driver's cleanup then waits for a thread that
    /// the exit has ended. An app avoids that when it saves and closes
    /// everything, and then ends itself with Windows' `TerminateProcess`, as
    /// `hapto-standalone`'s `App` does.
    Winmm,
    /// Windows MIDI Services, which carries MIDI 2.0, on Windows 11 25H2 and
    /// later.
    WindowsMidiServices,
    /// ALSA's sequencer, on Linux.
    Alsa,
    /// CoreMIDI, on macOS.
    CoreMidi,
}

impl fmt::Display for MidiApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            MidiApi::Winmm => "WinMM",
            MidiApi::WindowsMidiServices => "Windows MIDI Services",
            MidiApi::Alsa => "ALSA's sequencer",
            MidiApi::CoreMidi => "CoreMIDI",
        })
    }
}

/// Why the computer can't reach MIDI devices through a [`MidiApi`].
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::{ApiError, Devices, MidiApi};
///
/// match Devices::with_api(MidiApi::WindowsMidiServices) {
///     Ok(devices) => println!("{} devices", devices.all().len()),
///     Err(ApiError::NoApi) => println!("put Windows.Devices.Midi2.dll beside the app"),
///     Err(why) => println!("WinMM, because {why}"),
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ApiError {
    /// The API isn't one of this system's, such as WinMM on Linux.
    NotOnThisSystem,
    /// Windows MIDI Services needs Windows 11 25H2 or later.
    OldWindows,
    /// Windows MIDI Services' API didn't load, because neither Windows nor
    /// the app has it, or because the copy of Microsoft's
    /// `Windows.Devices.Midi2.dll` beside the app couldn't load, such as one
    /// for another processor or one without the Visual C++ runtime.
    NoApi,
    /// Windows MIDI Services is set to its Legacy mode, which turns the
    /// service off.
    LegacyMode,
    /// The system's MIDI service is missing or turned off, it didn't start,
    /// didn't answer or refused the app, or the backend can't follow its
    /// devices.
    ServiceOff,
    /// The Windows MIDI service hadn't listed its devices after three
    /// seconds. A later list can still read through it once it has.
    TimedOut,
    /// The thread that Windows MIDI Services needs couldn't start, or it
    /// stopped.
    NoThread,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ApiError::NotOnThisSystem => "this system doesn't have that MIDI API",
            ApiError::OldWindows => "Windows MIDI Services needs Windows 11 25H2 or later",
            ApiError::NoApi => {
                "Windows MIDI Services' API didn't load, because Windows has no copy \
                 and Microsoft's Windows.Devices.Midi2.dll beside the app is missing \
                 or can't load"
            }
            ApiError::LegacyMode => "Windows MIDI Services is set to its Legacy mode",
            ApiError::ServiceOff => {
                "the system's MIDI service is missing or turned off, or it didn't start, \
                 didn't answer or refused the app"
            }
            ApiError::TimedOut => {
                "the Windows MIDI service hadn't listed its devices after three seconds"
            }
            ApiError::NoThread => "the thread for Windows MIDI Services couldn't start or stopped",
        })
    }
}

impl Error for ApiError {}
