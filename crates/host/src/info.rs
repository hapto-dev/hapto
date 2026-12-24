//! What a host reads about a plugin before creating it.

#[cfg(doctest)]
mod group_refusals;
#[cfg(all(doctest, feature = "manifest"))]
mod manifest_refusals;
#[cfg(doctest)]
mod note_refusals;
mod registered;
#[cfg(doctest)]
mod registered_refusals;

pub use registered::RegisteredController;
pub(crate) use registered::check_keys;

use crate::layout::{Layout, MAX_CHANNELS, Width};
use crate::{Plugin, Processor};

/// What kind of plugin it is.
///
/// # Examples
///
/// ```
/// use hapto_host::Category;
/// use hapto_host::layout::{Layout, StereoOut};
///
/// // An instrument has no input.
/// let (category, width) = (Category::Instrument, StereoOut::WIDTHS[0]);
/// assert_eq!((category, width.inputs), (Category::Instrument, 0));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// Processes audio.
    Effect,
    /// Makes sound from notes.
    Instrument,
}

/// What a plugin does, finer than its [`Category`]: each exporter lists it
/// in its format's own words, as VST3's subcategories, and as CLAP's
/// features once the planned CLAP exporter is built. More join as plugins
/// need them.
///
/// # Examples
///
/// ```
/// use hapto_host::{Category, Feature};
///
/// // What the example EQ tells a host's plugin browser.
/// const CATEGORY: Category = Category::Effect;
/// const FEATURES: &[Feature] = &[Feature::Equalizer, Feature::Filter];
/// assert_eq!(FEATURES.len(), 2);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Feature {
    /// Measures or displays the signal.
    Analyzer,
    /// Echoes.
    Delay,
    /// Saturation, overdrive, distortion.
    Distortion,
    /// Compressors, limiters, gates, expanders.
    Dynamics,
    /// An equalizer.
    Equalizer,
    /// A filter.
    Filter,
    /// For the master bus.
    Mastering,
    /// Chorus, flanger, phaser, tremolo.
    Modulation,
    /// Changes pitch.
    PitchShift,
    /// Removes noise, clicks or hum.
    Restoration,
    /// Reverb.
    Reverb,
    /// Places sound in space.
    Spatial,
    /// A utility: gain, routing, metering helpers.
    Tools,
    /// Drum sounds.
    Drum,
    /// A piano.
    Piano,
    /// Plays samples.
    Sampler,
    /// A synthesizer.
    Synthesizer,
}

/// The widths a plugin's main bus runs at, the first by default: its
/// processor's [layout](Processor::Layout)'s own, or, for a processor in
/// [`AnyLayout`](crate::layout::AnyLayout), the
/// [`layouts`](PluginInfo::layouts) its info lists.
///
/// Evaluated in a `const` block, as every exporter does, it fails to compile
/// a plugin that lists widths beside a typed layout, lists none for
/// `AnyLayout`, or offers a width of more than [`MAX_CHANNELS`] channels.
///
/// # Panics
///
/// For such a plugin, which is the point.
#[doc(hidden)]
pub const fn widths<P: Plugin>() -> &'static [Width] {
    offered(
        <<P::Processor as Processor>::Layout as Layout>::WIDTHS,
        P::INFO.layouts,
    )
}

/// [`widths`], from a layout's own widths and those an info lists.
const fn offered(typed: &'static [Width], listed: &'static [Width]) -> &'static [Width] {
    let widths = match (typed.is_empty(), listed.is_empty()) {
        (false, true) => typed,
        (true, false) => listed,
        (false, false) => panic!(
            "a processor in a typed layout runs at that layout's own width: \
             list `layouts` only for a processor in `AnyLayout`"
        ),
        (true, true) => panic!(
            "a processor in `AnyLayout` runs at the widths its plugin lists: \
             give `layouts` at least one"
        ),
    };
    let mut index = 0;
    while index < widths.len() {
        if widths[index].channels() > MAX_CHANNELS {
            panic!("a plugin offers a width of more than the 16 channels audio holds");
        }
        index += 1;
    }
    widths
}

