//! A plugin's editor, as an exporter opens it inside the host's window: the
//! [`Editor`] trait, which knows no toolkit, its [`Size`], and the
//! [`EditorParts`] that a plugin makes it from.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;

use hapto_learn::{Learn, Remap};
use hapto_params::UiParams;
use serde_json::Value as Json;

use crate::commands::CallQueue;
use crate::ipc::Reply;
use crate::parts::LearnLink;
use crate::presets::PresetLibrary;
use crate::values::Values;
use crate::values::private::BindValue;
use crate::{ParentWindow, Parts, PluginInfo, ValueFields};

/// A size in logical pixels: at a scale of 1, as many as the screen's; at 2,
/// each is two by two of them.
///
/// # Examples
///
/// ```
/// use hapto_host::Size;
///
/// let size = Size { width: 480, height: 320 };
/// // At a scale of 1.5 the host's window is this many of the screen's pixels.
/// let scale = 1.5;
/// let screen = (f64::from(size.width) * scale, f64::from(size.height) * scale);
/// assert_eq!(screen, (720.0, 480.0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Size {
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

/// A plugin's editor: what it shows inside the window a host makes for it.
///
/// A plugin hands one out from [`Plugin::editor`](crate::Plugin::editor),
/// once for each view a host asks for. The exporter then drives it, and the
/// plugin writes nothing more: no pump and no timer. In order:
///
/// 1. [`size`](Self::size), once: the size the host's window is made for.
/// 2. [`set_scale`](Self::set_scale) and [`set_size`](Self::set_size), each
///    when the host gave a value the editor was not told yet, then
///    [`open`](Self::open) with the host's window. An error there leaves
///    nothing shown in the window and is a fault of the instance, with its
///    text in the fault report; the host is told the editor did not open,
///    and the audio goes on.
/// 3. While open, [`set_size`](Self::set_size) and
///    [`set_scale`](Self::set_scale) as the host resizes the window or moves
///    it to a screen of another scale, and [`tick`](Self::tick) on each of
///    the plugin's main-thread ticks, after
///    [`Plugin::idle`](crate::Plugin::idle).
/// 4. [`close`](Self::close) when the host removes it, when the view goes
///    while open, or after a panic in [`tick`](Self::tick), which is caught
///    and is a fault of the instance. Another [`open`](Self::open) may
///    follow, with a new window.
///
/// The host may call back into the exporter from inside any of these, while
/// the editor is still in the call. The exporter never calls into an editor
/// that is in a call already. A size, a scale or a close that arrives then
/// waits until the call returns, so a close the host asks for while
/// [`open`](Self::open) runs comes right after it. A window the host hands
/// over after such a close, while the call it waits for still runs, is
/// refused as an open that failed, and stays empty until the host hands one
/// over again.
///
/// On Windows, once any editor has opened, the plugin's module stays loaded
/// until the process ends, even when the host unloads it and loads it again.
/// So what an editor registers with the system, such as a window class,
/// stays valid for the life of the process, and the module's statics keep
/// their values into the host's next load. An editor still removes what it
/// made at [`close`](Self::close). It registers nothing with the system
/// before it is first told a scale or a size, or opened: the plugin makes
/// it, and its [`size`](Self::size) is read, before the module is kept
/// loaded, and a host may release a view it never attached and unload the
/// module.
///
/// Thread: main. An editor is not `Send`: every call, and its drop, is on
/// the plugin's main thread.
///
/// # Examples
///
/// An editor that keeps the size it is given, and counts its ticks:
///
/// ```
/// use std::error::Error;
///
/// use hapto_host::{Editor, ParentWindow, Size};
///
/// #[derive(Default)]
/// struct Counter {
///     size: Option<Size>,
///     ticks: u32,
/// }
///
/// impl Editor for Counter {
///     fn size(&self) -> Size {
///         Size { width: 400, height: 300 }
///     }
///
///     fn open(&mut self, _parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
///         // A real editor makes its window inside the parent here.
///         Ok(())
///     }
///
///     fn close(&mut self) {}
///
///     fn set_size(&mut self, size: Size) {
///         self.size = Some(size);
///     }
///
///     fn set_scale(&mut self, _scale: f64) {}
///
///     fn tick(&mut self) {
///         self.ticks += 1;
///     }
/// }
///
/// let mut editor = Counter::default();
/// editor.set_size(Size { width: 600, height: 450 });
/// editor.tick();
/// assert_eq!((editor.size, editor.ticks), (Some(Size { width: 600, height: 450 }), 1));
/// ```
pub trait Editor {
    /// Returns the size it opens at, in logical pixels. Read once, before
    /// the host makes its window.
    fn size(&self) -> Size;

