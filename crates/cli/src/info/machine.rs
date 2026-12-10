//! What `cargo hapto info` reads of the machine: the programs it runs, the
//! environment and the files. The checks read it through [`Machine`], so a
//! test can answer for it.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

/// The programs, environment and files that the checks read.
pub(super) trait Machine {
    /// Runs `program` with `args`, its input closed, and returns what it
    /// wrote to stdout.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::NotFound`] when there is no such program, and
    /// [`RunError::Failed`] with the first line that it wrote when it
    /// couldn't start or failed.
    fn run(&self, program: impl AsRef<OsStr>, args: &[&str]) -> Result<String, RunError>;

    /// Returns the value of the environment variable `name`.
    fn var(&self, name: &str) -> Option<OsString>;

    /// Returns whether `path` is a file.
    fn is_file(&self, path: &Path) -> bool;

    /// Returns whether `path` is a folder.
    fn is_dir(&self, path: &Path) -> bool;

    /// Returns whether `path` is a program that can be started: a file, and
    /// off Windows one that may be run.
    fn is_program(&self, path: &Path) -> bool;

    /// Returns the names of the entries in `folder`, or none when it can't
    /// be read.
    fn entries(&self, folder: &Path) -> Vec<String>;
}

/// Why a program that a check ran gave no output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RunError {
    /// There is no such program.
    NotFound,
    /// It couldn't start, or it failed, with the first line that it wrote.
    Failed(String),
}

/// The machine that the command runs on.
#[derive(Clone, Copy, Debug)]
pub(super) struct ThisMachine;

impl Machine for ThisMachine {
    fn run(&self, program: impl AsRef<OsStr>, args: &[&str]) -> Result<String, RunError> {
        let output = Command::new(program)
            .args(args)
            // rustup would otherwise download a toolchain that a folder pins
            // and that isn't installed, while the command runs rustc. Then
            // rustc fails with the toolchain's name, which the line shows.
            .env("RUSTUP_AUTO_INSTALL", "0")
            .stdin(Stdio::null())
            .output();
        match output {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Err(RunError::NotFound),
            Err(error) => Err(RunError::Failed(error.to_string())),
            Ok(output) if output.status.success() => {
                Ok(String::from_utf8_lossy(&output.stdout).into_owned())
            }
            Ok(output) => {
                let said = [&output.stderr, &output.stdout]
                    .into_iter()
                    .find_map(|bytes| {
                        let text = String::from_utf8_lossy(bytes);
                        let line = text.lines().map(str::trim).find(|line| !line.is_empty());
                        line.map(str::to_owned)
                    });
                Err(RunError::Failed(
                    said.unwrap_or_else(|| output.status.to_string()),
                ))
            }
        }
    }

    fn var(&self, name: &str) -> Option<OsString> {
        std::env::var_os(name)
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn is_program(&self, path: &Path) -> bool {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::metadata(path).is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        }
        #[cfg(not(unix))]
        {
            path.is_file()
        }
    }

    fn entries(&self, folder: &Path) -> Vec<String> {
        fs::read_dir(folder)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }
}
