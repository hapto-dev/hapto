//! The data of the resources that a responder serves, from its
//! configuration, the device's offers and its programs (the Foundational
//! Resources for Property Exchange, sections 3 and 4, and the `ProgramList`
//! specification).

use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use serde_json::{Map, Value, json};

use super::programs::{Program, Programs};
use crate::property::header::write_json;
use crate::{Address, Config, Offer};

/// The encodings in which the responder sends each resource.
const ENCODINGS: [&str; 3] = ["ASCII", "Mcoded7", "zlib+Mcoded7"];

/// The `resId` of the one collection that `ProgramList` lists, which
/// `ChannelList`'s link names.
pub(super) const PROGRAMS: &str = "programs";

/// The title of `ChannelList`'s link to the collection.
const PROGRAMS_TITLE: &str = "Programs";

/// Returns `ResourceList`'s data: every resource that the responder serves,
/// which never lists `ResourceList` itself (the common rules for Property
/// Exchange, section 14), and `ProgramList` only while the device lists a
/// program.
///
/// Each entry leaves out what the common rules give by default, as section
/// 14.3 allows, so `DeviceInfo` and `ChannelList` list only the subscription
/// to `ChannelList` and the encodings. `ProgramList`'s entry also states
/// `requireResId` and `canPaginate`, which its own specification sets by
/// default, because an initiator that reads only the common rules takes both
/// as false.
pub(super) fn resource_list(programs: bool) -> Vec<u8> {
    let mut list = vec![
        json!({ "resource": "DeviceInfo", "encodings": ENCODINGS }),
        json!({ "resource": "ChannelList", "canSubscribe": true, "encodings": ENCODINGS }),
    ];
    if programs {
        list.push(json!({
            "resource": "ProgramList",
            "canSubscribe": true,
            "requireResId": true,
            "canPaginate": true,
            "encodings": ENCODINGS,
        }));
    }
    to_bytes(&Value::Array(list))
}

/// Returns `DeviceInfo`'s data: the identity of the Reply to Discovery, its
/// 14-bit numbers as two 7-bit bytes, lowest first, and the names.
pub(super) fn device_info(config: &Config) -> Vec<u8> {
    let identity = &config.identity;
    let bits14 = |value: u16| [value & 0x7F, value >> 7 & 0x7F];
    let mut info = json!({
        "manufacturerId": identity.manufacturer,
        "familyId": bits14(identity.family),
        "modelId": bits14(identity.model),
        "versionId": identity.revision,
    });
    if let (Value::Object(fields), Some(names)) = (&mut info, &config.property_exchange) {
        for (key, name) in [
            ("manufacturer", &names.manufacturer),
            ("family", &names.family),
            ("model", &names.model),
            ("version", &names.version),
        ] {
            fields.insert(key.into(), Value::String(name.clone()));
        }
        if let Some(serial) = &config.product_instance_id {
            fields.insert("serialNumber".into(), Value::String(serial.clone()));
        }
    }
    to_bytes(&info)
}

