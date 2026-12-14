//! The data of the resources that a responder serves, from its
//! configuration and the device's offers (the Foundational Resources for
//! Property Exchange, sections 3 and 4).

use alloc::format;
use alloc::vec::Vec;

use serde_json::{Value, json};

use crate::property::header::write_json;
use crate::{Address, Config, Offer};

/// The encodings in which the responder sends each resource.
const ENCODINGS: [&str; 3] = ["ASCII", "Mcoded7", "zlib+Mcoded7"];

/// Returns `ResourceList`'s data: every resource that the responder serves,
/// which never lists `ResourceList` itself (the common rules for Property
/// Exchange, section 14).
///
/// Each entry leaves out what the resource's own specification gives by
/// default, as section 14.3 allows, so only the subscription to `ChannelList`
/// and the encodings are listed.
pub(super) fn resource_list() -> Vec<u8> {
    let list = json!([
        { "resource": "DeviceInfo", "encodings": ENCODINGS },
        { "resource": "ChannelList", "canSubscribe": true, "encodings": ENCODINGS },
    ]);
    to_bytes(&list)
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
/// channel of the responder's groups, in order of channel.
///
/// Channels count from 1 at the first group and on across the groups, as
/// `ChannelList` counts them. A profile that plays on several channels gets
/// an entry at its first channel, which is its Manager Channel, and a cluster
/// of the channels after it, whose type is `profile`. A Manager Channel isn't
/// a member of its cluster (the Foundational Resources for Property
/// Exchange, section 4.4).
pub(super) fn channel_list(config: &Config, offers: &[Offer]) -> Vec<u8> {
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
    let list: Vec<Value> = channels
        .into_iter()
        .map(|(first, count)| {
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
        })
        .collect();
    to_bytes(&Value::Array(list))
}

/// Returns `value` as JSON of 7-bit ASCII.
fn to_bytes(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_json(&mut bytes, value);
    bytes
}
