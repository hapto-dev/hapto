//! What the code that [`commands`](crate::commands) writes calls: the
//! decoding of a call's arguments, the encoding of its result, and the
//! TypeScript of both. Not for plugins.
//!
//! A command may return a plain value or a `Result`. The written code tells
//! them apart by autoref. It calls `(&marker).output_kind()` on a
//! `PhantomData` of the result's type, and method lookup picks
//! [`ResultKind`]'s method for a `Result` and [`ValueKind`]'s for any other
//! type, because `ValueKind`'s `&self` is one reference further away. Each
//! parameter's type picks where its value comes from the same way:
//! [`HandleKind`] for a [`PluginHandle`], which Hapto passes in,
//! [`ChannelKind`] for a [`Channel`], and [`JsonKind`] for any other type,
//! which the page's arguments hold.

use std::any::TypeId;
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::collections::btree_map::Entry;
use std::fmt::Display;
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::{Arc, Weak};

use serde::Serialize;
use serde::de::DeserializeOwned;
pub use serde_json::Value as Json;
use serde_json::{Map, Value};
use ts_rs::{Config, TS, TypeVisitor};

use super::channel::{ChannelArg, Opened};
pub use super::{Command, Run, named};
use crate::PluginHandle;
use crate::ipc::Channel;
use crate::mailbox::Mailbox;

/// An async command's future, which the runtime runs. It ends with the
/// command's result, encoded.
pub type Task = Pin<Box<dyn Future<Output = Result<Json, String>> + Send>>;

/// How a call began: a plain command's result, or an async one's future.
pub(crate) enum Begun {
    Done(Result<Json, String>),
    Running(Task),
}

/// What a call's code takes besides its arguments: the instance's mailbox,
/// which the plugin's handle and the call's channels send through, and the
/// channels that the arguments opened.
#[derive(Debug)]
pub struct Context<P: 'static> {
    mailbox: Arc<Mailbox>,
    opened: Vec<Opening>,
    plugin: PhantomData<fn(&mut P)>,
}

/// A channel that a call's arguments opened.
#[derive(Debug)]
pub(crate) struct Opening {
    /// Its number among the instance's channels.
    pub(crate) number: u64,
    /// The page's number for it.
    pub(crate) page: u32,
    /// Its end on the native side, which an editor's call closes when the
    /// page is gone.
    #[cfg_attr(
        not(hapto_editor),
        expect(
            dead_code,
            reason = "only an exporter that shows an editor routes channels"
        )
    )]
    pub(crate) opened: Weak<Opened>,
}

impl<P: 'static> Context<P> {
    /// Returns the context of a call of the instance whose mailbox is
    /// `mailbox`.
    pub(crate) fn new(mailbox: &Arc<Mailbox>) -> Context<P> {
        Context {
            mailbox: Arc::clone(mailbox),
            opened: Vec::new(),
            plugin: PhantomData,
        }
    }

    /// Returns the channels that the arguments opened.
    pub(crate) fn into_opened(self) -> Vec<Opening> {
        self.opened
    }
}

/// A call's arguments as the page sent them, as an object whose keys are
/// the command's parameter names, which the written code takes one by one.
#[derive(Debug)]
pub struct Args {
    command: &'static str,
    fields: Map<String, Value>,
}

impl Args {
    /// Returns the arguments of a call of `command`, which the page sends as
    /// an object, or as nothing, read as `null`, when it sends none.
    ///
    /// # Errors
    ///
    /// Says that the arguments are not an object.
    pub fn new(command: &'static str, args: Json) -> Result<Args, String> {
        match args {
            Value::Object(fields) => Ok(Args { command, fields }),
            Value::Null => Ok(Args {
                command,
                fields: Map::new(),
            }),
            _ => Err(format!(
                "the arguments of {command:?} are not an object keyed by its parameters' names"
            )),
        }
    }

    /// Takes the argument `name`. A missing one reads as `null`, which an
    /// `Option` takes as `None`.
    ///
    /// # Errors
    ///
    /// Says which argument is missing or doesn't fit its type, and why.
    pub fn take<T: DeserializeOwned>(&mut self, name: &str) -> Result<T, String> {
        let command = self.command;
        match self.fields.remove(name) {
            Some(value) => T::deserialize(value).map_err(|error| {
                format!("the argument {name:?} of {command:?} doesn't fit: {error}")
            }),
            None => T::deserialize(Value::Null)
                .map_err(|_| format!("the call of {command:?} has no argument {name:?}")),
        }
    }