/// The width an instance starts at, the first its plugin offers (see
/// [`widths`]). Evaluated in a `const` block, it fails to compile as
/// `widths` does.
///
/// # Panics
///
/// For a plugin `widths` refuses, which is the point.
#[doc(hidden)]
pub const fn first_width<P: Plugin>() -> Width {
    match widths::<P>() {
        [first, ..] => *first,
        [] => panic!("a plugin offers at least one width"),
    }
}

/// A plugin's two Audio Unit codes, four characters each.
///
/// The JUCE adapter's build also takes them as its plugin and manufacturer
/// codes, from which JUCE derives that build's VST3 class id. The fields are
/// named, so the two cannot be swapped unseen.
///
/// # Examples
///
/// ```
/// use hapto_host::AuCodes;
///
/// // Each plugin's own subtype, under the vendor's one manufacturer code.
/// const TONE: AuCodes = AuCodes { subtype: *b"tone", manufacturer: *b"Exmp" };
/// const GATE: AuCodes = AuCodes { subtype: *b"gate", ..TONE };
/// assert_eq!(GATE.manufacturer, TONE.manufacturer);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuCodes {
    /// The plugin's own code, unique among its manufacturer's plugins.
    pub subtype: [u8; 4],
    /// The manufacturer's code, the same for all of its plugins.
    pub manufacturer: [u8; 4],
}

