//! Tests of `ProgramList` and the entry of `ChannelList` that links to it:
//! - A device with programs lists `ProgramList` in `ResourceList`, with
//!   `canSubscribe` and without the defaults that `ProgramList`'s
//!   specification sets, `requireResId` and `canPaginate`, and serves each
//!   program's title, `bankPC`, categories and tags, and `totalCount`. A
//!   device without programs serves none of it, and refuses a subscription
//!   to it.
//! - A Get pages by `offset` and `limit`: an offset past the end, a limit of
//!   0 and no limit, each with the whole list's `totalCount`.
//! - A Get or a subscription without the collection's `resId` gets status
//!   400, with another `resId` 404, and a Set 405.
//! - `ChannelList` names the current program and links to `ProgramList` on
//!   its entry at channel 1: the one entry of a device in Mode 1 when no
//!   profile is on at a channel, a profile's entry at channel 1, or a plain
//!   entry at channel 1 before the profiles' entries.
//! - An empty title is served as "Unnamed", and an empty category or tag
//!   isn't served.
//! - `Programs` keeps its strings, compares by what it lists and by its
//!   current program, and finds a program by its `bankPC`. `BankPc` numbers
//!   a list's places across banks.

#![cfg(feature = "pe")]

mod common;

use common::MPE;
use common::pe::{Link, chunks, line, one_chunk, pe_rig, programs_header};
use common::rig::TestDevice;
use hapto_ci::property::{Command, Header, status};
use hapto_ci::{BankPc, Body, Offer, Programs, PropertyRequest};
use serde_json::{Value, json};

/// Returns a Get of a page of the collection.
fn page(offset: Option<u32>, limit: Option<u32>) -> Header {
    let mut header = programs_header();
    header.offset = offset;
    header.limit = limit;
    header
}

/// Returns the three programs of [`TestDevice::with_programs`] as
/// `ProgramList` lists them.
fn the_three() -> Value {
    json!([
        {"title": "Grand", "bankPC": [0, 0, 0], "category": ["Piano"]},
        {"title": "Upright", "bankPC": [0, 0, 1], "category": ["Piano", "Keys"], "tags": ["Bright"]},
        {"title": "Felt", "bankPC": [0, 1, 0]},
    ])
}

/// Returns `entry` of `ChannelList` with the current program's title and
/// `bankPC`, if any, and the link to `ProgramList`.
fn with_programs(mut entry: Value, current: Option<(&str, [u8; 3])>) -> Value {
    entry["links"] = json!([{"resource": "ProgramList", "resId": "programs", "title": "Programs"}]);
    if let Some((title, bank_pc)) = current {
        entry["programTitle"] = json!(title);
        entry["bankPC"] = json!(bank_pc);
    }
    entry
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
    let reply = Header::read(chunk.header).expect("a header");
    assert!(reply.message.is_some(), "a refusal says why");
    reply.status
}

/// Returns `header` as the start of a subscription.
fn start(header: &Header) -> Header {
    let mut start = header.clone();
    start.command = Some(Command::Start);
    start
}

#[test]
fn program_list_lists_each_program_and_resource_list_lists_it() {
    let mut link = Link::new(pe_rig(TestDevice::with_programs()), 4096);
    let (header, list) = link.get("ResourceList");
    assert_eq!(header.status, Some(status::OK));
    let encodings = json!(["ASCII", "Mcoded7", "zlib+Mcoded7"]);
    assert_eq!(
        list[2],
        json!({
            "resource": "ProgramList",
            "canSubscribe": true,
            "encodings": encodings,
        })
    );
    assert_eq!(list.as_array().map(Vec::len), Some(3));
    let (header, programs) = link.get_with(&programs_header());
    assert_eq!(
        (header.status, header.total_count),
        (Some(status::OK), Some(3))
    );
    assert_eq!(programs, the_three());
}

#[test]
fn a_device_without_programs_serves_no_program_list() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let (_, list) = link.get("ResourceList");
    let names: Vec<&str> = list
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|entry| entry["resource"].as_str())
        .collect();
    assert_eq!(names, ["DeviceInfo", "ChannelList"]);
    let (header, data) = link.get_with(&programs_header());
    assert_eq!(
        (header.status, data),
        (Some(status::NOT_FOUND), Value::Null)
    );
    let subscription = start(&programs_header());
    assert_eq!(
        status_of(&mut link, PropertyRequest::Subscription, &subscription),
        Some(status::NOT_FOUND)
    );
    assert_eq!(
        link.get("ChannelList").1,
        json!([{"title": "Channel 1", "channel": 1}])
    );
}

