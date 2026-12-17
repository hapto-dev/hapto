//! The mistakes in a plugin's `CONTROLLERS` that fail its build, as doc
//! tests through the C interface's macro.
//!
//! Each `compile_fail` example sits beside a twin that has the mistake fixed
//! and compiles. A `compile_fail` example passes on any error at all, and a
//! stable compiler doesn't check the error code that it names, so the twin,
//! which differs only in the mistake, shows that the mistake causes the
//! error. Each example is the gain plugin with controllers of its own. A
//! mistake in one controller, which its constructor refuses, is tested in
//! the module's unit tests instead.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// Controllers in a plugin that takes no MIDI, which `export_cabi!`
/// refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::ListedController;
/// # use hapto_host::ci::Identity;
/// struct Pedalled(Gain);
///
/// impl Plugin for Pedalled {
///     const INFO: PluginInfo = Gain::INFO;
///     const MIDI_CI: Option<Identity> = Some(Identity {
///         manufacturer: [0x7D, 0, 0],
///         family: 1,
///         model: 1,
///         revision: [0, 1, 0, 0],
///     });
///     const CONTROLLERS: &'static [ListedController] = &[
///         ListedController::control_change(64, "Sustain"),
///     ];
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Pedalled(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Pedalled);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::ListedController;
/// # use hapto_host::ci::Identity;
/// struct Pedalled(Gain);
///
/// impl Plugin for Pedalled {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         ..Gain::INFO
///     };
///     const MIDI_CI: Option<Identity> = Some(Identity {
///         manufacturer: [0x7D, 0, 0],
///         family: 1,
///         model: 1,
///         revision: [0, 1, 0, 0],
///     });
///     const CONTROLLERS: &'static [ListedController] = &[
///         ListedController::control_change(64, "Sustain"),
///     ];
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Pedalled(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Pedalled);
/// ```
#[cfg(feature = "cabi")]
struct WithoutMidi;

/// Controllers in a plugin without a MIDI-CI identity, which serves no
/// list, and which `export_cabi!` refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::ListedController;
/// # use hapto_host::ci::Identity;
/// struct Pedalled(Gain);
///
/// impl Plugin for Pedalled {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         ..Gain::INFO
///     };
///     const CONTROLLERS: &'static [ListedController] = &[
///         ListedController::control_change(64, "Sustain"),
///     ];
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Pedalled(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Pedalled);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::ListedController;
/// # use hapto_host::ci::Identity;
/// struct Pedalled(Gain);
///
/// impl Plugin for Pedalled {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         ..Gain::INFO
///     };
///     const MIDI_CI: Option<Identity> = Some(Identity {
///         manufacturer: [0x7D, 0, 0],
///         family: 1,
///         model: 1,
///         revision: [0, 1, 0, 0],
///     });
///     const CONTROLLERS: &'static [ListedController] = &[
///         ListedController::control_change(64, "Sustain"),
///     ];
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Pedalled(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Pedalled);
/// ```
#[cfg(feature = "cabi")]
struct WithoutIdentity;

/// One message named twice, which `export_cabi!` refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::ListedController;
/// # use hapto_host::ci::Identity;
/// struct Pedalled(Gain);
///
/// impl Plugin for Pedalled {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         ..Gain::INFO
///     };
///     const MIDI_CI: Option<Identity> = Some(Identity {
///         manufacturer: [0x7D, 0, 0],
///         family: 1,
///         model: 1,
///         revision: [0, 1, 0, 0],
///     });
///     const CONTROLLERS: &'static [ListedController] = &[
///         ListedController::control_change(64, "Sustain"),
///         ListedController::control_change(64, "Hold"),
///     ];
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Pedalled(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Pedalled);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::ListedController;
/// # use hapto_host::ci::Identity;
/// struct Pedalled(Gain);
///
/// impl Plugin for Pedalled {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         ..Gain::INFO
///     };
///     const MIDI_CI: Option<Identity> = Some(Identity {
///         manufacturer: [0x7D, 0, 0],
///         family: 1,
///         model: 1,
///         revision: [0, 1, 0, 0],
///     });
///     const CONTROLLERS: &'static [ListedController] = &[
///         ListedController::control_change(64, "Sustain"),
///         ListedController::control_change(69, "Hold"),
///     ];
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Pedalled(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Pedalled);
/// ```
#[cfg(feature = "cabi")]
struct Twice;

