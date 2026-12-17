//! Tests of the controller lists, `ChCtrlList`, `AllCtrlList` and
//! `CtrlMapList`, and the link from `ChannelList`:
//! - A device with controllers lists the three in `ResourceList`, the first
//!   two as ones that can be subscribed to and the two that need one with
//!   `requireResId`, and `CtrlMapList` only while a controller has labels. A
//!   device without controllers serves none of them.
//! - `ChCtrlList` lists each controller by priority, the ones without one
//!   last, with what it says and nothing that the lists take by default.
//!   `AllCtrlList` lists each on channels 1 to 16. `CtrlMapList` lists a
//!   controller's labels by its `ctrlMapId`.
//! - A request without the `resId` that a list needs gets status 400, with
//!   another 404, a Set of any of them 405, and a subscription to
//!   `CtrlMapList` 405.
//! - `ChannelList`'s entry at channel 1 links `ChCtrlList`, beside
//!   `ProgramList`'s link, and a device with controllers alone gets the
//!   entry of a device in Mode 1.
//! - A change of the controllers, a label alone among them, notifies the
//!   subscribers of both lists of controllers alone, and when the
//!   controllers are gone the responder ends those subscriptions and
//!   notifies `ChannelList`'s.
//! - `Controllers` keeps its strings, keeps and drops entries in order,
//!   changes one in place, and a stepped value sits in its step's middle.

#![cfg(feature = "pe")]

mod common;

use common::pe::{
    Link, chunks, line, one_chunk, pe_rig, programs_header, subscribe, subscription_messages,
};
use common::rig::TestDevice;
use hapto_ci::property::{Command, Header, status};
use hapto_ci::{
    Body, ControllerEntry, ControllerMessage, Controllers, PropertyRequest, Usage, step_value,
};
use serde_json::{Value, json};

/// Returns the header of a request of `ChCtrlList`'s one collection.
fn controllers_header() -> Header {
    let mut header = Header::request("ChCtrlList");
    header.res_id = Some("controllers".into());
    header
}

/// Returns the header of a request of `CtrlMapList` for `id`.
fn map_header(id: &str) -> Header {
    let mut header = Header::request("CtrlMapList");
    header.res_id = Some(id.into());
    header
}

/// Returns the device with controllers that the tests share.
fn with_controllers() -> TestDevice {
    TestDevice::with_controllers()
}

/// Returns the four controllers of [`with_controllers`] as `ChCtrlList`
/// lists them, by priority.
fn the_four() -> Value {
    json!([
        {"title": "Sustain", "ctrlType": "cc", "ctrlIndex": [64], "priority": 1, "default": 0,
         "transmit": "none", "typeHint": "momentary"},
        {"title": "Volume", "ctrlType": "cc", "ctrlIndex": [7, 39], "priority": 2,
         "default": 3_221_225_472_u32, "transmit": "none", "paramPath": "/Mix/Volume"},
        {"title": "Filter mode", "ctrlType": "cc", "ctrlIndex": [80], "stepCount": 3,
         "transmit": "none", "typeHint": "valueSelect", "ctrlMapId": "cc80"},
        {"title": "Pressure", "ctrlType": "chPress", "minMax": [0, 2_147_483_648_u32]},
    ])
}

/// Returns the status of the reply to one chunk of `kind` with `header`.
fn status_of(link: &mut Link, kind: PropertyRequest, header: &Header) -> Option<u16> {
    let line = line(header);
    let chunk = one_chunk(5, &line);
    let body = match kind {
        PropertyRequest::Get => Body::PropertyGet(chunk),
        PropertyRequest::Set => Body::PropertySet(chunk),
        _ => Body::Subscription(chunk),
    };
    let sent = link.send(body);
    let found = chunks(&sent);
    let [(_, _, chunk, _)] = found.as_slice() else {
        panic!("not one reply: {found:?}");
    };
    Header::read(chunk.header).expect("a header").status
}

/// Returns `header` as the start of a subscription.
fn start(header: &Header) -> Header {
    let mut start = header.clone();
    start.command = Some(Command::Start);
    start
}

/// Returns the names of the resources that `ResourceList` lists.
fn listed(link: &mut Link) -> Vec<String> {
    let (_, list) = link.get("ResourceList");
    list.as_array()
        .expect("a list")
        .iter()
        .filter_map(|entry| entry["resource"].as_str().map(String::from))
        .collect()
}

