//! The signatures that a release needs on other people's computers, which
//! `cargo hapto build --sign` makes as the manifest's
//! `[package.metadata.hapto.sign]` says ([`settings`]): on macOS with a
//! Developer ID and Apple's notarization ([`developer_id`]), and on Windows
//! with Authenticode ([`authenticode`]).
//!
//! A run checks its settings, and finds the programs that sign and on macOS
//! the certificate, before it builds anything, and fails when one is missing.
//! It signs each bundle, and the app, before it moves into `target/bundle/`,
//! and on macOS Apple accepts all of them first too, so a signature that
//! fails or that Apple refuses leaves what was there.

mod authenticode;
mod developer_id;
mod settings;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

use self::authenticode::Authenticode;
use self::developer_id::{DeveloperId, Tools};
use self::settings::{Settings, Variables};
use super::format::Format;
use crate::workspace::{Plugin, Workspace};

/// How a run signs what it lays out.
#[derive(Debug, Default)]
pub(crate) enum Signer {
    /// With no certificate, for this computer alone. The macOS bundles keep
    /// the ad hoc signature that every build gives them.
    #[default]
    Local,
    /// With a Developer ID, and Apple notarizes the bundles.
    DeveloperId(DeveloperId),
    /// With Authenticode, each program and library on its own.
    Authenticode(Authenticode),
}

impl Signer {
    /// Returns what signs `plugin`'s bundles as its manifest says, on a
    /// system whose modules are of `format`.
    ///
    /// # Errors
    ///
    /// Returns what the manifest lacks or writes wrong, for either system,
    /// or which environment variable, tool or certificate is missing for
    /// this one, or that this system has no signatures.
    pub(super) fn of(workspace: &Workspace, plugin: &Plugin, format: Format) -> Result<Signer> {
        Signer::with(workspace, plugin, format, &|name| std::env::var_os(name))
    }

    /// Returns what [`of`](Signer::of) does, with the environment that
    /// `variable` reads.
    fn with(
        workspace: &Workspace,
        plugin: &Plugin,
        format: Format,
        variable: &dyn Fn(&str) -> Option<OsString>,
    ) -> Result<Signer> {
        let settings = || {
            Settings::read(&plugin.sign)
                .with_context(|| format!("the manifest of {}", plugin.package))
        };
        let missing = |system: &str| {
            format!(
                "{} has no [package.metadata.hapto.sign.{system}], which says how --sign signs \
                 here (docs/first-plugin.md, section 10)",
                plugin.package
            )
        };
        let mut variables = Variables::new(variable);
        match format {
            Format::MachO => {
                let macos = settings()?.macos.with_context(|| missing("macos"))?;
                let signer =
                    DeveloperId::new(&macos, &plugin.dir, &mut variables, Tools::default())?;
                Ok(Signer::DeveloperId(signer))
            }
            Format::Pe => {
                let windows = settings()?.windows.with_context(|| missing("windows"))?;
                let signer = Authenticode::new(&windows, workspace, plugin, &mut variables)?;
                Ok(Signer::Authenticode(signer))
            }
            Format::Elf => bail!(
                "--sign has nothing to do here: no Linux host checks a plugin's signature. \
                 Leave it out on Linux"
            ),
        }
    }

    /// Signs `laid_out`, a bundle or an app that holds all of its files.
    ///
    /// # Errors
    ///
    /// Returns the step that failed, or the file that was left unsigned.
    pub(super) fn sign(&self, laid_out: &Path) -> Result<()> {
        match self {
            Signer::Local => Ok(()),
            Signer::DeveloperId(signer) => signer.sign(laid_out),
            Signer::Authenticode(signer) => signer.sign(laid_out),
        }
    }

    /// Returns what has Apple notarize the bundles that it signed, or `None`
    /// when a signed bundle is ready as it is.
    pub(super) fn notary(&self) -> Option<&DeveloperId> {
        match self {
            Signer::DeveloperId(signer) => Some(signer),
            Signer::Local | Signer::Authenticode(_) => None,
        }
    }
}

/// Returns the files below `folder`, at any depth, or none when the folder
/// is not there.
///
/// # Errors
///
/// Returns the path that couldn't be read.
fn files_below(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        if !folder.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&folder).with_context(|| folder.display().to_string())? {
            let path = entry.with_context(|| folder.display().to_string())?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}
