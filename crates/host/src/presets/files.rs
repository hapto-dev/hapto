//! The user's presets as files: one `<name>.json` each in one folder.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::PresetError;

/// The extension of a preset's file.
const EXTENSION: &str = "json";

/// The longest name that a user's preset may have, in characters.
const LONGEST_NAME: usize = 100;

/// The most bytes of UTF-8 that a user's preset's name may take, so its
/// file's name and the temporary one fit the 255 bytes that Linux and macOS
/// allow.
const LONGEST_NAME_BYTES: usize = 200;

/// The names that Windows reserves for devices, with or without an
/// extension, in any case. `COM` and `LPT` take a superscript digit too.
const DEVICES: [&str; 32] = [
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "CONIN$",
    "CONOUT$",
    "COM0",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "COM\u{b9}",
    "COM\u{b2}",
    "COM\u{b3}",
    "LPT0",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "LPT\u{b9}",
    "LPT\u{b2}",
    "LPT\u{b3}",
];

/// Returns `name` when it can be a file's name on every system, or
/// [`PresetError::BadName`].
pub(super) fn checked(name: &str) -> Result<&str, PresetError> {
    let bad = name.is_empty()
        || name.chars().count() > LONGEST_NAME
        || name.len() > LONGEST_NAME_BYTES
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        || name.starts_with([' ', '.'])
        || name.ends_with([' ', '.'])
        || DEVICES.iter().any(|device| {
            let stem = name.split('.').next().unwrap_or(name);
            stem.trim_end().eq_ignore_ascii_case(device)
        });
    if bad {
        Err(PresetError::BadName(name.to_owned()))
    } else {
        Ok(name)
    }
}

/// Returns whether two names are one preset's, which they are when they
/// differ only in case, as on Windows' and macOS's usual file systems.
pub(super) fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Returns the names of the presets in `folder`, sorted without regard to
/// case. A folder that doesn't exist holds none.
pub(super) fn list(folder: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let is_preset = path
            .extension()
            .is_some_and(|extension| extension == EXTENSION);
        if !is_preset || !path.is_file() {
            continue;
        }
        // A name that isn't Unicode, or that a user made by hand and can't be
        // a preset's, isn't listed.
        if let Some(name) = path.file_stem().and_then(|stem| stem.to_str())
            && checked(name).is_ok()
        {
            names.push(name.to_owned());
        }
    }
    names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    Ok(names)
}

/// Returns the path of the preset `name` in `folder`.
pub(super) fn path(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.{EXTENSION}"))
}

/// Returns a name in `folder` for a temporary file of the preset `name`,
/// which no other instance or process takes. The list skips it, since it
/// starts with a dot.
fn temporary(folder: &Path, name: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    folder.join(format!(".{name}.{:x}-{next:x}.saving", std::process::id()))
}

/// Writes `bytes` as the preset `name` in `folder`, which it makes if needed,
/// replacing `old`, the file of a preset of the same name in another case.
///
/// The bytes go to a temporary file of a name of its own first, which is
/// flushed to the disk and then renamed over the preset's file, so a crash
/// leaves the old preset or the new one, never half of one, and two
/// instances that save at once each write a whole file. A file whose name
/// differs in case is replaced in the same way first, then renamed to the
/// new spelling. A temporary file is removed when the write fails.
pub(super) fn write(folder: &Path, name: &str, old: Option<&str>, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let temporary = temporary(folder, name);
    let written = File::create(&temporary).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    let target = old.unwrap_or(name);
    if let Err(error) = written.and_then(|()| fs::rename(&temporary, path(folder, target))) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if target != name {
        // The preset is whole under the old spelling, which only a crash
        // here leaves.
        rename(folder, target, name)?;
    }
    Ok(())
}

/// Renames the preset `from` in `folder` to `to`, through a temporary name
/// of its own when the two differ only in case.
///
/// # Errors
///
/// [`io::ErrorKind::AlreadyExists`] when a file that isn't `from` has the
/// name `to` already, as one that the list doesn't show, such as a
/// `<name>.JSON`, or one whose name the file system holds the same as
/// `to`'s and [`same_name`] doesn't.
pub(super) fn rename(folder: &Path, from: &str, to: &str) -> io::Result<()> {
    let (from_path, to_path) = (path(folder, from), path(folder, to));
    if same_name(from, to) {
        let between = temporary(folder, to);
        fs::rename(&from_path, &between)?;
        fs::rename(&between, &to_path)
    } else if to_path.exists() {
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a file has the preset's new name already",
        ))
    } else {
        fs::rename(&from_path, &to_path)
    }
}

/// Deletes the preset `name` in `folder`.
pub(super) fn delete(folder: &Path, name: &str) -> io::Result<()> {
    fs::remove_file(path(folder, name))
}
