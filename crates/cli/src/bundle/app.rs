//! The plugin's standalone app, laid out to ship: the crate's standalone
//! binary, built without the dev tools that `cargo hapto dev` adds, under
//! the plugin's name, with the plugin's resources where
//! `hapto_host::resources_folder` finds them from the app.
//!
//! On Windows and Linux the app is a folder that holds the program with the
//! resources beside it, and on Linux the page's helper too. On macOS it is
//! an app bundle, which `mach_o.rs` finishes and signs.

#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

use super::format::Format;
use super::resources::Resources;
use super::{Profile, Site};
use crate::helper::{self, HELPER};
use crate::tool;
use crate::workspace::{Plugin, Workspace};

/// Where an app and its parts are.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Places {
    /// The app: a folder, or on macOS the app bundle.
    pub(super) app: PathBuf,
    /// The app's program.
    pub(super) program: PathBuf,
    /// The folder that holds the plugin's resources.
    pub(super) resources: PathBuf,
}

impl Places {
    /// Returns where the app named `file`, the plugin's
    /// [`file_name`](super::file_name), is under `root`, for a system whose
    /// programs are of `format`.
    pub(super) fn new(root: &Path, file: &str, format: Format) -> Places {
        match format {
            Format::MachO => {
                let app = root.join(format!("{file}.app"));
                let contents = app.join("Contents");
                Places {
                    program: contents.join("MacOS").join(file),
                    resources: contents.join("Resources"),
                    app,
                }
            }
            Format::Pe | Format::Elf => {
                let app = root.join(file);
                Places {
                    program: app.join(program_name(file, format)),
                    resources: app.clone(),
                    app,
                }
            }
        }
    }
}

impl Site {
    /// Lays out the plugin's standalone app, for a system whose programs are
    /// of `format`, with `program` as its program and the site's resources
    /// where the app finds them ([`Places`]), and has `finish` add the
    /// rest, given the app's folder and the folder that holds the program.
    /// The app is put together, signed and moved into `root` as a bundle is
    /// by [`lay_out`](Site::lay_out). Returns the app's path in `root`.
    ///
    /// # Errors
    ///
    /// Returns the step that failed, `finish`'s included.
    pub(super) fn lay_out_app(
        &self,
        format: Format,
        program: &Path,
        finish: impl FnOnce(&Path, &Path) -> Result<()>,
    ) -> Result<PathBuf> {
        let staged = Places::new(&self.staging, &self.file, format);
        super::remove_dir(&staged.app)?;
        let folder = staged
            .program
            .parent()
            .context("a program's path has no folder")?;
        fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
        fs::copy(program, &staged.program).with_context(|| program.display().to_string())?;
        self.resources.copy_to(&staged.resources)?;
        finish(&staged.app, folder)?;
        self.signer.sign(&staged.app)?;
        let path = Places::new(&self.root, &self.file, format).app;
        if self.signer.notary().is_none() {
            self.move_in(&staged.app, &path)?;
        }
        Ok(path)
    }

    /// Removes the app that an earlier build laid out, for a system whose
    /// programs are of `format`, if there is one. It goes aside whole, as an
    /// app that is replaced does, so that one that is running goes too.
    ///
    /// # Errors
    ///
    /// Returns why the app couldn't be moved out of `root`.
    pub(super) fn remove_app(&self, format: Format) -> Result<()> {
        let path = Places::new(&self.root, &self.file, format).app;
        if self.put_aside(&path)?.is_some() {
            self.sweep();
            println!("removed {}, which this build doesn't make", path.display());
        }
        Ok(())
    }
}

/// Returns the file name of the program of the app named `file`.
fn program_name(file: &str, format: Format) -> String {
    match format {
        Format::Pe => format!("{file}.exe"),
        Format::Elf | Format::MachO => file.to_owned(),
    }
}

/// Returns the binary that `plugin`'s app is built from, once the app named
/// `file` can be laid out with `resources` for a system whose programs are
/// of `format`.
///
/// # Errors
///
/// Says how to give the crate a standalone binary when it has none, or
/// which resource would take the name of a file of the app's own. On
/// Windows and Linux the resources go beside the program, and on Linux
/// beside the page's helper too.
pub(super) fn bin<'a>(
    plugin: &'a Plugin,
    file: &str,
    format: Format,
    resources: &Resources,
) -> Result<&'a str> {
    let bin = plugin.standalone_bin()?;
    let program = program_name(file, format);
    let own: &[&str] = match format {
        Format::Pe => &[&program],
        Format::Elf => &[&program, HELPER],
        Format::MachO => &[],
    };
    for name in own {
        if let Some(resource) = resources.named(name) {
            bail!(
                "the resource {} of {} would take the name of {name}, a file of the app's own \
                 that goes in the same folder",
                resource.display(),
                plugin.package
            );
        }
    }
    Ok(bin)
}

/// Returns `cargo build` for `bin`, `plugin`'s standalone binary, in
/// `profile`, to which a caller adds its own arguments.
pub(super) fn cargo_build(
    workspace: &Workspace,
    plugin: &Plugin,
    profile: Profile,
    bin: &str,
) -> Command {
    let mut command = super::cargo_build(workspace, plugin, profile);
    command.args(["--bin", bin, "--features", "standalone"]);
    command
}

/// Builds `bin`, `plugin`'s standalone binary, in `profile` for this
/// system's processor, whose programs are of `format`, and lays out the app
/// at `site`, with the page's helper beside the program when the app needs
/// one. Returns the app's path.
///
/// # Errors
///
/// Returns the build or the lay-out that failed.
pub(super) fn build(
    workspace: &Workspace,
    plugin: &Plugin,
    profile: Profile,
    format: Format,
    site: &Site,
    bin: &str,
) -> Result<PathBuf> {
    let artifacts = tool::build(&mut cargo_build(workspace, plugin, profile, bin))?;
    let (program, _) = tool::executable(&artifacts, bin)?;
    let webview = helper::needed_by(format, &artifacts);
    site.lay_out_app(format, &program, |_, folder| {
        webview.map_or(Ok(()), |webview| {
            helper::build_beside(webview, &workspace.target, profile, folder)
        })
    })
}
