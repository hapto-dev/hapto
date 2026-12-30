//! The standalone app: the plugin through the standalone exporter, its
//! editor in a window of the app's, and the test signal through it to the
//! audio device.

#[cfg(test)]
mod tests;

use std::error::Error as _;
use std::io::Read;
#[cfg(hapto_keyboard)]
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use hapto_host::layout::Width;
use hapto_host::standalone::{Standalone, StandaloneEditor};
use hapto_host::{Plugin, Size};
use hapto_midi_devices::MidiApi;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
#[cfg(hapto_keyboard)]
use winit::dpi::{PhysicalPosition, Position};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::SUCCESS;
use crate::block::{Plan, Player};
use crate::device::{self, Answer, AudioSystem, LOOK, Look, Output, Playing, answer, say_once};
use crate::endpoint::Endpoint;
#[cfg(hapto_keyboard)]
use crate::keyboard::{Keyboard, Link};
use crate::midi::Midi;
use crate::options::Options;
use crate::routing::{Filters, MidiCiOutputs};
use crate::session::Session;
use crate::settings::Blocks;
use crate::signal::Signal;

/// The most frames a block holds in the standalone app, which the plugin is
/// activated for: the device's buffers are cut at it.
pub(crate) const BLOCK: usize = 1024;

/// How often the plugin ticks: about 60 times a second, as an exporter's
/// timer ticks it.
pub(crate) const TICK: Duration = Duration::from_millis(16);

/// How often the app keeps the saved block when it changed, so a run that ends
/// without closing its window, as at a shutdown of the computer, loses at most
/// this much. A state that takes long to save is kept less often.
pub(crate) const KEEP: Duration = Duration::from_secs(1);

/// The window's size for a plugin with no editor.
pub(crate) const NO_EDITOR: Size = Size {
    width: 420,
    height: 160,
};

/// The app's side of the keyboard, which each stream plays.
#[cfg(hapto_keyboard)]
pub(crate) type KeyboardLink = std::sync::Arc<Link>;
/// No keyboard is built without the `keyboard` feature, so none is ever made.
#[cfg(not(hapto_keyboard))]
pub(crate) type KeyboardLink = std::convert::Infallible;

/// What wakes the event loop from another thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wake {
    /// `cargo hapto dev` closed the app's stdin, or a signal asked the app to
    /// end: save and quit.
    Quit,
    /// A tick is due. The loop's own deadline is not served while the system
    /// runs a loop of its own, a held title bar's or an open window menu's,
    /// and an event from another thread is.
    Tick,
}

/// How the author set the app's MIDI in code.
#[derive(Debug)]
pub(crate) struct MidiSetup {
    /// The filters of the devices that open.
    pub(crate) filters: Filters,
    /// The filter of the paired outputs that open for MIDI-CI's replies.
    pub(crate) ci_outputs: MidiCiOutputs,
    /// The API that the devices are read through, if the author named one.
    pub(crate) api: Option<MidiApi>,
    /// The app's own endpoint, if the author asked for one.
    pub(crate) endpoint: Option<Endpoint>,
    /// The name that the system's MIDI tools show for the app.
    pub(crate) name: String,
}

