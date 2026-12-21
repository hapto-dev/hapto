//! The calls that don't compile for a live value of more than 16 KiB, because
//! they take or return it by value, as doc tests.
//!
//! Each `compile_fail` example sits beside a twin that compiles. A
//! `compile_fail` example passes on any error at all, and a stable compiler
//! doesn't check the error code that it names. Each twin differs from its
//! `compile_fail` example only in the value's size, which is one element over
//! the limit in the example and exactly the limit in the twin. So the twin
//! shows that the size causes the error, and where the limit is.
//!
//! The compiler finds the error as it builds the call for the value's type,
//! so `cargo build` and `cargo test` report it and `cargo check` doesn't.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// A value of more than 16 KiB passed to `LiveValue::new`.
///
/// ```compile_fail,E0080
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let view = LiveValue::new([0_u8; (16 << 10) + 1], &set);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let view = LiveValue::new([0_u8; 16 << 10], &set);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct NewByValue;

/// A value of more than 16 KiB returned by `LiveValue::get`.
///
/// ```compile_fail,E0080
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let view = LiveValue::from_ref(&[0_u8; (16 << 10) + 1], &set);
/// let first = view.get()[0];
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let view = LiveValue::from_ref(&[0_u8; 16 << 10], &set);
/// let first = view.get()[0];
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct GetByValue;

/// A value of more than 16 KiB passed to `LiveWriter::write`.
///
/// ```compile_fail,E0080
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let view = LiveValue::from_ref(&[0_u8; (16 << 10) + 1], &set);
/// view.writer().write([1; (16 << 10) + 1]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let view = LiveValue::from_ref(&[0_u8; 16 << 10], &set);
/// view.writer().write([1; 16 << 10]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct WriteByValue;

/// A value of more than 16 KiB passed to `LiveWriter::merge`.
///
/// ```compile_fail,E0080
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let view = LiveValue::from_ref(&[0_u8; (16 << 10) + 1], &set);
/// view.writer().merge([1; (16 << 10) + 1], |_, newest| newest);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let view = LiveValue::from_ref(&[0_u8; 16 << 10], &set);
/// view.writer().merge([1; 16 << 10], |_, newest| newest);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct MergeByValue;

/// Levels of more than 16 KiB passed to `LiveWriter::write_max`, which merges
/// them.
///
/// ```compile_fail,E0080
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let levels = LiveValue::from_ref(&[0.0_f32; 4097], &set);
/// levels.writer().write_max([1.0; 4097]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let levels = LiveValue::from_ref(&[0.0_f32; 4096], &set);
/// levels.writer().write_max([1.0; 4096]);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct WriteMaxByValue;

/// A value of more than 16 KiB made, written and read by reference, which
/// compiles.
///
/// ```
/// use hapto_params::{LiveValue, ParamSet};
///
/// let set = ParamSet::from_decls([])?;
/// let view = LiveValue::from_ref(&[0_u8; (16 << 10) + 1], &set);
/// let mut writer = view.writer();
/// writer.write_with(|view| view[0] = 1);
/// # set.tick_live(true);
/// assert_eq!(view.with(|view| view[0]), 1);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct ByReference;
