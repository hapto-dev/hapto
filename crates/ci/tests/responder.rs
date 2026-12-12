//! Tests of the responder against the rules of MIDI-CI and of its profiles:
//! - Discovery gets a reply on its group that repeats its output path, and a
//!   collision with the initiator's MUID is resolved both ways.
//! - An echo, a message for another device or another group, and an
//!   Invalidate MUID get no reply, and the last takes a new MUID or forgets
//!   an initiator.
//! - A Profile Inquiry gets its replies in order, Set Profile On and Off get
//!   their reports, and details and Profile Specific Data reach the device.
//! - Each NAK code that the responder sends, and none for a message to every
//!   device or for an ACK or a NAK.
//! - A reply larger than the initiator takes becomes a NAK.
//! - The reports of a change go out only after a Profile Inquiry.

mod common;

use common::rig::{GM2, RESEARCH_GROUP, Rig, Sent, TestDevice, asking, data_reply, read};
use common::{DEFAULT_CC, MPE, PIANO, PIANO_DETAILS, daw, piano};
use hapto_ci::{
    Acknowledgement, Address, Body, Categories, Config, Discovery, Message, Muid, Offer, ProfileId,
    ProfileIds, PropertyCapabilities, Responder, RuleError, nak,
};

/// Returns the NAK among `sent`, with its destination.
fn the_nak(sent: &Sent) -> (Muid, Acknowledgement<'_>) {
    let messages = read(sent);
    assert_eq!(messages.len(), 1, "{messages:?}");
    match messages[0].body {
        Body::Nak(refusal) => (messages[0].destination, refusal),
        other => panic!("not a NAK: {other:?}"),
    }
}

/// Returns each report among `sent`, as its Sub-ID#2, profile and address.
fn reports(sent: &Sent) -> Vec<(u8, ProfileId, Address)> {
    read(sent)
        .iter()
        .filter(|message| message.destination.is_broadcast())
        .map(|message| {
            let profile = match message.body {
                Body::ProfileEnabled { profile, .. }
                | Body::ProfileDisabled { profile, .. }
                | Body::ProfileAdded { profile }
                | Body::ProfileRemoved { profile } => profile,
                other => panic!("not a report: {other:?}"),
            };
            (message.body.sub_id(), profile, message.address)
        })
        .collect()
}

const ENABLED: u8 = 0x24;
const DISABLED: u8 = 0x25;
const ADDED: u8 = 0x26;
const REMOVED: u8 = 0x27;

#[test]
fn a_discovery_gets_a_reply_on_its_group_that_repeats_its_output_path() {
    let mut config = Config::new(common::rig::identity());
    config.function_block = Some(2);
    config.first_group = 4;
    config.groups = 2;
    config.max_sysex = 4096;
    let mut rig = Rig::with(config, TestDevice::piano());
    let discovery = Message::new(
        5,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Discovery(asking(512, 3)),
    );
    let sent = rig.send(discovery);
    let replies = read(&sent);
    assert_eq!(sent[0].0, 5);
    let reply = replies[0];
    assert_eq!(reply.address, Address::FunctionBlock);
    assert_eq!(
        (reply.source, reply.destination),
        (rig.responder.muid(), daw())
    );
    let Body::DiscoveryReply {
        device,
        function_block,
    } = reply.body
    else {
        panic!("not a Reply to Discovery: {reply:?}");
    };
    assert_eq!(function_block, Some(2));
    assert_eq!(
        device,
        Discovery {
            identity: common::rig::identity(),
            categories: Categories::PROFILES,
            max_sysex: 4096,
            output_path: 3,
        }
    );
    // A group outside the responder's gets nothing.
    let elsewhere = Message {
        group: 6,
        ..discovery
    };
    assert!(rig.send(elsewhere).is_empty());
}

#[test]
fn a_collision_before_the_muid_is_used_takes_a_new_one_and_replies_with_it() {
    let mut rig = Rig::new(TestDevice::piano());
    let mine = rig.responder.muid();
    let collides = Message::new(
        0,
        Address::FunctionBlock,
        mine,
        Muid::BROADCAST,
        Body::Discovery(asking(512, 0)),
    );
    let sent = rig.send(collides);
    let reply = read(&sent)[0];
    assert!(matches!(reply.body, Body::DiscoveryReply { .. }));
    assert_ne!(rig.responder.muid(), mine);
    assert_eq!(
        (reply.source, reply.destination),
        (rig.responder.muid(), mine)
    );
}

