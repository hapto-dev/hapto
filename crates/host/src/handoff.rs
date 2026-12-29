//! [`Handoff`], through which a plugin hands its processor a value while the
//! processor plays.
//!
//! Each [`HandoffReceiver`] shares two `triple_buffer`s with its handoff, so
//! this module writes no `unsafe`. One carries the newest value to the audio
//! thread, and the other carries back the value that it replaced. Checked in
//! that crate's 9.0.0 source, the version that is pinned exactly:
//!
//! - The audio thread's calls, `Input::consumed`, `Output::update` and
//!   `Input::write`, load or swap one atomic. They never wait, lock or
//!   allocate. `Input::write` also drops what the writer's own buffer held,
//!   which is always `None` here.
//! - A publish gives the main thread back the last value sent, which it frees,
//!   if the audio thread hasn't taken it. [`HandoffReceiver::take_newest`]
//!   moves each value out of its buffer, so the main thread never gets back
//!   one that the processor has.
//! - `Input::consumed` loads a dirty bit, relaxed, which the audio thread's
//!   swap sets and the main thread's swap clears. The load is never older than
//!   the audio thread's own swap, so it never returns true while a value waits
//!   to be collected. The audio thread sends one back only once it returns
//!   true. The buffer that it gets in exchange is then one that the main
//!   thread emptied before its swap, so no value is ever overwritten, which
//!   would free it on the audio thread.
//!
//! The crate's atomics aren't loom's, so no loom model checks this. A test on
//! two threads does, which the nightly Miri lane runs too, where a weakened
//! ordering shows as a data race.

// Audio-path code: a panic here ends a host, so indexing, unwrap, expect,
// panic and unchecked arithmetic are refused, and a site that is provably
// safe says why in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

#[cfg(test)]
mod tests;

use std::fmt;
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use hapto_params::audio_thread;
use triple_buffer::{Input, Output, TripleBuffer};

