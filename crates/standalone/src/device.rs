//! The app's audio output. It plays to the system's default output through
//! one of cpal's hosts or through a client of Hapto's own, which is PipeWire's
//! on Linux with the `pipewire` feature. The module also holds the rule that
//! follows the default output from device to device.
//!
//! Each audio system implements [`Backend`], and each output that it opens
//! implements [`BackendOutput`], so the app and the dev host use every audio
//! system in the same way.

#[cfg(test)]
mod tests;

mod cpal;
#[cfg_attr(not(hapto_pipewire), path = "device/no_pipewire.rs")]
mod pipewire;

use std::any::Any;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ::cpal::{DeviceId, ErrorKind};
use anyhow::{Context as _, Result};

use crate::block::{Player, Render};

/// An audio system as the app uses it. cpal's hosts and each of Hapto's own
/// clients implement it.
trait Backend {
    /// Returns whether the system has an output to play to. The automatic
    /// choice skips a client without one. By default, this is whether the
    /// system has a default output.
    fn has_output(&self) -> bool {
        self.default_output_id().is_some()
    }

    /// Returns the id of the system's default output now, `None` when there
    /// is none. It opens nothing and builds no stream.
    fn default_output_id(&self) -> Option<OutputId>;

    /// Opens the system's default output.
    ///
    /// # Errors
    ///
    /// Returns why there is no output to play to.
    fn open_default_output(&self) -> Result<Box<dyn BackendOutput>>;
}

/// An output that a [`Backend`] opened.
trait BackendOutput {
    /// Returns the output's id.
    fn id(&self) -> OutputId;

    /// Returns the output's name, as the system shows it.
    fn name(&self) -> String;

    /// Returns the output's own sample rate.
    fn sample_rate(&self) -> u32;

    /// Returns the number of channels that the output plays.
    fn channels(&self) -> usize;

    /// Returns the standard sample rates that the output takes, and its own
    /// rate.
    #[cfg(hapto_dev_host)]
    fn rates(&self) -> Vec<u32>;

    /// Starts the output at `rate`, calls `play` for each block, and reports
    /// later errors to `heard`. The output plays until the returned value
    /// drops, and once it has dropped, `play` isn't called again.
    ///
    /// # Errors
    ///
    /// Returns why the output didn't start.
    fn start(&self, rate: u32, play: Play, heard: Arc<Heard>) -> Result<Box<dyn Any>>;
}

/// Plays the next block into a buffer of interleaved samples.
type Play = Box<dyn FnMut(&mut [f32]) + Send>;

/// One of Hapto's own clients, which is an audio system that cpal doesn't
/// provide.
struct Client {
    /// The client's name, which `--audio` takes in any case.
    name: &'static str,
    /// Whether this build has the client.
    built: bool,
    /// Connects to the audio system for the plugin whose name and id are
    /// given.
    connect: fn(&'static str, &'static str) -> Result<Box<dyn Backend>>,
}

/// PipeWire's name as an audio system.
const PIPEWIRE: &str = "PipeWire";

/// Hapto's own clients, in the order that the automatic choice tries them.
const CLIENTS: [Client; 1] = [Client {
    name: PIPEWIRE,
    built: cfg!(hapto_pipewire),
    connect: pipewire::connect,
}];

/// The audio system that the app plays through.
pub(crate) struct AudioSystem(Box<dyn Backend>);

impl AudioSystem {
    /// Returns the audio system named `audio`, in any case, for the plugin
    /// `name`, whose id is `id`. Without a name, it returns the first of
    /// Hapto's own clients that this build has, that connects and that has an
    /// output, and otherwise cpal's default host.
    ///
    /// # Errors
    ///
    /// Returns an error that lists the available names if none of them is
    /// `audio`, and an error if the system that `audio` names doesn't
    /// connect.
    pub(crate) fn new(
        audio: Option<&str>,
        name: &'static str,
        id: &'static str,
    ) -> Result<AudioSystem> {
        let Some(audio) = audio else {
            let client = CLIENTS
                .iter()
                .filter(|client| client.built)
                .find_map(|client| {
                    (client.connect)(name, id)
                        .ok()
                        .filter(|system| system.has_output())
                });
            return Ok(AudioSystem(
                client.unwrap_or_else(|| Box::new(cpal::System::default())),
            ));
        };
        if let Some(client) = CLIENTS
            .iter()
            .find(|client| client.name.eq_ignore_ascii_case(audio))
        {
            return (client.connect)(name, id).map(AudioSystem);
        }
        let host = cpal::host_named(audio).with_context(|| {
            format!(
                "no audio system is named {audio:?}. This app has {}.",
                names().join(", ")
            )
        })?;
        Ok(AudioSystem(Box::new(cpal::System::new(host)?)))
    }

    /// Returns the id of the output that is the system's default now, `None`
    /// when there is none. It opens nothing and builds no stream.
    pub(crate) fn default_output_id(&self) -> Option<OutputId> {
        self.0.default_output_id()
    }

