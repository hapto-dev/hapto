//! The CoreMIDI backend, which opens a Mac's MIDI devices.
//!
//! CoreMIDI shares each device with every app that connects to it, and it
//! carries MIDI 1.0 and MIDI 2.0 alike. The app has one CoreMIDI client,
//! which `client` makes. Each open input is an input port of that client,
//! connected to the device's source. Each open output is an output port,
//! with a thread that hands the device's destination what the audio thread
//! sends.
//!
//! The app's own endpoints, which `own` makes, are UMP endpoints of
//! CoreMIDI's on macOS 15 and later, which the list leaves out.
//!
//! The `unsafe` calls are into CoreMIDI, its Objective-C classes and the
//! system's clock, and each has a `SAFETY` comment that says why it is
//! sound.

mod client;
mod endpoint;
mod events;
mod input;
mod output;
mod own;
mod signal;
#[cfg(test)]
mod tests;
mod time;
mod watch;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use endpoint::Endpoint;
pub(crate) use input::Input;
pub(crate) use output::Output;
pub(crate) use own::Endpoint as OwnEndpoint;
pub(crate) use signal::Signal;
use watch::Watch;

use crate::id::{Device, DeviceId, Direction, named};
use crate::{ApiError, MidiApi};

/// CoreMIDI's list, and the watch that marks it when it may have changed.
#[derive(Debug)]
pub(crate) struct Reader {
    /// Marks the list at each of CoreMIDI's change notifications, or `None`
    /// if the app has no client.
    watch: Option<Watch>,
}

impl Reader {
    pub(crate) fn new(marked: Arc<AtomicBool>) -> Option<Reader> {
        Some(Reader {
            watch: Watch::new(marked),
        })
    }

    pub(crate) fn with_api(api: MidiApi, marked: Arc<AtomicBool>) -> Result<Reader, ApiError> {
        match api {
            MidiApi::CoreMidi => Ok(Reader {
                watch: Watch::new(marked),
            }),
            _ => Err(ApiError::NotOnThisSystem),
        }
    }

    pub(crate) fn api(&self) -> MidiApi {
        MidiApi::CoreMidi
    }

    pub(crate) fn list(&self) -> Vec<Device> {
        list()
    }

    pub(crate) fn is_watched(&self) -> bool {
        self.watch.is_some()
    }
}

/// Returns every device, inputs first, each in CoreMIDI's order.
pub(crate) fn list() -> Vec<Device> {
    [Direction::Input, Direction::Output]
        .into_iter()
        .flat_map(devices_of)
        .map(|(device, _)| device)
        .collect()
}

/// Returns the endpoint that `id` names in `direction` now, as the app's
/// list numbers its devices, without the app's own endpoints, or else as
/// another app's list numbers them, own endpoints' sources and destinations
/// included, which only a test opens as another app would.
///
/// The app's list comes first, because a device's id numbers it among the
/// devices of its key, and the app's own endpoint may have the key of
/// another app's device, as a second copy of the app's does.
fn find(direction: Direction, id: &DeviceId) -> Option<Endpoint> {
    let numbered = |devices: Vec<(Device, Endpoint)>| {
        devices
            .into_iter()
            .find(|(device, _)| device.id() == id)
            .map(|(_, endpoint)| endpoint)
    };
    numbered(devices_of(direction)).or_else(|| numbered(listed_with(direction, |_| true)))
}

/// Returns the devices of `direction`, each with its entity and its
/// endpoint, without the app's own endpoints.
fn devices_of(direction: Direction) -> Vec<(Device, Endpoint)> {
    listed_with(direction, |endpoint| !own::holds(endpoint))
}

/// Returns the devices of `direction` whose endpoints `keeps` accepts, each
/// with its endpoint.
fn listed_with(direction: Direction, keeps: impl Fn(Endpoint) -> bool) -> Vec<(Device, Endpoint)> {
    // The app's client is made before the list is read, in case CoreMIDI
    // ties its notifications to the thread of the process's first call of
    // any kind, not only of its first client's.
    let _ = client::get();
    let endpoints = Endpoint::listed(direction)
        .into_iter()
        .filter(|shown| keeps(shown.endpoint))
        .map(|shown| {
            let key = shown.endpoint.key(shown.id, &shown.name);
            (shown.name, key, shown.endpoint)
        });
    named(direction, endpoints)
        .into_iter()
        .map(|(device, endpoint)| (device.with_entity(endpoint.entity(direction)), endpoint))
        .collect()
}

/// Returns the devices, in both directions, of the endpoints that `is`
/// accepts, as another app's list holds and numbers them, own endpoints
/// included.
fn others_devices(is: impl Fn(Endpoint) -> bool) -> Vec<Device> {
    [Direction::Input, Direction::Output]
        .into_iter()
        .flat_map(|direction| listed_with(direction, |_| true))
        .filter(|(_, endpoint)| is(*endpoint))
        .map(|(device, _)| device)
        .collect()
}

/// Returns, for each of `devices`, the product instance id of the UMP
/// endpoint whose source or destination it is: the tag that an app's own
/// endpoint made with hapto puts on its sides, which another process reads
/// at once, or else what CoreMIDI's list of UMP endpoints says.
pub(crate) fn endpoint_ids(devices: &[Device]) -> Vec<Option<String>> {
    let listed = own::listed_endpoints();
    devices
        .iter()
        .map(|device| {
            let side = find(device.direction(), device.id())?;
            side.product_instance_id().or_else(|| {
                listed
                    .iter()
                    .find(|endpoint| endpoint.source == side.0 || endpoint.destination == side.0)
                    .map(|endpoint| endpoint.product_instance_id.clone())
            })
        })
        .collect()
}

/// Returns `id` as CoreMIDI lists a product instance id: as it is.
pub(crate) fn listed_id(id: &str) -> String {
    id.to_owned()
}
