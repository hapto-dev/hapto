//! The commands that a plugin's page calls: the functions of the impl block
//! that [`commands`](crate::commands) marks, which the plugin names in
//! [`Plugin::COMMANDS`](crate::Plugin::COMMANDS).
//!
//! An editor calls a command through its parts
//! ([`EditorParts::call`](crate::EditorParts::call)), and the call waits for
//! the plugin's next tick, which runs it with the plugin borrowed mutably,
//! after Hapto's own tick and before [`Plugin::idle`](crate::Plugin::idle).
//! A command returns at once. The standalone app writes the
//! page's TypeScript for the commands from the same table
//! ([`Commands::typescript`]).

mod calls;
#[doc(hidden)]
pub mod private;
mod refusals;

use std::fmt::Write as _;

use serde_json::Value as Json;

pub(crate) use calls::CallQueue;
#[cfg(hapto_editor)]
pub(crate) use calls::run_calls;

use crate::Plugin;
use private::TypeScript;

/// The commands of a plugin's page: the functions of the impl block that
/// [`commands`](crate::commands) marks.
///
/// A plugin names them in [`Plugin::COMMANDS`](crate::Plugin::COMMANDS) with
/// [`Commands::methods`]. The default is [`Commands::NONE`], for a plugin
/// whose page calls none.
///
/// # Examples
///
/// A plugin's commands, their TypeScript, and a test's call of one as the
/// page makes it:
///
/// ```
#[doc = include_str!("../doc/commands.rs")]
/// use hapto_host::{Commands, Plugin};
/// use serde_json::json;
///
/// struct Panel {
///     name: String,
/// }
///
/// #[hapto_host::commands]
/// impl Panel {
///     /// Renames the plugin, which needs a name.
///     fn rename(&mut self, name: String) -> Result<(), String> {
///         if name.is_empty() {
///             return Err("a name is never empty".into());
///         }
///         self.name = name;
///         Ok(())
///     }
/// }
///
/// impl Plugin for Panel {
///     const COMMANDS: Commands<Self> = Commands::methods();
///     // ...
/// #   rest_of_plugin!(Panel { name: String::new() });
/// }
///
/// let commands = Panel::COMMANDS;
/// assert_eq!(commands.names().collect::<Vec<_>>(), ["rename"]);
/// let module = commands.typescript();
/// let rename = "rename: { args: { name: string }; returns: null };";
/// assert!(module.contains(rename));
///
/// let mut panel = Panel { name: String::new() };
/// let lead = json!({ "name": "Lead" });
/// assert_eq!(commands.call(&mut panel, "rename", lead), Ok(json!(null)));
/// assert_eq!(panel.name, "Lead");
/// let empty = json!({ "name": "" });
/// assert!(commands.call(&mut panel, "rename", empty).is_err());
/// ```
pub struct Commands<P: 'static> {
    list: &'static [Command<P>],
}

impl<P: 'static> Commands<P> {
    /// No commands, the default of
    /// [`Plugin::COMMANDS`](crate::Plugin::COMMANDS).
    pub const NONE: Commands<P> = Commands { list: &[] };

    /// Returns the commands of `P`'s impl block that
    /// [`commands`](crate::commands) marks. [`Commands`] shows one.
    pub const fn methods() -> Commands<P>
    where
        P: CommandMethods,
    {
        Commands { list: P::LIST }
    }

    /// Returns the commands' names, in the order the impl block lists them.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + use<P> {
        self.list.iter().map(|command| command.name)
    }

    /// Returns the TypeScript module that types the page's calls: an
    /// interface `Commands` with each command's arguments and result, for
    /// `createHooks<Params, Events, Commands, Values>`, and a declaration of
    /// each type of the plugin's own that they name.
    ///
    /// The module has no header, so the program that writes it to a file adds
    /// one that says where the file comes from and how to write it again.
    /// [`Commands`] shows one.
    ///
    /// # Panics
    ///
    /// When two of the types that the commands name have one TypeScript name
    /// and different declarations, or one is named `Commands`, the name of
    /// the interface. Rename it, or give it a name of its own with
    /// `#[ts(rename = "...")]`.
    pub fn typescript(&self) -> String {
        let mut types = TypeScript::new();
        let mut out = String::from(
            "/** The plugin's commands, by name: what each takes and what it returns, for\n    \
             `createHooks<Params, Events, Commands, Values>`. */\n\
             export interface Commands {\n",
        );
        for command in self.list {
            let signature = (command.signature)(&mut types);
            out.push_str(&jsdoc(command.docs, "  "));
            let _ = writeln!(out, "  {}: {signature};", command.name);
        }
        out.push_str("}\n");
        for declaration in types.declarations() {
            let _ = write!(out, "\n{declaration}\n");
        }
        out
    }

    /// Calls `command` on `plugin` with `args`, as a page's call does, and
    /// returns its result. It is for a test, which has no host to tick the
    /// plugin, and the engine's tick calls a page's command through it too.
    /// `args` is an object keyed by the command's parameter names, or `null`
    /// for a command that takes none. [`Commands`] shows one.
    ///
    /// # Errors
    ///
    /// The text that the page's call would reject with: the command's error,
    /// or why its arguments don't fit, or that the plugin has no command of
    /// that name.
    ///
    /// # Panics
    ///
    /// When the command panics.
    pub fn call(&self, plugin: &mut P, command: &str, args: Json) -> Result<Json, String> {
        match self.list.iter().find(|found| found.name == command) {
            Some(found) => (found.call)(plugin, args),
            None => Err(format!("the plugin has no command {command:?}")),
        }
    }
}

