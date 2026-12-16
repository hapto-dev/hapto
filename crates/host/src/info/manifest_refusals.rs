//! The mistakes in Rust that `manifest_info!` refuses while compiling, as doc
//! tests. Those in the manifest are tested where the macro reads it, in
//! `hapto-macros`, since a crate has one manifest.
//!
//! Each `compile_fail` example sits beside a twin that has the mistake fixed
//! and compiles. A `compile_fail` example passes on any error at all, and a
//! stable compiler doesn't check the error code that it names, so the twin,
//! which differs only in the mistake, shows that the mistake causes the
//! error. The macro's own errors have no code.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// A field the manifest gives, written in Rust as well.
///
/// ```compile_fail
/// use hapto_host::PluginInfo;
/// use hapto_host::layout::Width;
///
/// const INFO: PluginInfo = hapto_host::manifest_info! {
///     name: "Tone",
///     layouts: &[Width::STEREO],
///     midi_input: false,
///     midi_output: false,
/// };
/// ```
///
/// ```
/// use hapto_host::PluginInfo;
/// use hapto_host::layout::Width;
///
/// const INFO: PluginInfo = hapto_host::manifest_info! {
///     layouts: &[Width::STEREO],
///     midi_input: false,
///     midi_output: false,
/// };
/// ```
struct FieldTheManifestGives;

/// A field written in neither place.
///
/// ```compile_fail,E0063
/// use hapto_host::PluginInfo;
/// use hapto_host::layout::Width;
///
/// const INFO: PluginInfo = hapto_host::manifest_info! {
///     layouts: &[Width::STEREO],
///     midi_input: false,
/// };
/// ```
///
/// ```
/// use hapto_host::PluginInfo;
/// use hapto_host::layout::Width;
///
/// const INFO: PluginInfo = hapto_host::manifest_info! {
///     layouts: &[Width::STEREO],
///     midi_input: false,
///     midi_output: false,
/// };
/// ```
///
/// `layouts`, `midi_groups`, `note_controllers` and `registered_controllers`
/// may be left out. Then `midi_groups` is 1 and the others are empty, because
/// a processor in a typed layout lists no width, and most plugins take one
/// group of MIDI, or none, read no per-note controller and tie no registered
/// controller to a parameter.
///
/// ```
/// use hapto_host::PluginInfo;
///
/// const INFO: PluginInfo = hapto_host::manifest_info! {
///     midi_input: false,
///     midi_output: false,
/// };
/// assert!(INFO.layouts.is_empty());
/// assert_eq!(INFO.midi_groups, 1);
/// assert!(INFO.note_controllers.is_empty());
/// assert!(INFO.registered_controllers.is_empty());
/// ```
struct FieldInNeither;
