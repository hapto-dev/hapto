//! The app's audio paths, for this crate's allocation gate,
//! `tests/alloc_gate.rs`, alone: hidden, no part of the crate's API, and
//! free to change. Each plays a device's buffers as the device's callback
//! does, on the calling thread, so the gate counts what it allocates.

use std::fmt;
use std::sync::Arc;

use hapto_host::Plugin;
use hapto_host::layout::Width;
use hapto_host::standalone::Standalone;
use hapto_midi_devices::{
    InputSlot, InputsReader, MAX_INPUTS, MAX_OUTPUTS, OutputSlot, OutputsWriter,
};

pub use crate::settings::Blocks;
pub use crate::signal::Signal;

use crate::block::{Plan, Player, Render};
use crate::routes::Routes;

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

    /// Returns the shipped app's callback with MIDI, as
    /// [`app_with_midi`](Self::app_with_midi) makes it, for a plugin that
    /// replies to MIDI-CI. Its routes send the plugin's own MIDI to every
    /// output, and each input's MIDI-CI replies to the output in the slot of
    /// the same number.
    pub fn app_with_routed_midi<P: Plugin>(
        plugin: &Standalone<P>,
        layout: Width,
        midi: InputsReader,
        out: OutputsWriter,
    ) -> Callback {
        let routes = Routes::new(true);
        let slots = (0..MAX_INPUTS.min(MAX_OUTPUTS))
            .filter_map(|index| Some((InputSlot::new(index)?, OutputSlot::new(index)?)));
        routes.set((0..MAX_OUTPUTS).filter_map(OutputSlot::new), slots);
        let plan = Plan::new(Blocks::Device, Signal::Silence);
        let player = Player::of_app(plugin, layout, 2, 48_000.0, 1024, plan)
            .with_midi(Some(midi))
            .with_midi_out(Some(out))
            .with_routes(Some(Arc::new(routes)));
        Callback::of(player)
    }

    /// Returns the shipped app's callback with MIDI, as
    /// [`app_with_midi`](Self::app_with_midi) makes it, and with the notes
    /// of the keyboard `keys` ahead of each block's MIDI, as under `cargo
    /// hapto dev`.
    #[cfg(hapto_keyboard)]
    pub fn app_with_keys<P: Plugin>(
        plugin: &Standalone<P>,
        layout: Width,
        midi: InputsReader,
        out: OutputsWriter,
        keys: &Keys,
    ) -> Callback {
        let plan = Plan::new(Blocks::Device, Signal::Silence);
        let player = Player::of_app(plugin, layout, 2, 48_000.0, 1024, plan)
            .with_midi(Some(midi))
            .with_midi_out(Some(out))
            .with_keys(Some(&keys.0));
        Callback::of(player)
    }

    /// Fills `data`, the device's interleaved buffer.
    pub fn play(&mut self, data: &mut [f32]) {
        (self.play)(data);
    }
}

/// The app's keyboard without its window: the main thread's side, which
/// plays a key into the callbacks made with it.
#[cfg(hapto_keyboard)]
#[derive(Debug)]
pub struct Keys(Arc<crate::keyboard::Link>);

#[cfg(hapto_keyboard)]
impl Keys {
    /// Makes a keyboard with no key played.
    #[must_use]
    pub fn new() -> Keys {
        Keys(crate::keyboard::Link::new())
    }

    /// Plays the key `number` down, or up, into the next block, as a key of
    /// the window's does, and returns whether it was queued. A number past
    /// 127 is no key.
    pub fn play(&self, number: u8, down: bool) -> bool {
        use crate::keyboard::Note;
        hapto_host::midi::Key::new(number).is_some_and(|key| {
            self.0
                .play(if down { Note::On(key) } else { Note::Off(key) })
        })
    }
}

#[cfg(hapto_keyboard)]
impl Default for Keys {
    fn default() -> Self {
        Keys::new()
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

    use super::{Blocks, Callback, Keys, Signal};
    use crate::block::{Plan, Player};
    use crate::dev_host::{DevMidi, Hosted, host};

    /// The dev host's callback, with the plugin it plays in one format,
    /// started as the dev host starts it. It stops the plugin as it drops.
    pub struct DevHost {
        callback: Option<Callback>,
        plan: Arc<Plan>,
        hosted: Box<dyn Hosted>,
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
            Self::started::<P>(format, device_channels, sample_rate, max, None, None)
        }

        /// As [`start`](Self::start), with the MIDI that `midi` reads
        /// played into the plugin as the format's host plays it, and the
        /// plugin's MIDI sent to `out`. Each message also goes to the log,
        /// as in the dev host, though nothing reads the log here.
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
            Self::started::<P>(format, device_channels, sample_rate, max, streams, None)
        }

        /// As [`start_with_midi`](Self::start_with_midi), to a stereo device
        /// at 48 kHz in blocks of up to 1024, and with the notes of the
        /// keyboard `keys` ahead of each block's MIDI.
        ///
        /// # Errors
        ///
        /// Returns which call the plugin refused.
        pub fn start_with_keys<P: Plugin>(
            format: Format,
            midi: InputsReader,
            out: OutputsWriter,
            keys: &Keys,
        ) -> anyhow::Result<DevHost> {
            let streams = Some((midi, out));
            Self::started::<P>(format, 2, 48_000.0, 1024, streams, Some(keys))
        }

        fn started<P: Plugin>(
            format: Format,
            device_channels: usize,
            sample_rate: f64,
            max: usize,
            streams: Option<(InputsReader, OutputsWriter)>,
            keys: Option<&Keys>,
        ) -> anyhow::Result<DevHost> {
            let hosted = host::<P>(format);
            let layout = hapto_host::first_width::<P>();
            let render = DevMidi::none().render(&*hosted, sample_rate, max, layout)?;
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
            let player = player.with_keys(keys.map(|keys| &keys.0));
            Ok(DevHost {
                callback: Some(Callback::of(player)),
                plan,
                hosted,
            })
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
