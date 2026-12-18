//! Tests of the responder's replies to Process Inquiry:
//! - A device that names the kinds that it reports announces Process Inquiry
//!   in its Reply to Discovery, and its capabilities reply sets the MIDI
//!   Message Report's bit, from the function block. A device that names none
//!   announces neither and refuses both inquiries with NAK 0x01, and the
//!   bits that MIDI-CI reserves count as none.
//! - A report at a channel that the device doesn't use gets NAK 0x03, and a
//!   reserved Message Data Control gets NAK 0x00.
//! - The reply announces the kinds that the inquiry asks for and the device
//!   reports, never more, and system messages only at the function block.
//! - Every report goes to the device whole, with what it covers, in the
//!   order asked, and the responder sends nothing itself. A report of no
//!   data, or of no kind, is empty, and the device sends its one reply and
//!   one end, at a channel, a group or the function block, from the
//!   inquiry's address. So a report of no data never overtakes a report of
//!   data asked for before it. A device that can't send a report makes the
//!   responder send NAK 0x40.
//! - A Discovery from the responder's own MUID after a report is a collision
//!   after the MUID was used, so the responder takes a new MUID, sends an
//!   Invalidate MUID for the old one, and announces the new one.
//! - Process Inquiry's messages and a report's NAK are laid out as MIDI-CI's
//!   tables give them.

#![cfg(feature = "alloc")]

mod common;

use common::daw;
use common::rig::{Rig, Sent, TestDevice, identity, read};
use hapto_ci::{
    Address, Body, Categories, Config, Message, Muid, ReportKinds, ReportRequest, nak, report,
};

/// What the test device reports: control changes, programs and notes.
const REPORTED: ReportKinds = ReportKinds::CONTROL_CHANGE
    .union(ReportKinds::PROGRAM)
    .union(ReportKinds::NOTES)
    .union(ReportKinds::SONG_POSITION);

/// Returns a rig whose device reports `kinds` on `channels`, on groups 2 and
/// 3 of function block 0.
fn reporting(kinds: ReportKinds, channels: u16) -> Rig {
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.first_group = 2;
    config.groups = 2;
    config.report = kinds;
    config.channels = channels;
    Rig::with(config, TestDevice::piano())
}

/// Returns an inquiry for a report of `control` and `kinds` at `address` on
/// `group`.
fn inquiry(
    rig: &Rig,
    group: u8,
    address: Address,
    control: u8,
    kinds: ReportKinds,
) -> Message<'static> {
    Message {
        group,
        ..rig.to_responder(address, Body::ReportInquiry { control, kinds })
    }
}

/// Returns the one NAK among `sent`, as its original Sub-ID#2 and status.
fn the_nak(sent: &Sent) -> (u8, u8) {
    match read(sent).as_slice() {
        [message] => match message.body {
            Body::Nak(refusal) => (refusal.original, refusal.status),
            other => panic!("not a NAK: {other:?}"),
        },
        other => panic!("not one message: {other:?}"),
    }
}

#[test]
fn a_device_that_reports_announces_process_inquiry_and_its_capabilities() {
    let mut rig = reporting(REPORTED, 0xFFFF);
    let discovery = Message::new(
        2,
        Address::FunctionBlock,
        daw(),
        hapto_ci::Muid::BROADCAST,
        Body::Discovery(common::rig::announced(512, 0)),
    );
    let sent = rig.send(discovery);
    let Body::DiscoveryReply { device, .. } = read(&sent)[0].body else {
        panic!("not a Reply to Discovery: {sent:?}");
    };
    assert_eq!(
        device.categories,
        Categories::PROFILES | Categories::PROCESS_INQUIRY
    );
    // At a channel too, which MIDI-CI doesn't allow, the reply comes from
    // the function block.
    for address in [Address::FunctionBlock, Address::Channel(3)] {
        let asked = Message {
            group: 3,
            ..rig.to_responder(address, Body::ProcessCapabilities)
        };
        let sent = rig.send(asked);
        let replies = read(&sent);
        assert_eq!(replies.len(), 1, "{replies:?}");
        assert_eq!(sent[0].0, 3, "on the inquiry's group");
        assert_eq!(replies[0].address, Address::FunctionBlock);
        assert_eq!(replies[0].destination, daw());
        assert_eq!(
            replies[0].body,
            Body::ProcessCapabilitiesReply {
                features: report::FEATURE
            }
        );
    }
}