    /// Opens inside `parent`, the window the host made for it, which may be
    /// borrowed only during this call: [`ParentWindow`] says how long the
    /// host keeps it.
    ///
    /// # Errors
    ///
    /// Whatever kept it from opening, such as a toolkit the system lacks. It
    /// leaves nothing shown inside `parent`: what it made there and cannot
    /// remove, it hides, and that goes with the parent.
    /// [`close`](Self::close) is not called after it.
    fn open(&mut self, parent: &ParentWindow) -> Result<(), Box<dyn Error>>;

    /// Closes: whatever [`open`](Self::open) made inside the parent goes.
    fn close(&mut self);

    /// Takes the size the host gave the window, in logical pixels.
    fn set_size(&mut self, size: Size);

    /// Takes the host's scale for the window: 1 at the system's base
    /// density, 1.5 at 150 %.
    fn set_scale(&mut self, scale: f64);

    /// Handles one main-thread tick while open, after the plugin's
    /// [`idle`](crate::Plugin::idle), so it shows what that tick changed.
    fn tick(&mut self);
}

/// What a plugin's [`editor`](crate::Plugin::editor) is made from: the
/// plugin's info, the handle that the editor writes the parameters through,
/// and the way to call the plugin's [commands](crate::Commands). Its writes
/// are a user's, so undo records them when it is on.
///
/// The exporter makes them from the instance's [`Parts`] before it hands the
/// parts to [`Plugin::new`](crate::Plugin::new), and keeps them for the
/// instance's life, so they still work after a plugin drops its parts. They
/// hold the parameter set's one UI handle, so
/// [`ParamSet::take_ui`](hapto_params::ParamSet::take_ui) returns `None`
/// while the instance lives, and an editor takes the handle from them. A
/// plugin's own values for its editor stay on the plugin, which `editor`
/// borrows, and its commands are its own methods.
///
/// # Examples
///
/// What an editor keeps of them: the plugin's name for its title, and a
/// clone of the handle for its writes.
///
/// ```
/// use hapto_host::EditorParts;
/// use hapto_params::UiParams;
///
/// struct Panel {
///     title: &'static str,
///     ui: UiParams,
/// }
///
/// fn panel(parts: &EditorParts) -> Panel {
///     Panel {
///         title: parts.info().name,
///         ui: parts.ui().clone(),
///     }
/// }
/// ```
#[derive(Debug, Clone)]
pub struct EditorParts {
    info: PluginInfo,
    ui: UiParams,
    /// The calls that wait for the plugin's tick, which every clone shares
    /// with the engine.
    calls: Rc<CallQueue>,
    /// The values of the plugin's page.
    values: Values,
    /// The plugin's remaps.
    remaps: &'static [Remap],
    /// The plugin's MIDI learn, which the plugin may turn on after these
    /// parts were made.
    learn: LearnLink,
    /// The plugin's presets.
    presets: PresetLibrary,
}

impl EditorParts {
    /// Returns the editor's parts of the plugin whose parts are `parts`. An
    /// exporter makes them before it hands the parts to
    /// [`Plugin::new`](crate::Plugin::new), and so does a test that builds a
    /// plugin with no host.
    pub fn of(parts: &Parts) -> EditorParts {
        EditorParts {
            info: *parts.info(),
            ui: parts.ui().clone(),
            calls: Rc::new(CallQueue::new(Arc::clone(parts.mailbox()))),
            values: parts.values(),
            remaps: parts.remaps(),
            learn: parts.learn_link(),
            presets: parts.presets().clone(),
        }
    }

    /// Returns the plugin's presets, which a page lists, loads and saves.
    ///
    /// Thread: main.
    pub fn presets(&self) -> &PresetLibrary {
        &self.presets
    }

    /// Returns the plugin's info.
    pub fn info(&self) -> &PluginInfo {
        &self.info
    }