/// A plugin's identity and description, the same for every format.
///
/// A plugin's [`Plugin::INFO`](crate::Plugin::INFO) is one of these, a
/// constant, written by hand as below or by `manifest_info!`, under the
/// `manifest` feature, from the plugin's manifest.
///
/// # Examples
///
/// ```
/// use hapto_host::layout::Width;
/// use hapto_host::{AuCodes, Category, Feature, PluginInfo};
///
/// const INFO: PluginInfo = PluginInfo {
///     name: "Tone",
///     vendor: "Example",
///     url: "https://example.com",
///     email: "",
///     description: "A two-band equalizer.",
///     version: "0.1.0",
///     id: "com.example.tone",
///     // A version 4 UUID, made once for this plugin and never changed.
///     vst3_class_id: 0x8f3c_2a71_5d0e_4b96_a1c4_7e25_d9b0_3f68_u128.to_be_bytes(),
///     au_codes: AuCodes { subtype: *b"tone", manufacturer: *b"Exmp" },
///     category: Category::Effect,
///     features: &[Feature::Equalizer],
///     // For a processor in `AnyLayout`: stereo by default, or mono.
///     layouts: &[Width::STEREO, Width::MONO],
///     midi_input: true,
///     midi_output: false,
///     midi_groups: 1,
///     note_controllers: &[],
///     registered_controllers: &[],
/// };
/// assert_eq!(INFO.layouts[0], Width::STEREO);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluginInfo {
    /// The name hosts list.
    pub name: &'static str,
    /// Who makes it.
    pub vendor: &'static str,
    /// The vendor's web address; empty for none.
    pub url: &'static str,
    /// The vendor's contact address; empty for none.
    pub email: &'static str,
    /// One line on what it does; empty for none.
    pub description: &'static str,
    /// Its version, `major.minor.patch`.
    pub version: &'static str,
    /// A reverse-DNS id, unique to this plugin (`com.vendor.product`): the
    /// JUCE adapter's bundle id, and the id a CLAP build will take. No other
    /// format's id derives from it.
    pub id: &'static str,
    /// The VST3 class id: 16 bytes no other plugin uses, a UUID's in the order
    /// it is written. The VST3 exporter lays them out as each system's VST3
    /// reads a class id, so a host shows the same UUID on every system.
    ///
    /// Make it once from 16 random bytes, such as a version 4 UUID's, and
    /// never change it after release: a host treats a plugin with a new id as
    /// a different plugin, and its sessions lose it.
    pub vst3_class_id: [u8; 16],
    /// The AU codes: the plugin's subtype and its manufacturer's.
    pub au_codes: AuCodes,
    /// What kind of plugin it is.
    pub category: Category,
    /// What it does, finer: for a host's browser.
    pub features: &'static [Feature],
    /// For a processor in [`AnyLayout`](crate::layout::AnyLayout), the
    /// widths its main bus runs at, the first by default; empty for a typed
    /// layout, which runs at its own. A host picks one before activation,
    /// and [`ProcessSetup::layout`](crate::ProcessSetup::layout) reports it.
    ///
    /// The VST3 exporter arranges a bus of one channel as mono and of two as
    /// stereo, and refuses to build a plugin that offers a wider one. The C
    /// interface takes any width up to [`MAX_CHANNELS`].
    pub layouts: &'static [Width],
    /// Whether it takes MIDI input (for MIDI learn, or notes). A
    /// [`MidiSender`](crate::MidiSender) needs it too.
    ///
    /// The C interface and the VST3 exporter take it from their host, and the
    /// standalone app from the computer's inputs. VST3 uses a hidden proxy
    /// parameter for each channel's MIDI 1.0 controllers.
    pub midi_input: bool,
    /// Whether it sends MIDI (a MIDI effect, or MIDI-CI replies), through
    /// [`Block::midi_out`](crate::Block::midi_out).
    ///
    /// The C interface, the VST3 exporter and the Audio Units exporter send it
    /// to their host, and the standalone app to the outputs that its binary
    /// chooses. Without it a processor has no room for MIDI out and loses all
    /// that it sends, and in a debug build its block then panics, so a test
    /// host reports the mistake as a fault.
    ///
    /// On macOS 26.3, AudioToolbox passes at most about 128 messages of a
    /// block from an Audio Unit that it loads out of process, and drops the
    /// rest, so a plugin that sends more in one block loses them there.
    /// MIDI-CI's replies go first, and take up to 96 of them.
    pub midi_output: bool,
    /// How many UMP groups of MIDI it takes and sends, each of 16 channels,
    /// from 1 to 16. `manifest_info!` gives 1 unless it is given.
    ///
    /// Every exporter drops a packet on a group past them, in and out. A
    /// processor that sends one has made a mistake, so in a debug build its
    /// block then panics, and a test host reports the mistake as a fault.
    ///
    /// The VST3 exporter offers an event bus for each group, named Group 1
    /// onward, and the plugin receives and sends each bus's MIDI on its
    /// group. For a plugin that takes MIDI input, each group adds 2,080
    /// hidden proxy parameters, one for each of its channels' MIDI 1.0
    /// controllers, so declare only the groups that the plugin plays. The
    /// standalone app carries the first group alone. A plugin fails to
    /// build if it declares none or more than 16, or more than one without
    /// taking or sending MIDI.
    pub midi_groups: u8,
    /// The MIDI 2.0 per-note controllers that it reads from a note or sends
    /// on one, which a host may then set on a note; empty for none.
    /// `manifest_info!` leaves it empty unless it is given.
    ///
    /// The VST3 exporter lists each one as a note expression, so a host can
    /// set it on a note and receive it when the plugin sends it. Once the
    /// plugin offers a profile that claims one, as the Piano Profile claims
    /// the key position, the exporter lists that one only where the profile
    /// is on, as [`Plugin::profiles`](crate::Plugin::profiles) says. The
    /// exporter drops a per-note controller that the plugin sends without
    /// declaring it, unless one of VST3's six note expressions stands for
    /// it. A plugin fails to build if it declares one but doesn't take MIDI
    /// input, or declares the same controller twice, and each
    /// [`NoteController`] constructor refuses a mistake of its own.
    pub note_controllers: &'static [NoteController],
    /// The MIDI 2.0 registered controllers that it reads through its
    /// parameters, each tied to one parameter by its key, which
    /// [`manifest_info!`](crate::manifest_info) leaves empty unless it is
    /// given.
    ///
    /// Each one moves its parameter in every format: the VST3 exporter lists
    /// it through `IMidiMapping2`, so a host that reads the list sends it to
    /// its parameter at full resolution, and the engine moves the parameter
    /// itself wherever the controller reaches the plugin's MIDI and takes the
    /// message out of the block, as [`RegisteredController`] says. Once the
    /// plugin offers a profile that claims one, as the Piano Profile claims
    /// the lid's position, it moves its parameter only where the profile is
    /// on, as [`Plugin::profiles`](crate::Plugin::profiles) says.
    ///
    /// A plugin fails to build if it declares one but doesn't take MIDI
    /// input, declares the same controller twice, or ties two controllers to
    /// one parameter. [`RegisteredController::new`] refuses a mistake of its
    /// own. Parameters are declared as an instance is built, so only then can
    /// a key be checked. No instance is built, in any format, when a key
    /// names no parameter that the plugin declares, and Hapto writes a line
    /// that names each such controller and its key.
    pub registered_controllers: &'static [RegisteredController],
}

