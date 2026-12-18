//! The JSON schemas of the resources that the suite reads: `ResourceList`'s
//! (the common rules for Property Exchange, section 14.8), `DeviceInfo`'s
//! and `ChannelList`'s (the Foundational Resources, sections 3 and 4),
//! `ProgramList`'s (its own specification, section 2.2), and the controller
//! lists' (the Controller Resources, sections 2 to 4), as the MIDI
//! Association publishes them.
//!
//! The published schemas of the controller lists take a channel up to 16
//! and a `ctrlIndex` up to 127. The suite takes a channel up to 256, as the
//! Controller Resources' own table does, and a per-note controller's index
//! up to 255, as MIDI 2.0 sends it.
//!
//! Each schema is a list of the properties that an object may have, with the
//! type and the range of each, and which ones it must have. A property whose
//! key starts with `x-` is a manufacturer's own, which every schema allows.
//! A link may have other properties too, as the published schemas allow.
//! An encoding's name is read without regard to case, as the common rules'
//! own examples spell `Mcoded7` as `MCoded7`.

use alloc::format;
use alloc::string::String;

use serde_json::{Map, Value};

/// What a property's value may be.
#[derive(Clone, Copy)]
enum Kind {
    /// A string of `min` to `max` characters.
    Text {
        min: usize,
        max: usize,
    },
    /// An integer from `min` to `max`.
    Integer {
        min: i64,
        max: i64,
    },
    Boolean,
    /// An array of `len` integers from 0 to 127.
    Bytes {
        len: usize,
    },
    /// One of these strings.
    Choice(&'static [&'static str]),
    /// A non-empty array of strings, each one of these, read without
    /// regard to case, if any are given.
    Strings(&'static [&'static str]),
    /// An array, which may be empty, of strings of at least one character.
    Words,
    /// A JSON Schema with a title.
    Schema,
    /// An array of column objects, each with a property or a link.
    Columns,
    /// An array of link objects.
    Links,
    /// An array of `min` to `max` integers, each from 0 to `most`.
    Numbers {
        min: usize,
        max: usize,
        most: u64,
    },
}

/// A schema: each property, and whether an object must have it.
type Schema = &'static [(&'static str, Kind, bool)];

/// Any length of string.
const ANY: Kind = Kind::Text {
    min: 0,
    max: usize::MAX,
};

const RESOURCE_LIST: Schema = &[
    ("resource", Kind::Text { min: 3, max: 36 }, true),
    ("canGet", Kind::Boolean, false),
    ("fcOnGet", Kind::Boolean, false),
    ("canSet", Kind::Choice(&["none", "full", "partial"]), false),
    ("fcOnSet", Kind::Boolean, false),
    ("canSubscribe", Kind::Boolean, false),
    ("requireResId", Kind::Boolean, false),
    // The Controller Resources name `requireResId` so in their tables.
    ("requireId", Kind::Boolean, false),
    ("mediaTypes", Kind::Strings(&[]), false),
    ("encodings", Kind::Strings(ENCODINGS), false),
    ("schema", Kind::Schema, false),
    ("canPaginate", Kind::Boolean, false),
    ("columns", Kind::Columns, false),
];

const DEVICE_INFO: Schema = &[
    ("manufacturerId", Kind::Bytes { len: 3 }, true),
    ("familyId", Kind::Bytes { len: 2 }, true),
    ("modelId", Kind::Bytes { len: 2 }, true),
    ("versionId", Kind::Bytes { len: 4 }, true),
    (
        "manufacturer",
        Kind::Text {
            min: 1,
            max: usize::MAX,
        },
        true,
    ),
    (
        "family",
        Kind::Text {
            min: 1,
            max: usize::MAX,
        },
        true,
    ),
    (
        "model",
        Kind::Text {
            min: 1,
            max: usize::MAX,
        },
        true,
    ),
    (
        "version",
        Kind::Text {
            min: 1,
            max: usize::MAX,
        },
        true,
    ),
    ("serialNumber", ANY, false),
    ("links", Kind::Links, false),
];

const CHANNEL_LIST: Schema = &[
    (
        "title",
        Kind::Text {
            min: 1,
            max: usize::MAX,
        },
        true,
    ),
    ("channel", Kind::Integer { min: 1, max: 256 }, true),
    ("programTitle", ANY, false),
    ("bankPC", Kind::Bytes { len: 3 }, false),
    (
        "clusterChannelStart",
        Kind::Integer { min: 1, max: 256 },
        false,
    ),
    ("clusterLength", Kind::Integer { min: 1, max: 256 }, false),
    ("clusterMidiMode", Kind::Integer { min: 1, max: 4 }, false),
    (
        "clusterType",
        Kind::Choice(&["other", "profile", "mpe1"]),
        false,
    ),
    ("links", Kind::Links, false),
    // Deprecated by the Foundational Resources' version 1.1, but allowed.
    (
        "channelClusterId",
        Kind::Integer {
            min: i64::MIN,
            max: i64::MAX,
        },
        false,
    ),
    ("clusterBasicChannel", Kind::Boolean, false),
    ("deviceBasicChannel", Kind::Boolean, false),
    ("mpeZone", Kind::Choice(&["upper", "lower"]), false),
];

