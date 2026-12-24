//! What Hapto builds for each instance of a plugin and hands to its
//! [`Plugin::new`]: its parameters, and its [`Parts`]; and the [`Driver`]
//! an engine runs the parts through.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::ops::DerefMut;
use std::panic;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use hapto_learn::{Config, Learn, LearnAudio, Remap, SharedControllers};
use hapto_params::{DeclError, Declaration, ParamSet, Params, UiParams, Value};
use hapto_session::{Session, SessionError, SessionUi};
use hapto_undo::{Bound, History};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value as Json;
use serde_json::value::RawValue;

use crate::commands::private::{Begun, Context, Encoded, Opening, Task};
use crate::handle;
use crate::handoff::Handoff;
use crate::mailbox::{Mailbox, Panic, Returned};
use crate::midi_sender::{MidiInbox, MidiSender};
use crate::presets::{Pending, PresetLibrary, Presets};
use crate::values::Values;
use crate::{Event, Plugin, PluginInfo, SavedState, async_runtime};

mod run_time;
mod saved;

pub use run_time::Maker;
use saved::{SavedValue, Synced};

/// One instance's parts, already joined: its parameter set, the session
/// over it, the saved state the host saves and loads through, and undo and
/// MIDI learn once the plugin turns them on.
///
/// Hapto builds them for each instance and hands them to [`Plugin::new`], with
/// the parameters that the plugin's [`Params`](Plugin::Params) declared. It
/// ticks them before each [`idle`](Plugin::idle) and each
/// [`activate`](Plugin::activate) for the instance's life, whether the plugin
/// keeps them or not ([`Driver::tick`] says what the tick does).
///
/// So a plugin keeps them only if it calls them after `new`, for example to
/// reach learn or to make parameters at run time. One that only turns undo or
/// learn on and makes its saved values in `new` keeps the handles that those
/// calls return, and drops the parts.
///
/// They hold the main thread's handles, so a plugin that keeps them is not
/// `Send`. One that wants to be `Send` drops them and keeps its parameters,
/// which are. Through the C interface such a plugin is bound to no thread,
/// so nothing could tick its parts there, and the interface refuses it when
/// its parts hold learn, undo, a saved value or a parameter made at run time.
/// It keeps its parts instead, which binds it to its thread.
///
/// # Examples
///
/// A plugin built with no host, as a test builds one: the parts come from
/// [`for_plugin`](Self::for_plugin), as an exporter's do, and a [`Driver`]
/// ticks them, as the exporter's engine does.
///
/// ```
/// use hapto_host::{Block, Driver, Parts, Plugin, ProcessSetup, Processor, Status};
/// use hapto_params::{Declarer, Float, FloatDecl, Params};
/// use hapto_undo::{Bound, History};
/// # use hapto_host::layout::Stereo;
/// # use hapto_host::{AuCodes, Category, PluginInfo};
///
/// struct Level {
///     gain: Float,
/// }
///
/// impl Params for Level {
///     fn declare(p: &mut Declarer) -> Self {
///         Level { gain: p.add(FloatDecl::new("gain", "Gain", -24.0..=24.0, 0.0)) }
///     }
/// }
///
/// # struct Silent;
/// # impl Processor for Silent {
/// #     type Layout = Stereo;
/// #     fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
/// #         Status::Sleep
/// #     }
/// # }
/// #
/// struct Gain {
///     parts: Parts,
///     params: Level,
///     history: History,
/// }
///
/// impl Plugin for Gain {
/// #   const INFO: PluginInfo = PluginInfo {
/// #       name: "Gain",
/// #       vendor: "Example",
/// #       url: "",
/// #       email: "",
/// #       description: "",
/// #       version: "0.1.0",
/// #       id: "dev.example.gain",
/// #       vst3_class_id: [0; 16],
/// #       au_codes: AuCodes { subtype: *b"gain", manufacturer: *b"Exmp" },
/// #       category: Category::Effect,
/// #       features: &[],
/// #       layouts: &[],
/// #       midi_input: false,
/// #       midi_output: false,
/// #       midi_groups: 1,
/// #       note_controllers: &[],
/// #       registered_controllers: &[],
/// #   };
///     type Params = Level;
/// #   type Processor = Silent;
///
///     fn new(params: Level, mut parts: Parts) -> Self {
///         let history = parts.undo(Bound::default());
///         Gain { parts, params, history }
///     }
/// #
/// #   fn activate(&mut self, _setup: &ProcessSetup) -> Silent {
/// #       Silent
/// #   }
/// }
///
/// let (params, parts) = Parts::for_plugin::<Gain>()?;
/// let driver = Driver::of(&parts);
/// let gain = Gain::new(params, parts);
///
/// // An editor's drag, recorded as one undo step at the next tick.
/// gain.parts.ui().write(gain.params.gain.id(), -6.0);
/// driver.tick();
/// assert_eq!(gain.history.len(), 1);
///
/// // What the host's next save holds.
/// let block: serde_json::Value = serde_json::from_slice(&gain.parts.saved().save())?;
/// assert_eq!(block["parameters"]["gain"], -6.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct Parts {
    set: Arc<ParamSet>,
    saved: Arc<SavedState>,
    params: UiParams,
    /// What the tick reaches, which a [`Driver`] shares.
    ticked: Rc<Ticked>,
    /// The plugin's info: whether it declares MIDI input, which learn and a
    /// [`MidiSender`] need, and what its editor's parts hold.
    info: PluginInfo,
    /// What other threads send to the instance's main thread.
    mailbox: Arc<Mailbox>,
    /// What the plugin sends to its own processor.
    midi_inbox: Arc<MidiInbox>,
    /// The values of the plugin's page, which its editor binds.
    values: Values,
    /// The remaps that learn takes once it's on, and the plugin's page shows.
    remaps: &'static [Remap],
}

/// Raises `panic` again, as a test with no host does with a closure's panic.
fn raise(panic: Panic) {
    panic::resume_unwind(panic)
}

/// Returns the JSON that `serde_json` reads back from `text`, which a
/// command's result or a channel's message carries to the page, for a test to
/// compare with `json!`.
///
/// # Panics
///
/// When `serde_json` can't read `text` back, because it is nested 128 levels
/// deep or more, or holds a number outside an `f64`'s range, such as `1e400`.
fn read_back(text: &RawValue) -> Json {
    serde_json::from_str(text.get()).unwrap_or_else(|error| {
        panic!("a test can't read back the JSON that the page gets: {error}")
    })
}