#[test]
fn resource_list_lists_the_controller_lists_while_the_device_has_controllers() {
    let mut link = Link::new(pe_rig(with_controllers()), 4096);
    let (_, list) = link.get("ResourceList");
    let encodings = json!(["ASCII", "Mcoded7", "zlib+Mcoded7"]);
    assert_eq!(
        list.as_array().expect("a list")[2..],
        [
            json!({"resource": "AllCtrlList", "canSubscribe": true, "encodings": encodings}),
            json!({"resource": "ChCtrlList", "canSubscribe": true, "requireResId": true,
                   "encodings": encodings}),
            json!({"resource": "CtrlMapList", "requireResId": true, "encodings": encodings}),
        ]
    );
    // Without labels there is no map to list.
    link.rig
        .device
        .controllers
        .retain(|controller| controller.labels().is_empty());
    assert_eq!(
        listed(&mut link),
        ["DeviceInfo", "ChannelList", "AllCtrlList", "ChCtrlList"]
    );
    link.rig.device.controllers.clear();
    assert_eq!(listed(&mut link), ["DeviceInfo", "ChannelList"]);
    for header in [
        controllers_header(),
        Header::request("AllCtrlList"),
        map_header("cc80"),
    ] {
        assert_eq!(
            status_of(&mut link, PropertyRequest::Get, &header),
            Some(status::NOT_FOUND),
            "{header:?}"
        );
    }
}

#[test]
fn ch_ctrl_list_lists_each_controller_by_priority() {
    let mut link = Link::new(pe_rig(with_controllers()), 4096);
    let (header, data) = link.get_with(&controllers_header());
    assert_eq!(header.status, Some(status::OK));
    assert_eq!(data, the_four());
}

#[test]
fn all_ctrl_list_lists_each_controller_on_every_channel() {
    let mut link = Link::new(pe_rig(with_controllers()), 4096);
    let (header, data) = link.get("AllCtrlList");
    assert_eq!(header.status, Some(status::OK));
    let entries = data.as_array().expect("a list");
    assert_eq!(entries.len(), 4 * 16);
    let four = the_four();
    for (place, entry) in entries.iter().enumerate() {
        let mut expected = four[place / 16].clone();
        expected["channel"] = json!(place % 16 + 1);
        assert_eq!(*entry, expected, "{place}");
    }
}

#[test]
fn ctrl_map_list_lists_a_controller_s_labels_by_its_ctrl_map_id() {
    let mut link = Link::new(pe_rig(with_controllers()), 4096);
    let (header, data) = link.get_with(&map_header("cc80"));
    assert_eq!(header.status, Some(status::OK));
    assert_eq!(
        data,
        json!([
            {"value": 715_827_882, "title": "Low pass"},
            {"value": 2_147_483_648_u32, "title": "Band pass"},
            {"value": 3_579_139_413_u32, "title": "High pass"},
        ])
    );
    // A controller without labels has no map.
    for (header, expected) in [
        (map_header("cc64"), status::NOT_FOUND),
        (Header::request("CtrlMapList"), status::BAD_REQUEST),
    ] {
        assert_eq!(
            status_of(&mut link, PropertyRequest::Get, &header),
            Some(expected)
        );
    }
}

#[test]
fn a_request_of_a_controller_list_that_names_no_collection_or_another_is_refused() {
    let mut link = Link::new(pe_rig(with_controllers()), 4096);
    let mut another = controllers_header();
    another.res_id = Some("ch1".into());
    for (header, expected) in [
        (Header::request("ChCtrlList"), status::BAD_REQUEST),
        (another, status::NOT_FOUND),
    ] {
        assert_eq!(
            status_of(&mut link, PropertyRequest::Get, &header),
            Some(expected)
        );
        assert_eq!(
            status_of(&mut link, PropertyRequest::Subscription, &start(&header)),
            Some(expected)
        );
    }
    for header in [
        controllers_header(),
        Header::request("AllCtrlList"),
        map_header("cc80"),
    ] {
        assert_eq!(
            status_of(&mut link, PropertyRequest::Set, &header),
            Some(status::NOT_ALLOWED)
        );
    }
    assert_eq!(
        status_of(
            &mut link,
            PropertyRequest::Subscription,
            &start(&map_header("cc80"))
        ),
        Some(status::NOT_ALLOWED)
    );
}

#[test]
fn channel_list_links_ch_ctrl_list_at_channel_1() {
    let link_to = json!({"resource": "ChCtrlList", "resId": "controllers", "title": "Controllers"});
    // The Piano Profile is on at channel 1, so its entry carries the link.
    let mut link = Link::new(pe_rig(with_controllers()), 4096);
    assert_eq!(
        link.get("ChannelList").1,
        json!([{"title": "Channel 1", "channel": 1, "links": [link_to]}])
    );
    // With no profile on, the device is in Mode 1.
    link.rig.device.offers[0].on = false;
    let channels = link.get("ChannelList").1;
    assert_eq!(channels[0]["clusterMidiMode"], 1);
    assert_eq!(channels[0]["links"], json!([link_to]));
    // With programs too, both links, ProgramList's first.
    let mut device = TestDevice::with_programs();
    device.controllers = with_controllers().controllers;
    let mut link = Link::new(pe_rig(device), 4096);
    let links = &link.get("ChannelList").1[0]["links"];
    assert_eq!(links[0]["resource"], "ProgramList");
    assert_eq!(links[1], link_to);
}

