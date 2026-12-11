//! The values that a plugin's page shows and writes: state that is not a
//! parameter, such as a label or a status, held in a
//! [`Value`](hapto_params::Value) and shown on the page as it is, whatever
//! changed it. What the processor shows the page, such as a level, is held in
//! a [`LiveValue`](hapto_params::LiveValue), which the page only reads. The
//! plugin holds them in a struct that derives
//! [`ValueFields`] and names it in [`Plugin::VALUES`](crate::Plugin::VALUES),
//! and its editor binds the struct. The standalone app writes the page's
//! TypeScript for the values from the same struct.

// Hidden, so that clippy's doc lints skip its items, which are public only
// through the hidden `__private`.
#[doc(hidden)]
pub(crate) mod private;
mod refusals;

use std::any::{TypeId, type_name};

use hapto_params::ParamSet;

use crate::typescript::{TypeScript, interface};
use private::{BindValue, Field, MakeFields};

/// The values of a plugin's page: the fields of a struct that derives
/// [`ValueFields`], each keyed by its name.
///
/// A plugin names them in [`Plugin::VALUES`](crate::Plugin::VALUES) with
/// [`Values::fields`], and its editor binds the struct, as
/// `hapto_webview::Page::values` does. The default is [`Values::NONE`], for
/// a plugin whose page shows none.
///
/// # Examples
///
/// A plugin's values, which the standalone app writes into the page's
/// TypeScript as `title: string` and `held: number`, each under the first
/// paragraph of its doc comment:
///
/// ```
#[doc = include_str!("../doc/commands.rs")]
/// use hapto_host::{Plugin, ValueFields, Values};
/// use hapto_params::Value;
///
/// /// The values that the page shows.
/// #[derive(ValueFields)]
/// struct PanelValues {
///     /// The document's title, which the page renames.
///     title: Value<String>,
///     /// How many notes are held.
///     held: Value<u32>,
/// }
///
/// struct Panel {
///     values: PanelValues,
/// }
///
/// impl Plugin for Panel {
///     const VALUES: Values = Values::fields::<PanelValues>();
///
///     fn new(_params: (), parts: Parts) -> Self {
///         let title = Value::new(String::from("Untitled"), parts.set());
///         let held = Value::new(0, parts.set());
///         Panel {
///             values: PanelValues { title, held },
///         }
///     }
///     // ...
/// #   rest_of_plugin!();
/// }
///
/// assert_eq!(Panel::VALUES.keys().collect::<Vec<_>>(), ["title", "held"]);
/// ```
#[derive(Clone, Copy)]
pub struct Values {
    fields: &'static [Field],
    /// The struct that the values are the fields of, or none for
    /// [`Values::NONE`].
    holder: Option<Holder>,
}

/// The struct that a plugin's values are the fields of, which its editor
/// must bind.
#[derive(Clone, Copy)]
struct Holder {
    id: TypeId,
    name: fn() -> &'static str,
}

impl Values {
    /// No values, the default of [`Plugin::VALUES`](crate::Plugin::VALUES).
    pub const NONE: Values = Values {
        fields: &[],
        holder: None,
    };

    /// Returns the fields of `V`, a struct that derives [`ValueFields`].
    /// [`Values`] shows one.
    pub const fn fields<V: ValueFields>() -> Values {
        Values {
            fields: V::FIELDS,
            holder: Some(Holder {
                id: TypeId::of::<V>(),
                name: type_name::<V>,
            }),
        }
    }

    /// Whether these are [`Values::NONE`], which name no struct.
    pub(crate) const fn is_none(&self) -> bool {
        self.holder.is_none()
    }

    /// Returns the values' keys, in the order of the struct's fields.
    pub fn keys(&self) -> impl Iterator<Item = &'static str> + use<> {
        self.fields.iter().map(|field| field.key)
    }

    /// Returns the interface `Values`, and collects in `types` the
    /// declarations of the types that it names.
    pub(crate) fn interface(&self, types: &mut TypeScript) -> String {
        let members = self.fields.iter().map(|field| {
            let readonly = if field.read_only { "readonly " } else { "" };
            let key = format!("{readonly}{}", field.key);
            (key, field.docs, (field.typescript)(types))
        });
        interface(
            "The plugin's values, by key, for `useValue`. The page can't set a `readonly` one.",
            "Values",
            members,
        )
    }

    /// Hands each field of `values` to `to`, keyed by its name.
    ///
    /// # Panics
    ///
    /// When `V` isn't the struct that these values are the fields of.
    pub(crate) fn bind<V: ValueFields, B: BindValue>(&self, values: &V, to: &mut B) {
        let bound = type_name::<V>();
        match self.holder {
            Some(holder) if holder.id == TypeId::of::<V>() => values.bind(to),
            Some(holder) => panic!(
                "the editor binds the values of `{bound}`, but the plugin's `Plugin::VALUES` \
                 names those of `{}`",
                (holder.name)()
            ),
            None => {
                let short = bound.rsplit_once("::").map_or(bound, |(_, name)| name);
                panic!(
                    "the editor binds the values of `{bound}`, but the plugin names no values, \
                     so name them in its `impl Plugin` with \
                     `const VALUES: Values = Values::fields::<{short}>();`"
                )
            }
        }
    }
}

