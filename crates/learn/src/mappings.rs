//! The one authoritative mapping table, on the UI thread.

mod remaps;
mod session;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use hapto_params::{Origin, ParamDecl, ParamRef, ParamSet, Reading};
use hapto_session::{Registration, Section};

use crate::capture::{Arm, Learned, Policy, Slots, Stager, Takes};
use crate::last_write::LastWrite;
use crate::remap::Fates;
use crate::saved::{self, decode, encode};
use crate::snapshot::{Publisher, snapshot};
use crate::table::{Route, Table};
use crate::target::{BURST_IDLE_TICKS, Staging};
use crate::{
    CcReservation, Control, Curve, CustomId, LearnAudio, NrpnReservation, Remap, RunTimeId,
    SharedControllers, Source, Target, TargetId, ToTarget,
};

/// The mapping ceiling unless a plugin sets its own.
pub const DEFAULT_MAX_MAPPINGS: usize = 4096;

/// What drives one target: a source, and the curve its value passes.
///
/// More fields may come, so outside this crate [`new`](Self::new) and the
/// setters make one, and its fields stay readable.
///
/// # Examples
///
/// ```
/// use hapto_learn::{Control, Curve, Mapping, Source};
///
/// // Controller 7 drives the target backwards, over the upper half.
/// let source = Source::any(Control::Cc(7));
/// let mapping = Mapping::new(source).with_curve(Curve::new(1.0, 0.5, 1.0)?.inverted());
/// assert_eq!(mapping.source, source);
/// assert!(!mapping.coarse);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Mapping {
    /// Where it listens.
    pub source: Source,
    /// What it does to the value.
    pub curve: Curve,
    /// For a MIDI 1.0 NRPN: whether the capture saw no low byte (controller
    /// 38).
    ///
    /// A coarse binding reads the high byte of every data entry as 7-bit,
    /// whatever its low byte, so a sender that never sends the low byte
    /// reaches 1.0. Otherwise the value is 14-bit and moves only when a low
    /// byte comes: a high byte sent alone, which a 14-bit sender follows with
    /// its low byte, moves it not at all, so a pair a block cuts never dips
    /// to `high << 7`. A sender that sends high bytes alone never moves a
    /// binding that is not coarse, and one that sends each move's low byte
    /// before its high byte moves it one high byte behind while no data
    /// entry but its own number's comes between on its channel: after the
    /// first pair, each low byte refines the high byte before it, and the
    /// high byte that follows comes alone. Ignored by every other source,
    /// MIDI 2.0's assignable controllers included.
    pub coarse: bool,
}

impl Mapping {
    /// Creates a mapping of `source` through the identity curve, 14-bit for an
    /// NRPN, as the [`Mapping`] example shows: such a binding waits for each
    /// low byte, as [`coarse`](Self::coarse) says.
    pub const fn new(source: Source) -> Self {
        Mapping {
            source,
            curve: Curve::IDENTITY,
            coarse: false,
        }
    }

    /// Returns the mapping with its value passed through `curve`.
    #[must_use]
    pub const fn with_curve(mut self, curve: Curve) -> Mapping {
        self.curve = curve;
        self
    }

    /// Returns the mapping reading an NRPN as [`coarse`](Self::coarse).
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Control, Mapping, Source};
    ///
    /// // A sender that never sends the low byte moves a coarse binding alone.
    /// let mapping = Mapping::new(Source::any(Control::Nrpn(300)));
    /// assert!(!mapping.coarse);
    /// assert!(mapping.as_coarse().coarse);
    /// ```
    #[must_use]
    pub const fn as_coarse(mut self) -> Mapping {
        self.coarse = true;
        self
    }
}

