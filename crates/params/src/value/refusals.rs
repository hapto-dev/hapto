//! The call that doesn't compile for a plain value of more than 8 KiB, as a
//! doc test.
//!
//! The `compile_fail` example sits beside a twin that compiles. A
//! `compile_fail` example passes on any error at all, and a stable compiler
//! doesn't check the error code that it names. The twin differs from the
//! example only in the value's size, which is one byte over the limit in the
//! example and exactly the limit in the twin. So the twin shows that the size
//! causes the error, and where the limit is.
//!
//! The compiler finds the error as it builds `Value::new` for the value's
//! type, so `cargo build` and `cargo test` report it and `cargo check`
//! doesn't. `hapto_host::ValueFields` reports it for a field of its struct in
//! `cargo check` too.

#![allow(dead_code, reason = "an item that exists only to carry doc tests")]

/// A value of more than 8 KiB passed to `Value::new`.
///
/// ```compile_fail,E0080
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let samples = Value::new([0_u8; (8 << 10) + 1], &set);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
///
/// ```
/// use hapto_params::{ParamSet, Value};
///
/// let set = ParamSet::from_decls([])?;
/// let samples = Value::new([0_u8; 8 << 10], &set);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
struct NewTooLarge;