#[test]
fn a_collision_after_the_muid_is_used_invalidates_it() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.discover(512);
    let mine = rig.responder.muid();
    let collides = Message::new(
        0,
        Address::FunctionBlock,
        mine,
        Muid::BROADCAST,
        Body::Discovery(asking(512, 0)),
    );
    let sent = rig.send(collides);
    let messages = read(&sent);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0].body, Body::InvalidateMuid { target: mine });
    assert_eq!(messages[0].destination, Muid::BROADCAST);
    assert_ne!(rig.responder.muid(), mine);
}

#[test]
fn an_echo_and_a_message_for_another_device_get_no_reply() {
    let mut rig = Rig::new(TestDevice::piano());
    let mine = rig.responder.muid();
    let echo = Message::new(0, Address::Channel(0), mine, mine, Body::ProfileInquiry);
    assert!(rig.send(echo).is_empty());
    let elsewhere = Message::new(0, Address::Channel(0), daw(), piano(), Body::ProfileInquiry);
    assert!(rig.send(elsewhere).is_empty());
    // Nor does a message whose source is the broadcast MUID, because a reply
    // would go to every device.
    let from_all = Message::new(
        0,
        Address::Channel(0),
        Muid::BROADCAST,
        mine,
        Body::ProfileInquiry,
    );
    assert!(rig.send(from_all).is_empty());
}

#[test]
fn an_invalidate_muid_for_the_responder_takes_a_new_one_without_a_reply() {
    let mut rig = Rig::new(TestDevice::piano());
    let mine = rig.responder.muid();
    let invalidate = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::InvalidateMuid { target: mine },
    );
    assert!(rig.send(invalidate).is_empty());
    assert_ne!(rig.responder.muid(), mine);
    // The old MUID is no longer the responder's.
    let late = Message::new(0, Address::Channel(0), daw(), mine, Body::ProfileInquiry);
    assert!(rig.send(late).is_empty());
}

#[test]
fn a_reply_larger_than_the_initiator_takes_becomes_a_nak_until_it_is_forgotten() {
    let mut rig = Rig::new(TestDevice {
        details: Some(vec![0x11; 200]),
        ..TestDevice::piano()
    });
    rig.discover(128);
    let inquiry = rig.ask(
        Address::Channel(0),
        Body::DetailsInquiry {
            profile: PIANO,
            target: 0x40,
        },
    );
    let sent = rig.send(inquiry);
    let (to, refusal) = the_nak(&sent);
    assert_eq!(to, daw());
    assert_eq!(
        (refusal.original, refusal.status, refusal.details),
        (0x28, nak::NAK, PIANO.0)
    );
    // An Invalidate MUID for the initiator forgets how much it takes.
    let invalidate = Message::new(
        0,
        Address::FunctionBlock,
        piano(),
        Muid::BROADCAST,
        Body::InvalidateMuid { target: daw() },
    );
    rig.send(invalidate);
    let sent = rig.send(inquiry);
    assert!(matches!(read(&sent)[0].body, Body::DetailsReply { data, .. } if data.len() == 200));
}

#[test]
fn an_endpoint_inquiry_gets_the_product_instance_id_or_a_nak() {
    let mut rig = Rig::new(TestDevice::piano());
    let sent = rig.send(rig.ask(Address::FunctionBlock, Body::EndpointInquiry { status: 0 }));
    assert_eq!(
        read(&sent)[0].body,
        Body::EndpointReply {
            status: 0,
            data: b"AIMP-0001",
        }
    );
    let sent = rig.send(rig.ask(Address::FunctionBlock, Body::EndpointInquiry { status: 1 }));
    assert_eq!(the_nak(&sent).1.original, 0x72);
    let mut without = Rig::with(Config::new(common::rig::identity()), TestDevice::piano());
    let sent =
        without.send(without.ask(Address::FunctionBlock, Body::EndpointInquiry { status: 0 }));
    assert_eq!(the_nak(&sent).1.status, nak::NAK);
}