#[test]
fn a_change_of_the_controllers_notifies_their_lists_subscribers_alone() {
    let mut device = TestDevice::with_programs();
    device.controllers = with_controllers().controllers;
    let mut link = Link::new(pe_rig(device), 4096);
    let channel = subscribe(&mut link, &controllers_header());
    let all = subscribe(&mut link, &Header::request("AllCtrlList"));
    let _programs = subscribe(&mut link, &programs_header());
    let channels = subscribe(&mut link, &Header::request("ChannelList"));
    assert_eq!(subscription_messages(&mut link), []);
    if let Some(mut volume) = link.rig.device.controllers.edit(2) {
        volume.title("Main volume");
    }
    let mut both = vec![
        (Command::Notify, channel.clone()),
        (Command::Notify, all.clone()),
    ];
    both.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(subscription_messages(&mut link), both);
    // A label alone, which CtrlMapList lists, changes the lists too.
    if let Some(mut mode) = link.rig.device.controllers.edit(0) {
        mode.label(4_000_000_000, "Notch");
    }
    assert_eq!(subscription_messages(&mut link), both);
    // The controllers gone, their lists' subscriptions end, and ChannelList
    // loses its link.
    link.rig.device.controllers.clear();
    let mut expected = vec![
        (Command::End, channel),
        (Command::End, all),
        (Command::Notify, channels),
    ];
    expected.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(subscription_messages(&mut link), expected);
}

#[test]
fn controllers_keep_their_strings_and_change_in_place() {
    let mut controllers = Controllers::new();
    controllers
        .push("A long title", ControllerMessage::ControlChange(1))
        .label(0, "Off")
        .label(u32::MAX, "On")
        .priority(9);
    assert_eq!(
        controllers.get(0).and_then(ControllerEntry::priority),
        Some(5)
    );
    controllers
        .push("", ControllerMessage::PitchBend)
        .priority(0);
    let pitch = controllers.get(1).expect("listed");
    assert_eq!((pitch.title(), pitch.priority()), ("Unnamed", Some(1)));
    // A controller in kept room starts with nothing said.
    controllers.clear();
    controllers.push("Short", ControllerMessage::ControlChange(2));
    let first = controllers.get(0).expect("listed");
    assert_eq!(
        (first.labels().len(), first.priority(), first.transmit()),
        (0, None, Usage::None)
    );
    // Steps and a range can't be said together.
    controllers.edit(0).expect("listed").min_max(1, 2).steps(4);
    let first = controllers.get(0).expect("listed");
    assert_eq!((first.steps(), first.min_max()), (Some(4), None));
    assert!(controllers.edit(1).is_none());
    // Retain keeps the order of those that it keeps.
    for number in 3..6 {
        controllers.push("More", ControllerMessage::ControlChange(number));
    }
    controllers.retain(|controller| controller.message() != ControllerMessage::ControlChange(4));
    let numbers: Vec<ControllerMessage> =
        controllers.iter().map(ControllerEntry::message).collect();
    assert_eq!(
        numbers,
        [2, 3, 5].map(ControllerMessage::ControlChange).to_vec()
    );
    assert_eq!(
        controllers.position(ControllerMessage::ControlChange(5)),
        Some(2)
    );
    let mut copy = Controllers::new();
    copy.copy_from(&controllers);
    assert_eq!(copy, controllers);
}

#[test]
fn each_message_names_its_type_its_numbers_and_its_map() {
    for (message, ctrl_type, index, id) in [
        (ControllerMessage::ControlChange(74), "cc", vec![74], "cc74"),
        (
            ControllerMessage::ControlChange14 { msb: 7, lsb: 39 },
            "cc",
            vec![7, 39],
            "cc7_39",
        ),
        (
            ControllerMessage::ChannelPressure,
            "chPress",
            vec![],
            "chpress",
        ),
        (ControllerMessage::PolyPressure, "pPress", vec![], "ppress"),
        (
            ControllerMessage::Registered { bank: 0, index: 5 },
            "rpn",
            vec![0, 5],
            "rpn0_5",
        ),
        (
            ControllerMessage::Assignable { bank: 1, index: 2 },
            "nrpn",
            vec![1, 2],
            "nrpn1_2",
        ),
        (ControllerMessage::PitchBend, "pBend", vec![], "pbend"),
        (
            ControllerMessage::PerNoteRegistered(7),
            "pnrc",
            vec![7],
            "pnrc7",
        ),
        (
            ControllerMessage::PerNoteAssignable(200),
            "pnac",
            vec![200],
            "pnac200",
        ),
        (ControllerMessage::PerNotePitchBend, "pnp", vec![], "pnp"),
    ] {
        assert_eq!(
            (message.ctrl_type(), message.ctrl_index(), message.map_id()),
            (ctrl_type, index, id.to_owned())
        );
    }
    // M2-115's examples: the first of two steps is 0 and the second the
    // most, and none is past the steps.
    assert_eq!(step_value(0, 2), Some(0));
    assert_eq!(step_value(1, 2), Some(u32::MAX));
    assert_eq!(step_value(5, 5), None);
    assert_eq!(step_value(0, 0), None);
    assert_eq!(step_value(7, 8), Some(4_026_531_840));
}
