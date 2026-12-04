//! The app's name, which the ALSA and CoreMIDI backends give the clients
//! that they make, so a person can tell which app made them.

use std::sync::OnceLock;

/// Returns the app's name, which is its executable's file name without the
/// extension, or "Hapto" if that can't be read.
pub(crate) fn app_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|path| Some(path.file_stem()?.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Hapto".to_owned())
    })
}
