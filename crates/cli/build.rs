//! Passes the command's version to the crate as `HAPTO_CLI_VERSION`, for
//! `cargo hapto --version` and `cargo hapto info`: the crate's version, and
//! in a Hapto checkout the commit that the command is built from, as
//! `0.1.0 (1a2b3c4 2026-12-13)`.
//!
//! Hapto's crates come from a checkout until they are published, so two
//! builds of the command share one version, and the commit tells an old
//! install from the checkout that it is used with.

use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let version = env!("CARGO_PKG_VERSION");
    match commit() {
        Some(commit) => println!("cargo::rustc-env=HAPTO_CLI_VERSION={version} ({commit})"),
        None => println!("cargo::rustc-env=HAPTO_CLI_VERSION={version}"),
    }
}

/// Returns the short hash and the date of the commit that the crate's folder
/// is checked out at, and asks Cargo to run this script again when that
/// changes.
///
/// It is `None` where git is missing, and where the folder isn't this crate's
/// place in a Hapto checkout, such as in a published crate, so a copy that
/// another repository keeps doesn't take that repository's commit.
fn commit() -> Option<String> {
    if git(&["rev-parse", "--show-prefix"])? != "crates/cli/" {
        return None;
    }
    // Git adds a line to the log of `HEAD` each time `HEAD` moves, whether a
    // commit, a checkout or a pull moved it. A repository that keeps no such
    // log still rewrites `HEAD` at a checkout.
    for file in ["logs/HEAD", "HEAD"] {
        let path = git(&["rev-parse", "--git-path", file])?;
        if Path::new(&path).is_file() {
            println!("cargo::rerun-if-changed={path}");
        }
    }
    git(&["log", "-1", "--format=%h %cs"])
}

/// Returns what `git` prints for `args` in the crate's folder, or `None`
/// where it fails or prints nothing.
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    (output.status.success() && !text.is_empty()).then(|| text.to_owned())
}
