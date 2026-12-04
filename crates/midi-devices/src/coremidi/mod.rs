//! The CoreMIDI backend, which opens a Mac's MIDI devices.
//!
//! CoreMIDI shares each device with every app that connects to it, and it
//! carries MIDI 1.0 and MIDI 2.0 alike. The app has one CoreMIDI client,
//! which `client` makes. Each open input is an input port of that client,
//! connected to the device's source. Each open output is an output port,
//! with a thread that hands the device's destination what the audio thread
//! sends.
//!
//! The `unsafe` calls are into CoreMIDI and the system's clock, and each has
//! a `SAFETY` comment that says why it is sound.

mod client;
mod endpoint;
mod events;
mod input;
mod output;
mod signal;
#[cfg(test)]
mod tests;
mod time;
mod watch;

use endpoint::Endpoint;
pub(crate) use input::Input;
pub(crate) use output::Output;
pub(crate) use signal::Signal;
pub(crate) use watch::Watch;

use crate::id::{Device, DeviceId, Direction, named};

/// Returns every device, inputs first, each in CoreMIDI's order.
pub(crate) fn list() -> Vec<Device> {
    [Direction::Input, Direction::Output]
        .into_iter()
        .flat_map(devices_of)
        .map(|(device, _)| device)
        .collect()
}

/// Returns the endpoint that `id` names in `direction` now.
fn find(direction: Direction, id: &DeviceId) -> Option<Endpoint> {
    devices_of(direction)
        .into_iter()
        .find(|(device, _)| device.id() == id)
        .map(|(_, endpoint)| endpoint)
}

/// Returns the devices of `direction`, each with its endpoint.
fn devices_of(direction: Direction) -> Vec<(Device, Endpoint)> {
    // The app's client is made before the list is read, in case CoreMIDI
    // ties its notifications to the thread of the process's first call of
    // any kind, not only of its first client's.
    let _ = client::get();
    let endpoints = Endpoint::listed(direction);
    let entries = endpoints
        .iter()
        .map(|endpoint| (endpoint.name(), endpoint.key()))
        .collect();
    named(direction, entries)
        .into_iter()
        .zip(endpoints)
        .collect()
}
