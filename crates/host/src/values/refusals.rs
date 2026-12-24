//! The mistakes in a plugin's struct of values that the compiler, not the
//! derive, reports, as doc tests. The derive's own refusals are checked by
//! their messages in `hapto-macros`.
//!
//! Each `compile_fail` example sits beside a twin that has the mistake fixed
//! and compiles. A `compile_fail` example passes on any error at all, and a
//! stable compiler doesn't check the error code that it names, so the twin,
//! which differs only in the mistake, shows that the mistake causes the
//! error.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// A field that isn't a `Value<T>`.
///
/// ```compile_fail,E0277
/// use hapto_host::ValueFields;
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     title: String,
/// }
/// ```
///
/// ```
/// use hapto_host::ValueFields;
/// use hapto_params::Value;
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     title: Value<String>,
/// }
/// ```
struct NotAValue;

/// A value of a type that ts-rs can't write.
///
/// ```compile_fail,E0277
/// use hapto_host::ValueFields;
/// use hapto_params::Value;
///
/// #[derive(Clone, serde::Serialize, serde::Deserialize)]
/// struct Name(String);
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     name: Value<Name>,
/// }
/// ```
///
/// ```
/// use hapto_host::ValueFields;
/// use hapto_params::Value;
///
/// #[derive(Clone, serde::Serialize, serde::Deserialize, ts_rs::TS)]
/// struct Name(String);
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     name: Value<Name>,
/// }
/// ```
struct NoTypeScript;

/// A plain value of more than 8 KiB, which `cargo check` reports too, because
/// the derive names the check in a constant of its own.
///
/// ```compile_fail,E0080
/// use hapto_host::ValueFields;
/// use hapto_params::Value;
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     matrix: Value<[[[f32; 32]; 32]; 4]>,
/// }
/// ```
///
/// ```
/// use hapto_host::ValueFields;
/// use hapto_params::Value;
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     matrix: Value<Vec<[[f32; 32]; 32]>>,
/// }
/// ```
struct TooLarge;

/// Values named by a struct that doesn't derive `ValueFields`.
///
/// ```compile_fail,E0277
/// use hapto_host::Values;
/// use hapto_params::Value;
///
/// struct PanelValues {
///     title: Value<String>,
/// }
///
/// const VALUES: Values = Values::fields::<PanelValues>();
/// ```
///
/// ```
/// use hapto_host::{ValueFields, Values};
/// use hapto_params::Value;
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     title: Value<String>,
/// }
///
/// const VALUES: Values = Values::fields::<PanelValues>();
/// ```
struct NotDerived;

/// Values made at their defaults, one of which has none.
///
/// ```compile_fail,E0277
/// use hapto_host::ValueFields;
/// use hapto_params::{ParamSet, Value};
///
/// #[derive(Clone, serde::Serialize, serde::Deserialize, ts_rs::TS)]
/// struct Name(String);
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     name: Value<Name>,
/// }
///
/// let set = ParamSet::from_decls([]).expect("valid");
/// let values = PanelValues::new(&set);
/// ```
///
/// ```
/// use hapto_host::ValueFields;
/// use hapto_params::{ParamSet, Value};
///
/// #[derive(Clone, Default, serde::Serialize, serde::Deserialize, ts_rs::TS)]
/// struct Name(String);
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     name: Value<Name>,
/// }
///
/// let set = ParamSet::from_decls([]).expect("valid");
/// let values = PanelValues::new(&set);
/// ```
struct NoDefault;

/// A live value of a type that isn't `Copy`, which the audio thread could
/// not let go of.
///
/// ```compile_fail,E0277
/// use hapto_host::ValueFields;
/// use hapto_params::LiveValue;
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     keys: LiveValue<Vec<u8>>,
/// }
/// ```
///
/// ```
/// use hapto_host::ValueFields;
/// use hapto_params::LiveValue;
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     keys: LiveValue<[u32; 4]>,
/// }
/// ```
struct NotCopy;
