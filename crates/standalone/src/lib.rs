//! A plugin as an app of its own, through Hapto's standalone exporter.
//!
//! [`main`] runs any [`Plugin`] standalone, with its editor in a window and
//! its output on the system's audio output. Its inputs get silence unless
//! the command line gives a test signal. A plugin that takes or sends MIDI
//! reaches the computer's MIDI devices, as [`App`] sets them in code, and
//! with [`App::with_endpoint`] it offers other apps, such as a DAW, a MIDI
//! 2.0 endpoint of its own.
//!
//! A plugin crate gives it a binary behind a `standalone` feature, so that
//! the plugin's module never links it:
//!
//! ```toml
//! [features]
//! standalone = ["dep:hapto-standalone"]
//!
//! [dependencies]
//! hapto-standalone = { version = "0.1", optional = true }
//!
//! [[bin]]
//! name = "my-plugin-standalone"
//! path = "src/bin/standalone.rs"
//! required-features = ["standalone"]
//! ```
//!
//! `src/bin/standalone.rs` is one call to [`main`], or builds and runs an
//! [`App`]. `cargo hapto dev` builds the binary, runs it with `--dev`,
//! restarts it after each rebuild with the plugin's saved block kept, and
//! serves the page from its dev server. Run on its own, the app keeps the
//! saved block in the plugin's data folder.
//!
//! With the `dev-host` feature, `--host` runs the plugin in process through the
//! VST3 exporter or the C interface instead, with Hapto's test hosts and a
//! settings window of what the host sees (`cargo hapto dev --host`).
//!
//! With the `keyboard` feature, which `dev-host` includes, `--dev` or
//! `--host` opens a keyboard in a window of its own for a plugin that takes
//! MIDI, played with the mouse or the computer's keys. `cargo hapto dev`
//! turns the feature on, so an app that ships links no WebView for it.
//!
//! The app runs on Windows, Linux and macOS, and elsewhere [`main`] prints an
//! error that says so and fails. On macOS its window is an AppKit window. On
//! Linux its window is an X11 window, which XWayland shows on a Wayland
//! desktop. Its page, and the dev host's bar and settings window, run in
//! WebKitGTK in a helper program, `hapto-webview-helper`, which must be beside
//! the app's executable. `cargo hapto dev` puts it there. With the `pipewire`
//! feature, the app plays through PipeWire by default when PipeWire is running
//! with an audio output, as a node named after the plugin.

// Every module except the app, the device, the MIDI devices, the dev host,
// the keyboard and its ring is platform-neutral and tested on every system,
// but only the systems that the app runs on use them. build.rs sets
// `hapto_app` on those systems, `hapto_dev_host` where the dev host is built,
// and `hapto_keyboard` where the keyboard is.
#[cfg(hapto_app)]
mod app;
#[cfg(any(hapto_app, test))]
mod block;
#[cfg(hapto_dev_host)]
mod dev_host;
#[cfg(hapto_app)]
mod device;
mod endpoint;
#[cfg(hapto_keyboard)]
mod keyboard;
#[cfg(hapto_app)]
mod midi;
// The audio paths, open to the crate's allocation gate alone.
#[cfg(any(hapto_app, test))]
#[doc(hidden)]
pub mod gate;
#[cfg(any(hapto_app, test))]
mod options;
#[cfg(any(hapto_app, test))]
mod page_bindings;
#[cfg(hapto_keyboard)]
mod ring;
#[cfg(any(hapto_app, test))]
mod routes;
mod routing;
#[cfg(any(hapto_app, test))]
mod session;
#[cfg(any(hapto_app, test))]
mod settings;
#[cfg(any(hapto_app, test))]
mod signal;
#[cfg(test)]
mod tests;

use std::marker::PhantomData;
use std::process::ExitCode;

use hapto_host::Plugin;
pub use hapto_midi_devices::{BlockDirection, Device, DeviceId, Direction, FunctionBlock, MidiApi};

pub use crate::endpoint::Endpoint;
use crate::routing::{Filters, MidiCiOutputs};

