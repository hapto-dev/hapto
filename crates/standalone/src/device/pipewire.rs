//! The app's PipeWire client. The app is a node in PipeWire's graph, named
//! after the plugin. The session manager links the node to the default output
//! and moves it when the default changes, so the app needs no code to follow
//! the default. The node's process callback runs on PipeWire's data thread,
//! which PipeWire makes real-time if the system allows it.
//!
//! PipeWire's objects can't move between threads, so each stream runs
//! PipeWire's main loop on a thread of its own until the stream drops.
//!
//! `no_pipewire.rs` takes this file's place in a build without PipeWire, so
//! the two files' `connect` functions must stay in step.

#[cfg(test)]
mod tests;

use std::any::Any;
use std::cell::{Cell, OnceCell};
use std::ffi::{OsString, c_int};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ::pipewire as pw;
use anyhow::{Context as _, Result, anyhow, bail, ensure};
use cpal::ErrorKind;
use pw::core::CoreRc;
use pw::main_loop::MainLoopRc;
use pw::metadata::{Metadata, MetadataListener};
use pw::properties::{PropertiesBox, properties};
use pw::registry::{GlobalObject, RegistryRc};
use pw::spa;
use pw::spa::utils::dict::DictRef;
use pw::stream::StreamState;
use pw::types::ObjectType;

use super::{Backend, BackendOutput, Heard, OutputId, PIPEWIRE, Play};

/// The number of channels that the node plays. PipeWire mixes them into the
/// output's channels.
const CHANNELS: u8 = 2;

/// The node's channels, front left and front right.
const POSITIONS: [u32; CHANNELS as usize] = [
    spa::sys::SPA_AUDIO_CHANNEL_FL,
    spa::sys::SPA_AUDIO_CHANNEL_FR,
];

/// The number of bytes in one frame, a 32-bit float for each channel.
const FRAME_BYTES: u8 = CHANNELS * 4;

/// The graph's rate when PipeWire's settings name none, which is PipeWire's
/// own default.
const DEFAULT_RATE: u32 = 48_000;

/// The longest that the app waits for PipeWire at each step. The steps are
/// the check as the app starts, reading the settings as it opens the node,
/// and connecting the node as it starts. Each wait blocks the main thread.
const TIMEOUT: Duration = Duration::from_secs(2);

/// The oldest libpipewire that the app runs with, because older ones have no
/// `requested` field in the buffer that `process` reads.
const OLDEST: (c_int, c_int, c_int) = (0, 3, 49);

/// Connects to PipeWire for the plugin `name`, whose id is `id`.
///
/// # Errors
///
/// Returns an error if the system's PipeWire is older than 0.3.49, isn't
/// running, or doesn't reply in time.
pub(super) fn connect(name: &'static str, id: &'static str) -> Result<Box<dyn Backend>> {
    check_version()?;
    let graph = read_graph()?;
    Ok(Box::new(System {
        plugin: Plugin { name, id },
        has_output: graph.has_output,
    }))
}

/// Returns an error if the system's libpipewire is older than [`OLDEST`].
#[allow(unsafe_code, reason = "a system boundary: the block says why it holds")]
fn check_version() -> Result<()> {
    let (major, minor, micro) = OLDEST;
    // SAFETY: the function takes no pointers and only compares the library's
    // own version with the three numbers.
    let new_enough = unsafe { pw::sys::pw_check_library_version(major, minor, micro) };
    ensure!(
        new_enough,
        "the system's PipeWire is older than {major}.{minor}.{micro}, which the app needs"
    );
    Ok(())
}

/// The plugin's names, which the app's node takes.
#[derive(Clone, Copy)]
struct Plugin {
    /// The plugin's name, which PipeWire shows for the node.
    name: &'static str,
    /// The plugin's id, which names the node in PipeWire's graph.
    id: &'static str,
}

/// PipeWire as the app's audio system.
struct System {
    plugin: Plugin,
    /// Whether PipeWire's graph had an audio output when the app connected.
    has_output: bool,
}

impl Backend for System {
    /// Returns whether PipeWire's graph had an audio output when the app
    /// connected. PipeWire's default output only says that PipeWire is
    /// running, so it doesn't show this.
    fn has_output(&self) -> bool {
        self.has_output
    }

    fn default_output_id(&self) -> Option<OutputId> {
        is_running().then_some(OutputId::PipeWire)
    }