/// A MIDI 2.0 per-note controller that a plugin reads from a note or sends
/// on one, which it declares in [`PluginInfo::note_controllers`].
///
/// A registered controller is one that MIDI 2.0 defines, under its number,
/// and reaches the plugin as [`Message::NoteControl`]. An assignable
/// controller is the plugin's own, under the plugin's title, and reaches the
/// plugin as [`Message::NoteAssignable`].
///
/// `hapto-midi`'s [`Poly`] keeps a note's registered controllers, other than
/// the positions (12 to 15). A voice reads one with [`Expression::get`] under
/// the control change of the same number, such as [`controller::MOD_WHEEL`]
/// for 1. The pitch (3) comes as [`Message::NotePitch`] and is the note's
/// pitch. `Poly` keeps no assignable controller, so a plugin that declares
/// one, or a position, reads it from the message in its own MIDI loop.
///
/// The VST3 exporter lists each one as a note expression after the six that
/// it lists for every plugin that takes MIDI: the volume, the pan, the
/// tuning, the vibrato, the expression and the brightness. Those six stand
/// for registered controllers 7, 10, 3, 77, 11 and 74, so a declaration of
/// one of these adds nothing in VST3.
///
/// [`Message::NoteControl`]: crate::Message::NoteControl
/// [`Message::NoteAssignable`]: crate::Message::NoteAssignable
/// [`Message::NotePitch`]: crate::Message::NotePitch
/// [`Poly`]: hapto_midi::Poly
/// [`Expression::get`]: hapto_midi::Expression::get
/// [`controller::MOD_WHEEL`]: hapto_midi::controller::MOD_WHEEL
///
/// # Examples
///
/// ```
/// use hapto_host::NoteController;
///
/// // A bowed string's bow pressure, its bow position, which rests at the
/// // centre, and MIDI 2.0's playing position.
/// const READS: &[NoteController] = &[
///     NoteController::assignable(0, "Bow Pressure"),
///     NoteController::assignable(1, "Bow Position").with_default(0.5),
///     NoteController::registered(12),
/// ];
/// assert_eq!(READS[2].title(), "Playing Position");
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteController {
    address: NoteAddress,
    title: &'static str,
    /// The value it rests at, from 0 to 1, or `None` for the pitch, which
    /// rests at its note's own.
    default: Option<f32>,
}

// Its constructors refuse a default that isn't from 0 to 1, so the default is
// never NaN and equality is total.
impl Eq for NoteController {}

/// Which per-note controller a [`NoteController`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoteAddress {
    /// A registered controller, by its number.
    Registered(u8),
    /// An assignable controller, by its index.
    Assignable(u8),
}

