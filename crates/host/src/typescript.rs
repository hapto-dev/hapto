//! The TypeScript of a plugin's page: the bindings that `cargo hapto` writes
//! to the page's `src/generated/hapto.ts`, from the plugin's parameter map,
//! commands and values ([`page_bindings`]), and the collection of the types
//! that they name.

use std::any::TypeId;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashSet};
use std::fmt::{Display, Write as _};

use ts_rs::{Config, TS, TypeVisitor};

use crate::Plugin;

/// The names that the bindings declare or import, and `Array`, which ts-rs
/// writes for a list. No type of the plugin's may have one, because its
/// declaration would clash with theirs. The bindings import `@hapto/page`'s
/// types under names of their own, as tauri-specta imports Tauri's, so a type
/// of the plugin's may be named `Channel` or `Empty`.
const RESERVED: [&str; 14] = [
    "Params",
    "Remaps",
    "Commands",
    "Values",
    "PARAMS",
    "useParam",
    "useRemap",
    "useValue",
    "useCommand",
    "usePresets",
    "webviewHooks",
    "HAPTO_CHANNEL",
    "HAPTO_EMPTY",
    "Array",
];

/// Returns the bindings' last statement, which binds the page's hooks to the
/// plugin's parameters, commands and values, with `useRemap` for a plugin
/// with remaps and `usePresets` for one with presets.
fn hooks(remaps: bool, presets: bool) -> String {
    let (typed, first) = if remaps {
        (
            "parameters, remaps, commands and values.\n    Their client",
            "useParam, useRemap",
        )
    } else {
        (
            "parameters, commands and values. Their\n    client",
            "useParam",
        )
    };
    let last = if presets {
        "useCommand, usePresets"
    } else {
        "useCommand"
    };
    let remaps = if remaps { ", Remaps" } else { "" };
    format!(
        "\n/** The page's hooks, typed by the plugin's {typed} on the WebView is made when a \
         hook first runs. */\nexport const {{ {first}, useValue, {last} }} = \
         webviewHooks<Params, HAPTO_EMPTY, Commands, Values{remaps}>(PARAMS);\n"
    )
}

/// Returns the TypeScript bindings that `cargo hapto` writes to the page's
/// `src/generated/hapto.ts`, for a plugin `P` whose parameter map is
/// `param_map`, which `hapto_bridge::param_map` writes. The standalone app
/// calls it when its command line asks for the page's bindings.
///
/// The bindings hold the parameter map, an interface `Commands` with each
/// command's arguments and result, an interface `Values` with each value's
/// type, a declaration of each type of the plugin's own that they name, and
/// the page's hooks, `useParam`, `useValue` and `useCommand`, which
/// `webviewHooks` from `@hapto/page` binds to a client on the WebView when a
/// hook first runs. For a plugin with [remaps](Plugin::REMAPS), they also hold
/// a type `Remaps` of their keys, and the hook `useRemap`, and for a plugin
/// with [presets](Plugin::PRESETS) the hook `usePresets`. They have no
/// header, so the program that writes them to a file adds one that says where
/// the file comes from and how to write it again.
///
/// # Panics
///
/// When two of the types that the commands and values name have one
/// TypeScript name and different declarations, or one has a name that the
/// bindings declare or import, such as `Params` or `useValue`. Rename it, or
/// give it another name with `#[ts(rename = "...")]`.
///
/// # Examples
///
/// The bindings of a plugin with a command and a value:
///
/// ```
#[doc = include_str!("../doc/commands.rs")]
/// use hapto_host::{Commands, Plugin, ValueFields, Values};
/// use hapto_params::Value;
///
/// #[derive(ValueFields)]
/// struct PanelValues {
///     title: Value<String>,
/// }
///
/// struct Panel {
///     values: PanelValues,
/// }
///
/// #[hapto_host::commands]
/// impl Panel {
///     /// Returns the title in capitals.
///     fn shout(&self) -> String {
///         self.values.title.get().to_uppercase()
///     }
/// }
///
/// impl Plugin for Panel {
///     const COMMANDS: Commands<Self> = Commands::methods();
///     const VALUES: Values = Values::fields::<PanelValues>();
///     // ...
/// #   rest_of_plugin!();
/// #   fn new(_: (), parts: Parts) -> Self {
/// #       let title = Value::new(String::new(), parts.set());
/// #       Panel { values: PanelValues { title } }
/// #   }
/// }
///
/// // A parameter map with no parameters.
/// let map = "export const PARAMS = {} as const;\n\
///            export type Params = typeof PARAMS;\n";
/// let bindings = hapto_host::page_bindings::<Panel>(map);
/// let shout = "  /** Returns the title in capitals. */\n  shout: {";
/// assert!(bindings.contains(shout));
/// let values = "export interface Values {\n  title: string;\n}";
/// assert!(bindings.contains(values));
/// let hooks = "webviewHooks<Params, HAPTO_EMPTY, Commands, Values>(PARAMS);";
/// assert!(bindings.contains(hooks));
/// ```
pub fn page_bindings<P: Plugin>(param_map: &str) -> String {
    let mut types = TypeScript::new();
    let commands = P::COMMANDS.interface(&mut types);
    let values = P::VALUES.interface(&mut types);
    let channel = if types.channels() {
        "type Channel as HAPTO_CHANNEL, "
    } else {
        ""
    };
    let mut out = format!(
        "import {{ webviewHooks, {channel}type Empty as HAPTO_EMPTY }} from \"@hapto/page\";\n\n\
         {param_map}\n{commands}\n{values}"
    );
    for declaration in types.declarations() {
        let _ = write!(out, "\n{declaration}\n");
    }
    let remaps = !P::REMAPS.is_empty();
    if remaps {
        let keys: Vec<String> = P::REMAPS.iter().map(|remap| string(remap.key())).collect();
        let _ = write!(
            out,
            "\n/** The keys of the plugin's remaps, which `useRemap` takes. */\n\
             export type Remaps = {};\n",
            keys.join(" | ")
        );
    }
    out.push_str(&hooks(remaps, !P::PRESETS.is_none()));
    out
}

