//! The files that a plugin ships with it: what its manifest lists under
//! `resources`. `cargo hapto build` copies them into each bundle's
//! `Contents/Resources`, and `cargo hapto dev` beside the app that it runs,
//! which are the folders that `hapto_host::resources_folder` returns.

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use crate::workspace::Plugin;

/// The files and folders that ship with a plugin.
#[derive(Debug, Default)]
pub(crate) struct Resources {
    /// Each file or folder, with the name that it takes where it is copied.
    entries: Vec<(PathBuf, OsString)>,
}

impl Resources {
    /// Returns what `plugin`'s manifest lists. Each path is taken from the
    /// crate's folder, and is copied under its own last name: a file as that
    /// file, and a folder with all that it holds.
    ///
    /// # Errors
    ///
    /// Returns the path that is not there or ends in no name, or the two
    /// that would take one name.
    pub(crate) fn of(plugin: &Plugin) -> Result<Resources> {
        let mut entries: Vec<(PathBuf, OsString)> = Vec::new();
        for listed in &plugin.resources {
            // The crate's own folder and the folders above it, written `.`
            // and `..`, end in no name, and each may hold the bundle that is
            // being laid out.
            let name = listed.file_name().with_context(|| {
                format!(
                    "the resource {:?} of {} ends in no file or folder name",
                    listed.display().to_string(),
                    plugin.package
                )
            })?;
            let path = plugin.dir.join(listed);
            if !path.exists() {
                bail!(
                    "{} lists the resource {}, but {} is not there",
                    plugin.package,
                    listed.display(),
                    path.display()
                );
            }
            // Windows and macOS find a file whatever its name's case, and
            // one manifest is right on every system.
            let folded = name.to_string_lossy().to_lowercase();
            if let Some((other, _)) = entries
                .iter()
                .find(|(_, taken)| taken.to_string_lossy().to_lowercase() == folded)
            {
                bail!(
                    "the resources {} and {} of {} would both be named {}",
                    other.display(),
                    path.display(),
                    plugin.package,
                    Path::new(name).display()
                );
            }
            entries.push((path, name.to_owned()));
        }
        Ok(Resources { entries })
    }

    /// Returns the listed file or folder that is copied under `name`,
    /// whatever the case of its letters.
    pub(super) fn named(&self, name: &str) -> Option<&Path> {
        let folded = name.to_lowercase();
        self.entries
            .iter()
            .find(|(_, taken)| taken.to_string_lossy().to_lowercase() == folded)
            .map(|(path, _)| path.as_path())
    }

    /// Copies each file and folder into `bundle`'s `Contents/Resources`. The
    /// bundle of a plugin that lists none gets no such folder.
    ///
    /// # Errors
    ///
    /// Returns the path that couldn't be read or written, or the listed
    /// folder that holds the bundle.
    pub(super) fn copy_into_bundle(&self, bundle: &Path) -> Result<()> {
        self.copy_to(&bundle.join("Contents").join("Resources"))
    }

    /// Copies each file and folder into `folder`, which is made when there
    /// is one to copy.
    ///
    /// # Errors
    ///
    /// Returns the path that couldn't be read or written, or the listed
    /// folder that holds `folder`.
    pub(crate) fn copy_to(&self, folder: &Path) -> Result<()> {
        if self.entries.is_empty() {
            return Ok(());
        }
        fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
        self.entries.iter().try_for_each(|(path, name)| {
            // Such a folder would be copied into its own copy without end.
            if holds(path, folder) {
                bail!(
                    "the resource {} holds {}, the folder that it is copied into",
                    path.display(),
                    folder.display()
                );
            }
            copy(path, &folder.join(name), path.is_dir())
        })
    }
}

/// Returns whether the folder `inner` is `outer` or below it, by the paths
/// that the system gives the two.
fn holds(outer: &Path, inner: &Path) -> bool {
    match (outer.canonicalize(), inner.canonicalize()) {
        (Ok(outer), Ok(inner)) => inner.starts_with(outer),
        // The copy reports a path that is not there.
        _ => false,
    }
}

/// Copies `from` to `to`: a file, or when `folder` is set a folder with all
/// that it holds. A link inside a folder is copied as the file that it leads
/// to. One that leads to a folder is refused, so a link to a folder above it
/// can't make the copy run without end.
fn copy(from: &Path, to: &Path, folder: bool) -> Result<()> {
    if !folder {
        fs::copy(from, to).with_context(|| from.display().to_string())?;
        return let_owner_write(to);
    }
    fs::create_dir_all(to).with_context(|| to.display().to_string())?;
    for entry in fs::read_dir(from).with_context(|| from.display().to_string())? {
        let entry = entry.with_context(|| from.display().to_string())?;
        let path = entry.path();
        // The entry's own kind, which for a link is not what it leads to.
        let kind = entry
            .file_type()
            .with_context(|| path.display().to_string())?;
        if kind.is_symlink() && path.is_dir() {
            bail!(
                "{} is a link to a folder, which a resource can't hold",
                path.display()
            );
        }
        copy(&path, &to.join(entry.file_name()), kind.is_dir())?;
    }
    Ok(())
}

/// Lets the owner of `file` write it. `fs::copy` keeps a file's permissions,
/// which a script's executable bit needs, but Windows refuses the next
/// install's copy over a file that is read-only.
fn let_owner_write(file: &Path) -> Result<()> {
    let mut permissions = fs::metadata(file)
        .with_context(|| file.display().to_string())?
        .permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        permissions.set_mode(permissions.mode() | 0o200);
    }
    #[cfg(not(unix))]
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "off Unix this clears a file's read-only flag and nothing else"
    )]
    permissions.set_readonly(false);
    fs::set_permissions(file, permissions).with_context(|| file.display().to_string())
}
