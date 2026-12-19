//! The calls that don't compile for a plain value of more than 16 KiB,
//! because they take or return it by value, as doc tests.
//!
//! Each `compile_fail` example sits beside a twin that compiles, and differs
//! from it only in the value's size, as `live/refusals.rs` explains. The
//! value is one element over the limit in the example and exactly the limit
//! in the twin.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// A value of more than 16 KiB passed to `Value::new`.
///
/// ```compile_fail,E0080
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::new([0_u8; (16 << 10) + 1], &set);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::new([0_u8; 16 << 10], &set);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct NewByValue;

/// A value of more than 16 KiB returned by `Value::get`.
///
/// ```compile_fail,E0080
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; (16 << 10) + 1]), &set);
/// let first = table.get()[0];
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; 16 << 10]), &set);
/// let first = table.get()[0];
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct GetByValue;

/// A value of more than 16 KiB returned by `Value::read`.
///
/// ```compile_fail,E0080
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; (16 << 10) + 1]), &set);
/// let first = table.read().value[0];
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; 16 << 10]), &set);
/// let first = table.read().value[0];
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct ReadByValue;

/// A value of more than 16 KiB passed to `Value::set`.
///
/// ```compile_fail,E0080
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; (16 << 10) + 1]), &set);
/// table.set([1; (16 << 10) + 1]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; 16 << 10]), &set);
/// table.set([1; 16 << 10]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct SetByValue;

/// A value of more than 16 KiB passed to `Value::set_if_changed`.
///
/// ```compile_fail,E0080
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; (16 << 10) + 1]), &set);
/// table.set_if_changed([1; (16 << 10) + 1]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; 16 << 10]), &set);
/// table.set_if_changed([1; 16 << 10]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct SetIfChangedByValue;

/// A value of more than 16 KiB passed to `Value::set_from`.
///
/// ```compile_fail,E0080
/// use std::sync::Arc;
///
/// use hapto_params::{Origin, ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; (16 << 10) + 1]), &set);
/// table.set_from([1; (16 << 10) + 1], Origin::Host);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use std::sync::Arc;
///
/// use hapto_params::{Origin, ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; 16 << 10]), &set);
/// table.set_from([1; 16 << 10], Origin::Host);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct SetFromByValue;

/// A value of more than 16 KiB passed to `ValueGesture::set`.
///
/// ```compile_fail,E0080
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; (16 << 10) + 1]), &set);
/// table.begin().set([1; (16 << 10) + 1]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; 16 << 10]), &set);
/// table.begin().set([1; 16 << 10]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct GestureSetByValue;

/// A value of more than 16 KiB made, written in a gesture and read by
/// reference, which compiles.
///
/// ```
/// use std::sync::Arc;
///
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let table = Value::from_arc(Arc::new([0_u8; (16 << 10) + 1]), &set);
/// let drag = table.begin();
/// table.set_arc(Arc::new([1; (16 << 10) + 1]));
/// drop(drag);
/// assert_eq!(table.with(|table| table[0]), 1);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct ByReference;
