//! The exporter core: one instance of a plugin as every exporter drives it.
//!
//! Each exporter is a thin shell over an [`Engine`], translating its host's
//! calls into the engine's. The engine holds the plugin's life: activation,
//! the block, the tick, what the host is told, and teardown. The rules it
//! keeps are on [`Engine`]; a shell adds only its format's shape.
//!
//! The engine never moves once its address is out, so a timer's tick can
//! hold a pointer to it: a shell keeps it in a `Box`, or moves it into an
//! `Arc`, before anything holds its address. A shell frees it only when
//! [`Engine::release`] says it may.

#[cfg(feature = "vst3")]
mod activation;
mod automation;
mod blocks;
#[cfg(hapto_editor)]
mod editor;
mod midi_ci;
mod presets;
mod request;
mod tied;

#[cfg(feature = "vst3")]
pub(crate) use presets::Chosen;

// The C header gives callers the replies' room as `HAPTO_MIDI_CI_EVENTS`, so
// it must equal the engine's.
#[cfg(feature = "cabi")]
const _: () = assert!(crate::cabi::MIDI_CI_EVENTS as usize == midi_ci::ROOM);
#[cfg(hapto_exporter)]
pub(crate) mod module;
mod process;
#[cfg(hapto_native_format)]
pub(crate) mod timer;
#[cfg(hapto_native_format)]
mod timer_slot;

#[cfg(all(test, hapto_hosted))]
mod tests;

use std::cell::{Cell, RefCell};
use std::error::Error;
#[cfg(hapto_editor)]
use std::fmt::Display;
use std::num::NonZeroUsize;
use std::ops::BitOrAssign;
#[cfg(hapto_editor)]
use std::rc::{Rc, Weak};
use std::sync::Arc;
#[cfg(hapto_native_format)]
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use hapto_ci::Offer;
use hapto_learn::Learn;
use hapto_midi::{Articulations, Channel, Group};
use hapto_params::{AudioParams, HostEvent, HostEventDrain, ParamId, ParamSet};
use hapto_ump::Upgrade;

use automation::Automation;
#[cfg(feature = "vst3")]
pub(crate) use automation::MAX_SKIPPED_QUEUES;
#[cfg(all(test, feature = "vst3"))]
pub(crate) use automation::Point;
pub(crate) use automation::Points;
use blocks::Blocks;
#[cfg(hapto_editor)]
pub(crate) use editor::{EditorSlot, Opened};
#[cfg(all(test, feature = "vst3"))]
pub(crate) use midi_ci::CHANGES;
#[cfg(feature = "standalone")]
pub(crate) use midi_ci::To;
#[cfg(hapto_au)]
pub(crate) use midi_ci::takes_part_in_midi_ci;
use midi_ci::{CiMain, CiQueues};
#[cfg(all(feature = "vst3", any(test, feature = "test-host")))]
pub(crate) use process::Arrivals;
#[cfg(feature = "vst3")]
use process::BuiltFrom;
#[cfg(any(hapto_hosted, feature = "standalone"))]
pub(crate) use process::MidiIn;
#[cfg(hapto_exporter)]
pub(crate) use process::Outcome;
#[cfg(hapto_hosted)]
pub(crate) use process::SYSEX_BYTES;
#[cfg(hapto_native_format)]
pub(crate) use process::sysex_data;
use process::{Active, PendingReset, hand_back, install};
pub(crate) use process::{ENDING_SHARE, ends_a_sound};
#[cfg(feature = "vst3")]
pub(crate) use process::{Rank, Role};
use request::Finish;
#[cfg(hapto_native_format)]
use timer::{Handle, Timer};
#[cfg(feature = "vst3")]
use timer_slot::FrameLoops;

#[cfg(feature = "cabi")]
use crate::boundary::Patience;
use crate::boundary::{AudioSlot, Lent, MainThread, Refused};
#[cfg(hapto_editor)]
use crate::commands::run_calls;
#[cfg(feature = "cabi")]
use crate::faults::report_unticked_parts;
use crate::faults::{Fault, Faults, report_refused_declarations};
use crate::handle;
use crate::info::check_keys;
use crate::layout::Width;
use crate::mailbox::Mailbox;
use crate::midi_sender::MidiInbox;
use crate::{
    Driver, LoadError, MAX_EVENTS, MAX_FRAMES, Parts, Plugin, SavedState, Tail, first_width, widths,
};
#[cfg(hapto_editor)]
use crate::{EditorParts, ParentWindow};

/// The most packets that a block of a plugin's MIDI holds in one direction.
/// Miri takes half a minute to fill [`MAX_EVENTS`], so it gets an eighth of
/// them.
pub(crate) const EVENTS: usize = if cfg!(miri) {
    MAX_EVENTS / 8
} else {
    MAX_EVENTS
};

/// Returns the room of a block's MIDI in one direction: [`EVENTS`] for a
/// plugin that declares MIDI there, and none for one that doesn't.
fn events_room(declared: bool) -> usize {
    if declared { EVENTS } else { 0 }
}

/// What `tail` answers for a plugin whose output falls silent with its
/// input; VST3's `kNoTail` and the C interface's `HAPTO_TAIL_NONE`.
pub(crate) const TAIL_NONE: u32 = 0;
/// What `tail` answers for a plugin that may never fall silent; VST3's
/// `kInfiniteTail` and the C interface's `HAPTO_TAIL_INFINITE`.
pub(crate) const TAIL_INFINITE: u32 = u32::MAX;

/// How long a main-thread call waits for a plugin bound to no thread that
/// another thread's call has on loan, before it is refused.
///
/// A tick and a release never wait (the threading rule on [`Engine`]). The
/// 50 ms wait is three frames of the 60 Hz tick, far longer than a tick
/// takes, so a call that meets one waits its turn and goes on. The bound
/// keeps a host that holds a lock of its own across both threads from
/// deadlocking. Past it the waiting call is refused, the host's thread goes
/// on, and the call that has the plugin can finish.
///
/// `HaptoPlugin`'s doc, and so `hapto.h`, states it for C users in
/// milliseconds; a test keeps the two equal.
///
/// Open: these calls are never the audio thread's by contract. But JUCE's
/// AAX wrapper calls prepareToPlay on the render thread when a longer block
/// arrives. An activation that meets a tick then waits there, on the audio
/// thread, for as long as the tick runs.
#[cfg_attr(
    not(feature = "cabi"),
    expect(
        dead_code,
        reason = "only the C interface makes an engine bound to no thread"
    )
)]
pub(crate) const LOAN_WAIT: Duration = Duration::from_millis(50);

/// The last instance's number, for naming an instance in its reports.
static INSTANCES: AtomicU64 = AtomicU64::new(0);

/// How a host will run the processor: what an activation is built for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Setup {
    pub(crate) sample_rate: f64,
    /// Never 0, so a block always plays in pieces of at least a frame.
    pub(crate) max_frames: NonZeroUsize,
}

impl Setup {
    /// What an activation that was never given a setup is built for.
    pub(crate) const FALLBACK: Setup = Setup {
        sample_rate: 44_100.0,
        max_frames: NonZeroUsize::new(1024).unwrap(),
    };

    /// A setup of `sample_rate` and `max_frames`, or `None` when the rate is
    /// not a positive finite number.
    ///
    /// A block size past [`MAX_FRAMES`] takes `MAX_FRAMES`, and one of 0,
    /// which says nothing, takes the fallback's. Either way the rate is kept,
    /// and a block longer than the setup's plays in pieces.
    pub(crate) fn new(sample_rate: f64, max_frames: usize) -> Option<Setup> {
        let rate = sample_rate > 0.0 && sample_rate.is_finite();
        rate.then(|| Setup {
            sample_rate,
            max_frames: NonZeroUsize::new(max_frames.min(MAX_FRAMES))
                .unwrap_or(Setup::FALLBACK.max_frames),
        })
    }
}

/// What the host is asked to re-read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Restart {
    /// Every parameter's value: a sync changed values without a gesture.
    pub(crate) values: bool,
    /// The latency.
    pub(crate) latency: bool,
    /// Which MIDI controllers the host routes to the plugin, after the
    /// shell brought them in line with learn or the plugin's profiles
    /// changed. Only VST3 has a call for it.
    pub(crate) controllers: bool,
    /// The orchestral articulations that the plugin plays. Only VST3 has a
    /// call for it.
    pub(crate) articulations: bool,
    /// The note expressions that the plugin lists, after its profiles
    /// changed. Only VST3 has a call for it.
    pub(crate) note_expressions: bool,
    /// The preset: one loaded, or the user's preset that is current saved
    /// or renamed, so the host reads which is current. It sets `values`
    /// too.
    pub(crate) preset: bool,
}

impl BitOrAssign for Restart {
    fn bitor_assign(&mut self, other: Restart) {
        // Destructured, so a new field fails to compile until it is joined.
        let Restart {
            values,
            latency,
            controllers,
            articulations,
            note_expressions,
            preset,
        } = other;
        self.values |= values;
        self.latency |= latency;
        self.controllers |= controllers;
        self.articulations |= articulations;
        self.note_expressions |= note_expressions;
        self.preset |= preset;
    }
}

