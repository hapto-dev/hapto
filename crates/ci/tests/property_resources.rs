//! Tests of the resources that the responder serves:
//! - `ResourceList` lists exactly `DeviceInfo` and `ChannelList`, each of which
//!   a Get then gets, and not itself, and a resource that it doesn't list gets
//!   status 404, its name's case included.
//! - `DeviceInfo` carries the Reply to Discovery's ids, 14-bit ones as two
//!   bytes, the names and the product instance id.
//! - `ChannelList` has an entry for each profile that is on at a channel of
//!   the responder's groups, in order, numbered on across the groups. One
//!   that plays on several channels has its Manager Channel there and a
//!   cluster of the channels after it. An offer at a channel past 15 adds no
//!   entry.
//! - A Set of a resource that can only be read gets status 405, one of a
//!   resource that the device doesn't serve 404, and a header without a
//!   resource, or that isn't JSON, 400. Flow control gets 406.
//! - A configuration of Property Exchange that its rules don't allow is
//!   refused, and so is one that takes less than 512 bytes.

#![cfg(feature = "pe")]

mod common;

use common::pe::{Link, chunks, pe_config, pe_rig};
use common::rig::{Rig, TestDevice};
use common::{MPE, PIANO};
use hapto_ci::property::{Header, status};
use hapto_ci::{
    Address, Body, ConfigError, Identity, Offer, PropertyChunk, PropertyExchange, Responder,
};
use serde_json::json;

/// Returns the status of the reply to a request of `body`'s kind with
/// `header`, sent to a responder of `link`.
fn status_of(
    link: &mut Link,
    kind: fn(PropertyChunk<'static>) -> Body<'static>,
    header: &'static [u8],
) -> Option<u16> {
    let chunk = PropertyChunk {
        request: 4,
        header,
        chunks: 1,
        chunk: 1,
        data: b"",
    };
    let message = hapto_ci::Message::new(
        0,
        Address::FunctionBlock,
        link.initiator.muid(),
        link.device(),
        kind(chunk),
    );
    let sent = link.rig.send(message);
    let found = chunks(&sent);
    let [(_, _, chunk, _)] = found.as_slice() else {
        panic!("not one reply: {found:?}");
    };
    let header = Header::read(chunk.header).expect("a header");
    assert!(header.message.is_some() || header.status == Some(status::OK));
    header.status
}

#[test]
fn resource_list_lists_exactly_what_the_responder_serves() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let (header, list) = link.get("ResourceList");
    assert_eq!(header, Header::reply(status::OK));
    let encodings = json!(["ASCII", "Mcoded7", "zlib+Mcoded7"]);
    assert_eq!(
        list,
        json!([
            {"resource": "DeviceInfo", "encodings": encodings},
            {"resource": "ChannelList", "canSubscribe": true, "encodings": encodings},
        ])
    );
    for entry in list.as_array().expect("a list") {
        let resource = entry["resource"].as_str().expect("a name");
        assert_eq!(link.get(resource).0.status, Some(status::OK), "{resource}");
    }
    for unlisted in [
        "JSONSchema",
        "ProgramList",
        "ChCtrlList",
        "deviceinfo",
        "X-Mine",
        "",
    ] {
        let (header, data) = link.get(unlisted);
        assert_eq!(
            (header.status, data),
            (Some(status::NOT_FOUND), serde_json::Value::Null),
            "{unlisted}"
        );
    }
}

#[test]
fn device_info_carries_the_identity_the_names_and_the_serial_number() {
    let mut config = pe_config();
    config.identity = Identity {
        manufacturer: [0x00, 0x21, 0x7F],
        family: 0x1234,
        model: 0x3FFF,
        revision: [1, 2, 3, 4],
    };
    let mut link = Link::new(Rig::with(config, TestDevice::piano()), 4096);
    let (_, info) = link.get("DeviceInfo");
    assert_eq!(
        info,
        json!({
            "manufacturerId": [0, 33, 127],
            "familyId": [0x34, 0x24],
            "modelId": [127, 127],
            "versionId": [1, 2, 3, 4],
            "manufacturer": "Hapto Tests",
            "family": "Test Pianos",
            "model": "Upright",
            "version": "0.1.0",
            "serialNumber": "UNIT-0001",
        })
    );
    // Without a product instance id there is no serial number.
    let mut config = pe_config();
    config.product_instance_id = None;
    let mut link = Link::new(Rig::with(config, TestDevice::piano()), 4096);
    assert!(link.get("DeviceInfo").1.get("serialNumber").is_none());
}

