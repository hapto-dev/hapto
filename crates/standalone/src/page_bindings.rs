//! The page's generated bindings, which the app writes when its command
//! line is `--page-bindings <folder>`: [`FILE`], with the parameter map from
//! the plugin's declarations, the types of its commands and values, and the
//! page's hooks bound to them. `cargo hapto` links no plugin, so it runs the
//! plugin's app to get the bindings from the plugin's own code.

#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::{Context as _, Result};
use hapto_host::Plugin;
use hapto_params::ParamSet;

/// The bindings' file name in the folder. `cargo hapto` reads the same name.
const FILE: &str = "hapto.ts";

/// Returns the bindings of `P`'s page, which [`hapto_host::page_bindings`]
/// writes.
///
/// # Errors
///
/// Returns why `P`'s declarations were refused.
fn bindings<P: Plugin>() -> Result<String> {
    let (set, _) =
        ParamSet::declare::<P::Params>().context("the plugin's parameter declarations")?;
    Ok(hapto_host::page_bindings::<P>(&hapto_bridge::param_map(
        &set,
    )))
}

/// Writes the bindings of `P`'s page into `folder`, which it creates when
/// there is none.
///
/// # Errors
///
/// Returns why `P`'s declarations were refused, or why the file couldn't be
/// written.
pub(crate) fn write<P: Plugin>(folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder).with_context(|| format!("creating {}", folder.display()))?;
    let file = folder.join(FILE);
    std::fs::write(&file, bindings::<P>()?).with_context(|| format!("writing {}", file.display()))
}
