//! A plugin's Arm64X module, which is one file with an Arm64 and an Arm64EC
//! half.
//!
//! Rust has no target for Arm64X. So the Arm64 half is built as a static
//! library, and the Arm64EC build links it in: `/machine:arm64x` has the
//! linker take the objects of both, and keep each half's symbols apart.

#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::fs;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result};

use super::{Processor, run};
use crate::bundle::{Profile, library_of, module_of, remove_dir};
use crate::tool::cargo;
use crate::workspace::{Plugin, Workspace};

/// The module definition file that exports a VST3 module's entry points from
/// the Arm64 half. rustc exports those of the Arm64EC half itself, but a
/// static library carries no list of exports.
const EXPORTS: &str = "EXPORTS\n    GetPluginFactory\n    InitDll\n    ExitDll\n";

/// The crate type of the Arm64 half.
const STATIC_LIBRARY: &str = "staticlib";

/// The modules that a build for Arm64EC hosts makes.
#[derive(Debug)]
pub(super) struct Arm64X {
    /// The Arm64X module.
    pub(super) arm64x: PathBuf,
    /// The Arm64 module, from the same build as the Arm64 half.
    pub(super) arm64: PathBuf,
}

impl Arm64X {
    /// Builds `plugin`'s Arm64 module and its Arm64X one in `profile`.
    ///
    /// # Errors
    ///
    /// Returns the build that failed, or why the exports file couldn't be
    /// written.
    pub(super) fn build(
        workspace: &Workspace,
        plugin: &Plugin,
        profile: Profile,
    ) -> Result<Arm64X> {
        let mut cargo = cargo_rustc(workspace, plugin, profile);
        cargo.args(["--crate-type", &crate_types(plugin)]);
        let artifacts = run(&mut cargo, Processor::Arm64, &[])?;
        let arm64 = module_of(&artifacts, plugin)?;
        let file = format!("{}.lib", plugin.lib);
        let half = library_of(&artifacts, plugin, STATIC_LIBRARY, &file)?;

        let folder = workspace
            .target
            .join("hapto")
            .join("arm64x")
            .join(&plugin.lib);
        let exports = write_exports(&folder, &half)?;
        let artifacts = run(
            &mut cargo_rustc(workspace, plugin, profile),
            Processor::Arm64Ec,
            &link_args(&exports, &half),
        )?;
        Ok(Arm64X {
            arm64x: module_of(&artifacts, plugin)?,
            arm64,
        })
    }
}

/// Returns `cargo rustc` for `plugin`'s library in `profile`, run in
/// `workspace`'s root, to which a caller adds its own arguments.
fn cargo_rustc(workspace: &Workspace, plugin: &Plugin, profile: Profile) -> Command {
    let mut command = cargo();
    command
        .args(["rustc", "-p", &plugin.package, "--lib"])
        .args(profile.cargo_args())
        .current_dir(&workspace.root);
    command
}

/// Returns the crate types of the Arm64 build, as `--crate-type` takes them:
/// the static library, and `plugin`'s own, so that one build makes the half
/// and the Arm64 module, and optimises the module as a plain build does.
fn crate_types(plugin: &Plugin) -> String {
    let mut types: Vec<&str> = plugin.crate_types.iter().map(String::as_str).collect();
    if !types.contains(&STATIC_LIBRARY) {
        types.push(STATIC_LIBRARY);
    }
    types.join(",")
}

/// Writes [`EXPORTS`] to a file in `folder` that is named by the content of
/// `half`, the Arm64 half, in place of an earlier one, and returns its path.
///
/// Cargo doesn't watch a file that a linker argument names. It links again only
/// when an argument changes, so without the name an Arm64X module could keep
/// the Arm64 half of an earlier build.
///
/// # Errors
///
/// Returns the file that couldn't be read, written or removed.
fn write_exports(folder: &Path, half: &Path) -> Result<PathBuf> {
    let mut hasher = DefaultHasher::new();
    fs::read(half)
        .with_context(|| half.display().to_string())?
        .hash(&mut hasher);
    remove_dir(folder)?;
    fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    let exports = folder.join(format!("{:016x}.def", hasher.finish()));
    fs::write(&exports, EXPORTS).with_context(|| exports.display().to_string())?;
    Ok(exports)
}

/// Returns the arguments that have rustc link the Arm64EC build and `half`, the
/// Arm64 half, into one Arm64X module, with `exports` as the half's exports.
fn link_args(exports: &Path, half: &Path) -> Vec<OsString> {
    let mut native = OsString::from("/defArm64Native:");
    native.push(exports);
    // The linker takes the last `/machine`, and rustc's own comes first.
    ["/machine:arm64x".into(), native, half.into()]
        .into_iter()
        .flat_map(|arg: OsString| {
            let mut link_arg = OsString::from("link-arg=");
            link_arg.push(arg);
            ["-C".into(), link_arg]
        })
        .collect()
}
