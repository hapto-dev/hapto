//! The traits a plugin implements once for every format: [`Plugin`] on the
//! main thread, and the [`Processor`] it builds for the audio thread.

use std::error::Error;

use hapto_ci::{Muid, Offer, ProfileChange};
use hapto_learn::{Remap, SharedControllers};
use hapto_midi::{Articulations, Channel, Group};
use hapto_params::Params;
use serde_json::{Map, Value as Json};

use crate::audio::{Block, ProcessSetup, Status};
use crate::ci;
use crate::commands::Commands;
use crate::editor::{Editor, EditorParts};
use crate::info::PluginInfo;
use crate::layout::Layout;
use crate::parts::Parts;
use crate::presets::Presets;
use crate::report::MidiReport;
use crate::values::Values;

/// A plugin, written once for every format.
///
/// A plugin lives on its main thread: the exporter creates it, calls it and
/// drops it there, one call at a time. It may therefore own state that is
/// not `Send`: its [`Parts`], its undo history, an `Rc`. Which thread runs
/// what:
///
/// - **Main thread:** every method here, and the plugin's drop. It is the
///   thread that initializes a VST3 instance or calls the C interface's
///   `create`. A call that arrives on another thread is refused, except that
///   a VST3 host's activation there waits for the next tick here.
/// - **Any thread, one call at a time:** a plugin that is `Send` has no main
///   thread through the C interface. Where a method says "Thread: main",
///   each call, and the drop, may come on a different thread. Two never run
///   at once, and each sees what the one before did. Such a plugin holds
///   nothing tied to a thread, such as a thread-local, a window handle or
///   its [`Parts`]. `cabi::HaptoPlugin` states the C contract. Through VST3
///   it has a main thread, as above.
/// - **Audio thread:** only the [`Processor`]'s `process`, `reset`,
///   `profile` and `report`. The processor is built by
///   [`activate`](Self::activate) and handed back to
///   [`deactivate`](Self::deactivate), so it never drops on the audio
///   thread.
/// - **Whatever thread they arrive on:** the host's save and load calls,
///   which go through the saved state Hapto built ([`Parts::saved`]) and
///   never touch the plugin, a load's [`migrate`](Self::migrate), and the
///   parameter set's reads and writes.
///
/// A host that releases an instance on another thread, against these rules,
/// leaks it, and the plugin is never dropped. A release from one of the
/// host's callbacks inside [`idle`](Self::idle) is allowed, but leaks the
/// instance too, deactivated, since the tick is still running.
///
/// What the exporters do for every plugin, so none writes it:
///
/// - **Parts.** Hapto declares the plugin's [`Params`](Self::Params), builds
///   the parameter set, the session and the saved state over them, and hands
///   the parameters and the [`Parts`] to [`new`](Self::new). The host lists
///   that set, and saves and loads through that saved state. A declaration
///   refused fails the instance's creation, with the reason in the fault
///   report. Hapto ticks the parts before each [`idle`](Self::idle) and
///   each [`activate`](Self::activate), as [`Parts`] says.
/// - **Learn.** When the plugin turned learn on
///   ([`Parts::midi_learn`]), each activation takes a fresh audio side of
///   learn, and each block runs it over the block's MIDI before the
///   processor's first call, so learned writes are in the parameters it
///   reads. The processor holds no part of learn.
/// - **Bypass.** A parameter declared with
///   [`as_bypass`](hapto_params::BoolDecl::as_bypass) is the one the host
///   drives as bypass, and the processor implements it. A plugin that
///   declares none leaves bypass to the host. None of Hapto's exporters adds a
///   hidden parameter, though JUCE's VST3 wrapper does when the JUCE adapter
///   hosts the plugin. A plugin that takes MIDI and declares no bypass may
///   miss the note-offs its host sends while it is bypassed, because its
///   `process` does not run then, so a note held as the bypass starts can
///   sound on when it ends. An instrument so declares a bypass and goes on
///   reading its MIDI while bypassed, as the one that `cargo hapto init
///   --kind instrument` writes does. Its voices play, and the bypass clears
///   what they rendered. The JUCE adapter asks the plugin's reset as a host's
///   bypass starts.
/// - **Editor.** When the plugin hands out an [`Editor`] from
///   [`editor`](Self::editor), the VST3 exporter opens it in the window the
///   host makes, drives its size and scale, ticks it after each
///   [`idle`](Self::idle) while it is open, and closes it with the window. A
///   plugin writes no pump and no timer for it. That is on Windows, Linux and
///   macOS. On other platforms the VST3 exporter offers the host no view, and
///   the C interface shows no editor on any.
/// - **Presets.** A plugin that declares factory presets in
///   [`PRESETS`](Self::PRESETS) offers them to the host: the VST3 exporter as
///   a program list, the Audio Units exporter as factory presets. Its page
///   lists them with the user's own and loads either. A plugin without
///   presets offers the host none to choose. The C interface offers none yet.
/// - **Samples.** 32-bit float only: an exporter refuses a host that asks
///   for 64-bit processing.
/// - **Denormals.** An exporter flushes denormals to zero around every
///   [`Processor::process`] call and restores the host's setting after it.
/// - **Host events.** The exporter takes the parameter set's
///   [`take_host_event_drain`](hapto_params::ParamSet::take_host_event_drain)
///   drain and tells the host of every edit; a plugin never takes it.
/// - **Panics.** A panic never unwinds into the host. An exporter catches
///   it at the entry point and answers the host with an error, and a
///   processor that panicked plays silence until the next activation. This
///   needs `panic = "unwind"`, the default.
///
/// # Examples
///
/// A plugin with one parameter, a gain its processor applies:
///
/// ```
/// use hapto_host::layout::{Stereo, Width};
/// use hapto_host::{
///     Audio, AuCodes, Block, Category, EventList, Midi, MidiOut, Parts, Plugin, PluginInfo,
///     ProcessSetup, Processor, Status, db_to_gain,
/// };
/// use hapto_params::{Declarer, Float, FloatDecl, Params};
///
/// /// The parameters: declared here, and handed back to the plugin.
/// #[derive(Clone)]
/// struct GainParams {
///     gain: Float,
/// }
///
/// impl Params for GainParams {
///     fn declare(p: &mut Declarer) -> Self {
///         GainParams {
///             gain: p.add(FloatDecl::new("gain", "Gain", -24.0..=24.0, 0.0).with_unit("dB")),
///         }
///     }
/// }
///
/// /// The audio-thread half: it reads the gain through its own clone.
/// struct Level(GainParams);
///
/// impl Processor for Level {
///     type Layout = Stereo;
///
///     fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
///         block.audio.apply_gain(db_to_gain(self.0.gain.get()));
///         Status::Continue
///     }
/// }
///
/// /// The main-thread half. It keeps no parts, so it is `Send`.
/// struct Gain {
///     params: GainParams,
/// }
///
/// impl Plugin for Gain {
///     const INFO: PluginInfo = PluginInfo {
///         name: "Gain",
///         vendor: "Example",
///         url: "",
///         email: "",
///         description: "",
///         version: "0.1.0",
///         id: "dev.example.gain",
///         vst3_class_id: [0; 16],
///         au_codes: AuCodes { subtype: *b"gain", manufacturer: *b"Exmp" },
///         category: Category::Effect,
///         features: &[],
///         layouts: &[],
///         midi_input: false,
///         midi_output: false,
///         midi_groups: 1,
///         note_controllers: &[],
///         registered_controllers: &[],
///     };
///     type Params = GainParams;
///     type Processor = Level;
///
///     fn new(params: GainParams, _parts: Parts) -> Self {
///         Gain { params }
///     }
///
///     fn activate(&mut self, _setup: &ProcessSetup) -> Level {
///         Level(self.params.clone())
///     }
/// }
///
/// // What an exporter does, here with no host.
/// let (params, parts) = Parts::for_plugin::<Gain>()?;
/// let mut plugin = Gain::new(params, parts);
/// let setup = ProcessSetup::new(48_000.0, 64, Width::STEREO);
/// let mut processor = plugin.activate(&setup);
///
/// let (mut left, mut right) = ([0.5_f32; 64], [0.5_f32; 64]);
/// let mut channels = [&mut left[..], &mut right[..]];
/// // A block with no MIDI in, and room for none out.
/// let mut out = EventList::with_capacity(0);
/// let block = Block::new(Audio::new(&mut channels, 64), Midi::default(), MidiOut::new(&mut out));
/// assert_eq!(processor.process(block), Status::Continue);
/// assert_eq!(left[0], 0.5, "0 dB");
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
pub trait Plugin: Sized + 'static {
    /// The facts a host reads before it creates an instance.
    const INFO: PluginInfo;

    /// The parameters a host is shown: a struct that declares each one in
    /// [`Params::declare`], in the order hosts list them within their group.
    /// `()` declares none.
    ///
    /// Hosts identify a parameter by a hash of its key, so the order may
    /// change between versions.
    type Params: Params;

    /// The version of the plugin's own saved-state schema, which a saved
    /// block carries apart from Hapto's.
    ///
    /// It stays 0, the default, until a block of the old shape would load
    /// wrong: a parameter renamed or rescaled, a section restructured. The
    /// plugin then raises it, and upgrades a block of an older version in
    /// [`migrate`](Self::migrate).
    const SCHEMA_VERSION: u64 = 0;

    /// The audio-thread half.
    type Processor: Processor;

    /// Creates an instance from what Hapto built for it: the parameters its
    /// [`Params`](Self::Params) declared, and its [`Parts`].
    ///
    /// The plugin keeps what it uses, and [`Parts`] says when it keeps the
    /// parts.
    ///
    /// Hapto keeps the plugin on the heap, but `new` returns it by value, so it
    /// is on the calling thread's stack first. Keep a large array in a `Box` or
    /// a `Vec`, as [`activate`](Self::activate) advises for the processor.
    ///
    /// Thread: main, or for a plugin that is `Send` the thread that calls
    /// the C interface's `create`.
    fn new(params: Self::Params, parts: Parts) -> Self;

    /// Upgrades a block an older schema saved, in place, from its version
    /// `from`.
    ///
    /// Hapto calls it only while [`SCHEMA_VERSION`](Self::SCHEMA_VERSION) is
    /// above 0, for a block of a lower version, with the block as a JSON
    /// object holding its `parameters` and `extra`. The rules a migration
    /// keeps, such as never overwriting a key the block holds, are on
    /// [`SavedState::with_migration`](crate::SavedState::with_migration),
    /// whose example is one. By default it changes nothing.
    ///
    /// It runs inside the host's load, on whichever thread the host loads
    /// from, which is why it has no `self`: it touches only the block.
    ///
    /// # Errors
    ///
    /// Whatever the plugin returns, as the reason the host's load is
    /// refused. The load then changes nothing.
    fn migrate(
        from: u64,
        block: &mut Map<String, Json>,
    ) -> Result<(), Box<dyn Error + Send + Sync>> {
        let _ = (from, block);
        Ok(())
    }

    /// Builds the processor for `setup`.
    ///
    /// Everything the audio thread will touch is allocated here, at a fixed
    /// capacity. What the processor shows on the plugin's page, such as a
    /// level, it writes with a [`LiveWriter`](hapto_params::LiveWriter) that
    /// it is given here. Hapto [ticks](crate::Driver::tick) the instance's
    /// [`Parts`] first, so a session the host loaded
    /// before it activates is applied by now, and the processor can be built
    /// from it. A participant that was busy then is the exception, as at
    /// any [tick](hapto_session::SessionUi::tick): it takes its section at
    /// the next one.
    ///
    /// `activate` returns the processor by value, so the processor may be on
    /// the calling thread's stack more than once while it is built and
    /// returned, and again when [`deactivate`](Self::deactivate) takes it back.
    /// Hapto keeps it on the heap in between. A host may call this with little
    /// stack left, and the main thread of a Windows program usually has a 1 MB
    /// stack, which is the linker's default. So keep a large array, such as a
    /// delay line or a table of samples, in a `Box` or a `Vec` that `activate`
    /// allocates, so that the processor itself stays small.
    ///
    /// The new processor holds none of the MIDI state of the one before it.
    /// The notes, pedals, controller values and bend ranges that the host
    /// sent before the activation start again, so a note that sounded then
    /// does not sound in it. What the host's MIDI 1.0 selected for the
    /// messages after it carries over: a parameter number for its data entry,
    /// and a bank for its program change.
    ///
    /// Thread: main.
    fn activate(&mut self, setup: &ProcessSetup) -> Self::Processor;

    /// Takes the processor back when the host deactivates, or activates again
    /// without that, just before the next [`activate`](Self::activate).
    ///
    /// What it holds is freed here, and never on the audio thread. The value
    /// of a [`Handoff`](crate::Handoff) isn't freed, because the next
    /// activation's processor gets it. By default the processor is dropped.
    ///
    /// Thread: main.
    fn deactivate(&mut self, processor: Self::Processor) {
        drop(processor);
    }

    /// Returns the processing delay, in frames, for the host to compensate.
    ///
    /// The exporter reads it at creation, after each activation and at each
    /// [`idle`](Self::idle) tick, and tells the host when it changes. After a
    /// deactivation, the host reads the activation's until the next tick.
    ///
    /// Thread: main.
    fn latency(&self) -> u32 {
        0
    }

    /// Returns how long the output can still sound after the input goes
    /// silent, for a host that stops processing a quiet plugin.
    ///
    /// The exporter reads it when it reads [`latency`](Self::latency). A
    /// [`Tail::Frames`] counts frames at the host's sample rate, which this
    /// call isn't given, so a plugin whose tail is a time keeps the rate from
    /// the [`ProcessSetup`] of its last [`activate`](Self::activate). Before
    /// the first one any rate will do, because the exporter reads the tail
    /// again after each activation.
    ///
    /// Thread: main.
    fn tail(&self) -> Tail {
        Tail::None
    }

    /// Returns the orchestral articulations that the plugin plays now on
    /// `channel` of `group`, so a host can offer them. By default none.
    ///
    /// They may change as the plugin loads another sound. An exporter whose
    /// host reads them calls this for each channel of each group that the
    /// plugin takes, at creation and at each [`idle`](Self::idle) tick, for a
    /// plugin that takes MIDI input, and tells the host when they changed.
    /// So keep the list that a sound plays as it loads, and return it here.
    /// Only the VST3 exporter's host reads them, through VST3's articulation
    /// info. Once the plugin offers the Orchestral Articulation Profile, the
    /// host reads them only where the profile is on, as
    /// [`profiles`](Self::profiles) says.
    ///
    /// Thread: main.
    ///
    /// # Examples
    ///
    /// A sampler that keeps what the patch on each channel plays.
    ///
    /// ```
    /// use hapto_host::midi::{Articulations, Channel, Classification, Group, PerChannel};
    /// use hapto_host::{Parts, Plugin, ProcessSetup};
    /// # use hapto_host::layout::StereoOut;
    /// # use hapto_host::{AuCodes, Block, Category, PluginInfo, Processor, Status};
    /// #
    /// # struct Voices;
    /// #
    /// # impl Processor for Voices {
    /// #     type Layout = StereoOut;
    /// #
    /// #     fn process(&mut self, _block: Block<'_, StereoOut>) -> Status {
    /// #         Status::Sleep
    /// #     }
    /// # }
    ///
    /// struct Sampler {
    ///     plays: PerChannel<Articulations>,
    /// }
    ///
    /// impl Sampler {
    ///     /// Loads a patch of sustains and a legato on `channel` of `group`.
    ///     fn load(&mut self, group: Group, channel: Channel) {
    ///         self.plays[(group, channel)] = Articulations::NONE
    ///             .with(Classification::CORE, 0x0, 1)
    ///             .with(Classification::CORE, 0x2, 1);
    ///     }
    /// }
    ///
    /// impl Plugin for Sampler {
    /// #   const INFO: PluginInfo = PluginInfo {
    /// #       name: "Sampler",
    /// #       vendor: "Example",
    /// #       url: "",
    /// #       email: "",
    /// #       description: "",
    /// #       version: "0.1.0",
    /// #       id: "dev.example.sampler",
    /// #       vst3_class_id: [0; 16],
    /// #       au_codes: AuCodes { subtype: *b"smpl", manufacturer: *b"Exmp" },
    /// #       category: Category::Instrument,
    /// #       features: &[],
    /// #       layouts: &[],
    /// #       midi_input: true,
    /// #       midi_output: false,
    /// #       midi_groups: 1,
    /// #       note_controllers: &[],
    /// #       registered_controllers: &[],
    /// #   };
    /// #   type Params = ();
    /// #   type Processor = Voices;
    /// #
    ///     fn new(_: (), _parts: Parts) -> Self {
    ///         Sampler { plays: PerChannel::new(Articulations::NONE) }
    ///     }
    ///
    ///     fn articulations(&self, group: Group, channel: Channel) -> Articulations {
    ///         self.plays[(group, channel)]
    ///     }
    /// #
    /// #   fn activate(&mut self, _: &ProcessSetup) -> Voices {
    /// #       Voices
    /// #   }
    /// }
    /// ```
    fn articulations(&self, group: Group, channel: Channel) -> Articulations {
        let _ = (group, channel);
        Articulations::NONE
    }

    /// The plugin's MIDI-CI identity, or `None`, the default, for a plugin
    /// that takes no part in MIDI-CI.
    ///
    /// A plugin that names one and takes MIDI offers its
    /// [`profiles`](Self::profiles). A plugin that takes no MIDI takes no
    /// part in MIDI-CI, whatever it names.
    ///
    /// In a block whose host passes the plugin SysEx and sends on the SysEx
    /// that the plugin sends back, the engine replies to MIDI-CI for the
    /// plugin. The C interface's caller says so for each block with
    /// `HAPTO_MIDI_CI`, the standalone app for each block that it marks for
    /// MIDI-CI, and the Audio Units exporter while its host has set a MIDI
    /// output callback. It replies to Discovery, Profile Configuration
    /// and the other messages that [`Responder`](crate::ci::Responder)
    /// replies to. It takes every MIDI-CI message on the plugin's first group
    /// out of the block, so the processor never reads one, and it makes room
    /// for the replies even in a plugin that sends no MIDI of its own. So the
    /// plugin can't act as a MIDI-CI initiator itself. The replies go out at
    /// frame 0, ahead of what the processor sends, and the Audio Units
    /// exporter sends at most 96 packets of them in a block, so a burst of
    /// replies goes out over several blocks. The Reply to Discovery
    /// always announces Profile Configuration, because a plugin may list
    /// profiles later, and the announcement can't change while the plugin
    /// runs.
    ///
    /// Where the engine replies, it also serves Property Exchange's
    /// `ResourceList`, `DeviceInfo` from the plugin's [`INFO`](Self::INFO),
    /// and `ChannelList` from its [`profiles`](Self::profiles), with no code
    /// of the plugin's own, and `ProgramList` from its
    /// [`programs`](Self::programs), which by default lists the factory
    /// presets that Program Change loads. `DeviceInfo` names the vendor as the
    /// manufacturer, the name as both the family and the model, and the
    /// version. An empty vendor gives way to the name, an empty name to
    /// "Unnamed", and an empty version to "0.0.0", because `DeviceInfo` has
    /// no empty name.
    ///
    /// For a plugin without an identity, the engine replies to no MIDI-CI,
    /// and the processor receives MIDI-CI as any other SysEx.
    ///
    /// [`midi_ci!`](crate::midi_ci) reads it from the `midi-ci` key of the
    /// manifest's `[package.metadata.hapto]`, with the software revision from
    /// the crate's version. An identity written by hand that the wire can't
    /// carry, such as a family past 14 bits, panics when the C interface, the
    /// standalone exporter or the Audio Units exporter creates the plugin.
    const MIDI_CI: Option<ci::Identity> = None;

    /// The kinds of message that the processor reports in MIDI-CI's MIDI
    /// Message Report, or none, the default, for a plugin that reports
    /// nothing.
    ///
    /// For a plugin with a [`MIDI_CI`](Self::MIDI_CI) identity that takes
    /// MIDI, where the engine replies to MIDI-CI, a kind here makes the Reply
    /// to Discovery announce Process Inquiry. An initiator can then ask the
    /// plugin for its state, such as a DAW that opens a project or connects
    /// to a running instrument and asks for the controllers and the notes
    /// held instead of guessing them. The engine replies to the inquiry, and
    /// in the next block it sends the report's beginning, what
    /// [`Processor::report`] writes, and the report's end, ahead of the
    /// plugin's own MIDI and only to the port that asked. With no kind, the
    /// engine refuses Process Inquiry with a NAK.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_host::ci::ReportKinds;
    ///
    /// // A synth reports its controllers, its program and its notes.
    /// const MIDI_REPORT: ReportKinds = ReportKinds::PITCH_BEND
    ///     .union(ReportKinds::CONTROL_CHANGE)
    ///     .union(ReportKinds::PROGRAM)
    ///     .union(ReportKinds::NOTES);
    /// assert!(MIDI_REPORT.contains(ReportKinds::NOTES));
    /// ```
    const MIDI_REPORT: ci::ReportKinds = ci::ReportKinds::NONE;

    /// Adds every MIDI-CI profile that the plugin offers now, on or off, to
    /// `offers`.
    ///
    /// The engine reads them at creation and after each
    /// [`idle`](Self::idle), for a plugin with a
    /// [`MIDI_CI`](Self::MIDI_CI) identity that takes MIDI. Where the engine
    /// replies to MIDI-CI, it reports what changed to every MIDI-CI peer,
    /// with a profile that stays on with another number of channels
    /// reported on again. In every format, it passes each profile that
    /// turned on or off, changed its channels while on, or left the list, to
    /// [`Processor::profile`] at the start of the next block, unless the
    /// processor took the change already at a request's frame. So an
    /// instrument whose patches change its profiles lists what the patch
    /// that it loaded plays, and reports nothing itself. The list keeps its
    /// room from tick to tick, so a list that doesn't grow allocates nothing.
    ///
    /// The engine keeps the first offer at each place and drops the rest,
    /// and it drops an offer on a channel past 16. MIDI-CI's peers read the
    /// offers on the plugin's first group and its function block's, because
    /// the plugin declares no function block of its own. The processor is
    /// passed the offers on its other groups too.
    ///
    /// A VST3 host handles MIDI-CI for its plugins and has no call that
    /// lists their profiles, so the VST3 exporter lists a profile's items
    /// through VST3's own interfaces instead, from what the plugin declares.
    /// Four profiles claim items:
    ///
    /// - The Orchestral Articulation Profile claims the
    ///   [`articulations`](Self::articulations), with a note expression for
    ///   the note-on attribute type of each classification that the plugin
    ///   plays, playing position among
    ///   [`note_controllers`](PluginInfo::note_controllers), and the mute's
    ///   type and amount (registered controllers 0x20/0x22 and 0x20/0x23)
    ///   among [`registered_controllers`](PluginInfo::registered_controllers).
    /// - The Piano Profile claims the key, hammer and damper positions among
    ///   the note controllers, and the registered controllers of bank 0x41.
    /// - The Drawbar Organ Profile claims the registered controllers of bank
    ///   0x40, and the Rotary Speaker Profile those of bank 0x60.
    ///
    /// Once the plugin offers one of these, on or off, the exporter lists an
    /// item that it claims only on the channels where an offer of it is on.
    /// Each is a single-channel profile, so offer it at a channel, which
    /// lists the items on that channel of its group's event bus, and on each
    /// channel after it that an offer of more than one channel spans. An offer
    /// at a group is read as every channel of the group's bus, and one at the
    /// function block as every channel of every bus. An item that no offer
    /// claims lists on every channel. In every format, the engine moves a
    /// tied registered controller's parameter, and MIDI-CI's controller lists
    /// name the controller, on the same channels. At the next tick after a
    /// change of the profiles moves an item, the exporter restarts the
    /// component, so the host reads the lists again.
    ///
    /// Any other profile lists nothing, so a VST3 host can't find it among
    /// the plugin's lists. MPE's counterpart in VST3, the physical UI mapping
    /// of note expressions, isn't built yet. The Default Control Change
    /// Mapping, the Default Drum Note Map and both General MIDI 2 profiles
    /// use controllers that the plugin lists whatever its profiles.
    ///
    /// A plugin with MIDI learn that offers the Default Control Change Mapping
    /// Profile lists it as off while the user's mappings keep it from meeting
    /// [the profile's map](crate::ci::profiles::cc_map). Learn's
    /// [`reassigned_controllers`](hapto_learn::Learn::reassigned_controllers)
    /// returns the controllers that they reassign, and the second example uses
    /// it. The engine turns no offer off by itself.
    ///
    /// Open: whether a controller that keeps its function and gets another one
    /// too, as one does that learn maps without
    /// [`exclusive`](hapto_learn::Config::exclusive), must turn that profile
    /// off. The profile doesn't say. The second example turns it off.
    ///
    /// Thread: main.
    ///
    /// # Examples
    ///
    /// A piano that offers the Piano Profile on channel 1, which an
    /// initiator can turn off and on:
    ///
    /// ```
    /// use hapto_host::ci::{Identity, Offer, ProfileChange, ProfileId};
    /// use hapto_host::{Parts, Plugin, ProcessSetup};
    /// # use hapto_host::layout::StereoOut;
    /// # use hapto_host::{AuCodes, Block, Category, PluginInfo, Processor, Status};
    /// #
    /// # struct Voices;
    /// #
    /// # impl Processor for Voices {
    /// #     type Layout = StereoOut;
    /// #
    /// #     fn process(&mut self, _block: Block<'_, StereoOut>) -> Status {
    /// #         Status::Sleep
    /// #     }
    /// # }
    ///
    /// const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
    ///
    /// struct Piano {
    ///     profile_on: bool,
    /// }
    ///
    /// impl Plugin for Piano {
    /// #   const INFO: PluginInfo = PluginInfo {
    /// #       name: "Piano",
    /// #       vendor: "Example",
    /// #       url: "",
    /// #       email: "",
    /// #       description: "",
    /// #       version: "0.1.0",
    /// #       id: "dev.example.piano",
    /// #       vst3_class_id: [0; 16],
    /// #       au_codes: AuCodes { subtype: *b"pian", manufacturer: *b"Exmp" },
    /// #       category: Category::Instrument,
    /// #       features: &[],
    /// #       layouts: &[],
    /// #       midi_input: true,
    /// #       midi_output: false,
    /// #       midi_groups: 1,
    /// #       note_controllers: &[],
    /// #       registered_controllers: &[],
    /// #   };
    /// #   type Params = ();
    /// #   type Processor = Voices;
    /// #
    ///     const MIDI_CI: Option<Identity> = Some(Identity {
    ///         manufacturer: [0x7D, 0, 0],
    ///         family: 1,
    ///         model: 1,
    ///         revision: [0, 1, 0, 0],
    ///     });
    ///
    ///     fn new(_: (), _parts: Parts) -> Self {
    ///         Piano { profile_on: true }
    ///     }
    ///
    ///     fn profiles(&self, offers: &mut Vec<Offer>) {
    ///         offers.push(Offer::channel(PIANO, 0, 0, self.profile_on));
    ///     }
    ///
    ///     fn set_profile(&mut self, change: &ProfileChange) {
    ///         self.profile_on = change.on;
    ///     }
    /// #
    /// #   fn activate(&mut self, _: &ProcessSetup) -> Voices {
    /// #       Voices
    /// #   }
    /// }
    ///
    /// let piano = Piano { profile_on: true };
    /// let mut offers = Vec::new();
    /// piano.profiles(&mut offers);
    /// assert!(offers[0].on);
    /// ```
    ///
    /// A synth with MIDI learn that offers the Default Control Change Mapping
    /// Profile on channel 1, off while the user has reassigned one of its
    /// controllers there. The profile requires a device to go back to its map
    /// at a Set Profile On. This synth refuses the request instead, so the
    /// user's mappings stay, and it turns the profile on once the user forgets
    /// them. A plugin that follows the profile unmaps each target that
    /// `reassigned_controllers` returns, in [`set_profile`](Self::set_profile).
    ///
    /// The engine reads [`shared_controllers`](Self::shared_controllers) only
    /// after it has answered a request. So a plugin that shares a remap's own
    /// controller while the profile is on also passes the new list to
    /// [`Learn::set_shared`](hapto_learn::Learn::set_shared) in `set_profile`,
    /// or it answers a Set Profile On with a Profile Disabled Report:
    ///
    /// ```
    /// use hapto_host::ci::profiles::cc_map;
    /// use hapto_host::ci::{Identity, Muid, Offer, ProfileChange};
    /// use hapto_host::midi::{Channel, Group};
    /// use hapto_host::{Parts, Plugin, ProcessSetup};
    /// use hapto_learn::{Config, Control, Mapping, Remap, Source};
    /// # use hapto_host::layout::StereoOut;
    /// # use hapto_host::{AuCodes, Block, Category, PluginInfo, Processor, Status};
    /// #
    /// # struct Voices;
    /// #
    /// # impl Processor for Voices {
    /// #     type Layout = StereoOut;
    /// #
    /// #     fn process(&mut self, _block: Block<'_, StereoOut>) -> Status {
    /// #         Status::Sleep
    /// #     }
    /// # }
    ///
    /// const SUSTAIN: Remap = Remap::new("sustain", 64);
    ///
    /// struct Synth {
    ///     parts: Parts,
    ///     /// Whether the profile is on while none of its controllers is
    ///     /// reassigned.
    ///     cc_map: bool,
    /// }
    ///
    /// impl Plugin for Synth {
    /// #   const INFO: PluginInfo = PluginInfo {
    /// #       name: "Synth",
    /// #       vendor: "Example",
    /// #       url: "",
    /// #       email: "",
    /// #       description: "",
    /// #       version: "0.1.0",
    /// #       id: "dev.example.synth",
    /// #       vst3_class_id: [0; 16],
    /// #       au_codes: AuCodes { subtype: *b"synt", manufacturer: *b"Exmp" },
    /// #       category: Category::Instrument,
    /// #       features: &[],
    /// #       layouts: &[],
    /// #       midi_input: true,
    /// #       midi_output: false,
    /// #       midi_groups: 1,
    /// #       note_controllers: &[],
    /// #       registered_controllers: &[],
    /// #   };
    /// #   type Params = ();
    /// #   type Processor = Voices;
    /// #
    /// #   const MIDI_CI: Option<Identity> = Some(Identity {
    /// #       manufacturer: [0x7D, 0, 0],
    /// #       family: 1,
    /// #       model: 1,
    /// #       revision: [0, 1, 0, 0],
    /// #   });
    ///     const REMAPS: &'static [Remap] = &[SUSTAIN];
    ///
    ///     fn new(_: (), mut parts: Parts) -> Self {
    ///         parts.midi_learn(Config::default());
    ///         Synth { parts, cc_map: true }
    ///     }
    ///
    ///     fn profiles(&self, offers: &mut Vec<Offer>) {
    ///         let learn = self.parts.learn();
    ///         let mut reassigned = learn.reassigned_controllers(Group::FIRST, Channel::FIRST);
    ///         let kept = !reassigned.any(|(_, controller)| cc_map::is_defined(controller));
    ///         offers.push(Offer::channel(cc_map::ID, 0, 0, self.cc_map && kept));
    ///     }
    ///
    ///     fn set_profile(&mut self, change: &ProfileChange) {
    ///         self.cc_map = change.on;
    ///     }
    /// #
    /// #   fn activate(&mut self, _: &ProcessSetup) -> Voices {
    /// #       Voices
    /// #   }
    /// }
    ///
    /// let ((), parts) = Parts::for_plugin::<Synth>()?;
    /// let mut synth = Synth::new((), parts);
    /// let offer = |synth: &Synth| {
    ///     let mut offers = Vec::new();
    ///     synth.profiles(&mut offers);
    ///     offers[0]
    /// };
    /// assert!(offer(&synth).on);
    ///
    /// // The user teaches the sustain pedal controller 4, so 64 does nothing.
    /// synth.parts.learn().map(SUSTAIN, Mapping::new(Source::any(Control::Cc(4))))?;
    /// assert!(!offer(&synth).on);
    ///
    /// // An initiator asks for the profile, and the mapping stays.
    /// let from = Muid::from_random(1);
    /// let request = |offer, on| ProfileChange { offer, requested: cc_map::ID, on, channels: 1, from };
    /// synth.set_profile(&request(offer(&synth), true));
    /// assert!(!offer(&synth).on);
    ///
    /// // The user gives the pedal its own controller back.
    /// synth.parts.learn().reset(SUSTAIN);
    /// assert!(offer(&synth).on);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    fn profiles(&self, offers: &mut Vec<Offer>) {
        let _ = offers;
    }

    /// Turns a profile on or off, as a MIDI-CI initiator requests.
    ///
    /// The engine reads [`profiles`](Self::profiles) afterwards and reports
    /// what it lists, so the change shows there when this returns. A plugin
    /// that refuses it leaves the offer as it was, and a plugin that grants
    /// fewer channels than `change.channels` lists the number that it
    /// grants. A plugin that turns another profile off to turn this one on,
    /// because the two can't play together, lists both as they are. The MPE
    /// Profile allows no two of its zones to share a channel, so for a zone
    /// that overlaps one that is on, a plugin either refuses the request or
    /// turns the other zone off.
    ///
    /// The processor has usually taken the request already, at its frame
    /// ([`Processor::profile`]), so a refusal reaches it as a second change
    /// that undoes the first.
    ///
    /// Thread: main.
    fn set_profile(&mut self, change: &ProfileChange) {
        let _ = change;
    }

    /// Writes an offered profile's details for `target` into `reply`, and
    /// returns whether it has them.
    ///
    /// MIDI-CI keeps targets `0x00` to `0x3F` for registered data, whose
    /// format is the same for every profile, and leaves `0x40` to `0x7F` to
    /// each profile, though some profiles put their own details at `0x01`.
    /// The engine replies to target `0x00`, the number of channels, from the
    /// offer, and the plugin writes each other target that it has, in the
    /// format that its profile gives. The profile's module in
    /// [`ci::profiles`](crate::ci::profiles) writes it. The default returns
    /// `false`, so the inquiry gets a NAK. A reply of more than 4,096 bytes
    /// with its `F0` and `F7` goes out as a NAK too.
    ///
    /// Thread: main.
    fn profile_details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        let _ = (offer, target, reply);
        false
    }

    /// Takes Profile Specific Data for an offered profile from the initiator
    /// `from`, and writes any data to send back into `reply`.
    ///
    /// The engine has checked that the plugin offers the profile at the
    /// address that the data came on. The default ignores it. Data to send
    /// back of more than 4,096 bytes with its `F0` and `F7` goes out as a
    /// NAK.
    ///
    /// Thread: main.
    fn profile_data(&mut self, offer: &Offer, data: &[u8], from: Muid, reply: &mut Vec<u8>) {
        let _ = (offer, data, from, reply);
    }

    /// Adds the plugin's programs to `programs`, each with its title and the
    /// bank and the program that select it, and marks the one that it plays
    /// now with [`Programs::set_current`](ci::Programs::set_current).
    ///
    /// The programs are what bank select and Program Change select, through
    /// [`select_program`](Self::select_program), and what MIDI-CI's
    /// `ProgramList` lists. `factory` is the current preset's place among the
    /// factory presets, when the current preset is a factory preset, modified
    /// or not.
    ///
    /// By default it lists each factory preset of [`PRESETS`](Self::PRESETS)
    /// when the presets turn Program Change on
    /// ([`Presets::with_program_change`]), in their order: the preset's name
    /// as the title, its [`program`](Presets::program) and its category, if
    /// it has one. It marks the preset at `factory` as current, so no program
    /// is current until a factory preset loads. Without Program Change it
    /// lists none.
    ///
    /// A plugin overrides it to list what it finds at run time, such as a
    /// piano whose instrument packs are files on disk, and then overrides
    /// [`select_program`](Self::select_program) too. A DAW keeps a program's
    /// bank and number in its project, so each program should keep them from
    /// one run to the next rather than take them from its place in a
    /// folder. The engine may call this at every tick, so it should list
    /// what the plugin already holds and not read a disk.
    ///
    /// The engine calls it at the tick after a Program Change, and where it
    /// replies to MIDI-CI, as [`MIDI_CI`](Self::MIDI_CI) says, whenever the
    /// responder reads the programs, as
    /// [`Device::programs`](ci::Device::programs) says. That includes each
    /// tick while an initiator subscribes to `ChannelList` or `ProgramList`,
    /// when it copies and compares every program's strings. Such a tick
    /// allocates nothing unless this method does, but 10,000 programs cost it
    /// about 0.2 ms in a release build.
    ///
    /// Thread: main.
    ///
    /// # Examples
    ///
    /// A piano lists the instrument packs that it found on disk, each in the
    /// slot that it keeps, and plays the one that it loaded last:
    ///
    /// ```
    /// use hapto_host::ci::{BankPc, Identity, Programs};
    /// use hapto_host::{Parts, Plugin, ProcessSetup};
    /// # use hapto_host::layout::StereoOut;
    /// # use hapto_host::{AuCodes, Block, Category, PluginInfo, Processor, Status};
    /// #
    /// # struct Voices;
    /// #
    /// # impl Processor for Voices {
    /// #     type Layout = StereoOut;
    /// #
    /// #     fn process(&mut self, _block: Block<'_, StereoOut>) -> Status {
    /// #         Status::Sleep
    /// #     }
    /// # }
    ///
    /// /// An instrument pack that the piano found, and the bank and program
    /// /// that it keeps from one run to the next.
    /// struct Pack {
    ///     name: String,
    ///     slot: BankPc,
    /// }
    ///
    /// struct Piano {
    ///     packs: Vec<Pack>,
    ///     loaded: Option<usize>,
    /// }
    ///
    /// impl Plugin for Piano {
    /// #   const INFO: PluginInfo = PluginInfo {
    /// #       name: "Piano",
    /// #       vendor: "Example",
    /// #       url: "",
    /// #       email: "",
    /// #       description: "",
    /// #       version: "0.1.0",
    /// #       id: "dev.example.piano",
    /// #       vst3_class_id: [0; 16],
    /// #       au_codes: AuCodes { subtype: *b"pian", manufacturer: *b"Exmp" },
    /// #       category: Category::Instrument,
    /// #       features: &[],
    /// #       layouts: &[],
    /// #       midi_input: true,
    /// #       midi_output: false,
    /// #       midi_groups: 1,
    /// #       note_controllers: &[],
    /// #       registered_controllers: &[],
    /// #   };
    /// #   type Params = ();
    /// #   type Processor = Voices;
    /// #
    ///     const MIDI_CI: Option<Identity> = Some(Identity {
    ///         manufacturer: [0x7D, 0, 0],
    ///         family: 1,
    ///         model: 1,
    ///         revision: [0, 1, 0, 0],
    ///     });
    ///
    ///     fn new(_: (), _parts: Parts) -> Self {
    ///         Piano { packs: Vec::new(), loaded: None }
    ///     }
    ///
    ///     fn programs(&self, programs: &mut Programs, _factory: Option<usize>) {
    ///         for pack in &self.packs {
    ///             programs.push(&pack.name, pack.slot).category("Piano");
    ///         }
    ///         if let Some(place) = self.loaded {
    ///             programs.set_current(place);
    ///         }
    ///     }
    ///
    ///     fn select_program(&mut self, place: usize) -> Option<usize> {
    ///         // A real piano would start loading the pack's samples here.
    ///         self.loaded = Some(place);
    ///         None
    ///     }
    /// #
    /// #   fn activate(&mut self, _: &ProcessSetup) -> Voices {
    /// #       Voices
    /// #   }
    /// }
    ///
    /// let packs = vec![
    ///     Pack { name: "Concert grand".into(), slot: BankPc::new(0, 0).ok_or("7 bits")? },
    ///     Pack { name: "Upright".into(), slot: BankPc::new(0, 5).ok_or("7 bits")? },
    /// ];
    /// let mut piano = Piano { packs, loaded: None };
    /// // Program 5 of bank 0 selects the pack at place 1 of the list.
    /// assert_eq!(piano.select_program(1), None);
    /// let mut programs = Programs::new();
    /// piano.programs(&mut programs, None);
    /// let current = programs.current_entry().map(|program| program.title());
    /// assert_eq!(current, Some("Upright"));
    /// # Ok::<(), &str>(())
    /// ```
    fn programs(&self, programs: &mut ci::Programs, factory: Option<usize>) {
        let presets = Self::PRESETS;
        if !presets.has_program_change() {
            return;
        }
        for (place, preset) in presets.factory().iter().enumerate() {
            if let Some(program) = presets.program(place) {
                let mut entry = programs.push(preset.name(), program);
                if let Some(category) = preset.category() {
                    entry.category(category);
                }
            }
        }
        if let Some(place) = factory {
            programs.set_current(place);
        }
    }

    /// Selects the program at `place` of [`programs`](Self::programs)' list,
    /// which bank select and Program Change chose, and returns the place of a
    /// factory preset for the engine to load, if any.
    ///
    /// The engine reads each Program Change on any group and channel, in the
    /// bank that bank select chose last on that channel, or bank 0. At the
    /// next tick it reads the programs and calls this with the place of the
    /// first one of that bank and program. A Program Change that names no
    /// listed program selects nothing, and of several before one tick, the
    /// last counts. The processor receives each Program Change too.
    ///
    /// By default it returns `place` when the presets turn Program Change on
    /// ([`Presets::with_program_change`]), so the engine loads the factory
    /// preset at `place`, which the default `programs` lists there. Without
    /// Program Change it returns `None`. A plugin that overrides `programs`
    /// overrides this too. It selects the program itself and returns `None`,
    /// or returns the place of a factory preset to load. The engine doesn't
    /// load the preset in effect again for the program that is already
    /// current.
    ///
    /// Thread: main.
    fn select_program(&mut self, place: usize) -> Option<usize> {
        Self::PRESETS.has_program_change().then_some(place)
    }

    /// The controllers that the plugin reads from its MIDI and names, each
    /// with what a DAW or a keyboard shows for it, which MIDI-CI's controller
    /// lists serve.
    ///
    /// None by default. The lists hold these first, then each registered
    /// controller that [`PluginInfo`]'s [`registered_controllers`][tied] ties
    /// to a parameter, titled, resting and stepped as its parameter is, and
    /// then each per-note controller of its [`note_controllers`][notes]. A
    /// plugin names here the controllers that it reads itself, such as a
    /// piano's pedals and its profile's settings. A controller that a profile
    /// claims, such as the Piano Profile's settings, is listed only where the
    /// profile is on, as [`profiles`](Self::profiles) says. The declaration
    /// changes nothing else: the plugin still reads each controller from its
    /// MIDI.
    ///
    /// Every exporter checks them while compiling, so a plugin fails to
    /// build if it lists controllers without MIDI input or without a
    /// [`MIDI_CI`](Self::MIDI_CI) identity, names one message twice, such as
    /// control change 7 both alone and as the high half of a 14-bit pair, or
    /// names a registered controller that it ties to a parameter already.
    ///
    /// [`PluginInfo`]: crate::PluginInfo
    /// [tied]: crate::PluginInfo::registered_controllers
    /// [notes]: crate::PluginInfo::note_controllers
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_host::ListedController;
    ///
    /// const CONTROLLERS: &[ListedController] = &[
    ///     ListedController::control_change(64, "Sustain").momentary().with_priority(1),
    ///     ListedController::control_change(1, "Vibrato depth"),
    /// ];
    /// assert_eq!(CONTROLLERS.len(), 2);
    /// ```
    const CONTROLLERS: &'static [crate::ListedController] = &[];

    /// Changes the controllers that MIDI-CI's controller lists serve, which
    /// arrive in `controllers` as the plugin declares them, for a plugin
    /// whose controllers change while it runs.
    ///
    /// The list holds what [`CONTROLLERS`](Self::CONTROLLERS) and the
    /// plugin's [`PluginInfo`](crate::PluginInfo) declare, as
    /// `CONTROLLERS` says. The default leaves it so. A plugin overrides it to
    /// add the controls of a patch that it loaded, with
    /// [`ListedController::add_to`](crate::ListedController::add_to) or
    /// [`Controllers::push`](ci::Controllers::push), to drop those that it
    /// doesn't read now, or to clear the list and write its own. The engine
    /// calls it whenever the responder reads the controllers, as
    /// [`Device::controllers`](ci::Device::controllers) says, so it should
    /// change the list from what the plugin already holds and not read a
    /// disk.
    ///
    /// Thread: main.
    ///
    /// # Examples
    ///
    /// A sampler lists the knobs that its loaded patch names, as assignable
    /// controllers of bank 1:
    ///
    /// ```
    #[doc = include_str!("../doc/commands.rs")]
    /// use hapto_host::Plugin;
    /// use hapto_host::ci::{ControllerMessage, Controllers, TypeHint};
    ///
    /// struct Sampler {
    ///     /// The knobs of the loaded patch, by name.
    ///     knobs: Vec<String>,
    /// }
    ///
    /// impl Plugin for Sampler {
    ///     fn controllers(&self, controllers: &mut Controllers) {
    ///         for (index, knob) in (0..=127).zip(&self.knobs) {
    ///             let message = ControllerMessage::Assignable { bank: 1, index };
    ///             controllers.push(knob, message).hint(TypeHint::Continuous);
    ///         }
    ///     }
    ///     // ...
    /// #   rest_of_plugin!(Sampler { knobs: Vec::new() });
    /// }
    ///
    /// let knobs = vec!["Attack".into(), "Brightness".into()];
    /// let sampler = Sampler { knobs };
    /// let mut controllers = Controllers::new();
    /// sampler.controllers(&mut controllers);
    /// let second = controllers.get(1).map(|knob| knob.title());
    /// assert_eq!(second, Some("Brightness"));
    /// ```
    fn controllers(&self, controllers: &mut ci::Controllers) {
        let _ = controllers;
    }

    /// Adds to `shared` the controllers that MIDI learn shares with the
    /// processor now, so that they reach it whatever the user has learned.
    ///
    /// By default none. [`SharedControllers`] says what sharing does. A
    /// profile may require a plugin to respond to some controllers on its
    /// channels, as the Piano Profile does to the sustain pedal (64), so a
    /// plugin names those while the profile is on. It needs no
    /// [`MIDI_CI`](Self::MIDI_CI) identity to share them.
    ///
    /// The engine reads them at creation and after each [`idle`](Self::idle),
    /// once MIDI-CI's profile changes have been made, for a plugin whose
    /// parts have learn on ([`Parts::midi_learn`]). A Set Profile On or Off
    /// therefore changes the list in its own tick, and the next block shares
    /// what the tick read. `shared` keeps its room from tick to tick, so a
    /// tick that finds the list unchanged allocates nothing. A test with no
    /// host reads them with the [`Driver`](crate::Driver)'s
    /// `read_shared_controllers`, as the first example does.
    ///
    /// A panic here at creation fails the instance's creation, as a panic in
    /// [`new`](Self::new) does. A panic at a tick is a fault, and learn keeps
    /// what it shared before.
    ///
    /// Thread: main.
    ///
    /// # Examples
    ///
    /// A piano that keeps the Piano Profile's controllers on channel 1 while
    /// the profile is on, read as a test with no host reads them:
    ///
    /// ```
    /// use hapto_host::midi::{Channel, Group};
    /// use hapto_host::{Driver, Parts, Plugin};
    /// use hapto_learn::{Config, SharedControllers};
    /// # use hapto_host::layout::StereoOut;
    /// # use hapto_host::{AuCodes, Block, Category, PluginInfo, ProcessSetup, Processor, Status};
    /// #
    /// # struct Voices;
    /// #
    /// # impl Processor for Voices {
    /// #     type Layout = StereoOut;
    /// #
    /// #     fn process(&mut self, _block: Block<'_, StereoOut>) -> Status {
    /// #         Status::Sleep
    /// #     }
    /// # }
    ///
    /// struct Piano {
    ///     profile_on: bool,
    /// }
    ///
    /// impl Plugin for Piano {
    /// #   const INFO: PluginInfo = PluginInfo {
    /// #       name: "Piano",
    /// #       vendor: "Example",
    /// #       url: "",
    /// #       email: "",
    /// #       description: "",
    /// #       version: "0.1.0",
    /// #       id: "dev.example.piano",
    /// #       vst3_class_id: [0; 16],
    /// #       au_codes: AuCodes { subtype: *b"pian", manufacturer: *b"Exmp" },
    /// #       category: Category::Instrument,
    /// #       features: &[],
    /// #       layouts: &[],
    /// #       midi_input: true,
    /// #       midi_output: false,
    /// #       midi_groups: 1,
    /// #       note_controllers: &[],
    /// #       registered_controllers: &[],
    /// #   };
    /// #   type Params = ();
    /// #   type Processor = Voices;
    /// #
    ///     fn new(_: (), mut parts: Parts) -> Self {
    ///         let mut learn = Config::default();
    ///         learn.exclusive = true;
    ///         parts.midi_learn(learn);
    ///         Piano { profile_on: true }
    ///     }
    ///
    ///     fn shared_controllers(&self, shared: &mut SharedControllers) {
    ///         if self.profile_on {
    ///             // Volume, expression, the three pedals, the release time
    ///             // and the brightness.
    ///             let profile = [7, 11, 64, 66, 67, 72, 74];
    ///             shared.share(Group::FIRST, Channel::FIRST, profile);
    ///         }
    ///     }
    /// #
    /// #   fn activate(&mut self, _: &ProcessSetup) -> Voices {
    /// #       Voices
    /// #   }
    /// }
    ///
    /// let (params, parts) = Parts::for_plugin::<Piano>()?;
    /// let driver = Driver::of(&parts);
    /// let mut piano = Piano::new(params, parts);
    /// let sustain = |driver: &Driver| {
    ///     driver.with_learn(|learn| learn.shared().contains(Group::FIRST, Channel::FIRST, 64))
    /// };
    /// driver.read_shared_controllers(&piano);
    /// assert_eq!(sustain(&driver), Some(true));
    ///
    /// // An initiator turns the profile off, and the next read shares nothing.
    /// piano.profile_on = false;
    /// driver.read_shared_controllers(&piano);
    /// assert_eq!(sustain(&driver), Some(false));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// A plugin whose profile can play on several channels, or on a whole
    /// group, shares the profile's controllers on each channel of each offer
    /// that is on, which it keeps for [`profiles`](Self::profiles):
    ///
    /// ```
    /// use hapto_host::ci::{Address, Offer, ProfileId};
    /// use hapto_host::midi::{Channel, Group};
    /// use hapto_learn::SharedControllers;
    ///
    /// /// Shares `controllers` on each channel of each offer that is on.
    /// fn share_where_on(offers: &[Offer], controllers: &[u8], shared: &mut SharedControllers) {
    ///     for offer in offers.iter().filter(|offer| offer.on) {
    ///         let channels = match offer.address {
    ///             // The manager channel and the channels after it.
    ///             Address::Channel(first) => {
    ///                 let count = u8::try_from(offer.channels).unwrap_or(16);
    ///                 first..first.saturating_add(count).min(16)
    ///             }
    ///             Address::Group => 0..16,
    ///             // This plugin offers no profile on its function block.
    ///             Address::FunctionBlock => continue,
    ///         };
    ///         let group = Group::from_wire(offer.group);
    ///         for channel in channels.map(Channel::from_wire) {
    ///             shared.share(group, channel, controllers.iter().copied());
    ///         }
    ///     }
    /// }
    ///
    /// let piano = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
    /// let offers = [
    ///     Offer { channels: 2, max_channels: 16, ..Offer::channel(piano, 0, 3, true) },
    ///     Offer::group(piano, 1, true),
    ///     Offer::channel(piano, 0, 9, false),
    /// ];
    /// let mut shared = SharedControllers::new();
    /// share_where_on(&offers, &[64, 66, 67], &mut shared);
    ///
    /// // Channels 4 and 5 of group 1, every channel of group 2, and not
    /// // channel 10 of group 1, whose profile is off.
    /// assert!(shared.contains(Group::FIRST, Channel::number(5), 64));
    /// assert!(!shared.contains(Group::FIRST, Channel::number(6), 64));
    /// assert!(shared.contains(Group::number(2), Channel::number(16), 66));
    /// assert!(!shared.contains(Group::FIRST, Channel::number(10), 67));
    /// ```
    fn shared_controllers(&self, shared: &mut SharedControllers) {
        let _ = shared;
    }

    /// Handles the main-thread tick, about 60 times a second from creation to
    /// destruction, editor open or not, for the plugin's own work. By
    /// default it does nothing.
    ///
    /// An offline render on the main thread also runs it inside the block that
    /// brought a Program Change. The host may hold a lock there, so `idle`
    /// opens no dialog that it waits for.
    ///
    /// Hapto's own work comes first, in the same tick. It
    /// [ticks](crate::Driver::tick) the instance's [`Parts`], which applies a
    /// session that the host's load restored and runs undo and learn. Then it
    /// runs the calls of the plugin's [commands](Self::COMMANDS) that its
    /// editors made, and the closures that the plugin's
    /// [handles](crate::PluginHandle) sent. So `idle` sees a restore applied,
    /// a learned mapping committed and what the commands and the closures
    /// did. Afterwards the exporter tells the host of the edits the plugin
    /// made. A tick that meets the plugin busy in a call of its own runs none
    /// of it, and the next tick runs all of it.
    ///
    /// A surface the plugin draws itself polls its
    /// [watches](hapto_params::Watch) here. An open [`Editor`]'s own tick
    /// comes after this one, in the same tick.
    ///
    /// Thread: main. The JUCE adapter ticks it on every platform it builds
    /// for, the VST3 exporter with its own timer on Windows and macOS, the
    /// only platforms it builds for.
    ///
    /// Keep a tick short. Through the C interface, a main-thread call that
    /// meets a tick on another thread waits for it only briefly (its
    /// `HaptoPlugin` says how long). An activation that meets a slow tick
    /// then fails.
    ///
    /// # Examples
    ///
    /// A synth with undo and MIDI learn, whose idle shows whether its cutoff
    /// is learned. One tick records a drag; the next commits a learned
    /// controller and saves its mapping, before the synth's idle sees it.
    ///
    /// ```
    /// use hapto_host::layout::StereoOut;
    /// use hapto_host::{Block, Driver, Parts, Plugin, ProcessSetup, Processor, Status};
    /// use hapto_learn::{Config, SESSION_KEY, Takes};
    /// use hapto_params::{Declarer, Float, FloatDecl, Params};
    /// use hapto_undo::{Bound, History};
    /// # use hapto_host::layout::Width;
    /// # use hapto_host::{Audio, AuCodes, Category, MidiOut, PluginInfo};
    /// # use hapto_ump::{EventList, Midi1Message, Midi1Voice, Upgrade};
    ///
    /// struct SynthParams {
    ///     cutoff: Float,
    /// }
    ///
    /// impl Params for SynthParams {
    ///     fn declare(p: &mut Declarer) -> Self {
    ///         SynthParams {
    ///             cutoff: p.add(FloatDecl::new("cutoff", "Cutoff", 20.0..=20_000.0, 1_000.0)),
    ///         }
    ///     }
    /// }
    ///
    /// /// The processor. Learned controllers have written the cutoff by the
    /// /// time it runs.
    /// struct Voices;
    ///
    /// impl Processor for Voices {
    ///     type Layout = StereoOut;
    ///
    ///     fn process(&mut self, _block: Block<'_, StereoOut>) -> Status {
    ///         Status::Sleep
    ///     }
    /// }
    ///
    /// struct Synth {
    ///     parts: Parts,
    ///     params: SynthParams,
    ///     history: History,
    ///     /// What the editor shows beside the cutoff.
    ///     cutoff_learned: bool,
    /// }
    ///
    /// impl Plugin for Synth {
    /// #   const INFO: PluginInfo = PluginInfo {
    /// #       name: "Synth",
    /// #       vendor: "Example",
    /// #       url: "",
    /// #       email: "",
    /// #       description: "",
    /// #       version: "0.1.0",
    /// #       id: "dev.example.synth",
    /// #       vst3_class_id: [0; 16],
    /// #       au_codes: AuCodes { subtype: *b"synt", manufacturer: *b"Exmp" },
    /// #       category: Category::Instrument,
    /// #       features: &[],
    /// #       layouts: &[],
    /// #       midi_input: true,
    /// #       midi_output: false,
    /// #       midi_groups: 1,
    /// #       note_controllers: &[],
    /// #       registered_controllers: &[],
    /// #   };
    ///     type Params = SynthParams;
    ///     type Processor = Voices;
    ///
    ///     fn new(params: SynthParams, mut parts: Parts) -> Self {
    ///         let history = parts.undo(Bound::default());
    ///         parts.midi_learn(Config::default());
    ///         Synth { parts, params, history, cutoff_learned: false }
    ///     }
    ///
    ///     fn activate(&mut self, _setup: &ProcessSetup) -> Voices {
    ///         Voices
    ///     }
    ///
    ///     fn idle(&mut self) {
    ///         let cutoff = self.params.cutoff.id();
    ///         self.cutoff_learned = self.parts.learn().mapping(cutoff).is_some();
    ///     }
    /// }
    ///
    /// // Built and ticked with no host, as a test does: Hapto's tick, then idle.
    /// let (params, parts) = Parts::for_plugin::<Synth>()?;
    /// let driver = Driver::of(&parts);
    /// let mut synth = Synth::new(params, parts);
    /// let mut tick = |synth: &mut Synth| {
    ///     driver.tick();
    ///     synth.idle();
    /// };
    /// let cutoff = synth.params.cutoff.id();
    ///
    /// // The user drags the cutoff on the page: one undo step at the next tick.
    /// synth.parts.ui().write(cutoff, 500.0);
    /// tick(&mut synth);
    /// assert_eq!(synth.history.len(), 1);
    ///
    /// // The user arms learn and turns controller 74, which the host's block
    /// // brings. Learn's audio side runs over the block before the processor,
    /// // as the engine runs it.
    /// # let mut setup = ProcessSetup::new(48_000.0, 1, Width::new(0, 2));
    /// # setup.max_events = 1;
    /// let mut voices = synth.activate(&setup);
    /// let mut learn = driver.learn_audio().expect("learn is on");
    /// synth.parts.learn().arm(cutoff, Takes::CONTROLLER)?;
    /// # let message = Midi1Message::ControlChange { controller: 74, value: 64 };
    /// # let sent = Midi1Voice { group: 0, channel: 0, message }.event(0);
    /// # let mut events = EventList::with_capacity(1);
    /// # Upgrade::new().block(&[sent], &mut events);
    /// # let (mut left, mut right) = ([0.0_f32; 1], [0.0_f32; 1]);
    /// # let mut out = EventList::with_capacity(0);
    /// # let mut channels = [&mut left[..], &mut right[..]];
    /// # let mut midi = hapto_host::midi::MidiList::new();
    /// learn.process(&mut events);
    /// midi.read(&events, 1);
    /// let block = Block::new(Audio::new(&mut channels, 1), midi.midi(), MidiOut::new(&mut out));
    /// voices.process(block);
    /// assert!(!synth.cutoff_learned);
    /// tick(&mut synth);
    /// assert!(synth.cutoff_learned);
    ///
    /// // One tick, and the host's next save holds the mapping.
    /// let block: serde_json::Value = serde_json::from_slice(&synth.parts.saved().save())?;
    /// assert_eq!(block["extra"][SESSION_KEY]["mappings"][0]["target"], "cutoff");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    fn idle(&mut self) {}

    /// Returns an editor for the window a host makes for the plugin, or
    /// `None`, the default, for a plugin the host shows with its own
    /// controls.
    ///
    /// Hapto calls it each time a host asks for a view, on Windows, Linux and
    /// macOS, with the [`EditorParts`] that it keeps for the instance. The
    /// exporter drives the editor apart from the plugin, as [`Editor`] says,
    /// so the editor keeps clones of what it needs, such as
    /// [`EditorParts::ui`] for its writes.
    ///
    /// Thread: main.
    ///
    /// # Examples
    ///
    /// A plugin whose editor writes its gain as a user's, through a clone of
    /// the handle of the editor's parts:
    ///
    /// ```
    /// use std::error::Error;
    ///
    /// use hapto_host::{Editor, EditorParts, ParentWindow, Parts, Plugin, Size};
    /// # use hapto_host::layout::Stereo;
    /// # use hapto_host::{AuCodes, Block, Category, PluginInfo, ProcessSetup, Processor, Status};
    /// use hapto_params::{Declarer, Float, FloatDecl, Params, UiParams};
    ///
    /// struct GainParams {
    ///     gain: Float,
    /// }
    /// # impl Params for GainParams {
    /// #     fn declare(p: &mut Declarer) -> Self {
    /// #         GainParams { gain: p.add(FloatDecl::new("gain", "Gain", -24.0..=24.0, 0.0)) }
    /// #     }
    /// # }
    /// # struct Level;
    /// # impl Processor for Level {
    /// #     type Layout = Stereo;
    /// #     fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
    /// #         Status::Continue
    /// #     }
    /// # }
    ///
    /// /// What the host's window shows: a panel a toolkit would draw.
    /// struct Panel {
    ///     ui: UiParams,
    ///     gain: Float,
    /// }
    ///
    /// impl Editor for Panel {
    ///     fn size(&self) -> Size {
    ///         Size { width: 320, height: 200 }
    ///     }
    ///
    ///     fn open(&mut self, _parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
    ///         Ok(())
    ///     }
    ///
    ///     fn close(&mut self) {}
    ///     fn set_size(&mut self, _size: Size) {}
    ///     fn set_scale(&mut self, _scale: f64) {}
    ///
    ///     fn tick(&mut self) {
    ///         // A drag the toolkit reported: one undo step, told to the host.
    ///         self.ui.write(&self.gain, -6.0);
    ///     }
    /// }
    ///
    /// struct Gain {
    ///     params: GainParams,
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
    ///     type Params = GainParams;
    ///     type Processor = Level;
    ///
    ///     fn new(params: GainParams, _parts: Parts) -> Self {
    ///         Gain { params }
    ///     }
    ///
    ///     fn activate(&mut self, _setup: &ProcessSetup) -> Level {
    ///         Level
    ///     }
    ///
    ///     fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
    ///         let ui = parts.ui().clone();
    ///         Some(Box::new(Panel { ui, gain: self.params.gain.clone() }))
    ///     }
    /// }
    ///
    /// // A host asks for a view, and the exporter asks the plugin, with the
    /// // editor's parts that it made before it handed the plugin the parts.
    /// let (params, parts) = Parts::for_plugin::<Gain>()?;
    /// let editor_parts = EditorParts::of(&parts);
    /// let mut plugin = Gain::new(params, parts);
    /// let mut editor = plugin.editor(&editor_parts).ok_or("an editor")?;
    /// assert_eq!(editor.size(), Size { width: 320, height: 200 });
    /// editor.tick();
    /// assert_eq!(plugin.params.gain.get(), -6.0);
    /// # Ok::<(), Box<dyn Error>>(())
    /// ```
    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        let _ = parts;
        None
    }

    /// The commands that its page calls: the functions of its impl block
    /// that [`commands`](crate::commands) marks, as [`Commands::methods`]
    /// gives them. [`Commands::NONE`], the default, is for a plugin whose page
    /// calls none, and a plugin with a marked block that leaves this out fails
    /// to build.
    ///
    /// A page's call waits for the plugin's next tick, which runs the command
    /// with the plugin borrowed mutably, after Hapto's own tick and before
    /// [`idle`](Self::idle), so idle sees what it did. A plain command returns
    /// at once, and an async one's future runs on Hapto's
    /// [runtime](crate::async_runtime). The standalone app writes the page's
    /// TypeScript for them.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_host::{Commands, Plugin};
    /// # use hapto_host::layout::Stereo;
    /// # use hapto_host::{AuCodes, Block, Category, Parts, PluginInfo, ProcessSetup, Processor, Status};
    /// # struct Through;
    /// # impl Processor for Through {
    /// #     type Layout = Stereo;
    /// #     fn process(&mut self, _block: Block<'_, Stereo>) -> Status { Status::Continue }
    /// # }
    ///
    /// struct Panel {
    ///     clicks: u32,
    /// }
    ///
    /// #[hapto_host::commands]
    /// impl Panel {
    ///     /// Counts a click, and returns how many there have been.
    ///     pub fn click(&mut self) -> u32 {
    ///         self.clicks += 1;
    ///         self.clicks
    ///     }
    /// }
    ///
    /// impl Plugin for Panel {
    /// #   const INFO: PluginInfo = PluginInfo {
    /// #       name: "Panel",
    /// #       vendor: "Example",
    /// #       url: "",
    /// #       email: "",
    /// #       description: "",
    /// #       version: "0.1.0",
    /// #       id: "dev.example.panel",
    /// #       vst3_class_id: [0; 16],
    /// #       au_codes: AuCodes { subtype: *b"panl", manufacturer: *b"Exmp" },
    /// #       category: Category::Effect,
    /// #       features: &[],
    /// #       layouts: &[],
    /// #       midi_input: false,
    /// #       midi_output: false,
    /// #       midi_groups: 1,
    /// #       note_controllers: &[],
    /// #       registered_controllers: &[],
    /// #   };
    ///     const COMMANDS: Commands<Self> = Commands::methods();
    ///     type Params = ();
    ///     type Processor = Through;
    ///
    ///     fn new(_params: (), _parts: Parts) -> Self {
    ///         Panel { clicks: 0 }
    ///     }
    ///
    ///     fn activate(&mut self, _setup: &ProcessSetup) -> Through {
    ///         Through
    ///     }
    /// }
    ///
    /// assert_eq!(Panel::COMMANDS.names().collect::<Vec<_>>(), ["click"]);
    /// ```
    const COMMANDS: Commands<Self> = Commands::NONE;

    /// The values that its page shows and writes: the fields of a struct
    /// that derives [`ValueFields`](crate::ValueFields), as
    /// [`Values::fields`] gives them. [`Values::NONE`], the default, is for a
    /// plugin whose page shows none.
    ///
    /// Its [`editor`](Self::editor) binds the struct with
    /// `hapto_webview::Page::values`, which panics for another struct, and a
    /// page that binds none panics as it becomes the editor. The standalone
    /// app writes the page's TypeScript for them. [`Values`] shows one.
    const VALUES: Values = Values::NONE;

    /// The controllers that the user may replace with others, such as the
    /// plugin's sustain pedal. None by default.
    ///
    /// Learn rewrites the other one's messages into the plugin's own, as
    /// [`Remap`] says, so the processor needs no code for it. The page shows
    /// and teaches each one with `useRemap`, whose keys the standalone app
    /// writes into the page's TypeScript. They do nothing until the plugin
    /// turns learn on ([`Parts::midi_learn`]).
    ///
    /// # Examples
    ///
    /// A piano whose user may teach it which controller is which pedal:
    ///
    /// ```
    #[doc = include_str!("../doc/commands.rs")]
    /// use hapto_host::Plugin;
    /// use hapto_learn::{Config, Remap};
    ///
    /// struct Piano {
    ///     // ...
    /// }
    ///
    /// impl Plugin for Piano {
    ///     const REMAPS: &'static [Remap] = &[
    ///         Remap::new("sustain", 64),
    ///         Remap::new("sostenuto", 66),
    ///         Remap::new("soft", 67),
    ///     ];
    /// #   rest_of_plugin!();
    ///
    ///     fn new(_params: (), mut parts: Parts) -> Self {
    ///         parts.midi_learn(Config::default());
    ///         Piano {}
    ///     }
    ///     // ...
    /// }
    ///
    /// assert_eq!(Piano::REMAPS[0].key(), "sustain");
    /// ```
    #[doc(alias = "sustain")]
    #[doc(alias = "pedal")]
    const REMAPS: &'static [Remap] = &[];

    /// The plugin's presets: the factory presets that it ships, each a saved
    /// block, and what a preset keeps. [`Presets::NONE`], the default, is for a
    /// plugin with no presets.
    ///
    /// A preset loads as a host's block does, through
    /// [`migrate`](Self::migrate), so an old preset loads in a newer plugin.
    /// [`PresetLibrary`](crate::PresetLibrary) says what a load keeps, which
    /// preset is current and where the user's own presets go, and
    /// [`check_presets`](crate::check_presets) loads each factory preset in a
    /// test.
    ///
    /// # Examples
    ///
    /// A synth whose factory presets are files in its `presets` folder, which
    /// MIDI Program Change loads:
    ///
    /// ```
    #[doc = include_str!("../doc/commands.rs")]
    /// use hapto_host::{Plugin, Preset, Presets};
    ///
    /// struct Synth;
    ///
    /// impl Plugin for Synth {
    ///     const PRESETS: Presets = Presets::new(&[
    ///         // include_str!("../presets/init.json") in the plugin's crate.
    ///         Preset::new("Init", r#"{"haptoStateVersion":1,"parameters":{}}"#),
    ///         Preset::new("Warm pad", r#"{"haptoStateVersion":1,"parameters":{}}"#)
    ///             .with_category("Pad"),
    ///     ])
    ///     .with_program_change();
    ///     // ...
    /// #   rest_of_plugin!(Synth);
    /// }
    ///
    /// assert_eq!(Synth::PRESETS.factory()[1].name(), "Warm pad");
    /// ```
    #[doc(alias = "programs")]
    const PRESETS: Presets = Presets::NONE;
}