#[test]
fn program_list_pages_by_offset_and_limit_and_counts_the_whole_list() {
    let mut link = Link::new(pe_rig(TestDevice::with_programs()), 4096);
    let three = the_three();
    let entries = three.as_array().expect("a list");
    for (offset, limit, expected) in [
        (Some(0), Some(2), &entries[0..2]),
        (Some(1), Some(1), &entries[1..2]),
        (Some(2), Some(5), &entries[2..3]),
        // Past the end the page is empty, and so is a page with a limit of
        // 0, which the common rules don't allow.
        (Some(3), Some(1), &entries[3..3]),
        (Some(4_000_000_000), Some(4_000_000_000), &entries[3..3]),
        (Some(0), Some(0), &entries[0..0]),
        // Without a limit the page runs to the end, and without an offset
        // it starts at 0.
        (Some(1), None, &entries[1..3]),
        (None, Some(1), &entries[0..1]),
        (None, None, &entries[..]),
    ] {
        let (header, data) = link.get_with(&page(offset, limit));
        assert_eq!(
            (header.status, header.total_count),
            (Some(status::OK), Some(3)),
            "{offset:?} {limit:?}"
        );
        assert_eq!(data, json!(expected), "{offset:?} {limit:?}");
    }
}

#[test]
fn a_request_of_program_list_without_its_res_id_or_with_another_is_refused() {
    let mut link = Link::new(pe_rig(TestDevice::with_programs()), 4096);
    let without = Header::request("ProgramList");
    let mut another = programs_header();
    another.res_id = Some("presets".into());
    for (header, expected) in [
        (&without, status::BAD_REQUEST),
        (&another, status::NOT_FOUND),
    ] {
        assert_eq!(
            status_of(&mut link, PropertyRequest::Get, header),
            Some(expected)
        );
        assert_eq!(
            status_of(&mut link, PropertyRequest::Subscription, &start(header)),
            Some(expected)
        );
    }
    assert_eq!(
        status_of(&mut link, PropertyRequest::Set, &programs_header()),
        Some(status::NOT_ALLOWED)
    );
}

#[test]
fn channel_list_names_the_current_program_and_links_to_the_list_at_channel_1() {
    let grand = Some(("Grand", [0, 0, 0]));
    // The Piano Profile is on at channel 1, so its entry carries both.
    let mut link = Link::new(pe_rig(TestDevice::with_programs()), 4096);
    let piano = json!({"title": "Channel 1", "channel": 1});
    assert_eq!(
        link.get("ChannelList").1,
        json!([with_programs(piano.clone(), grand)])
    );
    // No program is current, and a place past the list names none.
    for current in [None, Some(3)] {
        link.rig.device.current = current;
        let expected = json!([with_programs(piano.clone(), None)]);
        assert_eq!(link.get("ChannelList").1, expected, "{current:?}");
    }
    link.rig.device.current = Some(2);
    let felt = Some(("Felt", [0, 1, 0]));
    assert_eq!(
        link.get("ChannelList").1,
        json!([with_programs(piano, felt)])
    );
    // With no profile on at a channel, the device is in Mode 1, and its
    // entry is the only one.
    link.rig.device.offers[0].on = false;
    let mode_one = json!({
        "title": "Channels 1 to 16",
        "channel": 1,
        "clusterChannelStart": 1,
        "clusterLength": 16,
        "clusterMidiMode": 1,
    });
    assert_eq!(
        link.get("ChannelList").1,
        json!([with_programs(mode_one, felt)])
    );
    // A profile on at channel 10 alone: a plain entry at channel 1 comes
    // first.
    let mpe = Offer {
        channels: 3,
        max_channels: 16,
        ..Offer::channel(MPE, 0, 9, true)
    };
    link.rig.device.offers = vec![mpe];
    let channel_one = json!({"title": "Channel 1", "channel": 1});
    let tenth = json!({"title": "Channels 10 to 12", "channel": 10, "clusterChannelStart": 11, "clusterLength": 2, "clusterType": "profile"});
    assert_eq!(
        link.get("ChannelList").1,
        json!([with_programs(channel_one, felt), tenth])
    );
    // A profile's cluster at channel 1: its entry carries both, and keeps
    // the cluster's type.
    let cluster = Offer {
        channels: 4,
        max_channels: 16,
        ..Offer::channel(MPE, 0, 0, true)
    };
    link.rig.device.offers = vec![cluster];
    let first = link.get("ChannelList").1;
    let four = json!({"title": "Channels 1 to 4", "channel": 1, "clusterChannelStart": 2, "clusterLength": 3, "clusterType": "profile"});
    assert_eq!(first, json!([with_programs(four, felt)]));
    // The link reaches the list.
    let entry = &first[0]["links"][0];
    let mut header = Header::request(entry["resource"].as_str().expect("a name"));
    header.res_id = entry["resId"].as_str().map(String::from);
    assert_eq!(link.get_with(&header).1, the_three());
}