impl NoteController {
    /// Returns registered per-note controller `number`, under its name in
    /// MIDI 2.0, which [`per_note_name`] gives, resting where
    /// [`per_note_default`] says. The pitch (3) rests at its note's own
    /// pitch, so MIDI-CI's controller lists give no default for it.
    ///
    /// [`per_note_name`]: crate::midi::controller::per_note_name
    /// [`per_note_default`]: crate::midi::controller::per_note_default
    ///
    /// # Panics
    ///
    /// If MIDI 2.0 reserves `number`. In a plugin's `INFO` the panic is a
    /// compile error.
    pub const fn registered(number: u8) -> NoteController {
        let Some(title) = hapto_midi::controller::per_note_name(number) else {
            panic!(
                "MIDI 2.0 reserves this registered per-note controller's number, \
                 so declare an assignable controller instead"
            );
        };
        NoteController {
            address: NoteAddress::Registered(number),
            title,
            default: hapto_midi::controller::per_note_default(number),
        }
    }

    /// Returns assignable per-note controller `index`, the plugin's own,
    /// under `title`, resting at 0.
    ///
    /// # Panics
    ///
    /// If `title` is empty. In a plugin's `INFO` the panic is a compile
    /// error.
    pub const fn assignable(index: u8, title: &'static str) -> NoteController {
        if title.is_empty() {
            panic!("an assignable per-note controller needs a title for a host to show");
        }
        NoteController {
            address: NoteAddress::Assignable(index),
            title,
            default: Some(0.0),
        }
    }

    /// Returns the same controller resting at `default`, from 0 to 1. A
    /// controller that rests at the centre (0.5) moves either way, so a host
    /// draws it about the centre.
    ///
    /// # Panics
    ///
    /// If `default` isn't from 0 to 1. In a plugin's `INFO` the panic is a
    /// compile error.
    #[must_use]
    pub const fn with_default(self, default: f32) -> NoteController {
        if !(default >= 0.0 && default <= 1.0) {
            panic!("a per-note controller rests at a value from 0 to 1");
        }
        NoteController {
            default: Some(default),
            ..self
        }
    }

    /// Returns the title that a host shows for it.
    pub const fn title(&self) -> &'static str {
        self.title
    }

    /// Returns which per-note controller it is.
    pub(crate) const fn address(&self) -> NoteAddress {
        self.address
    }

    /// Returns the value it rests at, from 0 to 1, or `None` for the pitch,
    /// which rests at its note's own.
    pub(crate) const fn default(&self) -> Option<f32> {
        self.default
    }
}

impl NoteAddress {
    /// Returns whether `self` and `other` are the same controller, as `==`
    /// does where a `const fn` can't call it.
    const fn is(self, other: NoteAddress) -> bool {
        match (self, other) {
            (NoteAddress::Registered(one), NoteAddress::Registered(two))
            | (NoteAddress::Assignable(one), NoteAddress::Assignable(two)) => one == two,
            _ => false,
        }
    }
}

/// Checks plugin `P`'s [`midi_groups`](PluginInfo::midi_groups),
/// [`note_controllers`](PluginInfo::note_controllers) and
/// [`registered_controllers`](PluginInfo::registered_controllers) by the
/// rules that the fields state and that hold while compiling, its
/// [`PRESETS`](Plugin::PRESETS) as [`Presets`](crate::Presets) says, and
/// its [`CONTROLLERS`](Plugin::CONTROLLERS) as `CONTROLLERS` says. Every
/// exporter evaluates it in a `const` block, so a plugin that breaks one fails
/// to compile.
///
/// # Panics
///
/// If `P` breaks a rule.
#[doc(hidden)]
pub const fn check_info<P: Plugin>() {
    let midi = P::INFO.midi_input || P::INFO.midi_output;
    check_groups(P::INFO.midi_groups, midi);
    check(P::INFO.midi_input, P::INFO.note_controllers);
    registered::check_registered(P::INFO.midi_input, P::INFO.registered_controllers);
    crate::presets::check_declared(P::PRESETS, P::INFO.midi_input);
    crate::controllers::check_controllers(
        P::INFO.midi_input,
        P::MIDI_CI.is_some(),
        P::CONTROLLERS,
        P::INFO.registered_controllers,
    );
}

