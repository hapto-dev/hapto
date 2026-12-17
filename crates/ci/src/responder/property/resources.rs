//! The data of the resources that a responder serves, from its
//! configuration, the device's offers and its programs (the Foundational
//! Resources for Property Exchange, sections 3 and 4, and the `ProgramList`
//! specification). The controller lists' data is in `controller_lists.rs`.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use serde_json::{Map, Value, json};

use super::controller_lists;
use super::controllers::Controllers;
use super::programs::{ProgramEntry, Programs};
use crate::property::header::write_json;
use crate::{Address, Config, Offer};

/// The encodings in which the responder sends each resource.
pub(super) const ENCODINGS: [&str; 3] = ["ASCII", "Mcoded7", "zlib+Mcoded7"];

/// The `resId` of the one collection that `ProgramList` lists, which
/// `ChannelList`'s link names.
pub(super) const PROGRAMS: &str = "programs";

/// The title of `ChannelList`'s link to the collection.
const PROGRAMS_TITLE: &str = "Programs";

/// Returns `ResourceList`'s data: every resource that the responder serves,
/// which never lists `ResourceList` itself (the common rules for Property
/// Exchange, section 14), `ProgramList` only while the device lists a
/// program, and the controller lists only while it lists a controller.
///
/// Each entry leaves out what the common rules give by default, as section
/// 14.3 allows, so `DeviceInfo` and `ChannelList` list only the subscription
/// to `ChannelList` and the encodings. `ProgramList`'s entry also states
/// `requireResId` and `canPaginate`, which its own specification sets by
/// default, because an initiator that reads only the common rules takes both
/// as false.
pub(super) fn resource_list(programs: bool, controllers: &Controllers) -> Vec<u8> {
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
    list.extend(controller_lists::resource_entries(controllers));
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

/// Returns `ChannelList`'s data: an entry for each profile that is on at a
/// channel of the responder's groups, in order of channel, and on the entry
/// at channel 1, the device's current program and a link to `ProgramList`
/// while it lists a program, and a link to `ChCtrlList` while it lists
/// controllers, again for the entry's cluster when it has one.
///
/// Channels count from 1 at the first group and on across the groups, as
/// `ChannelList` counts them. A profile that plays on several channels gets
/// an entry at its first channel, which is its Manager Channel, and a cluster
/// of the channels after it, whose type is `profile`. A Manager Channel isn't
/// a member of its cluster (the Foundational Resources for Property
/// Exchange, section 4.4).
///
/// With no profile on at a channel, the entry at channel 1 is the device's
/// in MIDI's Mode 1, Omni On, with a cluster of the first group's 16
/// channels and `clusterMidiMode` 1. A device in Mode 1 declares only that
/// one entry (the same section). So with a profile on at a channel, the
/// program and the links go on the profile's entry at channel 1, or on a
/// plain entry at channel 1 before the others.
pub(super) fn channel_list(
    config: &Config,
    offers: &[Offer],
    programs: &Programs,
    controllers: bool,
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
    let starts_at_one = channels.first().is_some_and(|&(first, _)| first == 1);
    let mut list: Vec<Value> = channels
        .into_iter()
        .map(|(first, count)| profile_entry(first, count))
        .collect();
    if !programs.is_empty() || controllers {
        if list.is_empty() {
            list.push(mode_one());
        } else if !starts_at_one {
            list.insert(0, json!({ "title": "Channel 1", "channel": 1 }));
        }
        if let Some(Value::Object(fields)) = list.first_mut() {
            add_links(fields, programs, controllers);
        }
    }
    to_bytes(&Value::Array(list))
}

/// Returns `ChannelList`'s entry for a profile on at channel `first` and
/// the `count - 1` channels after it.
fn profile_entry(first: u16, count: u16) -> Value {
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
}

/// Returns `ChannelList`'s one entry for a device in MIDI's Mode 1, Omni On:
/// its Basic Channel 1 and a cluster of the first group's 16 channels.
fn mode_one() -> Value {
    json!({
        "title": "Channels 1 to 16",
        "channel": 1,
        "clusterChannelStart": 1,
        "clusterLength": 16,
        "clusterMidiMode": 1,
    })
}

/// Adds to a `ChannelList` entry's `fields` the current program of
/// `programs`, if there is one, a link to `ProgramList` while there are
/// programs, and a link to `ChCtrlList` while there are `controllers`.
fn add_links(fields: &mut Map<String, Value>, programs: &Programs, controllers: bool) {
    let mut links = Vec::new();
    if !programs.is_empty() {
        if let Some(program) = programs.current_entry() {
            fields.insert("programTitle".into(), Value::from(program.title()));
            let bank_pc = program.bank_pc().to_array();
            fields.insert("bankPC".into(), Value::from(bank_pc.as_slice()));
        }
        links
            .push(json!({ "resource": "ProgramList", "resId": PROGRAMS, "title": PROGRAMS_TITLE }));
    }
    if controllers {
        links.push(controller_lists::link(false));
        // The device reads its controllers on every channel, so they are
        // the cluster's too.
        if fields.contains_key("clusterChannelStart") {
            links.push(controller_lists::link(true));
        }
    }
    fields.insert("links".into(), Value::Array(links));
}

/// Returns `ProgramList`'s data for `programs`: an object for each, with its
/// title, its bank select and Program Change as `bankPC`, and its
/// categories and tags, if it has any.
pub(super) fn program_list(programs: &[ProgramEntry]) -> Vec<u8> {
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
            if !program.tags().is_empty() {
                fields.insert("tags".into(), Value::from(program.tags()));
            }
            Value::Object(fields)
        })
        .collect();
    to_bytes(&Value::Array(list))
}

/// Returns the places of the entries of a list of `len` entries that a Get
/// with `offset` and `limit` asks for (the common rules for Property
/// Exchange, section 8.6.2).
///
/// Without an offset the page starts at 0, and without a limit it runs to
/// the end, so a Get with neither gets the whole list. An offset past the end
/// gets no entry, and so does a limit of 0, which the common rules don't
/// allow.
pub(super) fn page(len: usize, offset: Option<u32>, limit: Option<u32>) -> Range<usize> {
    let wide = |value: u32| usize::try_from(value).unwrap_or(usize::MAX);
    let start = offset.map_or(0, wide).min(len);
    let end = limit.map_or(len, |limit| start.saturating_add(wide(limit)).min(len));
    start..end
}

/// Returns `value` as JSON of 7-bit ASCII.
pub(super) fn to_bytes(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_json(&mut bytes, value);
    bytes
}