    /// Returns the handle that the editor writes the parameters through.
    /// Its writes are a user's, so undo records them when it is on.
    pub fn ui(&self) -> &UiParams {
        &self.ui
    }

    /// Returns whether the plugin has turned learn on
    /// ([`Parts::midi_learn`]). It tells learn that is off from learn that is
    /// borrowed, for which [`with_learn`](Self::with_learn) also returns
    /// `None`.
    ///
    /// Thread: main.
    pub fn has_learn(&self) -> bool {
        self.learn.get().is_some()
    }

    /// Runs `f` on learn's main-thread side and returns its result, or
    /// returns `None` if the plugin hasn't turned learn on
    /// ([`Parts::midi_learn`]) or learn is borrowed, as while the plugin
    /// holds the guard that [`Parts::learn`] returns. An editor arms learn on
    /// a control, forgets the control's mapping and shows its state this way.
    /// In a test that keeps neither the parts nor a [`Driver`](crate::Driver),
    /// it also returns `None` once the parts are gone.
    ///
    /// Thread: main.
    ///
    /// # Examples
    ///
    /// Whether a controller drives a parameter, for a control to show:
    ///
    /// ```
    /// use hapto_host::EditorParts;
    /// use hapto_params::ParamId;
    ///
    /// fn learned(parts: &EditorParts, param: ParamId) -> bool {
    ///     parts
    ///         .with_learn(|learn| learn.mapping(param).is_some())
    ///         .unwrap_or(false)
    /// }
    /// ```
    pub fn with_learn<R>(&self, f: impl FnOnce(&mut Learn) -> R) -> Option<R> {
        self.learn.with(f)
    }

    /// Returns the remaps that [`Plugin::REMAPS`](crate::Plugin::REMAPS)
    /// names. Learn takes them once the plugin turns it on.
    ///
    /// Thread: main.
    pub fn remaps(&self) -> &'static [Remap] {
        self.remaps
    }

    /// Hands each field of `values` to `to`, keyed by its name. An editor
    /// that shows the plugin's values calls it, never a plugin.
    ///
    /// # Panics
    ///
    /// When `V` isn't the struct that
    /// [`Plugin::VALUES`](crate::Plugin::VALUES) names.
    #[doc(hidden)]
    pub fn bind_values<V: ValueFields, B: BindValue>(&self, values: &V, to: &mut B) {
        self.values.bind(values, to);
    }

    /// Returns whether [`Plugin::VALUES`](crate::Plugin::VALUES) names a
    /// struct of values. An editor that shows values reads it to check that
    /// its page binds them.
    #[doc(hidden)]
    pub fn names_values(&self) -> bool {
        !self.values.is_none()
    }

    /// Calls the plugin's command `command` with `args`, and hands its
    /// result, and the messages of the channels that `args` names, to
    /// `reply`. A closure that takes the result is a [`Reply`].
    ///
    /// The call waits for the plugin's next tick, which runs it with the
    /// plugin borrowed mutably after Hapto's own tick and before
    /// [`Plugin::idle`](crate::Plugin::idle), so the plugin's idle sees what
    /// it did. A plain command's result reaches `reply` then, and an async
    /// command's at the first tick after its future ends. `args` is an object
    /// keyed by the command's parameter names, or `null` for a command that
    /// takes none. The commands are those that
    /// [`Plugin::COMMANDS`](crate::Plugin::COMMANDS) names, and a name that
    /// isn't one is answered with an error. A call that is still waiting or
    /// running when the instance ends is never answered, and `reply` is
    /// dropped with the last of the editor's parts.
    ///
    /// The page's editor in `hapto-webview` calls the plugin's commands this
    /// way for its page.
    pub fn call(&self, command: &str, args: Json, reply: impl Reply) {
        self.calls.push(command, args, Rc::new(RefCell::new(reply)));
    }

    /// Whether one of the plugin's commands, or a closure that one of its
    /// [handles](crate::PluginHandle) sent, is running now. Either may run a
    /// message loop of its own, such as a file dialog's, and the editor's
    /// messages then arrive inside it, so an editor that would take the
    /// keyboard from such a dialog checks this first.
    pub fn in_command(&self) -> bool {
        self.calls.running()
    }

    /// The calls that wait for the plugin's tick.
    #[cfg(hapto_editor)]
    pub(crate) fn calls(&self) -> &CallQueue {
        &self.calls
    }
}
