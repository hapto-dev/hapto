//! `cargo hapto <command>`: the plugin author's command for a Hapto plugin
//! crate, from any workspace.
//!
//! - `info` checks the tools and libraries that building and running a
//!   plugin need, and says what to install.
//! - `init` writes a new plugin crate, with fresh ids.
//! - `dev` runs a plugin while its author edits it: standalone or in the
//!   dev host, with the page from its dev server.
//! - `serve` runs the page's dev server alone, for a debug bundle in a real
//!   host.
//! - `build` builds a plugin's page and module and lays out its VST3 bundle,
//!   and on macOS its Audio Units component, and installs them when asked.
//! - `validate` runs pluginval on the VST3 bundle, and on macOS `auval` on
//!   the component, as CI does.
//! - `juce` writes the plugin's settings for the JUCE adapter, and prints
//!   the CMake that builds the plugin through it.
//! - `check` checks, for CI, that the page's bindings, `hapto.ts`, match the
//!   plugin's code, and writes nothing.
//!
//! Each command's flags are declared once, for clap, which reads them, writes
//! the help and refuses what does not fit. Cargo runs it as `cargo-hapto
//! hapto <command> ...`, with the subcommand's own name first; run any other
//! way, as this repository's `cargo hapto` alias does, the name is not there.

#[cfg(test)]
mod tests;

mod bundle;
mod check;
mod dev;
mod helper;
mod info;
mod init;
mod juce;
mod page;
mod page_bindings;
mod serve;
mod tool;
mod validate;
mod watch;
mod workspace;

use std::ffi::OsString;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// The command's version, which `build.rs` writes: the crate's, and in a
/// Hapto checkout the commit that the command was built from.
const VERSION: &str = env!("HAPTO_CLI_VERSION");

/// The plugin author's command for a Hapto plugin crate, from any workspace.
#[derive(Debug, Parser)]
#[command(name = "cargo hapto", bin_name = "cargo hapto", version = VERSION)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// The commands.
#[derive(Debug, Subcommand)]
enum Command {
    /// Check the tools and libraries that building and running a plugin need
    /// on this machine, and say what to install for each one that is missing,
    /// too old or unusable.
    ///
    /// It fails when something that Hapto needs is missing, too old or
    /// unusable. The pluginval that `validate` runs and the libraries of
    /// `hapto-standalone`'s `pipewire` feature are optional.
    Info,
    /// Write a new plugin crate in a folder: an effect, or the kind that
    /// `--kind` names, with its page unless `--no-page`, a standalone binary
    /// and tests, with fresh ids.
    ///
    /// The folder is new, empty, or holds `.git` alone; `.` is the current
    /// one. The crate takes its names from the folder's. Its Hapto crates
    /// come from the checkout `--hapto` names, by default the one this
    /// command was built from.
    Init(init::Options),
    /// Run the plugin standalone, rebuilding and restarting it with its saved
    /// block kept after each change to Rust, with the page from its dev
    /// server.
    ///
    /// `--host` runs it through the dev host instead: the VST3 exporter or
    /// the C interface, with a settings window of what the host sees.
    Dev(dev::Line),
    /// Serve the crate's page from its dev server until Ctrl+C, for its debug
    /// bundle in a real host.
    ///
    /// Install the bundle with `cargo hapto build --debug --install`, and
    /// start the host with `HAPTO_PAGE_DEV_URL` set to the address this
    /// prints: the page reloads as you edit it.
    Serve(serve::Options),
    /// Check and build the crate's page, build the crate in release, and lay
    /// out its VST3 bundle under `target/bundle/`, with its Audio Units
    /// component beside it on macOS when the crate exports one, and its
    /// standalone app when the manifest has `standalone = true`.
    Build(bundle::Line),
    /// Check, for CI, that the page's bindings, `src/generated/hapto.ts`,
    /// match the plugin's code, and write nothing.
    ///
    /// The crate's standalone app writes the bindings, so the check builds it
    /// in debug first. `dev` and `build` write it again when it is out of date.
    Check(check::Options),
    /// Build the crate's release bundles and run pluginval on the VST3 bundle
    /// as CI does: at strictness level 5, in pluginval's own process, without
    /// its GUI tests.
    ///
    /// The bundles go in `target/hapto/validate/`, so the ones that `build`
    /// laid out stay as they are.
    ///
    /// Pluginval is `--pluginval`, else `PLUGINVAL`, else the one on the
    /// PATH. On macOS it also installs the crate's Audio Units component for
    /// the user and runs `auval -strict` on it, in auval's own process and
    /// out of process.
    Validate(validate::Options),
    /// Write the crate's JUCE adapter settings, `hapto-juce.cmake`, through
    /// its `juce_settings` test, which it adds first to a crate that has
    /// none, and print the CMake that builds the crate through the adapter
    /// as AUv3 or AAX, or as a JUCE VST3 or AU.
    ///
    /// In CI it checks the settings instead, and fails if they are out of
    /// date with the plugin's `INFO`.
    Juce(juce::Options),
}

/// The command line without the subcommand's name Cargo puts first.
fn command_line() -> Vec<OsString> {
    let mut args: Vec<OsString> = std::env::args_os().collect();
    if args.get(1).is_some_and(|arg| arg == "hapto") {
        args.remove(1);
    }
    args
}

fn main() -> ExitCode {
    let cli = Cli::parse_from(command_line());
    let result = match cli.command {
        Command::Info => info::run(),
        Command::Init(options) => init::run(&options),
        Command::Dev(line) => dev::run(&line.into()),
        Command::Serve(options) => serve::run(&options),
        Command::Build(line) => bundle::run(&line.into()),
        Command::Check(options) => check::run(&options),
        Command::Validate(options) => validate::run(options),
        Command::Juce(options) => juce::run_juce(&options),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // The alternate form prints the whole chain: the step, then
            // each cause.
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}

/// Reads `args` as one command's flags, its name left out: for the
/// commands' own tests.
#[cfg(test)]
fn parse_as<T: clap::Args>(args: &[&str]) -> Result<T, clap::Error> {
    /// One command's flags alone.
    #[derive(Debug, Parser)]
    #[command(no_binary_name = true)]
    struct One<T: clap::Args> {
        #[command(flatten)]
        flags: T,
    }
    One::<T>::try_parse_from(args).map(|one| one.flags)
}
