//! The mistakes in a plugin's groups of MIDI that fail its build, as doc
//! tests, one through each exporter's macro.
//!
//! Each `compile_fail` example sits beside a twin that has the mistake fixed
//! and compiles. A `compile_fail` example passes on any error at all, and a
//! stable compiler doesn't check the error code that it names, so the twin,
//! which differs only in the mistake, shows that the mistake causes the
//! error. Each example is the gain plugin with groups of MIDI of its own.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// No group of MIDI, which `export_cabi!` refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// struct Layered(Gain);
///
/// impl Plugin for Layered {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         midi_groups: 0,
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Layered(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Layered);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// struct Layered(Gain);
///
/// impl Plugin for Layered {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         midi_groups: 1,
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Layered(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Layered);
/// ```
#[cfg(feature = "cabi")]
struct NoGroup;

/// More than 16 groups of MIDI, which `export_vst3!` refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// struct Layered(Gain);
///
/// impl Plugin for Layered {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         midi_groups: 17,
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Layered(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_vst3!(Layered);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// struct Layered(Gain);
///
/// impl Plugin for Layered {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         midi_groups: 16,
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Layered(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_vst3!(Layered);
/// ```
#[cfg(feature = "vst3")]
struct SeventeenGroups;

/// Two groups of MIDI in a plugin that neither takes nor sends MIDI, which
/// `export_au!` refuses on every system.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// struct Layered(Gain);
///
/// impl Plugin for Layered {
///     const INFO: PluginInfo = PluginInfo {
///         midi_groups: 2,
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Layered(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_au!(Layered);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// struct Layered(Gain);
///
/// impl Plugin for Layered {
///     const INFO: PluginInfo = PluginInfo {
///         midi_output: true,
///         midi_groups: 2,
///         ..Gain::INFO
///     };
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Layered(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_au!(Layered);
/// ```
#[cfg(feature = "au")]
struct GroupsWithoutMidi;