/// How long [`Driver::call`] waits for an async command to end before it
/// fails the test. It is there to catch a hang, but it counts the command's
/// real work too.
const PATIENCE: Duration = Duration::from_secs(10);

/// Wakes the thread that waits in [`Driver::call`].
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

/// The parts a tick runs.
///
/// Undo and learn are set once, and the saved values are borrowed only
/// while they are captured. So a participant's apply or capture, which runs
/// inside the session's tick, can reach back into the [`Parts`] and finds
/// nothing held. Learn is held across its poll, which runs a learn target's
/// code.
#[derive(Debug)]
struct Ticked {
    session: SessionUi,
    history: OnceCell<History>,
    learn: OnceCell<Rc<RefCell<Learn>>>,
    /// The values [`Parts::saved_value`] made, in the order they were made.
    values: RefCell<Vec<Box<dyn Synced>>>,
    saved: Arc<SavedState>,
    /// Learn's revision when the tick last handed a save the mappings of
    /// the parameters made at run time.
    learned_at: Cell<Option<u64>>,
    /// The room that the plugin's shared controllers are read into, kept
    /// from read to read so a read allocates nothing until the list grows.
    shared: RefCell<SharedControllers>,
    /// The plugin's presets, whose current preset the tick marks modified.
    presets: PresetLibrary,
}

impl Ticked {
    /// Returns what the tick reaches over `session` and `saved`, with undo,
    /// learn and the saved values not yet made, and the library of the
    /// `presets` of the plugin whose id is `id`. `this` is the [`Rc`] that
    /// will hold it, whose pending captures the library takes.
    fn new(
        session: SessionUi,
        saved: Arc<SavedState>,
        presets: Presets,
        id: &'static str,
        this: Weak<Ticked>,
    ) -> Ticked {
        Ticked {
            presets: PresetLibrary::new(presets, id, &saved, &session, this),
            session,
            history: OnceCell::new(),
            learn: OnceCell::new(),
            values: RefCell::new(Vec::new()),
            saved,
            learned_at: Cell::new(None),
            shared: RefCell::new(SharedControllers::new()),
        }
    }

    /// Returns learn's main-thread side, once the plugin has turned it on.
    fn learn(&self) -> Option<Rc<RefCell<Learn>>> {
        self.learn.get().cloned()
    }

    /// Runs `f` on learn's main-thread side and returns its result, or
    /// returns `None` if the plugin hasn't turned learn on or learn is
    /// borrowed, as while the plugin holds the guard that [`Parts::learn`]
    /// returns.
    fn with_learn<R>(&self, f: impl FnOnce(&mut Learn) -> R) -> Option<R> {
        let mut learn = self.learn.get()?.try_borrow_mut().ok()?;
        Some(f(&mut learn))
    }

    /// Runs one tick, in the order [`Driver::tick`] gives.
    fn tick(&self) {
        if let Some(learn) = self.learn.get() {
            // What it committed is the mapping, which a plugin asks learn
            // for.
            let _learned = learn.borrow_mut().poll();
        }
        self.session.tick();
        self.assign_held();
        self.presets.tick();
        if let Some(history) = self.history.get() {
            history.tick();
        }
        self.sync();
        self.capture_learned();
    }

    fn sync(&self) {
        for value in self.values.borrow_mut().iter_mut() {
            value.sync();
        }
    }
}

impl Pending for Ticked {
    /// Captures each participant that its own code held, each saved value
    /// that moved, and the learned mappings of the parameters made at run
    /// time, as the tick does. A saved value or learn that is borrowed,
    /// because the call came from inside its code, waits for the tick.
    fn capture_pending(&self) {
        self.session.capture_held_up();
        if let Ok(mut values) = self.values.try_borrow_mut() {
            for value in values.iter_mut() {
                value.sync();
            }
        }
        self.capture_learned();
    }
}

