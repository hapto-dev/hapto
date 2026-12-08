//! The page's generated types, which the app writes when its command line is
//! `--page-types <folder>`: the parameter map from the plugin's declarations,
//! and the commands' types from the plugin's commands. `cargo hapto` links no
//! plugin, so it runs the plugin's app to get them from the plugin's own
//! code.

#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::{Context as _, Result};
use hapto_host::Plugin;
use hapto_params::ParamSet;

/// Returns `P`'s parameter map for its page.
///
/// # Errors
///
/// Returns why `P`'s declarations were refused.
fn params<P: Plugin>() -> Result<String> {
    let (set, _) =
        ParamSet::declare::<P::Params>().context("the plugin's parameter declarations")?;
    Ok(hapto_bridge::param_map(&set))
}

/// Writes `P`'s types for its page into `folder`, which it creates when
/// there is none: `params.ts`, its parameter map, and `commands.ts`, its
/// commands' types.
///
/// # Errors
///
/// Returns why `P`'s declarations were refused, or why a file couldn't be
/// written.
pub(crate) fn write<P: Plugin>(folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder).with_context(|| format!("creating {}", folder.display()))?;
    for (name, text) in [
        ("params.ts", params::<P>()?),
        ("commands.ts", P::COMMANDS.typescript()),
    ] {
        let file = folder.join(name);
        std::fs::write(&file, text).with_context(|| format!("writing {}", file.display()))?;
    }
    Ok(())
}
