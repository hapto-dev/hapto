//! `cargo hapto validate`: pluginval on a plugin's release VST3 bundle and,
//! on macOS, `auval` on its Audio Units component, with the options CI runs
//! them with.

#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use anyhow::{Context as _, Result, bail};
use clap::ArgAction;

use crate::bundle::{self, Component, ComponentBundle, Folder, Output, Processor, Profile};
use crate::tool;
use crate::workspace::Workspace;

/// The options pluginval runs with, here and in CI, which runs this command:
/// the highest strictness the example EQ passes today, in pluginval's own
/// process, without its GUI tests.
pub(crate) const PLUGINVAL_ARGS: [&str; 4] = [
    "--strictness-level",
    "5",
    "--validate-in-process",
    "--skip-gui-tests",
];

/// What `validate` has the build lay out: the plugin's bundles, which the
/// validators take, and not its standalone app, which is a second build.
const BUNDLES: [Output; 2] = [Output::Vst3, Output::Au];

/// The processors that `validate` has a Windows bundle's module built for,
/// and none for this computer's own. pluginval's release for Windows is an
/// x86-64 program, and such a program loads the x86-64 module alone, on an
/// Arm PC too, where Windows emulates both.
const PROCESSORS: &[Processor] = if cfg!(all(windows, target_arch = "aarch64")) {
    &[Processor::X64]
} else {
    &[]
};

/// The options `auval` runs with, here and in CI: its strict checks.
const AUVAL_ARGS: [&str; 1] = ["-strict"];

/// What `auval` writes when no component has the codes that it was given.
const AUVAL_NOT_FOUND: &str = "didn't find the component";

/// What to tell the user when pluginval isn't found.
pub(crate) const FIND_PLUGINVAL: &str = "Get pluginval from \
                                         https://github.com/Tracktion/pluginval. Put its program \
                                         on the PATH, or name the program or its macOS app with \
                                         --pluginval or PLUGINVAL.";

/// What `cargo hapto validate` was asked to do.
#[derive(Clone, Debug, PartialEq, Eq, clap::Args)]
pub(crate) struct Options {
    /// The plugin crate, by its package name; else the one the folder is
    /// in, or the workspace's only one.
    #[arg(short, long, value_name = "CRATE")]
    pub(crate) package: Option<String>,
    /// Skip the page, for a Rust-only rebuild: the bundle has the page last
    /// built.
    #[arg(long = "no-page", action = ArgAction::SetFalse)]
    pub(crate) page: bool,
    /// The pluginval to run: the program, or on macOS its `pluginval.app`.
    #[arg(long, value_name = "PATH")]
    pub(crate) pluginval: Option<OsString>,
    /// A folder to keep pluginval's logs in.
    #[arg(long, value_name = "FOLDER")]
    pub(crate) logs: Option<OsString>,
}

/// A validator that `cargo hapto validate` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Validator {
    /// pluginval, on the VST3 bundle.
    Pluginval,
    /// `auval`, on the Audio Units component, which it loads as the
    /// [`Load`] says.
    Auval(Load),
}

/// Where `auval` loads the component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Load {
    /// In `auval`'s own process.
    InProcess,
    /// In a process of its own (`-oop`), as macOS loads some components for
    /// a host.
    OutOfProcess,
}

impl Validator {
    /// Returns the validator's name in messages.
    fn name(self) -> &'static str {
        match self {
            Validator::Pluginval => "pluginval",
            Validator::Auval(Load::InProcess) => "auval",
            Validator::Auval(Load::OutOfProcess) => "auval -oop",
        }
    }

    /// Returns what to tell the user when the validator's program isn't
    /// found.
    fn where_to_find(self) -> Option<&'static str> {
        match self {
            Validator::Pluginval => Some(FIND_PLUGINVAL),
            // `auval` comes with macOS.
            Validator::Auval(_) => None,
        }
    }

    /// Returns what to tell the user when the validator failed after writing
    /// `output`, if its output tells why.
    fn hint(self, output: &str) -> Option<&'static str> {
        match self {
            Validator::Auval(_) if output.contains(AUVAL_NOT_FOUND) => Some(
                "auval finds only the components that the desktop session's registrar lists, so \
                 over SSH it reports even an installed component as missing",
            ),
            Validator::Pluginval | Validator::Auval(_) => None,
        }
    }

    /// Returns whether [`hint`](Validator::hint) reads the validator's
    /// output, which [`run_validator`] then keeps as well as passing it on.
    fn reads_output(self) -> bool {
        matches!(self, Validator::Auval(_))
    }
}