/// Runs `P` standalone until its window closes, opening the MIDI devices
/// that `midi`'s filters pass, and for MIDI-CI's replies the paired outputs
/// that its filter of them passes, through its API where it names one, and
/// offering its endpoint.
///
/// # Errors
///
/// Returns an error if there is no audio device or window, the computer
/// can't reach MIDI devices through the API, or an activation is refused.
pub(crate) fn run<P: Plugin>(options: &Options, midi: MidiSetup) -> Result<u8> {
    #[cfg(target_os = "linux")]
    check_xkbcommon_x11()?;
    let event_loop = EventLoop::<Wake>::with_user_event()
        .build()
        .context("the window's event loop")?;
    if options.dev.is_some() {
        quit_when_stdin_closes(event_loop.create_proxy());
    }
    tick_from_a_thread(event_loop.create_proxy());
    let mut session = Session::open(P::INFO.id, options.dev.as_deref())?;
    let plugin = Standalone::<P>::new();
    if let Some(line) = load_saved(&mut session, &plugin) {
        eprintln!("{line}");
    }
    if let Some(line) = silence_note(P::INFO.name, hapto_host::first_width::<P>(), options.signal) {
        eprintln!("{line}");
    }
    // Only a plugin that takes MIDI opens the computer's inputs, and only one
    // that sends MIDI or replies to MIDI-CI its outputs, because WinMM, where
    // Windows MIDI Services doesn't share the devices, lets one app at a time
    // hold a device.
    let mut midi = Midi::for_plugin::<P>(
        midi.filters,
        midi.ci_outputs,
        midi.api,
        midi.endpoint.as_ref(),
        &midi.name,
    )?;
    if let Some(midi) = &mut midi {
        print_lines(midi);
    }
    let system = AudioSystem::new(options.audio.as_deref(), P::INFO.name, P::INFO.id)?;
    // The keyboard is for `cargo hapto dev`, never for an app run by itself.
    #[cfg(hapto_keyboard)]
    let keys = (options.dev.is_some() && Keyboard::wanted(P::INFO.midi_input, true, &session))
        .then(Link::new);
    #[cfg(not(hapto_keyboard))]
    let keys = None;
    let audio = start_audio(
        &system,
        &plugin,
        options.signal,
        midi.as_mut(),
        keys.as_ref(),
    )?;
    let mut app = App {
        audio: Some(audio),
        system,
        midi,
        keys,
        #[cfg(hapto_keyboard)]
        keyboard: None,
        editor: None,
        window: None,
        failed: None,
        signal: options.signal,
        failing: None,
        shows: TitleShows {
            editor: EditorShown::None,
            audio_stopped: false,
            faults: 0,
        },
        next_tick: Instant::now(),
        next_look: Instant::now() + LOOK,
        next_keep: Instant::now() + KEEP,
        not_kept: None,
        session,
        plugin,
    };
    event_loop
        .run_app(&mut app)
        .context("the window's event loop")?;
    match app.failed {
        Some(reason) => Err(reason),
        None => Ok(SUCCESS),
    }
}

/// Checks that libxkbcommon-x11 can be loaded. winit's X11 backend loads it
/// when the window opens and panics if it is missing.
///
/// # Errors
///
/// Returns an error that names the package to install.
#[cfg(target_os = "linux")]
fn check_xkbcommon_x11() -> Result<()> {
    anyhow::ensure!(
        xkbcommon_dl::x11::xkbcommon_x11_option().is_some(),
        "the window needs libxkbcommon-x11, which isn't installed, so install \
         libxkbcommon-x11-0 on Debian or Ubuntu, or libxkbcommon-x11 on Fedora or Arch"
    );
    Ok(())
}

/// Opens `system`'s default output, activates `plugin` at its rate in its
/// first layout, and starts the output playing it.
///
/// The plugin's inputs get `signal`, and its blocks get `midi`'s inputs and
/// send to `midi`'s outputs, both opened again for the stream, as `midi`'s
/// routes say, with the notes of the keyboard that `keys` links ahead of the
/// inputs'. A device that doesn't start leaves the plugin deactivated again.
///
/// # Errors
///
/// Returns an error if there is no device, an activation is refused, or a
/// device doesn't start.
fn start_audio<P: Plugin>(
    system: &AudioSystem,
    plugin: &Standalone<P>,
    signal: Signal,
    mut midi: Option<&mut Midi>,
    keys: Option<&KeyboardLink>,
) -> Result<Audio> {
    let output = system.open_default_output()?;
    let (rate, layout) = (output.sample_rate(), hapto_host::first_width::<P>());
    plugin
        .activate(f64::from(rate), BLOCK, layout)
        .context(P::INFO.name)?;
    let player = Player::of_app(
        plugin,
        layout,
        output.channels(),
        f64::from(rate),
        BLOCK,
        Plan::new(Blocks::Device, signal),
    );
    let (reader, writer) = midi.as_deref_mut().map_or((None, None), Midi::streams);
    let routes = midi.as_deref().map(Midi::routes);
    let player = player
        .with_midi(reader)
        .with_midi_out(writer)
        .with_routes(routes);
    #[cfg(hapto_keyboard)]
    let player = player.with_keys(keys);
    #[cfg(not(hapto_keyboard))]
    let _: Option<&KeyboardLink> = keys;
    if let Some(midi) = midi.as_deref_mut() {
        midi.watch(player.dropped());
        print_lines(midi);
    }
    let stream = output.start(rate, player).inspect_err(|_| {
        plugin.deactivate();
        // No stream plays the devices, so they go back to other apps.
        if let Some(midi) = midi {
            midi.stop();
        }
    })?;
    Ok(Audio { stream, output })
}