/// One plugin instance's learn policy, fixed when learn is made. Two
/// instances in one process share nothing.
///
/// More fields may come, so outside this crate a config starts from
/// [`Config::default`] and sets the fields it changes.
///
/// # Examples
///
/// ```
/// use hapto_learn::{Config, Learn};
#[doc = include_str!("../doc/setup.rs")]
/// // A small instrument: at most 64 mappings, and the panic button stays
/// // learnable.
/// let mut config = Config::default();
/// config.max_mappings = 64;
/// config.reserve_channel_mode = false;
/// let (learn, _audio) = Learn::new(&set, config.clone());
/// assert_eq!(learn.config(), &config);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Config {
    /// The most mappings at once. A new mapping past it is refused;
    /// re-pointing a mapped target is always allowed.
    pub max_mappings: usize,
    /// NRPN ranges the plugin's own protocol owns ([`NrpnReservation`]).
    pub reserved_nrpns: Vec<NrpnReservation>,
    /// Controller ranges learn never captures ([`CcReservation`]).
    pub reserved_ccs: Vec<CcReservation>,
    /// Whether learn refuses to capture the channel mode messages, 120 to
    /// 127, so a panic button pressed while armed is not learned. On by
    /// default.
    pub reserve_channel_mode: bool,
    /// Whether learn removes the messages that it uses from the block, so that
    /// the plugin doesn't read them too. Off by default.
    ///
    /// Learn uses each message that drives a target, and each that it captures
    /// while a target is armed. For example, if a piano's user teaches the
    /// expression pedal to the output level, the pedal also moves the
    /// expression unless this is on.
    ///
    /// While this is on:
    ///
    /// - A message is removed only if a mapping listens to its group and
    ///   channel, or learn captures it. The same controller on another channel
    ///   still reaches the plugin.
    /// - A note-off always reaches the plugin, so a note that was held when the
    ///   user taught its key still ends.
    /// - A footswitch's release reaches the plugin if the switch sends 0 when
    ///   it's up. So a sustain pedal, or any other of controllers 64 to 69,
    ///   that was down when the user taught it still comes up.
    /// - A channel mode message, 120 to 127, always reaches the plugin, so a
    ///   panic button that the user taught still ends a hanging note.
    /// - A controller that the plugin shares
    ///   ([`SharedControllers`]) reaches the plugin on its channels.
    /// - The plugin keeps the last value that it read of any other controller.
    ///   For example, a piano whose expression pedal was at 0 when the user
    ///   taught it stays silent until the user forgets the pedal and moves it.
    /// - A plugin that passes its MIDI on to the host doesn't pass on the
    ///   messages that learn removed.
    ///
    /// To stop the user from teaching a controller at all, reserve it in
    /// [`reserved_ccs`](Self::reserved_ccs). A plugin that reads a pedal
    /// reversed, with 0 as down, should reserve it, because learn would
    /// otherwise remove the pedal's release and leave its press.
    ///
    /// A project doesn't save this setting. So a plugin that turns it on in a
    /// new version also changes how its older projects play.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Control, Learn, Mapping, Source};
    #[doc = include_str!("../doc/setup.rs")]
    /// let mut config = Config::default();
    /// config.exclusive = true;
    /// let (mut learn, mut audio) = Learn::new(&set, config);
    /// learn.map(gain, Mapping::new(Source::any(Control::Cc(11))))?;
    ///
    /// // The expression pedal (11) moves the gain, and the plugin reads the
    /// // mod wheel (1) alone.
    /// let mut events = block(&[(11, 127), (1, 64)]);
    /// audio.process(&mut events);
    /// assert_eq!(set.value(gain), 1.0);
    /// assert_eq!(events.as_slice().len(), 1);
    ///
    /// // Once the pedal is unmapped, the plugin reads it again.
    /// learn.unmap(gain);
    /// let mut events = block(&[(11, 0)]);
    /// audio.process(&mut events);
    /// assert_eq!(events.as_slice().len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub exclusive: bool,
    /// The controllers that the user may replace with others ([`Remap`]). None
    /// by default.
    ///
    /// A plugin on `hapto-host` leaves this empty and names them in
    /// `Plugin::REMAPS`. `Parts::midi_learn` panics otherwise.
    pub remaps: Vec<Remap>,
    /// Whether the host hears what a learned controller writes to a
    /// parameter, so that it shows the value and can record it as
    /// automation. Off by default, because most hosts map MIDI to parameters
    /// themselves, and the plugin's edits would compete with theirs. Leave it
    /// off when the controller's MIDI is recorded too, because on playback the
    /// recorded MIDI and the automation lane would both drive the parameter.
    /// [`Learn::set_tell_host`] changes it later.
    ///
    /// While it's on, each burst of a controller's movement reaches the host
    /// as one gesture: a begin, the newest value at each main-thread tick,
    /// and an end once the controller has rested for about a second. In VST3
    /// these are `beginEdit`, `performEdit` and `endEdit`. The host hears
    /// none of a burst that begins while the user holds the parameter's
    /// control, and stops hearing one once they take hold of it. The host
    /// hears only a change of the value, snapped to the parameter's steps,
    /// and undo records none of it. A parameter made at run time, which no
    /// host lists, and a target that learn writes on the UI thread are never
    /// told.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Control, Learn, Mapping, Source};
    /// use hapto_params::HostEvent;
    #[doc = include_str!("../doc/setup.rs")]
    /// let mut config = Config::default();
    /// config.tell_host = true;
    /// let (mut learn, mut audio) = Learn::new(&set, config);
    /// learn.map(gain, Mapping::new(Source::any(Control::Cc(20))))?;
    ///
    /// // The player turns controller 20, and at the next tick the host hears
    /// // a gesture begin, with the gain's new value.
    /// let mut host = set.take_host_event_drain().ok_or("the first drain")?;
    /// audio.process(&mut block(&[(20, 127)]));
    /// let mut heard = Vec::new();
    /// host.drain(|event| heard.push(event));
    /// let top = HostEvent::Value {
    ///     id: gain,
    ///     normalized: 1.0,
    /// };
    /// assert_eq!(heard, [HostEvent::Begin(gain), top]);
    /// # host.finish(|_| {});
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub tell_host: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            max_mappings: DEFAULT_MAX_MAPPINGS,
            reserved_nrpns: Vec::new(),
            reserved_ccs: Vec::new(),
            reserve_channel_mode: true,
            exclusive: false,
            remaps: Vec::new(),
            tell_host: false,
        }
    }
}

/// Why a mapping or a registration was refused. A refused call changes
/// nothing.
///
/// # Examples
///
/// ```
/// use hapto_learn::{Config, Control, Learn, LearnError, Mapping, Source};
#[doc = include_str!("../doc/setup.rs")]
/// let (mut learn, _audio) = Learn::new(&set, Config::default());
///
/// // The upgrade consumes an address byte (99), and 200 is not a
/// // controller.
/// let address = Mapping::new(Source::any(Control::Cc(99)));
/// let blocked = learn.map(gain, address);
/// assert!(matches!(blocked, Err(LearnError::Blocked(_))));
/// let out_of_range = Mapping::new(Source::any(Control::Cc(200)));
/// let bad = learn.map(gain, out_of_range);
/// assert!(matches!(bad, Err(LearnError::BadSource(_))));
/// let taken = learn.register("gain", Box::new(Fader));
/// assert_eq!(taken, Err(LearnError::KeyTaken));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum LearnError {
    /// No such target: a parameter index past this set's, a parameter made
    /// at run time by another instance, or a custom target not registered
    /// here, or a remap that isn't in [`Config::remaps`].
    ///
    /// A [`ParamId`](hapto_params::ParamId) carries no set identity, so one
    /// from another set with an index in range names this set's parameter
    /// there.
    UnknownTarget(TargetId),
    /// A parameter declared without learn
    /// ([`ParamDecl::learnable`](hapto_params::ParamDecl::learnable)).
    NotLearnable(TargetId),
    /// A number in the source is out of range for its kind.
    BadSource(Source),
    /// The source can never be bound, because it is a controller that sets
    /// or steps a parameter number, an NRPN that the plugin reserved, or a
    /// note for a remap. [`Control::Cc`](crate::Control::Cc) lists those
    /// controllers.
    Blocked(Source),
    /// The table holds [`Config::max_mappings`] mappings and the target has
    /// none to re-point.
    Full,
    /// A custom target's key is empty.
    EmptyKey,
    /// A parameter or another custom target has this key, or a remap's
    /// mapping is saved under it.
    KeyTaken,
}

impl fmt::Display for LearnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LearnError::UnknownTarget(target) => write!(f, "{target:?} is not a target here"),
            LearnError::NotLearnable(target) => write!(f, "{target:?} is declared without learn"),
            LearnError::BadSource(source) => write!(f, "{source:?} is out of range"),
            LearnError::Blocked(source) => write!(f, "{source:?} can never be bound"),
            LearnError::Full => write!(f, "the mapping table is full"),
            LearnError::EmptyKey => write!(f, "a target key must not be empty"),
            LearnError::KeyTaken => write!(f, "another target has this key"),
        }
    }
}

impl std::error::Error for LearnError {}