    /// Opens the app's node at the rate that PipeWire's settings name for
    /// the graph.
    fn open_default_output(&self) -> Result<Box<dyn BackendOutput>> {
        Ok(Box::new(Node {
            plugin: self.plugin,
            rate: read_graph()?.rates.graph_rate(),
        }))
    }
}

/// The app's node before it plays.
struct Node {
    plugin: Plugin,
    /// The rate that PipeWire's settings named for the graph when the node
    /// was opened.
    rate: u32,
}

impl BackendOutput for Node {
    fn id(&self) -> OutputId {
        OutputId::PipeWire
    }

    fn name(&self) -> String {
        PIPEWIRE.to_owned()
    }

    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        usize::from(CHANNELS)
    }

    /// Returns every standard rate, because PipeWire resamples the node from
    /// any rate.
    #[cfg(hapto_dev_host)]
    fn rates(&self) -> Vec<u32> {
        let every_rate = (1, u32::MAX);
        crate::settings::offered([every_rate], self.rate)
    }

    /// Starts the node at `rate` and returns once PipeWire has connected it.
    /// `play` then runs on PipeWire's data thread. The node's `node.rate`
    /// property requests `rate` for the graph. PipeWire switches the graph to
    /// that rate if its settings allow it, and resamples the node otherwise.
    fn start(&self, rate: u32, play: Play, heard: Arc<Heard>) -> Result<Box<dyn Any>> {
        let (started, connected) = mpsc::channel();
        let (quit, quitting) = pw::channel::channel();
        let plugin = self.plugin;
        let thread = thread::Builder::new()
            .name("hapto-pipewire".to_owned())
            .spawn(move || {
                if let Err(error) = run(plugin, rate, play, &heard, &started, quitting) {
                    let _ = started.send(Err(error));
                }
            })
            .context("the app's PipeWire thread")?;
        let stream = Stream {
            quit,
            thread: Some(thread),
        };
        match connected.recv_timeout(TIMEOUT) {
            Ok(Ok(())) => Ok(Box::new(stream)),
            Ok(Err(error)) => Err(error.context("PipeWire didn't connect the app's node")),
            Err(RecvTimeoutError::Timeout) => bail!(
                "PipeWire didn't connect the app's node within {} seconds",
                TIMEOUT.as_secs()
            ),
            Err(RecvTimeoutError::Disconnected) => {
                bail!("the app's PipeWire thread ended before the node connected")
            }
        }
    }
}

/// A node that plays until it drops. Dropping it stops PipeWire's main loop
/// and waits for the loop's thread, which disconnects the node, so no more
/// of the player's blocks run.
struct Stream {
    quit: pw::channel::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        // The loop may have ended already, as when its connection failed.
        let _ = self.quit.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Returns whether PipeWire's socket exists in any of the places where
/// libpipewire looks for it.
fn is_running() -> bool {
    sockets(|name| std::env::var_os(name))
        .iter()
        .any(|path| path.exists())
}

/// Returns the paths that libpipewire tries for PipeWire's socket, in its
/// order, given the environment variables that `var` reads. If
/// `PIPEWIRE_REMOTE` is an absolute path, that path is the socket. Otherwise
/// the socket is the one that `PIPEWIRE_REMOTE` names, or `pipewire-0`, in
/// the first of `PIPEWIRE_RUNTIME_DIR`, `XDG_RUNTIME_DIR` and `USERPROFILE`
/// that is set, and then in `/run/pipewire`. An empty variable counts as
/// unset.
fn sockets(var: impl Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
    let var = |name: &str| var(name).filter(|value| !value.is_empty());
    let name = var("PIPEWIRE_REMOTE").map_or_else(|| PathBuf::from("pipewire-0"), PathBuf::from);
    if name.is_absolute() {
        return vec![name];
    }
    let runtime = ["PIPEWIRE_RUNTIME_DIR", "XDG_RUNTIME_DIR", "USERPROFILE"]
        .into_iter()
        .find_map(var);
    runtime
        .map(PathBuf::from)
        .into_iter()
        .chain([PathBuf::from("/run/pipewire")])
        .map(|folder| folder.join(&name))
        .collect()
}

/// Connects to PipeWire, and returns its main loop and the connection. The
/// connection keeps the loop alive.
///
/// # Errors
///
/// Returns an error if PipeWire isn't running.
fn connection() -> Result<(MainLoopRc, CoreRc)> {
    pw::init();
    let mainloop = MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&mainloop, None)?;
    let core = context
        .connect_rc(None)
        .context("couldn't connect to PipeWire")?;
    Ok((mainloop, core))
}