/// Prints `midi`'s lines to the terminal.
fn print_lines(midi: &mut Midi) {
    for line in midi.take_lines() {
        eprintln!("{line}");
    }
}

/// The audio playing the plugin: the stream, then the device it plays on.
struct Audio {
    stream: Playing,
    output: Output,
}

impl Audio {
    /// Returns where it plays, in words: the device's name and rate.
    fn place(&self) -> String {
        format!("{} at {} Hz", self.output.name(), self.output.sample_rate())
    }
}

/// Returns the line that tells the author of the plugin `name`, laid out as
/// `layout`, that its inputs hear silence, when `signal` is silence: the
/// first run of an effect is silent otherwise, with no word of why. An
/// instrument, with no inputs, gets none.
pub(crate) fn silence_note(name: &str, layout: Width, signal: Signal) -> Option<String> {
    (signal == Signal::Silence && layout.inputs > 0)
        .then(|| format!("{name}: its inputs hear silence; --signal sine plays a tone into them"))
}

/// Loads the session's saved block into `plugin`. A block the plugin
/// refuses, or one that cannot be read, is held: the session keeps it as it
/// is, rather than the plugin's defaults, for a build that loads it. Returns
/// the line that says so, and where the block is.
fn load_saved<P: Plugin>(session: &mut Session, plugin: &Standalone<P>) -> Option<String> {
    let name = P::INFO.name;
    match session.saved_block() {
        Ok(None) => None,
        Ok(Some(block)) => {
            let refused = plugin.load(&block).err()?;
            session.hold();
            let causes: String = std::iter::successors(refused.source(), |&cause| cause.source())
                .map(|cause| format!(": {cause}"))
                .collect();
            let held = session.held_note();
            Some(format!(
                "{name}: the saved block did not load ({refused}{causes}); {held}"
            ))
        }
        Err(error) => Some(format!(
            "{name}: the saved block could not be read ({error:#}); {}",
            session.held_note()
        )),
    }
}

/// What the window shows of the plugin's editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditorShown {
    /// The editor, open in it.
    Open,
    /// Nothing: the plugin has no editor, or the format shows none.
    None,
    /// Nothing: the plugin's editor did not open.
    Failed,
}

/// What the window's title says beside the plugin's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TitleShows {
    /// What the window shows of the editor.
    pub(crate) editor: EditorShown,
    /// Whether the audio is stopped: no device plays the plugin.
    pub(crate) audio_stopped: bool,
    /// How many faults the plugin has had, each kind's first written to the
    /// terminal.
    pub(crate) faults: u64,
}

/// The title of the window the plugin `name` runs in, as `shows` says.
pub(crate) fn title(name: &str, shows: TitleShows) -> String {
    let mut notes = Vec::new();
    match shows.editor {
        EditorShown::Open => {}
        EditorShown::None => notes.push("no editor".to_owned()),
        EditorShown::Failed => notes.push("its editor did not open".to_owned()),
    }
    if shows.audio_stopped {
        notes.push("audio stopped".to_owned());
    }
    match shows.faults {
        0 => {}
        1 => notes.push("1 fault, see the terminal".to_owned()),
        faults => notes.push(format!("{faults} faults, see the terminal")),
    }
    if notes.is_empty() {
        name.to_owned()
    } else {
        format!("{name} ({})", notes.join("; "))
    }
}

/// Whether a window's new `size` is a minimized one's, which winit gives on
/// Windows as 0 by 0: no size to hand an editor, as no host hands one. The
/// size it is restored to comes next.
pub(crate) fn minimized(size: PhysicalSize<u32>) -> bool {
    size.width == 0 || size.height == 0
}

/// The side of a window that another one opens at.
#[cfg(hapto_keyboard)]
#[derive(Clone, Copy)]
pub(crate) enum Side {
    /// At its right, from its top edge.
    #[cfg_attr(
        not(hapto_dev_host),
        expect(dead_code, reason = "only the dev host opens a window at the right")
    )]
    Right,
    /// Below it, from its left edge.
    Below,
}