/// Runs `P` standalone, as a binary's `main`, reading the command line, until
/// its window closes. Returns the exit code: failure, with the reason
/// written, when it could not run. On Windows it ends the process with that
/// code instead, as [`App::run`] says.
///
/// The command line takes these flags:
///
/// - `--signal sine|noise|silence`, what plays into the plugin's inputs,
///   which is silence by default.
/// - `--audio <system>`, the audio system that the app plays through, such
///   as ALSA or PipeWire on Linux.
/// - `--dev <folder>`, which `cargo hapto dev` passes.
/// - `--host`, which runs the dev host, built with the `dev-host` feature.
/// - `--page-bindings <folder>`, alone, which writes the page's bindings,
///   `hapto.ts`, from `P`'s code into the folder and exits. `cargo hapto`
///   runs it.
/// - `--help`.
///
/// # Examples
///
/// A plugin crate's `src/bin/standalone.rs`:
///
/// ```no_run
/// # use hapto_host::layout::Stereo;
/// # use hapto_host::{
/// #     AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
/// # };
/// # use hapto_params::{Declarer, Params};
/// # #[derive(Clone)]
/// # struct NoParams;
/// # impl Params for NoParams {
/// #     fn declare(_: &mut Declarer) -> Self {
/// #         NoParams
/// #     }
/// # }
/// # struct Pass;
/// # impl Processor for Pass {
/// #     type Layout = Stereo;
/// #     fn process(&mut self, _: Block<'_, Stereo>) -> Status {
/// #         Status::Continue
/// #     }
/// # }
/// # struct MyPlugin;
/// # impl Plugin for MyPlugin {
/// #     const INFO: PluginInfo = PluginInfo {
/// #         name: "My Plugin", vendor: "Me", url: "", email: "", description: "",
/// #         version: "0.1.0", id: "com.example.my-plugin", vst3_class_id: [0; 16],
/// #         au_codes: AuCodes { subtype: *b"mypl", manufacturer: *b"Exmp" },
/// #         category: Category::Effect, features: &[], layouts: &[],
/// #         midi_input: false, midi_output: false, midi_groups: 1,
/// #         note_controllers: &[],
/// #         registered_controllers: &[],
/// #     };
/// #     type Params = NoParams;
/// #     type Processor = Pass;
/// #     fn new(_: NoParams, _: Parts) -> Self {
/// #         MyPlugin
/// #     }
/// #     fn activate(&mut self, _: &ProcessSetup) -> Pass {
/// #         Pass
/// #     }
/// # }
/// fn main() -> std::process::ExitCode {
///     hapto_standalone::main::<MyPlugin>()
/// }
/// ```
pub fn main<P: Plugin>() -> ExitCode {
    App::<P>::new().run()
}