/// Hands a plugin's processor a value while the processor plays, such as a
/// sample, an impulse response, a wavetable or a neural model that a worker
/// thread loaded.
///
/// The plugin makes it with [`Parts::handoff`](crate::Parts::handoff), keeps
/// it, and gives each activation's processor a [`receiver`](Self::receiver).
/// [`send`](Self::send) hands over a value, and never makes the audio thread
/// wait. The processor takes the newest one with
/// [`take_newest`](HandoffReceiver::take_newest) at the top of each block, and
/// plays it through [`get_mut`](HandoffReceiver::get_mut).
///
/// A plugin that does this by hand counts the value's references and keeps a
/// thread that frees what the audio thread has let go. Here the audio thread
/// never frees a value either, and Hapto frees each one as soon as nothing
/// needs it:
///
/// - one that the processor replaced, at the plugin's next tick;
/// - one that no processor took, as a newer one is sent;
/// - the last one, as the plugin drops.
///
/// # Between activations
///
/// The value outlives the activation. Once the processor that has it drops,
/// the next activation's processor gets it, unless a newer one was sent. So a
/// host that deactivates the plugin to change its block size doesn't lose the
/// user's sample. A value sent while the plugin isn't active waits for the
/// next activation.
///
/// A value that suited the last activation can be wrong for the next, in two
/// ways:
///
/// - It may be built for another sample rate or block size, so the plugin
///   [clears](Self::clear) it in `activate`, as the example there shows.
/// - It is as the last processor left it, so a processor resets one that keeps
///   what it last played, as the [`HandoffReceiver`] example shows.
///
/// A value that makes the processor panic makes the next activation's panic
/// too, unless the plugin sends another or clears it.
///
/// # Values that voices play
///
/// A [`Poly`](crate::midi::Poly) calls its voices itself, so a voice can't
/// borrow the value. Hand over the `Poly` as the value instead, with an
/// [`Arc`] of the sample in each voice. Don't clone an `Arc` of a value on the
/// audio thread, because the audio thread may then drop the last clone, which
/// frees the value there.
///
/// A new `Poly` plays no note, and its pedals, wheels and bends are at rest.
/// So a load cuts the notes that sound, and a sustain pedal that the player
/// holds through it does nothing until it moves again. The processor can't
/// carry them over, because it holds one value at a time.
///
/// # Threads
///
/// Any thread but the audio thread may send, and a clone sends to the same
/// processor, so a worker thread may keep one.
///
/// Two loads that overlap may end in either order, so the processor may end up
/// with the older one. A plugin prevents that by counting its loads, and by
/// sending a value only if no other load has begun since. It checks that on its
/// main thread, through a [`PluginHandle`](crate::PluginHandle).
///
/// # Examples
///
/// A player that loops a sample, whole but for its
/// [`INFO`](crate::Plugin::INFO). Its page calls `load`, an
/// [async command](crate::commands). A handoff saves nothing, so a real sampler
/// also keeps the sample's path in a
/// [`saved_value`](crate::Parts::saved_value), and loads it again in
/// [`idle`](crate::Plugin::idle) when that changes.
///
/// ```
/// use hapto_host::async_runtime::spawn_blocking;
/// use hapto_host::layout::StereoOut;
/// use hapto_host::{
///     Block, Commands, Handoff, HandoffReceiver, Parts, Plugin, PluginHandle, ProcessSetup,
///     Processor, Status,
/// };
/// # use hapto_host::layout::Width;
/// # use hapto_host::{AudioBuf, AuCodes, Category, Driver, EventList, Midi, MidiOut, PluginInfo};
///
/// /// The main-thread half.
/// struct Looper {
///     sample: Handoff<Vec<f32>>,
/// }
///
/// #[hapto_host::commands]
/// impl Looper {
///     /// Loads the sample at `path`.
///     async fn load(plugin: PluginHandle<Self>, path: String) -> Result<(), String> {
///         let sample = spawn_blocking(move || decode(&path)).await??;
///         plugin.with(move |looper| looper.sample.send(sample)).await?;
///         Ok(())
///     }
/// }
///
/// /// Reads the file at `path`, as 8-bit samples.
/// fn decode(path: &str) -> Result<Vec<f32>, String> {
///     let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
///     Ok(bytes.into_iter().map(|byte| f32::from(byte) / 128.0 - 1.0).collect())
/// }
///
/// impl Plugin for Looper {
///     const COMMANDS: Commands<Self> = Commands::methods();
/// #   const INFO: PluginInfo = PluginInfo {
/// #       name: "Looper",
/// #       vendor: "Example",
/// #       url: "",
/// #       email: "",
/// #       description: "",
/// #       version: "0.1.0",
/// #       id: "dev.example.looper",
/// #       vst3_class_id: [0; 16],
/// #       au_codes: AuCodes { subtype: *b"loop", manufacturer: *b"Exmp" },
/// #       category: Category::Instrument,
/// #       features: &[],
/// #       layouts: &[],
/// #       midi_input: false,
/// #       midi_output: false,
/// #       midi_groups: 1,
/// #       note_controllers: &[],
/// #       registered_controllers: &[],
/// #   };
///     // ...
///     type Params = ();
///     type Processor = Player;
///
///     fn new(_: (), parts: Parts) -> Self {
///         Looper { sample: parts.handoff() }
///     }
///
///     fn activate(&mut self, _: &ProcessSetup) -> Player {
///         Player { sample: self.sample.receiver(), position: 0 }
///     }
/// }
///
/// /// The audio-thread half.
/// struct Player {
///     sample: HandoffReceiver<Vec<f32>>,
///     /// The sample's next frame to play.
///     position: usize,
/// }
///
/// impl Processor for Player {
///     type Layout = StereoOut;
///
///     fn process(&mut self, mut block: Block<'_, StereoOut>) -> Status {
///         if self.sample.take_newest() {
///             self.position = 0;
///         }
///         let Some(sample) = self.sample.get_mut() else {
///             // No sample has loaded yet, so the output stays silent.
///             return Status::Sleep;
///         };
///         for [left, right] in block.audio.frames_mut() {
///             let value = sample.get(self.position).copied().unwrap_or(0.0);
///             (*left, *right) = (value, value);
///             self.position = (self.position + 1) % sample.len().max(1);
///         }
///         Status::Continue
///     }
/// }
/// #
/// # let (params, parts) = Parts::for_plugin::<Looper>()?;
/// # let driver = Driver::of(&parts);
/// # let mut looper = Looper::new(params, parts);
/// # let mut player = looper.activate(&ProcessSetup::new(48_000.0, 8, Width::STEREO_OUT));
/// # let mut play = || {
/// #     let mut buffer = AudioBuf::<StereoOut>::new(8);
/// #     let mut out = EventList::with_capacity(0);
/// #     let block = Block::new(buffer.audio(), Midi::default(), MidiOut::new(&mut out));
/// #     let status = player.process(block);
/// #     (status, buffer.channels()[0][0])
/// # };
/// # assert_eq!(play(), (Status::Sleep, 0.0));
/// # driver.call(&mut looper, "load", serde_json::json!({ "path": "Cargo.toml" }))?;
/// # // The manifest's first byte.
/// # assert_eq!(play(), (Status::Continue, f32::from(b'[') / 128.0 - 1.0));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Panics
///
/// In a build with `debug_assertions`, [`send`](Self::send),
/// [`clear`](Self::clear) and [`receiver`](Self::receiver) panic while the
/// thread holds an [`audio_thread`] mark.
#[doc(alias = "RealtimeObject")]
#[doc(alias = "ReleasePool")]
pub struct Handoff<T: Send> {
    shared: Arc<Shared<T>>,
}

