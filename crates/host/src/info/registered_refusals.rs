//! The mistakes in a plugin's registered controllers that fail its build, as
//! doc tests, through each exporter's macro.
//!
//! Each `compile_fail` example sits beside a twin that has the mistake fixed
//! and compiles. A `compile_fail` example passes on any error at all, and a
//! stable compiler doesn't check the error code that it names, so the twin,
//! which differs only in the mistake, shows that the mistake causes the
//! error. Each example is the gain plugin, which ties the 3D sound
//! controllers' gain (bank 0x3D, index 2) to its gain parameter, and it takes
//! MIDI input unless its mistake is that it doesn't. A key that names no
//! parameter fails as an instance is built, which the exporters' tests show.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// A registered controller declared twice, here tied to two keys, which
/// `export_cabi!` refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[
///             RegisteredController::new(0x3D, 2, "gain"),
///             RegisteredController::new(0x3D, 2, "level"),
///         ],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Spatial);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Spatial);
/// ```
#[cfg(feature = "cabi")]
struct Twice;

/// Registered controllers in a plugin that takes no MIDI, which
/// `export_vst3!` refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: false,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_vst3!(Spatial);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_vst3!(Spatial);
/// ```
#[cfg(feature = "vst3")]
struct WithoutMidi;

/// Two registered controllers tied to one parameter, which `export_au!`
/// refuses on every system. The second is the 3D sound controllers' gain at
/// maximum distance (index 5).
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[
///             RegisteredController::new(0x3D, 2, "gain"),
///             RegisteredController::new(0x3D, 5, "gain"),
///         ],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_au!(Spatial);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_au!(Spatial);
/// ```
#[cfg(feature = "au")]
struct OneParameter;

/// A bank past 127, which a plugin's `INFO` refuses while it compiles, so
/// `export_vst3!` never builds it.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0xBD, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_vst3!(Spatial);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_vst3!(Spatial);
/// ```
#[cfg(feature = "vst3")]
struct PastBank;

/// An index past 127, which a plugin's `INFO` refuses while it compiles, so
/// `export_cabi!` never builds it.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 0x82, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Spatial);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Spatial);
/// ```
#[cfg(feature = "cabi")]
struct PastIndex;

/// A registered controller without a key, which a plugin's `INFO` refuses
/// while it compiles, so `export_au!` never builds it.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_au!(Spatial);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_au!(Spatial);
/// ```
#[cfg(feature = "au")]
struct NoKey;

/// MIDI 1.0's null function (bank 127, index 127), which a plugin's `INFO`
/// refuses while it compiles, so `export_vst3!` never builds it.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(127, 127, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_vst3!(Spatial);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_vst3!(Spatial);
/// ```
#[cfg(feature = "vst3")]
struct NullFunction;

/// The MPE Profile's bipolar pressure (bank 0x20, index 0x20), which a
/// plugin's `INFO` refuses while it compiles, so `export_cabi!` never
/// builds it.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x20, 0x20, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Spatial);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Spatial);
/// ```
#[cfg(feature = "cabi")]
struct MpePressure;

/// A declaration in a plugin that takes no MIDI, which the standalone
/// exporter refuses as it builds the app, because an app's crate may use no
/// exporter's macro.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// # use hapto_host::standalone::Standalone;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: false,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// let app = Standalone::<Spatial>::new();
/// ```
///
/// ```
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::RegisteredController;
/// # use hapto_host::standalone::Standalone;
/// struct Spatial(Gain);
///
/// impl Plugin for Spatial {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0x3D, 2, "gain")],
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Spatial(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// let app = Standalone::<Spatial>::new();
/// ```
#[cfg(feature = "standalone")]
struct WithoutMidiInTheApp;
