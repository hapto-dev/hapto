//! The backend on Windows, which reads the list through one of two APIs, as
//! [`Devices::new`](crate::Devices::new) describes, and opens devices through
//! WinMM.
//!
//! Open: inputs and outputs open through WinMM alone, so a device that
//! Windows MIDI Services lists doesn't open yet, and a new list reads through
//! WinMM until it does.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::id::Device;
pub(crate) use crate::winmm::{Input, Output, Signal};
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
