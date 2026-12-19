//! The messages between the native side and the page.

use serde::de::{self, Unexpected};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
#[cfg(feature = "typescript")]
use ts_rs::TS;

mod presets;

pub use presets::{PresetEntry, PresetKind, PresetReason, PresetRef, PresetsState};

/// The protocol's version. It changes whenever a message changes shape, and
/// whenever text that decoded before decodes otherwise or is refused. The page
/// sends the version it was built against in [`PageMessage::Ready`].
///
/// A rejected page drops its writes and rejects its calls from then on. The
/// [crate overview](crate) describes the handshake. A test fails when the
/// message shapes change and this does not (`tests/protocol_version.rs`); a
/// change to what decodes has no such test, so it is raised by hand.
pub const PROTOCOL_VERSION: u32 = 9;

/// A message from the page.
///
/// Decode with [`PageMessage::decode`], which lets a `ready` carry unknown
/// fields. Deserializing the type directly refuses them there too.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{PageMessage, Position};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let set = PageMessage::decode(r#"{"type":"set","param":"mix","normalized":0.75}"#)?;
/// let normalized = Position::new(0.75).ok_or("in range")?;
/// assert_eq!(set, PageMessage::Set { param: "mix".into(), normalized });
///
/// // A field this version does not know is refused, so a changed message
/// // cannot slip past a native side of the same version.
/// assert!(PageMessage::decode(r#"{"type":"gestureEnd","param":"mix","x":1}"#).is_err());
///
/// // Except in a `ready`, so a newer page can always say which version it
/// // speaks, and be told this side's.
/// let ready = PageMessage::decode(r#"{"type":"ready","protocol":9,"features":[]}"#)?;
/// assert_eq!(ready, PageMessage::Ready { protocol: 9 });
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum PageMessage {
    /// The page's listeners are in place.
    ///
    /// The native side answers with a [`NativeMessage::Snapshot`] when
    /// `protocol` is its own version and with a [`NativeMessage::Reject`] when
    /// it is not. A page may send it again until it is answered.
    Ready {
        /// The [`PROTOCOL_VERSION`] the page was generated against.
        protocol: u32,
    },
    /// A control starts changing a parameter (a pointer goes down). Several
    /// open gestures on one parameter reach the host as one.
    GestureBegin {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
    },
    /// Sets a parameter, inside a gesture or as a one-shot edit. The native
    /// side answers with a [`NativeMessage::Param`], changed or not, so the
    /// page learns the snapped value of its own write.
    Set {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
        /// The position, 0 to 1. Rust snaps it to the parameter's range.
        /// Decoding refuses a position outside 0 to 1.
        #[cfg_attr(feature = "typescript", ts(type = "number"))]
        normalized: Position,
    },
    /// The control is done (pointer up or cancelled). The native side answers
    /// with a [`NativeMessage::Param`] carrying the store after the close,
    /// which may hold a host write or a restore that landed during the drag.
    GestureEnd {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
    },
    /// Moves a parameter by `steps` of its own step
    /// ([`Kind::step_by`](hapto_params::Kind::step_by)), inside a gesture or
    /// as a write of its own, as a `set` does. The native side answers as it
    /// answers a `set`.
    Step {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
        /// How many steps: up when positive, down when negative.
        steps: i32,
    },
    /// Sets a parameter to its default, as a `set` does, and is answered as
    /// a `set` is.
    Reset {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
    },
    /// Sets a parameter from text that a user typed, read as
    /// [`ParamDecl::parse_real`](hapto_params::ParamDecl::parse_real) reads
    /// it, through the declaration's own parse where it has one, as a `set`
    /// does. Text that it cannot read leaves the parameter as it is.
    /// Answered as a `set` is.
    Enter {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
        /// The text, such as "-6 dB" or a choice's label.
        text: String,
    },
    /// Calls a command; the native side answers with a
    /// [`NativeMessage::Reply`] carrying the same `call`.
    Invoke {
        /// Chosen by the page, unique among its calls still waiting.
        call: u32,
        /// The command's name.
        command: String,
        /// The command's arguments. Absent decodes as null: JSON drops an
        /// `undefined` field.
        #[serde(default)]
        #[cfg_attr(feature = "typescript", ts(type = "unknown"))]
        args: serde_json::Value,
    },
    /// Stores a value the plugin binds for its page, as the user. The native
    /// side answers with a [`NativeMessage::Value`], stored or not, so the
    /// page ends on what the plugin holds.
    SetValue {
        /// The value's key, as the plugin binds it
        /// ([`BoundValues::value`](crate::BoundValues::value)).
        key: String,
        /// The value, as serde reads the bound value's type. Absent decodes
        /// as null: JSON drops an `undefined` field.
        #[serde(default)]
        #[cfg_attr(feature = "typescript", ts(type = "unknown"))]
        value: serde_json::Value,
    },
    /// Arms MIDI learn on a parameter, so the next controller that arrives
    /// drives it. The native side answers with a [`NativeMessage::Param`],
    /// armed or not, because a plugin without learn, or a parameter
    /// declared without learn, arms nothing.
    Learn {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
    },
    /// Forgets the controller that drives a parameter, and stops learn
    /// waiting for one on it. Answered as a `learn` is.
    Forget {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
    },
    /// Stops learn waiting for a controller on a parameter, which keeps the
    /// one that drives it. Learn that waits on anything else goes on waiting.
    /// Answered as a `learn` is.
    CancelLearn {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
    },
    /// Arms MIDI learn on a remap, so the next controller that arrives plays
    /// it. The native side answers with a [`NativeMessage::Remap`], armed or
    /// not, because a plugin with learn off arms nothing.
    LearnRemap {
        /// The remap's key (`Remap::key`).
        remap: String,
    },
    /// Gives a remap its own controller back, not reversed, and stops learn
    /// waiting for one on it. Answered as a `learnRemap` is.
    ForgetRemap {
        /// The remap's key (`Remap::key`).
        remap: String,
    },
    /// Stops learn waiting for a controller on a remap, which keeps the one
    /// that plays it. Learn that waits on anything else goes on waiting.
    /// Answered as a `learnRemap` is.
    CancelLearnRemap {
        /// The remap's key (`Remap::key`).
        remap: String,
    },
    /// Reverses the values of the controller that plays a remap, or stops
    /// reversing them. Answered as a `learnRemap` is.
    ReverseRemap {
        /// The remap's key (`Remap::key`).
        remap: String,
        /// Whether they're reversed.
        reversed: bool,
    },
    /// Opens a parameter's native menu at a point of the page. Where the
    /// host offers a menu for the parameter, it is the host's own, with the
    /// host's items first. Elsewhere it is the system's. Learn and Forget
    /// come next, then the page's own `items`. The native side runs any other
    /// item itself, and answers with a
    /// [`NativeMessage::MenuChosen`] when the user chooses one of `items`.
    Menu {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
        /// The point's distance from the page's left edge, in CSS pixels.
        x: f64,
        /// The point's distance from the page's top edge, in CSS pixels.
        y: f64,
        /// The page's own items, after the native side's. Absent decodes
        /// as none.
        #[serde(default)]
        items: Vec<MenuItem>,
    },
    /// Asks for the items of a parameter's menu besides the page's own, for
    /// a page that draws its own menu. The native side answers with a
    /// [`NativeMessage::MenuItems`].
    ListMenu {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
    },
    /// Runs one of the items that a [`NativeMessage::MenuItems`] listed for
    /// a parameter.
    Choose {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
        /// The item's `id`, as the list gave it.
        item: String,
    },
    /// Loads a preset. The native side answers with a
    /// [`NativeMessage::Reply`] carrying the same `call`, after the presets'
    /// new state, and `null` when it loaded.
    LoadPreset {
        /// Chosen by the page, unique among its calls still waiting, as an
        /// `invoke`'s is.
        call: u32,
        /// The preset.
        preset: PresetRef,
    },
    /// Saves the state as the user's preset `name`, replacing one of that
    /// name. Answered as a `loadPreset` is.
    SavePreset {
        /// As a `loadPreset`'s.
        call: u32,
        /// The preset's name.
        name: String,
    },
    /// Renames the user's preset `name` to `to`. Answered as a `loadPreset`
    /// is.
    RenamePreset {
        /// As a `loadPreset`'s.
        call: u32,
        /// The preset's name.
        name: String,
        /// Its new name.
        to: String,
    },
    /// Deletes the user's preset `name`. Answered as a `loadPreset` is.
    DeletePreset {
        /// As a `loadPreset`'s.
        call: u32,
        /// The preset's name.
        name: String,
    },
}