/// `P` as an app, with its MIDI devices and its audio system set in code.
///
/// A plugin that takes MIDI reads the inputs that a filter passes, every
/// one by default, and a plugin that sends MIDI sends to the outputs that a
/// filter passes, none by default. The app calls each filter with each
/// device that the system lists, now and later, and the devices that pass
/// open as they come and close as they go, each with a line.
///
/// A plugin that names a MIDI-CI identity and takes MIDI replies to MIDI-CI,
/// and its processor reads none of the MIDI-CI that the devices send on
/// the first group.
/// For it, the app also opens the output that pairs with each open input,
/// whatever the outputs' filter says, and sends each reply to the output
/// that pairs with the input that its inquiry came on. On WinMM, which lets
/// one app at a time open a device, the app then holds each such output from
/// other apps, such as a DAW. A third filter,
/// [`with_midi_ci_outputs`](Self::with_midi_ci_outputs), can refuse such an
/// output, and passes every one by default. The plugin's own MIDI goes only
/// to the outputs that the outputs' filter passes.
///
/// [`with_midi_api`](Self::with_midi_api) sets the API that the app reaches
/// MIDI devices through, and [`with_midi_name`](Self::with_midi_name) the
/// name that the system's MIDI tools show for the app.
/// [`with_endpoint`](Self::with_endpoint) offers other apps a MIDI 2.0
/// endpoint of the app's own, which the app opens as one more device that
/// no filter decides.
/// [`with_audio`](Self::with_audio) sets the audio system that the app plays
/// through when its command line names none. [`main`] is
/// `App::<P>::new().run()`.
///
/// # Examples
///
/// A plugin crate's `src/bin/standalone.rs`, which reads one keyboard and
/// sends to a virtual port:
///
/// ```no_run
/// # use hapto_host::layout::Stereo;
/// # use hapto_host::{
/// #     AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
/// # };
/// # use hapto_params::{Declarer, Params};
/// # #[derive(Clone)]
/// # struct NoParams;
/// # impl Params for NoParams {
/// #     fn declare(_: &mut Declarer) -> Self {
/// #         NoParams
/// #     }
/// # }
/// # struct Pass;
/// # impl Processor for Pass {
/// #     type Layout = Stereo;
/// #     fn process(&mut self, _: Block<'_, Stereo>) -> Status {
/// #         Status::Continue
/// #     }
/// # }
/// # struct MyPlugin;
/// # impl Plugin for MyPlugin {
/// #     const INFO: PluginInfo = PluginInfo {
/// #         name: "My Plugin", vendor: "Me", url: "", email: "", description: "",
/// #         version: "0.1.0", id: "com.example.my-plugin", vst3_class_id: [0; 16],
/// #         au_codes: AuCodes { subtype: *b"mypl", manufacturer: *b"Exmp" },
/// #         category: Category::Effect, features: &[], layouts: &[],
/// #         midi_input: true, midi_output: true, midi_groups: 1,
/// #         note_controllers: &[],
/// #         registered_controllers: &[],
/// #     };
/// #     type Params = NoParams;
/// #     type Processor = Pass;
/// #     fn new(_: NoParams, _: Parts) -> Self {
/// #         MyPlugin
/// #     }
/// #     fn activate(&mut self, _: &ProcessSetup) -> Pass {
/// #         Pass
/// #     }
/// # }
/// fn main() -> std::process::ExitCode {
///     let app = hapto_standalone::App::<MyPlugin>::new()
///         .with_midi_inputs(|device| device.name().contains("Xkey"))
///         .with_midi_outputs(|device| device.name().starts_with("loopMIDI"));
///     // WinMM on Windows, even where Windows MIDI Services is available.
///     #[cfg(windows)]
///     let app = app.with_midi_api(hapto_standalone::MidiApi::Winmm);
///     // ALSA on Linux, even where PipeWire is running.
///     #[cfg(target_os = "linux")]
///     let app = app.with_audio("ALSA");
///     app.run()
/// }
/// ```
pub struct App<P: Plugin> {
    filters: Filters,
    midi_ci_outputs: MidiCiOutputs,
    audio: Option<String>,
    midi_api: Option<MidiApi>,
    midi_name: Option<String>,
    endpoint: Option<Endpoint>,
    plugin: PhantomData<fn() -> P>,
}