impl Parts {
    /// Returns the parameters and the parts of a `P`: its set, declared by
    /// `P::Params`, the session over it, and the saved state, which upgrades
    /// an older block with [`P::migrate`](Plugin::migrate).
    ///
    /// The exporters call it for each instance. So does a test that builds a
    /// plugin with no host; the [`Parts`] example is one.
    ///
    /// # Errors
    ///
    /// Returns the [`DeclError`] of the first declaration refused, as
    /// [`ParamSet::declare`] does. An exporter then refuses to build the
    /// instance.
    #[expect(
        clippy::missing_panics_doc,
        reason = "a set and a session made here still have their first UI handles"
    )]
    pub fn for_plugin<P: Plugin>() -> Result<(P::Params, Parts), DeclError> {
        let (set, params) = ParamSet::declare::<P::Params>()?;
        let session = Session::new(&set);
        let mut saved = SavedState::new(&set, &session);
        if P::SCHEMA_VERSION > 0 {
            saved = saved.with_migration(P::SCHEMA_VERSION, P::migrate);
        }
        let saved = Arc::new(saved);
        let parts = Parts {
            saved: Arc::clone(&saved),
            // Both were made above, so each hands out its first handle.
            params: set.take_ui().expect("a new set's first UI handle"),
            ticked: Rc::new_cyclic(|ticked| {
                Ticked::new(
                    session.take_ui().expect("a new session's first UI handle"),
                    saved,
                    P::PRESETS,
                    P::INFO.id,
                    ticked.clone(),
                )
            }),
            set,
            info: P::INFO,
            mailbox: Arc::new(Mailbox::new::<P>()),
            midi_inbox: Arc::default(),
            values: P::VALUES,
            remaps: P::REMAPS,
        };
        Ok((params, parts))
    }

    /// Returns the mailbox that the plugin's handles send to.
    pub(crate) fn mailbox(&self) -> &Arc<Mailbox> {
        &self.mailbox
    }

    /// Returns the inbox that the plugin's MIDI senders send to.
    pub(crate) fn midi_inbox(&self) -> &Arc<MidiInbox> {
        &self.midi_inbox
    }

    /// Returns the parameter set, which the host lists.
    pub fn set(&self) -> &Arc<ParamSet> {
        &self.set
    }

    /// Returns the plugin's info, which its editor's parts copy.
    pub(crate) fn info(&self) -> &PluginInfo {
        &self.info
    }

    /// Returns the values of the plugin's page, which its editor's parts
    /// copy.
    pub(crate) fn values(&self) -> Values {
        self.values
    }

    /// Returns the plugin's remaps, which its editor's parts copy.
    pub(crate) fn remaps(&self) -> &'static [Remap] {
        self.remaps
    }

    /// Returns a weak link to learn, which its editor's parts keep, because
    /// the plugin may turn learn on after they are made.
    pub(crate) fn learn_link(&self) -> LearnLink {
        LearnLink(Rc::downgrade(&self.ticked))
    }

    /// Returns the handle that writes the parameters as a user's, which undo
    /// records. An editor gets a clone of it from its
    /// [`EditorParts`](crate::EditorParts).
    pub fn ui(&self) -> &UiParams {
        &self.params
    }

    /// Returns the session, for a participant the plugin registers itself.
    pub fn session(&self) -> &SessionUi {
        &self.ticked.session
    }

    /// Returns the saved state the host's save and load go through, for a
    /// test that saves with no host.
    pub fn saved(&self) -> &Arc<SavedState> {
        &self.saved
    }

    /// Returns the plugin's presets, the factory presets and the user's own,
    /// which the plugin's own code may load or save, as its page does.
    /// [`PresetLibrary`] shows one.
    pub fn presets(&self) -> &PresetLibrary {
        &self.ticked.presets
    }

    /// Turns undo on, with every parameter enrolled, and returns the
    /// history. A second call returns the same history: clones share it. A
    /// parameter made at run time ([`declare`](Self::declare)) needs no
    /// enrolment: its gestures are steps whenever undo is on.
    ///
    /// The history is pruned to `bound`; a later call's is ignored.
    ///
    /// # Panics
    ///
    /// When the plugin made a history of its own over
    /// [`ui`](Self::ui) that is still alive: it uses the one this call
    /// returns instead. In an exporter, the instance is then not built.
    pub fn undo(&mut self, bound: Bound) -> History {
        if let Some(history) = self.ticked.history.get() {
            return history.clone();
        }
        let history = History::new(&self.params, bound).unwrap_or_else(|error| {
            panic!(
                "undo is on through a history the plugin made over Parts::ui ({error}): \
                 use the one Parts::undo returns, and make no other"
            )
        });
        history.enroll_params();
        // Empty, as just checked: nothing between the two runs plugin code.
        let _ = self.ticked.history.set(history.clone());
        history
    }

    /// Turns MIDI learn on, its mappings saved with the session.
    ///
    /// Hapto runs both of learn's sides: the poll at each
    /// [tick](Driver::tick), and the audio side over each block's MIDI
    /// before the processor runs, so learned writes are in the parameters
    /// when it reads them. The processor reads a learned controller's
    /// messages too, unless [`Config::exclusive`] is on. The plugin turns
    /// learn on in [`new`](Plugin::new). Turned on later, the audio side
    /// arrives with the next activation. The plugin's main thread reaches
    /// learn through [`learn`](Self::learn).
    ///
    /// # Panics
    ///
    /// When the plugin declares no MIDI input
    /// ([`PluginInfo::midi_input`](crate::PluginInfo::midi_input)): no
    /// controller would ever reach learn. And when learn's section key,
    /// [`SESSION_KEY`](hapto_learn::SESSION_KEY), is taken: learn is on
    /// already, or a participant the plugin registered holds it. And when
    /// `config` names remaps, because the page gets only those that
    /// [`Plugin::REMAPS`] names, or two of those have one key or one
    /// controller. In an exporter, the instance is then not built.
    ///
    /// # Examples
    ///
    /// The [`idle`](Plugin::idle) example turns learn on and learns a
    /// controller.
    pub fn midi_learn(&mut self, mut config: Config) {
        assert!(
            self.info.midi_input,
            "MIDI learn needs MIDI input: set the plugin's PluginInfo::midi_input"
        );
        assert!(
            config.remaps.is_empty(),
            "the config names remaps: name them in Plugin::REMAPS, so its page has them too"
        );
        config.remaps = self.remaps.to_vec();
        // Each activation takes an audio side of its own.
        let (learn, _audio) = Learn::new(&self.set, config);
        let learn = Rc::new(RefCell::new(learn));
        if let Err(error) = Learn::attach(&learn, &self.ticked.session) {
            panic!(
                "MIDI learn's session key is taken ({error}): turn learn on once, \
                 and register no participant under hapto_learn::SESSION_KEY"
            );
        }
        // Empty: learn holds its key while it lives, so the attach above
        // would have failed had learn been on.
        let _ = self.ticked.learn.set(learn);
    }

    /// Returns learn's main-thread side, to arm, map or clear.
    ///
    /// Under an exporter, learn's audio side is Hapto's. Calling
    /// [`replace_audio`](Learn::replace_audio) on this learn retires the one
    /// the running activation's blocks go through, which then keeps the
    /// mappings it last read and sees no later one.
    ///
    /// # Panics
    ///
    /// While learn is off ([`midi_learn`](Self::midi_learn) turns it on), or
    /// while learn is borrowed: the guard from an earlier call is alive, or a
    /// learn target's code calls it while [`Driver::tick`] polls learn.
    pub fn learn(&self) -> impl DerefMut<Target = Learn> + '_ {
        self.ticked
            .learn
            .get()
            .expect("MIDI learn is off: call Parts::midi_learn first")
            .borrow_mut()
    }

    /// Returns a sender of MIDI to the plugin's own processor.
    ///
    /// A plugin whose page plays notes keeps one, as [`MidiSender`] shows. For
    /// MIDI to the host, use [`Block::midi_out`](crate::Block::midi_out).
    ///
    /// # Panics
    ///
    /// When the plugin declares no MIDI input
    /// ([`PluginInfo::midi_input`](crate::PluginInfo::midi_input)), because
    /// its processor gets no MIDI. In an exporter, the instance is then not
    /// built.
    pub fn midi_sender(&self) -> MidiSender {
        assert!(
            self.info.midi_input,
            "a MIDI sender needs MIDI input: set the plugin's PluginInfo::midi_input"
        );
        MidiSender::new(&self.midi_inbox, self.info.midi_groups)
    }

    /// Returns a plain value that starts at `default` and is saved with the
    /// session under `key`. A project saved without the key loads `default`
    /// into it too, so a new instance and an older project cannot differ.
    ///
    /// It is for text, a path or structure. A number the DSP reads is a
    /// parameter instead: [`declare`](Self::declare) says which to use.
    ///
    /// The value is shared: clone it to whoever else reads or writes it.
    /// Undo records it once it is [enrolled](History::enroll), a separate
    /// call, since a value such as a view setting is saved and not undone.
    ///
    /// A change is captured at the next [tick](Driver::tick), not when it is
    /// written. So a save the host makes between the two, about one tick or
    /// 16 ms, still holds the value from before the change; a parameter is
    /// never stale this way. [`sync`](Self::sync) captures at once. The host
    /// lists no such value, so at the tick that captures a change an exporter
    /// tells it that the project changed.
    ///
    /// The whole value is captured whenever it moved, so state that is large
    /// and changes a part at a time saves under several keys, one value each.
    /// A section waiting under `key` from an earlier load applies before this
    /// returns. A section that cannot be read as a `T` fails its apply: the
    /// value keeps what it held, and the section stays saved.
    ///
    /// Thread: main.
    ///
    /// # Errors
    ///
    /// Returns [`SessionError::KeyTaken`] when another saved value, learn or
    /// a participant the plugin registered holds `key`, and
    /// [`SessionError::EmptyKey`] for an empty key. Nothing is saved then. A
    /// key may be built at run time, from a name say, so this is an error to
    /// handle and not a panic.
    ///
    /// # Panics
    ///
    /// In a build with debug assertions, here or at a later tick, when serde
    /// cannot write the value as JSON: a map whose keys are not strings, say.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/gain.rs")]
    /// use hapto_host::Driver;
    ///
    /// let (_params, mut parts) = Parts::for_plugin::<Gain>()?;
    /// let driver = Driver::of(&parts);
    /// let label = parts.saved_value("label", String::from("Untitled"))?;
    ///
    /// // What the host's next save holds.
    /// let saved = |parts: &Parts| -> serde_json::Result<serde_json::Value> {
    ///     serde_json::from_slice(&parts.saved().save())
    /// };
    ///
    /// // Captured at the tick, so a save before it holds the label from
    /// // before the change.
    /// label.set(String::from("Drums"));
    /// assert_eq!(saved(&parts)?["extra"]["label"], "Untitled");
    /// driver.tick();
    /// assert_eq!(saved(&parts)?["extra"]["label"], "Drums");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn saved_value<T>(&mut self, key: &str, default: T) -> Result<Value<T>, SessionError>
    where
        T: Clone + Serialize + DeserializeOwned + 'static,
    {
        let value = Value::new(default.clone(), &self.set);
        let saved = SavedValue::register(&self.ticked.session, key, &value, default)?;
        self.ticked.values.borrow_mut().push(Box::new(saved));
        Ok(value)
    }

    /// Captures each value [`saved_value`](Self::saved_value) made that moved
    /// since the last tick, as the tick does, for a caller whose next save must
    /// already hold a change.
    ///
    /// Thread: main.
    pub fn sync(&mut self) {
        self.ticked.sync();
    }

    /// Makes `P`'s parameters while the plugin runs, under `scope`, and
    /// hands them back: the same [`Float`](hapto_params::Float),
    /// [`Bool`](hapto_params::Bool) and [`Choice`](hapto_params::Choice) that
    /// the listed ones are, listed to no host.
    ///
    /// Which to use for state a plugin keeps: a number the DSP reads is a
    /// parameter. It is listed in the plugin's [`Params`](Plugin::Params)
    /// when a host should see it, and made here when it should not, or when
    /// how many there are is known only as the plugin runs: a tree of
    /// instruments, articulations or groups, with parameters at each node.
    /// Text, a path or structure is a [`Value`], made with
    /// [`saved_value`](Self::saved_value).
    ///
    /// A parameter made here is written through [`ui`](Self::ui) as a listed
    /// one is, read with `get` from any thread, so the audio thread reads a
    /// write in its next block, and taken by undo and learn as a listed one
    /// is. The host is told no gesture and no value of it, only that the
    /// project changed when one is edited.
    ///
    /// Each is saved under its path, `scope/key` (`group/17/volume`), its
    /// value read at the save, and its learned mapping beside it. A scope is
    /// any string; `/` separates its levels by convention, and the empty
    /// scope puts the key at the top. After a load, a declare under a path
    /// the load holds makes the parameter holding the saved value, before
    /// anything else can see it.
    ///
    /// The owner saves its structure only, the ids its scopes are made from,
    /// in a session participant whose apply declares each owner again through
    /// a [`Maker`]. Register that participant in [`Plugin::new`]: a load's
    /// values are held for the declares the pass that applies it makes, so a
    /// participant that registers after that pass, or whose apply fails,
    /// declares its owners at their defaults. When that pass finishes, every
    /// parameter made here and still held takes the load's mapping for its
    /// path, and one declared before the load, made once in `new` say, takes
    /// the load's value for its path too, or its default.
    ///
    /// Two parameters the plugin holds under one path are a fault, and a save
    /// writes only the later; declaring the paths of a tree a load replaces,
    /// in that load's apply, is not. So an owner's id stays unique for as
    /// long as undo can bring the owner back: a counter that only grows,
    /// saved with the tree, does it.
    ///
    /// Thread: main.
    ///
    /// # Panics
    ///
    /// On a mistake fixed in the plugin's source: a declaration refused, a
    /// bypass, a key the struct declares twice, or a plain table
    /// ([`Declarer::extend`](hapto_params::Declarer::extend)). A struct the
    /// derive wrote was checked while compiling, so it never panics here.
    /// And while learn is on and borrowed, as [`learn`](Self::learn) says.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/gain.rs")]
    /// struct Group {
    ///     volume: Float,
    /// }
    ///
    /// impl Params for Group {
    ///     fn declare(p: &mut Declarer) -> Self {
    ///         Group { volume: p.add(FloatDecl::new("volume", "Volume", -60.0..=12.0, 0.0)) }
    ///     }
    /// }
    ///
    /// let (_params, parts) = Parts::for_plugin::<Gain>()?;
    /// let group: Group = parts.declare("group/17");
    ///
    /// // Written as a listed parameter is, and read with `get`.
    /// assert!(parts.ui().write(&group.volume, -6.0));
    /// assert_eq!(group.volume.get(), -6.0);
    ///
    /// // The host lists only the gain; a save writes the group's volume too.
    /// assert_eq!(parts.set().len(), 1);
    /// let saved = parts.saved().save();
    /// let block: serde_json::Value = serde_json::from_slice(&saved)?;
    /// assert_eq!(block["runTime"]["group/17/volume"]["value"], -6.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn declare<P: Params>(&self, scope: &str) -> P {
        self.maker().declare(scope)
    }

    /// Makes one parameter while the plugin runs, under `scope`, as
    /// [`declare`](Self::declare) makes a struct's: a parameter the DSP
    /// reads that no host should see, made once in [`Plugin::new`], say.
    ///
    /// Thread: main.
    ///
    /// # Panics
    ///
    /// As [`declare`](Self::declare) says.
    ///
    /// # Examples
    ///
    /// ```
    #[doc = include_str!("../doc/gain.rs")]
    /// let (_params, parts) = Parts::for_plugin::<Gain>()?;
    /// let drive = FloatDecl::new("drive", "Drive", 0.0..=1.0, 0.0);
    /// let drive: Float = parts.add("", drive);
    /// assert!(parts.ui().write(&drive, 0.5));
    ///
    /// let saved = parts.saved().save();
    /// let block: serde_json::Value = serde_json::from_slice(&saved)?;
    /// assert_eq!(block["runTime"]["drive"]["value"], 0.5);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add<D: Declaration>(&self, scope: &str, decl: D) -> D::Param {
        self.maker().add(scope, decl)
    }

    /// Returns the handle that makes parameters while the plugin runs, for
    /// code that cannot reach the parts. [`Maker`] shows a session
    /// participant that brings a tree back through one.
    pub fn maker(&self) -> Maker {
        Maker::new(Rc::downgrade(&self.ticked), Arc::clone(&self.saved))
    }

    /// Returns a handoff, through which the plugin hands its processor a value
    /// while it plays, such as a sample that a command loaded. The [`Handoff`]
    /// example is a whole player.
    ///
    /// It works after the plugin drops its parts, and for a plugin that is
    /// `Send` through the C interface.
    ///
    /// Thread: main.
    pub fn handoff<T: Send + 'static>(&self) -> Handoff<T> {
        Handoff::new(self.mailbox.handoffs())
    }
}

