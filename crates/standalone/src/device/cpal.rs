//! The app's audio output through one of cpal's hosts. cpal's default host
//! is WASAPI on Windows and ALSA on Linux.

use std::any::Any;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{DeviceId, HostId};

use super::{Backend, BackendOutput, Heard, OutputId, Play};

/// Returns the id of the host that is available on the system and that is
/// named `audio`, in any case.
pub(super) fn host_named(audio: &str) -> Option<HostId> {
    cpal::available_hosts()
        .into_iter()
        .find(|host| host.name().eq_ignore_ascii_case(audio))
}

/// Returns the names of the hosts that are available on the system.
pub(super) fn names() -> impl Iterator<Item = &'static str> {
    cpal::available_hosts().into_iter().map(|host| host.name())
}

/// One of cpal's hosts as the app's audio system.
pub(super) struct System(cpal::Host);

impl System {
    /// Returns the host whose id is `host`.
    ///
    /// # Errors
    ///
    /// Returns an error if cpal can't make the host.
    pub(super) fn new(host: HostId) -> Result<System> {
        cpal::host_from_id(host)
            .map(System)
            .with_context(|| format!("the audio system {}", host.name()))
    }
}

impl Default for System {
    /// Returns cpal's default host.
    fn default() -> System {
        System(cpal::default_host())
    }
}

impl Backend for System {
    fn default_output_id(&self) -> Option<OutputId> {
        default_device_id(&self.0).map(OutputId::Device)
    }

    /// Opens the default output device, which it takes from the host by its
    /// id, in the device's own configuration. cpal's own default device isn't
    /// used, because on Windows it can't be opened again once any audio
    /// device has left during the run.
    fn open_default_output(&self) -> Result<Box<dyn BackendOutput>> {
        let id = default_device_id(&self.0).context("there is no audio output device")?;
        let device = self
            .0
            .device_by_id(&id)
            .context("there is no audio output device: none has the default's id")?;
        let supported = device
            .default_output_config()
            .context("the audio output device")?;
        if supported.sample_format() != cpal::SampleFormat::F32 {
            bail!(
                "the audio output device takes {:?} samples, and the app plays 32-bit floats",
                supported.sample_format()
            );
        }
        Ok(Box::new(Device {
            id,
            device,
            config: supported.config(),
        }))
    }
}

/// Returns the id of `host`'s default output device, `None` when there is
/// none.
fn default_device_id(host: &cpal::Host) -> Option<DeviceId> {
    host.default_output_device()?.id().ok()
}

/// A device of one of cpal's hosts, and the stream configuration that it
/// prefers.
struct Device {
    id: DeviceId,
    device: cpal::Device,
    config: cpal::StreamConfig,
}

impl BackendOutput for Device {
    fn id(&self) -> OutputId {
        OutputId::Device(self.id.clone())
    }

    fn name(&self) -> String {
        self.device
            .description()
            .map(|description| description.name().to_owned())
            .unwrap_or_else(|_| "the default output".to_owned())
    }

    fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }

    fn channels(&self) -> usize {
        usize::from(self.config.channels)
    }

    /// Returns the rates of the device's 32-bit float configurations at its
    /// own channel count. On Windows the system converts a stream at any of
    /// them to the device's own rate.
    #[cfg(hapto_dev_host)]
    fn rates(&self) -> Vec<u32> {
        let ranges = self
            .device
            .supported_output_configs()
            .into_iter()
            .flatten()
            .filter(|range| {
                range.sample_format() == cpal::SampleFormat::F32
                    && range.channels() == self.config.channels
            })
            .map(|range| (range.min_sample_rate(), range.max_sample_rate()));
        crate::settings::offered(ranges, self.config.sample_rate)
    }

    fn start(&self, rate: u32, mut play: Play, heard: Arc<Heard>) -> Result<Box<dyn Any>> {
        let config = cpal::StreamConfig {
            sample_rate: rate,
            ..self.config
        };
        let stream = self
            .device
            .build_output_stream(
                config,
                move |data: &mut [f32], _| play(data),
                move |error| heard.report(error),
                None,
            )
            .with_context(|| format!("the audio output device at {rate} Hz"))?;
        stream.play().context("the audio output device")?;
        Ok(Box::new(stream))
    }
}