impl<T: Send + 'static> Handoff<T> {
    /// Returns a handoff of the instance that `handoffs` ticks.
    pub(crate) fn new(handoffs: &Handoffs) -> Self {
        // No receiver has the other ends, so a value waits here for the first.
        let (to_audio, _) = TripleBuffer::default().split();
        let (_, from_audio) = TripleBuffer::default().split();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                newest: 0,
                to_audio,
                from_audio,
                unused: Vec::new(),
            }),
        });
        let ticked: Weak<Shared<T>> = Arc::downgrade(&shared);
        handoffs.add(ticked);
        Handoff { shared }
    }
}

impl<T: Send> Handoff<T> {
    /// Hands `value` to the processor, which takes it in place of the one that
    /// it has. If the processor hasn't taken the one sent before, that one is
    /// freed before this returns.
    ///
    /// `value` is on the calling thread's stack until this moves it to the
    /// heap, so keep a large array in it in a `Box` or a `Vec`.
    ///
    /// Thread: any but audio.
    pub fn send(&self, value: T) {
        // Boxed before anything else, so that the calls below move a pointer.
        let mut sent = Box::new(Sent { number: 0, value });
        self.shared.update(|state| {
            sent.number = state.next_number();
            state.give(Some(sent));
        });
    }

    /// Takes the value away from the processor, which then has none until the
    /// next one is sent. A plugin calls it to unload a sample, or in
    /// [`activate`](crate::Plugin::activate) when the value doesn't suit the
    /// new activation.
    ///
    /// A value that no processor has taken is freed before this returns, and
    /// one that the processor has is freed as a value that it replaced is. A
    /// plugin whose user picks the file keeps what it decoded, so that each
    /// activation can build from it again.
    ///
    /// Thread: any but audio.
    ///
    /// # Examples
    ///
    /// A reverb whose impulse response is built for one sample rate. An
    /// activation at another rate clears the response and starts to build the
    /// next one. Each one is sent from the main thread, where the plugin checks
    /// its rate first, so one that is ready after the rate has changed again is
    /// never sent.
    ///
    /// ```
    /// use hapto_host::async_runtime::spawn_blocking;
    /// use hapto_host::{Handoff, HandoffReceiver, Parts, Plugin, PluginHandle, ProcessSetup};
    /// # use hapto_host::layout::{Stereo, Width};
    /// # use hapto_host::{AuCodes, Block, Category, Driver, PluginInfo, Processor, Status};
    ///
    /// /// An impulse response at a sample rate.
    /// struct Response {
    ///     rate: f64,
    ///     samples: Vec<f32>,
    /// }
    ///
    /// impl Response {
    ///     fn build(rate: f64) -> Response {
    ///         // ...
    /// #       Response { rate, samples: Vec::new() }
    ///     }
    /// }
    ///
    /// struct Reverb {
    ///     response: Handoff<Response>,
    ///     rate: f64,
    ///     handle: PluginHandle<Self>,
    /// }
    ///
    /// impl Reverb {
    ///     /// Builds the response for the plugin's rate, and sends it.
    ///     fn build(&self) {
    ///         let (rate, handle) = (self.rate, self.handle.clone());
    ///         spawn_blocking(move || {
    ///             let response = Response::build(rate);
    ///             handle.post(move |reverb| {
    ///                 if response.rate == reverb.rate {
    ///                     reverb.response.send(response);
    ///                 }
    ///             })
    ///         });
    ///     }
    /// }
    ///
    /// # struct Convolver {
    /// #     response: HandoffReceiver<Response>,
    /// # }
    /// #
    /// # impl Processor for Convolver {
    /// #     type Layout = Stereo;
    /// #
    /// #     fn process(&mut self, _: Block<'_, Stereo>) -> Status {
    /// #         Status::Continue
    /// #     }
    /// # }
    /// #
    /// impl Plugin for Reverb {
    /// #   const INFO: PluginInfo = PluginInfo {
    /// #       name: "Reverb",
    /// #       vendor: "Example",
    /// #       url: "",
    /// #       email: "",
    /// #       description: "",
    /// #       version: "0.1.0",
    /// #       id: "dev.example.reverb",
    /// #       vst3_class_id: [0; 16],
    /// #       au_codes: AuCodes { subtype: *b"rvrb", manufacturer: *b"Exmp" },
    /// #       category: Category::Effect,
    /// #       features: &[],
    /// #       layouts: &[],
    /// #       midi_input: false,
    /// #       midi_output: false,
    /// #       midi_groups: 1,
    /// #       note_controllers: &[],
    /// #       registered_controllers: &[],
    /// #   };
    /// #   type Params = ();
    /// #   type Processor = Convolver;
    /// #
    /// #   fn new(_: (), parts: Parts) -> Self {
    /// #       let handle = PluginHandle::of(&parts);
    /// #       Reverb { response: parts.handoff(), rate: 0.0, handle }
    /// #   }
    /// #
    ///     fn activate(&mut self, setup: &ProcessSetup) -> Convolver {
    ///         if setup.sample_rate != self.rate {
    ///             self.rate = setup.sample_rate;
    ///             self.response.clear();
    ///             self.build();
    ///         }
    ///         Convolver { response: self.response.receiver() }
    ///     }
    ///     // ...
    /// }
    /// #
    /// # let (params, parts) = Parts::for_plugin::<Reverb>()?;
    /// # let driver = Driver::of(&parts);
    /// # let mut reverb = Reverb::new(params, parts);
    /// # let mut activate = |rate| {
    /// #     let mut reverb = reverb.activate(&ProcessSetup::new(rate, 64, Width::STEREO));
    /// #     reverb.response.take_newest();
    /// #     reverb.response.get_mut().map(|response| response.rate)
    /// # };
    /// # assert_eq!(activate(44_100.0), None);
    /// # assert_eq!(activate(48_000.0), None);
    /// # let patience = std::time::Instant::now() + std::time::Duration::from_secs(10);
    /// # let mut built = None;
    /// # while built.is_none() {
    /// #     assert!(std::time::Instant::now() < patience, "a response is built");
    /// #     std::thread::yield_now();
    /// #     driver.run_posted(&mut reverb);
    /// #     let mut convolver = reverb.activate(&ProcessSetup::new(48_000.0, 64, Width::STEREO));
    /// #     convolver.response.take_newest();
    /// #     built = convolver.response.get_mut().map(|response| response.rate);
    /// # }
    /// # assert_eq!(built, Some(48_000.0));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn clear(&self) {
        self.shared.update(|state| {
            state.next_number();
            state.give(None);
        });
    }

    /// Returns a receiver for one activation's processor. Its first
    /// [`take_newest`](HandoffReceiver::take_newest) takes the value that the
    /// last activation's processor had, or a newer one.
    ///
    /// Call it once for each activation, because a new receiver takes the
    /// place of the one before. A plugin that keeps its last processor past
    /// [`deactivate`](crate::Plugin::deactivate) keeps the value with it, and
    /// the new processor gets it only once the old one drops.
    ///
    /// Thread: main.
    pub fn receiver(&self) -> HandoffReceiver<T> {
        let (to_audio, incoming) = TripleBuffer::default().split();
        let (outgoing, from_audio) = TripleBuffer::default().split();
        self.shared.update(|state| {
            let waiting = state.put(None);
            state.to_audio = to_audio;
            state.from_audio = from_audio;
            if waiting.is_some() {
                state.give(waiting);
            }
        });
        HandoffReceiver {
            incoming,
            outgoing,
            held: None,
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T: Send> Clone for Handoff<T> {
    fn clone(&self) -> Self {
        Handoff {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T: Send> fmt::Debug for Handoff<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handoff").finish_non_exhaustive()
    }
}

/// The processor's end of a [`Handoff`], which holds the value that the
/// processor plays.
///
/// Taking a value moves a pointer to it, however large it is. It never waits,
/// locks, allocates or frees.
///
/// Drop the receiver off the audio thread, as the processor that holds it is.
///
/// # Examples
///
/// An amp that passes its input through until its model has loaded. The model
/// holds the sound that it last played, so the amp resets each one that it
/// takes, which may be the one that the last activation's processor had.
///
/// ```
/// use hapto_host::layout::Mono;
/// use hapto_host::{Block, HandoffReceiver, Processor, Status};
/// #
/// # struct Model;
/// #
/// # impl Model {
/// #     fn reset(&mut self) {}
/// #     fn run(&mut self, _: &mut [f32]) {}
/// # }
///
/// struct Amp {
///     model: HandoffReceiver<Model>,
/// }
///
/// impl Processor for Amp {
///     type Layout = Mono;
///
///     fn process(&mut self, mut block: Block<'_, Mono>) -> Status {
///         let is_new = self.model.take_newest();
///         if let Some(model) = self.model.get_mut() {
///             if is_new {
///                 model.reset();
///             }
///             let [samples] = block.audio.channels_mut();
///             model.run(samples);
///         }
///         Status::Continue
///     }
/// }
/// ```
///
/// # Panics
///
/// In a build with `debug_assertions`, dropping it panics while the thread
/// holds an [`audio_thread`] mark.
pub struct HandoffReceiver<T: Send> {
    /// What was sent and it hasn't taken.
    incoming: Output<Option<Newest<T>>>,
    /// The value that it replaced, until the main thread collects it.
    outgoing: Input<Newest<T>>,
    held: Newest<T>,
    shared: Arc<Shared<T>>,
}

impl<T: Send> HandoffReceiver<T> {
    /// Takes the newest value sent, in place of the one that it holds, and
    /// returns whether there was one to take. It also returns `true` after a
    /// [`clear`](Handoff::clear), which leaves it with none, and in the first
    /// block that gets the value of the last activation's processor.
    ///
    /// Thread: audio.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn take_newest(&mut self) -> bool {
        // While the last value that it replaced waits to be collected, there
        // is no room to send another back.
        if !self.outgoing.consumed() || !self.incoming.update() {
            return false;
        }
        let Some(newest) = self.incoming.output_buffer_mut().take() else {
            // The main thread took back what it had sent.
            return false;
        };
        let replaced = mem::replace(&mut self.held, newest);
        if replaced.is_some() {
            self.outgoing.write(replaced);
        }
        true
    }

    /// Returns the value that it holds, or `None` before it has taken the
    /// first and after a [`clear`](Handoff::clear).
    ///
    /// Thread: audio.
    #[cfg_attr(hapto_rtsan, sanitize(realtime = "nonblocking"))]
    pub fn get_mut(&mut self) -> Option<&mut T> {
        self.held.as_mut().map(|sent| &mut sent.value)
    }
}

impl<T: Send> Drop for HandoffReceiver<T> {
    /// Leaves the value for the next receiver, unless a newer one was sent.
    fn drop(&mut self) {
        audio_thread::assert_not_here("dropping a HandoffReceiver");
        let held = self.held.take();
        self.shared.update(|state| match held {
            Some(sent) if sent.number == state.newest => state.give(Some(sent)),
            older => state.unused.extend(older),
        });
    }
}

impl<T: Send> fmt::Debug for HandoffReceiver<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HandoffReceiver")
            .field("holds_a_value", &self.held.is_some())
            .finish_non_exhaustive()
    }
}