/// Returns the position that opens a new window right at `side` of `main`.
#[cfg(hapto_keyboard)]
pub(crate) fn beside(main: &Window, side: Side) -> Option<Position> {
    let corner = main.outer_position().ok()?;
    let size = main.outer_size();
    let pixels = |length: u32| i32::try_from(length).unwrap_or(0);
    let (right, down) = match side {
        Side::Right => (pixels(size.width), 0),
        Side::Below => (0, pixels(size.height)),
    };
    let (x, y) = (
        corner.x.saturating_add(right),
        corner.y.saturating_add(down),
    );
    if !cfg!(target_os = "macos") {
        return Some(PhysicalPosition::new(x, y).into());
    }
    // On macOS winit puts a new window's content at the position that it is
    // given, so the title bar would go above it. It also converts the position
    // by the main screen's scale, which may not be this window's.
    let title_bar = main
        .inner_position()
        .map_or(0, |inner| inner.y.saturating_sub(corner.y));
    let at = PhysicalPosition::new(x, y.saturating_add(title_bar));
    Some(at.to_logical::<f64>(main.scale_factor()).into())
}

/// Wakes the event loop to quit once stdin closes, as `cargo hapto dev` does
/// to restart the app after a rebuild.
pub(crate) fn quit_when_stdin_closes(proxy: EventLoopProxy<Wake>) {
    std::thread::spawn(move || {
        let mut sink = [0_u8; 64];
        let mut stdin = std::io::stdin();
        while matches!(stdin.read(&mut sink), Ok(read) if read > 0) {}
        let _closed = proxy.send_event(Wake::Quit);
    });
}

/// Wakes the event loop every [`TICK`] from a thread of its own, until the
/// loop is gone. On Linux and macOS it wakes the loop to quit once a signal
/// has asked the app to end.
pub(crate) fn tick_from_a_thread(proxy: EventLoopProxy<Wake>) {
    #[cfg(unix)]
    quit_at_signals();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(TICK);
            #[cfg(unix)]
            let wake = if SIGNALLED.load(Ordering::Relaxed) {
                Wake::Quit
            } else {
                Wake::Tick
            };
            #[cfg(not(unix))]
            let wake = Wake::Tick;
            if proxy.send_event(wake).is_err() {
                break;
            }
        }
    });
}

/// Whether a signal has asked the app to end.
#[cfg(unix)]
static SIGNALLED: AtomicBool = AtomicBool::new(false);

/// Has the app quit at Ctrl+C, when its terminal closes and at SIGTERM as it
/// does when its window closes. A signal's own action would end it with notes
/// still on at a synth and its last changes unsaved.
///
/// A second Ctrl+C or SIGTERM ends the app at once, in case it hangs. A second
/// SIGHUP doesn't, because a terminal that closes gives two: a shell passes its
/// own on to the app, and the system sends another as the shell ends. A signal
/// that the app was started to ignore, as under `nohup`, stays ignored.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "a system boundary: each block says why it holds"
)]
fn quit_at_signals() {
    extern "C" fn quit(signal: libc::c_int) {
        SIGNALLED.store(true, Ordering::Relaxed);
        if signal != libc::SIGHUP {
            // SAFETY: a handler may call `signal`, by POSIX's list of what is
            // safe in one.
            unsafe { libc::signal(signal, libc::SIG_DFL) };
        }
    }
    let handler = quit as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for signal in [libc::SIGINT, libc::SIGHUP, libc::SIGTERM] {
        // SAFETY: the handler takes the signal's number, as `signal` asks,
        // and only stores into an atomic and calls `signal`.
        let before = unsafe { libc::signal(signal, handler) };
        if before == libc::SIG_IGN {
            // SAFETY: no handler is given.
            unsafe { libc::signal(signal, libc::SIG_IGN) };
        }
    }
}

/// The app's state while its window is open. The fields drop in the order a
/// teardown must take: the device first, so no audio side outlives the
/// plugin, then the editor, then the window it is in, then the plugin.
struct App<P: Plugin> {
    /// The audio, while a device plays the plugin.
    audio: Option<Audio>,
    /// The audio system that each new device opens from.
    system: AudioSystem,
    /// The computer's MIDI inputs and outputs, for a plugin that takes MIDI
    /// or sends it.
    midi: Option<Midi>,
    /// The keyboard's link, for a dev run of a plugin that takes MIDI.
    keys: Option<KeyboardLink>,
    /// The keyboard's window, once it opened.
    #[cfg(hapto_keyboard)]
    keyboard: Option<Keyboard>,
    editor: Option<StandaloneEditor<P>>,
    window: Option<Window>,
    /// Why the app could not go on, once its loop ends.
    failed: Option<anyhow::Error>,
    /// What plays into the plugin's inputs, kept for the next device.
    signal: Signal,
    /// Why the default output last did not open, said once until the audio
    /// plays again.
    failing: Option<String>,
    shows: TitleShows,
    next_tick: Instant,
    next_look: Instant,
    next_keep: Instant,
    /// Why the block last couldn't be kept, said once until it is.
    not_kept: Option<String>,
    session: Session,
    plugin: Standalone<P>,
}

