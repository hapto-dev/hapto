//! A Windows bundle with a module for each of several processors, which
//! `--arch` names.
//!
//! A VST3 bundle keeps each processor's module in a folder of its own, so one
//! bundle serves every PC. On an Arm PC, how the host is built decides which
//! modules it can load. A host built as Arm64 loads the Arm64 module alone. A
//! host built as Arm64EC, or for x86-64, which Windows emulates, can load the
//! Arm64EC and the x86-64 module.

#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::{Result, anyhow, ensure};

use super::format::{Arch, Format};
use super::layout::Layout;
use super::{Bundles, Profile, Purpose, Site, cargo_build, module_of, targets};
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
    /// plugins, as Cubase does.
    #[value(name = "arm64ec")]
    Arm64Ec,
    /// Arm64, for a host on an Arm PC that is built as Arm64 and not as
    /// Arm64EC.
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

    /// Returns the processor as a built module's file tells it.
    fn arch(self) -> Arch {
        match self {
            Processor::X64 => Arch::X86_64,
            Processor::Arm64Ec => Arch::Arm64Ec,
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
/// built as either, and neither loads the other's module.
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
            "without --arch, a build on an Arm PC makes an Arm64 and an Arm64EC module"
        }
        Purpose::Author(_) => "--arch names each processor that the bundle holds a module for",
        Purpose::Validation => {
            "pluginval is an x64 program, so on an Arm PC it checks the plugin's x64 module"
        }
    };
    let targets: Vec<&'static str> = chosen.iter().map(|p| p.target()).collect();
    targets::check(workspace, &targets, why)?;
    if matches!(purpose, Purpose::Validation) {
        println!("{why}");
    }
    Ok(chosen)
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
    let mut modules = Vec::new();
    for processor in processors {
        let target = processor.target();
        let mut cargo = cargo_build(workspace, plugin, profile);
        let artifacts = tool::build(cargo.args(["--target", target])).map_err(|error| {
            // Without the tools, rustc runs whatever `link.exe` the PATH
            // holds, such as Git's, whose error doesn't say what is missing.
            let hint = info::missing_build_tools(processor.rust_name())
                .map_or_else(String::new, |fix| format!(". {fix}"));
            anyhow!("the module for {target}: {error:#}{hint}")
        })?;
        let module = module_of(&artifacts, plugin)?;
        let (_, arch) = Format::read_file(&module)?;
        ensure!(
            arch == processor.arch(),
            "the module for {target}, {}, is built for another processor",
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
