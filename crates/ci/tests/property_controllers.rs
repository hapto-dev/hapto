//! Tests of the controller lists, `ChCtrlList`, `AllCtrlList` and
//! `CtrlMapList`, the link from `ChannelList`, and `Controllers`:
//! - A device with controllers lists the three in `ResourceList`, the first
//!   two as ones that can be subscribed to, none with `requireResId`, which
//!   the Controller Resources set, and `CtrlMapList` only while a controller
//!   that the lists serve has labels. A device without controllers serves
//!   none of them.
//! - `ChCtrlList` lists each controller by priority, the ones without one
//!   last, with what it says under the names of the lists and nothing that
//!   the lists take by default. A `typeHint` of `valueSelect` without labels
//!   is left out. `AllCtrlList` lists each on the 16 channels of each group,
//!   or on the channels that the device uses alone. `CtrlMapList` lists a
//!   controller's labels by its `ctrlMapId`.
//! - The lists serve a message once for each use, the first controller that
//!   names it kept, so one that only sends it and one that only reads it are
//!   both served.
//! - A request without the `resId` that a list needs gets status 400, with
//!   another 404, a Set of any of them 405, and a subscription to
//!   `CtrlMapList` 405. A device without controllers refuses a subscription
//!   to either list of controllers with 404.
//! - `ChannelList`'s entry at channel 1 links `ChCtrlList`, beside
//!   `ProgramList`'s link, and again for its cluster when it has one. A
//!   device with controllers alone gets the entry of a device in Mode 1.
//! - The builder leaves out what the lists can't serve: steps and a range
//!   together, no steps, an empty title or label, and a `paramPath` past 256
//!   bytes.
//! - `without_default` removes a controller's default and changes nothing
//!   else that the entry says.
//! - A controller that applies on some channels alone is listed in
//!   `AllCtrlList` on those, and in `ChCtrlList` only if one is the first
//!   group's channel 1.
//! - `Controllers` keeps its strings, keeps and drops entries in order and
//!   changes one in place, and a stepped value sits in its step's middle.

#![cfg(feature = "pe")]

mod common;