/// Runs `cargo hapto validate` with `options`. Each validator runs whether
/// or not the one before it passed.
///
/// # Errors
///
/// Returns the step that failed: the build, or the validators that fail
/// when a bundle does not pass.
pub(crate) fn run(options: Options) -> Result<()> {
    let (workspace, plugin) = Workspace::find(options.package.as_deref())?;
    let bundles = bundle::build(
        &workspace,
        &plugin,
        options.page,
        Profile::Release,
        &BUNDLES,
        PROCESSORS,
    )?;
    let bundle = bundles.vst3.context("the build laid out no VST3 bundle")?;
    if !PROCESSORS.is_empty() {
        println!("pluginval is an x64 program, so it checks the plugin's x64 module");
    }
    let pluginval = pluginval_to_run(options.pluginval, std::env::var_os("PLUGINVAL"));
    let vst3 = run_validator(
        Validator::Pluginval,
        &mut pluginval_command(&pluginval, &bundle.path, options.logs.as_deref()),
    );
    let au = bundles.component.as_ref().map_or(Ok(()), run_auval);
    tool::joined([vst3, au])
}

/// Installs `component`'s bundle for the user, because `auval` finds only
/// the components that macOS lists, and runs `auval` on it in its own
/// process and then out of process, each whether or not the other passed.
///
/// # Errors
///
/// Returns that the install failed, or each run of `auval` that failed.
fn run_auval(component: &ComponentBundle) -> Result<()> {
    component.install(Folder::User)?;
    tool::joined([Load::InProcess, Load::OutOfProcess].map(|load| {
        run_validator(
            Validator::Auval(load),
            &mut auval_command(&component.component, load),
        )
    }))
}

/// Runs `command`, which is `validator`, with its output shown, and when the
/// validator reads its output, keeps a copy of it too.
///
/// # Errors
///
/// Returns that the validator failed, with what its output tells about why,
/// or that it couldn't start, with where to find it when it isn't found.
fn run_validator(validator: Validator, command: &mut Command) -> Result<()> {
    let name = validator.name();
    println!("running {name}");
    let run = if validator.reads_output() {
        run_keeping_output(command)
    } else {
        command.status().map(|status| (status, String::new()))
    };
    match run {
        Ok((status, _)) if status.success() => Ok(()),
        Ok((status, output)) => match validator.hint(&output) {
            Some(hint) => bail!("{name} failed: {status}\n{hint}"),
            None => bail!("{name} failed: {status}"),
        },
        Err(e) => match validator.where_to_find() {
            Some(hint) if e.kind() == io::ErrorKind::NotFound => bail!("{name}: {e}\n{hint}"),
            _ => Err(anyhow::Error::new(e).context(name)),
        },
    }
}

/// Runs `command`, writes what it writes to stdout to this process's stdout
/// as it comes, and returns its exit status and that output.
///
/// # Errors
///
/// Returns why the command couldn't start, or its output couldn't be read.
fn run_keeping_output(command: &mut Command) -> io::Result<(ExitStatus, String)> {
    let mut child = command.stdout(Stdio::piped()).spawn()?;
    let mut tee = Tee(Vec::new());
    if let Some(mut stdout) = child.stdout.take() {
        io::copy(&mut stdout, &mut tee)?;
    }
    let status = child.wait()?;
    Ok((status, String::from_utf8_lossy(&tee.0).into_owned()))
}

/// A writer that writes to this process's stdout and keeps a copy.
struct Tee(Vec<u8>);

impl io::Write for Tee {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut stdout = io::stdout().lock();
        stdout.write_all(bytes)?;
        stdout.flush()?;
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stdout().flush()
    }
}

/// `pluginval` on `bundle` with [`PLUGINVAL_ARGS`], keeping its logs in
/// `logs` when given.
fn pluginval_command(pluginval: &OsStr, bundle: &Path, logs: Option<&OsStr>) -> Command {
    let mut command = Command::new(program(pluginval));
    command.args(PLUGINVAL_ARGS);
    if let Some(logs) = logs {
        command.arg("--output-dir").arg(logs);
    }
    command.arg(bundle);
    command
}

/// `auval` with [`AUVAL_ARGS`] on `component`, which it names by its codes,
/// loading it as `load` says.
fn auval_command(component: &Component, load: Load) -> Command {
    let mut command = Command::new("auval");
    command.args(AUVAL_ARGS).arg("-v").args(component.codes());
    if load == Load::OutOfProcess {
        command.arg("-oop");
    }
    command
}

/// Returns the pluginval to run: `flag`, the value of `--pluginval`, else
/// `env`, the one that `PLUGINVAL` names, else the one on the PATH.
pub(crate) fn pluginval_to_run(flag: Option<OsString>, env: Option<OsString>) -> OsString {
    flag.or(env).unwrap_or_else(|| "pluginval".into())
}

/// Returns the program that `pluginval` names: itself, or the program inside
/// it when it is a macOS app, as pluginval's macOS release is.
pub(crate) fn program(pluginval: &OsStr) -> PathBuf {
    let path = Path::new(pluginval);
    if path.extension() == Some(OsStr::new("app")) {
        path.join("Contents").join("MacOS").join("pluginval")
    } else {
        path.to_path_buf()
    }
}