/// A shell's link to its host, on the main thread: how the plugin's edits
/// and restarts reach it.
///
/// The engine takes a clone for each call, so no borrow of its own is held
/// while the host runs and calls back in.
pub(crate) trait HostLink: Clone + 'static {
    /// Whether the host reads the latency as an activation returns, so an
    /// activation's latency counts as told. A host that may have asked
    /// before activating is told of a change instead, by its shell inside
    /// the activation or at the next tick.
    const ACTIVATION_TELLS_LATENCY: bool;

    /// Whether the host sends its automation as queues of points with each
    /// block, which the engine then has room for.
    const QUEUES: bool;

    /// Whether the host reads which orchestral articulations the plugin
    /// plays, so the engine reads them at creation and at each tick. Only
    /// VST3 has a call for it.
    const READS_ARTICULATIONS: bool;

    /// Whether the host reads anything that the plugin's MIDI-CI profiles
    /// bring to its format's own interfaces, so the engine keeps the offers
    /// that the host last read and calls
    /// [`profiles_changed`](Self::profiles_changed) when they or the
    /// articulations change. Only VST3 lists anything from them.
    const READS_PROFILES: bool;

    /// Whether the engine may reply to MIDI-CI for the plugin in-band, in a
    /// block whose host passes the plugin SysEx and sends on the SysEx that
    /// the plugin sends back. The shell sets that for each block. The C
    /// interface sets it as its caller says, the standalone exporter as the
    /// app says, and the Audio Units exporter while its host has set a MIDI
    /// output callback. It is false for a host that handles MIDI-CI for its
    /// plugins, as a VST3 host does, because the host would then find a
    /// second responder, with a MUID of its own, on its port.
    const ANSWERS_MIDI_CI: bool;

    /// The most packets of MIDI-CI's replies that the engine sends in one
    /// block, or `None` for no limit, as
    /// [`CiQueues::send_replies`](midi_ci::CiQueues::send_replies) sends them.
    /// Only the Audio Units exporter sets one, because its host drops MIDI
    /// past a fixed amount in each render, so the other shells keep this
    /// default.
    const MIDI_CI_REPLY_BUDGET: Option<NonZeroUsize> = None;

    /// Whether the engine may send the plugin's MIDI Message Reports where
    /// it replies to MIDI-CI. Read once, as the engine is built, because
    /// the Reply to Discovery can't change while the plugin keeps its MUID.
    /// The C interface's caller can turn them off, and the Audio Units
    /// exporter keeps them off, so the other shells keep this default.
    fn reports_midi(&self) -> bool {
        true
    }

    /// Whether a call that needs the main thread waits for it when the host
    /// makes the call on another thread. Read once, as the engine is built.
    /// Only the C interface's caller can ask for this. The Audio Units
    /// exporter decides it for each call itself.
    #[cfg(all(feature = "cabi", target_os = "macos"))]
    fn waits_for_main(&self) -> bool {
        false
    }

    /// Tells the host of one edit.
    fn tell(&self, set: &ParamSet, event: HostEvent);

    /// Whether the host can be shown a value at the tick, with
    /// [`show_value`](Self::show_value). A VST3 host can't. It takes them
    /// with a block, through [`Engine::show_in_block`], so its shell keeps
    /// this default.
    fn shows_at_tick(&self) -> bool {
        false
    }

    /// Shows the host the value that the parameter `id` has now,
    /// `normalized`, for the host to display and not to record, because it
    /// follows from MIDI that the host records itself. Only for a host that
    /// [`shows_at_tick`](Self::shows_at_tick).
    fn show_value(&self, _set: &ParamSet, _id: ParamId, _normalized: f64) {}

    /// Asks the host to re-read what `restart` names.
    fn restart(&self, restart: Restart);

    /// Tells the host that state a save writes changed with no edit told
    /// for it, so its project counts as changed. A host with no call for
    /// it is told nothing.
    fn state_changed(&self);

    /// Brings the controllers that the host routes to the plugin in line
    /// with `learn` at a tick, and returns whether the host must read
    /// them again. A fault found on the way goes into `faults`. Only VST3
    /// routes controllers one by one, so the other shells keep this
    /// default, which routes nothing.
    fn sync_controllers(&self, _learn: &Learn, _faults: &Faults) -> bool {
        false
    }

    /// Returns what the host must read again now that plugin `P` offers
    /// the profiles `now` and plays the articulations `played_now`, where
    /// the host last read `before` and `played_before`, each by group and
    /// then by channel. The default, for a host that reads nothing from the
    /// profiles, returns no restart.
    fn profiles_changed<P: Plugin>(
        _before: &[Offer],
        _now: &[Offer],
        _played_before: &[[Articulations; 16]],
        _played_now: &[[Articulations; 16]],
    ) -> Restart {
        Restart::default()
    }

    /// Returns whether one of `offers` claims an item that the host lists,
    /// so the host's lists depend on the offers. The default, for a host
    /// that reads nothing from the profiles, returns false.
    fn claims(_offers: &[Offer]) -> bool {
        false
    }
}

/// What a shell does with the engine after [`Engine::release`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub(crate) enum Release {
    /// Nothing reaches the engine any more: the shell frees it, here.
    Free,
    /// A tick, or the plugin on its own thread, may still reach it: the
    /// shell leaks it.
    Leak,
}

/// What the host may read on any thread. The main thread keeps it up to
/// date: at creation, at each activation and tick, the tail at each
/// deactivation too, and the layout when a shell arranges it.
#[derive(Debug)]
struct Answers {
    /// The main bus layout: inputs in the high half, outputs in the low.
    layout: AtomicU64,
    latency: AtomicU32,
    /// As `tail` answers it.
    tail: AtomicU32,
    /// Whether an offer that the host last read claims an item of its
    /// format's interfaces ([`HostLink::claims`]).
    claims: AtomicBool,
}

impl Answers {
    fn new(layout: Width, plugin: &impl Plugin) -> Self {
        let answers = Answers {
            layout: AtomicU64::new(0),
            latency: AtomicU32::new(0),
            claims: AtomicBool::new(false),
            tail: AtomicU32::new(TAIL_NONE),
        };
        answers.set_layout(layout);
        answers.read(plugin);
        answers
    }

    #[cfg(feature = "vst3")]
    fn layout(&self) -> Width {
        let packed = self.layout.load(Ordering::Acquire);
        Width::new(
            (packed >> 32) as usize,
            (packed & u64::from(u32::MAX)) as usize,
        )
    }

    fn set_layout(&self, layout: Width) {
        let half = |channels: usize| u64::from(u32::try_from(channels).unwrap_or(u32::MAX));
        self.layout.store(
            half(layout.inputs) << 32 | half(layout.outputs),
            Ordering::Release,
        );
    }

    /// Reads the plugin's latency and tail, returning the latency.
    fn read(&self, plugin: &impl Plugin) -> u32 {
        let latency = plugin.latency();
        self.read_tail(plugin);
        self.latency.store(latency, Ordering::Release);
        latency
    }

    /// Reads the plugin's tail alone.
    fn read_tail(&self, plugin: &impl Plugin) {
        self.tail
            .store(tail_answer(plugin.tail()), Ordering::Release);
    }
}

/// The articulations that a plugin plays, by group and then by channel.
type Played = Box<[[Articulations; 16]]>;

/// Returns room for the articulations of each group of plugin `P`, if a
/// host of `H` reads them and `P` takes MIDI input, or no room otherwise.
fn played_room<P: Plugin, H: HostLink>() -> Played {
    let groups = if H::READS_ARTICULATIONS && P::INFO.midi_input {
        usize::from(P::INFO.midi_groups)
    } else {
        0
    };
    vec![[Articulations::NONE; 16]; groups].into_boxed_slice()
}

/// Reads into `played` the articulations that `plugin` plays on each channel
/// of each group that `played` has room for.
fn read_articulations<P: Plugin>(plugin: &P, played: &mut [[Articulations; 16]]) {
    for (group, channels) in (0..16).zip(played.iter_mut()) {
        for (channel, articulations) in (0..16).zip(channels.iter_mut()) {
            let (group, channel) = (Group::from_wire(group), Channel::from_wire(channel));
            *articulations = plugin.articulations(group, channel);
        }
    }
}

/// What `tail` answers for `tail`.
fn tail_answer(tail: Tail) -> u32 {
    match tail {
        Tail::None => TAIL_NONE,
        // One frame short of forever, so a finite tail never reads as
        // infinite.
        Tail::Frames(frames) => frames.min(TAIL_INFINITE - 1),
        Tail::Infinite => TAIL_INFINITE,
    }
}

/// What only the main thread touches.
///
/// A host may call back in while the plugin is inside one of its calls to
/// the host, so each part is a `Cell` or a `RefCell`: a call that finds the
/// plugin or the drain borrowed refuses or skips, where a second `&mut`
/// would be undefined behaviour.
pub(crate) struct Main<P: Plugin, H> {
    /// Boxed, so that moving this struct into the engine moves a pointer and
    /// not the plugin.
    plugin: Box<RefCell<P>>,
    drain: RefCell<HostEventDrain>,
    /// Read afresh for each call to the host: a release inside a tick
    /// clears it, so the tick calls the host no more.
    host: RefCell<Option<H>>,
    active: Cell<bool>,
    /// The upgrade of the host's MIDI 1.0 that a deactivation took back with
    /// the processor, for the next activation's processor to take.
    upgrade: Cell<Option<Upgrade>>,
    /// The latency that the host was last told of, or the one that it could
    /// read before that.
    reported: Cell<u32>,
    /// The articulations that the plugin played on each channel of each of
    /// its groups, if its host reads them, as read at creation or at the
    /// last tick that had a host to tell.
    articulations: RefCell<Played>,
    /// The room that each tick reads the articulations into before it keeps
    /// them, so a tick allocates nothing, and a panic partway through a
    /// read leaves the kept ones whole.
    fresh: RefCell<Played>,
    /// The responder and the profiles as they were last sent to the
    /// processor, for a plugin with a MIDI-CI identity that takes MIDI.
    ci: RefCell<Option<CiMain>>,
    /// The profiles that the plugin offered, if its host reads them, as
    /// read at creation or at the last tick that had a host to tell.
    profiles: RefCell<Vec<Offer>>,
    /// Inside a tick, or while [`tell_latency`](Engine::tell_latency) calls
    /// the host: a release from one of the host's callbacks then leaks the
    /// engine, since the call is still using it.
    ticking: Cell<bool>,
    /// How many times the instance had named a preset when the host was
    /// last told of one.
    preset_names: Cell<u64>,
    /// How many presets had loaded as the host chose them when it was last
    /// told of one.
    host_loads: Cell<u64>,
    /// What only the thread the plugin is bound to may hold; `None` for an
    /// engine bound to no thread.
    on_thread: Option<OnThread>,
}

