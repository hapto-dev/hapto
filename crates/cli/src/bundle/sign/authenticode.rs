//! The signature of a Windows release: Authenticode, on each program and
//! library on its own, through Microsoft's Artifact Signing or through a
//! command that the author names, such as one that signs with a hardware
//! token.
//!
//! Smart App Control on Windows 11 can block a plugin's module that isn't
//! signed, even in a host that is.

#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, ensure};

use super::files_below;
use super::settings::{FILE, Setting, Variables, Windows};
use crate::bundle::format::certificate;
use crate::tool;
use crate::workspace::{Plugin, Workspace};

/// Microsoft's timestamp service for Artifact Signing. The certificates are
/// valid for three days, so without a timestamp a signature ends with them.
const TIMESTAMPS: &str = "http://timestamp.acs.microsoft.com";

/// The library that has `signtool` sign through Artifact Signing, where
/// Microsoft's installer puts it under `%LOCALAPPDATA%`.
const SERVICE_LIBRARY: &str =
    "Microsoft/MicrosoftArtifactSigningClientTools/Azure.CodeSigning.Dlib.dll";

/// The first Windows SDK whose `signtool` loads [`SERVICE_LIBRARY`], as the
/// third number of its version.
const FIRST_SDK: u32 = 22621;

/// What installs `signtool`, [`SERVICE_LIBRARY`] and the .NET runtime that
/// it needs.
const INSTALL: &str = "`winget install -e --id Microsoft.Azure.ArtifactSigningClientTools`";

/// Signs each Windows program and library.
#[derive(Debug)]
pub(crate) enum Authenticode {
    /// Through Microsoft's Artifact Signing.
    ArtifactSigning(ArtifactSigning),
    /// Through the author's own command.
    Command(SigningCommand),
}

/// `signtool` with the library for Artifact Signing.
#[derive(Debug)]
pub(crate) struct ArtifactSigning {
    signtool: PathBuf,
    library: PathBuf,
    /// The JSON file that tells the library the account, and its text.
    metadata: (PathBuf, String),
}

/// A program that signs one file.
#[derive(Debug)]
pub(crate) struct SigningCommand {
    program: PathBuf,
    /// Its arguments, each in pieces that the file's path goes between.
    arguments: Vec<Vec<String>>,
    /// The crate's folder, where the command runs.
    dir: PathBuf,
}

impl Authenticode {
    /// Returns what signs `plugin` as `settings` says.
    ///
    /// # Errors
    ///
    /// Returns which variables are not set, that the command's program is not
    /// there, or which of Microsoft's tools is missing and what installs it.
    pub(super) fn new(
        settings: &Windows,
        workspace: &Workspace,
        plugin: &Plugin,
        variables: &mut Variables<'_>,
    ) -> Result<Authenticode> {
        match settings {
            Windows::ArtifactSigning {
                endpoint,
                account,
                certificate_profile,
            } => {
                let metadata = serde_json::json!({
                    "Endpoint": variables.value(endpoint),
                    "CodeSigningAccountName": variables.value(account),
                    "CertificateProfileName": variables.value(certificate_profile),
                });
                variables.all_set()?;
                let library = variables
                    .get("LOCALAPPDATA")
                    .map(|folder| Path::new(&folder).join(SERVICE_LIBRARY))
                    .context("LOCALAPPDATA is not set")?;
                ensure!(
                    library.is_file(),
                    "Microsoft's Artifact Signing tools aren't installed, because {} is not \
                     there. {INSTALL} installs them",
                    library.display()
                );
                let kits = variables
                    .get("ProgramFiles(x86)")
                    .map(|folder| Path::new(&folder).join("Windows Kits/10/bin"));
                let signtool = kits.as_deref().and_then(signtool).with_context(|| {
                    format!(
                        "no Windows SDK from 10.0.{FIRST_SDK} on has a signtool for x64 here. \
                         {INSTALL} installs one"
                    )
                })?;
                let file = workspace.target.join("hapto").join("artifact-signing.json");
                Ok(Authenticode::ArtifactSigning(ArtifactSigning {
                    signtool,
                    library,
                    metadata: (file, metadata.to_string()),
                }))
            }
            Windows::Command { program, arguments } => {
                let name = variables.value(program);
                let arguments = arguments
                    .iter()
                    .map(|argument| pieces(argument, variables))
                    .collect();
                variables.all_set()?;
                let search = variables.get("PATH").unwrap_or_default();
                // The message has the program as the manifest writes it,
                // because a variable may hold more than a program's name.
                let found = find_program(&name, &plugin.dir, &search).with_context(|| {
                    format!(
                        "the program of `command` in [package.metadata.hapto.sign.windows], \
                         {}, is not {}. Write its whole path, and the extension of a script, \
                         such as .cmd",
                        program.as_written(),
                        if has_folder(&name) {
                            "there"
                        } else {
                            "on the PATH"
                        }
                    )
                })?;
                Ok(Authenticode::Command(SigningCommand {
                    program: found,
                    arguments,
                    dir: plugin.dir.clone(),
                }))
            }
        }
    }