    /// Checks that every argument was taken.
    ///
    /// # Errors
    ///
    /// Names an argument the command has no parameter for.
    pub fn finish(self) -> Result<(), String> {
        match self.fields.keys().next() {
            None => Ok(()),
            Some(name) => Err(format!(
                "the command {:?} has no parameter {name:?}",
                self.command
            )),
        }
    }
}

/// Returns a command's TypeScript from the fields of its arguments, each
/// `None` for a parameter that the page sends nothing for, and its result's
/// type.
pub fn signature(fields: Vec<Option<String>>, returns: &str) -> String {
    let fields: Vec<String> = fields.into_iter().flatten().collect();
    let args = if fields.is_empty() {
        String::from("void")
    } else {
        format!("{{ {} }}", fields.join("; "))
    };
    format!("{{ args: {args}; returns: {returns} }}")
}

/// The kind of a command's parameter whose type is a [`PluginHandle`], which
/// Hapto passes in, and which the page sends nothing for.
#[derive(Debug, Clone, Copy)]
pub struct AsHandle;

/// Gives [`AsHandle`] for a marker of a [`PluginHandle`].
pub trait HandleKind {
    /// Returns the kind.
    fn param_kind(&self) -> AsHandle {
        AsHandle
    }
}

impl<P> HandleKind for PhantomData<PluginHandle<P>> {}

/// A handle that a command of `P` may take: `P`'s own.
#[diagnostic::on_unimplemented(
    message = "a command takes `PluginHandle<Self>`, the handle of the plugin whose block it is in",
    label = "this handle is of another type than the plugin's"
)]
pub trait OwnHandle<P: 'static> {
    /// Returns the plugin's handle, from the call's context.
    fn from_context(cx: &Context<P>) -> Self;
}

impl<P: 'static> OwnHandle<P> for PluginHandle<P> {
    fn from_context(cx: &Context<P>) -> Self {
        PluginHandle::new(Arc::clone(&cx.mailbox))
    }
}

impl AsHandle {
    /// Returns the plugin's handle, in a `Result` as the other kinds' `take`
    /// returns its value.
    pub fn take<P: 'static, H: OwnHandle<P>>(
        self,
        _: &mut Args,
        cx: &mut Context<P>,
        _: &str,
    ) -> Result<H, String> {
        Ok(H::from_context(cx))
    }

    /// Returns nothing, because the page sends nothing for it.
    pub fn typescript<T>(self, _: PhantomData<T>, _: &mut TypeScript) -> Option<String> {
        None
    }
}

/// The kind of a command's parameter whose type is a [`Channel`], which the
/// page passes as a `Channel` from `@hapto/page`.
#[derive(Debug, Clone, Copy)]
pub struct AsChannel;

/// Gives [`AsChannel`] for a marker of a [`Channel`].
pub trait ChannelKind {
    /// Returns the kind.
    fn param_kind(&self) -> AsChannel {
        AsChannel
    }
}

impl<T> ChannelKind for PhantomData<Channel<T>> {}

impl AsChannel {
    /// Takes the argument `name`, which names one of the page's channels, and
    /// opens the native side's end of it.
    ///
    /// # Errors
    ///
    /// Says that the argument is missing or isn't a channel.
    pub fn take<P: 'static, T>(
        self,
        args: &mut Args,
        cx: &mut Context<P>,
        name: &str,
    ) -> Result<Channel<T>, String> {
        let ChannelArg(page) = args.take(name)?;
        let channel = Channel::open(&cx.mailbox);
        cx.opened.push(Opening {
            number: channel.opened().number(),
            page,
            opened: Arc::downgrade(channel.opened()),
        });
        Ok(channel)
    }

    /// Returns the channel's TypeScript, which names its messages' type.
    pub fn typescript<T: TS + 'static>(
        self,
        _: PhantomData<Channel<T>>,
        types: &mut TypeScript,
    ) -> Option<String> {
        types.channels = true;
        Some(format!("Channel<{}>", types.of::<T>()))
    }
}

/// The kind of a command's parameter of any other type, which the page's
/// arguments hold as JSON.
#[derive(Debug, Clone, Copy)]
pub struct AsJson;

