//! The app's audio paths, for this crate's allocation gate,
//! `tests/alloc_gate.rs`, alone: hidden, no part of the crate's API, and
//! free to change. Each plays a device's buffers as the device's callback
//! does, on the calling thread, so the gate counts what it allocates.

use std::fmt;

use hapto_host::Plugin;
use hapto_host::layout::Width;
use hapto_host::standalone::Standalone;
use hapto_midi_devices::{InputsReader, OutputsWriter};

pub use crate::settings::Blocks;
pub use crate::signal::Signal;

use crate::block::{Plan, Player, Render};

/// What fills a device's buffer: a player the callback owns, of whatever
/// audio side.
type Play = Box<dyn FnMut(&mut [f32])>;

/// A device's callback, as the app hands it to the device.
pub struct Callback {
    play: Play,
}

impl fmt::Debug for Callback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Callback").finish_non_exhaustive()
    }
}

impl Callback {
    /// Returns the callback that plays `player`, which it owns.
    fn of<R: Render>(mut player: Player<R>) -> Callback {
        Callback {
            play: Box::new(move |data| player.play(data)),
        }
    }

    /// The shipped app's, over an audio side of `plugin`, which the caller
    /// activated for `layout` at `sample_rate` and blocks of up to `max`:
    /// to a device of `device_channels`, cutting blocks as `blocks` says,
    /// with `signal` on the inputs.
    pub fn app<P: Plugin>(
        plugin: &Standalone<P>,
        layout: Width,
        device_channels: usize,
        sample_rate: f64,
        max: usize,
        blocks: Blocks,
        signal: Signal,
    ) -> Callback {
        let plan = Plan::new(blocks, signal);
        Callback::of(Player::of_app(
            plugin,
            layout,
            device_channels,
            sample_rate,
            max,
            plan,
        ))
    }

    /// Returns the shipped app's callback, as [`app`](Self::app) makes it,
    /// with MIDI.
    ///
    /// It plays to a stereo device at 48 kHz, in silence, in blocks of up to
    /// 1024 frames cut as the device requests. Its blocks get the MIDI that
    /// `midi` reads, and their MIDI out goes to `out`.
    pub fn app_with_midi<P: Plugin>(
        plugin: &Standalone<P>,
        layout: Width,
        midi: InputsReader,
        out: OutputsWriter,
    ) -> Callback {
        let plan = Plan::new(Blocks::Device, Signal::Silence);
        let player = Player::of_app(plugin, layout, 2, 48_000.0, 1024, plan);
        Callback::of(player.with_midi(Some(midi)).with_midi_out(Some(out)))
    }

    /// Fills `data`, the device's interleaved buffer.
    pub fn play(&mut self, data: &mut [f32]) {
        (self.play)(data);
    }
}

/// The dev host's callback, with the plugin it plays in one format.
#[cfg(hapto_dev_host)]
pub mod dev {
    use std::fmt;
    use std::sync::Arc;

    use hapto_host::Plugin;

    pub use crate::dev_host::Format;

    use hapto_midi_devices::{InputsReader, OutputsWriter};

    use super::{Blocks, Callback, Signal};
    use crate::block::{Plan, Player};
    use crate::dev_host::{DevMidi, Hosted, host};
    use crate::routing::Filters;

    /// The dev host's callback, with the plugin it plays in one format,
    /// started as the dev host starts it. It stops the plugin as it drops.
    pub struct DevHost {
        callback: Option<Callback>,
        plan: Arc<Plan>,
        hosted: Box<dyn Hosted>,
        /// The MIDI that the callback shares with the main thread.
        midi: DevMidi,
    }

    impl fmt::Debug for DevHost {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("DevHost")
                .field("format", &self.hosted.format())
                .finish_non_exhaustive()
        }
    }

    impl DevHost {
        /// Makes `P` in `format`, activated in its first layout at
        /// `sample_rate` for blocks of up to `max` and processing, playing to
        /// a device of `device_channels`, cut as the device asks, in silence.
        ///
        /// # Errors
        ///
        /// Returns which call the plugin refused.
        pub fn start<P: Plugin>(
            format: Format,
            device_channels: usize,
            sample_rate: f64,
            max: usize,
        ) -> anyhow::Result<DevHost> {
            Self::started::<P>(format, device_channels, sample_rate, max, None)
        }

        /// As [`start`](Self::start), with the MIDI that `midi` reads
        /// played into the plugin as the format's host plays it, logged as
        /// the settings window's Activity log takes it, and the plugin's
        /// MIDI sent to `out`.
        ///
        /// # Errors
        ///
        /// Returns which call the plugin refused.
        pub fn start_with_midi<P: Plugin>(
            format: Format,
            device_channels: usize,
            sample_rate: f64,
            max: usize,
            midi: InputsReader,
            out: OutputsWriter,
        ) -> anyhow::Result<DevHost> {
            let streams = Some((midi, out));
            Self::started::<P>(format, device_channels, sample_rate, max, streams)
        }

        fn started<P: Plugin>(
            format: Format,
            device_channels: usize,
            sample_rate: f64,
            max: usize,
            streams: Option<(InputsReader, OutputsWriter)>,
        ) -> anyhow::Result<DevHost> {
            let hosted = host::<P>(format);
            let midi = DevMidi::none(Filters::default());
            let layout = hapto_host::first_width::<P>();
            let render = hosted.start(sample_rate, max, layout, midi.play())?;
            let render = midi.logged(render, sample_rate);
            let plan = Plan::new(Blocks::Device, Signal::Silence);
            let player = Player::new(
                render,
                layout,
                device_channels,
                sample_rate,
                max,
                Arc::clone(&plan),
            );
            let player = match streams {
                Some((midi, out)) => player.with_midi(Some(midi)).with_midi_out(Some(out)),
                None => player,
            };
            Ok(DevHost {
                callback: Some(Callback::of(player)),
                plan,
                hosted,
                midi,
            })
        }

        /// Sets whether the C interface gets MIDI 1.0 upgraded to MIDI 2.0,
        /// as the MIDI tab's switch does.
        pub fn upgrade(&mut self, on: bool) {
            self.midi.set_upgrade(on);
        }

        /// Fills `data`, the device's interleaved buffer.
        pub fn play(&mut self, data: &mut [f32]) {
            if let Some(callback) = &mut self.callback {
                callback.play(data);
            }
        }

        /// Cuts the next blocks as `blocks` says, as the settings window
        /// does.
        pub fn cut(&self, blocks: Blocks) {
            self.plan.set(blocks);
        }

        /// Plays `signal` into the next blocks, as the settings window does.
        pub fn play_into(&self, signal: Signal) {
            self.plan.set_signal(signal);
        }

        /// Sets the parameter at `index`, 0 to 1, as the settings window
        /// does: while processing, the next block applies it.
        pub fn set(&self, index: usize, normalized: f64) {
            self.hosted.set(index, normalized);
        }

        /// Returns how many faults the instance has had.
        pub fn faults(&self) -> u64 {
            self.hosted.faults()
        }
    }

    impl Drop for DevHost {
        fn drop(&mut self) {
            // As the dev host stops: the device's stream first, then the
            // plugin.
            drop(self.callback.take());
            self.hosted.stop();
        }
    }
}