    /// Opens the system's default output. A cpal device's stream stays on
    /// that device when the default changes, so the caller polls
    /// [`default_output_id`](Self::default_output_id).
    ///
    /// # Errors
    ///
    /// Returns why there is no output to play to.
    pub(crate) fn open_default_output(&self) -> Result<Output> {
        let backend = self.0.open_default_output()?;
        Ok(Output {
            id: backend.id(),
            backend,
        })
    }
}

/// Returns the names of the audio systems that this build has and that are
/// available on the system.
fn names() -> Vec<&'static str> {
    cpal::names()
        .chain(
            CLIENTS
                .iter()
                .filter(|client| client.built)
                .map(|client| client.name),
        )
        .collect()
}

/// An output's identity, which a look compares to see whether the default
/// output changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OutputId {
    /// A device of one of cpal's hosts, by its id.
    Device(DeviceId),
    /// PipeWire's graph, which the app's node joins.
    #[cfg_attr(
        not(hapto_pipewire),
        expect(dead_code, reason = "only PipeWire's client opens the graph")
    )]
    PipeWire,
}

/// The output that was the system's default when it was opened.
pub(crate) struct Output {
    /// The id that the output was opened by.
    id: OutputId,
    backend: Box<dyn BackendOutput>,
}

impl Output {
    /// Returns the id that the output was opened by.
    pub(crate) fn id(&self) -> &OutputId {
        &self.id
    }

    /// Returns the output's own sample rate.
    pub(crate) fn sample_rate(&self) -> u32 {
        self.backend.sample_rate()
    }

    /// Returns the number of channels that the output plays.
    pub(crate) fn channels(&self) -> usize {
        self.backend.channels()
    }

    /// Returns the output's name, as the system shows it.
    pub(crate) fn name(&self) -> String {
        self.backend.name()
    }

    /// Returns the standard sample rates that the output takes, and its own
    /// rate.
    #[cfg(hapto_dev_host)]
    pub(crate) fn rates(&self) -> Vec<u32> {
        self.backend.rates()
    }

    /// Starts the output at `rate`, playing `player`'s blocks, until the
    /// stream it returns drops. Once it has dropped, no more of the
    /// player's blocks run.
    ///
    /// # Errors
    ///
    /// Returns why the output did not start.
    pub(crate) fn start<R: Render>(&self, rate: u32, mut player: Player<R>) -> Result<Playing> {
        let heard = Arc::new(Heard::default());
        let play = Box::new(move |block: &mut [f32]| player.play(block));
        let stream = self.backend.start(rate, play, Arc::clone(&heard))?;
        Ok(Playing {
            _stream: stream,
            errors: Reader::new(heard),
        })
    }
}

/// How often the app and the dev host look at which device is the system's
/// default output: this long after the last look ended. A look that opens a
/// device runs on the main thread, so one that is slow to fail still leaves
/// the window this long between two tries.
pub(crate) const LOOK: Duration = Duration::from_secs(1);

/// What a look at the system's default output asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    /// Play on: the device that plays is the default.
    Keep,
    /// Stop the device that plays, then open the default: another device is
    /// the default now.
    Move,
    /// Stop: there is no default output.
    Stop,
    /// Open the default: nothing plays, and there is one.
    Open,
    /// Wait: nothing plays, and there is no default to open.
    Wait,
}

/// Returns what a look asks of audio that plays on the device `playing`, or
/// on none, when the system's default output is `default`, or none.
///
/// Audio an error stopped plays on none, so the next look opens the default
/// again: no device is opened more than once a look, and no device error
/// stops the audio for the run.
pub(crate) fn look<Id: PartialEq>(playing: Option<&Id>, default: Option<&Id>) -> Look {
    match (playing, default) {
        (Some(playing), Some(default)) if playing == default => Look::Keep,
        (Some(_), Some(_)) => Look::Move,
        (Some(_), None) => Look::Stop,
        (None, Some(_)) => Look::Open,
        (None, None) => Look::Wait,
    }
}

/// Returns `reason` unless `said` holds it already, and holds it there: a
/// failure that repeats at every look is said once, and again only when its
/// reason changes.
pub(crate) fn say_once(said: &mut Option<String>, reason: String) -> Option<String> {
    if said.as_ref() == Some(&reason) {
        return None;
    }
    *said = Some(reason.clone());
    Some(reason)
}

/// What a device's error asks of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    /// The device plays on: a glitch, a refused rise in the thread's
    /// priority, or a change of route it followed itself.
    PlaysOn,
    /// The stream has ended, or must be built again: it is dropped at once,
    /// and the next look opens the default output again.
    Reopen,
}