impl<P: Plugin> std::fmt::Debug for App<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("plugin", &P::INFO.name)
            .field("audio", &self.audio)
            .field("midi_api", &self.midi_api)
            .field("midi_name", &self.midi_name)
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl<P: Plugin> Default for App<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: Plugin> App<P> {
    /// Returns `P` as an app that opens every MIDI input, for a plugin that
    /// takes MIDI, and plays through the default audio system. It opens no
    /// output for the plugin's own MIDI, and for a plugin that replies to
    /// MIDI-CI the output that pairs with each open input, as [`App`] says.
    pub fn new() -> Self {
        App {
            filters: Filters::default(),
            midi_ci_outputs: MidiCiOutputs::default(),
            audio: None,
            midi_api: None,
            midi_name: None,
            endpoint: None,
            plugin: PhantomData,
        }
    }

    /// Sets the audio system that the app plays through when the command
    /// line's `--audio` names none, as [`App`]'s example does. `system` is
    /// matched in any case, and is one of the cpal hosts available on the
    /// system, such as `"ALSA"` or `"WASAPI"`, or `"PipeWire"` in a Linux
    /// build with the `pipewire` feature. Without this call, the app plays
    /// through PipeWire if it was built with that feature and PipeWire is
    /// running with an audio output, and through the system's default
    /// otherwise.
    ///
    /// The app checks the name as it starts. If no audio system has that
    /// name, the app fails with an error that lists the available names.
    #[must_use]
    pub fn with_audio(mut self, system: impl Into<String>) -> Self {
        self.audio = Some(system.into());
        self
    }

    /// Opens only the MIDI inputs that `filter` passes, for a plugin that
    /// takes MIDI.
    ///
    /// In the dev host, the MIDI tab's switch for an input overrides this
    /// filter, and the session keeps the switch.
    #[must_use]
    pub fn with_midi_inputs(
        mut self,
        filter: impl Fn(&Device) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.filters.inputs = std::sync::Arc::new(filter);
        self
    }

    /// Opens the MIDI outputs that `filter` passes, for a plugin that sends
    /// MIDI, and sends the plugin's own MIDI to them.
    ///
    /// Without a filter the app sends the plugin's own MIDI to no output,
    /// because sending it to every one would loop it back to the plugin
    /// through a virtual port that is both an input and an output, and drive
    /// gear that nobody chose to drive. Opening every output would also hold
    /// every port from other apps.
    ///
    /// This filter decides only where the plugin's own MIDI goes. For a
    /// plugin that replies to MIDI-CI, the app also opens the output that
    /// pairs with each open input, whatever this filter says, and
    /// [`with_midi_ci_outputs`](Self::with_midi_ci_outputs) decides which of
    /// those outputs open and get MIDI-CI's replies.
    ///
    /// In the dev host, the MIDI tab's switch for an output overrides this
    /// filter, and the session keeps the switch.
    #[must_use]
    pub fn with_midi_outputs(
        mut self,
        filter: impl Fn(&Device) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.filters.outputs = std::sync::Arc::new(filter);
        self
    }

    /// Opens the output that pairs with an open input, and sends MIDI-CI's
    /// replies to it, only if `filter` passes the output, for a plugin that
    /// replies to MIDI-CI.
    ///
    /// Without this filter the app opens every such output, so MIDI-CI works
    /// with every device that has an input and an output. The app calls the
    /// filter with the output that pairs with each open input, as it calls
    /// the other filters, now and for each device that appears later.
    ///
    /// Refuse an output that should stay free for other apps, such as a
    /// DAW's port on WinMM, which lets one app at a time open a device. An
    /// input whose paired output the filter refuses is treated as one with no
    /// open paired output. Its MIDI-CI still doesn't reach the plugin's
    /// processor, its replies go nowhere, and a line on the terminal says
    /// why. An output that [`with_midi_outputs`](Self::with_midi_outputs)
    /// passes still opens and gets the plugin's own MIDI, but none of
    /// MIDI-CI's replies.
    ///
    /// The dev host opens no output for MIDI-CI's replies, so it doesn't
    /// call this filter.
    ///
    /// # Examples
    ///
    /// A plugin crate's `src/bin/standalone.rs`, which reads every input and
    /// replies to MIDI-CI on one keyboard's output alone, so the app holds no
    /// other output from other apps:
    ///
    /// ```no_run
    /// # use hapto_host::ci::Identity;
    /// # use hapto_host::layout::StereoOut;
    /// # use hapto_host::{
    /// #     AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
    /// # };
    /// # use hapto_params::{Declarer, Params};
    /// # #[derive(Clone)]
    /// # struct NoParams;
    /// # impl Params for NoParams {
    /// #     fn declare(_: &mut Declarer) -> Self {
    /// #         NoParams
    /// #     }
    /// # }
    /// # struct Silent;
    /// # impl Processor for Silent {
    /// #     type Layout = StereoOut;
    /// #     fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
    /// #         Status::Continue
    /// #     }
    /// # }
    /// # struct MyPlugin;
    /// # impl Plugin for MyPlugin {
    /// #     const INFO: PluginInfo = PluginInfo {
    /// #         name: "My Plugin", vendor: "Me", url: "", email: "", description: "",
    /// #         version: "0.1.0", id: "com.example.my-plugin", vst3_class_id: [0; 16],
    /// #         au_codes: AuCodes { subtype: *b"mypl", manufacturer: *b"Exmp" },
    /// #         category: Category::Instrument, features: &[], layouts: &[],
    /// #         midi_input: true, midi_output: false, midi_groups: 1,
    /// #         note_controllers: &[],
    /// #         registered_controllers: &[],
    /// #     };
    /// #     const MIDI_CI: Option<Identity> = Some(Identity {
    /// #         manufacturer: [0x7D, 0, 0], family: 1, model: 1, revision: [0, 1, 0, 0],
    /// #     });
    /// #     type Params = NoParams;
    /// #     type Processor = Silent;
    /// #     fn new(_: NoParams, _: Parts) -> Self {
    /// #         MyPlugin
    /// #     }
    /// #     fn activate(&mut self, _: &ProcessSetup) -> Silent {
    /// #         Silent
    /// #     }
    /// # }
    /// fn main() -> std::process::ExitCode {
    ///     hapto_standalone::App::<MyPlugin>::new()
    ///         .with_midi_ci_outputs(|device| device.name().contains("Xkey"))
    ///         .run()
    /// }
    /// ```
    #[must_use]
    pub fn with_midi_ci_outputs(
        mut self,
        filter: impl Fn(&Device) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.midi_ci_outputs.0 = std::sync::Arc::new(filter);
        self
    }

    /// Sets the API that the app reaches MIDI devices through, in place of the
    /// best one that the computer has.
    ///
    /// With [`MidiApi::Winmm`], an app on Windows stays on WinMM even where
    /// Windows MIDI Services is available. For a plugin that takes or sends
    /// MIDI, the app checks the API as it starts, and fails with the reason if
    /// the computer can't reach MIDI devices through `api`.
    #[must_use]
    pub fn with_midi_api(mut self, api: MidiApi) -> Self {
        self.midi_api = Some(api);
        self
    }

    /// Sets the name that the system's MIDI tools show for the app, in place
    /// of the plugin's name, through [`hapto_midi_devices::set_app_name`]. A
    /// name that the app has set through that call itself stays.
    #[must_use]
    pub fn with_midi_name(mut self, name: impl Into<String>) -> Self {
        self.midi_name = Some(name.into());
        self
    }

    /// Offers other apps on the computer, such as a DAW, `endpoint`, a MIDI
    /// 2.0 endpoint of the app's own, for a plugin that takes or sends MIDI.
    ///
    /// A DAW lists the endpoint as it lists a device, with its name, function
    /// blocks, product instance id and device identity, which
    /// [`Endpoint`] fills in from the plugin. What the DAW plays to it reaches
    /// the plugin as a device's MIDI does, and for a plugin that replies to
    /// MIDI-CI, the replies to what came on the endpoint go back out on it.
    /// The plugin's own MIDI goes out on it too. The app opens the endpoint
    /// whatever the filters say, as the author's own choice, and never calls
    /// a filter with it. The app's own list leaves the endpoint out, so the
    /// app never reads back what it sends there.
    ///
    /// The endpoint goes when the app ends. When the system's MIDI service
    /// restarts and removes it, the app makes it again. Where it can't be
    /// made, a line says why and the app runs without it:
    ///
    /// - On Windows, the app makes it through Windows MIDI Services, which
    ///   needs Windows 11 25H2 or later and the service's API, as
    ///   [`with_midi_api`](Self::with_midi_api) says. It works whichever API
    ///   the app's devices are read through, and the service also makes MIDI
    ///   1.0 ports for it, which apps on WinMM open.
    /// - On macOS, it needs macOS 15 or later.
    /// - Linux has none yet.
    ///
    /// The dev host, `--host`, offers no endpoint.
    ///
    /// # Panics
    ///
    /// [`run`](Self::run) panics, with what to change, for a plugin that
    /// takes and sends no MIDI, and when what `endpoint` gives can't be
    /// declared, as [`Endpoint`] lists.
    ///
    /// # Examples
    ///
    /// A plugin crate's `src/bin/standalone.rs`, which offers the plugin to
    /// a DAW as a MIDI 2.0 device, and opens none of the computer's own:
    ///
    /// ```no_run
    /// # use hapto_host::layout::StereoOut;
    /// # use hapto_host::{
    /// #     AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
    /// # };
    /// # use hapto_params::{Declarer, Params};
    /// # #[derive(Clone)]
    /// # struct NoParams;
    /// # impl Params for NoParams {
    /// #     fn declare(_: &mut Declarer) -> Self {
    /// #         NoParams
    /// #     }
    /// # }
    /// # struct Silent;
    /// # impl Processor for Silent {
    /// #     type Layout = StereoOut;
    /// #     fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
    /// #         Status::Continue
    /// #     }
    /// # }
    /// # struct MyPlugin;
    /// # impl Plugin for MyPlugin {
    /// #     const INFO: PluginInfo = PluginInfo {
    /// #         name: "My Plugin", vendor: "Me", url: "", email: "", description: "",
    /// #         version: "0.1.0", id: "com.example.my-plugin", vst3_class_id: [0; 16],
    /// #         au_codes: AuCodes { subtype: *b"mypl", manufacturer: *b"Exmp" },
    /// #         category: Category::Instrument, features: &[], layouts: &[],
    /// #         midi_input: true, midi_output: false, midi_groups: 1,
    /// #         note_controllers: &[],
    /// #         registered_controllers: &[],
    /// #     };
    /// #     type Params = NoParams;
    /// #     type Processor = Silent;
    /// #     fn new(_: NoParams, _: Parts) -> Self {
    /// #         MyPlugin
    /// #     }
    /// #     fn activate(&mut self, _: &ProcessSetup) -> Silent {
    /// #         Silent
    /// #     }
    /// # }
    /// use hapto_standalone::{App, Endpoint};
    ///
    /// fn main() -> std::process::ExitCode {
    ///     App::<MyPlugin>::new()
    ///         .with_midi_inputs(|_| false)
    ///         .with_endpoint(Endpoint::new())
    ///         .run()
    /// }
    /// ```
    #[must_use]
    pub fn with_endpoint(mut self, endpoint: Endpoint) -> Self {
        self.endpoint = Some(endpoint);
        self
    }

    /// Reads the command line and runs the app until its window closes.
    ///
    /// Returns the exit code, which is failure, with the reason printed, if
    /// the app couldn't run.
    ///
    /// Put nothing after this call that has to run, and keep nothing in
    /// `main` that has to drop. On Windows this never returns: once the app
    /// has saved and closed everything, it ends the process with the exit code
    /// itself, because a process that has used WinMM can otherwise hang for
    /// good when it exits just as a MIDI device leaves. On macOS the app menu's
    /// Quit ends the process before this returns.
    pub fn run(self) -> ExitCode {
        end(run(self).unwrap_or_else(|reason| {
            eprintln!("{reason:#}");
            FAILURE
        }))
    }
}

