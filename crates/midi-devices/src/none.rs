//! The backend for systems where Hapto reaches no MIDI devices yet, so the
//! list is empty and never changes, and no input or output opens.

use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::endpoint::{EndpointError, EndpointInfo};
use crate::error::OpenError;
use crate::id::Device;
use crate::ring::{Consumer, Producer, Reading};
use crate::{ApiError, MidiApi};

/// A reader that can't exist, because no backend reads a list here.
#[derive(Debug)]
pub(crate) enum Reader {}

impl Reader {
    pub(crate) fn new(_marked: Arc<AtomicBool>) -> Option<Reader> {
        None
    }

    pub(crate) fn with_api(_api: MidiApi, _marked: Arc<AtomicBool>) -> Result<Reader, ApiError> {
        Err(ApiError::NotOnThisSystem)
    }

    pub(crate) fn api(&self) -> MidiApi {
        match *self {}
    }

    pub(crate) fn list(&self) -> Vec<Device> {
        match *self {}
    }

    pub(crate) fn is_watched(&self) -> bool {
        match *self {}
    }
}

/// An input that can't exist, because no device opens here.
#[derive(Debug)]
pub(crate) struct Input(Infallible);

impl Input {
    pub(crate) fn open(
        _device: &Device,
        producer: Producer,
    ) -> Result<Input, (OpenError, Option<Producer>)> {
        Err((OpenError::NoBackend, Some(producer)))
    }

    pub(crate) fn has_left(&self) -> bool {
        match self.0 {}
    }

    pub(crate) fn close(self) -> Option<Producer> {
        match self.0 {}
    }
}

/// An output thread's wake signal, which does nothing because no output
/// opens here.
#[derive(Debug)]
pub(crate) struct Signal;

impl Signal {
    pub(crate) fn new() -> Signal {
        Signal
    }

    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub(crate) fn set(&self) {}
}

/// An endpoint of the app's own that can't exist, because no backend makes
/// one here.
#[derive(Debug)]
pub(crate) struct OwnEndpoint(Infallible);

impl OwnEndpoint {
    pub(crate) fn new(_info: &EndpointInfo) -> Result<OwnEndpoint, EndpointError> {
        Err(EndpointError::NotOnThisSystem)
    }

    pub(crate) fn is_gone(&self) -> bool {
        match self.0 {}
    }

    pub(crate) fn others_devices(&self) -> Vec<Device> {
        match self.0 {}
    }
}

/// An output that can't exist, because no device opens here.
#[derive(Debug)]
pub(crate) struct Output(Infallible);

impl Output {
    pub(crate) fn open(
        _device: &Device,
        consumer: Consumer,
        _reading: Reading,
        _signal: Arc<Signal>,
    ) -> Result<Output, (OpenError, Option<Consumer>)> {
        Err((OpenError::NoBackend, Some(consumer)))
    }

    pub(crate) fn has_left(&self) -> bool {
        match self.0 {}
    }

    pub(crate) fn begin_close(&mut self) {
        match self.0 {}
    }

    pub(crate) fn close(self) -> Option<Consumer> {
        match self.0 {}
    }
}

/// Returns, for each of `devices`, the product instance id of the UMP
/// endpoint that it belongs to, which this backend never knows.
pub(crate) fn endpoint_ids(devices: &[Device]) -> Vec<Option<String>> {
    vec![None; devices.len()]
}

/// Returns `id` as the system lists a product instance id: as it is.
pub(crate) fn listed_id(id: &str) -> String {
    id.to_owned()
}
