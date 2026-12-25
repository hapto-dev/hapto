//! What one run of `cargo hapto build` lays out: every output that the crate
//! declares, or the ones that `--format` narrows the run to, and the runs
//! that are refused because they name an output that the crate has none of,
//! or a processor for an output that takes none.

#[cfg(test)]
mod tests;

use anyhow::{Result, bail};

use super::Bundles;
use super::format::Format;
use super::layout::Folder;
use super::windows::Processor;
use crate::workspace::Plugin;

/// One of the things that `cargo hapto build` lays out, as `--format` names
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Output {
    /// The VST3 bundle.
    Vst3,
    /// The Audio Units component, on macOS, of a crate that exports one.
    Au,
    /// The standalone app, of a crate whose manifest has
    /// `standalone = true`.
    Standalone,
}

/// What a run does with the plugin's standalone app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AppStep {
    /// Builds the app and lays it out, because the manifest says that it
    /// ships.
    LayOut,
    /// Removes the app that an earlier build laid out, because the manifest
    /// ships none.
    Remove,
    /// Leaves the app as it is, because the run is narrowed to other
    /// outputs.
    Leave,
}

/// What one run lays out, of what the plugin has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Plan {
    /// The VST3 bundle.
    pub(super) vst3: bool,
    /// On macOS, the Audio Units component's bundle when the module exports
    /// one, and else the removal of the one that an earlier build laid out.
    pub(super) component: bool,
    /// The standalone app.
    pub(super) app: AppStep,
}

impl Plan {
    /// Returns the plan of a run narrowed to `only`, which is every output
    /// when `only` names none, for a plugin whose manifest says whether its
    /// app ships, `ships_standalone`.
    pub(super) fn of(only: &[Output], ships_standalone: bool) -> Plan {
        let wants = |output| only.is_empty() || only.contains(&output);
        Plan {
            vst3: wants(Output::Vst3),
            component: wants(Output::Au),
            app: match (wants(Output::Standalone), ships_standalone) {
                (true, true) => AppStep::LayOut,
                (true, false) => AppStep::Remove,
                (false, _) => AppStep::Leave,
            },
        }
    }

    /// Whether the run builds the plugin's module, which the VST3 bundle and
    /// the component both hold.
    pub(super) fn module(self) -> bool {
        self.vst3 || self.component
    }
}

/// Refuses an output that `only` names and that `plugin` doesn't declare, or
/// that no system with modules of `format` has, before anything is built.
///
/// # Errors
///
/// Says which output there is none of.
pub(super) fn refuse_undeclared(only: &[Output], plugin: &Plugin, format: Format) -> Result<()> {
    if only.contains(&Output::Standalone) && !plugin.ships_standalone {
        bail!(
            "{} doesn't ship its standalone app, so --format standalone has nothing to lay \
             out. `standalone = true` in its [package.metadata.hapto] ships the app",
            plugin.package
        );
    }
    if only.contains(&Output::Au) && format != Format::MachO {
        bail!(
            "--format au has nothing to lay out here: an Audio Units component is built on macOS"
        );
    }
    Ok(())
}

/// Refuses an install for a run narrowed by `only` to the app alone, before
/// anything is built, because an install copies the plugin's bundles and
/// such a run lays out none.
///
/// # Errors
///
/// Says that the run has nothing to install.
pub(super) fn refuse_install_of_the_app_alone(
    only: &[Output],
    install: Option<Folder>,
) -> Result<()> {
    if install.is_some() && app_alone(only) {
        bail!(
            "an install copies the plugin's bundles into the folders that hosts scan, and a \
             run narrowed to --format standalone lays out none"
        );
    }
    Ok(())
}

/// Refuses the processors that `--arch` names, `arch`, on a system whose
/// modules aren't Windows', or for a run narrowed by `only` to the app alone,
/// before anything is built.
///
/// # Errors
///
/// Says what the run builds for instead.
pub(super) fn refuse_arch(arch: &[Processor], only: &[Output], format: Format) -> Result<()> {
    if arch.is_empty() {
        return Ok(());
    }
    match format {
        Format::Pe => {}
        Format::MachO => bail!(
            "--arch picks the processors of a Windows bundle. A macOS module is always for both \
             Apple silicon and Intel Macs"
        ),
        Format::Elf => bail!(
            "--arch picks the processors of a Windows bundle. Here the module is for this \
             computer's processor"
        ),
    }
    if app_alone(only) {
        bail!(
            "--arch picks the processors of the VST3 bundle, and a run narrowed to --format \
             standalone lays out none. The app is for this PC's processor"
        );
    }
    Ok(())
}

/// Whether `only` narrows a run to the standalone app alone.
fn app_alone(only: &[Output]) -> bool {
    !only.is_empty() && only.iter().all(|&output| output == Output::Standalone)
}

/// Refuses a run that `only` narrows to the Audio Units component when
/// `bundles`, which the run laid out, hold none. Only the built module says
/// whether it exports an Audio Unit, so this check follows the build.
///
/// # Errors
///
/// Says that `plugin`'s module exports no Audio Unit, and what exports one.
pub(super) fn refuse_no_component(
    only: &[Output],
    bundles: &Bundles,
    plugin: &Plugin,
) -> Result<()> {
    if only.contains(&Output::Au) && bundles.component.is_none() {
        bail!(
            "{}'s module exports no Audio Unit, so --format au has nothing to lay out. The \
             crate's `au` feature exports one, and a new crate has it on by default",
            plugin.package
        );
    }
    Ok(())
}
