//! `cargo hapto check`: checks, for a plugin's CI, that the page's parameter
//! map matches the plugin's declarations, and writes nothing.

use anyhow::{Context as _, Result};

use crate::page_types;
use crate::workspace::Workspace;

/// What `cargo hapto check` was asked to do.
#[derive(Clone, Debug, PartialEq, Eq, clap::Args)]
pub(crate) struct Options {
    /// The plugin crate, by its package name. Without it, the crate is the
    /// one that the folder is in, or the workspace's only one.
    #[arg(short, long, value_name = "CRATE")]
    pub(crate) package: Option<String>,
}

/// Runs `cargo hapto check` with `options`.
///
/// # Errors
///
/// Returns why the check couldn't run, or what is out of date.
pub(crate) fn run(options: &Options) -> Result<()> {
    let (workspace, plugin) = Workspace::find(options.package.as_deref())?;
    let page = plugin.page().with_context(|| {
        format!(
            "{} has no page, so it has no generated types to check",
            plugin.package
        )
    })?;
    page_types::Writer::build(&workspace, &plugin)?.check(&page)?;
    println!("the page's parameter map and command types match the plugin");
    Ok(())
}