impl<P: Plugin> App<P> {
    fn open_window(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let editor = self.plugin.editor();
        let size = editor.as_ref().map_or(NO_EDITOR, StandaloneEditor::size);
        self.shows.editor = match editor {
            Some(_) => EditorShown::Open,
            None => EditorShown::None,
        };
        let attributes = Window::default_attributes()
            .with_title(title(P::INFO.name, self.shows))
            .with_inner_size(LogicalSize::new(size.width, size.height));
        let window = event_loop.create_window(attributes).context("the window")?;
        // An editor that did not open goes, so nothing takes it for an open
        // one, and the title says so.
        let editor = editor.filter(|editor| {
            editor.set_scale(window.scale_factor());
            let Err(error) = editor.open(&window) else {
                return true;
            };
            eprintln!("{}: {error}", P::INFO.name);
            false
        });
        if editor.is_none() && self.shows.editor == EditorShown::Open {
            self.shows.editor = EditorShown::Failed;
        }
        self.editor = editor;
        self.window = Some(window);
        self.retitle();
        #[cfg(hapto_keyboard)]
        self.open_keyboard(event_loop);
        Ok(())
    }

    /// Opens the keyboard below the window, if the run has one. The app runs
    /// on without one that didn't open, and a line says why.
    #[cfg(hapto_keyboard)]
    fn open_keyboard(&mut self, event_loop: &ActiveEventLoop) {
        let Some(link) = &self.keys else {
            return;
        };
        let (name, beside) = (P::INFO.name, self.window.as_ref());
        match Keyboard::open(
            event_loop,
            name,
            beside,
            &self.session,
            true,
            Arc::clone(link),
        ) {
            Ok(keyboard) => self.keyboard = Some(keyboard),
            Err(error) => eprintln!("{name}: the keyboard did not open: {error:#}"),
        }
    }

    /// Sets the window's title to what it shows now.
    fn retitle(&self) {
        if let Some(window) = &self.window {
            window.set_title(&title(P::INFO.name, self.shows));
        }
    }

    fn resized(&self, size: PhysicalSize<u32>) {
        if minimized(size) {
            return;
        }
        if let (Some(editor), Some(window)) = (&self.editor, &self.window) {
            let logical: LogicalSize<u32> = size.to_logical(window.scale_factor());
            editor.set_size(Size {
                width: logical.width,
                height: logical.height,
            });
        }
    }

    fn keep(&mut self) {
        let Err(error) = self.session.keep(self.plugin.save()) else {
            self.not_kept = None;
            return;
        };
        if let Some(reason) = say_once(&mut self.not_kept, format!("{error:#}")) {
            eprintln!("the saved block: {reason}");
        }
    }

    /// Reads the device's newest error. One it plays on after is said in a
    /// line; any other [stops the audio](Self::stop_audio), and the next
    /// [look](Self::look) opens the default output again.
    fn check_audio(&mut self) {
        let Some(error) = self.audio.as_mut().and_then(|audio| audio.stream.error()) else {
            return;
        };
        match answer(error.kind) {
            Answer::PlaysOn => eprintln!(
                "{}: the audio output reported an error and plays on: {}",
                P::INFO.name,
                error.text
            ),
            Answer::Reopen => self.stop_audio(&error.text),
        }
    }

    /// Looks at which device is the system's default output, and follows
    /// it: to a new default, with a line that says so; to none, which stops
    /// the audio; and, while nothing plays, by opening the default.
    fn look(&mut self) {
        let name = P::INFO.name;
        let default = self.system.default_output_id();
        let playing = self.audio.as_ref().map(|audio| audio.output.id());
        match device::look(playing, default.as_ref()) {
            Look::Keep | Look::Wait => {}
            Look::Move => {
                self.silence();
                if let Some(place) = self.open_audio() {
                    eprintln!(
                        "{name}: the audio output now plays on {place}: the default output changed"
                    );
                }
            }
            Look::Stop => self.stop_audio("there is no audio output device"),
            Look::Open => {
                if let Some(place) = self.open_audio() {
                    eprintln!("{name}: the audio output plays again, on {place}");
                }
            }
        }
    }

