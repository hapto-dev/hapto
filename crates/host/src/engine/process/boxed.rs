//! The processor's moves between the plugin and the box that the engine
//! keeps it in while the plugin is active.
//!
//! The plugin returns the processor by value and takes it back by value, so
//! each move copies the processor on the stack once. Each function here is
//! marked `#[inline(never)]`, so the copy is in that function's own frame,
//! which is freed when the function returns, and the caller's frame holds
//! only the box.

use crate::{Plugin, ProcessSetup};

/// Calls the plugin's `activate` with `setup`, and moves the processor that
/// it returns into a box. Its mark keeps that copy out of `Active::new`'s
/// frame, and out of `Engine::activate`'s if LLVM inlines `Active::new`
/// there.
#[inline(never)]
pub(super) fn build<P: Plugin>(plugin: &mut P, setup: &ProcessSetup) -> Box<P::Processor> {
    Box::new(plugin.activate(setup))
}

/// Hands `processor` back to the plugin's `deactivate`, and then frees its
/// box. Its mark keeps that copy out of the caller's frame, however the
/// caller changes.
#[inline(never)]
#[expect(
    clippy::boxed_local,
    reason = "the caller holds the processor in a box, and taking it unboxed would copy it into the caller's frame"
)]
pub(in crate::engine) fn hand_back<P: Plugin>(plugin: &mut P, processor: Box<P::Processor>) {
    plugin.deactivate(*processor);
}
