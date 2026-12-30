//! The plugin as every host sees it.
//!
//! A plugin implements [`Plugin`] once, with no knowledge of any format. An
//! exporter, a module behind the cargo feature of its name, projects it into
//! one format, as a thin shell over the core all exporters share: the `vst3`
//! module natively, the `au` module natively as Audio Units version 2 on
//! macOS, the `cabi` module as a C ABI plus a generated header, and the
//! `standalone` module for an app of the plugin's own, with no host. One
//! generic JUCE adapter turns the C ABI into AUv3, AAX and hosting.
//!
//! Hapto builds each instance's [`Parts`], its parameter set, session and
//! saved state, from the plugin's declarations, and hands them to
//! [`Plugin::new`]. The audio thread gets each block as a [`Block`] in
//! [`Processor::process`], whose [`Audio`] is in the processor's own
//! [layout](layout::Layout), and reads the parameters the plugin handed its
//! processor.
//!
//! What a host reads before creating an instance is [`PluginInfo`]. A plugin
//! that shows a window of its own hands out an [`Editor`] from
//! [`Plugin::editor`], which an exporter opens inside the host's. Its page
//! calls the functions of the impl block that [`commands`] marks, which the
//! plugin names in [`Plugin::COMMANDS`], and shows the values of a struct
//! that derives [`ValueFields`], which the plugin names in
//! [`Plugin::VALUES`]. What a plugin loads for its processor, such as a sample,
//! goes through a [`Handoff`].
//! [`SavedState`] is the saved block, the plugin's parameters and session as
//! one JSON object, saved and loaded from any thread but audio.
//!
//! Invariants:
//!
//! - The main thread owns the plugin ([`Plugin`] says which thread that
//!   is) and builds its [`Processor`] at activation, allocating everything
//!   the audio thread will touch up front. The audio thread then owns the
//!   processor and never allocates, locks or makes a system call, except
//!   while a panic unwinds.
//! - `unsafe` is denied workspace-wide. Only the exporters and the
//!   `boundary`, `engine` and `faults` modules they share allow it, with a
//!   `// SAFETY:` comment on every block.
//!
//! # Examples
//!
//! A plugin is one [`Plugin`] impl and, at the root of its crate, an export
//! macro for each format that it ships in: `export_vst3!` for a VST3 module,
//! `export_au!` for an Audio Unit, or `export_cabi!` for the JUCE adapter's
//! static library.
//! [`Plugin::idle`]'s example adds undo and MIDI learn.
//!
//! ```no_run,standalone_crate
//! use hapto_host::layout::Stereo;
//! use hapto_host::{
//!     AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
//!     db_to_gain,
//! };
//! use hapto_params::{Declarer, Float, FloatDecl, Params};
//!
//! /// The parameters, each declared where it is held.
//! #[derive(Clone)]
//! struct GainParams {
//!     gain: Float,
//! }
//!
//! impl Params for GainParams {
//!     fn declare(p: &mut Declarer) -> Self {
//!         GainParams {
//!             gain: p.add(FloatDecl::new("gain", "Gain", -24.0..=24.0, 0.0).with_unit("dB")),
//!         }
//!     }
//! }
//!
//! /// The audio-thread half: scales both channels by the gain.
//! struct Level(GainParams);
//!
//! impl Processor for Level {
//!     type Layout = Stereo;
//!
//!     fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
//!         let gain = db_to_gain(self.0.gain.get());
//!         for [left, right] in block.audio.frames_mut() {
//!             *left *= gain;
//!             *right *= gain;
//!         }
//!         Status::Continue
//!     }
//! }
//!
//! /// The main-thread half: it keeps the parameters Hapto declared for it.
//! struct Gain {
//!     params: GainParams,
//! }
//!
//! impl Plugin for Gain {
//!     const INFO: PluginInfo = PluginInfo {
//!         name: "Gain",
//!         vendor: "Example",
//!         url: "",
//!         email: "",
//!         description: "",
//!         version: "0.1.0",
//!         id: "dev.example.gain",
//!         // A real plugin needs its own fixed, unique id here.
//!         vst3_class_id: [0; 16],
//!         au_codes: AuCodes { subtype: *b"gain", manufacturer: *b"Exmp" },
//!         category: Category::Effect,
//!         features: &[],
//!         // A processor in a typed layout runs at that layout's own width.
//!         layouts: &[],
//!         midi_input: false,
//!         midi_output: false,
//!         midi_groups: 1,
//!         note_controllers: &[],
//!         registered_controllers: &[],
//!     };
//!     type Params = GainParams;
//!     type Processor = Level;
//!
//!     fn new(params: GainParams, _parts: Parts) -> Self {
//!         Gain { params }
//!     }
//!
//!     // Everything the audio thread will touch is built here, on the main thread.
//!     fn activate(&mut self, _setup: &ProcessSetup) -> Level {
//!         Level(self.params.clone())
//!     }
//! }
//!
//! // At the root of the plugin's `cdylib` crate.
//! # #[cfg(all(feature = "vst3", any(windows, target_os = "macos")))]
//! hapto_host::export_vst3!(Gain);
//! ```

