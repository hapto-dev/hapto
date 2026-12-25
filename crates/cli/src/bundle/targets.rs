//! The Rust targets that a bundle's modules are built for, when a build names
//! them, and whether Rust's standard library is installed for each.

use std::path::Path;

use anyhow::{Result, ensure};

use crate::tool;
use crate::workspace::Workspace;

/// Checks that Rust's standard library is installed for each of `targets`,
/// in the sysroot of the `rustc` that builds in `workspace`. `why` starts the
/// error, and says why the bundle needs them.
///
/// # Errors
///
/// Returns the targets that are missing and the command that installs them.
pub(super) fn check(workspace: &Workspace, targets: &[&'static str], why: &str) -> Result<()> {
    let sysroot = tool::output(
        tool::rustc()
            .args(["--print", "sysroot"])
            .current_dir(&workspace.root),
        "rustc --print sysroot",
    )?;
    let missing = missing(targets, Path::new(sysroot.trim()), Path::is_dir);
    ensure!(
        missing.is_empty(),
        "{why}, but Rust's standard library for {} isn't installed. With rustup, `rustup \
         target add {}` installs it",
        missing.join(" and "),
        missing.join(" ")
    );
    Ok(())
}

/// Returns those of `targets` whose standard library is missing from
/// `sysroot`, rustc's sysroot, as `is_dir` finds its folders.
pub(super) fn missing(
    targets: &[&'static str],
    sysroot: &Path,
    is_dir: impl Fn(&Path) -> bool,
) -> Vec<&'static str> {
    let rustlib = sysroot.join("lib").join("rustlib");
    targets
        .iter()
        .copied()
        .filter(|target| !is_dir(&rustlib.join(target)))
        .collect()
}
