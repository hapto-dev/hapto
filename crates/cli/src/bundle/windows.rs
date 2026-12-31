//! A Windows bundle with a module for each of several processors, which
//! `--arch` names.
//!
//! A VST3 bundle keeps each processor's module in a folder of its own, so one
//! bundle serves every PC. On an Arm PC, how the host is built decides which
//! modules it can load. A host built as Arm64 can load the Arm64 and the
//! Arm64X module. A host built as Arm64EC, or for x86-64, which Windows
//! emulates, can load the Arm64X and the x86-64 one.
//!
//! The module for an Arm64EC host is Arm64X (`arm64x.rs`) and never Arm64EC,
//! because some hosts load every module in the bundle, whatever its folder. An
//! x86-64 PC refuses an Arm64X module, but loads an Arm64EC one, which crashes
//! the host.

mod arm64x;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use anyhow::{Result, anyhow, ensure};

use self::arm64x::Arm64X;
use super::format::{Arch, Format};
use super::layout::Layout;
use super::{Bundles, Profile, Purpose, Site, cargo_build, module_of, targets};
use crate::tool::Artifact;
use crate::workspace::{Plugin, Workspace};
use crate::{info, tool};

/// A processor that `--arch` names, by the name that Windows' own tools give
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Processor {
    /// x86-64, for Intel and AMD PCs, and for a host that Windows emulates on
    /// an Arm PC.
    X64,
    /// Arm64EC, Arm code for a host on an Arm PC that also loads x86-64
    /// plugins, as Cubase does. The module is Arm64X, which holds that code
    /// and which an x86-64 PC refuses to load.
    #[value(name = "arm64ec")]
    Arm64Ec,
    /// Arm64, for a host on an Arm PC that is built as Arm64 and not as
    /// Arm64EC.
    Arm64,
}

impl Processor {
    /// The processors that need Visual Studio's C++ build tools for Arm.
    pub(crate) const ARM: [Processor; 2] = [Processor::Arm64, Processor::Arm64Ec];

