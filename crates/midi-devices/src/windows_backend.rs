//! The backend on Windows, which reads the list through one of two APIs, as
//! [`Devices::new`](crate::Devices::new) describes, and opens each input
//! through the API whose list holds it.
//!
//! Open: outputs open through WinMM alone, so an output that Windows MIDI
//! Services lists doesn't open yet, and a new list reads through WinMM until
//! it does.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::error::OpenError;
use crate::id::Device;
use crate::ring::Producer;
pub(crate) use crate::winmm::{Output, Signal};
use crate::{ApiError, MidiApi, midi_services, winmm};

/// The system's list, read through one of Windows' two APIs.
#[derive(Debug)]
pub(crate) enum Reader {
    Winmm(winmm::Reader),
    MidiServices(midi_services::Reader),
}

impl Reader {
    pub(crate) fn new(marked: Arc<AtomicBool>) -> Option<Reader> {
        Some(Reader::Winmm(winmm::Reader::new(marked)))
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

    pub(crate) fn list(&self) -> Vec<Device> {
        match self {
            Reader::Winmm(reader) => reader.list(),
            Reader::MidiServices(reader) => reader.list(),
        }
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
            winmm::Input::open(device, producer).map(Input::Winmm)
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