    /// Signs the programs and libraries below `folder`. One that has a
    /// signature already, such as another maker's library among the
    /// resources, keeps it.
    ///
    /// # Errors
    ///
    /// Returns the tool that failed, or a file that it left unsigned.
    pub(super) fn sign(&self, folder: &Path) -> Result<()> {
        let mut unsigned = Vec::new();
        for file in files_below(folder)? {
            if certificate::is_signed(&file)? == Some(false) {
                unsigned.push(file);
            }
        }
        if unsigned.is_empty() {
            return Ok(());
        }
        match self {
            Authenticode::ArtifactSigning(service) => service.sign(&unsigned)?,
            Authenticode::Command(command) => {
                unsigned.iter().try_for_each(|file| command.sign(file))?;
            }
        }
        for file in &unsigned {
            ensure!(
                certificate::is_signed(file)? == Some(true),
                "the signing tool reported success, but {} has no signature",
                file.display()
            );
        }
        Ok(())
    }
}

impl ArtifactSigning {
    fn sign(&self, files: &[PathBuf]) -> Result<()> {
        let (metadata, text) = &self.metadata;
        if let Some(folder) = metadata.parent() {
            fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
        }
        fs::write(metadata, text).with_context(|| metadata.display().to_string())?;
        tool::run(&mut self.command(files), "signtool with Artifact Signing")
    }

    /// Returns the command that signs `files`, all in one run, which signs in
    /// to Azure once.
    fn command(&self, files: &[PathBuf]) -> Command {
        let mut command = Command::new(&self.signtool);
        command
            .args(["sign", "/fd", "SHA256", "/tr", TIMESTAMPS, "/td", "SHA256"])
            .arg("/dlib")
            .arg(&self.library)
            .arg("/dmdf")
            .arg(&self.metadata.0)
            .args(files);
        command
    }
}

impl SigningCommand {
    fn sign(&self, file: &Path) -> Result<()> {
        // The arguments may hold a password, so the messages name the
        // program alone.
        tool::run(
            &mut self.command(file),
            &format!("{} on {}", self.program.display(), file.display()),
        )
    }

    /// Returns the command that signs `file`.
    fn command(&self, file: &Path) -> Command {
        let mut command = Command::new(&self.program);
        command.current_dir(&self.dir);
        for pieces in &self.arguments {
            let mut argument = OsString::new();
            for (index, piece) in pieces.iter().enumerate() {
                if index > 0 {
                    argument.push(file);
                }
                argument.push(piece);
            }
            command.arg(argument);
        }
        command
    }
}

/// Returns `argument` in the pieces that the file's path goes between: the
/// manifest's text split at each [`FILE`], or a variable's value whole,
/// whatever it holds.
fn pieces(argument: &Setting, variables: &mut Variables<'_>) -> Vec<String> {
    if argument.variable().is_some() {
        return vec![variables.value(argument)];
    }
    let pieces = argument.as_written().split(FILE);
    pieces.map(str::to_owned).collect()
}

/// Returns whether `program` is a path with a folder in it, and not a bare
/// name.
fn has_folder(program: &str) -> bool {
    Path::new(program).components().count() > 1
}

/// Returns the file of `program`: a path with a folder in it is taken from
/// `dir`, the crate's folder, and a bare name is looked up in `search`, the
/// value of `PATH`. On Windows the name may lack `.exe`.
fn find_program(program: &str, dir: &Path, search: &OsStr) -> Option<PathBuf> {
    let folders = if has_folder(program) {
        vec![dir.to_path_buf()]
    } else {
        std::env::split_paths(search).collect()
    };
    folders
        .iter()
        .flat_map(|folder| {
            let path = folder.join(program);
            let mut with_extension = path.clone().into_os_string();
            with_extension.push(std::env::consts::EXE_SUFFIX);
            [PathBuf::from(with_extension), path]
        })
        .find(|path| path.is_file())
}

/// Returns the `signtool` for x64 of the newest Windows SDK in `kits`, the
/// folder that holds one folder for each SDK's version, from [`FIRST_SDK`]
/// on.
fn signtool(kits: &Path) -> Option<PathBuf> {
    fs::read_dir(kits)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let version = sdk_version(&entry.file_name())?;
            let signtool = entry.path().join("x64").join("signtool.exe");
            (version >= [10, 0, FIRST_SDK, 0] && signtool.is_file()).then_some((version, signtool))
        })
        .max()
        .map(|(_, signtool)| signtool)
}

/// Returns the version that names an SDK's folder, such as `10.0.26100.0`.
fn sdk_version(name: &OsStr) -> Option<[u32; 4]> {
    let numbers: Vec<u32> = name
        .to_str()?
        .split('.')
        .map(|number| number.parse().ok())
        .collect::<Option<_>>()?;
    numbers.try_into().ok()
}