/// A message to the page.
///
/// A bound value, a command's result, a channel's message and an event each
/// carry the JSON text that serde wrote for the plugin's value, which
/// [`encode`](Self::encode) copies as it is. So an `f32` reaches the page as
/// its own shortest text, such as `-23.4`, whichever of them carries it.
///
/// Two messages are equal when they are the same JSON, as two
/// `serde_json::Value`s compare, whatever the spacing of the text or the
/// order of an object's keys in it. Each value that a message carries as
/// text is compared on its own, so two replies are equal when their calls
/// and their [`CallResult`]s are. A whole number past 64 bits compares as
/// the nearest `f64`, as the page reads it, so two different ones can be
/// equal. Text that `serde_json` can't read back, such as a value 128 levels
/// deep or more, equals only the same text.
///
/// Decoding a message parses each such value and writes its text again, so
/// an object's keys come back in the order that a `serde_json::Value` keeps
/// them, which is sorted.
///
/// These rules hold while no crate in the build turns on `serde_json`'s
/// `preserve_order` or `arbitrary_precision` feature, which Cargo would turn
/// on for Hapto too. With `preserve_order`, a decoded object keeps its keys
/// in the order of the text, and with `arbitrary_precision`, two numbers are
/// equal only when their texts are, so `-234e-1` no longer equals `-23.4`.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{LearnState, NativeMessage, ParamState, Position};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let message = NativeMessage::Param {
///     state: ParamState {
///         param: "gain".into(),
///         normalized: Position::new(0.5).ok_or("in range")?,
///         text: "0.0 dB".into(),
///         learn: LearnState::Off,
///         controller: None,
///     },
/// };
/// assert_eq!(
///     message.encode(),
///     r#"{"type":"param","state":{"param":"gain","normalized":0.5,"text":"0.0 dB","learn":"off"}}"#,
/// );
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum NativeMessage {
    /// The answer to a [`PageMessage::Ready`] of the native side's own
    /// version: every parameter as it is now.
    Snapshot {
        /// The native side's [`PROTOCOL_VERSION`].
        protocol: u32,
        /// Every parameter, in declaration order.
        params: Vec<ParamState>,
        /// Every value the plugin binds for its page, in the order it bound
        /// them.
        values: Vec<ValueState>,
        /// Every remap, in the order that the plugin names them. Absent when
        /// there are none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(feature = "typescript", ts(optional = nullable))]
        remaps: Vec<RemapState>,
        /// The plugin's presets. Absent for a plugin without presets.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "typescript", ts(optional))]
        presets: Option<PresetsState>,
    },
    /// The answer to a [`PageMessage::Ready`] of a version the native side
    /// cannot serve. The page fails: it stops sending and rejects its calls.
    Reject {
        /// The native side's [`PROTOCOL_VERSION`].
        protocol: u32,
        /// Why, for a developer.
        message: String,
    },
    /// A parameter's state, after a change or in answer to a write.
    ///
    /// The native side sends one after a change by any origin (the host, undo,
    /// a learned controller, another control on the page), and in answer to
    /// every [`PageMessage::Set`] and [`PageMessage::GestureEnd`], changed or
    /// not.
    Param {
        /// Its new state.
        state: ParamState,
    },
    /// A bound value's state, after a change or in answer to a write.
    ///
    /// The native side sends one after a change by any origin (a load, undo,
    /// the plugin's own write, another surface), and in answer to every
    /// [`PageMessage::SetValue`], stored or not.
    Value {
        /// Its new state.
        state: ValueState,
    },
    /// A remap's state, after a change or in answer to a message about it.
    ///
    /// The native side sends one after a change by any origin (the page, a
    /// load, the plugin's own code, another target that took its controller),
    /// and in answer to every message about the remap, changed or not.
    Remap {
        /// Its new state.
        state: RemapState,
    },
    /// The answer to an [`PageMessage::Invoke`].
    Reply {
        /// The `call` of the invoke this answers.
        call: u32,
        /// What the command returned.
        result: CallResult,
    },
    /// A message that a command sent through one of the page's channels,
    /// which the page hands to the channel's `onmessage`.
    Channel {
        /// The page's number for the channel, as the call's arguments named
        /// it.
        channel: u32,
        /// The message.
        #[serde(deserialize_with = "json_text")]
        #[cfg_attr(feature = "typescript", ts(type = "unknown"))]
        message: Box<RawValue>,
    },
    /// The end of one of the page's channels, which the native side no longer
    /// holds, so the page frees it.
    ChannelEnd {
        /// The page's number for the channel.
        channel: u32,
    },
    /// Something happened that has no current value to hold (a learn
    /// captured a controller, a preset finished loading).
    Event {
        /// The event's name.
        name: String,
        /// The event's data.
        #[serde(deserialize_with = "json_text")]
        #[cfg_attr(feature = "typescript", ts(type = "unknown"))]
        payload: Box<RawValue>,
    },
    /// The page's own item that the user chose in a parameter's menu,
    /// which the page then runs.
    MenuChosen {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
        /// The item's `id`, as the page gave it.
        item: String,
    },
    /// The answer to a [`PageMessage::ListMenu`]: the items of the
    /// parameter's menu besides the page's own, each of which a
    /// [`PageMessage::Choose`] runs.
    MenuItems {
        /// The parameter's key (`ParamDecl::key`).
        param: String,
        /// The items, in the menu's order.
        items: Vec<MenuItem>,
    },
    /// The presets' state, after the list, the current preset or whether
    /// it is modified changed, by any origin: the page, a host's program
    /// list, MIDI or the plugin's own code.
    Presets {
        /// Its new state.
        state: PresetsState,
    },
}

