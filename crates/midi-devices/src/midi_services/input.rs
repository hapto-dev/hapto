//! One open input, which reads one of an endpoint's devices from the
//! endpoint's connection.

use super::connections;
use super::detect::detect;
use super::endpoints::Place;
use crate::error::OpenError;
use crate::id::{Device, Direction};
use crate::ring::Producer;

/// An input, which reads into its ring while open, and closes when it
/// drops.
#[derive(Debug)]
pub(crate) struct Input {
    /// Where the device was in the service when it opened.
    place: Place,
    /// The input's number on its endpoint's connection.
    reading: u64,
}

impl Input {
    /// Opens `device` to read into `producer`'s ring.
    ///
    /// On an error, the producer comes back.
    pub(crate) fn open(
        device: &Device,
        producer: Producer,
    ) -> Result<Input, (OpenError, Option<Producer>)> {
        let (Ok(detected), Some(place)) = (detect(), super::place(device.id())) else {
            return Err((OpenError::Gone, Some(producer)));
        };
        let reading = connections::attach(detected, &place, producer)?;
        Ok(Input { place, reading })
    }

    /// Returns whether the device left while open. It has if the list no
    /// longer holds it, if its endpoint went and came back, which ended the
    /// connection that it was open on, or if the app's own endpoint that it
    /// reads has gone.
    pub(crate) fn has_left(&self) -> bool {
        !super::holds(Direction::Input, &self.place)
    }

    /// Closes the device and returns its ring's producer.
    pub(crate) fn close(self) -> Option<Producer> {
        connections::detach(&self.place, self.reading)
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        // After a close this finds nothing to take off.
        connections::detach(&self.place, self.reading);
    }
}
