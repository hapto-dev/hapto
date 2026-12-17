//! Tests of `ProgramList` and the entry of `ChannelList` that links to it:
//! - A device with programs lists `ProgramList` in `ResourceList`, with
//!   `canSubscribe`, `requireResId` and `canPaginate`, and serves each
//!   program's title, `bankPC` and categories, and `totalCount`. A device
//!   without programs serves none of it.
//! - A Get pages by `offset` and `limit`: an offset past the end, a limit of
//!   0 and no limit, each with the whole list's `totalCount`.
//! - A Get or a subscription without the collection's `resId` gets status
//!   400, with another `resId` 404, and a Set 405.
//! - `ChannelList` has an Omni On entry at channel 1 with a cluster of 16
//!   channels in Mode 1, a link to `ProgramList`, and the current program
//!   while there is one, before the profiles' entries, one at channel 1
//!   included.
//! - A change of the programs notifies the subscribers of `ProgramList`
//!   alone, a change of the current program or the profiles those of
//!   `ChannelList` alone, and a change of the current program's title both.
//! - `Programs` keeps its strings, and compares by what it lists.

#![cfg(feature = "pe")]

mod common;

use common::pe::{Link, chunks, line, one_chunk, pe_rig};
use common::rig::TestDevice;
use common::{MPE, PIANO};
use hapto_ci::property::{Command, Header, status};
use hapto_ci::{BankPc, Body, Offer, Programs, PropertyRequest};
use serde_json::{Value, json};

const SUBSCRIPTION: u8 = 0x38;

/// Returns the header of a request of `ProgramList`'s one collection.
fn programs_header() -> Header {
    let mut header = Header::request("ProgramList");
    header.res_id = Some("programs".into());
    header
}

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
        {"title": "Upright", "bankPC": [0, 0, 1], "category": ["Piano", "Keys"]},
        {"title": "Felt", "bankPC": [0, 1, 0]},
    ])
}

/// Returns the Omni On entry of `ChannelList`, with the current program's
/// title and `bankPC`, if any.
fn omni_on(current: Option<(&str, [u8; 3])>) -> Value {
    let mut entry = json!({
        "title": "Omni On",
        "channel": 1,
        "clusterChannelStart": 1,
        "clusterLength": 16,
        "clusterMidiMode": 1,
        "links": [{"resource": "ProgramList", "resId": "programs", "title": "Programs"}],
    });
    if let Some((title, bank_pc)) = current {
        entry["programTitle"] = json!(title);
        entry["bankPC"] = json!(bank_pc);
    }
    entry
}

/// Starts a subscription with `header`, and returns its id.
fn subscribe(link: &mut Link, header: &Header) -> String {
    let device = link.device();
    let mut start = header.clone();
    start.command = Some(Command::Start);
    link.run(|initiator, out| {
        initiator
            .subscribe(0, device, &start, out)
            .expect("room for a request");
    });
    let reply = link.reply();
    assert_eq!(reply.header.status, Some(status::OK), "{header:?}");
    reply.header.subscribe_id.expect("a subscription id")
}

/// Ticks twice, so a notify that waits for the initiator's room goes out
/// too, and returns the subscription id of each notify, sorted.
fn notified(link: &mut Link) -> Vec<String> {
    let mut sent = link.tick();
    sent.extend(link.tick());
    link.events();
    let mut ids: Vec<String> = chunks(&sent)
        .into_iter()
        .filter(|(sub_id, ..)| *sub_id == SUBSCRIPTION)
        .map(|(_, _, chunk, _)| {
            let header = Header::read(chunk.header).expect("a header");
            assert_eq!(header.command, Some(Command::Notify));
            header.subscribe_id.expect("a subscription id")
        })
        .collect();
    ids.sort();
    ids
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
            "requireResId": true,
            "canPaginate": true,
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
        // Past the end, and with a limit of 0, which the common rules
        // don't allow, the page is empty.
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
        let mut start = header.clone();
        start.command = Some(Command::Start);
        assert_eq!(
            status_of(&mut link, PropertyRequest::Subscription, &start),
            Some(expected)
        );
    }
    assert_eq!(
        status_of(&mut link, PropertyRequest::Set, &programs_header()),
        Some(status::NOT_ALLOWED)
    );
}