#[test]
fn a_profile_inquiry_at_a_channel_or_a_group_lists_its_offers() {
    let mut rig = Rig::new(TestDevice::piano());
    let sent = rig.send(rig.ask(Address::Channel(0), Body::ProfileInquiry));
    assert_eq!(
        read(&sent)[0].body,
        Body::ProfileReply {
            enabled: ProfileIds::new(&[PIANO]),
            disabled: ProfileIds::new(&[DEFAULT_CC]),
        }
    );
    let sent = rig.send(rig.ask(Address::Group, Body::ProfileInquiry));
    assert_eq!(
        read(&sent)[0].body,
        Body::ProfileReply {
            enabled: ProfileIds::NONE,
            disabled: ProfileIds::new(&[RESEARCH_GROUP]),
        }
    );
    // A channel with no offers gets empty lists.
    let sent = rig.send(rig.ask(Address::Channel(9), Body::ProfileInquiry));
    assert_eq!(
        read(&sent)[0].body,
        Body::ProfileReply {
            enabled: ProfileIds::NONE,
            disabled: ProfileIds::NONE,
        }
    );
}

#[test]
fn a_profile_inquiry_at_the_function_block_gets_channels_then_groups_then_the_block() {
    let mut device = TestDevice::piano();
    device.offers.push(Offer::channel(PIANO, 1, 3, false));
    device.offers.push(Offer::group(RESEARCH_GROUP, 1, true));
    let mut config = Config::new(common::rig::identity());
    config.groups = 2;
    let mut rig = Rig::with(config, device);
    let sent = rig.send(rig.ask(Address::FunctionBlock, Body::ProfileInquiry));
    let order: Vec<(u8, Address)> = read(&sent)
        .iter()
        .map(|reply| (reply.group, reply.address))
        .collect();
    assert_eq!(
        order,
        [
            (0, Address::Channel(0)),
            (0, Address::Channel(1)),
            (1, Address::Channel(3)),
            (0, Address::Group),
            (1, Address::Group),
            (0, Address::FunctionBlock),
        ]
    );
    let last = read(&sent)[5];
    assert_eq!(
        last.body,
        Body::ProfileReply {
            enabled: ProfileIds::NONE,
            disabled: ProfileIds::new(&[GM2]),
        }
    );
    // A device with no profiles still sends the function block's reply,
    // which ends the replies.
    let mut empty = Rig::new(TestDevice::default());
    let sent = empty.send(empty.ask(Address::FunctionBlock, Body::ProfileInquiry));
    assert_eq!(read(&sent).len(), 1);
}

#[test]
fn set_profile_on_and_off_change_the_device_and_report_it_to_every_device() {
    let mut rig = Rig::new(TestDevice::piano());
    let on = Body::SetProfileOn {
        profile: DEFAULT_CC.with_level(0x7F),
        channels: 1,
    };
    let sent = rig.send(rig.ask(Address::Channel(0), on));
    assert_eq!(reports(&sent), [(ENABLED, DEFAULT_CC, Address::Channel(0))]);
    assert!(rig.device.is_on(DEFAULT_CC, Address::Channel(0)));
    let change = rig.device.changes[0];
    assert_eq!(change.offer.profile, DEFAULT_CC);
    assert_eq!(change.requested, DEFAULT_CC.with_level(0x7F));
    assert_eq!((change.on, change.channels, change.from), (true, 1, daw()));
    // The report carries the device's level, and the channel count.
    assert_eq!(
        read(&sent)[0].body,
        Body::ProfileEnabled {
            profile: DEFAULT_CC,
            channels: 1,
        }
    );
    let off = Body::SetProfileOff {
        profile: DEFAULT_CC,
    };
    let sent = rig.send(rig.ask(Address::Channel(0), off));
    assert_eq!(
        reports(&sent),
        [(DISABLED, DEFAULT_CC, Address::Channel(0))]
    );
    assert!(!rig.device.is_on(DEFAULT_CC, Address::Channel(0)));
}

#[test]
fn a_function_block_s_report_goes_out_on_the_first_group() {
    let mut config = Config::new(common::rig::identity());
    config.first_group = 2;
    config.groups = 2;
    let mut rig = Rig::with(config, TestDevice::piano());
    let on = Message {
        group: 3,
        ..rig.ask(
            Address::FunctionBlock,
            Body::SetProfileOn {
                profile: GM2,
                channels: 0,
            },
        )
    };
    let sent = rig.send(on);
    assert_eq!(reports(&sent), [(ENABLED, GM2, Address::FunctionBlock)]);
    assert_eq!(sent[0].0, 2);
}