/// Returns what an error of `kind` asks of the app. On Windows every other
/// error either ends cpal's thread or says the stream must be built again,
/// but one: cpal reports a refused rise in the thread's priority there as a
/// backend error, so a stream that plays on is dropped for it.
pub(crate) fn answer(kind: ErrorKind) -> Answer {
    match kind {
        ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => Answer::PlaysOn,
        _ => Answer::Reopen,
    }
}

/// An error a device reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceError {
    /// What kind it is, which says what it asks of the app.
    pub(crate) kind: ErrorKind,
    /// The error's text. A device that went away gets plain words, and any
    /// other error keeps the text that it was reported with, or its kind's
    /// text if that was lost.
    pub(crate) text: String,
}

/// Returns the text of an error of `kind`, given the error that the callback
/// `kept`. An error for a device that went away gets plain words, because
/// cpal's text names a system call and a number. Every other kind keeps the
/// text that it was reported with.
fn text(kind: ErrorKind, kept: Option<::cpal::Error>) -> String {
    if kind == ErrorKind::DeviceNotAvailable {
        return "the audio device went away".to_owned();
    }
    // A text kept from an older error than the newest is not its text.
    kept.filter(|error| error.kind() == kind)
        .map_or_else(|| kind.to_string(), |error| error.to_string())
}

/// Every kind of error cpal names, so the error callback keeps one as its
/// place here, in an atomic. A kind a later cpal adds reads as `Other`.
const KINDS: [ErrorKind; 14] = [
    ErrorKind::DeviceBusy,
    ErrorKind::DeviceChanged,
    ErrorKind::DeviceNotAvailable,
    ErrorKind::HostUnavailable,
    ErrorKind::InvalidInput,
    ErrorKind::PermissionDenied,
    ErrorKind::RealtimeDenied,
    ErrorKind::ResourceExhausted,
    ErrorKind::StreamInvalidated,
    ErrorKind::UnsupportedConfig,
    ErrorKind::UnsupportedOperation,
    ErrorKind::Xrun,
    ErrorKind::BackendError,
    ErrorKind::Other,
];

/// Returns `kind`'s place in [`KINDS`], or past its end for a kind it does
/// not hold.
fn kind_index(kind: ErrorKind) -> u8 {
    KINDS
        .iter()
        .position(|known| *known == kind)
        .and_then(|place| u8::try_from(place).ok())
        .unwrap_or(u8::MAX)
}

/// Returns the kind at `index` in [`KINDS`], `Other` past its end.
fn kind_at(index: u8) -> ErrorKind {
    KINDS
        .get(usize::from(index))
        .copied()
        .unwrap_or(ErrorKind::Other)
}

/// The errors that an output reports, which a [`Reader`] reads. The count
/// and the newest error's kind are atomics, so neither is lost. The newest
/// error is behind a lock, because it arrives by value on the output's
/// thread and no atomic can hold it. That thread only tries the lock, so an
/// error's text can be lost but its kind can't.
#[derive(Default)]
struct Heard {
    errors: AtomicU64,
    kind: AtomicU8,
    last: Mutex<Option<::cpal::Error>>,
}

impl Heard {
    /// Counts `error` and stores it as the newest. It never waits for the
    /// lock and never formats the error, because it can run on the thread
    /// that plays the blocks. The reader formats the error.
    fn report(&self, error: ::cpal::Error) {
        let kind = kind_index(error.kind());
        if let Ok(mut last) = self.last.try_lock() {
            *last = Some(error);
        }
        self.kind.store(kind, Ordering::Relaxed);
        self.errors.fetch_add(1, Ordering::Release);
    }
}

/// Reads each error that an output reports to a [`Heard`] once.
struct Reader {
    heard: Arc<Heard>,
    /// The number of errors that had been reported at the last read.
    read: u64,
}

impl Reader {
    /// Returns a reader that hasn't read any of `heard`'s errors.
    fn new(heard: Arc<Heard>) -> Reader {
        Reader { heard, read: 0 }
    }

    /// Returns the newest error if any error was reported since the last
    /// read. It takes the newest error's text, so a later read doesn't
    /// return that text again.
    fn newest(&mut self) -> Option<DeviceError> {
        // Pairs with the count in `report`, so the kind read below is the
        // counted error's or a newer one's.
        let errors = self.heard.errors.load(Ordering::Acquire);
        if errors == self.read {
            return None;
        }
        self.read = errors;
        let kind = kind_at(self.heard.kind.load(Ordering::Relaxed));
        let kept = self.heard.last.lock().ok().and_then(|mut last| last.take());
        Some(DeviceError {
            kind,
            text: text(kind, kept),
        })
    }
}

/// The output playing a player's blocks, until it drops.
pub(crate) struct Playing {
    /// What plays the blocks, which stops when it drops.
    _stream: Box<dyn Any>,
    errors: Reader,
}

impl Playing {
    /// Returns the newest error the device reported since the last call,
    /// and clears it.
    pub(crate) fn error(&mut self) -> Option<DeviceError> {
        self.errors.newest()
    }
}
