//! The stand-in for `pipewire.rs` in a build without PipeWire, which is any
//! build for a system other than Linux, or without the `pipewire` feature.

use anyhow::{Result, bail};

use super::Backend;

/// Returns an error, because this build has no PipeWire.
///
/// # Errors
///
/// Always.
pub(super) fn connect(_name: &'static str, _id: &'static str) -> Result<Box<dyn Backend>> {
    bail!("this build has no PipeWire, which needs Linux and hapto-standalone's pipewire feature")
}
