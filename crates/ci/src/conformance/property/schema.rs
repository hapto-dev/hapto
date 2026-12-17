//! The JSON schemas of the resources that the suite reads: `ResourceList`'s
//! (the common rules for Property Exchange, section 14.8), `DeviceInfo`'s
//! and `ChannelList`'s (the Foundational Resources, sections 3 and 4), and
//! `ProgramList`'s (its own specification, section 2.2), as the MIDI
//! Association publishes them.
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
    /// An array of strings of at least one character each, which may be
    /// empty.
    Words,
    /// A JSON Schema with a title.
    Schema,
    /// An array of column objects, each with a property or a link.
    Columns,
    /// An array of link objects.
    Links,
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