/// The handle that an exporter's engine runs a plugin's [`Parts`] through,
/// which keeps what their tick needs alive.
///
/// Hapto makes one for each instance before [`Plugin::new`] takes the parts.
/// Through it the engine [ticks](Self::tick) the parts before each
/// [`idle`](Plugin::idle) and each [`activate`](Plugin::activate), and
/// takes learn's [audio side](Self::learn_audio) at each activation, which
/// it runs over each block's MIDI before the processor. So a plugin never
/// ticks its parts and its processor never runs learn. It is public for a
/// test that builds a plugin with no host, which does both as the engine
/// would. Such a test also calls the plugin's commands with
/// [`call`](Self::call), reads what their channels sent with
/// [`messages`](Self::messages), runs what the plugin's handles sent with
/// [`run_posted`](Self::run_posted), and takes what its MIDI senders sent with
/// [`sent_midi`](Self::sent_midi). A test of a plugin that shares
/// controllers with learn reads them after each idle with
/// [`read_shared_controllers`](Self::read_shared_controllers), as the engine
/// does. The driver keeps what the parts' tick needs for as long as it lives,
/// as the engine's driver does for the instance's life, so the parts are
/// ticked after the plugin drops them. Clones share that state.
///
/// # Examples
///
/// A test ticks the parts as the engine does, and the tick still works
/// after the plugin that held them is dropped. The [`Parts`] example records
/// an undo step, and the [`idle`](Plugin::idle) example learns a controller
/// and saves its mapping.
///
/// ```
#[doc = include_str!("../doc/gain.rs")]
/// use hapto_host::Driver;
///
/// let (params, mut parts) = Parts::for_plugin::<Gain>()?;
/// let label = parts.saved_value("label", String::from("Untitled"))?;
/// let driver = Driver::of(&parts);
/// let saved = std::sync::Arc::clone(parts.saved());
/// let saved_label = || -> serde_json::Result<serde_json::Value> {
///     let block: serde_json::Value = serde_json::from_slice(&saved.save())?;
///     Ok(block["extra"]["label"].clone())
/// };
/// let gain = Gain::new(params, parts);
///
/// label.set(String::from("Drums"));
/// driver.tick();
/// assert_eq!(saved_label()?, "Drums");
///
/// // The driver keeps the parts, so a change is still captured once the
/// // plugin that held them is gone.
/// drop(gain);
/// label.set(String::from("Bass"));
/// driver.tick();
/// assert_eq!(saved_label()?, "Bass");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone)]
pub struct Driver {
    /// The parameter set, whose live values a tick takes.
    set: Arc<ParamSet>,
    /// What the tick reaches, which the driver keeps alive.
    ticked: Rc<Ticked>,
    /// What other threads send to the instance's main thread.
    mailbox: Arc<Mailbox>,
    /// What the plugin sends to its own processor.
    midi_inbox: Arc<MidiInbox>,
    /// What the channels of the commands that it called sent.
    heard: Rc<RefCell<Heard>>,
}