const PROGRAM_LIST: Schema = &[
    (
        "title",
        Kind::Text {
            min: 1,
            max: usize::MAX,
        },
        true,
    ),
    ("bankPC", Kind::Bytes { len: 3 }, true),
    ("category", Kind::Words, false),
    ("tags", Kind::Words, false),
    ("links", Kind::Links, false),
];

/// What a controller list says a device does with a controller's values.
const USAGES: &[&str] = &["absolute", "relative", "both", "none"];

/// The most value of 32 bits.
const BITS_32: i64 = 0xFFFF_FFFF;

/// An entry of `ChCtrlList` or `AllCtrlList`. The title can't be empty (the
/// common rules for Property Exchange, section 8.3).
const CONTROLLER: Schema = &[
    (
        "title",
        Kind::Text {
            min: 1,
            max: usize::MAX,
        },
        true,
    ),
    ("description", ANY, false),
    (
        "ctrlType",
        Kind::Choice(&[
            "cc", "chPress", "pPress", "nrpn", "rpn", "pBend", "pnrc", "pnac", "pnp",
        ]),
        true,
    ),
    (
        "ctrlIndex",
        Kind::Numbers {
            min: 1,
            max: 2,
            most: 255,
        },
        false,
    ),
    ("channel", Kind::Integer { min: 1, max: 256 }, false),
    ("priority", Kind::Integer { min: 1, max: 5 }, false),
    (
        "default",
        Kind::Integer {
            min: 0,
            max: BITS_32,
        },
        false,
    ),
    ("transmit", Kind::Choice(USAGES), false),
    ("recognize", Kind::Choice(USAGES), false),
    ("numSigBits", Kind::Integer { min: 1, max: 32 }, false),
    // The entries' check counts its bytes and reads it as a JSON Pointer.
    (
        "paramPath",
        Kind::Text {
            min: 0,
            max: usize::MAX,
        },
        false,
    ),
    (
        "typeHint",
        Kind::Choice(&[
            "continuous",
            "momentary",
            "toggle",
            "relative",
            "valueSelect",
        ]),
        false,
    ),
    ("ctrlMapId", Kind::Text { min: 1, max: 36 }, false),
    (
        "stepCount",
        Kind::Integer {
            min: 1,
            max: BITS_32,
        },
        false,
    ),
    (
        "minMax",
        Kind::Numbers {
            min: 2,
            max: 2,
            most: 0xFFFF_FFFF,
        },
        false,
    ),
    ("defaultCCMap", Kind::Boolean, false),
    ("links", Kind::Links, false),
];

/// An entry of `CtrlMapList`.
const CTRL_MAP: Schema = &[
    (
        "value",
        Kind::Integer {
            min: 0,
            max: BITS_32,
        },
        true,
    ),
    (
        "title",
        Kind::Text {
            min: 1,
            max: usize::MAX,
        },
        true,
    ),
];

/// The encodings that `ResourceList` may name.
const ENCODINGS: &[&str] = &["ASCII", "Mcoded7", "zlib+Mcoded7"];

const LINK: Schema = &[
    ("resource", Kind::Text { min: 3, max: 36 }, true),
    ("resId", Kind::Text { min: 0, max: 36 }, false),
    ("title", ANY, false),
    ("role", Kind::Text { min: 1, max: 32 }, false),
    ("selectedProperty", ANY, false),
    ("actionResource", Kind::Text { min: 3, max: 36 }, false),
    ("actionResId", Kind::Text { min: 0, max: 36 }, false),
];

/// Checks `ResourceList`'s data, an array of distinct resource objects.
pub(super) fn resource_list(data: &Value) -> Result<(), String> {
    let items = data.as_array().ok_or("the data isn't an array")?;
    for (index, item) in items.iter().enumerate() {
        object(item, RESOURCE_LIST, true).map_err(|reason| format!("entry {index}: {reason}"))?;
        if items.iter().take(index).any(|earlier| earlier == item) {
            return Err(format!("entry {index} repeats an earlier one"));
        }
    }
    Ok(())
}

/// Returns the first resource whose entry in `ResourceList`'s data says
/// `requireId`, as the tables of the Controller Resources name it, rather
/// than the common rules' `requireResId`.
pub(super) fn require_id(data: &Value) -> Option<String> {
    data.as_array()?
        .iter()
        .find(|item| item.get("requireId").is_some())
        .map(|item| {
            item.get("resource")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into()
        })
}