// The nightly real-time sanitizer lane marks the audio thread's entry points.
#![cfg_attr(hapto_rtsan, feature(sanitize))]
// docs.rs shows which feature each gated item needs.
#![cfg_attr(docsrs, feature(doc_cfg))]

pub mod async_runtime;
#[cfg(hapto_au)]
#[cfg_attr(docsrs, doc(cfg(feature = "au")))]
#[allow(unsafe_code, reason = "a host boundary: every block says why it holds")]
pub mod au;
#[cfg(feature = "au")]
mod au_export;
mod audio;
mod bundle;
mod commands;
mod controllers;
mod data_folder;
mod editor;
mod handle;
mod handoff;
mod info;
pub mod ipc;
mod key_set;
mod mailbox;
#[cfg(hapto_main_thread)]
#[allow(unsafe_code, reason = "a host boundary: every block says why it holds")]
mod main_thread;
mod menu;
mod midi_sender;
mod parts;
mod plugin;
mod presets;
mod report;
mod spans;
mod state;
mod typescript;
mod values;

// The core every exporter shares: an exporter drives it, and nothing else
// does.
#[allow(unsafe_code, reason = "a host boundary: every block says why it holds")]
#[cfg_attr(
    not(any(feature = "vst3", feature = "cabi", feature = "standalone", test)),
    expect(dead_code, reason = "only an exporter drives the core")
)]
mod boundary;
#[cfg(feature = "cabi")]
#[cfg_attr(docsrs, doc(cfg(feature = "cabi")))]
#[allow(unsafe_code, reason = "a host boundary: every block says why it holds")]
pub mod cabi;
#[allow(unsafe_code, reason = "a host boundary: every block says why it holds")]
#[cfg_attr(
    not(hapto_exporter),
    expect(dead_code, reason = "only an exporter drives the engine")
)]
mod engine;
#[allow(unsafe_code, reason = "a host boundary: every block says why it holds")]
#[cfg_attr(
    not(hapto_exporter),
    expect(dead_code, reason = "only an exporter drives the core")
)]
mod faults;
#[cfg(feature = "test-host")]
#[cfg_attr(docsrs, doc(cfg(feature = "test-host")))]
pub mod play;
#[cfg(feature = "standalone")]
#[cfg_attr(docsrs, doc(cfg(feature = "standalone")))]
#[allow(unsafe_code, reason = "a host boundary: every block says why it holds")]
pub mod standalone;
#[cfg(feature = "vst3")]
#[cfg_attr(docsrs, doc(cfg(feature = "vst3")))]
#[allow(unsafe_code, reason = "a host boundary: every block says why it holds")]
pub mod vst3;