#[test]
fn a_profile_that_the_device_cannot_change_is_reported_as_it_stays() {
    let mut rig = Rig::new(TestDevice {
        fixed: true,
        ..TestDevice::piano()
    });
    let on = Body::SetProfileOn {
        profile: DEFAULT_CC,
        channels: 1,
    };
    let sent = rig.send(rig.ask(Address::Channel(0), on));
    assert_eq!(
        reports(&sent),
        [(DISABLED, DEFAULT_CC, Address::Channel(0))]
    );
    let off = Body::SetProfileOff { profile: PIANO };
    let sent = rig.send(rig.ask(Address::Channel(0), off));
    assert_eq!(reports(&sent), [(ENABLED, PIANO, Address::Channel(0))]);
}

#[test]
fn a_profile_that_replaces_another_is_reported_after_the_other_is_reported_off() {
    let mut rig = Rig::new(TestDevice {
        exclusive: vec![(PIANO, DEFAULT_CC)],
        ..TestDevice::piano()
    });
    let on = Body::SetProfileOn {
        profile: DEFAULT_CC,
        channels: 1,
    };
    let sent = rig.send(rig.ask(Address::Channel(0), on));
    assert_eq!(
        reports(&sent),
        [
            (DISABLED, PIANO, Address::Channel(0)),
            (ENABLED, DEFAULT_CC, Address::Channel(0)),
        ]
    );
}

#[test]
fn set_profile_on_from_version_1_names_no_channels() {
    let mut rig = Rig::new(TestDevice::piano());
    let on = Message {
        version: 0x01,
        ..rig.ask(
            Address::Channel(1),
            Body::SetProfileOn {
                profile: MPE,
                channels: 4,
            },
        )
    };
    rig.send(on);
    assert_eq!(rig.device.changes[0].channels, 0);
}

#[test]
fn a_profile_that_the_device_does_not_offer_there_gets_nak_0x04() {
    let mut rig = Rig::new(TestDevice::piano());
    for (address, body) in [
        (
            Address::Channel(5),
            Body::SetProfileOn {
                profile: PIANO,
                channels: 1,
            },
        ),
        (Address::Channel(0), Body::SetProfileOff { profile: MPE }),
        (
            Address::Group,
            Body::DetailsInquiry {
                profile: PIANO,
                target: 0,
            },
        ),
        (
            Address::FunctionBlock,
            Body::ProfileData {
                profile: MPE,
                data: &[0],
            },
        ),
    ] {
        let sent = rig.send(rig.ask(address, body));
        let (_, refusal) = the_nak(&sent);
        assert_eq!(refusal.original, body.sub_id());
        assert_eq!(refusal.status, nak::PROFILE_NOT_SUPPORTED);
        assert_eq!(
            refusal.details,
            [PIANO, MPE, PIANO, MPE][usize::from(body.sub_id() & 1)].0
        );
        assert_eq!(read(&sent)[0].address, address);
    }
    assert!(rig.device.changes.is_empty());
}

#[test]
fn details_target_0_counts_the_channels_in_use_and_the_most() {
    let mut rig = Rig::new(TestDevice::piano());
    let inquiry = rig.ask(
        Address::Channel(1),
        Body::DetailsInquiry {
            profile: MPE,
            target: 0x00,
        },
    );
    let sent = rig.send(inquiry);
    assert!(matches!(
        read(&sent)[0].body,
        Body::DetailsReply {
            data: [0, 0, 16, 0],
            ..
        }
    ));
    let on = Body::SetProfileOn {
        profile: MPE,
        channels: 200,
    };
    rig.send(rig.ask(Address::Channel(1), on));
    let sent = rig.send(inquiry);
    assert!(matches!(
        read(&sent)[0].body,
        Body::DetailsReply {
            data: [16, 0, 16, 0],
            ..
        }
    ));
}

#[test]
fn details_that_a_profile_defines_come_from_the_device() {
    let mut rig = Rig::new(TestDevice {
        details: Some(PIANO_DETAILS.to_vec()),
        ..TestDevice::piano()
    });
    let ask = |target| Body::DetailsInquiry {
        profile: PIANO,
        target,
    };
    let sent = rig.send(rig.ask(Address::Channel(0), ask(0x40)));
    assert_eq!(
        read(&sent)[0].body,
        Body::DetailsReply {
            profile: PIANO,
            target: 0x40,
            data: &PIANO_DETAILS,
        }
    );
    let sent = rig.send(rig.ask(Address::Channel(0), ask(0x41)));
    let (_, refusal) = the_nak(&sent);
    assert_eq!((refusal.status, refusal.details), (nak::NAK, PIANO.0));
}