/// The defaults of a resource's entry in `ResourceList`.
pub(super) struct Defaults {
    /// Whether a request of the resource needs a `resId`.
    pub(super) require_res_id: bool,
    /// The kind of Set that the resource takes.
    can_set: &'static str,
    /// Whether a Get of the resource can ask for a page.
    can_paginate: bool,
    /// Whether the resource's specification lets an entry state another
    /// `canSet`.
    set_overridable: bool,
}

/// The defaults that the common rules for Property Exchange set (section
/// 14.3), which hold for a resource that [`DEFINED`] doesn't list.
const COMMON: Defaults = Defaults {
    require_res_id: false,
    can_set: "none",
    can_paginate: false,
    set_overridable: false,
};

/// The resources that the MIDI Association defines whose own specifications
/// set other defaults than the common rules do. Every one of them can be
/// got, as the common rules set.
const DEFINED: &[(&str, Defaults)] = &[
    (
        "JSONSchema",
        Defaults {
            require_res_id: true,
            ..COMMON
        },
    ),
    (
        "CurrentMode",
        Defaults {
            can_set: "full",
            ..COMMON
        },
    ),
    (
        "ProgramList",
        Defaults {
            require_res_id: true,
            can_paginate: true,
            ..COMMON
        },
    ),
    (
        "ExternalSync",
        Defaults {
            can_set: "full",
            ..COMMON
        },
    ),
    (
        "LocalOn",
        Defaults {
            can_set: "full",
            set_overridable: true,
            ..COMMON
        },
    ),
    (
        "BasicChannelRx",
        Defaults {
            can_set: "full",
            ..COMMON
        },
    ),
    (
        "BasicChannelTx",
        Defaults {
            can_set: "full",
            ..COMMON
        },
    ),
    (
        "State",
        Defaults {
            require_res_id: true,
            can_set: "full",
            ..COMMON
        },
    ),
    (
        "ChCtrlList",
        Defaults {
            require_res_id: true,
            ..COMMON
        },
    ),
    (
        "CtrlMapList",
        Defaults {
            require_res_id: true,
            ..COMMON
        },
    ),
];

/// Returns the defaults of `resource`'s entry in `ResourceList`.
pub(super) fn defaults(resource: &str) -> &'static Defaults {
    DEFINED
        .iter()
        .find(|(name, _)| *name == resource)
        .map_or(&COMMON, |(_, defaults)| defaults)
}