/// Checks `groups` by the rules of [`PluginInfo::midi_groups`], for a
/// plugin that takes or sends MIDI if `midi`.
const fn check_groups(groups: u8, midi: bool) {
    if groups == 0 || groups > 16 {
        panic!("a plugin takes 1 to 16 groups of MIDI, so set `midi_groups` to one of them");
    }
    if groups > 1 && !midi {
        panic!(
            "a plugin with more than one group of MIDI takes or sends it, \
             so set `midi_input` or `midi_output`, or set `midi_groups` to 1"
        );
    }
}

/// Checks `controllers` by the rules of [`PluginInfo::note_controllers`],
/// for a plugin that takes MIDI input if `midi_input`.
const fn check(midi_input: bool, controllers: &[NoteController]) {
    if !midi_input && !controllers.is_empty() {
        panic!("a plugin reads per-note controllers from MIDI, so set `midi_input`");
    }
    let mut index = 0;
    while index < controllers.len() {
        let mut earlier = 0;
        while earlier < index {
            if controllers[earlier].address.is(controllers[index].address) {
                panic!(
                    "a plugin declares the same per-note controller twice, \
                     so remove one of the two from `note_controllers`"
                );
            }
            earlier += 1;
        }
        index += 1;
    }
}

impl PluginInfo {
    /// Its VST3 subcategories, in the SDK's words: its category, then each
    /// feature ("Fx", "EQ"). The VST3 exporter joins them with `|`, and the
    /// JUCE adapter's build hands them to JUCE, which does the same.
    #[cfg(any(feature = "vst3", feature = "cabi"))]
    pub(crate) fn vst3_categories(&self) -> Vec<&'static str> {
        let first = match self.category {
            Category::Effect => "Fx",
            Category::Instrument => "Instrument",
        };
        std::iter::once(first)
            .chain(
                self.features
                    .iter()
                    .map(|&feature| vst3_subcategory(feature, self.category)),
            )
            .collect()
    }
}