#[test]
fn details_that_cannot_be_written_become_a_nak() {
    let mut rig = Rig::new(TestDevice {
        details: Some(vec![0x80]),
        ..TestDevice::piano()
    });
    let inquiry = Body::DetailsInquiry {
        profile: PIANO,
        target: 0x40,
    };
    let sent = rig.send(rig.ask(Address::Channel(0), inquiry));
    let (_, refusal) = the_nak(&sent);
    assert_eq!((refusal.original, refusal.details), (0x28, PIANO.0));
}

#[test]
fn profile_specific_data_reaches_the_device_and_its_reply_goes_back() {
    let mut rig = Rig::new(TestDevice::piano());
    let data = Body::ProfileData {
        profile: PIANO,
        data: &[1, 2, 3],
    };
    let sent = rig.send(rig.ask(Address::Channel(0), data));
    assert_eq!(rig.device.data, [(PIANO, vec![1, 2, 3], daw())]);
    let reply = read(&sent)[0];
    assert_eq!(reply.destination, daw());
    assert_eq!(
        reply.body,
        Body::ProfileData {
            profile: PIANO,
            data: &data_reply(&[1, 2, 3]),
        }
    );
}

#[test]
fn a_message_that_the_responder_does_not_support_gets_nak_0x01() {
    let mut rig = Rig::new(TestDevice::piano());
    for body in [
        Body::PropertyCapabilities(PropertyCapabilities::default()),
        Body::ProcessCapabilities,
        Body::Unknown {
            sub_id: 0x50,
            data: &[],
        },
        Body::Unknown {
            sub_id: 0x10,
            data: &[1],
        },
    ] {
        let sent = rig.send(rig.ask(Address::FunctionBlock, body));
        let (to, refusal) = the_nak(&sent);
        assert_eq!(to, daw());
        assert_eq!(
            (refusal.original, refusal.status),
            (body.sub_id(), nak::MESSAGE_NOT_SUPPORTED)
        );
    }
    // A message for every device gets no NAK, because every device would
    // send one.
    let to_all = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Unknown {
            sub_id: 0x50,
            data: &[],
        },
    );
    assert!(rig.send(to_all).is_empty());
}

#[test]
fn a_reserved_version_gets_nak_0x02_and_a_malformed_message_nak_0x41() {
    let mut rig = Rig::new(TestDevice::piano());
    let future = Message {
        version: 0x12,
        ..rig.ask(Address::Channel(0), Body::ProfileInquiry)
    };
    let sent = rig.send(future);
    let (_, refusal) = the_nak(&sent);
    assert_eq!(
        (refusal.original, refusal.status),
        (0x20, nak::VERSION_NOT_SUPPORTED)
    );
    let inquiry = rig.ask(
        Address::Channel(0),
        Body::DetailsInquiry {
            profile: PIANO,
            target: 0,
        },
    );
    let mut bytes = Vec::new();
    inquiry.write(&mut bytes).expect("an inquiry");
    bytes.pop();
    let sent = rig.send_bytes(0, &bytes);
    let (_, refusal) = the_nak(&sent);
    assert_eq!((refusal.original, refusal.status), (0x28, nak::MALFORMED));
    assert_eq!(read(&sent)[0].address, Address::Channel(0));
    // A malformed Discovery goes to every device, so it gets a NAK too.
    let discovery = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Discovery(asking(512, 0)),
    );
    let mut bytes = Vec::new();
    discovery.write(&mut bytes).expect("a Discovery");
    bytes.truncate(20);
    assert_eq!(the_nak(&rig.send_bytes(0, &bytes)).1.status, nak::MALFORMED);
}

#[test]
fn a_malformed_ack_or_nak_gets_no_nak() {
    let mut rig = Rig::new(TestDevice::piano());
    for body in [
        Body::Ack(Acknowledgement::default()),
        Body::Nak(Acknowledgement::default()),
    ] {
        let mut bytes = Vec::new();
        rig.ask(Address::FunctionBlock, body)
            .write(&mut bytes)
            .expect("an acknowledgement");
        bytes.pop();
        assert!(rig.send_bytes(0, &bytes).is_empty());
    }
}