impl PartialEq for NativeMessage {
    fn eq(&self, other: &Self) -> bool {
        // Each text is compared on its own, because the levels that a message
        // adds around a value can take it past the depth that `serde_json`
        // reads.
        match (self, other) {
            (
                NativeMessage::Snapshot {
                    protocol,
                    params,
                    values,
                    remaps,
                    presets,
                },
                NativeMessage::Snapshot {
                    protocol: other_protocol,
                    params: other_params,
                    values: other_values,
                    remaps: other_remaps,
                    presets: other_presets,
                },
            ) => {
                (protocol, params, values, remaps, presets)
                    == (
                        other_protocol,
                        other_params,
                        other_values,
                        other_remaps,
                        other_presets,
                    )
            }
            (NativeMessage::Value { state }, NativeMessage::Value { state: other }) => {
                state == other
            }
            (
                NativeMessage::Reply { call, result },
                NativeMessage::Reply {
                    call: other_call,
                    result: other_result,
                },
            ) => (call, result) == (other_call, other_result),
            (
                NativeMessage::Channel { channel, message },
                NativeMessage::Channel {
                    channel: other_channel,
                    message: other_message,
                },
            ) => channel == other_channel && same_json(message.get(), other_message.get()),
            (
                NativeMessage::Event { name, payload },
                NativeMessage::Event {
                    name: other_name,
                    payload: other_payload,
                },
            ) => name == other_name && same_json(payload.get(), other_payload.get()),
            // The other variants carry no text, and two different variants
            // never encode to the same JSON, so a variant added later is
            // compared correctly too.
            _ => same_json(&self.encode(), &other.encode()),
        }
    }
}

/// A parameter as the page shows it.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{LearnState, ParamState, Position};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// // The page gets the position and the text Rust formatted, never the range.
/// let state = ParamState {
///     param: "gain".into(),
///     normalized: Position::new(0.75).ok_or("in range")?,
///     text: "6.0 dB".into(),
///     learn: LearnState::Learned,
///     controller: Some("CC 20 on channel 2".into()),
/// };
/// assert_eq!(state.text, "6.0 dB");
///
/// // A position is 0 to 1 by its type, so a NaN cannot reach the page.
/// assert!(Position::new(f64::NAN).is_none());
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParamState {
    /// The parameter's key (`ParamDecl::key`).
    pub param: String,
    /// Its position, 0 to 1.
    #[cfg_attr(feature = "typescript", ts(type = "number"))]
    pub normalized: Position,
    /// Its value as text, in its unit ("-6.0 dB").
    pub text: String,
    /// Its MIDI learn.
    pub learn: LearnState,
    /// The name of the controller that drives it, such as "CC 20 on channel 2".
    ///
    /// Absent while no controller drives it. While learn waits for another
    /// controller, it names the one that drives the parameter until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub controller: Option<String>,
}