/// A weak link to the parts' learn. It returns learn once the plugin has
/// turned it on, while the parts are alive.
#[derive(Debug, Clone)]
pub(crate) struct LearnLink(Weak<Ticked>);

impl LearnLink {
    /// Returns learn's main-thread side while the parts live and learn is
    /// on.
    pub(crate) fn get(&self) -> Option<Rc<RefCell<Learn>>> {
        self.0.upgrade()?.learn()
    }

    /// As [`Ticked::with_learn`], or `None` once the parts are gone.
    pub(crate) fn with<R>(&self, f: impl FnOnce(&mut Learn) -> R) -> Option<R> {
        self.0.upgrade()?.with_learn(f)
    }
}

/// What the channels of the commands that a [`Driver`] called sent, until a
/// test takes it.
#[derive(Debug, Default)]
struct Heard {
    /// The page's number for each channel that is open, by the channel's
    /// number among the instance's channels.
    pages: HashMap<u64, u32>,
    /// Each channel's messages, in order, by the page's number for it.
    messages: HashMap<u32, Vec<Json>>,
}

impl Driver {
    /// Returns the driver of `parts`.
    ///
    /// Thread: main.
    pub fn of(parts: &Parts) -> Driver {
        Driver {
            set: Arc::clone(&parts.set),
            ticked: Rc::clone(&parts.ticked),
            mailbox: Arc::clone(&parts.mailbox),
            midi_inbox: Arc::clone(&parts.midi_inbox),
            heard: Rc::default(),
        }
    }