/// The main-thread state that is not `Send`, so that an engine bound to no
/// thread holds none of it.
struct OnThread {
    /// Ticks the plugin's parts before each of its idles and each of its
    /// activations, and gives each activation learn's audio side. It keeps
    /// them for the instance's life, so the plugin may drop them.
    driver: Driver,
    /// The timer that ticks the instance.
    #[cfg(hapto_native_format)]
    timer: RefCell<Option<Timer>>,
    /// The run loops that editors' frames offer, when they drive the timer
    /// because the host passed the instance no run loop of its own. It's
    /// `None` otherwise.
    #[cfg(feature = "vst3")]
    frames: RefCell<Option<FrameLoops>>,
    /// What the plugin makes each editor from, kept for the instance's life
    /// because the plugin may drop its parts. Its editors' calls of the
    /// plugin's commands wait in it for the tick.
    #[cfg(hapto_editor)]
    editor_parts: EditorParts,
    /// The editors the plugin handed out, one for each view a host asked
    /// for, as long as the view keeps it; each tick ticks the open ones.
    #[cfg(hapto_editor)]
    editors: RefCell<Vec<Weak<EditorSlot>>>,
    /// The editor that the plugin made when the Audio Units instance opened,
    /// kept for the first view.
    #[cfg(hapto_au)]
    spare: RefCell<Option<Rc<EditorSlot>>>,
}

impl<P: Plugin, H> Main<P, H> {
    /// Whether the state holds what only its own thread may: the parts'
    /// driver, the editor's parts, the timer slot and the editors.
    #[cfg(all(test, feature = "cabi"))]
    pub(crate) fn holds_on_thread(&self) -> bool {
        self.on_thread.is_some()
    }

    /// Whether `latency` isn't the one that the host was last told of, which
    /// it then is.
    fn latency_is_news(&self, latency: u32) -> bool {
        self.reported.replace(latency) != latency
    }
}

/// One instance of a plugin, as every exporter drives it.
///
/// The rules every shell shares:
///
/// - **Threads**, the threading rule in full ([`Plugin`] states it for plugin
///   authors, and `hapto.h` for C users, at `HaptoPlugin`). A shell builds the
///   engine bound to the calling thread ([`new`](Self::new)): VST3 at
///   `initialize`, the C interface at `create` for a plugin that is not `Send`.
///   A main-thread call on any other thread is refused, except a VST3 host's
///   setup and activation ([`set_active`](Self::set_active)). For a `Send`
///   plugin, the C interface builds the engine bound to no thread, for good
///   ([`new_unbound`](Self::new_unbound)). Each main-thread call then takes the
///   plugin on loan for its length, on whichever thread it arrives. One that
///   meets another thread's loan waits up to [`LOAN_WAIT`]
///   ([`main`](Self::main)) and is refused past it. A tick
///   ([`idle`](Self::idle)) skips instead, counting nothing, and a release
///   never waits (**Teardown**). A call nested inside another on the same
///   thread shares its loan. A refused call counts as a fault. The parameter
///   store, the saved block and the answers are safe from any thread. The audio
///   thread owns the processor and never waits.
/// - **Activation** first ticks the plugin's parts ([`Driver::tick`]), so a
///   load the host made since the last tick is applied before the plugin
///   builds from it, and the first block plays the loaded session. That is
///   the parts' tick alone: the plugin's idle does not run, and the host,
///   which is inside its own call, hears at the next tick what they did. The
///   activation then builds a fresh processor for the setup and layout it is
///   given and hands it to the audio thread, replacing any running one,
///   which goes back to the plugin. With it goes a fresh audio side of
///   learn, when the plugin's parts have learn on, which each block runs
///   before the processor. The processor stays in a box from the plugin's
///   `activate` until it goes back to the plugin's `deactivate`, so the
///   activation moves a pointer, and its frames don't grow with the
///   processor's size. An activation while active hands the processor back
///   first, as a deactivation does, and then builds a new one, so a processor
///   that panicked recovers at any activation. A reset asked of the
///   processor it replaces is dropped, because the new one has nothing to
///   clear. A panic in the plugin's `deactivate` there counts as a fault, and
///   the activation goes on.
/// - **Host writes** from the audio thread always land. A write through a
///   controller lands too, except while the host plays its song, as its last
///   block said (VST3's process context). The host then sends the same value
///   through `process`, in order with its automation. Writing it here as well
///   could land it after a newer one. With the song stopped, or once no block
///   has played for half a second, no block may come to bring the value, so
///   it lands. A shell whose blocks don't tell of the song (the C interface)
///   never ignores one for that.
/// - **Shown values** are those that a learned controller wrote, and those
///   that the plugin synced from the audio thread. The host shows them and
///   records none, because it recorded the MIDI that they follow from. A
///   shell shows them after a block ([`show_in_block`](Self::show_in_block))
///   or at the tick ([`HostLink::show_value`]), whichever its format has for
///   it. Values that no block has taken for half a second end in one
///   re-read of every value. A host may write a shown value back through the
///   controller a few blocks later, so a write that only repeats one is
///   ignored, once and for half a second.
/// - **Reset** may be asked for on any thread; the next block runs it first.
/// - **Blocks.** A block that does not play (no processor, a processor that
///   panicked, or one an activation holds) is silence, which the shell
///   writes. One that plays answers its last piece's status.
/// - **Live values** are taken once a tick, the newest that the processor
///   wrote. While the plugin isn't active, or once no block has played for
///   half a second ([`Blocks`]), it is each one's resting value.
/// - **Latency** is told at a tick when it moved since the host was last
///   told, and a shell whose host may be called from inside an activation
///   tells it there ([`tell_latency`](Self::tell_latency)). Whether an
///   activation counts as told is the shell's
///   [`HostLink::ACTIVATION_TELLS_LATENCY`].
/// - **Articulations** are read at creation and at each tick, for a shell
///   whose host reads them ([`HostLink::READS_ARTICULATIONS`]) and a plugin
///   that takes MIDI input, and told at a tick when they changed while a
///   host was linked.
/// - **Unlisted state.** A host counts its project as changed from the
///   edits it is told, and those name listed parameters only. So when
///   anything else a save writes changed because the plugin or its user
///   changed it, a tick tells the host so, once
///   ([`HostLink::state_changed`]): a saved section a participant reported
///   changed, an edit to a parameter made at run time, a learned mapping of
///   one, a preset that the page or the plugin's code loaded, or a save or a
///   rename of the user's preset that is current. It tells after the
///   plugin's parts and its idle ran, so a host that saves as it is told
///   saves the new state. A load is no such change, and drops the ones
///   before it, and neither is a preset that the host chose, through its
///   program list or Audio Units' present preset.
/// - **What MIDI changed** is a change to save too, and the host hears no edit
///   of it: a shown value, what a learned controller or a sync wrote to a
///   parameter made at run time, and a preset that a Program Change loaded. A
///   tick tells the host as it does for unlisted state, but at most once a
///   second.
/// - **Faults** are counted and reported as the [`faults`](crate::faults)
///   module says. An instance's are reported in [`idle`](Self::idle) and
///   [`release`](Self::release).
/// - **Teardown** ([`release`](Self::release)) never waits for the
///   main-thread state. On the main thread outside a tick, the processor
///   goes back to the plugin, open gestures are ended for the host if one is
///   still linked, and the engine is freed. Inside a tick or a call of the
///   plugin's, it deactivates if it can, calls the host no more, and leaks,
///   since that call goes on using it. A release cannot take the state at
///   once on a thread a bound engine refuses, or while another thread's call
///   has an unbound one's. Then it counts a fault, the plugin and everything
///   a tick can reach leak, and the processor drops there, inside the panic
///   guard.
pub(crate) struct Engine<P: Plugin, H> {
    /// Names the instance in its reports.
    number: u64,
    faults: Faults,
    set: Arc<ParamSet>,
    saved: Arc<SavedState>,
    /// Host-shaped writes, from the audio thread and from controllers.
    host: AudioParams,
    answers: Answers,
    /// Whether the host's song plays, as its last block said.
    song_plays: AtomicBool,
    /// A reset asked for, which the next block runs first.
    reset: PendingReset,
    /// Whether blocks play, which the plugin's live values follow.
    blocks: Blocks,
    /// Set once the shell released the engine and it leaks: its tick does
    /// nothing more.
    released: AtomicBool,
    /// What the host said about the next activation, for a shell whose host
    /// sets a plugin up apart from activating it.
    #[cfg(feature = "vst3")]
    activation: activation::Activation,
    /// What [`HostLink::waits_for_main`] returned.
    #[cfg(all(feature = "cabi", target_os = "macos"))]
    waits_for_main: bool,
    /// Whether a wait for a tick ran out, and none has come since
    /// ([`await_tick`](Self::await_tick)).
    #[cfg(hapto_native_format)]
    tickless: AtomicBool,
    /// The running timer's handle, which detaches it from any thread.
    #[cfg(hapto_native_format)]
    timer_handle: Mutex<Option<Handle>>,
    /// Room for a block's automation, taken by the audio thread only.
    automation: AudioSlot<Automation>,
    /// What other threads send to the instance's main thread, which a release
    /// closes on every path.
    mailbox: Arc<Mailbox>,
    /// The MIDI that the plugin sent to its own processor, which waits for
    /// the next block.
    midi_inbox: Arc<MidiInbox>,
    /// The queues of MIDI-CI between the threads, for a plugin with an
    /// identity that takes MIDI. Each activation's audio side holds a clone.
    ci: Option<Arc<CiQueues>>,
    /// The factory preset that MIDI Program Change asked for last, the bank
    /// that each channel selected, and what the host's own choices did.
    programs: presets::Programs,
    /// The registered controllers that the plugin ties to its parameters,
    /// which each block moves the parameters with.
    tied: tied::Tied,
    audio: AudioSlot<Option<Active<P::Processor>>>,
    main: MainThread<Main<P, H>>,
}