/// Connects the node and runs PipeWire's main loop until a message arrives
/// on `quitting`. Sends the result of the connection on `started`, and
/// reports each later error to `heard`.
///
/// # Errors
///
/// Returns an error if the node couldn't be set up or connected.
fn run(
    plugin: Plugin,
    rate: u32,
    mut play: Play,
    heard: &Arc<Heard>,
    started: &mpsc::Sender<Result<()>>,
    quitting: pw::channel::Receiver<()>,
) -> Result<()> {
    let (mainloop, core) = connection()?;
    let _core = core
        .add_listener_local()
        .error({
            let heard = Arc::clone(heard);
            move |id, _, _, message| {
                // An error on the node also comes as a change of the
                // stream's state, which `on_state` reports.
                if id == pw::core::PW_ID_CORE {
                    heard.report(cpal::Error::with_message(
                        ErrorKind::StreamInvalidated,
                        format!("PipeWire: {message}"),
                    ));
                }
            }
        })
        .register();
    // The stream takes a clone of the core, so the core drops after the
    // core's listener above. That listener's drop removes the listener from
    // a list inside the core.
    let stream = pw::stream::StreamRc::new(core.clone(), plugin.name, properties(plugin, rate))?;
    let _listener = stream
        .add_local_listener_with_user_data(())
        .state_changed({
            let (heard, mut starting) = (Arc::clone(heard), Some(started.clone()));
            move |_, (), _, state| on_state(state, &mut starting, &heard)
        })
        .process(move |stream, ()| process(stream, &mut *play))
        .register()?;
    let format = audio_format(rate)?;
    let mut params = [spa::pod::Pod::from_bytes(&format).context("the node's format")?];
    stream.connect(
        spa::utils::Direction::Output,
        None,
        pw::stream::StreamFlags::AUTOCONNECT
            | pw::stream::StreamFlags::MAP_BUFFERS
            | pw::stream::StreamFlags::RT_PROCESS,
        &mut params,
    )?;
    let _quit = quitting.attach(mainloop.loop_(), {
        let mainloop = mainloop.clone();
        move |()| mainloop.quit()
    });
    mainloop.run();
    // The node disconnects while its listener, which owns `play`, still
    // exists, because PipeWire before 1.0 removes a listener without waiting
    // for a process callback that is running.
    let _ = stream.disconnect();
    Ok(())
}

/// Returns the node's properties. The node's description, which desktops
/// show, is the plugin's name, its `node.name` is the plugin's id, and its
/// `node.rate` requests `rate` for the graph.
fn properties(plugin: Plugin, rate: u32) -> PropertiesBox {
    properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Playback",
        *pw::keys::MEDIA_ROLE => "Production",
        *pw::keys::MEDIA_NAME => plugin.name,
        *pw::keys::APP_NAME => plugin.name,
        *pw::keys::APP_ID => plugin.id,
        *pw::keys::NODE_NAME => plugin.id,
        *pw::keys::NODE_DESCRIPTION => plugin.name,
        *pw::keys::NODE_RATE => format!("1/{rate}"),
    }
}

/// Handles the stream's change to `state`. While the node starts, `starting`
/// holds the sender that the start's result goes to. After the start, an
/// error goes to `heard`.
fn on_state(state: StreamState, starting: &mut Option<mpsc::Sender<Result<()>>>, heard: &Heard) {
    let (kind, text) = match state {
        StreamState::Connecting => return,
        StreamState::Paused | StreamState::Streaming => {
            if let Some(started) = starting.take() {
                let _ = started.send(Ok(()));
            }
            return;
        }
        // PipeWire reports an error on the node, such as "no target node
        // available", as this state. The node stays connected and the
        // session manager can still link it, so the app plays on, as it does
        // after a change of route.
        StreamState::Error(reason) => (ErrorKind::DeviceChanged, format!("PipeWire: {reason}")),
        StreamState::Unconnected => (
            ErrorKind::StreamInvalidated,
            "PipeWire disconnected the app's node".to_owned(),
        ),
    };
    match starting.take() {
        Some(started) => {
            let _ = started.send(Err(anyhow!(text)));
        }
        None => heard.report(cpal::Error::with_message(kind, text)),
    }
}