    /// Calls the plugin's command `command` with `args`, as a page's call
    /// does, and returns its result. It is for a test, which has no host to
    /// tick the plugin. `args` is an object keyed by the command's parameter
    /// names, or `null` for a command that takes none.
    ///
    /// The result is read back by `serde_json` from the text that the page
    /// receives. So a command that returns the `f32` `-23.4` gives
    /// `json!(-23.4)`, as the page reads it, not `json!(-23.4_f32)`, which
    /// holds the `f64` `-23.399999618530273`. A whole number past 2^53 stays
    /// exact here, though the page reads it as the nearest double.
    ///
    /// The call goes through the instance's own mailbox, as the engine's
    /// does, so a handle that the command takes, or that the plugin keeps
    /// from its parts, works as it does in a host, and lives past the call.
    /// An async command's future runs on the calling thread until it ends,
    /// with the [runtime](crate::async_runtime) entered, so it may call
    /// tokio's own functions as it would on the runtime. Each closure that a
    /// handle sends to the plugin's tick runs with `plugin` as the future
    /// waits for it, and the closures that wait when the command ends run
    /// before the call returns, as the same tick would run them. A channel
    /// that the arguments name, as the text `"__CHANNEL__:1"` that a page's
    /// `Channel` serializes as, keeps the command's messages for
    /// [`messages`](Self::messages). A test's channel never closes, so a
    /// command that streams until its page is gone is a plain command that
    /// keeps its channel, whose messages a test reads after each tick.
    ///
    /// The call waits ten seconds at most for an async command to end, so a
    /// command that never ends fails its test instead of hanging the run. The
    /// ten seconds are wall time from the first poll of the command's future
    /// to its end, which counts the command's own work, the blocking work it
    /// awaits and the closures it sends to the tick as it waits. So a command
    /// whose real work runs longer, as a large load may in a debug build on a
    /// busy machine, fails its test too, and a test keeps that work small.
    ///
    /// It is for a test with no host. An editor's parts made from the same
    /// parts take the messages instead.
    ///
    /// Thread: main.
    ///
    /// # Errors
    ///
    /// The text that the page's call would reject with: the command's error,
    /// or why its arguments don't fit, or that the plugin has no command of
    /// that name.
    ///
    /// # Panics
    ///
    /// - When the command panics, or a closure that a handle sends does.
    /// - When an async command hasn't ended within ten seconds, with a
    ///   message that names it.
    /// - When `serde_json` can't read the result back, because it is nested
    ///   128 levels deep or more, or holds a number outside an `f64`'s range,
    ///   such as `1e400`, which only text that the plugin built by hand holds.
    /// - When `P` isn't the plugin that the parts were made for.
    ///
    /// # Examples
    ///
    /// A test that calls a plugin's command, as the
    /// [`Commands`](crate::Commands) example does.
    pub fn call<P: Plugin>(
        &self,
        plugin: &mut P,
        command: &str,
        args: Json,
    ) -> Result<Json, String> {
        self.mailbox.check::<P>();
        let mut cx = Context::new(&self.mailbox);
        let begun = P::COMMANDS.begin(plugin, command, args, &mut cx);
        self.listen(cx.into_opened());
        let result = match begun {
            Begun::Done(result) => result,
            Begun::Running(task) => self.drive(task, plugin, command, PATIENCE),
        };
        self.run_posted(plugin);
        result.map(|text| read_back(&text))
    }

