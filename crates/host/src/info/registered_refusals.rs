//! The mistakes in a plugin's registered controllers that fail its build, as
//! doc tests, through each exporter's macro.
//!
//! Each `compile_fail` example sits beside a twin that has the mistake fixed
//! and compiles. A `compile_fail` example passes on any error at all, so the
//! twin and the error code show that the error is the failed evaluation of a
//! constant. Each example is the gain plugin with MIDI input, which ties the
//! 3D sound controllers' gain (bank 0x3D, index 2) to its gain parameter.
//! A key that names no parameter fails as an instance is built, which the
//! VST3 exporter's tests show.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// A registered controller declared twice, which `export_cabi!` refuses.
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
///             RegisteredController::new(0x3D, 2, "gain"),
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
/// ```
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
/// ```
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
/// ```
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
/// ```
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
