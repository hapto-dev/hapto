//! The mistakes in a plugin's per-note controllers that fail its build, as
//! doc tests, one through each exporter's macro.
//!
//! Each `compile_fail` example sits beside a twin that has the mistake fixed
//! and compiles. A `compile_fail` example passes on any error at all, so the
//! twin and the error code show that the error is the failed evaluation of a
//! constant. Each example is the gain plugin with MIDI input and per-note
//! controllers of its own.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// A per-note controller declared twice, which `export_cabi!` refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::NoteController;
/// struct Bowed(Gain);
///
/// impl Plugin for Bowed {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         note_controllers: &[
///             NoteController::registered(12),
///             NoteController::registered(12),
///         ],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Bowed(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Bowed);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::NoteController;
/// struct Bowed(Gain);
///
/// impl Plugin for Bowed {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         note_controllers: &[
///             NoteController::registered(12),
///             NoteController::assignable(12, "Bow Pressure"),
///         ],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Bowed(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Bowed);
/// ```
#[cfg(feature = "cabi")]
struct Twice;

/// Per-note controllers in a plugin that takes no MIDI, which
/// `export_vst3!` refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::NoteController;
/// struct Bowed(Gain);
///
/// impl Plugin for Bowed {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: false,
///         note_controllers: &[NoteController::registered(12)],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Bowed(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_vst3!(Bowed);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::NoteController;
/// struct Bowed(Gain);
///
/// impl Plugin for Bowed {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         note_controllers: &[NoteController::registered(12)],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Bowed(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_vst3!(Bowed);
/// ```
#[cfg(feature = "vst3")]
struct WithoutMidi;

/// A registered number that MIDI 2.0 reserves, which `export_au!` refuses
/// through the plugin's `INFO`, on every system.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::NoteController;
/// struct Bowed(Gain);
///
/// impl Plugin for Bowed {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         note_controllers: &[NoteController::registered(64)],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Bowed(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_au!(Bowed);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::NoteController;
/// struct Bowed(Gain);
///
/// impl Plugin for Bowed {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         note_controllers: &[NoteController::registered(15)],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Bowed(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_au!(Bowed);
/// ```
#[cfg(feature = "au")]
struct Reserved;