/// Whether `P`'s [`Plugin::COMMANDS`] names its marked block, which the code
/// that [`commands`](crate::commands) writes checks while compiling.
#[doc(hidden)]
pub const fn named<P: Plugin + CommandMethods>() -> bool {
    P::COMMANDS.list.len() == P::LIST.len()
}

impl<P: 'static> Clone for Commands<P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P: 'static> Copy for Commands<P> {}

impl<P: 'static> std::fmt::Debug for Commands<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.names()).finish()
    }
}

/// The commands of an impl block that [`commands`](crate::commands) marks.
/// The macro implements it, never a plugin.
///
/// # Examples
///
/// [`Commands::methods`] reads it for the type whose block is marked:
///
/// ```
#[doc = include_str!("../doc/commands.rs")]
/// use hapto_host::{CommandMethods, Commands, Plugin};
///
/// struct Panel {
///     name: String,
/// }
///
/// #[hapto_host::commands]
/// impl Panel {
///     /// Says hello.
///     fn greet(&self, name: String) -> String {
///         format!("hello, {name}, from {}", self.name)
///     }
/// }
///
/// impl Plugin for Panel {
///     const COMMANDS: Commands<Self> = Commands::methods();
///     // ...
/// #   rest_of_plugin!(Panel { name: String::new() });
/// }
///
/// fn names<P: CommandMethods>() -> Vec<&'static str> {
///     Commands::<P>::methods().names().collect()
/// }
///
/// assert_eq!(names::<Panel>(), ["greet"]);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no impl block marked `#[hapto_host::commands]`",
    label = "`Commands::methods` reads the commands of this type's marked impl block",
    note = "mark the impl block that holds the page's commands with `#[hapto_host::commands]`"
)]
pub trait CommandMethods: Sized + 'static {
    /// Each function of the block, in its order.
    #[doc(hidden)]
    const LIST: &'static [Command<Self>];
}

/// One command, as [`commands`](crate::commands) writes it: its name, its
/// doc comment, the call that runs it, and its TypeScript.
#[doc(hidden)]
pub struct Command<P: 'static> {
    name: &'static str,
    docs: &'static str,
    call: fn(&mut P, Json) -> Result<Json, String>,
    signature: fn(&mut TypeScript) -> String,
}

impl<P: 'static> Command<P> {
    /// Returns the command named `name`. `call` decodes its arguments, runs it
    /// on the plugin and encodes its result, or says why it failed, and
    /// `signature` writes its arguments' and result's TypeScript.
    #[doc(hidden)]
    pub const fn new(
        name: &'static str,
        docs: &'static str,
        call: fn(&mut P, Json) -> Result<Json, String>,
        signature: fn(&mut TypeScript) -> String,
    ) -> Self {
        Command {
            name,
            docs,
            call,
            signature,
        }
    }
}

impl<P: 'static> std::fmt::Debug for Command<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Command")
            .field("name", &self.name)
            .finish_non_exhaustive()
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
