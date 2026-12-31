//! The programs a command runs: Cargo, npm and Node.

#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::Value as Json;

/// What `cargo build` made of one target, as its JSON messages say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Artifact {
    /// The target's name: a library's crate name, or a binary's.
    pub(crate) target: String,
    /// The target's kinds: `bin`, `cdylib`, `rlib` and so on.
    pub(crate) kinds: Vec<String>,
    /// The files it holds, where Cargo wrote them.
    pub(crate) files: Vec<PathBuf>,
    /// A binary's executable.
    pub(crate) executable: Option<PathBuf>,
    /// Whether Cargo found it up to date and wrote nothing.
    pub(crate) fresh: bool,
    /// The manifest of the package that it belongs to.
    pub(crate) manifest: PathBuf,
}

impl Artifact {
    /// Whether it is the target `name` of the kind `kind`, such as `bin`.
    pub(crate) fn is(&self, name: &str, kind: &str) -> bool {
        self.target == name && self.kinds.iter().any(|k| k == kind)
    }

    /// Reads one line of Cargo's JSON messages: the artifact it names, if
    /// it names one.
    pub(crate) fn read(line: &str) -> Option<Artifact> {
        let message: Json = serde_json::from_str(line).ok()?;
        if message.get("reason")?.as_str()? != "compiler-artifact" {
            return None;
        }
        let strings = |value: &Json| -> Vec<String> {
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        };
        Some(Artifact {
            target: message["target"]["name"].as_str()?.to_owned(),
            kinds: strings(&message["target"]["kind"]),
            files: strings(&message["filenames"])
                .into_iter()
                .map(PathBuf::from)
                .collect(),
            executable: message["executable"].as_str().map(PathBuf::from),
            fresh: message["fresh"].as_bool().unwrap_or(false),
            manifest: PathBuf::from(message["manifest_path"].as_str()?),
        })
    }
}

/// Runs `command`, a `cargo build`, and returns the artifacts it made, as
/// its messages name them, so a command finds each file where Cargo wrote
/// it, whatever target folder and target it was given. Its diagnostics are
/// shown as Cargo renders them.
///
/// # Errors
///
/// Returns that the build failed, and how, when it could not start or did
/// not succeed.
pub(crate) fn build(command: &mut Command) -> Result<Vec<Artifact>> {
    build_with(command, &[])
}

/// Runs `command`, a `cargo rustc`, as [`build`] runs a `cargo build`, with
/// `rustc_args` for the rustc that compiles the package itself.
///
/// # Errors
///
/// Returns the failure that [`build`] does.
pub(crate) fn build_with(command: &mut Command, rustc_args: &[OsString]) -> Result<Vec<Artifact>> {
    println!("running cargo build");
    command.arg("--message-format=json-render-diagnostics");
    if !rustc_args.is_empty() {
        // Cargo passes on everything after this.
        command.arg("--").args(rustc_args);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .spawn()
        .context("cargo build")?;
    let mut artifacts = Vec::new();
    let mut unread = None;
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines() {
            match line {
                Ok(line) => artifacts.extend(Artifact::read(&line)),
                Err(e) => {
                    unread = Some(anyhow::Error::new(e).context("cargo build's messages"));
                    let _ = child.kill();
                    break;
                }
            }
        }
    }
    let status = child.wait().context("cargo build")?;
    match unread {
        Some(error) => Err(error),
        None if status.success() => Ok(artifacts),
        None => bail!("cargo build failed: {status}"),
    }
}

/// Returns the executable of the binary `name` that `artifacts` lists, and
/// whether Cargo found it up to date.
///
/// # Errors
///
/// Says that the build wrote no such binary.
pub(crate) fn executable(artifacts: &[Artifact], name: &str) -> Result<(PathBuf, bool)> {
    artifacts
        .iter()
        .find(|artifact| artifact.is(name, "bin"))
        .and_then(|artifact| Some((artifact.executable.clone()?, artifact.fresh)))
        .with_context(|| format!("cargo build wrote no {name}"))
}

/// Returns the Cargo that started this command, so a toolchain override
/// holds: Cargo names itself in `CARGO` for its subcommands.
pub(crate) fn cargo() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// Returns the rustc that Cargo builds with: the one that `RUSTC` names,
/// else the one on the PATH.
pub(crate) fn rustc() -> Command {
    Command::new(rustc_named(std::env::var_os("RUSTC")))
}

/// Returns the rustc that Cargo builds with, when `RUSTC` holds `rustc`: the
/// one that it names, else the one on the PATH.
pub(crate) fn rustc_named(rustc: Option<OsString>) -> OsString {
    rustc.unwrap_or_else(|| "rustc".into())
}

/// Returns npm. It is a script, `npm.cmd`, on Windows, and a bare name finds
/// only an `.exe` there.
pub(crate) fn npm() -> Command {
    Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" })
}

/// Returns the test `test` of `package`, run from `root` with `ci` as the
/// value of `CI`.
///
/// A plugin's own test writes its JUCE settings, because a tool that linked
/// the plugin would carry its entry points, and a crate built only through
/// JUCE may have no standalone app to write them.
///
/// - In CI the test checks the file instead, because Hapto's drift check
///   rejects a test that rewrites its own file there, and a file that does
///   not match fails the build.
/// - The variables' names come from `hapto-testkit`, which this command does
///   not link.
/// - Cargo shows its progress, because a new crate's first run compiles
///   hundreds of crates, but the test's harness is quiet.
pub(crate) fn generating_test(
    package: &str,
    test: &str,
    root: &Path,
    ci: Option<&OsStr>,
) -> Command {
    let mut command = cargo();
    command
        .args(["test", "-p", package, "--test", test, "--", "-q"])
        .current_dir(root);
    if !in_ci(ci) {
        command.env("HAPTO_BLESS", "1");
    }
    command
}

/// Whether `ci`, the value of `CI`, says that the command runs in CI: set, and
/// not empty.
pub(crate) fn in_ci(ci: Option<&OsStr>) -> bool {
    !ci.is_none_or(OsStr::is_empty)
}

/// Runs `command`, its output shown, and says `what` it runs first.
///
/// # Errors
///
/// Returns `what` failed, and how, when it could not start or did not
/// succeed.
pub(crate) fn run(command: &mut Command, what: &str) -> Result<()> {
    println!("running {what}");
    let status = command.status().with_context(|| what.to_owned())?;
    ensure!(status.success(), "{what} failed: {status}");
    Ok(())
}

/// Returns `Ok` when each of `results` is, else one error that holds each
/// failure on lines of its own, so that steps that run whether or not an
/// earlier one failed report every failure.
///
/// # Errors
///
/// Returns the failures, in their order.
pub(crate) fn joined(results: impl IntoIterator<Item = Result<()>>) -> Result<()> {
    let failures: Vec<String> = results
        .into_iter()
        .filter_map(Result::err)
        .map(|error| format!("{error:#}"))
        .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        bail!("{}", failures.join("\n"))
    }
}

/// Runs `command` and returns what it wrote to stdout.
///
/// # Errors
///
/// Returns `what` failed and its stderr, when it could not start or did not
/// succeed.
pub(crate) fn output(command: &mut Command, what: &str) -> Result<String> {
    let output = command.output().with_context(|| what.to_owned())?;
    ensure!(
        output.status.success(),
        "{what}: {}",
        String::from_utf8_lossy(&output.stderr).trim_end()
    );
    String::from_utf8(output.stdout).with_context(|| what.to_owned())
}