impl<P: Plugin, H: HostLink> Engine<P, H> {
    /// Creates the plugin on the calling thread, which becomes its main
    /// thread, linked to `host`.
    ///
    /// # Panics
    ///
    /// When the plugin's declarations are refused, once the reason is
    /// reported as [`faults`](crate::faults) says, so the shell's guard
    /// refuses the instance.
    pub(crate) fn new(host: Option<H>) -> Box<Self> {
        Self::build(host, MainThread::bound)
    }

    /// Creates the plugin on the calling thread, linked to `host`, and binds it
    /// to no thread, for good.
    ///
    /// [`main`](Self::main) then lends it to one main-thread call at a time, on
    /// whichever thread it arrives. A call that meets another thread's loan
    /// waits as `patience` says: a shell passes [`LOAN_WAIT`].
    ///
    /// # Panics
    ///
    /// As [`new`](Self::new), and when the plugin dropped parts that have
    /// work for a tick ([`Driver::has_work`]), because an engine bound to
    /// no thread holds no driver to tick them. The line it writes first
    /// tells the author to keep the parts, which makes the plugin one that
    /// is bound to its thread.
    #[cfg(feature = "cabi")]
    pub(crate) fn new_unbound(host: Option<H>, patience: &'static dyn Patience) -> Box<Self>
    where
        P: Send,
        H: Send,
    {
        Self::build(host, |main| {
            let on_thread = main.on_thread.as_ref();
            if on_thread.is_some_and(|on_thread| on_thread.driver.has_work()) {
                report_unticked_parts(P::INFO.name);
                panic!(
                    "{}: nothing would tick the parts that the plugin dropped, so keep the \
                     `Parts` in a field",
                    P::INFO.name
                );
            }
            let main = Main {
                on_thread: None,
                ..main
            };
            // SAFETY: of the main-thread state, the plugin and the host link
            // are `Send` (the bounds above), so the plugin holds no `Parts`,
            // which are not. So are the event drain, the upgrade kept between
            // activations, the articulations last told, the room that a tick
            // reads them into, the MIDI-CI responder, the profiles last sent
            // to the processor and those last told, and the `Cell`s and
            // `RefCell`s around them.
            // Everything that is not, the parts'
            // driver, the editor's parts, the timer slot and the editors, is
            // in `on_thread`, which is `None` here and stays so:
            // `start_timer` starts no timer without it, and `editor` hands
            // out none. `build` hands the parts to the plugin on this thread.
            // It keeps the driver, which holds what the tick needs of them,
            // and the editor's parts, which hold a clone of their UI handle.
            // Both stay in the shadowed `main` above and drop as this closure
            // returns, on the thread that made them, and what the driver held
            // of the parts drops with it. The state goes from thread to
            // thread one loan at a time, and drops wherever the engine does.
            unsafe { MainThread::unbound(main, patience) }
        })
    }

    fn build(
        host: Option<H>,
        bind: impl FnOnce(Main<P, H>) -> MainThread<Main<P, H>>,
    ) -> Box<Self> {
        let (params, parts) = Parts::for_plugin::<P>().unwrap_or_else(|error| refuse::<P>(&error));
        // Only the declared set can show whether a key names a parameter.
        if let Err(error) = check_keys(P::INFO.registered_controllers, parts.set()) {
            refuse::<P>(&error);
        }
        // The set, the saved state and the mailbox are `Send`, so the engine
        // keeps them however it is bound. The driver keeps what the tick
        // needs of the parts, and the plugin gets the parts themselves.
        let set = Arc::clone(parts.set());
        let saved = Arc::clone(parts.saved());
        let mailbox = Arc::clone(parts.mailbox());
        let midi_inbox = Arc::clone(parts.midi_inbox());
        midi_inbox.hand_to_engine();
        let driver = Driver::of(&parts);
        let drain = set
            .take_host_event_drain()
            .expect("a set Hapto just built still has its host event drain");
        // Taken before the plugin takes the parts, which it may drop.
        #[cfg(hapto_editor)]
        let editor_parts = EditorParts::of(&parts);
        let mut boxed = boxed::<P>(params, parts);
        let plugin = &*boxed.get_mut();
        // Before the first activation, so its first block shares them.
        driver.read_shared_controllers(plugin);
        let layout = const { first_width::<P>() };
        let answers = Answers::new(layout, plugin);
        let mut played = played_room::<P, H>();
        read_articulations(plugin, &mut played);
        let reports = host.as_ref().is_none_or(HostLink::reports_midi);
        #[cfg(all(feature = "cabi", target_os = "macos"))]
        let waits_for_main = host.as_ref().is_some_and(HostLink::waits_for_main);
        let ci =
            CiQueues::of::<P>(H::ANSWERS_MIDI_CI, reports, H::MIDI_CI_REPLY_BUDGET).map(Arc::new);
        let ci_main = ci
            .as_deref()
            .map(|queues| CiMain::new(plugin, queues, &set));
        let tied = tied::Tied::of::<P>(&set);
        if let Some(ci) = &ci_main {
            tied.follow(ci.listed());
        }
        let profiles = match &ci_main {
            Some(ci) if H::READS_PROFILES => ci.listed().to_vec(),
            _ => Vec::new(),
        };
        answers
            .claims
            .store(H::claims(&profiles), Ordering::Release);
        let main = Main {
            reported: Cell::new(answers.latency.load(Ordering::Acquire)),
            articulations: RefCell::new(played.clone()),
            fresh: RefCell::new(played),
            ci: RefCell::new(ci_main),
            profiles: RefCell::new(profiles),
            plugin: boxed,
            drain: RefCell::new(drain),
            host: RefCell::new(host),
            active: Cell::new(false),
            upgrade: Cell::new(None),
            ticking: Cell::new(false),
            preset_names: Cell::new(0),
            host_loads: Cell::new(0),
            on_thread: Some(OnThread {
                driver,
                #[cfg(hapto_native_format)]
                timer: RefCell::new(None),
                #[cfg(feature = "vst3")]
                frames: RefCell::new(None),
                #[cfg(hapto_editor)]
                editor_parts,
                #[cfg(hapto_editor)]
                editors: RefCell::new(Vec::new()),
                #[cfg(hapto_au)]
                spare: RefCell::new(None),
            }),
        };
        let automation = Automation::new(set.len(), H::QUEUES);
        let engine = Box::new(Engine {
            number: INSTANCES.fetch_add(1, Ordering::Relaxed) + 1,
            faults: Faults::default(),
            host: set.audio(),
            set,
            saved,
            answers,
            song_plays: AtomicBool::new(false),
            reset: PendingReset::new(),
            blocks: Blocks::default(),
            released: AtomicBool::new(false),
            #[cfg(feature = "vst3")]
            activation: activation::Activation::new(),
            #[cfg(all(feature = "cabi", target_os = "macos"))]
            waits_for_main,
            #[cfg(hapto_native_format)]
            tickless: AtomicBool::new(false),
            #[cfg(hapto_native_format)]
            timer_handle: Mutex::new(None),
            automation: AudioSlot::new(automation),
            mailbox,
            midi_inbox,
            ci,
            programs: presets::Programs::default(),
            tied,
            audio: AudioSlot::new(None),
            main: bind(main),
        });
        assert_send_sync(&*engine);
        engine
    }

    /// The plugin's parameter set. Any thread.
    pub(crate) fn set(&self) -> &Arc<ParamSet> {
        &self.set
    }

    /// Writes the block the host saves, and records a save left short as a
    /// fault, as [`faults`](crate::faults) says. Any thread but audio.
    pub(crate) fn save(&self) -> Vec<u8> {
        let bytes = self.saved.save();
        self.record_saved_faults();
        bytes
    }

    /// Records what the parameters made at run time flagged since the last
    /// call: a path two of them shared, a save left short.
    fn record_saved_faults(&self) {
        let (shared_path, no_room) = self.saved.run_time().take_faults();
        if shared_path {
            self.faults.record(Fault::SharedPath);
        }
        if no_room {
            self.faults.record(Fault::NoRoom);
        }
    }

    /// Loads a block the host handed over, or says why it did not take. A
    /// Program Change that no tick has selected yet is forgotten, since the
    /// block is newer. The first refusal of an instance writes a line with
    /// the reason, as [`faults`](crate::faults) says; it is not a fault. Any
    /// thread but audio.
    pub(crate) fn load_saved(&self, bytes: &[u8]) -> Result<(), LoadError> {
        self.saved.load(bytes).inspect_err(|error| {
            self.faults.report_refused_load(
                || format!("{} (instance {})", P::INFO.name, self.number),
                error,
            );
        })?;
        self.forget_requested();
        Ok(())
    }

    /// The main bus layout. Any thread.
    #[cfg(feature = "vst3")]
    pub(crate) fn layout(&self) -> Width {
        self.answers.layout()
    }

    /// The latency the main thread last read. Any thread.
    pub(crate) fn latency(&self) -> u32 {
        self.answers.latency.load(Ordering::Acquire)
    }

    /// The tail the main thread last read, in frames, [`TAIL_NONE`] or
    /// [`TAIL_INFINITE`]. Any thread.
    pub(crate) fn tail(&self) -> u32 {
        self.answers.tail.load(Ordering::Acquire)
    }

    /// A host write that always lands, as an Audio Units host makes one, on
    /// any thread. An Audio Units host reads a parameter that it's told of,
    /// and sends nothing back.
    #[cfg(hapto_au)]
    pub(crate) fn host_write(&self, id: ParamId, normalized: f64) {
        self.host.host_write(id, normalized);
    }

    /// A host write through a controller: ignored while blocks play the
    /// host's song, since the host sends the same value through `process`, and
    /// while the relay tells the host of the parameter, since a VST3 host
    /// sends each told value back. One that only repeats a value that the
    /// host was shown is ignored too, because the host writes each of those
    /// back here, a few blocks later, when the parameter may have moved on.
    /// Any thread.
    #[cfg(feature = "vst3")]
    pub(crate) fn controller_write(&self, id: ParamId, normalized: f64) {
        // First, so one that comes while the song plays counts as written
        // back.
        let echo = self.set.take_echo(id, normalized);
        let song_plays = self.song_plays.load(Ordering::Relaxed) && self.blocks.playing();
        if !echo && !song_plays && !self.host.relaying(id) {
            self.host.host_write(id, normalized);
        }
    }

    /// A write from a host that sends each value that it's told back to the
    /// plugin, as the C interface's JUCE adapter does: ignored while the relay
    /// tells the host of the parameter, so an old value never steps it back.
    /// Any thread.
    #[cfg(feature = "cabi")]
    pub(crate) fn echoed_write(&self, id: ParamId, normalized: f64) {
        if !self.host.relaying(id) {
            self.host.host_write(id, normalized);
        }
    }

    /// Notes whether the host's song plays, as a block says before it plays.
    /// Any thread: only an atomic.
    pub(crate) fn set_song_plays(&self, plays: bool) {
        self.song_plays.store(plays, Ordering::Relaxed);
    }

    /// The host stops processing, which asks the next block to reset the
    /// processor. Any thread: only atomics.
    #[cfg(feature = "vst3")]
    pub(crate) fn stop_processing(&self) {
        self.set_song_plays(false);
        self.request_reset();
    }

    /// Asks the next block to reset the processor first. Any thread.
    pub(crate) fn request_reset(&self) {
        self.reset.ask();
    }

    /// The main-thread state for one call, as the threading rule above
    /// says: for an engine made unbound, a loan to the calling thread until
    /// it drops. `None`, counted as a fault, when the rule refuses the call.
    pub(crate) fn main(&self) -> Option<Lent<'_, Main<P, H>>> {
        self.main
            .lend_or_wait()
            .map_err(|why| self.refused(why))
            .ok()
    }