/// A target learn owns and writes on the UI thread.
struct Custom {
    key: String,
    target: Box<dyn Target>,
    /// What the table hands the audio thread while the target is mapped,
    /// and `None` while it is not: a fresh one at each mapping, a re-point
    /// included, so no value an old source staged lands.
    staging: Option<Arc<Staging>>,
    /// Poll ticks since the open burst's last value; `None` with no burst
    /// open.
    burst: Option<u32>,
}

impl fmt::Debug for Custom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Custom")
            .field("key", &self.key)
            .field("mapped", &self.staging.is_some())
            .field("burst", &self.burst)
            .finish_non_exhaustive()
    }
}

impl Custom {
    /// One poll tick of the target's burst, as [`Target`] describes it. An
    /// unmapped target's burst closes here if a remap took its controller, or
    /// if a panicking `end` left it open.
    fn tick(&mut self) {
        let Some(staging) = &self.staging else {
            self.close();
            return;
        };
        if self.target.held() {
            // The user owns it: the value waits for them to let go.
            self.close();
            return;
        }
        match staging.take() {
            Some(value) => {
                if self.burst.is_none() {
                    self.target.begin();
                }
                self.burst = Some(0);
                self.target.apply(value);
            }
            None => {
                if let Some(idle) = &mut self.burst {
                    *idle += 1;
                    if *idle >= BURST_IDLE_TICKS {
                        self.close();
                    }
                }
            }
        }
    }

    /// Hands the target its last value again if that follows the
    /// `program_change`th Program Change, as [`tick`](Self::tick) hands it a
    /// new one. An unmapped target gets nothing.
    fn write_again(&mut self, last: &LastWrite, program_change: u64) {
        let Some(staging) = &self.staging else {
            return;
        };
        let mut staged = false;
        last.write_again(program_change, |value| {
            staging.stage(value);
            staged = true;
        });
        if staged {
            self.tick();
        }
    }

    /// Closes the open burst, once, whether or not the target is mapped.
    fn close(&mut self) {
        if self.burst.take().is_some() {
            self.target.end();
        }
    }
}

/// The UI thread's side of learn: the one authoritative mapping table, the
/// learn flow, and the targets it writes on the UI thread.
///
/// Call [`poll`](Self::poll) once per UI tick, and [`LearnAudio::process`]
/// once per audio block on the audio side [`Learn::new`] returned.
///
/// Every mapping change publishes a new table, which the audio thread takes
/// at its next block. A target has at most one source, and one source may
/// drive any number of targets, unless it plays a [`Remap`]. Only mapped
/// targets take a slot, so the audio thread's work follows the mappings, not
/// the targets.
///
/// # Examples
///
/// Arm a parameter, play a controller, and let the next UI tick commit it:
///
/// ```
/// use hapto_learn::{Config, Learn, Learned, Takes};
/// use hapto_params::{Kind, ParamDecl, ParamSetBuilder, Range};
/// use hapto_ump::{EventList, Midi1Message, Midi1Voice, Upgrade};
///
/// let mut builder = ParamSetBuilder::new();
/// builder.add(ParamDecl::new("gain", "Gain", Kind::continuous(0.0, 1.0, 0.0, None), 0.0))?;
/// let set = builder.build();
/// let gain = set.ids().next().expect("one parameter");
/// let (mut learn, mut audio) = Learn::new(&set, Config::default());
///
/// // One block of MIDI 1.0 control changes from (controller, value) pairs,
/// // upgraded as an exporter does.
/// let mut upgrade = Upgrade::new();
/// let mut block = |changes: &[(u8, u8)]| {
///     let mut sent = EventList::with_capacity(changes.len());
///     for &(controller, value) in changes {
///         let message = Midi1Message::ControlChange { controller, value };
///         sent.push(Midi1Voice { group: 0, channel: 0, message }.event(0));
///     }
///     let mut events = EventList::with_capacity(changes.len());
///     upgrade.block(sent.as_slice(), &mut events);
///     events
/// };
///
/// learn.arm(gain, Takes::CONTROLLER)?;
/// audio.process(&mut block(&[(7, 127)])); // Audio thread, once per block.
/// let learned = learn.poll(); // UI thread, once per tick.
/// assert!(matches!(learned, Some(Learned::Mapped { .. })));
///
/// // From now on controller 7 writes the parameter in its own block.
/// audio.process(&mut block(&[(7, 127)]));
/// assert_eq!(set.value(gain), 1.0);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug)]
pub struct Learn {
    set: Arc<ParamSet>,
    config: Config,
    mappings: BTreeMap<TargetId, Mapping>,
    customs: BTreeMap<CustomId, Custom>,
    next_custom: u64,
    /// Entries for targets not registered yet, by key, which take no slot
    /// under the ceiling.
    ///
    /// They are restored ones kept as they were saved, so a save writes them
    /// back unchanged, and the mappings of detached targets.
    held: BTreeMap<String, Section>,
    /// Each parameter made at run time that is armed or mapped. Learn lets
    /// one go at the first poll after the plugin has, so its cost is these,
    /// never how many parameters the plugin made.
    run_time: BTreeMap<RunTimeId, ParamRef>,
    /// What learn wrote last to each target that it has mapped. A target
    /// keeps its entry when it's unmapped, because a load clears every mapping
    /// and maps the targets again.
    last_writes: BTreeMap<TargetId, Arc<LastWrite>>,
    /// The count that the audio side keeps
    /// ([`LearnAudio::program_changes`]).
    program_changes: Arc<AtomicU64>,
    /// The session registration that saves the section, once attached.
    registration: Option<Registration>,
    publisher: Publisher,
    /// Moves with every table published: a mapping made, changed or gone.
    revision: u64,
    arm: Arm,
    /// What [`set_shared`](Self::set_shared) last set, which each table
    /// published carries.
    shared: SharedControllers,
}

impl Learn {
    /// Creates learn for the parameters of `set`, and the audio side it
    /// publishes to. The [`Learn`] example makes both.
    ///
    /// Thread: any but audio.
    ///
    /// # Panics
    ///
    /// When two of [`Config::remaps`] have one key or one controller.
    pub fn new(set: &Arc<ParamSet>, config: Config) -> (Learn, LearnAudio) {
        remaps::check(&config.remaps);
        let (publisher, reader) = snapshot();
        let slots = Arc::new(Slots::default());
        let program_changes = Arc::default();
        let audio = LearnAudio::new(
            set.audio(),
            reader,
            Stager::new(Arc::clone(&slots), policy(&config)),
            Arc::clone(&program_changes),
            config.exclusive,
        );
        let learn = Learn {
            set: Arc::clone(set),
            config,
            mappings: BTreeMap::new(),
            customs: BTreeMap::new(),
            next_custom: 0,
            held: BTreeMap::new(),
            run_time: BTreeMap::new(),
            last_writes: BTreeMap::new(),
            program_changes,
            registration: None,
            publisher,
            revision: 0,
            arm: Arm::new(slots),
            shared: SharedControllers::new(),
        };
        (learn, audio)
    }

