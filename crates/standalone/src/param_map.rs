//! The page's parameter map, which the app writes when its command line is
//! `--param-map <file>`. `cargo hapto` links no plugin, so it runs the
//! plugin's app to get the map from the plugin's own declarations.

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
fn text<P: Plugin>() -> Result<String> {
    let (set, _) =
        ParamSet::declare::<P::Params>().context("the plugin's parameter declarations")?;
    Ok(hapto_bridge::param_map(&set))
}

/// Writes `P`'s parameter map for its page to `file`.
///
/// # Errors
///
/// Returns why `P`'s declarations were refused, or why `file` couldn't be
/// written.
pub(crate) fn write<P: Plugin>(file: &Path) -> Result<()> {
    std::fs::write(file, text::<P>()?).with_context(|| format!("writing {}", file.display()))
}