    /// Whether a call made now, which needs the main thread, should run on
    /// that thread while the calling one waits. It is false on the main
    /// thread and for an engine made unbound, which takes the call on any
    /// thread.
    #[cfg(all(feature = "cabi", target_os = "macos"))]
    pub(crate) fn should_wait_for_main(&self) -> bool {
        self.waits_for_main && self.main.is_elsewhere()
    }

    /// Runs `f` with the plugin, for a test that plays it. `None`, counted
    /// as a fault, for a call that the threading rule refuses or that finds
    /// the plugin busy in a call of its own. A panic in `f` unwinds to the
    /// caller, which fails the test.
    #[cfg(feature = "test-host")]
    pub(crate) fn with_plugin<R>(&self, f: impl FnOnce(&mut P) -> R) -> Option<R> {
        let main = self.main()?;
        let Ok(mut plugin) = main.plugin.try_borrow_mut() else {
            self.faults.record(Fault::Reentered);
            return None;
        };
        Some(f(&mut plugin))
    }

    /// Has the next block take the notes that the plugin sent, however many
    /// ticks ago.
    #[cfg(feature = "test-host")]
    pub(crate) fn forget_ticks(&self) {
        self.midi_inbox.forget_ticks();
    }

    /// Returns what `read` makes of the profiles that the plugin offered and
    /// the articulations that it played on each channel of each group, as
    /// read at creation or at the last tick that had a host to tell. Returns
    /// `None` for a call that the threading rule refuses.
    #[cfg(feature = "vst3")]
    pub(crate) fn with_told<R>(
        &self,
        read: impl FnOnce(&[Offer], &[[Articulations; 16]]) -> R,
    ) -> Option<R> {
        let main = self.main()?;
        let offers = main.profiles.try_borrow().ok()?;
        let played = main.articulations.try_borrow().ok()?;
        Some(read(&offers, &played))
    }

    /// Returns whether an offer that the host last read claims an item of
    /// its format's interfaces ([`HostLink::claims`]), on any thread.
    #[cfg(feature = "vst3")]
    pub(crate) fn told_claims(&self) -> bool {
        self.answers.claims.load(Ordering::Acquire)
    }

    /// Counts a main-thread call refused for `why` as its fault.
    fn refused(&self, why: Refused) {
        self.faults.record(match why {
            Refused::Elsewhere => Fault::WrongThread,
            Refused::Lent => Fault::HeldElsewhere,
        });
    }

    /// Runs an entry point's body for this instance, answering `refused` if
    /// it panics, which counts as a fault.
    pub(crate) fn guard<R>(&self, refused: R, body: impl FnOnce() -> R) -> R {
        self.faults.guard(refused, body)
    }

    /// How many faults the instance has had, on every thread.
    #[cfg(any(test, feature = "test-host", feature = "standalone"))]
    pub(crate) fn faults(&self) -> u64 {
        self.faults.count()
    }

    /// Whether the processor in the audio slot came with learn's audio side;
    /// `None` with no processor there.
    #[cfg(all(test, hapto_hosted))]
    pub(crate) fn holds_learn_audio(&self) -> Option<bool> {
        self.audio
            .hold()
            .as_ref()
            .map(|audio| audio.learn.is_some())
    }

    /// Every automation point the last block carried, and how many it had
    /// no room for.
    #[cfg(all(test, feature = "vst3"))]
    pub(crate) fn carried(&self) -> (Vec<Point>, u64) {
        let automation = self.automation.hold();
        (automation.points().to_vec(), automation.dropped())
    }

