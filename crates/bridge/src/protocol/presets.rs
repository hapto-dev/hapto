//! The plugin's presets as the page shows them.

use serde::{Deserialize, Serialize};
#[cfg(feature = "typescript")]
use ts_rs::TS;

/// The plugin's presets and the one loaded last, which the snapshot and
/// [`NativeMessage::Presets`](crate::NativeMessage::Presets) carry.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{NativeMessage, PresetEntry, PresetKind, PresetRef, PresetsState};
///
/// let state = PresetsState {
///     presets: vec![
///         PresetEntry { kind: PresetKind::Factory, name: "Init".into(), category: None },
///         PresetEntry { kind: PresetKind::User, name: "Mine".into(), category: None },
///     ],
///     current: Some(PresetRef { kind: PresetKind::User, name: "Mine".into() }),
///     modified: true,
/// };
/// let text = NativeMessage::Presets { state }.encode();
/// assert!(text.contains(r#""current":{"kind":"user","name":"Mine"},"modified":true"#));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresetsState {
    /// Every preset: the factory presets in the plugin's order, then the
    /// user's, sorted by name without regard to case.
    pub presets: Vec<PresetEntry>,
    /// The preset loaded last. Absent before any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub current: Option<PresetRef>,
    /// Whether the current preset's state changed since it loaded.
    pub modified: bool,
}

/// One preset in the list.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{PresetEntry, PresetKind};
///
/// let pad = PresetEntry { kind: PresetKind::Factory, name: "Pad".into(), category: Some("Pad".into()) };
/// assert_eq!(
///     serde_json::to_string(&pad)?,
///     r#"{"kind":"factory","name":"Pad","category":"Pad"}"#
/// );
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresetEntry {
    /// Whether it is a factory preset or one of the user's own.
    pub kind: PresetKind,
    /// Its name, which is unique among the presets of its kind.
    pub name: String,
    /// Its category, which a factory preset may name. Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "typescript", ts(optional))]
    pub category: Option<String>,
}

/// A preset, by its kind and name, as the page loads one.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{PageMessage, PresetKind, PresetRef};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let load = PageMessage::decode(
///     r#"{"type":"loadPreset","call":2,"preset":{"kind":"factory","name":"Pad"}}"#,
/// )?;
/// let preset = PresetRef { kind: PresetKind::Factory, name: "Pad".into() };
/// assert_eq!(load, PageMessage::LoadPreset { call: 2, preset });
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PresetRef {
    /// Whether it is a factory preset or one of the user's own.
    pub kind: PresetKind,
    /// Its name.
    pub name: String,
}

/// Whether a preset is a factory preset or one of the user's own.
///
/// # Examples
///
/// ```
/// use hapto_bridge::PresetKind;
///
/// assert_eq!(serde_json::to_string(&PresetKind::User)?, r#""user""#);
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(rename_all = "camelCase")]
pub enum PresetKind {
    /// One that the plugin ships.
    Factory,
    /// One that the user saved, which the user may rename and delete.
    User,
}

/// Why a request about a preset failed, which a reply carries beside its
/// message, so a page can tell its user, such as that a name is taken.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{CallResult, PresetReason};
///
/// let taken = CallResult::Err {
///     message: "a preset is named \"Pad\" already".into(),
///     reason: Some(PresetReason::Taken),
/// };
/// assert!(serde_json::to_string(&taken)?.ends_with(r#""reason":"taken"}"#));
/// # Ok::<(), serde_json::Error>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(TS))]
#[serde(rename_all = "camelCase")]
pub enum PresetReason {
    /// The plugin has no presets.
    NoPresets,
    /// No preset has the name, as when another instance deleted it.
    NotFound,
    /// The name can't be a file's name on every system.
    BadName,
    /// Another preset has the new name already.
    Taken,
    /// The folder of the user's presets is unknown.
    NoFolder,
    /// The folder or the preset's file couldn't be read or written.
    Io,
    /// The preset's block didn't load.
    Load,
}