/// A parameter's or a remap's MIDI learn, as the page shows it.
///
/// # Examples
///
/// ```
/// use hapto_bridge::LearnState;
///
/// assert_eq!(LearnState::default(), LearnState::Off);
/// assert_eq!(serde_json::to_string(&LearnState::Armed)?, r#""armed""#);
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(rename_all = "camelCase")]
pub enum LearnState {
    /// No controller drives it, or a remap's own controller plays it.
    #[default]
    Off,
    /// Learn waits for the next controller, which will then drive it.
    Armed,
    /// A controller drives it.
    Learned,
    /// Learn can't drive it, because the plugin has learn off or the
    /// parameter is declared without learn.
    Unavailable,
}

/// A remap as the page shows it: a controller that the plugin reads, such as
/// its sustain pedal, and that the user may replace with another one.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{LearnState, NativeMessage, RemapState};
///
/// // A sustain pedal that the user has taught no controller.
/// let message = NativeMessage::Remap {
///     state: RemapState {
///         remap: "sustain".into(),
///         learn: LearnState::Off,
///         controller: Some("CC 64".into()),
///         reversed: false,
///     },
/// };
/// assert_eq!(
///     message.encode(),
///     r#"{"type":"remap","state":{"remap":"sustain","learn":"off","controller":"CC 64","reversed":false}}"#,
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemapState {
    /// The remap's key (`Remap::key`).
    pub remap: String,
    /// Its MIDI learn, which is `learned` while a controller other than its
    /// own plays it.
    pub learn: LearnState,
    /// The name of the controller that plays it, its own one included, such
    /// as "CC 64" or "CC 4 on channel 2".
    ///
    /// Absent while none does, because another target has its own controller.
    /// While learn waits for another controller, it names the one that
    /// plays the remap until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub controller: Option<String>,
    /// Whether the controller's values are reversed.
    pub reversed: bool,
}

/// An item of a parameter's menu: one that a user can choose, a line
/// between items, or a submenu.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{MenuItem, PageMessage};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// // A page's own item, which the page runs when the user chooses it.
/// let menu = PageMessage::decode(
///     r#"{"type":"menu","param":"gain","x":40,"y":12,
///         "items":[{"kind":"item","id":"copy","text":"Copy value"}]}"#,
/// )?;
/// let PageMessage::Menu { items, .. } = menu else {
///     return Err("a menu".into());
/// };
/// // An item is enabled and unchecked unless it says otherwise.
/// assert_eq!(
///     items,
///     [MenuItem::Item {
///         id: "copy".into(),
///         text: "Copy value".into(),
///         enabled: true,
///         checked: false,
///     }],
/// );
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum MenuItem {
    /// One that a user can choose.
    Item {
        /// Its id, which the side that made it reads back when the user
        /// chooses it.
        id: String,
        /// Its label.
        text: String,
        /// Whether a user can choose it. Absent decodes as true.
        #[serde(default = "enabled")]
        #[cfg_attr(feature = "typescript", ts(optional = nullable))]
        enabled: bool,
        /// Whether it shows a check mark. Absent decodes as false.
        #[serde(default)]
        #[cfg_attr(feature = "typescript", ts(optional = nullable))]
        checked: bool,
    },
    /// A line between items. It has no fields, and one that names any is
    /// refused.
    Separator {},
    /// A submenu.
    Submenu {
        /// Its label.
        text: String,
        /// Its items.
        items: Vec<MenuItem>,
    },
}

/// The default of a menu item's `enabled`.
fn enabled() -> bool {
    true
}

/// A value the plugin binds for its page, as the page shows it: plugin state
/// that is not a parameter, such as a name or a path.
///
/// Two states are equal when their keys are equal and their values are the
/// same JSON, as two `serde_json::Value`s compare, whatever the spacing of
/// the text or the order of an object's keys. [`NativeMessage`] says how a
/// number past 64 bits and text that `serde_json` can't read compare.
/// Decoding a message parses the value and writes its text again. Serde
/// buffers a message that is tagged by `type` before it reads the fields, and
/// that buffer doesn't keep the value's own text.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{NativeMessage, ValueState};
/// use serde_json::value::to_raw_value;
///
/// // A value crosses as the JSON text that serde writes for its type, so an
/// // `f32` keeps its own shortest text.
/// let message = NativeMessage::Value {
///     state: ValueState { key: "level".into(), value: to_raw_value(&-23.4_f32)? },
/// };
/// assert_eq!(
///     message.encode(),
///     r#"{"type":"value","state":{"key":"level","value":-23.4}}"#,
/// );
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ValueState {
    /// The value's key, as the plugin binds it.
    pub key: String,
    /// The value, as serde writes the bound value's type.
    #[serde(deserialize_with = "json_text")]
    #[cfg_attr(feature = "typescript", ts(type = "unknown"))]
    pub value: Box<RawValue>,
}

impl PartialEq for ValueState {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && same_json(self.value.get(), other.value.get())
    }
}

/// Whether the texts `a` and `b` hold the same JSON value, as two
/// `serde_json::Value`s compare, so a whole number past 64 bits compares as
/// the nearest `f64`. Text that doesn't parse, such as an array nested 128
/// levels deep or more, equals only the same text.
fn same_json(a: &str, b: &str) -> bool {
    let parse = |text: &str| serde_json::from_str::<serde_json::Value>(text).ok();
    a == b || parse(a).is_some_and(|a| parse(b) == Some(a))
}

/// Reads a value's JSON from any serde data, and writes it as text.
fn json_text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Box<RawValue>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    serde_json::value::to_raw_value(&value).map_err(de::Error::custom)
}