/// Plays `play` into the stream's next buffer. PipeWire calls this on its
/// data thread.
fn process(stream: &pw::stream::Stream, play: &mut dyn FnMut(&mut [f32])) {
    let Some(mut buffer) = stream.dequeue_buffer() else {
        return;
    };
    let limit = frame_limit(buffer.requested());
    let Some(data) = buffer.datas_mut().first_mut() else {
        return;
    };
    let frames = data.data().map_or(0, |bytes| fill(play, bytes, limit));
    let chunk = data.chunk_mut();
    *chunk.offset_mut() = 0;
    *chunk.stride_mut() = i32::from(FRAME_BYTES);
    *chunk.size_mut() = u32::try_from(frames * usize::from(FRAME_BYTES)).unwrap_or(0);
}

/// Returns the most frames that the next buffer takes when PipeWire
/// requests `requested` frames. A request of 0 is no request, so the whole
/// buffer is filled.
fn frame_limit(requested: u64) -> usize {
    match requested {
        0 => usize::MAX,
        frames => usize::try_from(frames).unwrap_or(usize::MAX),
    }
}

/// Plays `play` into `bytes`, a buffer of interleaved 32-bit floats, for at
/// most `limit` frames, and returns the number of frames played. It writes
/// nothing to a buffer that isn't aligned for floats, so PipeWire plays
/// silence.
fn fill(play: &mut dyn FnMut(&mut [f32]), bytes: &mut [u8], limit: usize) -> usize {
    let Ok(samples) = bytemuck::try_cast_slice_mut::<u8, f32>(bytes) else {
        return 0;
    };
    let channels = usize::from(CHANNELS);
    let frames = limit.min(samples.len() / channels);
    let Some(block) = samples.get_mut(..frames * channels) else {
        return 0;
    };
    play(block);
    frames
}

/// Returns the node's format, as the bytes of a SPA object: interleaved
/// 32-bit floats at `rate`, in the channels that [`POSITIONS`] names.
///
/// # Errors
///
/// Returns an error if the format couldn't be written.
fn audio_format(rate: u32) -> Result<Vec<u8>> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(if cfg!(target_endian = "little") {
        spa::param::audio::AudioFormat::F32LE
    } else {
        spa::param::audio::AudioFormat::F32BE
    });
    info.set_rate(rate);
    info.set_channels(u32::from(CHANNELS));
    let mut position = [0; spa::param::audio::MAX_CHANNELS];
    for (slot, channel) in position.iter_mut().zip(POSITIONS) {
        *slot = channel;
    }
    info.set_position(position);
    let object = spa::pod::Value::Object(spa::pod::Object {
        type_: spa::sys::SPA_TYPE_OBJECT_Format,
        id: spa::sys::SPA_PARAM_EnumFormat,
        properties: info.into(),
    });
    let (cursor, _) =
        spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &object)
            .map_err(|error| anyhow!("{error:?}"))?;
    Ok(cursor.into_inner())
}

/// What the app reads from PipeWire's registry.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Graph {
    /// The rates that PipeWire's settings name for the graph.
    rates: Rates,
    /// Whether the graph has an audio output.
    has_output: bool,
}

/// The rates that PipeWire's settings name for its graph.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Rates {
    /// `clock.rate`, the graph's rate when no node requests another.
    rate: Option<u32>,
    /// `clock.force-rate`, a rate that the graph keeps whatever a node
    /// requests.
    forced: Option<u32>,
}

impl Rates {
    /// Returns these rates with `value` recorded, if `key` is one of the
    /// rate settings. A value that isn't a rate above 0 clears that rate, so
    /// a `clock.force-rate` of 0 forces none.
    fn with(mut self, key: Option<&str>, value: Option<&str>) -> Rates {
        let value = value
            .and_then(|value| value.trim().parse().ok())
            .filter(|rate| *rate > 0);
        match key {
            Some("clock.rate") => self.rate = value,
            Some("clock.force-rate") => self.forced = value,
            _ => {}
        }
        self
    }

    /// Returns the rate that the settings name for the graph, which is the
    /// forced rate if one is set, else `clock.rate`, else PipeWire's default.
    fn graph_rate(self) -> u32 {
        self.forced.or(self.rate).unwrap_or(DEFAULT_RATE)
    }
}

