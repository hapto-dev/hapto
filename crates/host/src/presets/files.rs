//! The user's presets as files: one `<name>.json` each in one folder.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::PresetError;

/// The extension of a preset's file.
const EXTENSION: &str = "json";

/// The longest name that a user's preset may have, in characters.
const LONGEST_NAME: usize = 100;

/// The names that Windows reserves for devices, with or without an
/// extension, in any case.
const DEVICES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Returns `name` when it can be a file's name on every system, or
/// [`PresetError::BadName`].
pub(super) fn checked(name: &str) -> Result<&str, PresetError> {
    let bad = name.is_empty()
        || name.chars().count() > LONGEST_NAME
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

/// Writes `bytes` as the preset `name` in `folder`, which it makes if needed,
/// replacing `old`, the file of a preset of the same name in another case.
///
/// The bytes go to a temporary file first, which is then renamed, so a crash
/// leaves the old preset or the new one, never half of one.
pub(super) fn write(folder: &Path, name: &str, old: Option<&str>, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let temporary = folder.join(format!(".{name}.{EXTENSION}.saving"));
    fs::write(&temporary, bytes)?;
    // A file whose name differs in case goes first, because a rename onto it
    // would keep its old spelling on a file system that ignores case.
    if let Some(old) = old.filter(|old| *old != name) {
        fs::remove_file(path(folder, old))?;
    }
    fs::rename(&temporary, path(folder, name)).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// Renames the preset `from` in `folder` to `to`, through a temporary name
/// when the two differ only in case.
pub(super) fn rename(folder: &Path, from: &str, to: &str) -> io::Result<()> {
    let (from, to) = (path(folder, from), path(folder, to));
    if same_name(&from.to_string_lossy(), &to.to_string_lossy()) {
        let between = folder.join(format!(".renaming.{EXTENSION}.saving"));
        fs::rename(&from, &between)?;
        fs::rename(&between, &to)
    } else {
        fs::rename(&from, &to)
    }
}

/// Deletes the preset `name` in `folder`.
pub(super) fn delete(folder: &Path, name: &str) -> io::Result<()> {
    fs::remove_file(path(folder, name))
}