/// A control change named alone and as half of a control change of 14
/// bits, which `export_cabi!` refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::ListedController;
/// # use hapto_host::ci::Identity;
/// struct Pedalled(Gain);
///
/// impl Plugin for Pedalled {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         ..Gain::INFO
///     };
///     const MIDI_CI: Option<Identity> = Some(Identity {
///         manufacturer: [0x7D, 0, 0],
///         family: 1,
///         model: 1,
///         revision: [0, 1, 0, 0],
///     });
///     const CONTROLLERS: &'static [ListedController] = &[
///         ListedController::control_change(7, "Volume"),
///         ListedController::control_change_14(7, 39, "Fine volume"),
///     ];
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Pedalled(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Pedalled);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::ListedController;
/// # use hapto_host::ci::Identity;
/// struct Pedalled(Gain);
///
/// impl Plugin for Pedalled {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         ..Gain::INFO
///     };
///     const MIDI_CI: Option<Identity> = Some(Identity {
///         manufacturer: [0x7D, 0, 0],
///         family: 1,
///         model: 1,
///         revision: [0, 1, 0, 0],
///     });
///     const CONTROLLERS: &'static [ListedController] = &[
///         ListedController::control_change(8, "Balance"),
///         ListedController::control_change_14(7, 39, "Fine volume"),
///     ];
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Pedalled(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Pedalled);
/// ```
#[cfg(feature = "cabi")]
struct SharedHalf;

/// A registered controller that the plugin both names and ties to a
/// parameter, which `export_cabi!` refuses.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::{ListedController, RegisteredController};
/// # use hapto_host::ci::Identity;
/// struct Tuned(Gain);
///
/// impl Plugin for Tuned {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0, 1, "gain")],
///         ..Gain::INFO
///     };
///     const MIDI_CI: Option<Identity> = Some(Identity {
///         manufacturer: [0x7D, 0, 0],
///         family: 1,
///         model: 1,
///         revision: [0, 1, 0, 0],
///     });
///     const CONTROLLERS: &'static [ListedController] = &[ListedController::registered(0, 1, "Fine tuning")];
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Tuned(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Tuned);
/// ```
///
/// ```standalone_crate
#[doc = include_str!("../../doc/gain.rs")]
/// # use hapto_host::{ListedController, RegisteredController};
/// # use hapto_host::ci::Identity;
/// struct Tuned(Gain);
///
/// impl Plugin for Tuned {
///     const INFO: PluginInfo = PluginInfo {
///         midi_input: true,
///         registered_controllers: &[RegisteredController::new(0, 1, "gain")],
///         ..Gain::INFO
///     };
///     const MIDI_CI: Option<Identity> = Some(Identity {
///         manufacturer: [0x7D, 0, 0],
///         family: 1,
///         model: 1,
///         revision: [0, 1, 0, 0],
///     });
///     const CONTROLLERS: &'static [ListedController] = &[ListedController::registered(0, 2, "Coarse tuning")];
/// #   type Params = GainParams;
/// #   type Processor = Level;
/// #   fn new(params: GainParams, parts: Parts) -> Self {
/// #       Tuned(Gain::new(params, parts))
/// #   }
/// #   fn activate(&mut self, setup: &ProcessSetup) -> Level {
/// #       self.0.activate(setup)
/// #   }
/// }
///
/// hapto_host::export_cabi!(Tuned);
/// ```
#[cfg(feature = "cabi")]
struct TiedAndNamed;

/// A priority past 5, which the controller's constructor refuses.
///
/// ```compile_fail,E0080
/// use hapto_host::ListedController;
///
/// const SUSTAIN: ListedController =
///     ListedController::control_change(64, "Sustain").with_priority(6);
/// let _ = SUSTAIN;
/// ```
///
/// ```
/// use hapto_host::ListedController;
///
/// const SUSTAIN: ListedController =
///     ListedController::control_change(64, "Sustain").with_priority(5);
/// let _ = SUSTAIN;
/// ```
struct PastFive;
