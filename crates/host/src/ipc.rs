//! What passes between a plugin's commands and its page beside a call's
//! arguments and result, as in Tauri's `ipc` module: [`Channel`], through
//! which a command streams messages to the page that called it, and
//! [`SendError`], why a channel sent nothing. [`Reply`] is the editor's side,
//! which takes a call's result and its channels' messages.

pub use crate::commands::{Channel, Reply, SendError};
