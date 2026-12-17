//! Tests of what the subscribers of `ProgramList` and `ChannelList` hear as
//! a device's programs change:
//! - A change of the programs, a title or a `bankPC` alone among them,
//!   notifies the subscribers of `ProgramList` alone, a change of the
//!   current program or the profiles those of `ChannelList` alone, and a
//!   change of the current program's title both.
//! - When the device stops listing programs, the responder ends each
//!   subscription to `ProgramList` with an end of its own, notifies those of
//!   `ChannelList`, and refuses the next Get of `ProgramList`.
//! - A tick reads the programs only while one of the lists has a
//!   subscriber, once for each tick.
//! - A subscriber starts from the lists as they are when it subscribes, so
//!   it hears of no change that came before, whether or not others
//!   subscribe.

#![cfg(feature = "pe")]

mod common;

use common::pe::{
    Link, SUBSCRIPTION, chunks, end_subscription, notified, pe_rig, programs_header, subscribe,
    subscription_messages,
};
use common::rig::TestDevice;
use hapto_ci::property::{Command, Header, status};
use serde_json::json;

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
    // "Soft felt" moves from bank 1 to bank 2, with the same title.
    link.rig.device.programs[2].1 = 2;
    assert_eq!(notified(&mut link), [programs.as_str()]);
    link.rig.device.tags[1].push("Bold");
    assert_eq!(notified(&mut link), [programs.as_str()]);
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
}

#[test]
fn the_responder_ends_the_subscriptions_to_program_list_when_the_programs_are_gone() {
    let mut link = Link::new(pe_rig(TestDevice::with_programs()), 4096);
    let channels = subscribe(&mut link, &Header::request("ChannelList"));
    let programs = subscribe(&mut link, &programs_header());
    link.rig.device.programs.clear();
    let mut expected = vec![(Command::Notify, channels), (Command::End, programs)];
    expected.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(subscription_messages(&mut link), expected);
    // ChannelList loses the program and the link, and the list is gone.
    assert_eq!(
        link.get("ChannelList").1,
        json!([{"title": "Channel 1", "channel": 1}])
    );
    assert_eq!(
        link.get_with(&programs_header()).0.status,
        Some(status::NOT_FOUND)
    );
    // The ended subscription hears nothing more, and ChannelList's goes on.
    link.rig
        .device
        .programs
        .push(("Grand".into(), 0, 0, Vec::new()));
    assert_eq!(subscription_messages(&mut link).len(), 1);
}

#[test]
fn a_tick_reads_the_programs_only_while_a_list_has_a_subscriber() {
    let mut link = Link::new(pe_rig(TestDevice::with_programs()), 4096);
    for _ in 0..3 {
        link.tick();
    }
    assert_eq!(link.rig.device.reads.get(), 0);
    let id = subscribe(&mut link, &Header::request("ChannelList"));
    link.rig.device.reads.set(0);
    for _ in 0..3 {
        link.tick();
    }
    assert_eq!(link.rig.device.reads.get(), 3);
    end_subscription(&mut link, &id);
    link.rig.device.reads.set(0);
    link.tick();
    assert_eq!(link.rig.device.reads.get(), 0);
}

#[test]
fn a_subscriber_starts_from_the_lists_as_they_are_when_it_subscribes() {
    // A first subscriber after every earlier one ended.
    let mut link = Link::new(pe_rig(TestDevice::with_programs()), 4096);
    let first = subscribe(&mut link, &programs_header());
    end_subscription(&mut link, &first);
    link.rig.device.programs[1].0 = "Upright piano".into();
    let second = subscribe(&mut link, &programs_header());
    assert_ne!(first, second);
    assert_eq!(notified(&mut link), Vec::<String>::new());
    // A second subscriber who joins after a change that the first hasn't
    // heard of: only the first hears of it, as the second starts.
    let channels = subscribe(&mut link, &Header::request("ChannelList"));
    link.rig.device.current = Some(1);
    let device = link.device();
    let mut start = Header::request("ChannelList");
    start.command = Some(Command::Start);
    let mut sent = link.run(|initiator, out| {
        initiator
            .subscribe(0, device, &start, out)
            .expect("room for a request");
    });
    sent.extend(link.tick());
    sent.extend(link.tick());
    link.events();
    let notifies: Vec<String> = chunks(&sent)
        .into_iter()
        .filter(|(sub_id, ..)| *sub_id == SUBSCRIPTION)
        .filter_map(|(_, _, chunk, _)| {
            let header = Header::read(chunk.header).ok()?;
            (header.command == Some(Command::Notify)).then_some(header.subscribe_id?)
        })
        .collect();
    assert_eq!(notifies, [channels]);
}
