//! Where a plugin's own files are: the module that holds its code, and the
//! folder for the files that ship with it.

#[cfg(test)]
mod tests;

use std::io;
use std::path::{Path, PathBuf};

/// Returns the path of the file that holds the plugin's code.
///
/// In a host that is the plugin's module, such as the `.vst3` file inside a
/// VST3 bundle, and not the host's program, which
/// [`std::env::current_exe`] returns there. In an app of the plugin's own
/// and in a test it is the program. A build for the C interface is part of
/// the adapter's module, so the path is that module's.
///
/// Thread: any but audio.
///
/// # Examples
///
/// A plugin logs which of its installed copies a host loaded:
///
/// ```
/// let module = hapto_host::module_file()?;
/// eprintln!("loaded from {}", module.display());
/// # Ok::<(), std::io::Error>(())
/// ```
///
/// # Errors
///
/// Returns an error when the system can't name the file.
pub fn module_file() -> io::Result<PathBuf> {
    #[cfg(all(hapto_hosted, not(miri)))]
    {
        crate::engine::module::file()
    }
    // A build with no exporter that a host loads is always part of a
    // program, and miri runs no loader.
    #[cfg(any(not(hapto_hosted), miri))]
    {
        std::env::current_exe()
    }
}

/// Returns the folder for the files that ship with the plugin, such as its
/// samples or an impulse response.
///
/// The folder depends on where [`module_file`] is:
///
/// - **In a bundle.** The bundle's `Contents/Resources`. A VST3 bundle on
///   every system, an Audio Units component and a macOS app bundle each keep
///   their module two folders below `Contents`, as
///   `Contents/x86_64-win/Gain.vst3` is.
/// - **Anywhere else.** The folder that the module is in. That is the
///   program's folder for an app outside a bundle, which is every app that
///   `cargo hapto` runs, and for a test. For a VST3 plugin installed as a
///   single file it is the folder that every such plugin shares.
///
/// The function names the folder and doesn't check that it is there.
/// `cargo hapto build` lays the bundle out afresh and copies no file into
/// it, and `--install` makes the installed bundle match the built one, so it
/// removes a file put there by hand. An installer or a script puts the files
/// there after each build.
///
/// Thread: any but audio.
///
/// # Examples
///
/// A reverb loads the impulse response that ships with it, and runs without
/// one where no file ships, as in this example:
///
/// ```
/// let shipped = hapto_host::resources_folder()?.join("room.wav");
/// let impulse = std::fs::read(shipped).ok();
/// assert_eq!(impulse, None);
/// # Ok::<(), std::io::Error>(())
/// ```
///
/// # Errors
///
/// Returns [`module_file`]'s error.
pub fn resources_folder() -> io::Result<PathBuf> {
    let module = module_file()?;
    resources_of(&module)
        .ok_or_else(|| io::Error::other(format!("{} is in no folder", module.display())))
}

/// Returns the resources folder of a plugin whose module is the file
/// `module`, or `None` when `module` is in no folder.
fn resources_of(module: &Path) -> Option<PathBuf> {
    let folder = module.parent()?;
    let contents = folder.parent().filter(|above| {
        // Windows and macOS find a folder whatever its name's case.
        above
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("Contents"))
    });
    Some(contents.map_or_else(
        || folder.to_path_buf(),
        |contents| contents.join("Resources"),
    ))
}
