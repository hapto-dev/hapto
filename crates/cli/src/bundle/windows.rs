//! A Windows bundle with a module for each of several processors, which
//! `--arch` names.
//!
//! A VST3 bundle keeps each processor's module in a folder of its own, so one
//! bundle serves every PC. On an Arm PC, the host's own build decides which
//! module it loads. A host built as Arm64EC loads the Arm64EC module, or the
//! x86-64 one when there is none, a host that is all Arm code loads the Arm64
//! one, and an x86-64 host, which Windows emulates, loads the x86-64 one.

#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::{Result, anyhow};

use super::format::Format;
use super::layout::Layout;
use super::{Bundles, Profile, Site, cargo_build, module_of, targets};
use crate::workspace::{Plugin, Workspace};
use crate::{info, tool};

/// A processor that `--arch` names, by the name that Windows' own tools give
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Processor {
    /// x86-64, for Intel and AMD PCs, and for a host that Windows emulates on
    /// an Arm PC.
    X64,
    /// Arm64EC, Arm code for a host on an Arm PC that loads x86-64 plugins
    /// too, as Cubase does.
    #[value(name = "arm64ec")]
    Arm64Ec,
    /// 64-bit Arm, for a host on an Arm PC that is all Arm code.
    Arm64,
}

impl Processor {
    /// The processors that need Visual Studio's C++ build tools for Arm.
    pub(crate) const ARM: [Processor; 2] = [Processor::Arm64, Processor::Arm64Ec];

    /// Returns the Rust target that builds for it.
    fn target(self) -> &'static str {
        match self {
            Processor::X64 => "x86_64-pc-windows-msvc",
            Processor::Arm64Ec => "arm64ec-pc-windows-msvc",
            Processor::Arm64 => "aarch64-pc-windows-msvc",
        }
    }

    /// Returns the processor's name in its Rust target.
    pub(crate) fn rust_name(self) -> &'static str {
        match self {
            Processor::X64 => "x86_64",
            Processor::Arm64Ec => "arm64ec",
            Processor::Arm64 => "aarch64",
        }
    }
}

/// Returns the processors that a run builds the module for, once each: the
/// ones that `named`, the command line's, holds, or with none there, Arm64
/// and Arm64EC when `host`, the target that rustc builds for by default, is
/// Arm's.
///
/// An Arm PC gets both because its hosts are of both kinds, and neither kind
/// loads the other's module. Elsewhere there are none, and the build is for
/// the target that Cargo is set to.
fn chosen(named: &[Processor], host: &str) -> Vec<Processor> {
    if named.is_empty() && host.starts_with("aarch64-") {
        return Processor::ARM.to_vec();
    }
    let mut chosen = Vec::new();
    for &processor in named {
        if !chosen.contains(&processor) {
            chosen.push(processor);
        }
    }
    chosen
}

/// Returns the [`chosen`] processors of a run in `workspace` whose command
/// line names `named`, once Rust's standard library is installed for each.
///
/// # Errors
///
/// Returns why rustc couldn't be asked for its target, or which targets lack
/// the library.
pub(super) fn processors(workspace: &Workspace, named: &[Processor]) -> Result<Vec<Processor>> {
    let host = tool::output(
        tool::rustc()
            .args(["--print", "host-tuple"])
            .current_dir(&workspace.root),
        "rustc --print host-tuple",
    )?;
    let chosen = chosen(named, host.trim());
    if !chosen.is_empty() {
        let targets: Vec<&'static str> = chosen.iter().map(|p| p.target()).collect();
        let why = if named.is_empty() {
            "on an Arm PC, a bundle holds a module for each kind of host there, and --arch \
             arm64 builds the one that this Rust builds for by default"
        } else {
            "the bundle's module is built for each processor asked for"
        };
        targets::check(workspace, &targets, why)?;
    }
    Ok(chosen)
}

/// Returns the Rust targets of [`Processor::ARM`] whose standard library is
/// missing from `sysroot`, rustc's sysroot, as `is_dir` finds its folders.
pub(crate) fn missing_arm_targets(
    sysroot: &Path,
    is_dir: impl Fn(&Path) -> bool,
) -> Vec<&'static str> {
    targets::missing(&Processor::ARM.map(Processor::target), sysroot, is_dir)
}

/// Builds `plugin`'s module in `profile` for each of `processors`, and lays
/// out at `site` one VST3 bundle that holds them all.
///
/// # Errors
///
/// Returns the build that failed, with what to install when Visual Studio's
/// build tools for its processor are missing, or why the bundle couldn't be
/// laid out.
pub(super) fn build(
    workspace: &Workspace,
    plugin: &Plugin,
    profile: Profile,
    site: &Site,
    processors: &[Processor],
) -> Result<Bundles> {
    let mut modules = Vec::new();
    for processor in processors {
        let target = processor.target();
        let mut cargo = cargo_build(workspace, plugin, profile);
        let artifacts = tool::build(cargo.args(["--target", target])).map_err(|error| {
            // Without the tools, rustc runs whatever `link.exe` the PATH
            // holds, such as Git's, whose error names neither.
            let hint = info::missing_build_tools(processor.rust_name())
                .map_or_else(String::new, |fix| format!(". {fix}"));
            anyhow!("the module for {target}: {error:#}{hint}")
        })?;
        let module = module_of(&artifacts, plugin)?;
        let (_, arch) = Format::read_file(&module)?;
        modules.push((module, arch));
    }
    let vst3 = site.lay_out(Layout::of(Format::Pe), &modules, |_| Ok(()))?;
    Ok(Bundles {
        vst3: Some(vst3),
        component: None,
        stale: None,
    })
}