/// The exit code of an app that ran.
#[cfg(hapto_app)]
const SUCCESS: u8 = 0;

/// The exit code of an app that couldn't run.
const FAILURE: u8 = 1;

/// Ends the process with `code`, and runs no DLL's cleanup.
///
/// WinMM's driver has Windows tell it of the devices that come and go, and
/// stops that only in its cleanup, which waits for a notice that is under way.
/// By then the exit has ended the notice's thread, so the wait never ends.
///
/// What a `print!` left on stdout without the line's end is lost. Writing it
/// out could wait for good too, for a thread that writes to a pipe that nobody
/// reads.
#[cfg(windows)]
#[allow(unsafe_code, reason = "a system boundary: the block says why it holds")]
fn end(code: u8) -> ExitCode {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

    // SAFETY: `GetCurrentProcess` has no conditions, and its handle to this
    // process has every right.
    unsafe { TerminateProcess(GetCurrentProcess(), code.into()) };
    // Windows refused, so the process ends as any other does.
    ExitCode::from(code)
}

/// Returns `code` for `main` to end the process with.
#[cfg(not(windows))]
fn end(code: u8) -> ExitCode {
    ExitCode::from(code)
}

/// Runs the app as its command line says, and returns the exit code.
#[cfg(hapto_app)]
fn run<P: Plugin>(app: App<P>) -> anyhow::Result<u8> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", options::USAGE);
        return Ok(SUCCESS);
    }
    let mut options = match options::Command::parse(args)? {
        options::Command::WriteBindings(folder) => {
            page_bindings::write::<P>(&folder)?;
            return Ok(SUCCESS);
        }
        options::Command::Run(options) => options,
    };
    options.audio = options.audio.or(app.audio);
    // The call returns an error if the app has set a name itself, and that
    // name stays.
    let name = app.midi_name.as_deref().unwrap_or(P::INFO.name);
    let _ = hapto_midi_devices::set_app_name(name);
    if app.endpoint.is_some() {
        assert!(
            P::INFO.midi_input || P::INFO.midi_output,
            "{}: App::with_endpoint offers a MIDI 2.0 endpoint for a plugin that takes or sends \
             MIDI, and this one does neither; remove the call, or set PluginInfo::midi_input or \
             midi_output",
            P::INFO.name
        );
        if options.host {
            eprintln!(
                "{}: the dev host offers no MIDI 2.0 endpoint, but the app without --host does",
                P::INFO.name
            );
        }
    }
    if options.host {
        #[cfg(hapto_dev_host)]
        return dev_host::run::<P>(&options, &app.filters, app.midi_api);
        #[cfg(not(hapto_dev_host))]
        anyhow::bail!("--host needs hapto-standalone's dev-host feature");
    }
    let midi = app::MidiSetup {
        filters: app.filters,
        ci_outputs: app.midi_ci_outputs,
        api: app.midi_api,
        endpoint: app.endpoint,
        name: name.to_owned(),
    };
    app::run::<P>(&options, midi)
}

#[cfg(not(hapto_app))]
fn run<P: Plugin>(_app: App<P>) -> anyhow::Result<u8> {
    Err(anyhow::anyhow!(
        "{}: the standalone app doesn't run on {} yet",
        P::INFO.name,
        std::env::consts::OS
    ))
}
