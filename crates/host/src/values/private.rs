//! What the code that [`ValueFields`](crate::ValueFields) writes calls, and
//! the trait that an editor binds a plugin's values through. Not for plugins.

use hapto_params::{ParamSet, Value};
use serde::Serialize;
use serde::de::DeserializeOwned;
use ts_rs::TS;

use crate::typescript::TypeScript;

/// One value, as the code that [`ValueFields`](crate::ValueFields) writes
/// lists it, with its key, its doc comment and its TypeScript.
pub struct Field {
    pub(crate) key: &'static str,
    pub(crate) docs: &'static str,
    pub(crate) typescript: fn(&mut TypeScript) -> String,
}

impl Field {
    /// Returns the value keyed `key`. `typescript` writes its type's
    /// TypeScript.
    pub const fn new(
        key: &'static str,
        docs: &'static str,
        typescript: fn(&mut TypeScript) -> String,
    ) -> Self {
        Field {
            key,
            docs,
            typescript,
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
}

/// A field of a struct that derives [`ValueFields`](crate::ValueFields): a
/// [`Value`] whose type the page reads, writes and names.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `Value<T>`, so it can't be a field of a struct that derives \
               `ValueFields`",
    label = "each field of a struct of values is a `hapto_params::Value<T>`",
    note = "keep other state out of the struct of values"
)]
pub trait FieldValue {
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
    fn typescript(types: &mut TypeScript) -> String {
        types.of::<T>()
    }

    fn bind<B: BindValue>(&self, key: &'static str, to: &mut B) {
        to.value(key, self);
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

// Without the attribute, the error for a type with no default would name
// `Default`, and not the field.
#[diagnostic::do_not_recommend]
impl<T: Clone + Default> MakeField<ParamSet> for Value<T> {
    fn make(set: &ParamSet) -> Self {
        Value::new(T::default(), set)
    }
}