#[test]
fn channel_list_has_an_omni_on_entry_with_the_current_program_and_a_link() {
    let mut device = TestDevice::with_programs();
    device.offers = vec![
        Offer::channel(PIANO, 0, 0, true),
        Offer {
            channels: 3,
            max_channels: 16,
            ..Offer::channel(MPE, 0, 9, true)
        },
    ];
    let mut link = Link::new(pe_rig(device), 4096);
    let profiles = [
        json!({"title": "Channel 1", "channel": 1}),
        json!({"title": "Channels 10 to 12", "channel": 10, "clusterChannelStart": 11, "clusterLength": 2, "clusterType": "profile"}),
    ];
    let with = |omni: Value| json!([omni, profiles[0], profiles[1]]);
    assert_eq!(
        link.get("ChannelList").1,
        with(omni_on(Some(("Grand", [0, 0, 0]))))
    );
    link.rig.device.current = Some(2);
    assert_eq!(
        link.get("ChannelList").1,
        with(omni_on(Some(("Felt", [0, 1, 0]))))
    );
    // No program is current, and a place past the list names none.
    for current in [None, Some(3)] {
        link.rig.device.current = current;
        assert_eq!(
            link.get("ChannelList").1,
            with(omni_on(None)),
            "{current:?}"
        );
    }
    // The link reaches the list.
    let entry = &link.get("ChannelList").1[0]["links"][0];
    let mut header = Header::request(entry["resource"].as_str().expect("a name"));
    header.res_id = entry["resId"].as_str().map(String::from);
    assert_eq!(link.get_with(&header).1, the_three());
}

#[test]
fn a_change_of_the_programs_notifies_program_list_s_subscribers_alone() {
    let mut link = Link::new(pe_rig(TestDevice::with_programs()), 4096);
    let programs = subscribe(&mut link, &programs_header());
    let channels = subscribe(&mut link, &Header::request("ChannelList"));
    assert_eq!(notified(&mut link), Vec::<String>::new());
    // A program that isn't current, which ChannelList doesn't show.
    link.rig.device.programs[2].0 = "Soft felt".into();
    assert_eq!(notified(&mut link), [programs.as_str()]);
    link.rig
        .device
        .programs
        .push(("Honky".into(), 0, 2, vec!["Piano"]));
    assert_eq!(notified(&mut link), [programs.as_str()]);
    assert_eq!(notified(&mut link), Vec::<String>::new());
    // The current program's title, which both show.
    link.rig.device.programs[0].0 = "Concert grand".into();
    let mut both = vec![programs, channels];
    both.sort();
    assert_eq!(notified(&mut link), both);
}

#[test]
fn a_change_of_the_current_program_or_the_profiles_notifies_channel_list_s_subscribers_alone() {
    let mut link = Link::new(pe_rig(TestDevice::with_programs()), 4096);
    let channels = subscribe(&mut link, &Header::request("ChannelList"));
    let _programs = subscribe(&mut link, &programs_header());
    link.rig.device.current = Some(1);
    assert_eq!(notified(&mut link), [channels.as_str()]);
    link.rig.device.current = None;
    assert_eq!(notified(&mut link), [channels.as_str()]);
    link.rig.device.offers[0].on = false;
    assert_eq!(notified(&mut link), [channels.as_str()]);
    assert_eq!(notified(&mut link), Vec::<String>::new());
    // The programs gone, ChannelList loses its Omni On entry, and
    // `ProgramList` changes too.
    link.rig.device.programs.clear();
    assert_eq!(notified(&mut link).len(), 2);
    assert_eq!(link.get("ChannelList").1, json!([]));
}

#[test]
fn programs_keep_their_strings_and_compare_by_what_they_list() {
    let bank_pc = |bank, program| BankPc::new(bank, program).expect("in range");
    let mut programs = Programs::new();
    programs.push("A long title", bank_pc(0, 0), &["Piano", "Keys"]);
    programs.push("Another", bank_pc(16_383, 127), &[]);
    let mut shorter = Programs::new();
    shorter.push("A long title", bank_pc(0, 0), &["Piano", "Keys"]);
    assert_ne!(programs, shorter);
    programs.clear();
    assert!(programs.is_empty());
    programs.push("A long title", bank_pc(0, 0), &["Piano", "Keys"]);
    // The second entry's strings stay as room, which equality ignores.
    assert_eq!(programs, shorter);
    programs.clear();
    programs.push("A long title", bank_pc(0, 0), &["Piano"]);
    assert_eq!(
        programs.get(0).map(|program| program.categories().len()),
        Some(1)
    );
    assert_ne!(programs, shorter);
    assert_eq!(bank_pc(16_383, 127).to_array(), [127, 127, 127]);
    assert_eq!(BankPc::new(16_384, 0), None);
}