/// A global object that PipeWire's registry lists.
type Global<'a> = GlobalObject<&'a DictRef>;

/// Returns the value of `global`'s property `key`.
fn property<'a>(global: &Global<'a>, key: &str) -> Option<&'a str> {
    global.props.and_then(|props| props.get(key))
}

/// Returns whether `global` is an audio output, a node that plays sound to
/// a device or to a virtual sink.
fn is_audio_output(global: &Global<'_>) -> bool {
    global.type_ == ObjectType::Node
        && property(global, "media.class")
            .is_some_and(|class| class.starts_with("Audio/Sink") || class == "Audio/Duplex")
}

/// Returns whether `global` is PipeWire's `settings` metadata.
fn is_settings(global: &Global<'_>) -> bool {
    global.type_ == ObjectType::Metadata && property(global, "metadata.name") == Some("settings")
}

/// Returns what PipeWire's registry lists of its graph: the rates that its
/// `settings` metadata names, and whether it has an audio output.
///
/// # Errors
///
/// Returns an error if PipeWire isn't running or doesn't reply in time.
fn read_graph() -> Result<Graph> {
    let deadline = Instant::now() + TIMEOUT;
    let (mainloop, core) = connection()?;
    let registry = core.get_registry_rc()?;
    let graph = Rc::new(Cell::new(Graph::default()));
    // The listener comes first, so it drops before the metadata that it
    // listens to.
    let settings: Rc<OnceCell<(MetadataListener, Metadata)>> = Rc::default();
    let _registry = registry
        .add_listener_local()
        .global({
            let (registry, graph, settings) =
                (registry.clone(), Rc::clone(&graph), Rc::clone(&settings));
            move |global| {
                if is_audio_output(global) {
                    graph.set(Graph {
                        has_output: true,
                        ..graph.get()
                    });
                } else if is_settings(global)
                    && settings.get().is_none()
                    && let Some(bound) = listen_to_settings(&registry, global, &graph)
                {
                    let _ = settings.set(bound);
                }
            }
        })
        .register();
    // The first round trip receives the registry's globals, and the callback
    // binds the settings metadata. The second receives the metadata's
    // properties.
    roundtrip(&mainloop, &core, deadline)?;
    roundtrip(&mainloop, &core, deadline)?;
    Ok(graph.get())
}

/// Binds the settings metadata `global` and records each of its rates in
/// `graph`. Returns the listener and the metadata, which must be kept while
/// the properties arrive, or `None` if the metadata couldn't be bound.
fn listen_to_settings(
    registry: &RegistryRc,
    global: &Global<'_>,
    graph: &Rc<Cell<Graph>>,
) -> Option<(MetadataListener, Metadata)> {
    let metadata = registry.bind::<Metadata, _>(global).ok()?;
    let graph = Rc::clone(graph);
    let listener = metadata
        .add_listener_local()
        .property(move |_, key, _, value| {
            let now = graph.get();
            graph.set(Graph {
                rates: now.rates.with(key, value),
                ..now
            });
            0
        })
        .register();
    Some((listener, metadata))
}

/// Runs PipeWire's main loop until PipeWire has processed every request
/// sent before.
///
/// # Errors
///
/// Returns an error if PipeWire doesn't reply by `deadline`.
fn roundtrip(mainloop: &MainLoopRc, core: &CoreRc, deadline: Instant) -> Result<()> {
    let pending = core.sync(0)?;
    let done = Rc::new(Cell::new(false));
    let _core = core
        .add_listener_local()
        .done({
            let (done, mainloop) = (Rc::clone(&done), mainloop.clone());
            move |id, seq| {
                if id == pw::core::PW_ID_CORE && seq == pending {
                    done.set(true);
                    mainloop.quit();
                }
            }
        })
        .register();
    let timer = mainloop.loop_().add_timer({
        let mainloop = mainloop.clone();
        move |_| mainloop.quit()
    });
    // A timeout of zero disarms the timer, so the wait is at least a
    // millisecond.
    let left = deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(1));
    timer.update_timer(Some(left), None).into_result()?;
    mainloop.run();
    if !done.get() {
        bail!("PipeWire didn't reply within {} seconds", TIMEOUT.as_secs());
    }
    Ok(())
}