    /// Returns what `read` makes of the last block's MIDI, decoded as its
    /// processor read it, or `None` while inactive.
    #[cfg(all(test, feature = "vst3"))]
    pub(crate) fn heard<T>(&self, read: impl FnOnce(hapto_midi::Midi<'_>) -> T) -> Option<T> {
        self.audio.hold().as_ref().map(|audio| read(audio.midi()))
    }

    /// Reports the faults not reported yet, as [`faults`](crate::faults)
    /// says. The caller is not the audio thread.
    fn report_faults(&self) {
        // Naming the instance allocates: only when there is something to say.
        if self.faults.pending() {
            self.faults
                .report(&format!("{} (instance {})", P::INFO.name, self.number));
        }
    }

    /// Sets the main bus layout for the next activation, true at once for the
    /// one it already has. False while active, or for a layout the plugin does
    /// not declare.
    #[cfg(feature = "vst3")]
    pub(crate) fn arrange(&self, main: &Main<P, H>, layout: Width) -> bool {
        // WaveLab asks for this one from inside the call that tells it of a
        // latency.
        if layout == self.answers.layout() {
            return true;
        }
        if main.active.get() || !widths::<P>().contains(&layout) {
            return false;
        }
        self.answers.set_layout(layout);
        true
    }

    /// Activates for `setup` and `layout`, as the activation rule above says.
    ///
    /// False for a layout the plugin does not declare, or when the plugin is
    /// busy in a call that reached the host, which counts as a fault.
    ///
    /// A participant of the session that is busy here, held by an editor's
    /// code that reached the host say, keeps its section of a load owed, as
    /// at any tick. The processor is then built from what the participant
    /// held, and the next tick applies the load. A panic in the parts' tick,
    /// in a saved value's serialisation say, counts as a fault and the
    /// activation goes on, building from what the tick reached. Learn
    /// already borrowed as the activation starts is the exception: the tick
    /// panics at learn's poll, the take of learn's audio side panics on the
    /// same borrow, and the activation is refused with a second fault.
    ///
    /// An activation while active first hands the processor back to the
    /// plugin's `deactivate`, so `activate` finds in the plugin what it moved
    /// into that processor. Blocks are silent until the new one is installed.
    /// A panic in `deactivate` counts as a fault and the activation goes on.
    pub(crate) fn activate(&self, main: &Main<P, H>, setup: Setup, layout: Width) -> bool {
        if !widths::<P>().contains(&layout) {
            return false;
        }
        let Ok(mut plugin) = main.plugin.try_borrow_mut() else {
            self.faults.record(Fault::Reentered);
            return false;
        };
        self.guard((), || self.take_back(main, &mut *plugin));
        // Before the parts' tick, so a load that comes during it is newer.
        #[cfg(feature = "vst3")]
        let loads = self.loads();
        // Before the plugin builds its processor, so it builds from a
        // session the host loaded since the last tick. Inside the plugin's
        // borrow, as every tick of the parts is.
        if let Some(on_thread) = &main.on_thread {
            self.guard((), || on_thread.driver.tick_parts());
        }
        let mut audio = Active::new(&mut *plugin, setup, layout, events_room, self.ci.clone());
        #[cfg(feature = "vst3")]
        {
            audio.built_from = Some(BuiltFrom {
                setup,
                latency: plugin.latency(),
                loads,
            });
        }
        // The new processor read the plugin's offers as it was built, so the
        // next tick passes it each change from those.
        if let Ok(mut ci) = main.ci.try_borrow_mut()
            && let Some(ci) = ci.as_mut()
        {
            ci.built(&*plugin);
        }
        // Inside the plugin's borrow, so none of its methods holds learn's
        // guard, which would make the take panic.
        audio.learn = main
            .on_thread
            .as_ref()
            .and_then(|on_thread| on_thread.driver.learn_audio());
        install(
            &self.audio,
            &self.reset,
            &self.midi_inbox,
            audio,
            main.upgrade.take(),
        );
        self.answers.set_layout(layout);
        main.active.set(true);
        let latency = self.answers.read(&*plugin);
        if H::ACTIVATION_TELLS_LATENCY {
            main.reported.set(latency);
        }
        true
    }

    /// Tells the host of a latency that an activation changed, before the
    /// shell's call returns: a host that renders offline may never let a
    /// tick run.
    ///
    /// An activation that the host makes from inside that call, or from
    /// inside a tick's, tells it nothing, so a host that restarts the plugin
    /// whenever it is told can't recurse. The next tick tells what is left.
    #[cfg(feature = "vst3")]
    pub(crate) fn tell_latency(&self, main: &Main<P, H>) {
        if main.ticking.replace(true) {
            return;
        }
        let _ticking = Clear(&main.ticking);
        if let Some(host) = Self::linked(main)
            && main.latency_is_news(self.latency())
        {
            host.restart(Restart {
                latency: true,
                ..Restart::default()
            });
        }
    }

    /// Takes the processor back from the audio thread, once a running block
    /// finishes, and hands it to the plugin.
    ///
    /// The host's song counts as stopped then, whatever its last block said.
    /// False when the plugin is busy in a call that reached the host, which
    /// counts as a fault.
    pub(crate) fn deactivate(&self, main: &Main<P, H>) -> bool {
        if !main.active.get() {
            // An activation that panicked while active leaves it set.
            self.set_song_plays(false);
            return true;
        }
        let Ok(mut plugin) = main.plugin.try_borrow_mut() else {
            self.faults.record(Fault::Reentered);
            return false;
        };
        self.take_back(main, &mut *plugin);
        // After the block that ran, which may have set it.
        self.set_song_plays(false);
        // The latency stays the activation's until the next tick. A host that
        // is told of a latency may restart the plugin and read it here,
        // between the two calls. From a plugin that has none while it isn't
        // active, it would otherwise plan for none.
        self.answers.read_tail(&*plugin);
        true
    }

    /// Takes the processor out of the audio slot, if there is one, and hands
    /// it to the plugin. The instance is inactive by then, so a panic in the
    /// plugin's `deactivate` leaves it so. Thread: main.
    fn take_back(&self, main: &Main<P, H>, plugin: &mut P) {
        let audio = self.audio.hold().take();
        main.active.set(false);
        if let Some(audio) = audio {
            let (processor, upgrade) = audio.into_parts();
            main.upgrade.set(Some(upgrade));
            hand_back(plugin, processor);
        }
    }

    /// Links the host, first ending every gesture still open with the one
    /// it replaces.
    #[cfg(feature = "vst3")]
    pub(crate) fn connect(&self, main: &Main<P, H>, host: Option<H>) {
        self.finish_edits(main);
        *main.host.borrow_mut() = host;
    }

    /// Lets the host go, telling it nothing, not even that an open gesture
    /// ended. A [`release`](Self::release) after it calls no host.
    #[cfg(feature = "vst3")]
    pub(crate) fn disconnect(&self) {
        if let Ok(main) = self.main.lend() {
            // Taken first, so no borrow is held while the host's side drops.
            let host = main.host.borrow_mut().take();
            drop(host);
        }
    }

    /// One tick, as a shell or its timer calls it, under the threading rule
    /// above. A panic inside it is caught and counted.
    pub(crate) fn idle(&self) {
        self.guard((), || match self.main.lend() {
            Ok(main) => {
                self.report_faults();
                self.tick(&main);
            }
            Err(Refused::Lent) => {}
            Err(Refused::Elsewhere) => self.refused(Refused::Elsewhere),
        });
    }

    /// The plugin's parts' tick, its editors' calls of its commands, its
    /// idle call, and MIDI-CI's replies and profile changes, and then what
    /// they did, told to the host.
    ///
    /// Hapto's tick runs first, so the commands and the plugin's idle see a
    /// session the host's load restored applied and a learned mapping
    /// committed, and the commands run before idle, so idle sees what they
    /// did. All of it runs inside the plugin's borrow, so a tick that finds
    /// the plugin busy runs none of it. The parts are then never ticked from
    /// inside a call of the plugin's, and the calls wait for the next tick.
    ///
    /// A tick that a host's nested message loop delivers from inside one of the
    /// host's callbacks does nothing. The outer tick is still running, and the
    /// next one runs as usual.
    pub(crate) fn tick(&self, main: &Main<P, H>) {
        let Some(_ticking) = self.tick_plugin(main) else {
            return;
        };
        self.tell_host(main);
        #[cfg(hapto_editor)]
        self.tick_editors(main);
    }

    /// The tick up to where the host is told of it, which calls no host.
    ///
    /// Returns what keeps another tick from running until it drops, or
    /// `None` when this one didn't run: inside another tick, once the
    /// instance is released, or while the plugin is busy.
    fn tick_plugin<'a>(&self, main: &'a Main<P, H>) -> Option<Clear<'a>> {
        if main.ticking.get() || self.released.load(Ordering::Acquire) {
            return None;
        }
        main.ticking.set(true);
        let ticking = Clear(&main.ticking);
        #[cfg(hapto_native_format)]
        self.tickless.store(false, Ordering::Relaxed);
        self.midi_inbox.tick();
        // Before the plugin is borrowed, which an activation does itself.
        #[cfg(feature = "vst3")]
        self.activate_asked(main);
        // An offline render waits until this whole tick has run.
        let _finish = Finish(&self.programs.requested);
        match main.plugin.try_borrow_mut() {
            Ok(mut plugin) => {
                // First, so that the plugin's code reads what the page shows.
                // The count goes on while inactive, so that a host's writes
                // land even if it still sends blocks, which play nothing.
                let playing = self.blocks.tick() && main.active.get();
                self.set.tick_live(playing);
                #[cfg(feature = "vst3")]
                if playing {
                    self.count_adopt_tick();
                }
                // Before the parts' tick, which applies the sections of a
                // preset that the program loads.
                let selected = self.select_requested(&mut plugin);
                match &main.on_thread {
                    Some(on_thread) => {
                        on_thread.driver.tick_parts();
                        // The calls run the closures that the plugin's
                        // handles sent, after them.
                        #[cfg(hapto_editor)]
                        run_calls(on_thread.editor_parts.calls(), &mut *plugin, &self.faults);
                        #[cfg(not(hapto_editor))]
                        self.run_posted(&mut *plugin);
                    }
                    // An engine bound to no thread has no driver and no
                    // editor's calls, but its plugin's handoffs still have
                    // values to free, and its handles still send closures.
                    None => {
                        self.mailbox.handoffs().tick();
                        self.run_posted(&mut *plugin);
                    }
                }
                // After the parts' tick has applied the preset that a
                // Program Change loaded, so a tied controller that followed
                // the Program Change keeps its value. Only at the tick that
                // took the Program Change, which a block may have played
                // after the select read nothing.
                if let Some(loaded) = selected {
                    self.tied.after_program(&self.host, loaded);
                }
                plugin.idle();
                // After the plugin's idle too, which may declare.
                self.record_saved_faults();
                // After the plugin's idle, so the profiles that idle changed
                // are reported in this tick.
                self.tick_ci(main, &mut *plugin);
                // After MIDI-CI's part, so what learn shares follows a profile
                // that an initiator turned on or off in this tick.
                self.read_shared(main, &*plugin);
                Some(ticking)
            }
            // A host's callback into the plugin from inside one of its own:
            // the next tick runs instead.
            Err(_) => None,
        }
    }

    /// Replies to the MIDI-CI that came since the last tick and passes what
    /// changed in the plugin's profiles to the processor's queue, for a
    /// plugin with a MIDI-CI identity. Inside the plugin's borrow.
    ///
    /// A panic in one of the plugin's profile methods, which an initiator
    /// can call from outside, is a fault that ends MIDI-CI's part of the
    /// tick, and the host is still told what the rest of the tick did.
    fn tick_ci(&self, main: &Main<P, H>, plugin: &mut P) {
        // A plugin without MIDI-CI has no queues. Returning on the constant
        // first lets the compiler leave the responder and Property Exchange
        // out of its build.
        if !midi_ci::takes_part_in_midi_ci::<P>() {
            return;
        }
        let (Some(queues), Ok(mut ci)) = (self.ci.as_deref(), main.ci.try_borrow_mut()) else {
            return;
        };
        if let Some(ci) = ci.as_mut() {
            let _panicked = self.faults.caught(|| ci.tick(plugin, queues, &self.saved));
            // The tied controllers that a profile claims move their
            // parameters where its offers, as the tick read them, are on.
            self.tied.follow(ci.listed());
        }
    }

    /// Hands learn the controllers that the plugin shares with it, while its
    /// parts have learn on. Inside the plugin's borrow.
    ///
    /// A panic in the plugin's method is a fault, and learn keeps what it
    /// shared before.
    fn read_shared(&self, main: &Main<P, H>, plugin: &P) {
        if let Some(on_thread) = &main.on_thread {
            let _panicked = self
                .faults
                .caught(|| on_thread.driver.read_shared_controllers(plugin));
        }
    }

    /// Sets whether this block's host passes the plugin MIDI-CI's SysEx and
    /// sends what the plugin writes on to the port that the MIDI came from.
    /// The C interface sets it as its caller says with each block, the
    /// standalone exporter as the app says with each block, and the Audio
    /// Units exporter while its host has set a MIDI output callback.
    /// Thread: audio.
    #[cfg(any(feature = "cabi", feature = "standalone", hapto_au))]
    pub(crate) fn set_midi_ci(&self, on: bool) {
        if let Some(ci) = self.ci.as_deref() {
            ci.set_in_band(on);
        }
    }

    /// Returns how many packets a block's MIDI out holds at most: the
    /// processor's room, which `ProcessSetup::max_out_events` gives it, and
    /// the room for MIDI-CI's replies where the shell may reply in-band, as
    /// [`out_room`](process::out_room) says.
    #[cfg(hapto_au)]
    pub(crate) fn midi_out_room(&self) -> usize {
        process::out_room(events_room(P::INFO.midi_output), self.ci.as_deref())
    }

    /// Sets whether this block's host takes only MIDI 1.0 out, as the C
    /// interface's caller says with each block, so a MIDI Message Report is
    /// sized and closed for the protocol that the host sends on. Thread:
    /// audio.
    #[cfg(feature = "cabi")]
    pub(crate) fn set_midi_1_out(&self, midi_1: bool) {
        if let Some(ci) = self.ci.as_deref() {
            let protocol = if midi_1 {
                midi_ci::OutProtocol::Midi1
            } else {
                midi_ci::OutProtocol::Midi2
            };
            ci.set_protocol(protocol);
        }
    }

    /// Runs the closures that the plugin's handles sent, and records each
    /// panic that nothing awaits as a [`Fault::PostedPanic`].
    fn run_posted(&self, plugin: &mut P) {
        handle::run_posted(&self.mailbox, plugin, |_| {
            self.faults.record(Fault::PostedPanic);
        });
    }

    /// Asks the plugin for an editor, for a view a host asked for, and keeps
    /// it for the tick as long as the view keeps it. `None` when the plugin
    /// has none, and when it is busy in a call that reached the host, which
    /// counts as a fault.
    #[cfg(hapto_editor)]
    pub(crate) fn editor(&self, main: &Main<P, H>) -> Option<Rc<EditorSlot>> {
        let on_thread = main.on_thread.as_ref()?;
        #[cfg(hapto_au)]
        if let Some(spare) = on_thread.spare.borrow_mut().take() {
            return Some(spare);
        }
        let Ok(mut plugin) = main.plugin.try_borrow_mut() else {
            self.faults.record(Fault::Reentered);
            return None;
        };
        let editor = plugin.editor(&on_thread.editor_parts)?;
        drop(plugin);
        let slot = Rc::new(EditorSlot::new(editor));
        let Ok(mut editors) = on_thread.editors.try_borrow_mut() else {
            self.faults.record(Fault::Reentered);
            return None;
        };
        editors.retain(|editor| editor.strong_count() > 0);
        editors.push(Rc::downgrade(&slot));
        Some(slot)
    }

    /// Asks the plugin for an editor and keeps it for the next view, so a
    /// host can learn whether there is one before it asks for a view.
    /// Returns whether the plugin made one.
    #[cfg(hapto_au)]
    pub(crate) fn keep_editor(&self, main: &Main<P, H>) -> bool {
        let Some(on_thread) = &main.on_thread else {
            return false;
        };
        let made = self.editor(main);
        let has = made.is_some();
        *on_thread.spare.borrow_mut() = made;
        has
    }

    /// Opens `slot`'s editor in `parent`, and counts an open that failed or
    /// panicked as a fault with its reason. `busy` is the reason for an open
    /// that the editor's call in progress refused, in the shell's terms.
    #[cfg(hapto_editor)]
    #[cfg_attr(
        not(any(feature = "vst3", feature = "standalone", test)),
        expect(dead_code, reason = "the Audio Units view opens its slot itself")
    )]
    pub(crate) fn open_editor(
        &self,
        slot: &EditorSlot,
        parent: &ParentWindow,
        busy: &'static str,
    ) -> Opened {
        let opened = slot.open(parent);
        self.opened_editor(&opened, busy);
        opened
    }

    /// Counts an open that failed or panicked as a fault with its reason, as
    /// [`open_editor`](Self::open_editor) does, for an exporter that opened
    /// the slot itself.
    #[cfg(hapto_editor)]
    pub(crate) fn opened_editor(&self, opened: &Opened, busy: &'static str) {
        match opened {
            Opened::Yes | Opened::Already => {}
            Opened::Busy => self.editor_failed(&busy),
            Opened::Failed(error) => self.editor_failed(error),
            Opened::Panicked => self.editor_panicked(),
        }
    }

    /// Ticks each open editor, after the plugin's idle and what it told the
    /// host. An editor's tick may reach the host, which may call back in,
    /// even to make or drop a view, so the list is borrowed for one editor at
    /// a time; and an editor still in a call of its own is passed over. An
    /// editor whose tick panics is a fault and is closed, and the editors
    /// after it still tick.
    #[cfg(hapto_editor)]
    fn tick_editors(&self, main: &Main<P, H>) {
        let Some(on_thread) = &main.on_thread else {
            return;
        };
        let mut index = 0;
        loop {
            let slot = match on_thread.editors.try_borrow() {
                Ok(editors) => match editors.get(index) {
                    Some(editor) => editor.upgrade(),
                    None => return,
                },
                Err(_) => return,
            };
            if let Some(slot) = slot
                && slot.tick().is_err()
            {
                self.editor_panicked();
            }
            index += 1;
        }
    }

    /// Closes each editor that a view still holds open, and marks each slot
    /// as released, so a view that outlives the engine never reaches it.
    /// Each close is guarded on its own, so the editors after one that panics
    /// still close. Returns whether it reached every slot, which it misses
    /// only while the list is borrowed.
    #[cfg(hapto_editor)]
    fn close_editors(&self, main: &Main<P, H>) -> bool {
        let Some(on_thread) = &main.on_thread else {
            return true;
        };
        #[cfg(hapto_au)]
        if let Ok(mut spare) = on_thread.spare.try_borrow_mut() {
            let spare = spare.take();
            self.guard((), || drop(spare));
        }
        // Taken out, so a close that reaches the host finds the list free.
        let editors = match on_thread.editors.try_borrow_mut() {
            Ok(mut editors) => std::mem::take(&mut *editors),
            Err(_) => return false,
        };
        for slot in editors.iter().filter_map(Weak::upgrade) {
            self.guard((), || slot.release());
        }
        true
    }

    /// Whether the engine left its instance, as a release that leaks it does.
    /// A view of an Audio Units host checks it before it opens an editor,
    /// because such a release marks no slot.
    #[cfg(hapto_au)]
    pub(crate) fn is_released(&self) -> bool {
        self.released.load(Ordering::Acquire)
    }

    /// Records an editor that failed to open, with `reason`, the editor's
    /// or Hapto's, as [`faults`](crate::faults) says.
    #[cfg(hapto_editor)]
    fn editor_failed(&self, reason: &dyn Display) {
        self.faults.record_with_reason(
            Fault::NoEditor,
            || format!("{} (instance {})", P::INFO.name, self.number),
            reason,
        );
    }

    /// Records an editor that panicked inside its `open` or its tick, which
    /// was caught there.
    #[cfg(hapto_editor)]
    fn editor_panicked(&self) {
        self.faults.record(Fault::Panic);
    }

    /// Records an audio side a standalone app left alive as it dropped the
    /// instance, which then leaks.
    #[cfg(feature = "standalone")]
    pub(crate) fn audio_outlived(&self) {
        self.faults.record(Fault::AudioOutlived);
    }

    /// Tells the host of the edits the plugin made since the last call and of
    /// the writes that the audio thread relayed, and shows it the values that
    /// it shouldn't record. Then tells it of a sync's request to re-read
    /// every value, a latency that moved, the controllers it routes
    /// after the shell brought them in line with learn, articulations that
    /// changed, or what the plugin's profiles bring to the host's interfaces,
    /// all in one restart, and then of state that changed with no edit for it
    /// to hear (the **Unlisted state** rule above and the one after it).
    fn tell_host(&self, main: &Main<P, H>) {
        if let Ok(mut drain) = main.drain.try_borrow_mut() {
            drain.drain(|event| self.emit(main, event));
            drain.tick(|event| self.emit(main, event));
        }
        // The plugin's answers come before anything is taken or kept, so a
        // panic in one of them leaves the rest for the next tick.
        let latency = main.plugin.try_borrow().ok().map(|plugin| {
            if let Ok(mut fresh) = main.fresh.try_borrow_mut() {
                read_articulations(&*plugin, &mut fresh);
            }
            self.answers.read(&*plugin)
        });
        // After the edits, so a value that waited for one goes out now.
        let unshown = self.show_values(main);
        // Taken only for a host to tell: with none linked yet, the request
        // waits for the tick after one is.
        let linked = Self::linked(main).is_some();
        let (preset, unasked) = if linked {
            self.take_preset_named(main)
        } else {
            (false, false)
        };
        let mut restart = Restart {
            values: linked && self.set.take_rescan() || unshown || preset,
            latency: false,
            controllers: linked && self.sync_controllers(main),
            articulations: false,
            note_expressions: false,
            preset,
        };
        // Kept only for a host to tell, as the values are, so a host that
        // links later is told at its first tick.
        if linked {
            restart.latency = latency.is_some_and(|latency| main.latency_is_news(latency));
            restart |= self.tell_lists(main, latency.is_some());
        }
        if restart != Restart::default()
            && let Some(host) = Self::linked(main)
        {
            host.restart(restart);
        }
        // Taken as it is told, not before the restart: a load the host
        // makes inside that call drops it, and a host unlinked there leaves
        // it for the next one.
        if let Some(host) = Self::linked(main)
            && (self.take_unlisted(main) || unasked)
        {
            host.state_changed();
        }
    }

    /// Shows the host the values that it should display and not record, if it
    /// can be shown them at a tick, and returns whether it must re-read every
    /// value instead, because no block has shown what waits.
    fn show_values(&self, main: &Main<P, H>) -> bool {
        let Some(host) = Self::linked(main) else {
            return false;
        };
        if host.shows_at_tick() {
            self.set.show_values(|id, normalized| {
                // Read for each call, as for an edit's.
                let host = Self::linked(main);
                if let Some(host) = &host {
                    host.show_value(&self.set, id, normalized);
                }
                host.is_some()
            });
        }
        main.drain
            .try_borrow_mut()
            .is_ok_and(|mut drain| drain.take_late())
    }

    /// Keeps the articulations that this tick read, if the plugin
    /// `answered`, and the profiles that it lists now, as the host's, and
    /// returns what the host must read again because they changed.
    ///
    /// For a host that reads the profiles, a change of either returns the
    /// restart of what the host's lists show, from
    /// [`HostLink::profiles_changed`], so a change of articulations that a
    /// profile keeps off every channel returns none. For another host, a
    /// change of articulations returns their restart.
    fn tell_lists(&self, main: &Main<P, H>, answered: bool) -> Restart {
        let (Ok(fresh), Ok(mut kept), Ok(ci), Ok(mut told)) = (
            main.fresh.try_borrow(),
            main.articulations.try_borrow_mut(),
            main.ci.try_borrow(),
            main.profiles.try_borrow_mut(),
        ) else {
            return Restart::default();
        };
        let played = answered && *fresh != *kept;
        let now = ci
            .as_ref()
            .filter(|_| H::READS_PROFILES)
            .map(CiMain::listed);
        let offered = now.is_some_and(|now| now != told.as_slice());
        if !played && !offered {
            return Restart::default();
        }
        let restart = if H::READS_PROFILES {
            let after: &[[Articulations; 16]] = if played { &fresh } else { &kept };
            H::profiles_changed::<P>(&told, now.unwrap_or(&told), &kept, after)
        } else {
            Restart {
                articulations: played,
                ..Restart::default()
            }
        };
        if played {
            kept.copy_from_slice(&fresh);
        }
        if let Some(now) = now.filter(|_| offered) {
            told.clear();
            told.extend_from_slice(now);
            self.answers.claims.store(H::claims(now), Ordering::Release);
        }
        restart
    }

    /// Brings what the host routes to the plugin in line with learn, and
    /// returns whether the host must read it again. A learn that is held
    /// is read at the next tick.
    fn sync_controllers(&self, main: &Main<P, H>) -> bool {
        let Some(host) = Self::linked(main) else {
            return false;
        };
        let Some(learn) = main.on_thread.as_ref().and_then(|on| on.driver.learn()) else {
            return false;
        };
        let Ok(learn) = learn.try_borrow() else {
            return false;
        };
        host.sync_controllers(&learn, &self.faults)
    }

    /// Returns what `read` makes of learn's main-thread side, or `None` while
    /// learn is off, or held, which it is only inside a tick.
    #[cfg(feature = "vst3")]
    pub(crate) fn read_learn<R>(
        &self,
        main: &Main<P, H>,
        read: impl FnOnce(&Learn) -> R,
    ) -> Option<R> {
        let learn = main.on_thread.as_ref()?.driver.learn()?;
        let learn = learn.try_borrow().ok()?;
        Some(read(&learn))
    }

    /// Counts a MIDI 2.0 controller that the shell couldn't bind for learn,
    /// because all of the proxies that carry them were in use.
    #[cfg(feature = "vst3")]
    pub(crate) fn pool_full(&self) {
        self.faults.record(Fault::PoolFull);
    }

    /// Notes that the host has read the list of the plugin's registered
    /// controllers, so it may write their parameters from its MIDI itself.
    /// From then on it's shown each value that it writes to one in a block.
    #[cfg(feature = "vst3")]
    pub(crate) fn controllers_mapped(&self) {
        self.tied.map();
    }

    /// Takes whether state a save writes changed, since the last call, with
    /// no edit told to the host for it: an edit to a parameter made at run
    /// time, a change the saved state took, or what MIDI changed, which it
    /// takes at most once a second.
    fn take_unlisted(&self, main: &Main<P, H>) -> bool {
        // All taken, whatever the first says.
        let params = self.set.take_unlisted();
        let saved = self.saved.take_changed();
        let midi = main
            .drain
            .try_borrow_mut()
            .is_ok_and(|mut drain| drain.take_midi_change());
        params || saved || midi
    }

    /// Ends the relay's bursts for the host, as nothing will tick the
    /// instance again to end them.
    #[cfg(feature = "vst3")]
    pub(crate) fn end_relayed(&self, main: &Main<P, H>) {
        if let Ok(mut drain) = main.drain.try_borrow_mut() {
            drain.end_bursts(|event| self.emit(main, event));
        }
    }

    /// Ends every gesture the host still has open, as it stops listening.
    pub(crate) fn finish_edits(&self, main: &Main<P, H>) {
        if let Ok(mut drain) = main.drain.try_borrow_mut() {
            drain.finish(|event| self.emit(main, event));
        }
    }

    /// One host event, to the host linked now.
    fn emit(&self, main: &Main<P, H>, event: HostEvent) {
        if let Some(host) = Self::linked(main) {
            host.tell(&self.set, event);
        }
    }

    /// The host linked now, cloned, so no borrow is held while it runs. Read
    /// for each call to it: a release from inside one unlinks it.
    pub(crate) fn linked(main: &Main<P, H>) -> Option<H> {
        main.host.borrow().clone()
    }

    /// Ends the instance as its shell is released or destroyed, and says
    /// whether the shell may free the engine (the teardown rule above).
    ///
    /// Why a release that cannot take the main-thread state leaks rather than
    /// wait: on a thread a bound engine refuses, the plugin may not drop there
    /// and the main thread may be ticking. Another thread's call on an unbound
    /// engine goes on using it until it returns, even after it lets the state
    /// go, so a release that waited would free the engine under it. Either
    /// way a tick may call the host once more after the release, which only a
    /// host that breaks the threading rules meets; the engine leaks, so
    /// Hapto's side stays memory-safe. A VST3 handler is held by the engine's
    /// own reference. The C interface's callbacks, though, are the host's,
    /// which `hapto.h` keeps valid only until `destroy` returns.
    ///
    /// A release closes each editor that is still open, because an Audio
    /// Units host may keep the editor's view after it closes the instance.
    pub(crate) fn release(&self) -> Release {
        self.guard(Release::Leak, || {
            // The instance ends on every path below, even one that leaks, so
            // what other threads send to it goes nowhere from now on, and its
            // async commands are aborted. The close runs in a guard, and each
            // closure still waiting for the tick drops in a guard of its own,
            // so a panic in the close or in the drop of what one captured is
            // caught and the release goes on. The close makes no check for the
            // audio thread, so the mailbox closes there too.
            for step in self.guard(Vec::new(), || self.mailbox.close()) {
                self.guard((), move || drop(step));
            }
            let main = match self.main.lend() {
                Ok(main) => main,
                Err(why) => {
                    self.refused(why);
                    return self.leak_refused();
                }
            };
            // A tick, or a call of the plugin's such as its activation, goes
            // on using the engine once this returns.
            if main.ticking.get() || main.plugin.try_borrow_mut().is_err() {
                self.leave();
                main.host.borrow_mut().take();
                self.deactivate(&main);
                return Release::Leak;
            }
            #[cfg(hapto_native_format)]
            if let Some(on_thread) = &main.on_thread {
                self.stop_timer(&mut on_thread.timer.borrow_mut());
            }
            // A slot that the release missed would let a view reach the
            // engine after it is freed, so the engine leaks instead.
            #[cfg(hapto_editor)]
            if !self.close_editors(&main) {
                self.leave();
                main.host.borrow_mut().take();
                self.deactivate(&main);
                return Release::Leak;
            }
            self.deactivate(&main);
            self.finish_edits(&main);
            self.report_faults();
            Release::Free
        })
    }

    /// A release refused the main-thread state: the plugin and everything a
    /// tick can reach leak.
    fn leak_refused(&self) -> Release {
        // Not the audio thread, which a host never releases an instance
        // from, so the report may write here.
        self.report_faults();
        self.leave();
        // The plugin may not drop here, but the processor may: inside the
        // release's guard, so a panic in its drop is caught.
        drop(self.audio.hold().take());
        Release::Leak
    }

    /// Marks the engine as leaking, so its tick does nothing more, and
    /// detaches the timer, which leaks with it, from its tick.
    fn leave(&self) {
        self.released.store(true, Ordering::Release);
        #[cfg(hapto_native_format)]
        self.detach_timer();
    }
}