impl std::fmt::Debug for Values {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.keys()).finish()
    }
}

/// A struct of the values of a plugin's page, each keyed by its field's
/// name.
///
/// Derive it with `#[derive(hapto_host::ValueFields)]`, never by hand. Each
/// field is one of two types:
///
/// - A [`Value<T>`](hapto_params::Value), which the page reads and writes as
///   JSON. Its `T` implements `Clone`, `Serialize`, `DeserializeOwned` and
///   `ts_rs::TS`.
/// - A [`LiveValue<T>`](hapto_params::LiveValue), such as a level, which the
///   plugin's processor writes and the page only reads, so its key is
///   `readonly` in TypeScript. Its `T` implements `Copy`, `PartialEq`, `Send`,
///   `Serialize` and `ts_rs::TS`.
///
/// The first paragraph of a field's doc comment is the doc comment of its key
/// in TypeScript. Where each `T` implements `Default` too, [`new`](Self::new)
/// makes the struct.
///
/// The derive refuses a generic struct, because the page's TypeScript names
/// each value's type, and an enum or a struct without named fields, because
/// a field's name is its value's key.
///
/// Rust removes a field whose `#[cfg]` is off before a derive runs, so the
/// derive can't refuse it, and the field is left out where it is off. The
/// page's bindings then differ wherever the `#[cfg]` does, such as between
/// systems or features, and `cargo hapto check` fails where they aren't the
/// ones that the page holds. So keep each field everywhere, and give it a
/// type that says when it has nothing to show, such as an `Option<T>`.
///
/// # Examples
///
/// [`Values::fields`] reads it for a struct that derives it:
///
/// ```
/// use hapto_host::{ValueFields, Values};
/// use hapto_params::Value;
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     title: Value<String>,
///     held: Value<u32>,
/// }
///
/// fn keys<V: ValueFields>() -> Vec<&'static str> {
///     Values::fields::<V>().keys().collect()
/// }
///
/// assert_eq!(keys::<PanelValues>(), ["title", "held"]);
/// ```
///
/// What a synth's processor shows its page. A live value's type is `Copy`, so
/// the keys held down are a bit each, which the page gets as a list of key
/// numbers. serde writes no array longer than 32, so a spectrum's bins are
/// written as a list too:
///
/// ```
/// use hapto_host::ValueFields;
/// use hapto_params::LiveValue;
/// use serde::{Serialize, Serializer};
/// use ts_rs::TS;
///
/// #[derive(ValueFields)]
/// struct SynthValues {
///     /// The keys held down.
///     keys: LiveValue<Keys>,
///     spectrum: LiveValue<Spectrum>,
/// }
///
/// #[derive(Clone, Copy, PartialEq, TS)]
/// #[ts(as = "Vec<u8>")]
/// struct Keys(u128);
///
/// impl Serialize for Keys {
///     fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
///         serializer.collect_seq((0..128_u8).filter(|key| self.0 >> key & 1 == 1))
///     }
/// }
///
/// #[derive(Clone, Copy, PartialEq, TS)]
/// #[ts(as = "Vec<f32>")]
/// struct Spectrum([f32; 256]);
///
/// impl Serialize for Spectrum {
///     fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
///         self.0.as_slice().serialize(serializer)
///     }
/// }
/// # assert_eq!(hapto_host::Values::fields::<SynthValues>().keys().count(), 2);
/// # let down = serde_json::to_value(Keys(1 << 60 | 1 << 127));
/// # assert_eq!(down.ok(), Some(serde_json::json!([60, 127])));
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` doesn't derive `ValueFields`",
    label = "a struct that derives `ValueFields` goes here",
    note = "derive it on the struct of the plugin's `Value<T>` and `LiveValue<T>` fields: \
            `#[derive(hapto_host::ValueFields)]`"
)]
pub trait ValueFields: 'static {
    /// Each field, in its order.
    #[doc(hidden)]
    const FIELDS: &'static [Field];

    /// Returns the struct with each value at its type's [`Default`], tied to
    /// `set`, which is [`Parts::set`](crate::Parts::set).
    ///
    /// It builds only if each value's type has a default. A plugin makes the
    /// fields itself if one has none, or if one comes from elsewhere, as a
    /// [saved value](crate::Parts::saved_value) does.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/gain.rs")]
    /// use hapto_host::ValueFields;
    /// use hapto_params::Value;
    ///
    /// #[derive(ValueFields)]
    /// struct PanelValues {
    ///     title: Value<String>,
    ///     held: Value<u32>,
    /// }
    ///
    /// let (_params, parts) = Parts::for_plugin::<Gain>()?;
    /// let values = PanelValues::new(parts.set());
    /// assert_eq!(values.title.get(), "");
    /// assert_eq!(values.held.get(), 0);
    /// # Ok::<(), hapto_params::DeclError>(())
    /// ```
    fn new(set: &ParamSet) -> Self
    where
        Self: MakeFields<ParamSet>,
    {
        Self::make(set)
    }

    /// Hands each field to `to`, keyed by its name.
    #[doc(hidden)]
    fn bind<B: BindValue>(&self, to: &mut B);
}
