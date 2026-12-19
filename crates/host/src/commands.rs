//! The commands that a plugin's page calls: the functions of the impl block
//! that [`commands`](crate::commands) marks, which the plugin names in
//! [`Plugin::COMMANDS`](crate::Plugin::COMMANDS).
//!
//! An editor calls a command through its parts
//! ([`EditorParts::call`](crate::EditorParts::call)), and the call waits for
//! the plugin's next tick, which runs it with the plugin borrowed mutably,
//! after Hapto's own tick and before [`Plugin::idle`](crate::Plugin::idle).
//! A plain command returns at once, and an async one's future runs on the
//! [runtime](crate::async_runtime) and answers the call when it ends. The
//! standalone app writes the page's TypeScript for the commands from the same
//! table.

mod calls;
mod channel;
// Hidden, so that clippy's doc lints skip its items, which are public only
// through the hidden `__private`.
#[doc(hidden)]
pub(crate) mod private;
mod refusals;

use serde_json::Value as Json;

pub(crate) use calls::CallQueue;
pub use calls::Reply;
#[cfg(hapto_editor)]
pub(crate) use calls::run_calls;
pub use channel::{Channel, SendError};

use crate::Plugin;
use crate::typescript::{TypeScript, interface};
use private::{Begun, Context, Encoded, Task};

/// The commands of a plugin's page: the functions of the impl block that
/// [`commands`](crate::commands) marks.
///
/// A plugin names them in [`Plugin::COMMANDS`](crate::Plugin::COMMANDS) with
/// [`Commands::methods`]. The default is [`Commands::NONE`], for a plugin
/// whose page calls none.
///
/// # Examples
///
/// A plugin's commands, and a test's call of one as the page makes it:
///
/// ```
#[doc = include_str!("../doc/commands.rs")]
/// use hapto_host::{Commands, Driver, Plugin};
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
/// assert_eq!(Panel::COMMANDS.names().collect::<Vec<_>>(), ["rename"]);
///
/// let (params, parts) = Parts::for_plugin::<Panel>()?;
/// let driver = Driver::of(&parts);
/// let mut panel = Panel::new(params, parts);
/// let lead = json!({ "name": "Lead" });
/// assert_eq!(driver.call(&mut panel, "rename", lead), Ok(json!(null)));
/// assert_eq!(panel.name, "Lead");
/// let empty = json!({ "name": "" });
/// assert!(driver.call(&mut panel, "rename", empty).is_err());
/// # Ok::<(), Box<dyn std::error::Error>>(())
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

    /// Returns the interface `Commands`, and collects in `types` the
    /// declarations of the types that it names.
    pub(crate) fn interface(&self, types: &mut TypeScript) -> String {
        let members = self
            .list
            .iter()
            .map(|command| (command.name, command.docs, (command.signature)(types)));
        interface(
            "The plugin's commands, by name: what each takes and what it returns.",
            "Commands",
            members,
        )
    }

    /// Begins the call of `command` with `args` on `plugin`. A plain command
    /// runs, and an async one returns its future.
    pub(crate) fn begin(
        &self,
        plugin: &mut P,
        command: &str,
        args: Json,
        cx: &mut Context<P>,
    ) -> Begun {
        let Some(found) = self.list.iter().find(|found| found.name == command) else {
            return Begun::Done(Err(format!("the plugin has no command {command:?}")));
        };
        match &found.run {
            Run::Now(run) => Begun::Done(run(plugin, args, cx)),
            Run::Later(start) => match start(args, cx) {
                Ok(task) => Begun::Running(task),
                Err(error) => Begun::Done(Err(error)),
            },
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
/// doc comment, how it runs, and its TypeScript.
#[doc(hidden)]
pub struct Command<P: 'static> {
    name: &'static str,
    docs: &'static str,
    run: Run<P>,
    signature: fn(&mut TypeScript) -> String,
}

impl<P: 'static> Command<P> {
    /// Returns the command named `name`. `run` decodes its arguments and runs
    /// it, and `signature` writes its arguments' and result's TypeScript.
    #[doc(hidden)]
    pub const fn new(
        name: &'static str,
        docs: &'static str,
        run: Run<P>,
        signature: fn(&mut TypeScript) -> String,
    ) -> Self {
        Command {
            name,
            docs,
            run,
            signature,
        }
    }
}

/// How a command runs, as [`commands`](crate::commands) writes it.
#[doc(hidden)]
pub enum Run<P: 'static> {
    /// A plain command: it decodes its arguments, runs with the plugin, and
    /// encodes its result as JSON text, or says why it failed.
    Now(fn(&mut P, Json, &mut Context<P>) -> Encoded),
    /// An async command: it decodes its arguments at once, or says why they
    /// don't fit, and returns the future that runs it on the runtime.
    Later(fn(Json, &mut Context<P>) -> Result<Task, String>),
}

impl<P: 'static> std::fmt::Debug for Run<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Run::Now(_) => "Now",
            Run::Later(_) => "Later",
        })
    }
}

impl<P: 'static> std::fmt::Debug for Command<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Command")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}