    /// Returns its policy: the one it was made with, and the relay as
    /// [`set_tell_host`](Self::set_tell_host) last set it.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// Turns on or off whether the host hears what a learned controller
    /// writes to a parameter, as [`Config::tell_host`] says, from the next
    /// block on, so a plugin can offer the choice in a menu. A burst that the
    /// host hears already ends as usual.
    ///
    /// Thread: any but audio.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Learn};
    #[doc = include_str!("../doc/setup.rs")]
    /// let (mut learn, _audio) = Learn::new(&set, Config::default());
    /// learn.set_tell_host(true);
    /// assert!(learn.config().tell_host);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_tell_host(&mut self, on: bool) {
        if self.config.tell_host != on {
            self.config.tell_host = on;
            self.publish();
        }
    }

    /// Shares `shared` with the plugin from the next block on, in place of
    /// what was shared before.
    ///
    /// [`SharedControllers`] says what sharing does, and nothing is shared
    /// until this is called. A list that differs from the one held is
    /// published at once with a new table, and an equal one changes nothing,
    /// so a caller may set it at each tick. Under `hapto-host`'s exporters,
    /// the engine sets it at creation and at each tick from
    /// `Plugin::shared_controllers`, so a plugin there names the controllers
    /// in that method, and a list that it sets here lasts until the next
    /// tick.
    ///
    /// Thread: any but audio.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Control, Learn, Mapping, Remap, SharedControllers, Source};
    /// use hapto_midi::{Channel, Group};
    #[doc = include_str!("../doc/setup.rs")]
    /// const SUSTAIN: Remap = Remap::new("sustain", 64);
    ///
    /// let mut config = Config::default();
    /// config.remaps = vec![SUSTAIN];
    /// let (mut learn, mut audio) = Learn::new(&set, config);
    /// learn.map(SUSTAIN, Mapping::new(Source::any(Control::Cc(4))))?;
    ///
    /// // Controller 64 plays nothing once controller 4 plays the pedal.
    /// let mut events = block(&[(64, 127)]);
    /// audio.process(&mut events);
    /// assert!(events.as_slice().is_empty());
    ///
    /// // Shared on channel 1, it plays the pedal there beside controller 4.
    /// let mut shared = SharedControllers::new();
    /// shared.share(Group::FIRST, Channel::FIRST, [64]);
    /// learn.set_shared(&shared);
    /// assert_eq!(learn.shared(), &shared);
    /// let mut events = block(&[(64, 127)]);
    /// audio.process(&mut events);
    /// assert_eq!(events.as_slice().len(), 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn set_shared(&mut self, shared: &SharedControllers) {
        if self.shared != *shared {
            self.shared.clone_from(shared);
            self.publish();
        }
    }

    /// Returns the controllers that learn shares with the plugin, as
    /// [`set_shared`](Self::set_shared) last set them.
    pub fn shared(&self) -> &SharedControllers {
        &self.shared
    }

    /// Replaces the audio side with a fresh one, for a new activation.
    ///
    /// A VST3 host reactivates at every sample-rate or block-size change, and
    /// each activation needs its own [`LearnAudio`]. The new one reads the
    /// current mappings from its first block. The previous one keeps the
    /// table it last read, sees no later change, and is dropped off the audio
    /// thread like any other.
    ///
    /// Thread: any but audio.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Control, Mapping, Source};
    #[doc = include_str!("../doc/setup.rs")]
    /// # use hapto_learn::Config;
    /// # use hapto_learn::Learn;
    /// # let (mut learn, mut audio) = Learn::new(&set, Config::default());
    /// learn.map(gain, Mapping::new(Source::any(Control::Cc(7))))?;
    ///
    /// // The host reactivates the plugin: the new activation gets its own
    /// // audio side, which starts from the mappings made so far.
    /// let mut reactivated = learn.replace_audio();
    /// reactivated.process(&mut block(&[(7, 127)])); // controller 7 moves
    /// assert_eq!(set.value(gain), 1.0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn replace_audio(&mut self) -> LearnAudio {
        let (publisher, reader) = snapshot();
        self.publisher = publisher;
        self.publish();
        let stager = Stager::new(Arc::clone(self.arm.slots()), policy(&self.config));
        let program_changes = Arc::clone(&self.program_changes);
        let exclusive = self.config.exclusive;
        LearnAudio::new(self.set.audio(), reader, stager, program_changes, exclusive)
    }

    /// Registers a target learn writes on the UI thread, under `key`, its
    /// identity in the saved mappings. Learn owns it from now on.
    ///
    /// The target starts unmapped, unless a restore or a detach held an entry
    /// for `key`. That entry lands now under the checks a restore makes, or
    /// drops if they refuse it, or if the user has since taught its controller
    /// to a [`Remap`]. [`Target`] shows a target and how learn writes it.
    ///
    /// # Errors
    ///
    /// Returns [`LearnError::EmptyKey`] for an empty key, and
    /// [`LearnError::KeyTaken`] for one that another target has.
    pub fn register(&mut self, key: &str, target: Box<dyn Target>) -> Result<CustomId, LearnError> {
        if key.is_empty() {
            return Err(LearnError::EmptyKey);
        }
        if self.target_for(key).is_some() {
            return Err(LearnError::KeyTaken);
        }
        let id = CustomId(self.next_custom);
        self.next_custom += 1;
        self.customs.insert(
            id,
            Custom {
                key: key.to_owned(),
                target,
                staging: None,
                burst: None,
            },
        );
        if let Some(entry) = self.held.remove(key) {
            let target = TargetId::Custom(id);
            if let Some((_, mapping)) = decode(&entry)
                && self.check(target, &mapping).is_ok()
                // A remap's mapping is newer than an entry that learn held.
                && self.clashing(target, mapping.source).is_empty()
            {
                self.insert(target, mapping);
                self.publish();
            }
            self.saved_changed();
        }
        Ok(id)
    }

    /// Detaches a registered target and returns whether it was registered.
    /// Detaching ends an arm on the target, closes its open burst once, and
    /// drops it.
    ///
    /// Its mapping, if it has one, is held under its key, as a restore holds
    /// an entry for a target not registered yet, and lands when the key
    /// [registers](Self::register) again. To drop a target and its mapping
    /// for good, [`unmap`](Self::unmap) it first. A block already in flight
    /// can still stage a value for it, which nothing reads.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Control, Learn, Mapping, Source};
    #[doc = include_str!("../doc/setup.rs")]
    /// let (mut learn, _audio) = Learn::new(&set, Config::default());
    /// let fader = learn.register("fader", Box::new(Fader))?;
    /// learn.map(fader, Mapping::new(Source::any(Control::Cc(7))))?;
    ///
    /// // The mapping is held under the key, ready for the next fader.
    /// assert!(learn.detach(fader));
    /// assert!(learn.mapping(fader).is_none());
    /// assert!(!learn.detach(fader), "already gone");
    /// let again = learn.register("fader", Box::new(Fader))?;
    /// assert!(learn.mapping(again).is_some());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn detach(&mut self, id: CustomId) -> bool {
        let Some(mut custom) = self.customs.remove(&id) else {
            return false;
        };
        let target = TargetId::Custom(id);
        self.last_writes.remove(&target);
        // Mapped or not, an arm on it ends.
        self.edited(target);
        // The table is settled before the target's own code runs, so a
        // panicking `end` leaves no mapping whose target is gone. What a
        // save writes is unchanged, since the held entry is the same
        // encoding, so the session needs no new capture.
        if let Some(mapping) = self.mappings.remove(&target) {
            self.held
                .insert(custom.key.clone(), encode(&custom.key, &mapping));
            self.publish();
        }
        custom.close();
        true
    }

    /// Arms `target`: the next legal message the audio thread sees becomes its
    /// mapping at a later [`poll`](Self::poll).
    ///
    /// The last arm wins, and nothing staged before it counts. Capture
    /// refuses a kind the arm does not take, a reserved controller or NRPN,
    /// and a channel mode message unless the [`Config`] allows it. A refused
    /// message leaves the target armed and never hides an earlier legal one.
    ///
    /// A [`Remap`] takes controllers alone, whatever `takes` says, and any
    /// remap's own controller even where it's reserved.
    ///
    /// # Errors
    ///
    /// Returns [`LearnError::UnknownTarget`] when `target` is not a target
    /// here, a parameter made at run time by another instance included, and
    /// [`LearnError::NotLearnable`] for a parameter declared without learn.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Learn, Takes};
    #[doc = include_str!("../doc/setup.rs")]
    /// let (mut learn, _audio) = Learn::new(&set, Config::default());
    /// let fader = learn.register("fader", Box::new(Fader))?;
    ///
    /// learn.arm(gain, Takes::CONTROLLER)?;
    /// assert_eq!(learn.armed(), Some((gain.into(), Takes::CONTROLLER)));
    ///
    /// // The last arm wins.
    /// learn.arm(fader, Takes::NOTE)?;
    /// assert_eq!(learn.armed(), Some((fader.into(), Takes::NOTE)));
    ///
    /// // Cancelling leaves the mappings alone and says whether one was armed.
    /// assert!(learn.cancel());
    /// assert!(!learn.cancel());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn arm(&mut self, target: impl ToTarget, takes: Takes) -> Result<(), LearnError> {
        let target = self.take_in(&target);
        self.takes(target)?;
        let takes = match target {
            TargetId::Remap(_) => Takes::CONTROLLER,
            _ => takes,
        };
        self.arm.arm(target, takes);
        Ok(())
    }

    /// Cancels the arm, leaving the mappings alone. Returns whether one was
    /// armed, as the [`arm`](Self::arm) example shows.
    pub fn cancel(&mut self) -> bool {
        self.arm.disarm()
    }

    /// Returns the armed target and what it takes, or `None` with no arm.
    pub fn armed(&self) -> Option<(TargetId, Takes)> {
        self.arm.armed()
    }

    /// Runs one UI tick of learn: call it once per tick.
    ///
    /// First it lets go of each parameter made at run time that the plugin
    /// holds no longer, unmapping it and ending its arm, so a capture for one
    /// commits nothing.
    ///
    /// Next it commits the capture the audio thread staged for the current
    /// arm, once it has settled, and the arm is over; the [`Learned`] it
    /// returns says how that went.
    ///
    /// A capture settles at once, except half of a 14-bit pair, which waits for
    /// the other half. The wait ends at a poll that finds the half unchanged
    /// since an earlier poll, once a whole audio block after the one that
    /// brought the half has ended, so it lasts at least a UI tick and a block.
    /// A half waits while the host runs no blocks, since its other half arrives
    /// in one.
    ///
    /// - An NRPN high byte waits for its low byte, which upgrades it to 14-bit.
    ///   The high byte is learned as coarse when the wait ends, or at once
    ///   when a second high byte arrives without a low one.
    /// - A MIDI 1.0 controller 32 to 63 is the low byte of a 14-bit pair.
    ///   Right after its high byte, with no other capture between, it learns
    ///   the high byte. Otherwise it waits in the same way, and its high byte
    ///   wins if that comes before the wait ends. If not, the low byte is
    ///   learned as itself.
    ///
    /// Open: MIDI 1.0 lets a 14-bit sender send only the low byte for a fine
    /// move, and a slow turn of such a knob is learned as its low byte.
    /// Controllers 32 to 63 also serve as plain 7-bit controllers, so capture
    /// cannot tell which it sees and does not guess.
    ///
    /// Then it writes each mapped [`Target`] the newest value the audio
    /// thread staged for it, one gesture per burst.
    ///
    /// Thread: UI.
    ///
    /// # Examples
    ///
    /// The [`Learn`] example shows an arm committed at the next poll, and the
    /// [`Target`] example a registered target written one burst at a time.
    /// Half of a pair waits:
    ///
    /// ```
    /// use hapto_learn::{Config, Control, Learn, Learned, Takes};
    #[doc = include_str!("../doc/setup.rs")]
    /// let (mut learn, mut audio) = Learn::new(&set, Config::default());
    /// learn.arm(gain, Takes::CONTROLLER)?;
    ///
    /// // An exporter runs one upgrade over every block, before learn: it
    /// // keeps the address and the high byte for a low byte that comes later.
    /// let mut upgrade = Upgrade::new();
    /// let mut upgraded = |changes: &[(u8, u8)]| {
    ///     let mut events = EventList::with_capacity(changes.len());
    ///     for &(controller, value) in changes {
    ///         let message = Midi1Message::ControlChange { controller, value };
    ///         upgrade.event(&Midi1Voice { group: 0, channel: 0, message }.event(0), &mut events);
    ///     }
    ///     events
    /// };
    ///
    /// // NRPN 300's address (controllers 99 and 98), then its high byte (6).
    /// audio.process(&mut upgraded(&[(99, 2), (98, 44), (6, 64)]));
    /// assert!(learn.poll().is_none(), "the high byte waits for its low byte");
    /// assert!(learn.poll().is_none(), "no block ran since the last poll");
    ///
    /// // The low byte (38) comes in the next block: a 14-bit mapping.
    /// audio.process(&mut upgraded(&[(38, 5)]));
    /// match learn.poll() {
    ///     Some(Learned::Mapped { mapping, .. }) => {
    ///         assert_eq!(mapping.source.control, Control::Nrpn(300));
    ///         assert!(!mapping.coarse);
    ///     }
    ///     other => panic!("expected a mapping, got {other:?}"),
    /// }
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn poll(&mut self) -> Option<Learned> {
        // Before the commit, which would map one the plugin let go of and
        // report a mapping this poll then removes.
        self.let_go();
        let learned = self.commit();
        self.customs.values_mut().for_each(Custom::tick);
        learned
    }

    /// Writes again the value that a controller gave each target after the
    /// `program_change`th Program Change that learn read
    /// ([`LearnAudio::program_changes`]), for a caller whose Program Change
    /// has just loaded a preset over those values. So the later message wins.
    ///
    /// Each target is written as the block wrote it. A target that learn
    /// writes on the UI thread is written now, not at the next
    /// [`poll`](Self::poll), unless the user holds it. A parameter is left
    /// alone if [`forget_replaced`](Self::forget_replaced) found a newer
    /// write, or if the host's automation has written it since the load.
    ///
    /// Call it after the preset's sections have applied, because one of them
    /// may be the state behind a target of learn's, and before anything else
    /// that may write a target.
    ///
    /// Thread: UI.
    #[doc(hidden)]
    pub fn write_again_after(&mut self, program_change: u64) {
        let params = self.set.audio();
        for (&target, last) in &self.last_writes {
            match target {
                TargetId::Param(id) => last.write_again(program_change, |value| {
                    // The host's writes alone are newer. The user can't edit
                    // between, on this thread, and what the plugin wrote may
                    // be from the preset's sections.
                    if params.read(id).origin == Origin::Host {
                        return;
                    }
                    if self.config.tell_host {
                        params.learned_edit(id, value);
                    } else {
                        params.learned_write(id, value);
                    }
                }),
                TargetId::RunTime(id) => {
                    // The host can't automate it.
                    if let Some(param) = self.run_time.get(&id) {
                        last.write_again(program_change, |value| {
                            param.learned_write(value);
                        });
                    }
                }
                TargetId::Custom(id) => {
                    if let Some(custom) = self.customs.get_mut(&id) {
                        custom.write_again(last, program_change);
                    }
                }
                // The plugin reads its controller in the block, so learn
                // writes nothing for it.
                TargetId::Remap(_) => {}
            }
        }
    }

    /// Forgets the last value that a controller gave each parameter that
    /// something else has written since, such as the user, the host's
    /// automation or another load, so
    /// [`write_again_after`](Self::write_again_after) doesn't bring an older
    /// value back. Call it just before a Program Change's preset loads,
    /// because the load hides who wrote last.
    ///
    /// Learn can't tell who wrote a target of the plugin's own last. Such a
    /// target takes a controller's value at the poll in any case, after what
    /// the user did since the block.
    ///
    /// Thread: UI.
    #[doc(hidden)]
    pub fn forget_replaced(&mut self) {
        // The same value from another writer is as good as the controller's.
        // Learn itself writes nothing over it while it tells the host.
        let replaced = |decl: &ParamDecl, reading: Reading<f32>, value| {
            reading.origin != Origin::Learn && decl.learned_value(value) != Some(reading.value)
        };
        for (target, last) in &self.last_writes {
            match target {
                TargetId::Param(id) => {
                    last.forget_if(|value| replaced(self.set.decl(*id), self.set.read(*id), value));
                }
                TargetId::RunTime(id) => {
                    if let Some(param) = self.run_time.get(id) {
                        last.forget_if(|value| replaced(param.decl(), param.read(), value));
                    }
                }
                TargetId::Custom(_) | TargetId::Remap(_) => {}
            }
        }
    }

    /// The target `target` names, keeping a parameter made at run time it
    /// hands over, so the table can route to its store. One another instance
    /// made is not kept, so learn does not know it.
    fn take_in(&mut self, target: &impl ToTarget) -> TargetId {
        let (id, param) = target.to_target();
        if let (TargetId::RunTime(run_time), Some(param)) = (id, param)
            && param.made_by(&self.set)
        {
            self.run_time.entry(run_time).or_insert(param);
        }
        id
    }

    /// Lets go of each parameter made at run time that the plugin no longer
    /// holds, unmapping it and ending its arm, and of each that is neither
    /// armed nor mapped. Publishes once, when it unmapped any.
    fn let_go(&mut self) {
        let armed = self.arm.armed().map(|(target, _)| target);
        let gone: Vec<RunTimeId> = self
            .run_time
            .iter()
            .filter(|&(&id, param)| {
                let target = TargetId::RunTime(id);
                !param.held() || (armed != Some(target) && !self.mappings.contains_key(&target))
            })
            .map(|(&id, _)| id)
            .collect();
        let mut unmapped = false;
        for id in gone {
            let target = TargetId::RunTime(id);
            if armed == Some(target) {
                self.arm.disarm();
            }
            unmapped |= self.mappings.remove(&target).is_some();
            self.run_time.remove(&id);
            self.last_writes.remove(&target);
        }
        if unmapped {
            // The tables published before still route to the stores let go
            // here, until later publishes replace them, on this thread.
            self.publish();
        }
    }

    fn commit(&mut self) -> Option<Learned> {
        let (target, mut mapping) = self.arm.capture()?;
        // A remap that was reversed stays so on another controller.
        if let (TargetId::Remap(_), Some(now)) = (target, self.mappings.get(&target)) {
            mapping.curve = now.curve;
        }
        let mapped = self.map(target, mapping);
        // `map` leaves a target that it refuses armed.
        self.arm.disarm();
        Some(match mapped {
            Ok(_) => Learned::Mapped { target, mapping },
            Err(error) => Learned::Refused { target, error },
        })
    }

    /// Maps `target`, replacing its mapping if it has one, and publishes.
    ///
    /// A controller that the user taught to a [`Remap`] does nothing else. So
    /// mapping a remap unmaps every other target that its controller drives,
    /// and mapping any other target unmaps a remap that its controller plays.
    /// A remap's own controller may drive other targets too, unless
    /// [`Config::exclusive`] is on.
    ///
    /// Returns the mapping it replaced. A source that capture refuses, such
    /// as a reserved controller, is accepted here: naming it is intent.
    /// Mapping the armed target cancels the arm, so a later message cannot
    /// overwrite the change. A UI-tier target newly mapped starts with
    /// nothing staged.
    ///
    /// # Errors
    ///
    /// Returns a [`LearnError`] when the target is unknown, the source is out
    /// of range or can never be bound, or the table is full; nothing changes.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Control, Mapping, Source};
    #[doc = include_str!("../doc/setup.rs")]
    /// # use hapto_learn::Config;
    /// # use hapto_learn::Learn;
    /// # let (mut learn, mut audio) = Learn::new(&set, Config::default());
    /// let source = Source::any(Control::Cc(7));
    /// assert_eq!(learn.map(gain, Mapping::new(source))?, None);
    ///
    /// // Mapping the same target again replaces the first and hands it back.
    /// let other = Mapping::new(Source::any(Control::Cc(11)));
    /// let replaced = learn.map(gain, other)?;
    /// assert_eq!(replaced, Some(Mapping::new(source)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn map(
        &mut self,
        target: impl ToTarget,
        mapping: Mapping,
    ) -> Result<Option<Mapping>, LearnError> {
        let target = self.take_in(&target);
        self.check(target, &mapping)?;
        let replaced = self.insert(target, mapping);
        self.publish();
        // After the publish, because `LearnAudio::process` reads the arm and
        // then the mappings.
        self.edited(target);
        self.saved_changed();
        Ok(replaced)
    }

    /// Puts `mapping` in the table, unchecked and unpublished, and unmaps each
    /// target that it takes its controller from.
    fn insert(&mut self, target: TargetId, mapping: Mapping) -> Option<Mapping> {
        if let TargetId::Custom(id) = target
            && let Some(custom) = self.customs.get_mut(&id)
        {
            custom.staging = Some(Arc::new(Staging::default()));
        }
        if !matches!(target, TargetId::Remap(_)) {
            self.last_writes.entry(target).or_default();
        }
        self.take_from_others(target, mapping.source);
        self.mappings.insert(target, mapping)
    }

    /// Removes `target`'s mapping and publishes. Returns it, if there was one;
    /// with none, nothing is published.
    ///
    /// Unmapping the armed target cancels the arm. A UI-tier target's open
    /// burst closes, once, and the poll never writes it again.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Control, Learn, Mapping, Source};
    #[doc = include_str!("../doc/setup.rs")]
    /// let (mut learn, _audio) = Learn::new(&set, Config::default());
    /// let mapping = Mapping::new(Source::any(Control::Cc(7)));
    /// learn.map(gain, mapping)?;
    ///
    /// assert_eq!(learn.unmap(gain), Some(mapping));
    /// assert_eq!(learn.unmap(gain), None); // nothing left to remove
    /// assert!(learn.is_empty());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn unmap(&mut self, target: impl ToTarget) -> Option<Mapping> {
        let target = target.to_target().0;
        self.edited(target);
        let removed = self.mappings.remove(&target)?;
        // The poll never writes the target again.
        if let Some(custom) = self.custom(target) {
            custom.staging = None;
        }
        self.publish();
        self.saved_changed();
        // Last, so a panicking `end` finds the table published.
        if let Some(custom) = self.custom(target) {
            custom.close();
        }
        Some(removed)
    }

    /// The registered custom target `target` names, if it names one.
    fn custom(&mut self, target: TargetId) -> Option<&mut Custom> {
        match target {
            TargetId::Custom(id) => self.customs.get_mut(&id),
            TargetId::Param(_) | TargetId::RunTime(_) | TargetId::Remap(_) => None,
        }
    }

    /// Returns the key `target` saves under: a parameter's key, the key a
    /// custom target registered with, or a remap's, which a project saves with
    /// `remap/` before it. `None` for a target not known here.
    ///
    /// A parameter made at run time is known while it is armed or mapped,
    /// and its key is its declaration's, which the plugin's owners share.
    pub fn key(&self, target: impl ToTarget) -> Option<&str> {
        match target.to_target().0 {
            TargetId::Param(id) => (id.index() < self.set.len()).then(|| self.set.decl(id).key),
            TargetId::Custom(id) => self.customs.get(&id).map(|custom| custom.key.as_str()),
            TargetId::RunTime(id) => self.run_time.get(&id).map(|param| param.decl().key),
            TargetId::Remap(remap) => self.config.remaps.contains(&remap).then(|| remap.key()),
        }
    }

    /// Cancels the arm when `target` is armed.
    fn edited(&mut self, target: TargetId) {
        if self.arm.armed().is_some_and(|(armed, _)| armed == target) {
            self.arm.disarm();
        }
    }

    /// Returns `target`'s mapping, or `None` while it is unmapped.
    pub fn mapping(&self, target: impl ToTarget) -> Option<&Mapping> {
        self.mappings.get(&target.to_target().0)
    }

    /// Returns every mapping: parameters in declaration order, then custom
    /// targets in registration order, then parameters made at run time in
    /// the order they were made, then remaps in the order of their keys.
    pub fn mappings(&self) -> impl ExactSizeIterator<Item = (TargetId, &Mapping)> {
        self.mappings
            .iter()
            .map(|(&target, mapping)| (target, mapping))
    }

    /// Returns each parameter made at run time that is mapped, with its
    /// mapping, in the order they were made.
    #[doc(hidden)]
    pub fn run_time_mappings(&self) -> impl Iterator<Item = (&ParamRef, &Mapping)> {
        self.run_time.iter().filter_map(|(&id, param)| {
            let mapping = self.mappings.get(&TargetId::RunTime(id))?;
            Some((param, mapping))
        })
    }

    /// Returns how many targets are mapped.
    pub fn len(&self) -> usize {
        self.mappings.len()
    }

    /// Returns whether no target is mapped.
    pub fn is_empty(&self) -> bool {
        self.mappings.is_empty()
    }

    /// Checks that learn takes `target`: a declared parameter or one made at
    /// run time that learn holds, either of them learnable, a registered
    /// target, or one of the config's remaps.
    fn takes(&self, target: TargetId) -> Result<(), LearnError> {
        let learnable = match target {
            TargetId::Param(id) => {
                (id.index() < self.set.len()).then(|| self.set.decl(id).learnable)
            }
            TargetId::Custom(id) => self.customs.contains_key(&id).then_some(true),
            TargetId::RunTime(id) => self.run_time.get(&id).map(|param| param.decl().learnable),
            TargetId::Remap(remap) => self.config.remaps.contains(&remap).then_some(true),
        };
        match learnable {
            Some(true) => Ok(()),
            Some(false) => Err(LearnError::NotLearnable(target)),
            None => Err(LearnError::UnknownTarget(target)),
        }
    }

    /// Returns whether [`arm`](Self::arm) and [`map`](Self::map) take
    /// `target`. They take a parameter that learn can drive
    /// ([`ParamDecl::learnable`](hapto_params::ParamDecl::learnable)), a
    /// registered target and a remap of [`Config::remaps`], but not a
    /// parameter that another instance made at run time.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_learn::{Config, Learn};
    #[doc = include_str!("../doc/setup.rs")]
    /// let (learn, _audio) = Learn::new(&set, Config::default());
    /// assert!(learn.is_target(gain));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn is_target(&self, target: impl ToTarget) -> bool {
        match target.to_target() {
            (TargetId::RunTime(_), Some(param)) => {
                param.made_by(&self.set) && param.decl().learnable
            }
            (target, _) => self.takes(target).is_ok(),
        }
    }

    /// The target registered or declared under `key`.
    fn target_for(&self, key: &str) -> Option<TargetId> {
        if let Some(id) = self.set.id(key) {
            return Some(TargetId::Param(id));
        }
        let remap = key.strip_prefix(saved::REMAP).and_then(|key| {
            let mut remaps = self.config.remaps.iter();
            remaps.find(|remap| remap.key() == key)
        });
        if let Some(&remap) = remap {
            return Some(TargetId::Remap(remap));
        }
        self.customs
            .iter()
            .find(|(_, custom)| custom.key == key)
            .map(|(&id, _)| TargetId::Custom(id))
    }

    fn check(&self, target: TargetId, mapping: &Mapping) -> Result<(), LearnError> {
        self.takes(target)?;
        let source = mapping.source;
        if !source.is_valid() {
            return Err(LearnError::BadSource(source));
        }
        let reserved = self
            .config
            .reserved_nrpns
            .iter()
            .any(|r| r.overlaps(&source));
        let is_note = matches!(source.control, Control::Note(_));
        let is_remap = matches!(target, TargetId::Remap(_));
        if source.control.never_binds() || reserved || (is_note && is_remap) {
            return Err(LearnError::Blocked(source));
        }
        let full = self.mappings.len() >= self.config.max_mappings;
        // A mapping that takes another's controller takes its place as well.
        if full && !self.mappings.contains_key(&target) && self.clashing(target, source).is_empty()
        {
            return Err(LearnError::Full);
        }
        Ok(())
    }

    /// Returns a number that moves with every table published: whenever a
    /// mapping is made, changed or removed, and at times when none is.
    #[doc(hidden)]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn publish(&mut self) {
        self.revision += 1;
        let (customs, last_writes) = (&self.customs, &self.last_writes);
        let routes = self.mappings.iter().filter_map(|(target, mapping)| {
            let route = match target {
                TargetId::Param(id) if self.config.tell_host => Route::Told(*id),
                // It takes no value. The fates hold what plays it.
                TargetId::Remap(_) => return None,
                TargetId::Param(id) => Route::Param(*id),
                TargetId::RunTime(id) => Route::RunTime(
                    self.run_time
                        .get(id)
                        .cloned()
                        .expect("a mapped parameter made at run time is kept until unmapped"),
                ),
                TargetId::Custom(id) => {
                    let staging = customs.get(id).and_then(|custom| custom.staging.as_ref());
                    Route::Staged(Arc::clone(
                        staging.expect("a mapped custom target is registered, with its staging"),
                    ))
                }
            };
            let last = last_writes.get(target);
            let last = Arc::clone(last.expect("a mapped target has an entry"));
            Some((route, last, mapping))
        });
        let mappings = self
            .mappings
            .iter()
            .map(|(&target, mapping)| (target, mapping));
        let table = Table::new(routes, Fates::new(mappings), self.shared.clone());
        self.publisher.publish(table);
    }
}

