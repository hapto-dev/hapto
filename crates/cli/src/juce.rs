//! `cargo hapto juce`, which writes a plugin's JUCE adapter settings from its
//! `INFO`, through its own `juce_settings` test, and prints the CMake that
//! builds the plugin through the adapter.
//!
//! A new crate carries neither the settings nor the test, so a crate that
//! never builds through JUCE has no file to keep up to date. The command
//! writes the test the first time, and the test writes the settings.

#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

use crate::init;
use crate::tool::{generating_test, run};
use crate::workspace::{Plugin, Workspace};

/// The options of `cargo hapto juce`.
#[derive(Clone, Debug, PartialEq, Eq, clap::Args)]
pub(crate) struct Options {
    /// The plugin crate, by its package name, or by default the crate that
    /// the folder is in or the workspace's only crate.
    #[arg(short, long, value_name = "CRATE")]
    pub(crate) package: Option<String>,
}

/// The `juce_settings` test that the command writes into a crate that has
/// none.
const SETTINGS_TEST: &str = include_str!("../template/tests/juce_settings.rs.tmpl");

/// Runs `cargo hapto juce` with `options`, which in CI checks the settings
/// instead of writing them.
///
/// # Errors
///
/// Returns an error if the crate has no `juce_settings` test and exports no
/// plugin through the C interface to write one for, or if the test fails
/// because a parameter key's JUCE id collides or, in CI, the settings do not
/// match the plugin's `INFO`.
pub(crate) fn run_juce(options: &Options) -> Result<()> {
    let (workspace, plugin) = Workspace::find(options.package.as_deref())?;
    if !plugin.has_juce_settings_test {
        let written = write_settings_test(&plugin)?;
        println!("wrote {}", written.display());
    }
    let ci = std::env::var_os("CI");
    run(
        &mut settings_test(&plugin.package, &workspace.root, ci.as_deref()),
        "the JUCE adapter's settings",
    )?;
    let adapter = format!("{}/adapters/juce/HaptoJuce.cmake", init::checkout(None)?);
    println!("{}", cmake(&plugin, &workspace.root, &adapter));
    Ok(())
}

/// Writes `plugin`'s `juce_settings` test, for the plugin type that its
/// library exports through the C interface, and returns where.
///
/// # Errors
///
/// Returns an error if the library exports no plugin through
/// `hapto_host::export_cabi!`, which the JUCE adapter calls, or if the test
/// cannot be written.
fn write_settings_test(plugin: &Plugin) -> Result<PathBuf> {
    let source = fs::read_to_string(&plugin.lib_source)
        .with_context(|| plugin.lib_source.display().to_string())?;
    let Some(type_name) = exported_type(&source) else {
        bail!(
            "{} exports no plugin through the C interface, which the JUCE adapter calls: add \
             `hapto_host::export_cabi!(YourPlugin);` behind a `cabi` feature, as `cargo hapto \
             init` writes it",
            plugin.lib_source.display()
        );
    };
    let test = SETTINGS_TEST
        .replace("{{lib}}", &plugin.lib)
        .replace("{{type}}", type_name);
    let folder = plugin.dir.join("tests");
    fs::create_dir_all(&folder).with_context(|| folder.display().to_string())?;
    let path = folder.join("juce_settings.rs");
    fs::write(&path, test).with_context(|| path.display().to_string())?;
    Ok(path)
}

/// Returns the plugin type that `source`, a library's source, exports through
/// the C interface: what its `export_cabi!` names.
fn exported_type(source: &str) -> Option<&str> {
    let named = source
        .split("export_cabi!(")
        .nth(1)?
        .split(')')
        .next()?
        .trim();
    let is_type = !named.is_empty() && named.chars().all(|c| c.is_alphanumeric() || c == '_');
    is_type.then_some(named)
}

/// Returns the `juce_settings` test of `package`, run from `root` by
/// [`generating_test`] with `ci` as the value of `CI`.
fn settings_test(package: &str, root: &Path, ci: Option<&OsStr>) -> Command {
    generating_test(package, "juce_settings", root, ci)
}

/// Returns the CMake that builds `plugin`, of the workspace at `root`,
/// through the adapter at `adapter`, for a CMake project that adds JUCE.
fn cmake(plugin: &Plugin, root: &Path, adapter: &str) -> String {
    let slashes = |path: &Path| path.to_string_lossy().replace('\\', "/");
    let target: String = plugin
        .name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    format!(
        "{settings} holds the adapter's settings. A CMake project that adds JUCE first builds the \
         plugin through the adapter with:\n\n\
         include(\"{adapter}\")\n\
         hapto_add_juce_plugin({target}\n    \
         PACKAGE {package}\n    \
         SETTINGS \"{settings}\"\n    \
         MANIFEST_PATH \"{manifest}\"\n    \
         FORMATS VST3 AU)\n\n\
         The adapter must be the one beside the hapto-host the plugin builds against.",
        settings = slashes(&plugin.dir.join("hapto-juce.cmake")),
        package = plugin.package,
        manifest = slashes(&root.join("Cargo.toml")),
    )
}