/// Returns `text` as a TypeScript string literal, in JSON's escaping, which
/// TypeScript reads.
fn string(text: &str) -> String {
    serde_json::to_string(text).expect("a string always serialises")
}

/// Returns an exported interface `name` under the doc comment `summary`,
/// with a member for each of `members`: its key, with `readonly` before it
/// for one that the page only reads, the lines of its doc comment, and its
/// type.
pub(crate) fn interface<'a>(
    summary: &str,
    name: &str,
    members: impl IntoIterator<Item = (impl Display, &'a str, String)>,
) -> String {
    let mut out = format!("/** {summary} */\nexport interface {name} {{\n");
    for (key, docs, ty) in members {
        out.push_str(&jsdoc(docs, "  "));
        let _ = writeln!(out, "  {key}: {ty};");
    }
    out.push_str("}\n");
    out
}

/// The TypeScript of the page's types: each type's name as the page writes
/// it, and a declaration of each type of the plugin's own that the commands
/// and values name, collected as they are named.
pub struct TypeScript {
    config: Config,
    /// Whether a command takes a [`Channel`](crate::ipc::Channel), whose
    /// TypeScript type the bindings then import.
    channels: bool,
    /// Each exported declaration, with its doc comment, by the type's
    /// TypeScript name.
    declarations: BTreeMap<String, String>,
    /// The types visited, so a type that names itself is visited once.
    visited: HashSet<TypeId>,
}

impl TypeScript {
    /// Returns a collection with no declarations. A 64-bit integer is a
    /// `number`, as JSON carries it, not a `bigint`.
    pub(crate) fn new() -> Self {
        TypeScript {
            config: Config::new().with_large_int("number"),
            channels: false,
            declarations: BTreeMap::new(),
            visited: HashSet::new(),
        }
    }

    /// Returns `T`'s name as the page writes it, and collects the declaration
    /// of each type of the plugin's own that it names.
    pub fn of<T: TS + 'static + ?Sized>(&mut self) -> String {
        self.visit::<T>();
        T::name(&self.config)
    }

    /// Returns the TypeScript of a [`Channel`](crate::ipc::Channel) whose
    /// messages are `T`s, which the bindings then import.
    pub(crate) fn channel_of<T: TS + 'static>(&mut self) -> String {
        self.channels = true;
        format!("HAPTO_CHANNEL<{}>", self.of::<T>())
    }

    /// Whether a command takes a [`Channel`](crate::ipc::Channel).
    pub(crate) fn channels(&self) -> bool {
        self.channels
    }

    /// Returns the declarations, in the order of their names.
    pub(crate) fn declarations(&self) -> impl Iterator<Item = &String> {
        self.declarations.values()
    }
}

impl std::fmt::Debug for TypeScript {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypeScript")
            .field("declarations", &self.declarations.keys())
            .finish_non_exhaustive()
    }
}

impl TypeVisitor for TypeScript {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        if !self.visited.insert(TypeId::of::<T>()) {
            return;
        }
        // A type with a path to export to is one with a declaration of its
        // own, as ts-rs's derive writes it, but a primitive or a container has
        // none.
        if T::output_path().is_some() {
            let name = T::ident(&self.config);
            assert!(
                !RESERVED.contains(&name.as_str()),
                "a type that the page's commands or values name is called {name} in \
                 TypeScript, a name that the page's bindings use, so rename it or give it \
                 another name with #[ts(rename = \"...\")]"
            );
            let docs = T::docs().map(|docs| escape_docs(&docs)).unwrap_or_default();
            let declaration = format!("{docs}export {}", T::decl(&self.config));
            match self.declarations.entry(name) {
                Entry::Vacant(entry) => {
                    entry.insert(declaration);
                }
                Entry::Occupied(entry) => assert!(
                    *entry.get() == declaration,
                    "two of the page's types are named {} in TypeScript, so rename one or give \
                     it another name with #[ts(rename = \"...\")]",
                    entry.key()
                ),
            }
        }
        T::visit_dependencies(self);
        T::visit_generics(self);
    }
}