/// What capture refuses, from the config.
fn policy(config: &Config) -> Policy {
    Policy {
        channel_mode: config.reserve_channel_mode,
        ccs: config.reserved_ccs.clone(),
        nrpns: config.reserved_nrpns.clone(),
        remaps: config.remaps.iter().map(Remap::controller).collect(),
    }
}

impl Drop for Learn {
    /// Closes every open burst.
    fn drop(&mut self) {
        for custom in self.customs.values_mut() {
            custom.close();
        }
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use hapto_params::{Declarer, FloatDecl, ParamSet};

    use super::*;

    struct Nothing;

    impl Target for Nothing {
        fn begin(&mut self) {}
        fn apply(&mut self, _: f64) {}
        fn end(&mut self) {}
    }

    /// A plugin may make and drop targets as long as it runs.
    #[test]
    fn learn_keeps_no_last_value_of_a_target_that_is_gone() {
        let set = ParamSet::from_decls([]).expect("valid");
        let (mut learn, _audio) = Learn::new(&set, Config::default());
        let mapping = |controller| Mapping::new(Source::any(Control::Cc(controller)));

        let custom = learn.register("zoom", Box::new(Nothing)).expect("free");
        learn.map(custom, mapping(20)).expect("legal");
        let decl = FloatDecl::new("drive", "Drive", 0.0..=1.0, 0.5);
        let (drive, _) = Declarer::run_time_one(&set, Box::new(|_| None), decl);
        learn.map(&drive, mapping(21)).expect("legal");
        assert_eq!(learn.last_writes.len(), 2);

        assert!(learn.detach(custom));
        drop(drive);
        assert!(learn.poll().is_none());
        assert_eq!(learn.last_writes.len(), 0);
    }
}