#[test]
fn an_empty_title_category_or_tag_is_never_served() {
    let mut device = TestDevice::with_programs();
    device.programs = vec![(String::new(), 0, 5, vec!["", "Piano"])];
    device.tags = vec![vec!["", "Soft"]];
    let mut link = Link::new(pe_rig(device), 4096);
    assert_eq!(
        link.get_with(&programs_header()).1,
        json!([{"title": "Unnamed", "bankPC": [0, 0, 5], "category": ["Piano"], "tags": ["Soft"]}])
    );
    link.rig.device.current = Some(0);
    assert_eq!(link.get("ChannelList").1[0]["programTitle"], "Unnamed");
}

#[test]
fn programs_keep_their_strings_and_compare_by_what_they_list() {
    let bank_pc = |bank, program| BankPc::new(bank, program).expect("in range");
    let mut programs = Programs::new();
    programs
        .push("A long title", bank_pc(0, 0))
        .category("Piano")
        .category("Keys")
        .tag("Warm");
    programs.push("Another", bank_pc(16_383, 127));
    let mut shorter = Programs::new();
    shorter
        .push("A long title", bank_pc(0, 0))
        .category("Piano")
        .category("Keys")
        .tag("Warm");
    assert_ne!(programs, shorter);
    programs.clear();
    assert!(programs.is_empty());
    programs
        .push("A long title", bank_pc(0, 0))
        .category("Piano")
        .category("Keys")
        .tag("Warm");
    // The second entry's strings stay as room, which equality ignores.
    assert_eq!(programs, shorter);
    // A program in the kept room starts without the categories and tags
    // that the room held.
    programs.clear();
    programs
        .push("A long title", bank_pc(0, 0))
        .category("Piano");
    let first = programs.get(0).expect("listed");
    assert_eq!((first.categories().len(), first.tags().len()), (1, 0));
    assert_ne!(programs, shorter);
    // The current program counts, as long as it is a place in the list.
    shorter.set_current(0);
    programs.clear();
    programs
        .push("A long title", bank_pc(0, 0))
        .category("Piano")
        .category("Keys")
        .tag("Warm");
    assert_ne!(programs, shorter);
    programs.set_current(0);
    assert_eq!(programs, shorter);
    programs.set_current(1);
    assert_eq!((programs.current(), programs.current_entry()), (None, None));
    // A bank and a program that move alone change the program.
    programs.clear();
    programs.push("A long title", bank_pc(1, 0));
    assert_ne!(programs.get(0), shorter.get(0));
}

#[test]
fn bank_pc_numbers_places_across_banks_and_programs_find_one_by_it() {
    let bank_pc = |bank, program| BankPc::new(bank, program).expect("in range");
    assert_eq!(bank_pc(16_383, 127).to_array(), [127, 127, 127]);
    assert_eq!(BankPc::new(16_384, 0), None);
    assert_eq!(BankPc::from_place(0), Some(BankPc::default()));
    assert_eq!(BankPc::from_place(127), Some(bank_pc(0, 127)));
    assert_eq!(BankPc::from_place(128), Some(bank_pc(1, 0)));
    assert_eq!(BankPc::from_place(2_097_151), Some(bank_pc(16_383, 127)));
    assert_eq!(BankPc::from_place(2_097_152), None);
    let mut programs = Programs::new();
    for place in 0..3 {
        let bank_pc = BankPc::from_place(place * 128).expect("in range");
        programs.push("A bank's first", bank_pc);
    }
    programs.push("A second with bank 1", bank_pc(1, 0));
    assert_eq!(programs.place_of(bank_pc(2, 0)), Some(2));
    assert_eq!(programs.place_of(bank_pc(1, 0)), Some(1), "the first");
    assert_eq!(programs.place_of(bank_pc(0, 1)), None);
}
