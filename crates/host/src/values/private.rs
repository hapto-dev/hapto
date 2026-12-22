//! What the code that [`ValueFields`](crate::ValueFields) writes calls, and
//! the trait that an editor binds a plugin's values through. Not for plugins.

use hapto_params::{LiveValue, ParamSet, Value};
use serde::Serialize;
use serde::de::DeserializeOwned;
use ts_rs::TS;

use crate::typescript::TypeScript;

/// One value, as the code that [`ValueFields`](crate::ValueFields) writes
/// lists it, with its key, its doc comment, whether the page only reads it
/// and its TypeScript.
pub struct Field {
    pub(crate) key: &'static str,
    pub(crate) docs: &'static str,
    pub(crate) read_only: bool,
    pub(crate) typescript: fn(&mut TypeScript) -> String,
}

impl Field {
    /// Returns the value keyed `key`, whose field is an `F`.
    pub const fn of<F: FieldValue>(key: &'static str, docs: &'static str) -> Self {
        Field {
            key,
            docs,
            read_only: F::READ_ONLY,
            typescript: F::typescript,
        }
    }
}

impl std::fmt::Debug for Field {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Field")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// What an editor binds a plugin's values to, one field at a time. The code
/// that [`ValueFields`](crate::ValueFields) writes calls it, never a plugin.
pub trait BindValue {
    /// Binds `value` under `key`.
    fn value<T>(&mut self, key: &'static str, value: &Value<T>)
    where
        T: Clone + Serialize + DeserializeOwned + 'static;

    /// Binds `value`, which the plugin's processor writes, under `key`.
    fn live_value<T>(&mut self, key: &'static str, value: &LiveValue<T>)
    where
        T: Copy + PartialEq + Send + Serialize + 'static;
}

/// A field of a struct that derives [`ValueFields`](crate::ValueFields): a
/// [`Value`] whose type the page reads, writes and names, or a [`LiveValue`]
/// whose type it reads and names.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `Value<T>` or a `LiveValue<T>`, so it can't be a field of a \
               struct that derives `ValueFields`",
    label = "each field of a struct of values is a `hapto_params::Value<T>` or a \
             `hapto_params::LiveValue<T>`",
    note = "keep other state out of the struct of values"
)]
pub trait FieldValue {
    /// Whether the page reads the value and never writes it.
    const READ_ONLY: bool;

    /// Fails the build for a value whose type is too large to be made.
    const FITS: () = ();

    /// Returns the value's TypeScript type, and collects in `types` the
    /// declarations of the types that it names.
    fn typescript(types: &mut TypeScript) -> String;

    /// Hands the value to `to` under `key`.
    fn bind<B: BindValue>(&self, key: &'static str, to: &mut B);
}

impl<T> FieldValue for Value<T>
where
    T: Clone + Serialize + DeserializeOwned + TS + 'static,
{
    const READ_ONLY: bool = false;
    const FITS: () = Self::FITS;

    fn typescript(types: &mut TypeScript) -> String {
        types.of::<T>()
    }

    fn bind<B: BindValue>(&self, key: &'static str, to: &mut B) {
        to.value(key, self);
    }
}

impl<T> FieldValue for LiveValue<T>
where
    T: Copy + PartialEq + Send + Serialize + TS + 'static,
{
    const READ_ONLY: bool = true;

    fn typescript(types: &mut TypeScript) -> String {
        types.of::<T>()
    }

    fn bind<B: BindValue>(&self, key: &'static str, to: &mut B) {
        to.live_value(key, self);
    }
}

/// A struct that derives [`ValueFields`](crate::ValueFields), made from a
/// `Set`, the plugin's [`ParamSet`].
///
/// The derive implements it for every such struct, bound on each field's
/// [`MakeField`], so a struct with a field that has no default still
/// derives, and only its call of
/// [`ValueFields::new`](crate::ValueFields::new) fails to build. `Set` is a
/// parameter because Rust checks a bound that names none when it compiles the
/// impl.
pub trait MakeFields<Set>: Sized {
    /// Returns the struct with each field at its default, tied to `set`.
    fn make(set: &Set) -> Self;
}

/// A field that [`MakeFields`] makes.
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no default, so `ValueFields::new` can't make it",
    label = "a field of the struct has no default",
    note = "implement `Default` for the value's type, or make each field of the struct yourself"
)]
pub trait MakeField<Set> {
    /// Returns the field at its default, tied to `set`.
    fn make(set: &Set) -> Self;
}

// Without the attribute here and below, the error for a type with no default
// would name `Default`, and not the field.
#[diagnostic::do_not_recommend]
impl<T: Clone + Default> MakeField<ParamSet> for Value<T> {
    fn make(set: &ParamSet) -> Self {
        Value::new(T::default(), set)
    }
}

#[diagnostic::do_not_recommend]
impl<T: Copy + Default + PartialEq + Send + 'static> MakeField<ParamSet> for LiveValue<T> {
    fn make(set: &ParamSet) -> Self {
        LiveValue::from_ref(&T::default(), set)
    }
}