#[test]
fn a_device_that_reports_nothing_announces_no_process_inquiry_and_refuses_it() {
    // Only bits that MIDI-CI reserves.
    let reserved = ReportKinds {
        system: 0x78,
        channel: 0x40,
        note: 0x60,
    };
    for kinds in [ReportKinds::NONE, reserved] {
        let mut rig = reporting(kinds, 0xFFFF);
        let discovery = Message::new(
            2,
            Address::FunctionBlock,
            daw(),
            hapto_ci::Muid::BROADCAST,
            Body::Discovery(common::rig::announced(512, 0)),
        );
        let sent = rig.send(discovery);
        let Body::DiscoveryReply { device, .. } = read(&sent)[0].body else {
            panic!("not a Reply to Discovery: {sent:?}");
        };
        assert_eq!(device.categories, Categories::PROFILES);
        let capabilities = Message {
            group: 2,
            ..rig.to_responder(Address::FunctionBlock, Body::ProcessCapabilities)
        };
        assert_eq!(
            the_nak(&rig.send(capabilities)),
            (0x40, nak::MESSAGE_NOT_SUPPORTED)
        );
        let full = inquiry(
            &rig,
            2,
            Address::FunctionBlock,
            report::FULL,
            ReportKinds::ALL,
        );
        assert_eq!(the_nak(&rig.send(full)), (0x42, nak::MESSAGE_NOT_SUPPORTED));
        assert!(rig.device.reports.is_empty());
    }
}

#[test]
fn a_report_at_a_channel_that_the_device_does_not_use_gets_nak_0x03() {
    // Channels 1 and 2 only.
    let mut rig = reporting(REPORTED, 0b11);
    let unused = inquiry(&rig, 2, Address::Channel(2), report::FULL, REPORTED);
    assert_eq!(the_nak(&rig.send(unused)), (0x42, nak::ADDRESS_NOT_IN_USE));
    let none = inquiry(&rig, 2, Address::Channel(15), report::NONE, REPORTED);
    assert_eq!(the_nak(&rig.send(none)), (0x42, nak::ADDRESS_NOT_IN_USE));
    assert!(rig.device.reports.is_empty());
    let used = inquiry(&rig, 2, Address::Channel(1), report::FULL, REPORTED);
    assert!(rig.send(used).is_empty());
    assert_eq!(rig.device.reports.len(), 1);
}

#[test]
fn a_reserved_message_data_control_gets_nak_0x00() {
    let mut rig = reporting(REPORTED, 0xFFFF);
    for control in [0x02, 0x40, 0x7E] {
        let reserved = inquiry(&rig, 2, Address::FunctionBlock, control, REPORTED);
        assert_eq!(the_nak(&rig.send(reserved)), (0x42, nak::NAK));
    }
    assert!(rig.device.reports.is_empty());
}

#[test]
fn the_reply_announces_what_was_asked_for_and_is_reported_and_system_messages_only_at_the_block() {
    let mut rig = reporting(REPORTED, 0xFFFF);
    let asked = ReportKinds::CONTROL_CHANGE
        | ReportKinds::PITCH_BEND
        | ReportKinds::NOTES
        | ReportKinds::POLY_PRESSURE
        | ReportKinds::SONG_POSITION
        | ReportKinds::SONG_SELECT;
    // With the bits that MIDI-CI reserves, which no reply sets.
    let asked_and_reserved = asked
        | ReportKinds {
            system: 0x40,
            channel: 0x40,
            note: 0x20,
        };
    let both = ReportKinds::CONTROL_CHANGE | ReportKinds::NOTES;
    for (address, kinds) in [
        (Address::FunctionBlock, both | ReportKinds::SONG_POSITION),
        (Address::Group, both),
        (Address::Channel(4), both),
    ] {
        let none = inquiry(&rig, 3, address, report::NONE, asked_and_reserved);
        let sent = rig.send(none);
        assert_eq!(read(&sent)[0].body, Body::ReportReply(kinds), "{address:?}");
        let full = inquiry(&rig, 3, address, report::FULL, asked_and_reserved);
        assert!(rig.send(full).is_empty());
        let request = rig.device.reports.pop().expect("a report for the device");
        assert_eq!(request.kinds, kinds, "{address:?}");
        assert_eq!(request.begin().body, Body::ReportReply(kinds));
    }
}