/// What a command or a request about a preset returned.
///
/// A command's value is the JSON text that serde wrote for the command's
/// result, which the reply carries to the page as it is. Two results are
/// equal when they are the same JSON, as two `serde_json::Value`s compare,
/// whatever the spacing of the text or the order of an object's keys.
/// [`NativeMessage`] says how a number past 64 bits and text that
/// `serde_json` can't read compare.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{CallResult, NativeMessage};
/// use serde_json::value::{RawValue, to_raw_value};
///
/// // The answer to the page's call 7, a command that returns nothing.
/// let reply = NativeMessage::Reply {
///     call: 7,
///     result: CallResult::Ok { value: RawValue::NULL.to_owned() },
/// };
/// assert_eq!(
///     reply.encode(),
///     r#"{"type":"reply","call":7,"result":{"status":"ok","value":null}}"#,
/// );
///
/// // A command that returns an `f32`, whose own shortest text the page gets.
/// let level = CallResult::Ok { value: to_raw_value(&-23.4_f32)? };
/// let reply = NativeMessage::Reply { call: 8, result: level };
/// assert_eq!(
///     reply.encode(),
///     r#"{"type":"reply","call":8,"result":{"status":"ok","value":-23.4}}"#,
/// );
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(tag = "status", rename_all = "camelCase", deny_unknown_fields)]
pub enum CallResult {
    /// The command ran.
    Ok {
        /// What it returned; `null` for a command that returns nothing, since
        /// the field is always written.
        #[serde(deserialize_with = "json_text")]
        #[cfg_attr(feature = "typescript", ts(type = "unknown"))]
        value: Box<RawValue>,
    },
    /// The command was unknown, its arguments were wrong, or it failed.
    Err {
        /// Why, for a developer.
        message: String,
        /// Why a request about a preset failed, for the page to tell its
        /// user. Absent for a command.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "typescript", ts(optional))]
        reason: Option<PresetReason>,
    },
}

impl PartialEq for CallResult {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (CallResult::Ok { value }, CallResult::Ok { value: other }) => {
                same_json(value.get(), other.get())
            }
            (
                CallResult::Err { message, reason },
                CallResult::Err {
                    message: other,
                    reason: other_reason,
                },
            ) => (message, reason) == (other, other_reason),
            (CallResult::Ok { .. }, CallResult::Err { .. })
            | (CallResult::Err { .. }, CallResult::Ok { .. }) => false,
        }
    }
}

/// A message that could not be decoded. Its text says why, so it reports no
/// separate [`source`](std::error::Error::source).
///
/// # Examples
///
/// ```
/// use hapto_bridge::PageMessage;
///
/// let error = PageMessage::decode(r#"{"type":"teleport"}"#).err();
/// assert!(error.is_some_and(|error| error.to_string().starts_with("malformed bridge message")));
/// ```
#[derive(Debug)]
pub struct DecodeError(serde_json::Error);

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "malformed bridge message: {}", self.0)
    }
}

impl std::error::Error for DecodeError {}

/// A payload that serde can't write as JSON, which
/// [`Dispatcher::event`](crate::Dispatcher::event) returns instead of posting
/// it. Its text says why, so it reports no separate
/// [`source`](std::error::Error::source).
///
/// # Examples
///
/// ```
/// use std::collections::BTreeMap;
///
/// use hapto_bridge::{BoundValues, Dispatcher};
/// use hapto_params::ParamSet;
///
/// let set = ParamSet::from_decls([])?;
/// let ui = set.take_ui().expect("the first UI handle");
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new());
/// native.receive(r#"{"type":"ready","protocol":9}"#);
/// native.outbox_mut().clear();
///
/// // JSON has no key that is a pair of numbers.
/// let pairs = BTreeMap::from([((1, 2), 3)]);
/// let error = native.event("pairs", &pairs).err();
/// assert_eq!(
///     error.map(|error| error.to_string()),
///     Some("an event's payload doesn't encode as JSON: key must be a string".to_owned()),
/// );
/// assert!(native.outbox_mut().is_empty(), "nothing is posted");
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
#[derive(Debug)]
pub struct EncodeError(pub(crate) serde_json::Error);

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "an event's payload doesn't encode as JSON: {}", self.0)
    }
}

impl std::error::Error for EncodeError {}

/// A parameter's position from 0 to 1, as a page sets it and the native side
/// reports it.
///
/// Decoding refuses one outside 0 to 1 rather than clamp it: it never
/// changes a number to make it fit, and the page limits its positions before
/// it sends them. So a `Position` in hand is always in range. On the wire, and
/// in the generated TypeScript, it is a plain number.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{PageMessage, Position};
///
/// assert_eq!(Position::new(0.25).map(Position::get), Some(0.25));
/// assert_eq!(Position::new(1.5), None);
/// assert_eq!(Position::new(f64::NAN), None);
///
/// let text = r#"{"type":"set","param":"mix","normalized":1.5}"#;
/// assert!(PageMessage::decode(text).is_err());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct Position(f64);

impl Position {
    /// `value` as a position, or `None` when it lies outside 0 to 1 or is
    /// NaN.
    pub fn new(value: f64) -> Option<Position> {
        (0.0..=1.0).contains(&value).then_some(Position(value))
    }

    /// The position, from 0 to 1.
    pub fn get(self) -> f64 {
        self.0
    }

    /// `value` limited to 0 to 1, and NaN as 0: for a position the native
    /// side computed itself, which a page must never be sent outside the
    /// range.
    pub(crate) fn clamped(value: f64) -> Position {
        if value.is_nan() {
            Position(0.0)
        } else {
            Position(value.clamp(0.0, 1.0))
        }
    }
}