/// Returns `ChannelList`'s data: an entry for the device in Mode 1 while it
/// lists a program, and one for each profile that is on at a channel of the
/// responder's groups, in order of channel.
///
/// The Foundational Resources for Property Exchange ask a device in Mode 1,
/// Omni On, for one entry at its Basic Channel with a cluster of the 16
/// channels of one group (section 4.4). So the device's entry is at channel 1
/// of the first group, with `clusterMidiMode` 1, the program at place
/// `current` of `programs`, if any, and a link to `ProgramList`. It comes
/// before a profile's entry at channel 1, which stays as it is.
///
/// Channels count from 1 at the first group and on across the groups, as
/// `ChannelList` counts them. A profile that plays on several channels gets
/// an entry at its first channel, which is its Manager Channel, and a cluster
/// of the channels after it, whose type is `profile`. A Manager Channel isn't
/// a member of its cluster (the same section).
pub(super) fn channel_list(
    config: &Config,
    offers: &[Offer],
    programs: &Programs,
    current: Option<usize>,
) -> Vec<u8> {
    let mut channels: Vec<(u16, u16)> = offers
        .iter()
        .filter(|offer| offer.on)
        .filter_map(|offer| {
            let Address::Channel(channel) = offer.address else {
                return None;
            };
            // A channel past 15 has no byte on the wire.
            offer.address.to_byte()?;
            let group = offer.group.checked_sub(config.first_group)?;
            (group < config.groups).then_some(())?;
            let first = u16::from(group)
                .saturating_mul(16)
                .saturating_add(u16::from(channel))
                .saturating_add(1);
            let count = offer.channels.min(257_u16.saturating_sub(first)).max(1);
            Some((first, count))
        })
        .collect();
    channels.sort_unstable();
    channels.dedup();
    let omni = (!programs.is_empty()).then(|| omni_on(current.and_then(|at| programs.get(at))));
    let profiles = channels.into_iter().map(|(first, count)| {
        if count == 1 {
            json!({ "title": format!("Channel {first}"), "channel": first })
        } else {
            let last = first.saturating_add(count).saturating_sub(1);
            json!({
                "title": format!("Channels {first} to {last}"),
                "channel": first,
                "clusterChannelStart": first.saturating_add(1),
                "clusterLength": count.saturating_sub(1),
                "clusterType": "profile",
            })
        }
    });
    let list: Vec<Value> = omni.into_iter().chain(profiles).collect();
    to_bytes(&Value::Array(list))
}

/// Returns `ChannelList`'s entry for the device in Mode 1, Omni On, with the
/// current program, if one is known, and a link to `ProgramList`.
fn omni_on(current: Option<&Program>) -> Value {
    let mut entry = json!({
        "title": "Omni On",
        "channel": 1,
        "clusterChannelStart": 1,
        "clusterLength": 16,
        "clusterMidiMode": 1,
        "links": [{ "resource": "ProgramList", "resId": PROGRAMS, "title": PROGRAMS_TITLE }],
    });
    if let (Value::Object(fields), Some(program)) = (&mut entry, current) {
        fields.insert("programTitle".into(), Value::from(program.title()));
        let bank_pc = program.bank_pc().to_array();
        fields.insert("bankPC".into(), Value::from(bank_pc.as_slice()));
    }
    entry
}

/// Returns `ProgramList`'s data for `programs`: an object for each, with its
/// title, its bank select and Program Change as `bankPC`, and its
/// categories, if it has any.
pub(super) fn program_list(programs: &[Program]) -> Vec<u8> {
    let list = programs
        .iter()
        .map(|program| {
            let mut fields = Map::new();
            fields.insert("title".into(), Value::from(program.title()));
            let bank_pc = program.bank_pc().to_array();
            fields.insert("bankPC".into(), Value::from(bank_pc.as_slice()));
            if !program.categories().is_empty() {
                fields.insert("category".into(), Value::from(program.categories()));
            }
            Value::Object(fields)
        })
        .collect();
    to_bytes(&Value::Array(list))
}

/// Returns the places of the entries of a list of `len` that a Get with
/// `offset` and `limit` asks for (the common rules for Property Exchange,
/// section 8.6.2).
///
/// Without an offset the page starts at 0, and without a limit it runs to
/// the end, so a Get with neither gets the whole list. An offset past the end
/// and a limit of 0, which the common rules don't allow, get no entry.
pub(super) fn page(len: usize, offset: Option<u32>, limit: Option<u32>) -> Range<usize> {
    let wide = |value: u32| usize::try_from(value).unwrap_or(usize::MAX);
    let start = offset.map_or(0, wide).min(len);
    let end = limit.map_or(len, |limit| start.saturating_add(wide(limit)).min(len));
    start..end
}

/// Returns `value` as JSON of 7-bit ASCII.
fn to_bytes(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_json(&mut bytes, value);
    bytes
}