#[test]
fn a_report_of_no_data_or_no_kind_is_empty_and_gets_one_reply_and_one_end_from_its_address() {
    let mut rig = reporting(REPORTED, 0xFFFF);
    let nothing_reported = ReportKinds::PITCH_BEND | ReportKinds::POLY_PRESSURE;
    for address in [Address::FunctionBlock, Address::Group, Address::Channel(9)] {
        for (control, kinds) in [
            (report::NONE, REPORTED),
            (report::FULL, nothing_reported),
            (report::CHANGED, ReportKinds::NONE),
        ] {
            let sent = rig.send(inquiry(&rig, 3, address, control, kinds));
            let messages = read(&sent);
            let shape: Vec<_> = messages
                .iter()
                .map(|message| (message.address, message.destination, message.body.sub_id()))
                .collect();
            assert_eq!(
                shape,
                [(address, daw(), 0x43), (address, daw(), 0x44)],
                "{address:?}, {control:#04X}"
            );
            assert!(sent.iter().all(|(group, _)| *group == 3));
        }
    }
    // The device took each, as an empty report.
    assert_eq!(rig.device.reports.len(), 9);
    assert!(rig.device.reports.iter().all(ReportRequest::is_empty));
}

#[test]
fn every_report_goes_to_the_device_in_the_order_asked() {
    let mut rig = reporting(REPORTED, 0xFFFF);
    let mut sent = 0;
    for control in [report::FULL, report::NONE, report::CHANGED] {
        let asked = inquiry(&rig, 2, Address::FunctionBlock, control, REPORTED);
        let mut bytes = Vec::new();
        asked.write(&mut bytes).expect("an inquiry");
        let mut count = |_: u8, _: &[u8]| sent += 1;
        rig.responder
            .receive(2, &bytes, &mut rig.device, &mut count);
    }
    assert_eq!(sent, 0, "the responder sends no report itself");
    let controls: Vec<u8> = rig
        .device
        .reports
        .iter()
        .map(|request| request.control)
        .collect();
    assert_eq!(controls, [report::FULL, report::NONE, report::CHANGED]);
}

#[test]
fn a_discovery_from_the_responder_s_own_muid_after_a_report_invalidates_the_muid() {
    let mut rig = reporting(REPORTED, 0xFFFF);
    let asked = inquiry(&rig, 2, Address::FunctionBlock, report::FULL, REPORTED);
    assert!(rig.send(asked).is_empty());
    let used = rig.responder.muid();
    let collision = Message::new(
        2,
        Address::FunctionBlock,
        used,
        Muid::BROADCAST,
        Body::Discovery(common::rig::announced(512, 0)),
    );
    let sent = rig.send(collision);
    let messages = read(&sent);
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert_eq!(messages[0].body, Body::InvalidateMuid { target: used });
    assert!(
        matches!(messages[1].body, Body::Discovery(_)),
        "{messages:?}"
    );
    let fresh = rig.responder.muid();
    assert_ne!(fresh, used);
    assert_eq!((messages[0].source, messages[1].source), (fresh, fresh));
}