impl<'de> Deserialize<'de> for Position {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = f64::deserialize(deserializer)?;
        Position::new(value).ok_or_else(|| {
            de::Error::invalid_value(Unexpected::Float(value), &"a position from 0 to 1")
        })
    }
}

impl PageMessage {
    /// Decodes a message the page sent.
    ///
    /// # Errors
    ///
    /// Returns [`DecodeError`] for text that is not JSON or names an unknown
    /// `type`. The same error covers an unknown, missing or repeated field, a
    /// number of the wrong type or range, and a position outside 0 to 1. A
    /// `ready` may carry unknown fields, so a newer page can always say which
    /// version it speaks.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_bridge::{PageMessage, Position};
    ///
    /// let message = PageMessage::decode(r#"{"type":"set","param":"mix","normalized":0.25}"#)?;
    /// let normalized = Position::new(0.25).ok_or("in range")?;
    /// assert_eq!(message, PageMessage::Set { param: "mix".into(), normalized });
    ///
    /// // A fractional call id is rejected, not truncated.
    /// let text = r#"{"type":"invoke","call":3.7,"command":"undo"}"#;
    /// assert!(PageMessage::decode(text).is_err());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn decode(text: &str) -> Result<Self, DecodeError> {
        /// What a `ready` must hold; whatever else it carries is ignored. A
        /// field named twice is still refused.
        #[derive(Deserialize)]
        #[serde(tag = "type")]
        enum Lenient {
            #[serde(rename = "ready")]
            Ready { protocol: u32 },
            #[serde(other)]
            Other,
        }
        let strict = match serde_json::from_str(text) {
            Ok(message) => return Ok(message),
            Err(error) => error,
        };
        match serde_json::from_str(text) {
            Ok(Lenient::Ready { protocol }) => Ok(PageMessage::Ready { protocol }),
            Ok(Lenient::Other) => Err(DecodeError(strict)),
            Err(error) => Err(DecodeError(error)),
        }
    }
}