#[test]
fn channel_list_has_an_entry_for_each_profile_that_is_on_at_a_channel() {
    let device = TestDevice {
        offers: vec![
            Offer {
                channels: 4,
                max_channels: 16,
                ..Offer::channel(MPE, 0, 9, true)
            },
            Offer::channel(PIANO, 0, 0, true),
            // Off, so it plays on no channel.
            Offer::channel(PIANO, 0, 3, false),
            // A group's and a function block's profile name no channel.
            Offer::group(PIANO, 0, true),
            Offer::function_block(PIANO, true),
            // On a group that the responder doesn't reply on.
            Offer::channel(PIANO, 1, 0, true),
        ],
        ..TestDevice::default()
    };
    let mut link = Link::new(pe_rig(device), 4096);
    let (_, list) = link.get("ChannelList");
    assert_eq!(
        list,
        json!([
            {"title": "Channel 1", "channel": 1},
            {"title": "Channels 10 to 13", "channel": 10, "clusterChannelStart": 11, "clusterLength": 3, "clusterType": "profile"},
        ])
    );
}

#[test]
fn channel_list_numbers_channels_on_across_the_groups() {
    let mut config = pe_config();
    config.groups = 2;
    let device = TestDevice {
        offers: vec![
            Offer::channel(PIANO, 1, 15, true),
            Offer {
                channels: 20,
                max_channels: 32,
                ..Offer::channel(MPE, 0, 0, true)
            },
        ],
        ..TestDevice::default()
    };
    let mut link = Link::new(Rig::with(config, device), 4096);
    let (_, list) = link.get("ChannelList");
    assert_eq!(
        list,
        json!([
            {"title": "Channels 1 to 20", "channel": 1, "clusterChannelStart": 2, "clusterLength": 19, "clusterType": "profile"},
            {"title": "Channel 32", "channel": 32},
        ])
    );
}

#[test]
fn an_offer_at_a_channel_past_15_adds_no_entry() {
    let mut config = pe_config();
    config.groups = 2;
    let device = TestDevice {
        offers: vec![
            Offer::channel(PIANO, 1, 241, true),
            Offer {
                channels: 2,
                max_channels: 16,
                ..Offer::channel(MPE, 1, 14, true)
            },
        ],
        ..TestDevice::default()
    };
    let mut link = Link::new(Rig::with(config, device), 4096);
    let (_, list) = link.get("ChannelList");
    assert_eq!(
        list,
        json!([
            {"title": "Channels 31 to 32", "channel": 31, "clusterChannelStart": 32, "clusterLength": 1, "clusterType": "profile"},
        ])
    );
}

#[test]
fn a_set_of_a_resource_that_can_only_be_read_gets_status_405() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    for (header, expected) in [
        (&br#"{"resource":"DeviceInfo"}"#[..], status::NOT_ALLOWED),
        (br#"{"resource":"ChannelList"}"#, status::NOT_ALLOWED),
        (br#"{"resource":"ResourceList"}"#, status::NOT_ALLOWED),
        (br#"{"resource":"X-Mine"}"#, status::NOT_FOUND),
        (br#"{"resId":"a"}"#, status::BAD_REQUEST),
        (b"resource", status::BAD_REQUEST),
    ] {
        assert_eq!(
            status_of(&mut link, Body::PropertySet, header),
            Some(expected)
        );
    }
    // `DeviceInfo` hasn't changed.
    assert_eq!(link.get("DeviceInfo").1["model"], "Upright");
}

#[test]
fn a_get_without_a_resource_or_with_flow_control_is_refused() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    for (header, expected) in [
        (&br#"{"resId":"a"}"#[..], status::BAD_REQUEST),
        (b"not JSON", status::BAD_REQUEST),
        (br#"{"resource":7}"#, status::BAD_REQUEST),
        (
            br#"{"resource":"DeviceInfo","flowControl":true}"#,
            status::FLOW_CONTROL_NOT_SUPPORTED,
        ),
    ] {
        assert_eq!(
            status_of(&mut link, Body::PropertyGet, header),
            Some(expected)
        );
    }
}

#[test]
fn a_configuration_that_property_exchange_doesn_t_allow_is_refused() {
    let names = ["Hapto", "Family", "Model", "1.0"];
    for empty in 0..4 {
        let mut named = names;
        named[empty] = "";
        let mut config = pe_config();
        config.property_exchange = Some(PropertyExchange::new(
            named[0], named[1], named[2], named[3],
        ));
        assert_eq!(
            Responder::new(config, 1).err(),
            Some(ConfigError::PropertyExchange)
        );
    }
    // A device of Property Exchange takes at least 512 bytes, even without
    // profiles.
    for (max_sysex, fits) in [(511, false), (512, true)] {
        let mut config = pe_config();
        config.profiles = false;
        config.max_sysex = max_sysex;
        assert_eq!(Responder::new(config, 1).is_ok(), fits, "{max_sysex}");
    }
    for (requests, fits) in [(0, false), (1, true), (127, true), (128, false)] {
        let mut config = pe_config();
        if let Some(pe) = &mut config.property_exchange {
            pe.requests = requests;
        }
        assert_eq!(Responder::new(config, 1).is_ok(), fits, "{requests}");
    }
}