    /// Returns the Rust target that builds for a host of its kind.
    fn target(self) -> &'static str {
        match self {
            Processor::X64 => "x86_64-pc-windows-msvc",
            Processor::Arm64Ec => "arm64ec-pc-windows-msvc",
            Processor::Arm64 => "aarch64-pc-windows-msvc",
        }
    }

    /// Returns the Rust targets that its module is built from.
    fn targets(self) -> &'static [&'static str] {
        match self {
            Processor::X64 => &["x86_64-pc-windows-msvc"],
            Processor::Arm64Ec => &["aarch64-pc-windows-msvc", "arm64ec-pc-windows-msvc"],
            Processor::Arm64 => &["aarch64-pc-windows-msvc"],
        }
    }

    /// Returns the processor as a built module's file tells it.
    fn arch(self) -> Arch {
        match self {
            Processor::X64 => Arch::X86_64,
            Processor::Arm64Ec => Arch::Arm64X,
            Processor::Arm64 => Arch::Aarch64,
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

/// Returns the processors that a run for `purpose` builds the module for, once
/// each, or none when the build is for the target that Cargo is set to.
/// `on_arm` returns whether this is an Arm PC.
///
/// Without `--arch`, an Arm PC gets Arm64 and Arm64EC, because its hosts are
/// built as either, and each looks for its module in a folder of its own.
fn chosen(purpose: Purpose<'_>, on_arm: impl FnOnce() -> bool) -> Vec<Processor> {
    let named = match purpose {
        Purpose::Author(named) if !named.is_empty() => named,
        _ if !on_arm() => &[],
        Purpose::Author(_) => &Processor::ARM,
        // pluginval's release for Windows is an x86-64 program, which can't
        // load an Arm64 module.
        Purpose::Validation => &[Processor::X64],
    };
    let mut chosen = Vec::new();
    for &processor in named {
        if !chosen.contains(&processor) {
            chosen.push(processor);
        }
    }
    chosen
}

/// Returns the [`chosen`] processors of a run for `purpose` in `workspace`,
/// once Rust's standard library is installed for each.
///
/// # Errors
///
/// Returns which targets lack the library.
pub(super) fn processors(workspace: &Workspace, purpose: Purpose<'_>) -> Result<Vec<Processor>> {
    let chosen = chosen(purpose, || is_arm_pc(workspace));
    if chosen.is_empty() {
        return Ok(chosen);
    }
    let why = match purpose {
        Purpose::Author([]) => {
            "without --arch, a build on an Arm PC makes an Arm64 and an Arm64X module"
        }
        Purpose::Author(_) => "--arch names each processor that the bundle holds a module for",
        Purpose::Validation => {
            "pluginval is an x64 program, so on an Arm PC it checks the plugin's x64 module"
        }
    };
    targets::check(workspace, &targets_of(&chosen), why)?;
    if matches!(purpose, Purpose::Validation) {
        println!("{why}");
    }
    Ok(chosen)
}

/// Returns the Rust targets that the modules for `processors` are built from,
/// once each.
fn targets_of(processors: &[Processor]) -> Vec<&'static str> {
    let mut targets = Vec::new();
    for &target in processors.iter().flat_map(|p| p.targets()) {
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    targets
}

/// Returns whether the Rust that builds in `workspace` builds for Arm by
/// default, as it does on an Arm PC.
///
/// Cargo can find a rustc that this command can't, through a setting of its
/// own. Such a build goes on for the target that Cargo is set to, as it would
/// on an x86-64 PC.
fn is_arm_pc(workspace: &Workspace) -> bool {
    tool::output(
        tool::rustc()
            .args(["--print", "host-tuple"])
            .current_dir(&workspace.root),
        "rustc --print host-tuple",
    )
    .is_ok_and(|host| host.starts_with("aarch64-"))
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
/// build tools for its processor are missing, or that a module isn't for the
/// processor that it was built for, or why the bundle couldn't be laid out.
pub(super) fn build(
    workspace: &Workspace,
    plugin: &Plugin,
    profile: Profile,
    site: &Site,
    processors: &[Processor],
) -> Result<Bundles> {
    // An Arm64X module is linked from an Arm64 build, which makes the Arm64
    // module too.
    let arm = processors
        .contains(&Processor::Arm64Ec)
        .then(|| Arm64X::build(workspace, plugin, profile))
        .transpose()?;
    let mut modules = Vec::new();
    for &processor in processors {
        let module = match (processor, &arm) {
            (Processor::Arm64Ec, Some(arm)) => arm.arm64x.clone(),
            (Processor::Arm64, Some(arm)) => arm.arm64.clone(),
            _ => {
                let mut cargo = cargo_build(workspace, plugin, profile);
                module_of(&run(&mut cargo, processor, &[])?, plugin)?
            }
        };
        let (_, arch) = Format::read_file(&module)?;
        ensure!(
            arch == processor.arch(),
            "the module for {}, {}, is built for another processor",
            processor.target(),
            module.display()
        );
        modules.push((module, arch));
    }
    let vst3 = site.lay_out(Layout::of(Format::Pe), &modules, |_| Ok(()))?;
    Ok(Bundles {
        vst3: Some(vst3),
        component: None,
        stale: None,
    })
}

/// Runs `cargo`, a build of the plugin's library, for `processor`'s target,
/// with `rustc_args` for its rustc, and returns the artifacts it made.
///
/// # Errors
///
/// Returns that the build failed, with what to install when Visual Studio's
/// build tools for the processor are missing.
fn run(
    cargo: &mut Command,
    processor: Processor,
    rustc_args: &[OsString],
) -> Result<Vec<Artifact>> {
    let target = processor.target();
    tool::build_with(cargo.args(["--target", target]), rustc_args).map_err(|error| {
        // Without the tools, rustc runs whatever `link.exe` the PATH holds,
        // such as Git's, whose error doesn't say what is missing.
        let hint = info::missing_build_tools(processor.rust_name())
            .map_or_else(String::new, |fix| format!(". {fix}"));
        anyhow!("the module for {target}: {error:#}{hint}")
    })
}