/// A value that was sent.
struct Sent<T> {
    /// Its number among the handoff's sends and clears.
    number: u64,
    value: T,
}

/// What the processor is to hold: the last value sent, or none after a clear.
type Newest<T> = Option<Box<Sent<T>>>;

/// A handoff, as its clones, its receivers and the plugin's tick share it.
struct Shared<T: Send> {
    state: Mutex<State<T>>,
}

struct State<T: Send> {
    /// The number of the last send or clear.
    newest: u64,
    /// Carries values to the last receiver made, and keeps one for the next
    /// receiver once that one has dropped.
    to_audio: Input<Option<Newest<T>>>,
    /// Carries back the values that the last receiver replaced.
    from_audio: Output<Newest<T>>,
    /// Values that nothing needs any more, which are freed once the lock is
    /// released.
    unused: Vec<Box<Sent<T>>>,
}

impl<T: Send> State<T> {
    /// Returns the number of a new send or clear, which makes every value sent
    /// before it out of date.
    fn next_number(&mut self) -> u64 {
        self.newest = self.newest.wrapping_add(1);
        self.newest
    }

    /// Leaves `newest` for a receiver to take, in place of what none has
    /// taken.
    fn give(&mut self, newest: Newest<T>) {
        let untaken = self.put(Some(newest));
        self.unused.extend(untaken);
    }

