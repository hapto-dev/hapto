//! The Audio Units exporter (AUv2), natively in Rust, on macOS.
//!
//! A plugin crate exports its [`Plugin`] with [`export_au!`](crate::export_au)
//! and builds as a `cdylib`, which goes in a `.component` bundle whose
//! `Info.plist` names the factory. A Mac host loads the component into its
//! own process through AudioToolbox, which calls the factory once for each
//! instance and then calls the instance's selectors.
//!
//! - The component's type follows the plugin. An effect is `aufx`, an effect
//!   that takes MIDI is `aumf`, and an instrument is `aumu`. Its subtype and
//!   manufacturer are the plugin's [`AuCodes`](crate::AuCodes).
//! - Each selector is an `extern "C-unwind"` function with its exact
//!   prototype. The component offers no selector that its type has no use
//!   for, because AudioToolbox and `auval` treat an offered selector as
//!   supported.
//! - The host's MIDI arrives as MIDI 2.0 from a host that sets MIDI 2.0 as its
//!   own protocol, and as MIDI 1.0, which Hapto upgrades as in every other
//!   format, from any other host. `protocol.rs` says which protocol the
//!   component reports, and when. The plugin's MIDI out goes to the host's
//!   output callbacks, and so do MIDI-CI's replies (`midi_out.rs`).
//! - Parameters are in their own units, such as dB or Hz, as Apple's Audio
//!   Units publish theirs. The saved state goes in the class info, beside the
//!   keys that every component's state has.
//! - The plugin is built when the host opens the component, and the thread
//!   that opens it becomes the instance's main thread, as the thread that
//!   initializes a VST3 instance does. The engine refuses a main-thread call
//!   on another thread, but when that thread is the process's main thread,
//!   `Initialize` and `Uninitialize` from another thread run there, as
//!   macOS's out-of-process hosting needs (`main_thread.rs`).
//! - One timer for each instance calls [`Plugin::idle`] about 60 times a
//!   second on that thread's run loop, as the VST3 exporter's does on macOS.
//! - A plugin's editor is offered as a Cocoa view, whose classes are made at
//!   run time.
//!
//! The `unsafe` code is where the exporter meets AudioToolbox, CoreFoundation
//! and the Objective-C runtime, which pass pointers that they own, and each
//! block says why it holds.
//!
//! With the `test-host` feature, `TestHost` drives a plugin through
//! AudioToolbox in a test.

mod buses;
mod data;
mod host;
mod instance;
mod listeners;
mod main_thread;
mod midi;
mod midi_out;
mod params;
mod presets;
mod properties;
mod protocol;
mod record;
mod render;
mod selectors;
mod state;
mod swap;
#[cfg(any(test, feature = "test-host"))]
mod test_host;
#[cfg(test)]
mod tests;
mod view;

use crate::{Category, Plugin};

#[doc(hidden)]
pub use instance::factory;
#[cfg(any(test, feature = "test-host"))]
#[cfg_attr(docsrs, doc(cfg(feature = "test-host")))]
pub use protocol::MidiProtocol;
#[doc(hidden)]
pub use record::{record, record_len};
#[cfg(any(test, feature = "test-host"))]
#[cfg_attr(docsrs, doc(cfg(feature = "test-host")))]
pub use test_host::{
    Handle, HiddenWindow, MidiOut, MidiOutCallback, Output, Refused, TestHost, Told,
};

/// The type code of an effect.
const EFFECT: [u8; 4] = *b"aufx";
/// The type code of an effect that takes MIDI.
const MUSIC_EFFECT: [u8; 4] = *b"aumf";
/// The type code of an instrument.
const INSTRUMENT: [u8; 4] = *b"aumu";

/// Returns the component's type code for `P`: an instrument, an effect that
/// takes MIDI, or a plain effect.
pub(crate) const fn type_code<P: Plugin>() -> [u8; 4] {
    match P::INFO.category {
        Category::Instrument => INSTRUMENT,
        Category::Effect if P::INFO.midi_input => MUSIC_EFFECT,
        Category::Effect => EFFECT,
    }
}

/// Returns whether `P`'s component takes MIDI through the MusicDevice
/// selectors.
pub(crate) const fn takes_midi<P: Plugin>() -> bool {
    !matches!(type_code::<P>(), EFFECT)
}

/// Returns whether `P`'s component is an instrument.
const fn is_instrument<P: Plugin>() -> bool {
    matches!(P::INFO.category, Category::Instrument)
}

/// Returns a four-character code as the number that AudioToolbox uses for
/// it.
pub(crate) const fn code(chars: [u8; 4]) -> u32 {
    u32::from_be_bytes(chars)
}

/// Checks, at compile time, what a host requires of `P`'s component. An
/// effect needs an input bus, because Logic and `auval` refuse an effect
/// without one. Each AU code is four printable ASCII characters, and the
/// manufacturer's has a character that isn't a lower-case letter, because
/// Apple keeps those codes for its own components. `manifest_info!` checks
/// the codes as it reads them, and this checks a `PluginInfo` written by
/// hand.
#[doc(hidden)]
pub const fn check<P: Plugin>() {
    assert!(
        is_instrument::<P>() || buses::has_input::<P>(),
        "an Audio Units effect needs a layout with inputs, because Logic and auval refuse an \
         effect without an input bus"
    );
    let codes = P::INFO.au_codes;
    assert!(
        printable(codes.subtype),
        "the plugin's AU subtype isn't four printable ASCII characters"
    );
    assert!(
        printable(codes.manufacturer),
        "the plugin's AU manufacturer code isn't four printable ASCII characters"
    );
    assert!(
        !lower_case(codes.manufacturer),
        "the plugin's AU manufacturer code is lower-case letters alone, which Apple keeps for \
         its own components, and auval refuses it"
    );
}

/// Returns whether each byte of `code` is a printable ASCII character.
const fn printable(code: [u8; 4]) -> bool {
    let mut index = 0;
    while index < code.len() {
        if !matches!(code[index], b' '..=b'~') {
            return false;
        }
        index += 1;
    }
    true
}

/// Returns whether each byte of `code` is a lower-case ASCII letter.
const fn lower_case(code: [u8; 4]) -> bool {
    let mut index = 0;
    while index < code.len() {
        if !code[index].is_ascii_lowercase() {
            return false;
        }
        index += 1;
    }
    true
}