    /// Opens the system's default output and plays the plugin there, as a
    /// host does for a new device, and returns where it plays. One that does
    /// not open leaves the audio stopped, which the window's title says, and
    /// a line says why, once, and again only when the reason changes.
    fn open_audio(&mut self) -> Option<String> {
        let keys = self.keys.as_ref();
        match start_audio(
            &self.system,
            &self.plugin,
            self.signal,
            self.midi.as_mut(),
            keys,
        ) {
            Ok(audio) => {
                let place = audio.place();
                self.audio = Some(audio);
                self.failing = None;
                self.show_audio_stopped(false);
                Some(place)
            }
            Err(error) => {
                let reason = format!("the default output did not open ({error:#})");
                if let Some(reason) = say_once(&mut self.failing, reason) {
                    eprintln!("{}: the audio output stopped: {reason}", P::INFO.name);
                }
                self.show_audio_stopped(true);
                None
            }
        }
    }

    /// Stops the audio, which a line with `why` and the window's title say.
    fn stop_audio(&mut self, why: &str) {
        self.silence();
        eprintln!("{}: the audio output stopped: {why}", P::INFO.name);
        self.show_audio_stopped(true);
    }

    /// Drops the stream, so its blocks end before the plugin is touched,
    /// then deactivates the plugin: it is inactive whenever no device plays
    /// it.
    fn silence(&mut self) {
        drop(self.audio.take());
        self.plugin.deactivate();
        // No stream reads or writes the devices now, so they go back to other
        // apps, and the outputs' notes end.
        if let Some(midi) = &mut self.midi {
            midi.stop();
        }
    }

    /// Says in the window's title whether the audio is `stopped`.
    fn show_audio_stopped(&mut self, stopped: bool) {
        if self.shows.audio_stopped != stopped {
            self.shows.audio_stopped = stopped;
            self.retitle();
        }
    }

    /// Ticks the plugin, reads the device and the faults, looks at which
    /// device is the default output, and keeps the saved block, each when it
    /// is due. A fault's line goes to the terminal, and the title counts
    /// them.
    fn periodic(&mut self) {
        let now = Instant::now();
        if now >= self.next_tick {
            self.plugin.tick();
            self.check_audio();
            if let Some(midi) = &mut self.midi {
                midi.tick(now);
                print_lines(midi);
            }
            #[cfg(hapto_keyboard)]
            if let Some(keyboard) = &mut self.keyboard {
                keyboard.tick();
            }
            let faults = self.plugin.faults();
            if faults != self.shows.faults {
                self.shows.faults = faults;
                self.retitle();
            }
            self.next_tick = now + TICK;
        }
        if now >= self.next_look {
            self.look();
            // From the look's end, as `LOOK` says.
            self.next_look = Instant::now() + LOOK;
        }
        if now >= self.next_keep {
            let start = Instant::now();
            self.keep();
            // The saves of a large state take a tenth of the time at most.
            self.next_keep = Instant::now() + KEEP.max(9 * start.elapsed());
        }
    }

    /// Keeps the saved block and tears down in order: the audio and the MIDI
    /// devices, then the keyboard, then the editor, then the window.
    fn finish(&mut self) {
        self.keep();
        self.silence();
        #[cfg(hapto_keyboard)]
        drop(self.keyboard.take());
        drop(self.editor.take());
        drop(self.window.take());
    }
}

impl<P: Plugin> ApplicationHandler<Wake> for App<P> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none()
            && let Err(error) = self.open_window(event_loop)
        {
            self.failed = Some(error);
            event_loop.exit();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        #[cfg(hapto_keyboard)]
        if let Some(keyboard) = self.keyboard.as_mut().filter(|keyboard| keyboard.is(id)) {
            keyboard.event(&event);
            return;
        }
        #[cfg(not(hapto_keyboard))]
        let _: WindowId = id;
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => self.resized(size),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(editor) = &self.editor {
                    editor.set_scale(scale_factor);
                }
            }
            _ => {}
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Wake) {
        match event {
            Wake::Quit => event_loop.exit(),
            Wake::Tick => self.periodic(),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.periodic();
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_tick));
    }

    /// winit calls this however its loop ends. On macOS that includes the
    /// app menu's Quit, after which AppKit ends the process before `run_app`
    /// returns and before anything drops. So `finish` stops the MIDI devices
    /// and deactivates the plugin itself.
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.finish();
    }
}