use common::pe::{Link, chunks, line, one_chunk, pe_config, pe_rig};
use common::rig::{Rig, TestDevice};
use hapto_ci::property::{Command, Header, status};
use hapto_ci::{
    Body, ControllerEntry, ControllerMessage, Controllers, PropertyRequest, TypeHint, Usage,
    step_value,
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

/// Returns control change `number`.
fn cc(number: u8) -> ControllerMessage {
    ControllerMessage::ControlChange(number)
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

/// Returns the entries of `AllCtrlList`, which must be a list.
fn all_ctrl_list(link: &mut Link) -> Vec<Value> {
    let (header, data) = link.get("AllCtrlList");
    assert_eq!(header.status, Some(status::OK));
    data.as_array().expect("a list").clone()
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
            json!({"resource": "ChCtrlList", "canSubscribe": true, "encodings": encodings}),
            json!({"resource": "CtrlMapList", "encodings": encodings}),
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
    let entries = all_ctrl_list(&mut link);
    assert_eq!(entries.len(), 4 * 16);
    let four = the_four();
    for (place, entry) in entries.iter().enumerate() {
        let mut expected = four[place / 16].clone();
        expected["channel"] = json!(place % 16 + 1);
        assert_eq!(*entry, expected, "{place}");
    }
}

#[test]
fn all_ctrl_list_lists_16_channels_for_each_group_or_the_channels_that_the_device_uses() {
    let mut config = pe_config();
    config.groups = 2;
    let mut link = Link::new(Rig::with(config.clone(), with_controllers()), 4096);
    let entries = all_ctrl_list(&mut link);
    assert_eq!(entries.len(), 4 * 32);
    let four = the_four();
    for (place, entry) in entries.iter().enumerate() {
        let mut expected = four[place / 32].clone();
        expected["channel"] = json!(place % 32 + 1);
        assert_eq!(*entry, expected, "{place}");
    }
    // Channels 1 and 3 of each group, which count on across the groups.
    config.channels = 0b101;
    let mut link = Link::new(Rig::with(config, with_controllers()), 4096);
    let entries = all_ctrl_list(&mut link);
    let channels: Vec<u64> = entries
        .iter()
        .filter_map(|entry| entry["channel"].as_u64())
        .collect();
    assert_eq!(channels, [1, 3, 17, 19].repeat(4));
    let titles: Vec<&str> = entries
        .iter()
        .step_by(4)
        .filter_map(|entry| entry["title"].as_str())
        .collect();
    assert_eq!(titles, ["Sustain", "Volume", "Filter mode", "Pressure"]);
}

#[test]
fn a_controller_that_applies_on_some_channels_is_listed_on_those_alone() {
    let mut config = pe_config();
    config.groups = 2;
    let mut device = TestDevice::piano();
    device.controllers.push("Everywhere", cc(1));
    // Channel 3 of the first group and channel 1 of the second.
    device
        .controllers
        .push("Some", cc(2))
        .only_on(0, 0b100)
        .only_on(1, 0b1);
    device.controllers.push("Nowhere", cc(3)).only_on(0, 0);
    device.controllers.push("Channel 1", cc(4)).only_on(0, 0b1);
    let mut link = Link::new(Rig::with(config, device), 4096);
    let entries = all_ctrl_list(&mut link);
    let on = |title: &str| -> Vec<u64> {
        entries
            .iter()
            .filter(|entry| entry["title"] == title)
            .filter_map(|entry| entry["channel"].as_u64())
            .collect()
    };
    assert_eq!(on("Everywhere"), (1..=32).collect::<Vec<u64>>());
    assert_eq!(on("Some"), [3, 17]);
    assert_eq!(on("Nowhere"), [0_u64; 0]);
    assert_eq!(on("Channel 1"), [1]);
    // ChCtrlList is for channel 1 of the first group.
    let channel_1 = link.get_with(&controllers_header()).1;
    let titles: Vec<&str> = channel_1
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["title"].as_str())
        .collect();
    assert_eq!(titles, ["Everywhere", "Channel 1"]);
}

#[test]
fn a_controller_applies_on_every_channel_until_it_says_otherwise() {
    let mut controllers = Controllers::new();
    controllers.push("Everywhere", cc(1));
    controllers
        .push("Two", cc(2))
        .only_on(3, 0b10)
        .only_on(3, 0b1000);
    // A group past 15 names nothing.
    controllers.push("Past", cc(3)).only_on(16, u16::MAX);
    let everywhere = controllers.get(0).expect("listed");
    assert!(everywhere.applies_on(0, 0) && everywhere.applies_on(15, 15));
    let two = controllers.get(1).expect("listed");
    assert!(two.applies_on(3, 1) && two.applies_on(3, 3));
    assert!(!two.applies_on(3, 0) && !two.applies_on(2, 1));
    // A channel or a group past 15 is none of them.
    assert!(!two.applies_on(3, 16) && !two.applies_on(16, 1));
    let past = controllers.get(2).expect("listed");
    assert!(!past.applies_on(0, 0) && !past.applies_on(15, 15));
    // A new controller written into the kept room applies everywhere again.
    controllers.clear();
    controllers.push("Again", cc(2));
    assert!(controllers.get(0).expect("listed").applies_on(0, 0));
}

#[test]
fn each_usage_and_type_hint_goes_out_under_its_own_name() {
    let mut device = TestDevice::piano();
    let mut expected = Vec::new();
    let usages = [
        (Usage::Relative, "relative"),
        (Usage::Both, "both"),
        (Usage::None, "none"),
    ];
    for (number, (usage, name)) in (0..).zip(usages) {
        device.controllers.push("Sends", cc(number)).transmit(usage);
        expected.push(
            json!({"title": "Sends", "ctrlType": "cc", "ctrlIndex": [number],
                             "transmit": name}),
        );
        device
            .controllers
            .push("Reads", cc(number + 10))
            .recognize(usage);
        expected.push(
            json!({"title": "Reads", "ctrlType": "cc", "ctrlIndex": [number + 10],
                             "transmit": "none", "recognize": name}),
        );
    }
    let hints = [
        (TypeHint::Continuous, "continuous"),
        (TypeHint::Momentary, "momentary"),
        (TypeHint::Toggle, "toggle"),
        (TypeHint::Relative, "relative"),
        (TypeHint::ValueSelect, "valueSelect"),
    ];
    // Each has a label, without which a hint of valueSelect is left out.
    for (number, (hint, name)) in (20..).zip(hints) {
        device
            .controllers
            .push("Played", cc(number))
            .hint(hint)
            .label(0, "Off");
        expected.push(
            json!({"title": "Played", "ctrlType": "cc", "ctrlIndex": [number],
                             "transmit": "none", "typeHint": name,
                             "ctrlMapId": format!("cc{number}")}),
        );
    }
    let mut link = Link::new(pe_rig(device), 4096);
    let (header, data) = link.get_with(&controllers_header());
    assert_eq!(header.status, Some(status::OK));
    assert_eq!(data, Value::Array(expected));
}

#[test]
fn a_value_select_hint_without_labels_is_left_out() {
    let mut device = TestDevice::piano();
    device
        .controllers
        .push("Mode", cc(80))
        .steps(3)
        .hint(TypeHint::ValueSelect);
    let mut link = Link::new(pe_rig(device), 4096);
    assert_eq!(
        link.get_with(&controllers_header()).1,
        json!([{"title": "Mode", "ctrlType": "cc", "ctrlIndex": [80], "stepCount": 3,
                "transmit": "none"}])
    );
}

#[test]
fn the_lists_serve_a_message_once_for_each_use_and_keep_the_first_controller() {
    let mut device = TestDevice::piano();
    let controllers = &mut device.controllers;
    controllers.push("Cutoff", cc(74)).label(0, "Closed");
    // Its priority would put it first, but it comes after another of its
    // message and use, so it is left out with its labels.
    controllers
        .push("Brightness", cc(74))
        .priority(1)
        .label(1, "Dark");
    // One that only sends the modulation wheel and one that only reads it.
    controllers
        .push("Wheel out", cc(1))
        .transmit(Usage::Absolute)
        .recognize(Usage::None);
    controllers.push("Wheel in", cc(1));
    let mut link = Link::new(pe_rig(device), 4096);
    let served = json!([
        {"title": "Cutoff", "ctrlType": "cc", "ctrlIndex": [74], "transmit": "none",
         "ctrlMapId": "cc74"},
        {"title": "Wheel out", "ctrlType": "cc", "ctrlIndex": [1], "recognize": "none"},
        {"title": "Wheel in", "ctrlType": "cc", "ctrlIndex": [1], "transmit": "none"},
    ]);
    assert_eq!(link.get_with(&controllers_header()).1, served);
    let entries = all_ctrl_list(&mut link);
    assert_eq!(entries.len(), 3 * 16);
    for (place, entry) in entries.iter().enumerate() {
        let mut expected = served[place / 16].clone();
        expected["channel"] = json!(place % 16 + 1);
        assert_eq!(*entry, expected, "{place}");
    }
    assert_eq!(
        link.get_with(&map_header("cc74")).1,
        json!([{"value": 0, "title": "Closed"}])
    );
}

#[test]
fn the_labels_of_a_controller_that_the_lists_leave_out_have_no_map() {
    let mut device = TestDevice::piano();
    device.controllers.push("Cutoff", cc(74));
    device
        .controllers
        .push("Brightness", cc(74))
        .label(1, "Dark");
    let mut link = Link::new(pe_rig(device), 4096);
    assert_eq!(
        listed(&mut link),
        ["DeviceInfo", "ChannelList", "AllCtrlList", "ChCtrlList"]
    );
    assert_eq!(
        status_of(&mut link, PropertyRequest::Get, &map_header("cc74")),
        Some(status::NOT_FOUND)
    );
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
fn a_request_of_ch_ctrl_list_that_names_no_collection_or_another_is_refused() {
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
}

#[test]
fn a_set_of_a_controller_list_or_a_subscription_to_ctrl_map_list_gets_status_405() {
    let mut link = Link::new(pe_rig(with_controllers()), 4096);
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
fn a_subscription_to_a_list_of_controllers_of_a_device_without_any_gets_status_404() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    for header in [controllers_header(), Header::request("AllCtrlList")] {
        assert_eq!(
            status_of(&mut link, PropertyRequest::Subscription, &start(&header)),
            Some(status::NOT_FOUND),
            "{header:?}"
        );
    }
}

#[test]
fn channel_list_links_ch_ctrl_list_at_channel_1_and_for_its_cluster() {
    let link_to = json!({"resource": "ChCtrlList", "resId": "controllers", "title": "Controllers"});
    let cluster = json!({
        "resource": "ChCtrlList",
        "resId": "controllers",
        "title": "Controllers",
        "role": "cluster",
    });
    // The Piano Profile is on at channel 1 alone, so its entry carries the
    // plain link alone.
    let mut link = Link::new(pe_rig(with_controllers()), 4096);
    assert_eq!(
        link.get("ChannelList").1,
        json!([{"title": "Channel 1", "channel": 1, "links": [link_to]}])
    );
    // On channels 1 to 4, its entry has a cluster of the three after the
    // first, where the device reads its controllers too.
    link.rig.device.offers[0].channels = 4;
    assert_eq!(
        link.get("ChannelList").1,
        json!([{"title": "Channels 1 to 4", "channel": 1, "clusterChannelStart": 2,
                "clusterLength": 3, "clusterType": "profile", "links": [link_to, cluster]}])
    );
    // With no profile on, the device is in Mode 1, whose entry has a
    // cluster of the 16 channels.
    link.rig.device.offers[0].on = false;
    let channels = link.get("ChannelList").1;
    assert_eq!(channels[0]["clusterMidiMode"], 1);
    assert_eq!(channels[0]["links"], json!([link_to, cluster]));
    // With programs too, both links, ProgramList's first.
    let mut device = TestDevice::with_programs();
    device.controllers = with_controllers().controllers;
    let mut link = Link::new(pe_rig(device), 4096);
    let links = &link.get("ChannelList").1[0]["links"];
    assert_eq!(links[0]["resource"], "ProgramList");
    assert_eq!(links[1], link_to);
}

#[test]
fn the_builder_leaves_out_what_the_lists_can_t_serve() {
    // The limit counts bytes, and each "é" is two of them.
    let path = format!("/{}a", "é".repeat(127));
    let longer = format!("/{}", "é".repeat(128));
    assert_eq!((path.len(), longer.len()), (256, 257));
    let mut device = TestDevice::piano();
    let controllers = &mut device.controllers;
    // A range takes the place of steps, and steps the place of a range.
    controllers.push("Range", cc(1)).steps(4).min_max(10, 5);
    controllers.push("Steps", cc(2)).min_max(1, 2).steps(4);
    controllers.push("No steps", cc(3)).steps(0);
    controllers
        .push("Named", cc(4))
        .title("")
        .label(0, "")
        .param_path(&path);
    controllers.push("", cc(5));
    controllers.push("Too long", cc(6)).param_path(&longer);
    controllers.push("First", cc(7)).priority(0);
    controllers.push("Last", cc(8)).priority(9);
    // The responder's copy of the list writes each title again, so only the
    // device's own list shows what `title` wrote.
    assert_eq!(
        controllers.get(3).map(ControllerEntry::title),
        Some("Unnamed")
    );
    let mut link = Link::new(pe_rig(device), 4096);
    assert_eq!(
        link.get_with(&controllers_header()).1,
        json!([
            {"title": "First", "ctrlType": "cc", "ctrlIndex": [7], "priority": 1,
             "transmit": "none"},
            {"title": "Last", "ctrlType": "cc", "ctrlIndex": [8], "priority": 5,
             "transmit": "none"},
            {"title": "Range", "ctrlType": "cc", "ctrlIndex": [1], "minMax": [5, 10],
             "transmit": "none"},
            {"title": "Steps", "ctrlType": "cc", "ctrlIndex": [2], "stepCount": 4,
             "transmit": "none"},
            {"title": "No steps", "ctrlType": "cc", "ctrlIndex": [3], "transmit": "none"},
            {"title": "Unnamed", "ctrlType": "cc", "ctrlIndex": [4], "transmit": "none",
             "paramPath": path},
            {"title": "Unnamed", "ctrlType": "cc", "ctrlIndex": [5], "transmit": "none"},
            {"title": "Too long", "ctrlType": "cc", "ctrlIndex": [6], "transmit": "none"},
        ])
    );
}

/// Returns where the title, the path and the first label's title of
/// `controller` keep their bytes.
fn buffers(controller: &ControllerEntry) -> [*const u8; 3] {
    let label = controller.labels().first().expect("a label");
    [
        controller.title().as_ptr(),
        controller.param_path().as_ptr(),
        label.1.as_ptr(),
    ]
}

#[test]
fn without_default_leaves_the_rest_of_an_entry_as_it_was() {
    // Steps and a range can't go together, so each has an entry of its own.
    let everything = |controllers: &mut Controllers, number| {
        controllers
            .push("Damper", cc(number))
            .priority(2)
            .param_path("/Pedals/Damper")
            .hint(TypeHint::ValueSelect)
            .transmit(Usage::Both)
            .recognize(Usage::Relative)
            .only_on(1, 0b101)
            .label(7, "Seven");
    };
    let mut expected = Controllers::new();
    everything(&mut expected, 1);
    expected.edit(0).expect("listed").steps(4);
    everything(&mut expected, 2);
    expected.edit(1).expect("listed").min_max(5, 10);
    let mut controllers = expected.clone();
    for place in 0..2 {
        controllers.edit(place).expect("listed").default_value(9);
    }
    assert_ne!(controllers, expected);
    for place in 0..2 {
        controllers.edit(place).expect("listed").without_default();
    }
    assert_eq!(controllers, expected);
}

#[test]
fn controllers_write_a_controller_into_the_strings_that_they_kept() {
    let mut controllers = Controllers::new();
    controllers
        .push("A long title", cc(1))
        .param_path("/A/long/path")
        .label(0, "A long label");
    controllers
        .push("Another long title", cc(2))
        .param_path("/Another/long/path")
        .label(0, "Another long label");
    let first = buffers(controllers.get(0).expect("listed"));
    let second = buffers(controllers.get(1).expect("listed"));
    controllers.clear();
    controllers
        .push("Short", cc(3))
        .param_path("/Short")
        .label(1, "Short");
    let short = controllers.get(0).expect("listed");
    assert_eq!(
        (short.title(), short.param_path(), short.labels()),
        ("Short", "/Short", &[(1, "Short".to_owned())][..])
    );
    assert_eq!(buffers(short), first);
    // Retain keeps the strings of the controller that it drops for the next
    // one.
    controllers
        .push("Kept", cc(4))
        .param_path("/Kept")
        .label(0, "Kept");
    controllers.retain(|controller| controller.title() != "Short");
    controllers
        .push("Next", cc(5))
        .param_path("/Next")
        .label(0, "Next");
    assert_eq!(buffers(controllers.get(0).expect("listed")), second);
    assert_eq!(buffers(controllers.get(1).expect("listed")), first);
    // A copy writes into the strings that the list kept too.
    let mut copy = Controllers::new();
    copy.copy_from(&controllers);
    let kept = buffers(copy.get(0).expect("listed"));
    controllers.retain(|controller| controller.title() == "Next");
    copy.copy_from(&controllers);
    assert_eq!(copy, controllers);
    assert_eq!(buffers(copy.get(0).expect("listed")), kept);
}

#[test]
fn controllers_keep_and_drop_entries_in_order_and_change_one_in_place() {
    let mut controllers = Controllers::new();
    controllers
        .push("Mode", cc(1))
        .priority(2)
        .hint(TypeHint::Toggle)
        .label(0, "Off")
        .label(u32::MAX, "On");
    // A controller in kept room starts with nothing said.
    controllers.clear();
    controllers.push("Short", cc(2));
    let first = controllers.get(0).expect("listed");
    assert_eq!(
        (
            first.labels().len(),
            first.priority(),
            first.hint(),
            first.transmit()
        ),
        (0, None, None, Usage::None)
    );
    controllers.edit(0).expect("listed").priority(3);
    assert_eq!(
        controllers.get(0).and_then(ControllerEntry::priority),
        Some(3)
    );
    assert!(controllers.edit(1).is_none());
    // Retain keeps the order of those that it keeps.
    for number in 3..6 {
        controllers.push("More", cc(number));
    }
    controllers.retain(|controller| controller.message() != cc(4));
    let numbers: Vec<ControllerMessage> =
        controllers.iter().map(ControllerEntry::message).collect();
    assert_eq!(numbers, [2, 3, 5].map(cc).to_vec());
    assert_eq!(controllers.place_of(cc(5)), Some(2));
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
}

#[test]
fn a_stepped_value_sits_in_the_middle_of_its_step() {
    // Of two steps, the first is 0 and the second the most value, as MIDI
    // 2.0's bit scaling sends them.
    assert_eq!(step_value(0, 2), Some(0));
    assert_eq!(step_value(1, 2), Some(u32::MAX));
    assert_eq!(step_value(7, 8), Some(4_026_531_840));
    assert_eq!(step_value(0, 3), Some(715_827_882));
    // No step is past the steps.
    assert_eq!(step_value(5, 5), None);
    assert_eq!(step_value(0, 0), None);
}