/// Makes the plugin and puts it in a box. `#[inline(never)]` keeps the copy
/// of the plugin that `new` returns in this function's own frame, which is
/// freed when it returns, so the engine is built around a pointer.
#[inline(never)]
fn boxed<P: Plugin>(params: P::Params, parts: Parts) -> Box<RefCell<P>> {
    Box::new(RefCell::new(P::new(params, parts)))
}

/// Writes a line that says no instance of `P` was built because of `error`,
/// a declaration that was refused, and then panics with `error`. The
/// exporter catches the panic at its boundary.
fn refuse<P: Plugin>(error: &dyn Error) -> ! {
    report_refused_declarations(P::INFO.name, error);
    panic!("{}: a declaration was refused: {error}", P::INFO.name)
}

/// Fails to compile unless the engine is `Send` and `Sync`, as its shell
/// shares it with every thread a host calls from.
fn assert_send_sync<T: Send + Sync>(_: &T) {}

/// Clears a flag when dropped, even by a panic.
pub(crate) struct Clear<'a>(pub(crate) &'a Cell<bool>);

impl Drop for Clear<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl<P: Plugin, H> std::fmt::Debug for Engine<P, H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("plugin", &P::INFO.name)
            .finish_non_exhaustive()
    }
}

// What the engine answers before any exporter is involved, so these build
// with no feature, unlike `tests`, which drives the engine through them.
#[cfg(test)]
mod core_tests {
    use super::{MAX_FRAMES, Setup, TAIL_INFINITE, TAIL_NONE, Tail, tail_answer};