#[test]
fn process_inquiry_s_messages_and_a_report_s_nak_are_laid_out_as_midi_ci_s_tables() {
    let from = Muid::new(0x0123_4567).expect("28 bits");
    let to = Muid::new(0x0765_4321).expect("28 bits");
    let bytes = |message: Message<'_>| {
        let mut out = Vec::new();
        message.write(&mut out).expect("a message");
        out
    };
    let header = |device: u8, sub: u8| {
        let mut out = vec![0x7E, device, 0x0D, sub, 0x02];
        out.extend(from.to_bytes());
        out.extend(to.to_bytes());
        out
    };
    let message = |address, body| Message::new(0, address, from, to, body);
    let capabilities = message(Address::FunctionBlock, Body::ProcessCapabilities);
    assert_eq!(bytes(capabilities), header(0x7F, 0x40));
    let mut reply = header(0x7F, 0x41);
    reply.push(0x01);
    let features = report::FEATURE;
    let replied = message(
        Address::FunctionBlock,
        Body::ProcessCapabilitiesReply { features },
    );
    assert_eq!(bytes(replied), reply);
    let kinds = ReportKinds::SONG_POSITION | ReportKinds::CONTROL_CHANGE | ReportKinds::NOTES;
    let mut inquiry = header(0x05, 0x42);
    // The control, then the system bitmap, a reserved byte, the channel's
    // and the notes'.
    inquiry.extend([0x7F, 0x02, 0x00, 0x02, 0x01]);
    let control = report::FULL;
    let asked = message(Address::Channel(5), Body::ReportInquiry { control, kinds });
    assert_eq!(bytes(asked), inquiry);
    let both = ReportKinds::CONTROL_CHANGE | ReportKinds::NOTES;
    let mut request = ReportRequest::new(Address::Group, report::FULL, both);
    (request.responder, request.initiator) = (from, to);
    let mut begin = header(0x7E, 0x43);
    begin.extend([0x00, 0x00, 0x02, 0x01]);
    assert_eq!(bytes(request.begin()), begin);
    assert_eq!(bytes(request.end()), header(0x7E, 0x44));
    let mut refusal = header(0x7E, 0x7F);
    refusal.extend([0x42, 0x20, 0x00, 0, 0, 0, 0, 0, 0x00, 0x00]);
    assert_eq!(bytes(request.nak(nak::TERMINATE)), refusal);
}

#[test]
fn a_report_of_data_goes_to_the_device_with_what_it_covers() {
    let mut rig = reporting(REPORTED, 0b0101);
    for (control, full) in [(report::FULL, true), (report::CHANGED, false)] {
        let asked = inquiry(&rig, 3, Address::FunctionBlock, control, ReportKinds::ALL);
        assert!(rig.send(asked).is_empty(), "the device sends the report");
        let request = rig.device.reports.pop().expect("a report for the device");
        let mut expected = ReportRequest::new(Address::FunctionBlock, control, REPORTED);
        (expected.group, expected.first_group, expected.groups) = (3, 2, 2);
        (expected.responder, expected.initiator) = (rig.responder.muid(), daw());
        expected.channels = 0b0101;
        assert_eq!(request, expected);
        assert_eq!((request.is_full(), request.is_empty()), (full, false));
        // The function block's groups, in the channels that the device uses.
        assert!(request.covers(2, 0) && request.covers(3, 2));
        assert!(!request.covers(3, 1) && !request.covers(4, 0) && !request.covers(1, 0));
        assert!(request.covers_group(2) && !request.covers_group(4));
        let end = request.end();
        assert_eq!(
            (
                end.group,
                end.address,
                end.source,
                end.destination,
                end.body
            ),
            (
                3,
                Address::FunctionBlock,
                rig.responder.muid(),
                daw(),
                Body::ReportEnd
            )
        );
    }
}

#[test]
fn a_device_that_cannot_send_a_report_makes_the_responder_send_nak_0x40() {
    let mut rig = reporting(REPORTED, 0xFFFF);
    rig.device.busy = true;
    let asked = inquiry(&rig, 2, Address::Group, report::FULL, REPORTED);
    assert_eq!(the_nak(&rig.send(asked)), (0x42, nak::ERROR));
    assert_eq!(rig.device.reports.len(), 1);
}
