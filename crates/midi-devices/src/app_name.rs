//! The app's name, which the backends give what they make in the system's
//! MIDI service, so a person can tell which app made it.

use std::error::Error;
use std::fmt;
use std::sync::OnceLock;

/// The app's name, once it is set or first read.
static NAME: OnceLock<String> = OnceLock::new();

/// Sets the name of the app's session in Windows MIDI Services and of its
/// clients in ALSA's sequencer and CoreMIDI. Windows' MIDI tools show the
/// session by that name, and ALSA's `aconnect -l` shows the clients by it.
///
/// The name is set once for the process. Without a call, it is the
/// executable's file name without its extension.
///
/// # Errors
///
/// Returns [`SetAppNameError`] if an earlier call set the name, or the first
/// list or open has read it, so this call changes nothing.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::set_app_name;
///
/// assert!(set_app_name("Tiny Sine").is_ok());
/// // The first name stays.
/// let error = set_app_name("Another").unwrap_err();
/// assert_eq!(error.name(), "Tiny Sine");
/// ```
pub fn set_app_name(name: &str) -> Result<(), SetAppNameError> {
    NAME.set(name.to_owned()).map_err(|_| SetAppNameError {
        name: NAME.get().map_or("", String::as_str),
    })
}

/// The error that [`set_app_name`] returns when the app's name was already
/// set or read.
///
/// # Examples
///
/// An app that names itself late says which name the system shows:
///
/// ```
/// use hapto_midi_devices::set_app_name;
///
/// # set_app_name("Tiny Sine").unwrap();
/// if let Err(error) = set_app_name("Tiny Sine Pro") {
///     // Prints: the app's MIDI name is already "Tiny Sine"
///     eprintln!("{error}");
///     assert_eq!(error.name(), "Tiny Sine");
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetAppNameError {
    name: &'static str,
}

impl SetAppNameError {
    /// Returns the name that stays.
    pub fn name(&self) -> &'static str {
        self.name
    }
}

impl fmt::Display for SetAppNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the app's MIDI name is already {:?}", self.name)
    }
}

impl Error for SetAppNameError {}

/// Returns the app's name, which is the name set by [`set_app_name`], or the
/// executable's file name without its extension, or "Hapto" if neither can
/// be had.
#[cfg(hapto_backend)]
pub(crate) fn app_name() -> &'static str {
    NAME.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|path| Some(path.file_stem()?.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Hapto".to_owned())
    })
}