/// A property that an entry of `ResourceList` states for a resource that the
/// MIDI Association defines, whose own specification sets it.
pub(super) enum Stated {
    /// The entry states the property at the resource's default.
    Default(String, &'static str),
    /// The entry states another value than the default, which the common
    /// rules for Property Exchange don't allow (section 14.3).
    Override(String, &'static str),
    /// The entry states a schema.
    Schema(String),
}

/// Returns the first property that an entry of `ResourceList`'s data states
/// for a resource that the MIDI Association defines, whose name doesn't
/// start with `X-`: `schema`, `requireResId`, `canPaginate`, `canGet` or
/// `canSet`. It leaves out a `canSet` that the resource lets an entry change,
/// and the `requireResId` and `canPaginate` of `ProgramList` that differ from
/// its defaults, which the checks of `ProgramList` report.
pub(super) fn restated(data: &Value) -> Option<Stated> {
    data.as_array()?.iter().find_map(|item| {
        let resource = item.get("resource")?.as_str()?;
        if resource.starts_with("X-") {
            return None;
        }
        if item.get("schema").is_some() {
            return Some(Stated::Schema(resource.into()));
        }
        let defaults = defaults(resource);
        [
            ("requireResId", Value::Bool(defaults.require_res_id)),
            ("canPaginate", Value::Bool(defaults.can_paginate)),
            ("canGet", Value::Bool(true)),
            ("canSet", Value::from(defaults.can_set)),
        ]
        .into_iter()
        .find_map(|(property, default)| {
            let value = item.get(property)?;
            let reported = match property {
                "requireResId" | "canPaginate" => resource == "ProgramList",
                "canSet" => defaults.set_overridable,
                _ => false,
            };
            if *value == default {
                Some(Stated::Default(resource.into(), property))
            } else if reported {
                None
            } else {
                Some(Stated::Override(resource.into(), property))
            }
        })
    })
}

/// Returns the first encoding that `ResourceList`'s data names in another
/// case than the schema does, such as `MCoded7`.
pub(super) fn miscased(data: &Value) -> Option<String> {
    let items = data.as_array()?;
    items
        .iter()
        .filter_map(|item| item.get("encodings")?.as_array())
        .flatten()
        .filter_map(Value::as_str)
        .find(|name| !ENCODINGS.contains(name))
        .map(String::from)
}

/// Checks `DeviceInfo`'s data, one object.
pub(super) fn device_info(data: &Value) -> Result<(), String> {
    object(data, DEVICE_INFO, true)
}

/// Checks `ChannelList`'s data, an array of channel objects.
pub(super) fn channel_list(data: &Value) -> Result<(), String> {
    let items = data.as_array().ok_or("the data isn't an array")?;
    for (index, item) in items.iter().enumerate() {
        object(item, CHANNEL_LIST, true).map_err(|reason| format!("entry {index}: {reason}"))?;
    }
    Ok(())
}

/// Checks `ProgramList`'s data, an array of program objects.
pub(super) fn program_list(data: &Value) -> Result<(), String> {
    let items = data.as_array().ok_or("the data isn't an array")?;
    for (index, item) in items.iter().enumerate() {
        object(item, PROGRAM_LIST, true).map_err(|reason| format!("entry {index}: {reason}"))?;
    }
    Ok(())
}

/// Checks an entry of `ChCtrlList` or `AllCtrlList`, one object.
pub(super) fn controller(item: &Value) -> Result<(), String> {
    object(item, CONTROLLER, true)
}

/// Checks `CtrlMapList`'s data, an array of value objects.
pub(super) fn ctrl_map_list(data: &Value) -> Result<(), String> {
    let items = data.as_array().ok_or("the data isn't an array")?;
    for (index, item) in items.iter().enumerate() {
        object(item, CTRL_MAP, true).map_err(|reason| format!("entry {index}: {reason}"))?;
    }
    Ok(())
}

/// Checks that `value` is an object that `schema` allows, and that it has
/// no other properties if `closed` is set.
fn object(value: &Value, schema: Schema, closed: bool) -> Result<(), String> {
    let fields = value.as_object().ok_or("an entry isn't an object")?;
    for &(key, kind, required) in schema {
        match fields.get(key) {
            Some(value) => field(value, kind).map_err(|reason| format!("{key} {reason}"))?,
            None if required => return Err(format!("{key} is missing")),
            None => {}
        }
    }
    if let Some(key) = fields.keys().find(|key| {
        closed && !key.starts_with("x-") && !schema.iter().any(|&(known, ..)| known == *key)
    }) {
        return Err(format!("{key} isn't a property that the schema allows"));
    }
    Ok(())
}

/// Checks one property's value against its kind.
fn field(value: &Value, kind: Kind) -> Result<(), &'static str> {
    let fits = match kind {
        Kind::Text { min, max } => value
            .as_str()
            .is_some_and(|text| (min..=max).contains(&text.chars().count())),
        Kind::Integer { min, max } => value
            .as_i64()
            .is_some_and(|number| (min..=max).contains(&number)),
        Kind::Boolean => value.is_boolean(),
        Kind::Bytes { len } => value.as_array().is_some_and(|items| {
            items.len() == len
                && items
                    .iter()
                    .all(|item| item.as_u64().is_some_and(|byte| byte <= 0x7F))
        }),
        Kind::Choice(choices) => value.as_str().is_some_and(|text| choices.contains(&text)),
        Kind::Strings(choices) => value.as_array().is_some_and(|items| {
            !items.is_empty()
                && items.iter().all(|item| {
                    item.as_str().is_some_and(|text| {
                        choices.is_empty()
                            || choices
                                .iter()
                                .any(|choice| choice.eq_ignore_ascii_case(text))
                    })
                })
        }),
        Kind::Words => value.as_array().is_some_and(|items| {
            items
                .iter()
                .all(|item| item.as_str().is_some_and(|text| !text.is_empty()))
        }),
        Kind::Schema => value
            .as_object()
            .is_some_and(|schema| schema.contains_key("title")),
        Kind::Columns => value
            .as_array()
            .is_some_and(|items| items.iter().all(column)),
        Kind::Links => value
            .as_array()
            .is_some_and(|items| items.iter().all(|item| object(item, LINK, false).is_ok())),
        Kind::Numbers { min, max, most } => value.as_array().is_some_and(|items| {
            (min..=max).contains(&items.len())
                && items
                    .iter()
                    .all(|item| item.as_u64().is_some_and(|number| number <= most))
        }),
    };
    if fits {
        Ok(())
    } else {
        Err("has a value that the schema doesn't allow")
    }
}

/// Returns whether `value` is a column: an object with a property or a link,
/// and maybe a title, each a string.
fn column(value: &Value) -> bool {
    let Some(fields) = value.as_object() else {
        return false;
    };
    let named = |key: &str| fields.get(key).is_some_and(Value::is_string);
    let text =
        |fields: &Map<String, Value>, key: &str| fields.get(key).is_none_or(Value::is_string);
    (named("property") || named("link")) && text(fields, "title")
}