/// How long a plugin's output can outlast its input.
///
/// # Examples
///
/// ```
/// use hapto_host::Tail;
///
/// /// How long a plugin that reports `tail` keeps sounding, in seconds.
/// fn ring_seconds(tail: Tail, sample_rate: f64) -> Option<f64> {
///     match tail {
///         Tail::None => Some(0.0),
///         Tail::Frames(frames) => Some(f64::from(frames) / sample_rate),
///         Tail::Infinite => None,
///     }
/// }
///
/// assert_eq!(ring_seconds(Tail::Frames(96_000), 48_000.0), Some(2.0));
/// assert_eq!(ring_seconds(Tail::Infinite, 48_000.0), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tail {
    /// Silent input gives silent output at once.
    None,
    /// This many frames at the current sample rate. `u32::MAX`, which the
    /// formats spell as infinite, is answered one frame less.
    Frames(u32),
    /// It may never fall silent: a host keeps processing.
    Infinite,
}

/// The audio-thread half of a plugin.
///
/// [`Plugin::activate`] says why a processor keeps a large buffer on the heap.
///
/// # Examples
///
/// ```
/// use hapto_host::layout::Mono;
/// use hapto_host::{Audio, Block, EventList, Midi, MidiOut, Processor, Status};
///
/// /// A one-pole low-pass: it carries one sample from block to block.
/// struct OnePole {
///     state: f32,
/// }
///
/// impl Processor for OnePole {
///     type Layout = Mono;
///
///     fn process(&mut self, mut block: Block<'_, Mono>) -> Status {
///         for [sample] in block.audio.frames_mut() {
///             self.state += 0.5 * (*sample - self.state);
///             *sample = self.state;
///         }
///         Status::Continue
///     }
///
///     fn reset(&mut self) {
///         self.state = 0.0;
///     }
/// }
///
/// let mut filter = OnePole { state: 0.0 };
/// let mut samples = [1.0_f32; 4];
/// let mut channels = [&mut samples[..]];
/// let mut out = EventList::with_capacity(0);
/// let block = Block::new(Audio::new(&mut channels, 4), Midi::default(), MidiOut::new(&mut out));
/// filter.process(block);
/// assert_eq!(samples, [0.5, 0.75, 0.875, 0.9375]);
/// filter.reset();
/// assert_eq!(filter.state, 0.0);
/// ```
pub trait Processor: Send + 'static {
    /// The main bus's channels, as a type: a [`Bus`](crate::layout::Bus)
    /// for a processor that runs at one width, such as
    /// [`Stereo`](crate::layout::Stereo) or `Bus<4, 4>`, whose frames and
    /// channels are arrays that destructure, or
    /// [`AnyLayout`](crate::layout::AnyLayout) for one that runs at each
    /// width its plugin lists in [`PluginInfo::layouts`].
    type Layout: Layout;

    /// Processes one block: its audio in place, its MIDI in, and any MIDI it
    /// sends (see [`Block`]).
    ///
    /// Audio is in place because a host may hand the same buffers for input
    /// and output, and two Rust slices over the same memory are undefined
    /// behaviour. The exporter therefore copies the input in only when the
    /// host's buffers are separate. Even the first block after activation
    /// allocates nothing.
    ///
    /// Learned controllers have written the parameters before this call, as
    /// the host's automation has: [`Parts::midi_learn`] says how.
    ///
    /// Thread: audio. Never allocates, locks or makes a system call.
    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status;

    /// Clears what the processor carries between blocks (tails, smoothing),
    /// without reallocating.
    ///
    /// The exporter calls it before the next block, after the host stops
    /// processing. A VST3 host's quick deactivation and activation on another
    /// thread than the instance's comes to a call of it too, unless the setup
    /// or the plugin's latency changed, or a session or a preset was loaded,
    /// since the processor was built.
    ///
    /// Thread: audio.
    fn reset(&mut self) {}

    /// Receives a change to one of the plugin's MIDI-CI profiles, with
    /// `offer` as it now stands. The profile turned on or off, changed its
    /// channels while on, or left the plugin's list, which arrives as off.
    /// An initiator's Set Profile On for a profile that is on already comes
    /// too, because a profile's rules may reset at it.
    ///
    /// For a plugin with a [`MIDI_CI`](Plugin::MIDI_CI) identity that takes
    /// MIDI, in a block whose host passes it MIDI-CI and sends the replies
    /// on, as the C interface, the standalone app and Audio Units can, the
    /// engine calls it at the frame of each Set Profile On or Off that an
    /// initiator sends. The call comes between the calls of
    /// [`process`](Self::process) for the frames before the request and
    /// those for its frame and after. So the messages before the request
    /// play before the change, a message at its frame or after plays after
    /// it, and a setting sent right after a Set Profile On follows the reset
    /// that the change makes. A Set Profile On at a channel brings the
    /// channels that it asks for, from 1 to the offer's most. A block takes
    /// this way the first 16 Set Profile On and Off that it carries, for any
    /// device or profile, each of at most 24 bytes, which holds every one
    /// that MIDI-CI version 2 writes.
    ///
    /// [`Plugin::set_profile`] runs at the next tick. Where the plugin
    /// refuses the request, grants another number of channels, or turns
    /// another profile off to make room, the processor gets the offer as the
    /// plugin left it, or the other profile's change, before `process` in
    /// the first block after that tick. An undo is a change of its own, so a
    /// processor whose profile resets when it turns on resets for a refused
    /// request too. A processor whose profiles can't play together turns the
    /// other off itself when one turns on at its frame, and finds the
    /// plugin's change to the other, a tick later, already made.
    ///
    /// Every other change comes before `process` in the first block after
    /// the tick that read it: a change that the plugin makes itself, the
    /// change that a request past a block's 16 makes, and a profile that
    /// leaves the plugin's list. Each change comes once. None comes for the
    /// state that a new processor starts with, which the processor reads
    /// from the plugin in `activate`.
    ///
    /// The processor applies the profile's own rules for a change. When a
    /// profile turns on, the common rules for profiles reset where its
    /// Control Change messages go, and leave it to each profile whether
    /// their values reset too. MPE stops every note and resets its channels
    /// when it turns on or off. The offer carries only the new state, so a
    /// processor that resets the channels that a profile left keeps what it
    /// needs of the old one.
    ///
    /// Thread: audio. Never allocates, locks or makes a system call.
    fn profile(&mut self, offer: &Offer) {
        let _ = offer;
    }

    /// Writes the messages that would set another device to the processor's
    /// state into `report`, for MIDI-CI's MIDI Message Report.
    ///
    /// The engine calls it for a plugin that declares kinds in
    /// [`Plugin::MIDI_REPORT`], in the first block after the tick that read
    /// the inquiry, after [`profile`](Self::profile) and before
    /// [`process`](Self::process), so it reports the state that the block
    /// starts from. The engine sends the report's beginning and end around
    /// what it writes, in MIDI-CI's order, as [`MidiReport`] says, at frame
    /// 0 after the block's other replies and ahead of the plugin's own MIDI.
    /// So nothing of the plugin's own lands inside a report.
    ///
    /// A report goes out whole in one block, in the room that MIDI-CI's
    /// replies have beside the plugin's own MIDI, 1,024 packets that the
    /// block's other replies share. Only what the report keeps takes room,
    /// so a message on a channel or of a kind that the request leaves out
    /// costs nothing. A message counts one packet for a host that takes MIDI
    /// 2.0, and as many as a downgrade makes of it for a host that takes
    /// MIDI 1.0, so a registered controller counts four, and the larger of
    /// the two where the engine can't tell. A report that never fits is
    /// refused with a NAK that ends it, and one that doesn't fit beside the
    /// block's other replies waits for the next block. A processor with more
    /// state than the room holds sends only what is away from its defaults
    /// when [`MidiReport::is_full`] is false, so a report of what changed
    /// fits.
    ///
    /// The default writes nothing, so the report has only its beginning and
    /// its end.
    ///
    /// Thread: audio. Never allocates, locks or makes a system call.
    ///
    /// # Examples
    ///
    /// A synth that reports two controllers of each channel and the notes
    /// that it holds:
    ///
    /// ```
    /// use hapto_host::ci::{Address, ReportKinds, ReportRequest, report};
    /// use hapto_host::layout::Mono;
    /// use hapto_host::midi::controller::{self, Controller};
    /// use hapto_host::midi::{Channel, Group, Key, NoteOn};
    /// use hapto_host::{Block, EventList, MidiReport, Processor, Status};
    ///
    /// /// The controllers that the synth reads on each channel.
    /// const CONTROLS: [Controller<f32>; 2] = [controller::VOLUME, controller::MOD_WHEEL];
    ///
    /// struct Synth {
    ///     /// The value of each of `CONTROLS` on each channel of the first
    ///     /// group.
    ///     controls: [[f32; 2]; 16],
    ///     held: Vec<NoteOn>,
    /// }
    ///
    /// impl Processor for Synth {
    ///     type Layout = Mono;
    ///
    ///     fn process(&mut self, _block: Block<'_, Mono>) -> Status {
    ///         Status::Continue
    ///     }
    ///
    ///     fn report(&self, report: &mut MidiReport<'_>) {
    ///         let group = Group::FIRST;
    ///         for (number, values) in (1..).zip(&self.controls) {
    ///             let channel = Channel::number(number);
    ///             // A report of one channel skips the other fifteen.
    ///             if !report.covers(group, channel) {
    ///                 continue;
    ///             }
    ///             for (control, &value) in CONTROLS.iter().zip(values) {
    ///                 // A full report sends every controller, and one of
    ///                 // what changed only those away from their defaults.
    ///                 if report.is_full() || value != control.default() {
    ///                     report.send(control.message(group, channel, value));
    ///                 }
    ///             }
    ///         }
    ///         for note in &self.held {
    ///             report.send(*note);
    ///         }
    ///     }
    /// }
    ///
    /// let mut synth = Synth {
    ///     controls: [CONTROLS.map(|control| control.default()); 16],
    ///     held: vec![NoteOn::new(Key::A4, 0.5)],
    /// };
    /// synth.controls[0][0] = 0.8;
    /// let kinds = ReportKinds::CONTROL_CHANGE | ReportKinds::NOTES;
    /// let request = ReportRequest::new(Address::FunctionBlock, report::CHANGED, kinds);
    /// let mut sent = EventList::with_capacity(8);
    /// synth.report(&mut MidiReport::new(&request, &mut sent));
    /// // Channel 1's volume, which changed, and the note.
    /// assert_eq!(sent.as_slice().len(), 2);
    /// ```
    fn report(&self, report: &mut MidiReport<'_>) {
        let _ = report;
    }
}