/// Gives [`AsJson`] for a marker of any type but a [`PluginHandle`] or a
/// [`Channel`].
pub trait JsonKind {
    /// Returns the kind.
    fn param_kind(&self) -> AsJson {
        AsJson
    }
}

impl<T: ?Sized> JsonKind for &PhantomData<T> {}

impl AsJson {
    /// Takes the argument `name`.
    ///
    /// # Errors
    ///
    /// Says that the argument is missing or doesn't fit its type, and why.
    pub fn take<P: 'static, T: DeserializeOwned>(
        self,
        args: &mut Args,
        _: &mut Context<P>,
        name: &str,
    ) -> Result<T, String> {
        args.take(name)
    }

    /// Returns the type's TypeScript.
    pub fn typescript<T: TS + 'static + ?Sized>(
        self,
        _: PhantomData<T>,
        types: &mut TypeScript,
    ) -> Option<String> {
        Some(types.of::<T>())
    }
}

/// The kind of a command's result whose type is a `Result`.
#[derive(Debug, Clone, Copy)]
pub struct AsResult;

/// Gives [`AsResult`] for a marker of a `Result`.
pub trait ResultKind {
    /// Returns the kind.
    fn output_kind(&self) -> AsResult {
        AsResult
    }
}

impl<T, E> ResultKind for PhantomData<Result<T, E>> {}

impl AsResult {
    /// Encodes the `Ok` value of `result`, the result of `command`, or gives
    /// its error's text.
    ///
    /// # Errors
    ///
    /// The error's text, or why the value doesn't encode as JSON.
    pub fn encode<T: Serialize, E: Display>(
        self,
        command: &str,
        result: Result<T, E>,
    ) -> Result<Json, String> {
        let value = result.map_err(|error| error.to_string())?;
        encode(command, &value)
    }

    /// Returns the TypeScript of the `Ok` type, which is all that the page
    /// receives, because an error reaches it as the text of a rejected
    /// promise.
    pub fn returns<T: TS + 'static, E>(
        self,
        _: PhantomData<Result<T, E>>,
        types: &mut TypeScript,
    ) -> String {
        types.of::<T>()
    }
}

/// The kind of a command's result whose type is not a `Result`.
#[derive(Debug, Clone, Copy)]
pub struct AsValue;

/// Gives [`AsValue`] for a marker of any type but a `Result`.
pub trait ValueKind {
    /// Returns the kind.
    fn output_kind(&self) -> AsValue {
        AsValue
    }
}

impl<T: ?Sized> ValueKind for &PhantomData<T> {}

impl AsValue {
    /// Encodes `value`, the result of `command`.
    ///
    /// # Errors
    ///
    /// Says why the value doesn't encode as JSON.
    pub fn encode<T: Serialize>(self, command: &str, value: T) -> Result<Json, String> {
        encode(command, &value)
    }

    /// Returns the TypeScript of the type.
    pub fn returns<T: TS + 'static + ?Sized>(
        self,
        _: PhantomData<T>,
        types: &mut TypeScript,
    ) -> String {
        types.of::<T>()
    }
}

/// Encodes `value`, the result of `command`.
fn encode<T: Serialize>(command: &str, value: &T) -> Result<Json, String> {
    serde_json::to_value(value)
        .map_err(|error| format!("the result of {command:?} doesn't encode as JSON: {error}"))
}

/// The TypeScript of the commands' types: each type's name as the page
/// writes it, and a declaration of each type of the plugin's own that they
/// name, collected as they are named.
pub struct TypeScript {
    config: Config,
    /// Whether a command takes a [`Channel`], whose TypeScript type the
    /// module then imports.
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

    /// Whether a command takes a [`Channel`].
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
                name != "Commands",
                "a type that the commands name is named Commands in TypeScript, the name of \
                 the interface that lists the commands, so rename it or give it a name of its \
                 own with #[ts(rename = \"...\")]"
            );
            let docs = T::docs().map(|docs| escape_docs(&docs)).unwrap_or_default();
            let declaration = format!("{docs}export {}", T::decl(&self.config));
            match self.declarations.entry(name) {
                Entry::Vacant(entry) => {
                    entry.insert(declaration);
                }
                Entry::Occupied(entry) => assert!(
                    *entry.get() == declaration,
                    "two of the commands' types are named {} in TypeScript, so rename one or \
                     give it a name of its own with #[ts(rename = \"...\")]",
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
