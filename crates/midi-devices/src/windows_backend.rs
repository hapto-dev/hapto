//! The backend on Windows, which reads the list through one of two APIs, as
//! [`Devices::new`](crate::Devices::new) describes, and opens each device
//! through the API whose list gave it, which its id says. Only Windows MIDI
//! Services makes the app's own endpoint, and both lists leave it out.

#[allow(
    unsafe_code,
    reason = "a system boundary: every block says why it holds"
)]
mod signal;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub(crate) use signal::{EventHandle, Signal, Timer, in_its_priority_class, raise_priority};

pub(crate) use crate::midi_services::own::Endpoint as OwnEndpoint;

use crate::error::OpenError;
use crate::id::Device;
use crate::ring::{Consumer, Producer, Reading};
use crate::{ApiError, MidiApi, midi_services, winmm};

/// The system's list, read through one of Windows' two APIs.
#[derive(Debug)]
pub(crate) enum Reader {
    Winmm(winmm::Reader),
    MidiServices(midi_services::Reader),
}

impl Reader {
    pub(crate) fn new(marked: Arc<AtomicBool>) -> Option<Reader> {
        let reader = match midi_services::Reader::for_any_api(Arc::clone(&marked)) {
            Some(reader) => Reader::MidiServices(reader),
            None => Reader::Winmm(winmm::Reader::new(marked)),
        };
        Some(reader)
    }

    pub(crate) fn with_api(api: MidiApi, marked: Arc<AtomicBool>) -> Result<Reader, ApiError> {
        match api {
            MidiApi::Winmm => Ok(Reader::Winmm(winmm::Reader::new(marked))),
            MidiApi::WindowsMidiServices => {
                midi_services::Reader::new(marked).map(Reader::MidiServices)
            }
            MidiApi::Alsa | MidiApi::CoreMidi => Err(ApiError::NotOnThisSystem),
        }
    }

    pub(crate) fn api(&self) -> MidiApi {
        match self {
            Reader::Winmm(_) => MidiApi::Winmm,
            Reader::MidiServices(_) => MidiApi::WindowsMidiServices,
        }
    }

    /// Returns the list, without the client side of the app's own endpoints,
    /// which the service lists to every app and makes MIDI 1.0 ports for, so
    /// that the app never reads back what it sends there.
    pub(crate) fn list(&self) -> Vec<Device> {
        let mut list = match self {
            Reader::Winmm(reader) => reader.list(),
            Reader::MidiServices(reader) => reader.list(),
        };
        list.retain(|device| !midi_services::own::lists(device));
        list
    }

    pub(crate) fn is_watched(&self) -> bool {
        match self {
            Reader::Winmm(reader) => reader.is_watched(),
            Reader::MidiServices(reader) => reader.is_watched(),
        }
    }
}

/// An open input, through the API whose list holds its device.
#[derive(Debug)]
pub(crate) enum Input {
    Winmm(winmm::Input),
    MidiServices(midi_services::Input),
}

impl Input {
    pub(crate) fn open(
        device: &Device,
        producer: Producer,
    ) -> Result<Input, (OpenError, Option<Producer>)> {
        if midi_services::gave(device) {
            midi_services::Input::open(device, producer).map(Input::MidiServices)
        } else {
            in_its_priority_class(|| winmm::Input::open(device, producer)).map(Input::Winmm)
        }
    }

    pub(crate) fn has_left(&self) -> bool {
        match self {
            Input::Winmm(input) => input.has_left(),
            Input::MidiServices(input) => input.has_left(),
        }
    }

    pub(crate) fn close(self) -> Option<Producer> {
        match self {
            Input::Winmm(input) => input.close(),
            Input::MidiServices(input) => input.close(),
        }
    }
}

/// An open output, through the API whose list gave its device.
#[derive(Debug)]
pub(crate) enum Output {
    Winmm(winmm::Output),
    MidiServices(midi_services::Output),
}

impl Output {
    pub(crate) fn open(
        device: &Device,
        consumer: Consumer,
        reading: Reading,
        signal: Arc<Signal>,
    ) -> Result<Output, (OpenError, Option<Consumer>)> {
        if midi_services::gave(device) {
            midi_services::Output::open(device, consumer, reading, signal).map(Output::MidiServices)
        } else {
            winmm::Output::open(device, consumer, reading, signal).map(Output::Winmm)
        }
    }

    pub(crate) fn has_left(&self) -> bool {
        match self {
            Output::Winmm(output) => output.has_left(),
            Output::MidiServices(output) => output.has_left(),
        }
    }

    pub(crate) fn begin_close(&mut self) {
        match self {
            Output::Winmm(output) => output.begin_close(),
            Output::MidiServices(output) => output.begin_close(),
        }
    }

    pub(crate) fn close(self) -> Option<Consumer> {
        match self {
            Output::Winmm(output) => output.close(),
            Output::MidiServices(output) => output.close(),
        }
    }
}

/// Returns, for each of `devices`, the product instance id that its id holds
/// as Windows MIDI Services keeps it, for a virtual device's client side
/// and its WinMM ports.
pub(crate) fn endpoint_ids(devices: &[Device]) -> Vec<Option<String>> {
    devices
        .iter()
        .map(crate::midi_services::own::listed_product_instance_id)
        .collect()
}

/// Returns `id` as Windows MIDI Services keeps a product instance id.
pub(crate) fn listed_id(id: &str) -> String {
    crate::midi_services::own::kept_id(id)
}