    /// Takes the messages that the commands that it called sent through the
    /// channel that the test numbered `channel`, in the order they were
    /// sent. A channel that a command keeps goes on sending, so a later call
    /// takes what it sent since. Each message is read back by `serde_json`
    /// from the text that the page receives, as [`call`](Self::call)'s result
    /// is.
    ///
    /// Thread: main.
    ///
    /// # Panics
    ///
    /// When `serde_json` can't read a message back, because it is nested 128
    /// levels deep or more, or holds a number outside an `f64`'s range.
    ///
    /// # Examples
    ///
    /// A command's progress, read back by a test:
    ///
    /// ```
    #[doc = include_str!("../doc/commands.rs")]
    /// use hapto_host::ipc::Channel;
    /// use hapto_host::{Commands, Driver, Plugin};
    ///
    /// struct Counter;
    ///
    /// #[hapto_host::commands]
    /// impl Counter {
    ///     /// Counts to `to`, and reports each number.
    ///     async fn count(to: u32, progress: Channel<u32>) -> Result<u32, String> {
    ///         for number in 1..=to {
    ///             progress.send(number)?;
    ///         }
    ///         Ok(to)
    ///     }
    /// }
    ///
    /// impl Plugin for Counter {
    ///     const COMMANDS: Commands<Self> = Commands::methods();
    ///     // ...
    /// #   rest_of_plugin!(Counter);
    /// }
    ///
    /// let (params, parts) = Parts::for_plugin::<Counter>()?;
    /// let driver = Driver::of(&parts);
    /// let mut counter = Counter::new(params, parts);
    /// let args = serde_json::json!({ "to": 3, "progress": "__CHANNEL__:1" });
    /// assert_eq!(driver.call(&mut counter, "count", args), Ok(3.into()));
    /// assert_eq!(driver.messages(1), [1, 2, 3]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn messages(&self, channel: u32) -> Vec<Json> {
        self.hear();
        self.heard
            .borrow_mut()
            .messages
            .remove(&channel)
            .unwrap_or_default()
    }

    /// Keeps the page's number of each channel in `opened`, under which the
    /// channel's messages go.
    fn listen(&self, opened: Vec<Opening>) {
        let mut heard = self.heard.borrow_mut();
        for opening in opened {
            heard.pages.insert(opening.number, opening.page);
        }
    }

    /// Takes what the channels sent back, and keeps each message under its
    /// channel's number on the page.
    fn hear(&self) {
        let mut heard = self.heard.borrow_mut();
        for returned in self.mailbox.take_returned() {
            match returned {
                Returned::Message { channel, message } => {
                    if let Some(&page) = heard.pages.get(&channel) {
                        let message = read_back(&message);
                        heard.messages.entry(page).or_default().push(message);
                    }
                }
                Returned::End { channel } => {
                    heard.pages.remove(&channel);
                }
                Returned::Finished { .. } => {}
            }
        }
    }

    /// Runs the closures that the plugin's [handles](crate::PluginHandle)
    /// sent to its tick since the last call, in the order they were sent,
    /// with `plugin`. The engine's tick runs them after the page's calls and
    /// before [`Plugin::idle`], and a test with no host runs them with this.
    /// The [`PluginHandle`](crate::PluginHandle) example shows one.
    ///
    /// Thread: main.
    ///
    /// # Panics
    ///
    /// When a closure panics, and when `P` isn't the plugin that the parts
    /// were made for.
    pub fn run_posted<P: 'static>(&self, plugin: &mut P) {
        self.mailbox.check::<P>();
        handle::run_posted(&self.mailbox, plugin, raise);
    }

    /// Takes the packets of the MIDI that the plugin's [`MidiSender`]s sent
    /// since the last call, in the order they were sent.
    ///
    /// It is for a test with no host, which puts them in the next block that
    /// it hands the processor, ahead of the block's own MIDI. Each is as the
    /// engine plays it, at frame 0 and with the origin
    /// [`Origin::Plugin`](hapto_ump::Origin::Plugin). The [`MidiSender`]
    /// example takes a key's.
    ///
    /// Thread: main.
    ///
    /// # Panics
    ///
    /// When a host runs the plugin, because its engine takes the packets, and
    /// two that take them at once would lose some.
    pub fn sent_midi(&self) -> Vec<Event> {
        assert!(
            !self.midi_inbox.has_engine(),
            "Driver::sent_midi is for a test with no host: in a host, the engine \
             takes what the plugin sends"
        );
        let mut sent = Vec::new();
        self.midi_inbox.take(|event| sent.push(event));
        sent
    }

    /// Polls `task` on the calling thread until it ends, with the runtime
    /// entered, and runs each closure that a handle sends to the plugin's
    /// tick with `plugin` as it waits. The thread sleeps until the task or
    /// the mailbox wakes it.
    ///
    /// # Panics
    ///
    /// When `task`, the future of `command`, hasn't ended within `patience`,
    /// with a message that names it.
    fn drive<P: 'static>(
        &self,
        mut task: Task,
        plugin: &mut P,
        command: &str,
        patience: Duration,
    ) -> Encoded {
        let _runtime = async_runtime::enter();
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let _waiting = self.mailbox.wake_on_arrival(waker.clone());
        let mut context = TaskContext::from_waker(&waker);
        let deadline = Instant::now() + patience;
        loop {
            if let Poll::Ready(result) = task.as_mut().poll(&mut context) {
                return result;
            }
            let now = Instant::now();
            assert!(
                now < deadline,
                "the command `{command}` didn't end within {patience:?}"
            );
            if handle::run_posted(&self.mailbox, plugin, raise) == 0 {
                // `park_timeout` returns at once for a wake that came since
                // the poll.
                thread::park_timeout(deadline - now);
            }
        }
    }

    /// Whether a tick has work to do for the parts: learn or undo is on, or
    /// the plugin made a saved value or a parameter at run time. An engine
    /// that holds no driver refuses a plugin whose parts have work, because
    /// nothing would tick them.
    #[cfg(feature = "cabi")]
    pub(crate) fn has_work(&self) -> bool {
        let ticked = &self.ticked;
        ticked.learn.get().is_some()
            || ticked.history.get().is_some()
            || !ticked.values.borrow().is_empty()
            || !ticked.saved.run_time().is_empty()
    }

    /// Returns learn's main-thread side while learn is on, for an engine
    /// that tells its host which controllers learn listens to.
    ///
    /// Thread: main.
    pub(crate) fn learn(&self) -> Option<Rc<RefCell<Learn>>> {
        self.ticked.learn()
    }

    /// Takes the newest value that the processor wrote to each
    /// [`LiveValue`](hapto_params::LiveValue), and then runs one main-thread
    /// tick of every part, in the one order that works.
    /// It runs none of the closures that the plugin's handles sent, which
    /// [`run_posted`](Self::run_posted) runs.
    ///
    /// The order:
    ///
    /// 1. Learn's poll, when learn is on: it commits a mapping learned since
    ///    the last tick and writes the learned values. Learn is held as it
    ///    commits, so the session can capture the mapping only at its next
    ///    tick. Polled after the session, a new mapping would miss the save
    ///    until the tick after.
    /// 2. The session's tick: it captures what changed for the next save, and
    ///    applies a session the host's load restored. Learn's restore clears
    ///    every mapping, those of parameters made at run time
    ///    ([`Parts::declare`]) included.
    /// 3. Once a pass that began after a load has finished, the load's
    ///    parameters made at run time, in one step: each one made before
    ///    the load, and still held, takes the load's value for its path, or
    ///    its default; every one still held takes the load's mapping for its
    ///    path. Then the load's entries for them go. One step, so the result
    ///    does not depend on whether the plugin's tree or learn applied
    ///    first, and no mapping is refused as full for one of the tree the
    ///    load replaced.
    /// 4. The history's tick, when undo is on: it records what changed since
    ///    the last tick. Its place does not matter: it clears the history
    ///    whenever a restore was stored or applied since it last looked.
    /// 5. [`Parts::sync`]: it captures each value [`Parts::saved_value`]
    ///    made that moved since the last tick, a write undo replayed
    ///    included. It skips one whose last write was its own apply's, which
    ///    the session's tick captured already, but not one another
    ///    participant's apply wrote after it. Until this step a save holds
    ///    the value from before the change.
    /// 6. When learn's mappings moved since the last tick: it hands the next
    ///    save the mappings of the parameters made at run time, so they too
    ///    are captured at the tick.
    /// 7. The handoffs: it frees each value that the processor has replaced
    ///    ([`Parts::handoff`]).
    ///
    /// Nothing of the parts is held while the session's tick runs, so a
    /// participant the plugin registered may call [`Parts::saved_value`] or
    /// [`Parts::sync`] from its apply. Learn is held while it polls, so a
    /// learn target's code may not reach learn through [`Parts::learn`].
    ///
    /// When nothing changed it allocates nothing, and its cost does not grow
    /// with the number of parameters: of those made at run time, learn's
    /// poll looks only at each one armed or mapped. Each saved value costs
    /// one atomic load.
    ///
    /// Thread: main.
    ///
    /// # Panics
    ///
    /// When learn is on and borrowed: the guard [`Parts::learn`] returned is
    /// alive, or a learn target's code calls [`Parts::learn`] during the
    /// poll.
    pub fn tick(&self) {
        self.set.tick_live(true);
        self.tick_parts();
    }

    /// Ticks the parts as [`tick`](Self::tick) does, for the engine, which
    /// takes the live values itself, because it knows whether blocks play.
    pub(crate) fn tick_parts(&self) {
        self.ticked.tick();
        self.mailbox.handoffs().tick();
    }

    /// Has learn forget the value of each learned controller whose parameter
    /// something else has written since, just before the preset of a Program
    /// Change loads.
    pub(crate) fn learn_before(&self) {
        self.ticked.with_learn(Learn::forget_replaced);
    }

    /// Writes again what a learned controller wrote after the
    /// `program_change`th Program Change that learn read, once its preset has
    /// loaded and [`tick_parts`](Self::tick_parts) has applied it. With 0,
    /// for a Program Change that learn didn't read, it does nothing.
    pub(crate) fn learn_after(&self, program_change: u64) {
        if program_change > 0 {
            self.ticked
                .with_learn(|learn| learn.write_again_after(program_change));
        }
    }

    /// Returns the plugin's presets, which the engine loads a host's
    /// choice from.
    pub(crate) fn presets(&self) -> &PresetLibrary {
        &self.ticked.presets
    }

    /// Returns a fresh audio side of learn for one activation, or `None`
    /// while learn is off.
    ///
    /// The engine takes one at each activation and runs it over each block's
    /// MIDI before the processor's call. The one it replaces keeps the
    /// mappings it last read until it is dropped, off the audio thread, with
    /// the activation it served. A test with no host [ticks](Self::tick),
    /// calls [`Plugin::activate`], then takes one and runs it before each
    /// block it hands the processor; the [`idle`](Plugin::idle) example
    /// does.
    ///
    /// Thread: main.
    ///
    /// # Panics
    ///
    /// While the guard [`Parts::learn`] returned is alive. The engine never
    /// holds one when it calls this.
    pub fn learn_audio(&self) -> Option<LearnAudio> {
        let audio = self.ticked.learn.get()?.borrow_mut().replace_audio();
        Some(audio)
    }

    /// Runs `f` on learn's main-thread side and returns its result, or
    /// returns `None` if the plugin hasn't turned learn on or learn is
    /// borrowed, as while the plugin holds the guard that [`Parts::learn`]
    /// returns. A test arms learn and reads a mapping this way, as the page
    /// does through
    /// [`EditorParts::with_learn`](crate::EditorParts::with_learn).
    ///
    /// Thread: main.
    pub fn with_learn<R>(&self, f: impl FnOnce(&mut Learn) -> R) -> Option<R> {
        self.ticked.with_learn(f)
    }

    /// Reads the controllers that `plugin` shares with learn
    /// ([`Plugin::shared_controllers`]) and hands them to learn.
    ///
    /// The engine does so at creation and after each of the plugin's idles.
    /// It does nothing while learn is off, and hands learn nothing while the
    /// plugin holds the guard that [`Parts::learn`] returns.
    ///
    /// It is for a test with no host, which calls it after the plugin's
    /// [`idle`](Plugin::idle), as the engine does. The next block that the
    /// test runs through learn's audio side shares what it read.
    ///
    /// Thread: main.
    ///
    /// # Panics
    ///
    /// When the plugin's `shared_controllers` panics, and learn then keeps
    /// what it shared before. And when `P` isn't the plugin that the parts
    /// were made for.
    ///
    /// # Examples
    ///
    /// The [`Plugin::shared_controllers`] example reads a piano's.
    pub fn read_shared_controllers<P: Plugin>(&self, plugin: &P) {
        self.mailbox.check::<P>();
        if self.ticked.learn.get().is_none() {
            return;
        }
        let mut shared = self.ticked.shared.borrow_mut();
        shared.clear();
        plugin.shared_controllers(&mut shared);
        self.ticked.with_learn(|learn| learn.set_shared(&shared));
    }
}

#[cfg(test)]
mod tests {
    use std::future;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use hapto_params::ParamSet;
    use hapto_session::Session;

    use super::{Driver, Ticked};
    use crate::SavedState;
    use crate::mailbox::Mailbox;

    #[test]
    #[should_panic(expected = "the command `forever` didn't end within 100ms")]
    fn a_command_that_never_ends_fails_its_call_once_the_wait_is_over() {
        let (set, ()) = ParamSet::declare::<()>().expect("no declarations");
        let session = Session::new(&set);
        let saved = Arc::new(SavedState::new(&set, &session));
        let session = session.take_ui().expect("a new session's first UI handle");
        let driver = Driver {
            set,
            ticked: Rc::new_cyclic(|ticked| {
                Ticked::new(session, saved, crate::Presets::NONE, "", ticked.clone())
            }),
            mailbox: Arc::new(Mailbox::new::<u32>()),
            midi_inbox: Arc::default(),
            heard: Rc::default(),
        };
        let forever = Box::pin(future::pending());
        let _ = driver.drive(forever, &mut 0_u32, "forever", Duration::from_millis(100));
    }
}