/// Returns `docs`, a `JSDoc` comment that ts-rs wrote, with each `*/` inside it
/// written as `*\/`, so the comment ends only where it should.
fn escape_docs(docs: &str) -> String {
    let inner = docs
        .strip_prefix("/**")
        .and_then(|rest| rest.trim_end().strip_suffix("*/"));
    match inner {
        Some(inner) => format!("/**{}*/\n", inner.replace("*/", "*\\/")),
        None => docs.replace("*/", "*\\/"),
    }
}

/// Returns `docs`, a doc comment's lines, as a `JSDoc` comment whose lines
/// start with `indent`, or nothing for no docs. Each `*/` in the docs is
/// written as `*\/`, so the comment ends only where it should.
fn jsdoc(docs: &str, indent: &str) -> String {
    let docs = docs.replace("*/", "*\\/");
    let lines: Vec<&str> = docs.lines().map(str::trim_end).collect();
    match lines.as_slice() {
        [] => String::new(),
        [line] => format!("{indent}/** {line} */\n"),
        lines => {
            let mut out = format!("{indent}/**\n");
            for line in lines {
                let _ = writeln!(
                    out,
                    "{indent} *{}{line}",
                    if line.is_empty() { "" } else { " " }
                );
            }
            out.push_str(indent);
            out.push_str(" */\n");
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::{RESERVED, TypeScript};

    /// Declares a type of the plugin's own with each name, and returns the
    /// panic message that each one raises when it is named.
    macro_rules! refusals {
        ($($name:ident)*) => {{
            $(
                #[allow(
                    non_camel_case_types,
                    clippy::upper_case_acronyms,
                    reason = "each type has a name that the bindings use"
                )]
                #[derive(ts_rs::TS)]
                struct $name;
            )*
            [$(refusal(TypeScript::of::<$name>)),*]
        }};
    }

    /// Returns the message of the panic that `name` raises when it names its
    /// type in a new collection.
    fn refusal(name: fn(&mut TypeScript) -> String) -> String {
        let panic = catch_unwind(AssertUnwindSafe(|| name(&mut TypeScript::new())))
            .expect_err("the name is refused");
        panic.downcast_ref::<String>().cloned().unwrap_or_default()
    }

    #[test]
    fn a_type_with_a_name_that_the_bindings_use_is_refused() {
        let refusals = refusals!(
            Params Remaps Commands Values PARAMS useParam useRemap useValue useCommand
            usePresets webviewHooks HAPTO_CHANNEL HAPTO_EMPTY Array
        );
        assert_eq!(refusals.len(), RESERVED.len());
        for (name, refusal) in RESERVED.iter().zip(refusals) {
            let called = format!("is called {name} in TypeScript");
            assert!(refusal.contains(&called), "{refusal}");
        }
    }

    /// The statement for a plugin without presets is the one from before
    /// presets, byte for byte, so its page's bindings didn't change.
    #[test]
    fn the_hooks_of_a_plugin_without_presets_are_as_they_were() {
        const HOOKS: &str = concat!(
            "\n/** The page's hooks, typed by the plugin's parameters, commands and values. Their\n",
            "    client on the WebView is made when a hook first runs. */\n",
            "export const { useParam, useValue, useCommand } = ",
            "webviewHooks<Params, HAPTO_EMPTY, Commands, Values>(PARAMS);\n",
        );
        const HOOKS_WITH_REMAPS: &str = concat!(
            "\n/** The page's hooks, typed by the plugin's parameters, remaps, commands and values.\n",
            "    Their client on the WebView is made when a hook first runs. */\n",
            "export const { useParam, useRemap, useValue, useCommand } = ",
            "webviewHooks<Params, HAPTO_EMPTY, Commands, Values, Remaps>(PARAMS);\n",
        );
        assert_eq!(super::hooks(false, false), HOOKS);
        assert_eq!(super::hooks(true, false), HOOKS_WITH_REMAPS);
    }

    #[test]
    fn the_hooks_name_use_remap_and_use_presets_only_where_the_plugin_has_them() {
        let plain = super::hooks(false, false);
        assert!(plain.contains(
            "typed by the plugin's parameters, commands and values. Their\n    client on"
        ));
        assert!(plain.contains(
            "export const { useParam, useValue, useCommand } = \
             webviewHooks<Params, HAPTO_EMPTY, Commands, Values>(PARAMS);"
        ));
        let both = super::hooks(true, true);
        assert!(both.contains("remaps, commands and values.\n    Their client on"));
        assert!(both.contains(
            "export const { useParam, useRemap, useValue, useCommand, usePresets } = \
             webviewHooks<Params, HAPTO_EMPTY, Commands, Values, Remaps>(PARAMS);"
        ));
    }

    #[test]
    fn a_type_named_as_one_of_the_page_s_imports_is_declared() {
        /// A type of the plugin's own named `Channel`, as a MIDI plugin's may
        /// be.
        #[derive(ts_rs::TS)]
        struct Channel;

        let mut types = TypeScript::new();
        assert_eq!(types.of::<Channel>(), "Channel");
        assert_eq!(types.channel_of::<u32>(), "HAPTO_CHANNEL<number>");
        assert_eq!(types.declarations().count(), 1);
    }
}
