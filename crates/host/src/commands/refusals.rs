//! The mistakes in a plugin's commands that the compiler, not the macro,
//! reports, as doc tests. The macro's own refusals are checked by their
//! messages in `hapto-macros`.
//!
//! Each `compile_fail` example sits beside a twin that has the mistake fixed
//! and compiles. A `compile_fail` example passes on any error at all, and a
//! stable compiler doesn't check the error code that it names, so the twin,
//! which differs only in the mistake, shows that the mistake causes the
//! error. Each twin is a plugin, as a marked block's type must be, with the
//! rest of its `impl Plugin` hidden.

#![allow(dead_code, reason = "items that exist only to carry doc tests")]

/// A block that the plugin's `impl Plugin` doesn't name.
///
/// ```compile_fail,E0080
#[doc = include_str!("../../doc/commands.rs")]
/// # use hapto_host::{Commands, Plugin};
/// struct Panel;
///
/// #[hapto_host::commands]
/// impl Panel {
///     fn version(&self) -> &'static str {
///         "1.0.0"
///     }
/// }
/// # impl Plugin for Panel {
/// #     rest_of_plugin!(Panel);
/// # }
/// ```
///
/// ```
#[doc = include_str!("../../doc/commands.rs")]
/// # use hapto_host::{Commands, Plugin};
/// struct Panel;
///
/// #[hapto_host::commands]
/// impl Panel {
///     fn version(&self) -> &'static str {
///         "1.0.0"
///     }
/// }
/// # impl Plugin for Panel {
/// #     const COMMANDS: Commands<Self> = Commands::methods();
/// #     rest_of_plugin!(Panel);
/// # }
/// ```
struct Unnamed;

/// A type that ts-rs can't write, as an argument or a result.
///
/// ```compile_fail,E0277
#[doc = include_str!("../../doc/commands.rs")]
/// # use hapto_host::{Commands, Plugin};
/// struct Panel;
///
/// #[derive(serde::Deserialize)]
/// struct Name(String);
///
/// #[hapto_host::commands]
/// impl Panel {
///     fn rename(&mut self, name: Name) {
///         let _ = name;
///     }
/// }
/// # impl Plugin for Panel {
/// #     const COMMANDS: Commands<Self> = Commands::methods();
/// #     rest_of_plugin!(Panel);
/// # }
/// ```
///
/// ```
#[doc = include_str!("../../doc/commands.rs")]
/// # use hapto_host::{Commands, Plugin};
/// struct Panel;
///
/// #[derive(serde::Deserialize, ts_rs::TS)]
/// struct Name(String);
///
/// #[hapto_host::commands]
/// impl Panel {
///     fn rename(&mut self, name: Name) {
///         let _ = name;
///     }
/// }
/// # impl Plugin for Panel {
/// #     const COMMANDS: Commands<Self> = Commands::methods();
/// #     rest_of_plugin!(Panel);
/// # }
/// ```
struct NoTypeScript;

/// An error that has no text.
///
/// ```compile_fail,E0277
#[doc = include_str!("../../doc/commands.rs")]
/// # use hapto_host::{Commands, Plugin};
/// struct Panel;
///
/// #[derive(Debug)]
/// struct Refused;
///
/// #[hapto_host::commands]
/// impl Panel {
///     fn arm(&mut self) -> Result<(), Refused> {
///         Err(Refused)
///     }
/// }
/// # impl Plugin for Panel {
/// #     const COMMANDS: Commands<Self> = Commands::methods();
/// #     rest_of_plugin!(Panel);
/// # }
/// ```
///
/// ```
#[doc = include_str!("../../doc/commands.rs")]
/// # use hapto_host::{Commands, Plugin};
/// struct Panel;
///
/// #[derive(Debug)]
/// struct Refused;
///
/// impl std::fmt::Display for Refused {
///     fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
///         f.write_str("learn is armed already")
///     }
/// }
///
/// #[hapto_host::commands]
/// impl Panel {
///     fn arm(&mut self) -> Result<(), Refused> {
///         Err(Refused)
///     }
/// }
/// # impl Plugin for Panel {
/// #     const COMMANDS: Commands<Self> = Commands::methods();
/// #     rest_of_plugin!(Panel);
/// # }
/// ```
struct ErrorWithNoText;

/// `Commands::methods` for a plugin with no marked block.
///
/// ```compile_fail,E0277
/// use hapto_host::Commands;
///
/// struct Panel;
///
/// const COMMANDS: Commands<Panel> = Commands::methods();
/// ```
///
/// ```
#[doc = include_str!("../../doc/commands.rs")]
/// # use hapto_host::{Commands, Plugin};
/// struct Panel;
///
/// #[hapto_host::commands]
/// impl Panel {}
/// # impl Plugin for Panel {
/// #     const COMMANDS: Commands<Self> = Commands::methods();
/// #     rest_of_plugin!(Panel);
/// # }
/// ```
struct NoMarkedBlock;

/// A handle of another plugin as a command's parameter, which Hapto can't
/// pass in, because the command's own plugin is the one it reaches.
///
/// ```compile_fail,E0277
#[doc = include_str!("../../doc/commands.rs")]
/// # use hapto_host::{Commands, Plugin, PluginHandle};
/// struct Panel;
/// struct Other;
///
/// #[hapto_host::commands]
/// impl Panel {
///     fn keep(plugin: PluginHandle<Other>) {
///         drop(plugin);
///     }
/// }
/// # impl Plugin for Panel {
/// #     const COMMANDS: Commands<Self> = Commands::methods();
/// #     rest_of_plugin!(Panel);
/// # }
/// ```
///
/// ```
#[doc = include_str!("../../doc/commands.rs")]
/// # use hapto_host::{Commands, Plugin, PluginHandle};
/// struct Panel;
///
/// #[hapto_host::commands]
/// impl Panel {
///     fn keep(plugin: PluginHandle<Self>) {
///         drop(plugin);
///     }
/// }
/// # impl Plugin for Panel {
/// #     const COMMANDS: Commands<Self> = Commands::methods();
/// #     rest_of_plugin!(Panel);
/// # }
/// ```
struct HandleOfAnother;