impl NativeMessage {
    /// Encodes a message as the JSON text the page receives, which never
    /// fails; the [`NativeMessage`] example shows the wire form.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_bridge::NativeMessage;
    ///
    /// // The text is one JSON object tagged by `type`.
    /// let reject = NativeMessage::Reject { protocol: 2, message: "too old".into() };
    /// assert_eq!(
    ///     reject.encode(),
    ///     r#"{"type":"reject","protocol":2,"message":"too old"}"#,
    /// );
    /// ```
    #[expect(
        clippy::missing_panics_doc,
        reason = "serde_json cannot fail on these types, which are struct variants of strings, \
                  integers, positions from 0 to 1, lists, and JSON text, which it copies as it is"
    )]
    pub fn encode(&self) -> String {
        serde_json::to_string(self).expect("bridge messages always encode")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_messages_are_tagged_by_type() {
        let message =
            PageMessage::decode(r#"{"type":"set","param":"mix","normalized":0.25}"#).unwrap();
        assert_eq!(
            message,
            PageMessage::Set {
                param: "mix".into(),
                normalized: Position::new(0.25).expect("in range")
            }
        );
    }

    #[test]
    fn a_fractional_or_out_of_range_integer_is_rejected_not_truncated() {
        for call in ["3.7", "-1", "4294967296"] {
            let text = format!(r#"{{"type":"invoke","call":{call},"command":"undo","args":null}}"#);
            assert!(PageMessage::decode(&text).is_err(), "call {call} decoded");
        }
    }

    #[test]
    fn a_position_outside_0_to_1_is_refused_not_clamped() {
        let set = |normalized: &str| {
            PageMessage::decode(&format!(
                r#"{{"type":"set","param":"mix","normalized":{normalized}}}"#
            ))
        };
        for normalized in ["-0.25", "-1e-9", "1.0000001", "2.5", "1e300"] {
            assert!(set(normalized).is_err(), "{normalized} decoded");
        }
        for (normalized, value) in [("0", 0.0), ("-0", 0.0), ("0.5", 0.5), ("1", 1.0)] {
            assert_eq!(
                set(normalized).unwrap(),
                PageMessage::Set {
                    param: "mix".into(),
                    normalized: Position::new(value).expect("in range")
                },
                "{normalized}"
            );
        }
        // Read directly, the type refuses it too.
        let text = r#"{"type":"set","param":"mix","normalized":2.5}"#;
        assert!(serde_json::from_str::<PageMessage>(text).is_err());
    }

    #[test]
    fn an_invoke_without_args_decodes_with_null_args() {
        let message =
            PageMessage::decode(r#"{"type":"invoke","call":1,"command":"undo"}"#).unwrap();
        assert_eq!(
            message,
            PageMessage::Invoke {
                call: 1,
                command: "undo".into(),
                args: serde_json::Value::Null
            }
        );
    }

    #[test]
    fn a_set_value_without_a_value_decodes_with_a_null_value() {
        let message = PageMessage::decode(r#"{"type":"setValue","key":"label"}"#).unwrap();
        assert_eq!(
            message,
            PageMessage::SetValue {
                key: "label".into(),
                value: serde_json::Value::Null
            }
        );
        // The key is the one field it cannot do without.
        assert!(PageMessage::decode(r#"{"type":"setValue","value":"Lead"}"#).is_err());
        let text = r#"{"type":"setValue","key":"label","value":1,"x":0}"#;
        assert!(PageMessage::decode(text).is_err());
    }

    #[test]
    fn unknown_fields_and_types_are_rejected() {
        assert!(PageMessage::decode(r#"{"type":"set","param":"a","normalized":0,"x":0}"#).is_err());
        assert!(PageMessage::decode(r#"{"type":"teleport"}"#).is_err());
    }

    #[test]
    fn a_field_named_twice_is_refused_not_resolved_to_the_last() {
        for text in [
            r#"{"type":"set","param":"a","param":"b","normalized":0.5}"#,
            r#"{"type":"set","param":"a","normalized":0.5,"normalized":0.25}"#,
            r#"{"type":"gestureEnd","param":"a","type":"ready","protocol":2}"#,
            r#"{"type":"ready","protocol":2,"type":"ready"}"#,
            r#"{"type":"ready","protocol":2,"protocol":3}"#,
            r#"{"type":"ready","protocol":2,"extra":1,"protocol":3}"#,
        ] {
            assert!(PageMessage::decode(text).is_err(), "{text}");
        }
        // A repeated unknown field of a ready is ignored like any other.
        let text = r#"{"type":"ready","protocol":2,"extra":1,"extra":2}"#;
        assert_eq!(
            PageMessage::decode(text).unwrap(),
            PageMessage::Ready { protocol: 2 }
        );
    }

    #[test]
    fn a_ready_of_a_newer_page_decodes_whatever_else_it_says() {
        let text = r#"{"type":"ready","protocol":99,"features":[],"nested":{"a":[1]}}"#;
        assert_eq!(
            PageMessage::decode(text).unwrap(),
            PageMessage::Ready { protocol: 99 }
        );
        // The version itself must still be a version.
        for text in [
            r#"{"type":"ready","features":[]}"#,
            r#"{"type":"ready","protocol":-1}"#,
            r#"{"type":"ready","protocol":1.5}"#,
            r#"{"type":"ready","protocol":4294967296}"#,
            r#"{"type":"ready","protocol":"2"}"#,
        ] {
            assert!(PageMessage::decode(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_decode_error_shows_its_cause_once() {
        use std::error::Error as _;
        let error = PageMessage::decode(r#"{"type":"teleport"}"#).unwrap_err();
        assert!(error.to_string().contains("teleport"), "{error}");
        assert!(error.source().is_none(), "the cause shows in a chain twice");
    }

    #[test]
    fn native_messages_round_trip() {
        let message = NativeMessage::Reply {
            call: 7,
            result: CallResult::Err {
                message: "no such command".into(),
                reason: None,
            },
        };
        let text = message.encode();
        assert_eq!(
            serde_json::from_str::<NativeMessage>(&text).unwrap(),
            message
        );
    }

    fn state(key: &str, text: &str) -> ValueState {
        let value = RawValue::from_string(text.to_owned()).expect("JSON");
        ValueState {
            key: key.to_owned(),
            value,
        }
    }

    #[test]
    fn a_value_state_is_encoded_with_its_text_as_it_is() {
        let message = NativeMessage::Value {
            state: state("view", r#"{"z":-23.4,"a":[1e-7]}"#),
        };
        assert_eq!(
            message.encode(),
            r#"{"type":"value","state":{"key":"view","value":{"z":-23.4,"a":[1e-7]}}}"#
        );
    }

    #[test]
    fn value_states_are_equal_when_their_values_are_the_same_json() {
        let view = state("view", r#"{"z":-23.4,"a":[1,2]}"#);
        assert_eq!(view, state("view", r#"{"a":[1,2],"z":-23.4}"#));
        assert_eq!(view, state("view", r#"{ "a": [1, 2], "z": -234e-1 }"#));
        assert_ne!(
            view,
            state("view", r#"{"a":[1,2],"z":-23.399999618530273}"#)
        );
        assert_ne!(view, state("view", r#"{"a":[2,1],"z":-23.4}"#));
        assert_ne!(view, state("other", r#"{"z":-23.4,"a":[1,2]}"#));
        // A whole number and a fraction are different JSON, as two
        // `serde_json::Value`s compare.
        assert_ne!(state("zoom", "1"), state("zoom", "1.0"));
    }

    #[test]
    fn a_value_too_deep_to_parse_equals_only_its_own_text() {
        let deep = |inner: &str| format!("{}{inner}{}", "[".repeat(200), "]".repeat(200));
        assert!(serde_json::from_str::<serde_json::Value>(&deep("1")).is_err());
        assert_eq!(state("deep", &deep("1")), state("deep", &deep("1")));
        assert_ne!(state("deep", &deep("1")), state("deep", &deep("2")));
        // Equality is symmetric between text that parses and text that
        // doesn't.
        assert_ne!(state("deep", &deep("1")), state("deep", "1"));
        assert_ne!(state("deep", "1"), state("deep", &deep("1")));
    }

    #[test]
    fn a_decoded_value_message_equals_the_one_encoded() {
        let message = NativeMessage::Value {
            state: state("view", r#"{"z":-23.4,"a":[1e-7,null,"b"]}"#),
        };
        let decoded: NativeMessage = serde_json::from_str(&message.encode()).unwrap();
        assert_eq!(decoded, message);
        // The text was parsed and written again, so an object's keys are in
        // the order that a `serde_json::Value` keeps them.
        let NativeMessage::Value { state } = decoded else {
            panic!("a value message");
        };
        assert_eq!(state.value.get(), r#"{"a":[1e-7,null,"b"],"z":-23.4}"#);
    }

    fn text(text: &str) -> Box<RawValue> {
        RawValue::from_string(text.to_owned()).expect("JSON")
    }

    fn ok(value: &str) -> CallResult {
        CallResult::Ok { value: text(value) }
    }

    fn reply(call: u32, value: &str) -> NativeMessage {
        let result = ok(value);
        NativeMessage::Reply { call, result }
    }

    fn channel(channel: u32, message: &str) -> NativeMessage {
        let message = text(message);
        NativeMessage::Channel { channel, message }
    }

    fn event(name: &str, payload: &str) -> NativeMessage {
        let (name, payload) = (name.to_owned(), text(payload));
        NativeMessage::Event { name, payload }
    }

    #[test]
    fn a_reply_a_channels_message_and_an_event_are_encoded_with_their_text_as_it_is() {
        let view = r#"{"z":-23.4,"a":[1e-7]}"#;
        assert_eq!(
            reply(7, view).encode(),
            r#"{"type":"reply","call":7,"result":{"status":"ok","value":{"z":-23.4,"a":[1e-7]}}}"#
        );
        assert_eq!(
            channel(4, view).encode(),
            r#"{"type":"channel","channel":4,"message":{"z":-23.4,"a":[1e-7]}}"#
        );
        assert_eq!(
            event("level", view).encode(),
            r#"{"type":"event","name":"level","payload":{"z":-23.4,"a":[1e-7]}}"#
        );
    }

    #[test]
    fn messages_are_equal_when_they_are_the_same_json() {
        let view = r#"{"z":-23.4,"a":[1,2]}"#;
        let same = r#"{ "a": [1, 2], "z": -234e-1 }"#;
        let widened = r#"{"a":[1,2],"z":-23.399999618530273}"#;
        for make in [reply, channel] {
            assert_eq!(make(7, view), make(7, same));
            assert_ne!(make(7, view), make(7, widened));
            assert_ne!(make(7, view), make(8, view));
            assert_ne!(make(7, "1"), make(7, "1.0"));
        }
        assert_eq!(event("level", view), event("level", same));
        assert_ne!(event("level", view), event("level", widened));
        assert_ne!(event("level", view), event("peak", view));
        assert_ne!(reply(7, view), channel(7, view));
        assert_eq!(ok(view), ok(same));
        assert_ne!(ok(view), ok(widened));
        let error = |message: &str| CallResult::Err {
            message: message.to_owned(),
            reason: None,
        };
        assert_eq!(error("refused"), error("refused"));
        assert_ne!(error("refused"), error("failed"));
        assert_ne!(error("null"), ok("null"));
        assert_ne!(ok("null"), error("null"));
        let preset = CallResult::Err {
            message: "refused".to_owned(),
            reason: Some(PresetReason::NotFound),
        };
        assert_ne!(error("refused"), preset);
        // A whole number past 64 bits compares as the nearest `f64`, as the
        // page reads it.
        assert_eq!(ok("18446744073709551616"), ok("18446744073709551617"));
    }

    #[test]
    fn a_message_too_deep_to_parse_equals_only_its_own_text() {
        let deep = |inner: &str| format!("{}{inner}{}", "[".repeat(200), "]".repeat(200));
        assert_eq!(channel(1, &deep("1")), channel(1, &deep("1")));
        assert_ne!(channel(1, &deep("1")), channel(1, &deep("2")));
        assert_ne!(channel(1, &deep("1")), channel(1, "1"));
        assert_ne!(channel(1, "1"), channel(1, &deep("1")));
        assert_eq!(ok(&deep("1")), ok(&deep("1")));
        assert_ne!(ok(&deep("1")), ok(&deep("2")));
        assert_ne!(ok(&deep("1")), ok("1"));
        assert_ne!(ok("1"), ok(&deep("1")));
    }

    #[test]
    fn a_message_compares_each_text_that_it_carries_as_the_text_alone_compares() {
        // At 126 and 127 levels a value still parses, though the levels that
        // a message adds around it take the whole message past the depth
        // that `serde_json` reads.
        for levels in 125..=128 {
            let nested = |object: &str| {
                let arrays = levels - 1;
                format!("{}{object}{}", "[".repeat(arrays), "]".repeat(arrays))
            };
            let (view, same) = (nested(r#"{"a":1,"b":2}"#), nested(r#"{"b":2,"a":1}"#));
            let parses = levels < 128;
            let value = |text: &str| NativeMessage::Value {
                state: state("view", text),
            };
            let snapshot = |text: &str| NativeMessage::Snapshot {
                protocol: PROTOCOL_VERSION,
                params: Vec::new(),
                values: vec![state("view", text)],
                remaps: Vec::new(),
                presets: None,
            };
            assert_eq!(ok(&view) == ok(&same), parses, "{levels} levels");
            assert_eq!(reply(7, &view) == reply(7, &same), parses);
            assert_eq!(channel(4, &view) == channel(4, &same), parses);
            assert_eq!(event("level", &view) == event("level", &same), parses);
            assert_eq!(value(&view) == value(&same), parses);
            assert_eq!(snapshot(&view) == snapshot(&same), parses);
        }
    }

    #[test]
    fn a_decoded_reply_channels_message_and_event_equal_the_ones_encoded() {
        let view = r#"{"z":-23.4,"a":[1e-7,null,"b"]}"#;
        let sorted = r#"{"a":[1e-7,null,"b"],"z":-23.4}"#;
        for message in [reply(7, view), channel(4, view), event("level", view)] {
            let decoded: NativeMessage = serde_json::from_str(&message.encode()).unwrap();
            assert_eq!(decoded, message);
            // The text was parsed and written again, so an object's keys are
            // in the order that a `serde_json::Value` keeps them.
            let text = match decoded {
                NativeMessage::Reply {
                    result: CallResult::Ok { value },
                    ..
                } => value,
                NativeMessage::Channel { message, .. } => message,
                NativeMessage::Event { payload, .. } => payload,
                other => panic!("a reply, a channel's message or an event, got {other:?}"),
            };
            assert_eq!(text.get(), sorted);
        }
    }
}