#[test]
fn replies_and_reports_from_an_initiator_get_no_answer() {
    let mut rig = Rig::new(TestDevice::piano());
    for body in [
        Body::ProfileReply {
            enabled: ProfileIds::NONE,
            disabled: ProfileIds::NONE,
        },
        Body::Ack(Acknowledgement::default()),
        Body::Nak(Acknowledgement::default()),
        Body::DetailsReply {
            profile: PIANO,
            target: 0,
            data: &[],
        },
    ] {
        assert!(rig.send(rig.ask(Address::Channel(0), body)).is_empty());
    }
}

#[test]
fn a_change_is_reported_only_after_a_profile_inquiry() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.tick();
    rig.device.offers[1].on = true;
    assert!(rig.tick().is_empty());
    rig.send(rig.ask(Address::FunctionBlock, Body::ProfileInquiry));
    rig.device.offers[1].on = false;
    assert_eq!(
        reports(&rig.tick()),
        [(DISABLED, DEFAULT_CC, Address::Channel(0))]
    );
    assert!(rig.tick().is_empty());
}

#[test]
fn a_swap_that_the_device_makes_itself_reports_the_profile_turned_off_first() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.device.offers[2].on = true;
    rig.send(rig.ask(Address::FunctionBlock, Body::ProfileInquiry));
    // A program change swaps MPE for the Default Control Change Mapping
    // Profile, which comes first in the list.
    rig.device.offers[1].on = true;
    rig.device.offers[2].on = false;
    assert_eq!(
        reports(&rig.tick()),
        [
            (DISABLED, MPE, Address::Channel(1)),
            (ENABLED, DEFAULT_CC, Address::Channel(0)),
        ]
    );
}

#[test]
fn an_added_or_removed_profile_is_reported_with_its_state() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.send(rig.ask(Address::FunctionBlock, Body::ProfileInquiry));
    let piano = rig.device.offers.remove(0);
    rig.device.offers.push(Offer::channel(MPE, 0, 4, true));
    assert_eq!(
        reports(&rig.tick()),
        [
            (DISABLED, PIANO, Address::Channel(0)),
            (REMOVED, PIANO, Address::Channel(0)),
            (ADDED, MPE, Address::Channel(4)),
            (ENABLED, MPE, Address::Channel(4)),
        ]
    );
    // A change waiting for the tick is reported before the answer to an
    // inquiry about profiles.
    rig.device.offers.push(piano);
    let sent = rig.send(rig.ask(Address::Channel(0), Body::ProfileInquiry));
    let kinds: Vec<u8> = read(&sent)
        .iter()
        .map(|message| message.body.sub_id())
        .collect();
    assert_eq!(kinds, [ADDED, ENABLED, 0x21]);
}

#[test]
fn an_invalidate_muid_for_the_responder_stops_the_reports_until_the_next_inquiry() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.send(rig.ask(Address::FunctionBlock, Body::ProfileInquiry));
    let invalidate = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::InvalidateMuid {
            target: rig.responder.muid(),
        },
    );
    rig.send(invalidate);
    rig.device.offers[1].on = true;
    assert!(rig.tick().is_empty());
}

#[test]
fn a_configuration_that_midi_ci_does_not_allow_is_refused() {
    let base = Config::new(common::rig::identity());
    let mut cases = Vec::new();
    let mut small = base.clone();
    small.max_sysex = 127;
    cases.push((small, RuleError::SysExSize));
    let mut block = base.clone();
    block.function_block = Some(32);
    cases.push((block, RuleError::FunctionBlock));
    let mut none = base.clone();
    none.groups = 0;
    cases.push((none, RuleError::Address));
    let mut past = base.clone();
    past.first_group = 15;
    past.groups = 2;
    cases.push((past, RuleError::Address));
    for id in ["", "AIMP\u{7F}", &"A".repeat(43)] {
        let mut bad = base.clone();
        bad.product_instance_id = Some(id.into());
        cases.push((bad, RuleError::ProductInstanceId));
    }
    for (config, error) in cases {
        assert_eq!(Responder::new(config, 1).err(), Some(error));
    }
    let mut last = base;
    last.first_group = 15;
    last.product_instance_id = Some("A".repeat(42));
    assert!(Responder::new(last, 1).is_ok());
}
