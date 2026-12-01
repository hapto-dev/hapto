//! Builds the page's helper on Linux, the program that runs the app's page
//! in WebKitGTK in a process of its own, and puts it beside the app's
//! executable, where the app's editor looks for it.

#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::{Context as _, Result};

use crate::bundle::Profile;
use crate::tool::{self, Artifact, cargo};

/// The file name of `hapto-webview`'s helper. This command links no Hapto
/// crate, so it keeps a copy, and a test checks the copy against
/// `hapto-webview`'s.
pub(super) const HELPER: &str = "hapto-webview-helper";

/// Returns the manifest of the `hapto-webview` that a build of the app
/// linked, as the build's `artifacts` name it, or `None` when the app links
/// none and so shows no page.
pub(super) fn webview_of(artifacts: &[Artifact]) -> Option<&Path> {
    artifacts
        .iter()
        .find(|artifact| artifact.is("hapto_webview", "lib"))
        .map(|artifact| artifact.manifest.as_path())
}

/// Builds the helper of the `hapto-webview` whose manifest is `manifest`,
/// into `target` in `profile`, and puts it into `folder`, where the app's
/// copies run from.
///
/// It runs a separate Cargo build from `hapto-webview`'s own manifest,
/// because Cargo refuses `--features` for a package outside the workspace,
/// and turning on the helper's feature in the app's build would link GTK
/// into the app.
///
/// # Errors
///
/// Returns that the build failed, that it wrote no helper, or why the helper
/// couldn't be put into `folder`.
pub(super) fn build_beside(
    manifest: &Path,
    target: &Path,
    profile: Profile,
    folder: &Path,
) -> Result<()> {
    let artifacts = tool::build(
        cargo()
            .arg("build")
            .arg("--manifest-path")
            .arg(manifest)
            .args(["--bin", HELPER, "--features", "helper"])
            .arg("--target-dir")
            .arg(target)
            .args(profile.cargo_args()),
    )?;
    let (helper, rebuilt) = artifacts
        .into_iter()
        .find(|artifact| artifact.is(HELPER, "bin"))
        .and_then(|artifact| Some((artifact.executable?, !artifact.fresh)))
        .with_context(|| format!("cargo build wrote no {HELPER}"))?;
    put_beside(&helper, rebuilt, folder)
}

/// Hard-links `helper` into `folder` as `HELPER`, because a debug helper is
/// about 100 MB, and copies it when the two folders are on different file
/// systems. Cargo replaces the helper's file when it rebuilds it, so the link
/// is made again when the helper was `rebuilt`, and when it is missing.
///
/// # Errors
///
/// Returns why the helper couldn't be put into `folder`.
fn put_beside(helper: &Path, rebuilt: bool, folder: &Path) -> Result<()> {
    let beside = folder.join(HELPER);
    if !rebuilt && beside.is_file() {
        return Ok(());
    }
    std::fs::create_dir_all(folder).with_context(|| folder.display().to_string())?;
    let _ = std::fs::remove_file(&beside);
    std::fs::hard_link(helper, &beside)
        .or_else(|_| std::fs::copy(helper, &beside).map(drop))
        .with_context(|| format!("putting {} at {}", helper.display(), beside.display()))
}