    #[test]
    fn a_rate_that_is_not_positive_and_finite_builds_no_setup() {
        for rate in [0.0, -0.0, -1.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            assert_eq!(Setup::new(rate, 512), None, "{rate}");
        }
        assert!(Setup::new(f64::MIN_POSITIVE, 512).is_some());
    }

    #[test]
    fn a_block_size_of_0_takes_the_fallbacks_and_a_longer_one_the_most() {
        let fallback = Setup::new(48_000.0, 0).expect("a good rate");
        assert_eq!(fallback.sample_rate, 48_000.0, "the rate is kept");
        assert_eq!(fallback.max_frames, Setup::FALLBACK.max_frames);
        for frames in [MAX_FRAMES + 1, usize::MAX] {
            let setup = Setup::new(96_000.0, frames).expect("a good rate");
            assert_eq!(setup.sample_rate, 96_000.0, "the rate is kept");
            assert_eq!(setup.max_frames.get(), MAX_FRAMES, "{frames}");
        }
    }

    #[test]
    fn a_finite_tail_never_answers_as_infinite() {
        assert_eq!(tail_answer(Tail::None), TAIL_NONE);
        assert_eq!(tail_answer(Tail::Frames(48_000)), 48_000);
        assert_eq!(tail_answer(Tail::Frames(u32::MAX)), u32::MAX - 1);
        assert_eq!(tail_answer(Tail::Infinite), TAIL_INFINITE);
    }
}