// Inlined: `Event` and `EventList` are `hapto_ump`'s, shown here as this
// crate's, so a plugin needs no `hapto_ump` import for its blocks.
#[doc(inline)]
pub use audio::{Block, Event, EventList, MAX_EVENTS, MAX_FRAMES, ProcessSetup, Status};
pub use boundary::{ParentWindow, SystemMenu};
pub use bundle::{module_file, resources_folder};
pub use commands::{CommandMethods, Commands};
pub use controllers::ListedController;
pub use handle::{Ended, PluginHandle};
pub use handoff::{Handoff, HandoffReceiver};
pub use key_set::KeySet;
// Public only so that the standalone app and the WebView use the same data
// folder.
#[doc(hidden)]
pub use data_folder::{NoDataFolder, data_folder, plugin_folder, runtime_folder};
pub use editor::{Editor, EditorParts, Size};
#[cfg(hapto_exporter)]
pub use faults::boundary_faults;
#[doc(hidden)]
pub use faults::report_line;
#[doc(hidden)]
pub use menu::{Chosen, Menu, Menus};
pub use menu::{ContextMenu, HostMenus, MenuItem};
// Public only so that the standalone app writes the page's bindings.
#[doc(hidden)]
pub use typescript::page_bindings;
pub use values::{ValueFields, Values};
// Inlined: a block's audio is `hapto_audio`'s, shown here as this crate's.
#[doc(inline)]
pub use hapto_audio::{AddSample, Audio, AudioBuf, Frame, Smoother, db_to_gain, layout};
/// MIDI's Capability Inquiry: the identity, the profiles, the report's
/// kinds and the messages that a plugin's [`Plugin::MIDI_CI`],
/// [`Plugin::MIDI_REPORT`], its profile methods and
/// [`Processor::report`] use.
pub use hapto_ci as ci;
/// Makes a struct of a plugin's [`Value`](hapto_params::Value)s and
/// [`LiveValue`](hapto_params::LiveValue)s the values of its page, each keyed
/// by its field's name, by writing the trait [`ValueFields`] for it.
/// [`Values`] shows a plugin that names them.
///
/// # Examples
///
/// ```
/// use hapto_host::{ValueFields, Values};
/// use hapto_params::Value;
///
/// /// The values that the page shows.
/// #[derive(ValueFields)]
/// struct PanelValues {
///     /// The document's title.
///     title: Value<String>,
/// }
///
/// const VALUES: Values = Values::fields::<PanelValues>();
/// assert_eq!(VALUES.keys().collect::<Vec<_>>(), ["title"]);
/// ```
pub use hapto_macros::ValueFields;
/// Makes the functions of a plugin's impl block the commands that its page
/// calls, which the plugin then names in [`Plugin::COMMANDS`] with
/// [`Commands::methods`].
///
/// Each function of the block is a command, under its own name, so the block is
/// the page's API, and helpers go in another impl block. A plugin has one such
/// block. A plain command takes `&mut self`, `&self` or no receiver, runs at
/// the plugin's tick as [`Plugin::COMMANDS`] says, and returns at once. An
/// async command runs for as long as it needs, as below.
///
/// - **Arguments.** The page sends them as an object keyed by the parameter
///   names, `{ path: "kick.wav" }`, and sends nothing for a command that takes
///   none. Each parameter's type is owned, and serde decodes it, so a `String`
///   takes the place of a `&str`. A [`PluginHandle<Self>`](PluginHandle) is
///   passed in by Hapto, and the page sends nothing for it, and an
///   [`ipc::Channel<T>`](ipc::Channel) is one that the page passes. An `Option`
///   parameter may be left out, and reads as `None`. An argument that doesn't
///   fit, or one with no parameter, fails the call.
/// - **Result.** A command returns a value that serde encodes, or a
///   `Result<T, E>` whose `T` it encodes and whose `E` is `Display`. An
///   `Err`'s text rejects the page's promise as an `Error`. An outcome that
///   the page acts on, such as a file that isn't there, belongs in `T`, as an
///   enum. A command that returns nothing resolves `null`. The page gets the
///   JSON text that serde writes for `T`, so a struct's fields come in the
///   order that it declares them, and a map's keys in the order that it
///   iterates them, which for a `HashMap` can change from one call to the
///   next.
/// - **TypeScript.** Each type that a command takes or returns must
///   implement `ts_rs::TS`. The standard types do, and a type of the
///   plugin's own derives it, so the plugin depends on `ts-rs = "12"`, the
///   version that Hapto uses. The standalone app writes the page's `Commands`
///   from them, with the first paragraph of each command's doc comment, so a
///   renamed function or a changed argument fails the page's type check.
///
/// A plain command runs inside the plugin's borrow, so one that shows a
/// modal dialog holds the plugin while the dialog is open. The host's calls
/// that need the plugin are refused meanwhile, as they are during
/// [`Plugin::idle`], and the page shows nothing new until the dialog closes.
///
/// Long work, such as loading a file, goes in an `async fn` command, whose
/// future runs on Hapto's [runtime](crate::async_runtime), as Tauri runs an
/// async command, so the code between its awaits never runs on the host's
/// threads. It takes no `self`, because the plugin is free while it waits. It
/// takes a [`PluginHandle<Self>`](PluginHandle) instead, whose
/// [`with`](PluginHandle::with) runs a closure with the plugin at its next
/// tick, and a closure there that shows a modal dialog holds the plugin as a
/// plain command does. A plain command may take a handle too, to hand to work
/// that outlives it. A command that takes an [`ipc::Channel<T>`](ipc::Channel)
/// streams messages to the page, which passes `new Channel<T>()` from
/// `@hapto/page`. The macro tells a handle and a channel by their types, so an
/// alias of either works. An async command's arguments are decoded at the tick,
/// and its result answers the call at the first tick after its future ends.
/// When the instance ends first, the command is aborted at its next `.await`.
/// The third example shows one, and [`Handoff`]'s shows one that loads a sample
/// for the processor.
///
/// The block's type must be the plugin, and for a block that isn't generic
/// the macro checks while compiling that its `impl Plugin` names the block,
/// so a forgotten `COMMANDS` fails to build. It refuses a block that is a
/// trait's impl or holds anything but functions, the attribute on a function
/// outside a block, and a command that is compiled only on some systems, that
/// is generic, `unsafe`, `extern` or variadic, that takes `self` by value or as
/// a typed `self`, or a parameter by pattern, by reference or as `impl Trait`,
/// or that returns `impl Trait`, and an async command that takes `self`. A
/// refused block stays as it was written, so the compiler reports only the
/// refusal. [`Driver::call`] calls a command as the page does, for a test.
///
/// A command has the same signature on every system, so the page's types are
/// the same everywhere. Code that differs between systems goes in a function
/// that has a version for each system, behind `#[cfg]`, and the command calls
/// it, as the second example shows. On a system that lacks a feature, that
/// system's version returns an error, and the page can hide the feature's
/// control when a command that says whether the feature is there returns
/// `false`.
///
/// # Examples
///
/// Two commands: one that locks the panel, which can fail, and one that
/// returns the plugin's version.
///
/// ```
#[doc = include_str!("../doc/commands.rs")]
/// use hapto_host::{Commands, Plugin};
///
/// struct Panel {
///     locked: bool,
/// }
///
/// #[hapto_host::commands]
/// impl Panel {
///     /// Locks the panel's controls.
///     pub fn lock(&mut self) -> Result<(), String> {
///         if self.locked {
///             return Err("the panel is locked already".into());
///         }
///         self.locked = true;
///         Ok(())
///     }
///
///     /// The plugin's version, for the page's footer.
///     pub fn version(&self) -> &'static str {
///         "1.0.0"
///     }
/// }
///
/// impl Plugin for Panel {
///     const COMMANDS: Commands<Self> = Commands::methods();
///     // ...
/// #   rest_of_plugin!(Panel { locked: false });
/// }
///
/// let names = Panel::COMMANDS.names().collect::<Vec<_>>();
/// assert_eq!(names, ["lock", "version"]);
/// ```
///
/// A command whose code differs between systems, here the folder that a sample
/// browser opens first, calls a function that has a version for each system.
///
/// ```
#[doc = include_str!("../doc/commands.rs")]
/// use hapto_host::{Commands, Plugin};
///
/// struct Sampler;
///
/// #[hapto_host::commands]
/// impl Sampler {
///     /// The folder that the sample browser opens first.
///     pub fn sample_folder(&self) -> Option<String> {
///         system::sample_folder()
///     }
/// }
///
/// #[cfg(target_os = "windows")]
/// mod system {
///     pub fn sample_folder() -> Option<String> {
///         let profile = std::env::var("USERPROFILE").ok()?;
///         Some(format!(r"{profile}\Music\Samples"))
///     }
/// }
///
/// #[cfg(target_os = "macos")]
/// mod system {
///     pub fn sample_folder() -> Option<String> {
///         let home = std::env::var("HOME").ok()?;
///         Some(format!("{home}/Music/Samples"))
///     }
/// }
///
/// #[cfg(not(any(target_os = "windows", target_os = "macos")))]
/// mod system {
///     pub fn sample_folder() -> Option<String> {
///         let home = std::env::var("HOME").ok()?;
///         Some(format!("{home}/.local/share/samples"))
///     }
/// }
///
/// impl Plugin for Sampler {
///     const COMMANDS: Commands<Self> = Commands::methods();
///     // ...
/// #   rest_of_plugin!(Sampler);
/// }
///
/// let names = Sampler::COMMANDS.names().collect::<Vec<_>>();
/// assert_eq!(names, ["sample_folder"]);
/// ```
///
/// An async command that reads a file away from the host's threads, reports its
/// progress, and keeps the file at the plugin's next tick:
///
/// ```
#[doc = include_str!("../doc/commands.rs")]
/// use hapto_host::async_runtime::spawn_blocking;
/// use hapto_host::ipc::Channel;
/// use hapto_host::{Commands, Driver, Plugin, PluginHandle};
///
/// struct Sampler {
///     samples: Vec<Vec<u8>>,
/// }
///
/// #[hapto_host::commands]
/// impl Sampler {
///     /// Loads the sample at `path`, and returns how many are loaded.
///     async fn load(
///         plugin: PluginHandle<Self>,
///         path: String,
///         progress: Channel<String>,
///     ) -> Result<usize, String> {
///         progress.send(format!("reading {path}"))?;
///         let bytes = spawn_blocking(move || std::fs::read(path)).await?;
///         let bytes = bytes.map_err(|error| error.to_string())?;
///         progress.send("keeping it".to_owned())?;
///         let count = plugin
///             .with(move |sampler| {
///                 sampler.samples.push(bytes);
///                 sampler.samples.len()
///             })
///             .await?;
///         Ok(count)
///     }
/// }
///
/// impl Plugin for Sampler {
///     const COMMANDS: Commands<Self> = Commands::methods();
///     // ...
/// #   rest_of_plugin!(Sampler { samples: Vec::new() });
/// }
///
/// // A test drives it as the plugin's ticks would.
/// let (params, parts) = Parts::for_plugin::<Sampler>()?;
/// let driver = Driver::of(&parts);
/// let mut sampler = Sampler::new(params, parts);
/// let args = serde_json::json!({
///     "path": "Cargo.toml",
///     "progress": "__CHANNEL__:1",
/// });
/// let loaded = driver.call(&mut sampler, "load", args);
/// assert_eq!(loaded, Ok(1.into()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub use hapto_macros::commands;
/// Writes a plugin's [`PluginInfo`]: who the plugin is from its manifest, and
/// what its code relies on from the fields the macro is given.
///
/// It reads the manifest of the crate it is used in. Its
/// `[package.metadata.hapto]` table gives the `name`, the `vendor`, the
/// vendor's `url` and `email`, the `id`, the `vst3-class-id` written as a
/// UUID, the `au-codes`, the `category` and the `features`: each of the last
/// two is a [`Category`] or [`Feature`] variant in kebab case, `effect` or
/// `pitch-shift`. The `url`, the `email` and the `features` may be left out,
/// for none. The package's own `version` and `description` are the plugin's.
/// The fields written in Rust are the rest of `PluginInfo`'s, the MIDI flags,
/// the [`midi_groups`](PluginInfo::midi_groups) it takes, the
/// [`note_controllers`](PluginInfo::note_controllers) it reads, the
/// [`registered_controllers`](PluginInfo::registered_controllers) it ties to
/// its parameters and, for a processor in [`AnyLayout`](layout::AnyLayout),
/// the [`layouts`](PluginInfo::layouts) it runs at, beside the code that
/// relies on them. Left out, `midi_groups` is 1, and `layouts`,
/// `note_controllers` and `registered_controllers` are empty.
///
/// Cargo reads no `[package.metadata]` table, so the macro checks this one
/// while compiling. It refuses a key the table does not take, a value of the
/// wrong type or form, a version that is not `major.minor.patch`, and a field
/// written in Rust that the manifest gives, each mistake with its line in the
/// manifest. A field written in neither place is the compiler's error, as in
/// any struct literal. A change to the manifest builds the crate again.
///
/// The table takes three keys that the macro doesn't use. `midi-ci` is for
/// [`midi_ci!`], which reads and checks it. `resources` is an array of the
/// files and folders that `cargo hapto build` copies into the plugin's
/// bundles, and `cargo hapto dev` beside the app that it runs, where
/// [`resources_folder`] finds them. The macro only checks that it is an
/// array of paths. `standalone` says whether the plugin's standalone app
/// ships, so that `cargo hapto build` lays it out too. The macro only checks
/// that it is `true` or `false`.
///
/// # Examples
///
/// This crate's own manifest holds the table the example reads:
///
/// ```toml
/// [package.metadata.hapto]
/// name = "Tone"
/// vendor = "Example"
/// url = "https://example.com"
/// id = "com.example.tone"
/// vst3-class-id = "8f3c2a71-5d0e-4b96-a1c4-7e25d9b03f68"
/// au-codes = { subtype = "tone", manufacturer = "Exmp" }
/// category = "effect"
/// features = ["equalizer"]
/// ```
///
/// ```
/// use hapto_host::layout::Width;
/// use hapto_host::{Category, Feature, PluginInfo};
///
/// const INFO: PluginInfo = hapto_host::manifest_info! {
///     layouts: &[Width::STEREO, Width::MONO],
///     midi_input: false,
///     midi_output: false,
/// };
/// assert_eq!((INFO.name, INFO.email), ("Tone", ""));
/// assert_eq!(INFO.au_codes.subtype, *b"tone");
/// assert_eq!((INFO.category, INFO.features), (Category::Effect, &[Feature::Equalizer][..]));
/// assert_eq!(INFO.version, env!("CARGO_PKG_VERSION"));
/// ```
#[cfg(feature = "manifest")]
#[cfg_attr(docsrs, doc(cfg(feature = "manifest")))]
pub use hapto_macros::manifest_info;
/// Writes a plugin's [`MIDI_CI`](Plugin::MIDI_CI) identity from the
/// `midi-ci` key of its manifest's `[package.metadata.hapto]`, or `None`
/// when the manifest has no such key.
///
/// The key names the SysEx manufacturer ID, one byte from `0x01` to `0x7D`
/// or three that start with `0x00`, and the family and the model, each a
/// number of 14 bits. The software revision comes from the package's
/// version: major, minor and patch, and then the number at the end of a
/// pre-release, such as 3 for `1.0.0-beta.3`, or 0. The macro refuses a key
/// or a value that MIDI-CI can't carry while compiling, with its line in the
/// manifest, as [`manifest_info!`] does. A change to the manifest builds the
/// crate again.
///
/// `0x7D` is for non-commercial use, such as research, and MIDI-CI forbids
/// it on any product released to the public. `0x7C` may go on a released
/// product that earns nothing, directly or indirectly, and that uses only
/// what MIDI-CI standardizes. Any other released plugin needs its maker's
/// own ID.
///
/// # Examples
///
/// This crate's own manifest holds the key that the example reads:
///
/// ```toml
/// [package.metadata.hapto]
/// midi-ci = { manufacturer = [0x7D], family = 1, model = 2 }
/// ```
///
/// ```
/// use hapto_host::ci::Identity;
///
/// const MIDI_CI: Option<Identity> = hapto_host::midi_ci!();
/// let identity = MIDI_CI.ok_or("the manifest names an identity")?;
/// assert_eq!((identity.manufacturer, identity.family, identity.model), ([0x7D, 0, 0], 1, 2));
/// # Ok::<(), &str>(())
/// ```
#[cfg(feature = "manifest")]
#[cfg_attr(docsrs, doc(cfg(feature = "manifest")))]
pub use hapto_macros::midi_ci;
/// MIDI in musicians' terms: the messages that a block's [`Midi`] holds, and
/// their values.
pub use hapto_midi as midi;
pub use hapto_midi::{Message, Midi, MidiOut, Span, Spans};
pub use info::{AuCodes, Category, Feature, NoteController, PluginInfo, RegisteredController};
#[doc(hidden)]
pub use info::{check_info, first_width, widths};
pub use midi_sender::MidiSender;
pub use parts::{Driver, Maker, Parts};
pub use plugin::{Plugin, Processor, Tail};
pub use presets::{
    CurrentPreset, MidiProgram, Preset, PresetError, PresetLibrary, PresetRef, Presets,
    check_presets,
};
pub use report::MidiReport;
pub use state::{LoadError, MAX_STATE_BYTES, STATE_VERSION, SavedState};

/// Not for plugins: the items that the code written by [`commands`] and
/// [`ValueFields`] calls, and the trait that an editor binds a plugin's values
/// through.
#[doc(hidden)]
pub mod __private {
    pub use crate::commands::private::*;
    pub use crate::typescript::TypeScript;
    pub use crate::values::private::*;
}