/// The VST3 subcategory of a feature, in a plugin of `category`.
#[cfg(any(feature = "vst3", feature = "cabi"))]
fn vst3_subcategory(feature: Feature, category: Category) -> &'static str {
    match feature {
        Feature::Analyzer => "Analyzer",
        Feature::Delay => "Delay",
        Feature::Distortion => "Distortion",
        Feature::Dynamics => "Dynamics",
        Feature::Equalizer => "EQ",
        Feature::Filter => "Filter",
        Feature::Mastering => "Mastering",
        Feature::Modulation => "Modulation",
        Feature::PitchShift => "Pitch Shift",
        Feature::Restoration => "Restoration",
        Feature::Reverb => "Reverb",
        Feature::Spatial => "Spatial",
        Feature::Tools => "Tools",
        // The SDK's names differ: `Fx|Drums` and `Instrument|Drum`.
        Feature::Drum if category == Category::Effect => "Drums",
        Feature::Drum => "Drum",
        Feature::Piano => "Piano",
        Feature::Sampler => "Sampler",
        Feature::Synthesizer => "Synth",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Stereo;

    #[cfg(any(feature = "vst3", feature = "cabi"))]
    #[test]
    fn drums_are_named_as_the_sdk_names_them() {
        assert_eq!(vst3_subcategory(Feature::Drum, Category::Effect), "Drums");
        assert_eq!(
            vst3_subcategory(Feature::Drum, Category::Instrument),
            "Drum"
        );
        assert_eq!(vst3_subcategory(Feature::Equalizer, Category::Effect), "EQ");
    }

    // An exporter evaluates `widths` while compiling, where these panics
    // fail the build; called at run time, each is the test's.

    #[test]
    #[should_panic(expected = "list `layouts` only for a processor in `AnyLayout`")]
    fn widths_listed_beside_a_typed_layout_are_refused() {
        let _ = offered(Stereo::WIDTHS, &[Width::STEREO, Width::MONO]);
    }

    #[test]
    #[should_panic(expected = "give `layouts` at least one")]
    fn any_layout_with_no_width_listed_is_refused() {
        let _ = offered(&[], &[]);
    }

    #[test]
    #[should_panic(expected = "more than the 16 channels audio holds")]
    fn a_width_of_more_channels_than_audio_holds_is_refused() {
        const TOO_WIDE: &[Width] = &[Width::STEREO, Width::new(2, MAX_CHANNELS + 1)];
        let _ = offered(&[], TOO_WIDE);
    }

    #[test]
    fn a_registered_note_controller_takes_its_name_and_rest_from_its_number() {
        let balance = NoteController::registered(8);
        assert_eq!((balance.title(), balance.default()), ("Balance", Some(0.5)));
        assert_eq!(NoteController::registered(11).default(), Some(1.0));
        // The pitch rests at its note's own, which no one value holds.
        let pitch = NoteController::registered(3);
        assert_eq!(pitch.default(), None);
        assert_eq!(pitch.with_default(0.5).default(), Some(0.5));
        let pressure = NoteController::assignable(0, "Bow Pressure");
        assert_eq!(pressure.address(), NoteAddress::Assignable(0));
        assert_eq!(pressure.default(), Some(0.0));
        assert_eq!(pressure.with_default(0.5).default(), Some(0.5));
    }

    // An exporter evaluates `check_info` while compiling, and a plugin's
    // info builds its controllers there, so these panics fail the build, as
    // the doc tests in `note_refusals.rs` and `group_refusals.rs` show.

    #[test]
    #[should_panic(expected = "MIDI 2.0 reserves this registered per-note controller's number")]
    fn a_registered_note_controller_that_midi_2_0_reserves_is_refused() {
        let _ = NoteController::registered(64);
    }

    #[test]
    #[should_panic(expected = "needs a title for a host to show")]
    fn an_assignable_note_controller_without_a_title_is_refused() {
        let _ = NoteController::assignable(5, "");
    }

    #[test]
    #[should_panic(expected = "rests at a value from 0 to 1")]
    fn a_note_controller_that_rests_at_no_value_is_refused() {
        let _ = NoteController::assignable(5, "Bow Pressure").with_default(f32::NAN);
    }

    #[test]
    #[should_panic(expected = "so set `midi_input`")]
    fn note_controllers_without_midi_input_are_refused() {
        check(false, &[NoteController::registered(12)]);
    }

    #[test]
    #[should_panic(expected = "the same per-note controller twice")]
    fn a_note_controller_declared_twice_is_refused() {
        // The two are the last pair, side by side.
        let twice = [
            NoteController::registered(3),
            NoteController::assignable(3, "Bow Pressure"),
            NoteController::assignable(3, "Bow Position"),
        ];
        check(true, &twice);
    }

    #[test]
    fn a_registered_and_an_assignable_controller_of_one_number_are_two() {
        let both = [
            NoteController::registered(12),
            NoteController::assignable(12, "Bow Pressure"),
        ];
        check(true, &both);
    }

    #[test]
    fn a_plugin_that_takes_no_midi_may_declare_no_note_controller() {
        check(false, &[]);
    }

    #[test]
    fn a_plugin_takes_1_to_16_groups_of_midi() {
        check_groups(1, false);
        check_groups(16, true);
    }

    #[test]
    #[should_panic(expected = "a plugin takes 1 to 16 groups of MIDI")]
    fn no_group_of_midi_is_refused() {
        check_groups(0, true);
    }

    #[test]
    #[should_panic(expected = "a plugin takes 1 to 16 groups of MIDI")]
    fn more_than_16_groups_of_midi_are_refused() {
        check_groups(17, true);
    }

    #[test]
    #[should_panic(expected = "a plugin with more than one group of MIDI takes or sends it")]
    fn more_than_one_group_without_midi_is_refused() {
        check_groups(2, false);
    }
}