    /// Leaves `newest` for a receiver to take, or nothing, and returns a value
    /// that none has taken.
    fn put(&mut self, newest: Option<Newest<T>>) -> Newest<T> {
        *self.to_audio.input_buffer_mut() = newest;
        self.to_audio.publish();
        self.to_audio.input_buffer_mut().take().flatten()
    }

    /// Collects the value that the processor sent back.
    fn collect(&mut self) {
        if self.from_audio.update() {
            self.unused
                .extend(self.from_audio.output_buffer_mut().take());
        }
    }
}

impl<T: Send> Shared<T> {
    /// Collects the value that the processor sent back, runs `f` on the state,
    /// and frees the values that nothing needs any more.
    ///
    /// Each is freed with the lock released, because its drop is the plugin's
    /// code. If one panics, the rest wait for the next call, because a second
    /// panic while the first one unwinds would abort the process.
    fn update(&self, f: impl FnOnce(&mut State<T>)) {
        let mut state = self.lock();
        state.collect();
        f(&mut state);
        while let Some(sent) = state.unused.pop() {
            drop(state);
            drop(sent);
            state = self.lock();
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        audio_thread::assert_not_here("a Handoff call");
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A handoff as its instance's tick reaches it, whatever its value's type.
trait Ticked: Send + Sync {
    /// Frees the value that the processor replaced, if there is one.
    fn tick(&self);
}

impl<T: Send> Ticked for Shared<T> {
    fn tick(&self) {
        self.update(|_| {});
    }
}

/// The handoffs of one instance, held weakly.
#[derive(Default)]
pub(crate) struct Handoffs(Mutex<Vec<Weak<dyn Ticked>>>);

impl Handoffs {
    fn add(&self, handoff: Weak<dyn Ticked>) {
        self.lock().push(handoff);
    }

    /// Frees each value that a processor has replaced, with the list unlocked,
    /// because a value's drop is the plugin's code.
    pub(crate) fn tick(&self) {
        self.lock().retain(|handoff| handoff.strong_count() > 0);
        for index in 0.. {
            let Some(handoff) = self.lock().get(index).cloned() else {
                return;
            };
            if let Some(handoff) = handoff.upgrade() {
                handoff.tick();
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Weak<dyn Ticked>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
