//! Tests of the responder against the rules of MIDI-CI and of its profiles:
//! - Discovery gets a reply on its group that repeats its output path, and a
//!   collision with the initiator's MUID is resolved both ways. After the
//!   MUID was used, the responder also announces its new one, on the group
//!   of the Discovery that collided.
//! - An echo, a message for another device or another group, a message for
//!   every device that MIDI-CI sends to one, and an Invalidate MUID get no
//!   reply, and the last takes a new MUID or forgets an initiator.
//! - After an Invalidate MUID for its MUID, the responder sends a Discovery
//!   from the new one, which then counts as used, even when the Invalidate
//!   MUID comes from the broadcast MUID or from the responder's own MUID. It
//!   ignores the Discovery's echo, a late one from a MUID that it has given
//!   up included, even after it announced its new MUID many times, and sends
//!   nothing for the Replies to Discovery that come back. A Discovery like
//!   its own from a MUID that it never sent one from is a collision.
//! - A device that starts announces itself with a Discovery from its MUID on
//!   its first group, which uses the MUID. Two devices on a port that echoes
//!   each announce themselves once and reply once to the other, and neither
//!   replies to its own echo. Two models that took one MUID from the same
//!   random bits end with two MUIDs.
//! - A Profile Inquiry gets its replies in order, Set Profile On and Off get
//!   their reports, and details and Profile Specific Data reach the device.
//! - Each NAK code that the responder sends, and no NAK to a message for
//!   every device but an unreadable Discovery, nor to an ACK or a NAK.
//! - A reply larger than the initiator takes, or than the device can send,
//!   becomes a NAK, at the exact size.
//! - A change that the device makes is reported at the next tick, a profile
//!   that stays on with another channel count with the new count, and an
//!   added or removed profile only after a Profile Inquiry.
//! - A configuration that MIDI-CI doesn't allow is refused.

#![cfg(feature = "alloc")]

mod common;

use common::rig::{
    GM2, RESEARCH_GROUP, Rig, Sent, TestDevice, announced, data_reply, identity, read,
};
use common::{DEFAULT_CC, MPE, PIANO, PIANO_DETAILS, daw, piano};
use hapto_ci::{
    Acknowledgement, Address, Body, Categories, Config, ConfigError, Device, Discovery, Message,
    Muid, Offer, ProfileChange, ProfileId, ProfileIds, PropertyCapabilities, PropertyChunk,
    Responder, nak,
};

const ENABLED: u8 = 0x24;
const DISABLED: u8 = 0x25;
const ADDED: u8 = 0x26;
const REMOVED: u8 = 0x27;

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

/// Returns a Discovery from the initiator, which takes `max_sysex` bytes.
fn discovery(max_sysex: u32) -> Message<'static> {
    Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Discovery(announced(max_sysex, 0)),
    )
}

/// Returns an Invalidate MUID for `target` from the initiator.
fn invalidate(target: Muid) -> Message<'static> {
    Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::InvalidateMuid { target },
    )
}

/// Returns `message`'s bytes without its last.
fn cut(message: Message<'_>) -> Vec<u8> {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    bytes.pop();
    bytes
}

#[test]
fn a_discovery_gets_a_reply_on_its_group_that_repeats_its_output_path() {
    let mut config = Config::new(identity());
    config.function_block = Some(2);
    config.first_group = 4;
    config.groups = 2;
    config.max_sysex = 4096;
    let mut rig = Rig::with(config, TestDevice::piano());
    let asking = Message {
        group: 5,
        body: Body::Discovery(announced(512, 3)),
        ..discovery(512)
    };
    let sent = rig.send(asking);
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
            identity: identity(),
            categories: Categories::PROFILES,
            max_sysex: 4096,
            output_path: 3,
        }
    );
    // A group outside the responder's gets nothing.
    let elsewhere = Message { group: 6, ..asking };
    assert!(rig.send(elsewhere).is_empty());
}

#[test]
fn a_device_without_profiles_announces_none_and_may_take_128_bytes() {
    let mut config = Config::new(identity());
    config.profiles = false;
    config.max_sysex = 128;
    let mut rig = Rig::with(config, TestDevice::default());
    let sent = rig.send(discovery(512));
    let Body::DiscoveryReply { device, .. } = read(&sent)[0].body else {
        panic!("not a Reply to Discovery");
    };
    assert_eq!(
        (device.categories, device.max_sysex),
        (Categories::NONE, 128)
    );
}

#[test]
fn a_collision_before_the_muid_is_used_takes_a_new_one_and_replies_with_it() {
    let mut rig = Rig::new(TestDevice::piano());
    let mine = rig.responder.muid();
    let collides = Message {
        source: mine,
        ..discovery(512)
    };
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
fn a_collision_after_the_muid_is_used_invalidates_it_and_announces_the_new_one() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.send(discovery(512));
    let mine = rig.responder.muid();
    let collides = Message {
        source: mine,
        ..discovery(512)
    };
    let sent = rig.send(collides);
    let messages = read(&sent);
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert_eq!(messages[0].body, Body::InvalidateMuid { target: mine });
    assert_eq!(messages[0].destination, Muid::BROADCAST);
    let fresh = rig.responder.muid();
    assert_ne!(fresh, mine);
    // From the new MUID, so that the initiator, which holds the old one,
    // doesn't drop it as its own echo.
    assert_eq!(messages[0].source, fresh);
    // Then a Discovery from the new MUID to every device, because the old
    // MUID is invalidated.
    assert!(
        matches!(messages[1].body, Body::Discovery(_)),
        "{messages:?}"
    );
    assert_eq!(
        (messages[1].source, messages[1].destination),
        (fresh, Muid::BROADCAST)
    );
    // Its echo gets nothing.
    let (group, bytes) = &sent[1];
    assert!(rig.send_bytes(*group, bytes).is_empty());
    assert_eq!(rig.responder.muid(), fresh);
}

#[test]
fn a_collision_resolves_on_the_group_of_the_discovery_that_collided() {
    let mut config = Config::new(identity());
    config.function_block = Some(1);
    config.first_group = 3;
    config.groups = 2;
    let mut rig = Rig::with(config, TestDevice::piano());
    rig.send(Message {
        group: 3,
        ..discovery(512)
    });
    let collides = Message {
        group: 4,
        source: rig.responder.muid(),
        ..discovery(512)
    };
    let sent = rig.send(collides);
    let messages = read(&sent);
    assert!(
        matches!(
            messages.as_slice(),
            [
                Message {
                    body: Body::InvalidateMuid { .. },
                    ..
                },
                Message {
                    body: Body::Discovery(_),
                    ..
                }
            ]
        ),
        "{messages:?}"
    );
    let groups: Vec<u8> = sent.iter().map(|(group, _)| *group).collect();
    assert_eq!(groups, [4, 4], "not on the first group");
}

#[test]
fn a_muid_that_only_an_invalidate_muid_carried_is_still_unused() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.send(discovery(512));
    rig.responder.invalidate(&mut |_, _: &[u8]| {});
    let fresh = rig.responder.muid();
    let collides = Message {
        source: fresh,
        ..discovery(512)
    };
    let sent = rig.send(collides);
    assert!(matches!(read(&sent)[0].body, Body::DiscoveryReply { .. }));
}

#[test]
fn a_collision_with_the_muid_that_its_discovery_announced_invalidates_it() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.send(invalidate(rig.responder.muid()));
    let fresh = rig.responder.muid();
    // Another device with the new MUID, which announces another model.
    let collides = Message {
        source: fresh,
        ..discovery(512)
    };
    let sent = rig.send(collides);
    let messages = read(&sent);
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert_eq!(messages[0].body, Body::InvalidateMuid { target: fresh });
    assert!(
        matches!(messages[1].body, Body::Discovery(_)),
        "{messages:?}"
    );
    assert_ne!(rig.responder.muid(), fresh);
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
fn a_set_profile_on_for_every_device_changes_nothing() {
    let mut rig = Rig::new(TestDevice::piano());
    let to_all = Message::new(
        0,
        Address::Channel(0),
        daw(),
        Muid::BROADCAST,
        Body::SetProfileOn {
            profile: DEFAULT_CC,
            channels: 1,
        },
    );
    assert!(rig.send(to_all).is_empty());
    assert!(rig.device.changes.is_empty());
}

#[test]
fn an_invalidate_muid_for_the_responder_takes_a_new_one_and_sends_a_discovery_from_it() {
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.groups = 2;
    config.max_sysex = 4096;
    let mut rig = Rig::with(config, TestDevice::piano());
    let mine = rig.responder.muid();
    let sent = rig.send(Message {
        group: 1,
        ..invalidate(mine)
    });
    let fresh = rig.responder.muid();
    assert_ne!(fresh, mine);
    // No reply to the initiator, but a Discovery to every device, on the
    // Invalidate MUID's group.
    let messages = read(&sent);
    assert_eq!(messages.len(), 1, "{messages:?}");
    let discovery_sent = messages[0];
    assert_eq!(sent[0].0, 1);
    assert_eq!(
        (
            discovery_sent.source,
            discovery_sent.destination,
            discovery_sent.address
        ),
        (fresh, Muid::BROADCAST, Address::FunctionBlock)
    );
    // It announces what a Reply to Discovery does, with output path 0.
    let replied = rig.send(discovery(512));
    let Body::DiscoveryReply { device, .. } = read(&replied)[0].body else {
        panic!("not a Reply to Discovery");
    };
    let announced = Discovery {
        output_path: 0,
        ..device
    };
    assert_eq!(discovery_sent.body, Body::Discovery(announced));
    assert_eq!(
        (announced.identity, announced.max_sysex),
        (identity(), 4096)
    );
    // The old MUID is no longer the responder's.
    let late = Message::new(0, Address::Channel(0), daw(), mine, Body::ProfileInquiry);
    assert!(rig.send(late).is_empty());
}

#[test]
fn an_invalidate_muid_from_the_broadcast_muid_still_gives_the_responder_a_new_muid() {
    let mut rig = Rig::new(TestDevice::piano());
    let mine = rig.responder.muid();
    // Some initiators send it from the broadcast MUID when they reset.
    let sent = rig.send(Message {
        source: Muid::BROADCAST,
        ..invalidate(mine)
    });
    let fresh = rig.responder.muid();
    assert_ne!(fresh, mine);
    let messages = read(&sent);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        matches!(messages[0].body, Body::Discovery(_)),
        "{messages:?}"
    );
    assert_eq!(messages[0].source, fresh);
    // Any other message from the broadcast MUID still gets nothing.
    let from_all = Message {
        source: Muid::BROADCAST,
        ..rig.to_responder(Address::Channel(0), Body::ProfileInquiry)
    };
    assert!(rig.send(from_all).is_empty());
}

#[test]
fn an_invalidate_muid_for_the_responder_from_its_own_muid_still_gives_it_a_new_muid() {
    let mut rig = Rig::new(TestDevice::piano());
    let mine = rig.responder.muid();
    // An initiator that took the same MUID sends this, as JUCE 8.0.12's does
    // when a message comes from its own MUID.
    let sent = rig.send(Message {
        source: mine,
        ..invalidate(mine)
    });
    let fresh = rig.responder.muid();
    assert_ne!(fresh, mine);
    let messages = read(&sent);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        matches!(messages[0].body, Body::Discovery(_)),
        "{messages:?}"
    );
    assert_eq!(messages[0].source, fresh);
    // The echo of the responder's own Invalidate MUID, from its new MUID for
    // its old one, still gets nothing.
    let mut retired = Vec::new();
    rig.responder
        .invalidate(&mut |group, bytes: &[u8]| retired.push((group, bytes.to_vec())));
    let newest = rig.responder.muid();
    let (group, bytes) = &retired[0];
    assert!(rig.send_bytes(*group, bytes).is_empty());
    assert_eq!(rig.responder.muid(), newest);
}

#[test]
fn the_echo_of_its_own_discovery_gets_nothing_and_keeps_the_muid() {
    let mut rig = Rig::new(TestDevice::piano());
    let sent = rig.send(invalidate(rig.responder.muid()));
    let fresh = rig.responder.muid();
    // A port that echoes brings the Discovery back, from the new MUID.
    let (group, bytes) = &sent[0];
    assert!(rig.send_bytes(*group, bytes).is_empty());
    assert!(rig.tick().is_empty());
    assert_eq!(rig.responder.muid(), fresh);
}

#[test]
fn a_late_echo_from_a_muid_that_it_has_given_up_gets_nothing() {
    let mut rig = Rig::new(TestDevice::piano());
    let first = rig.send(invalidate(rig.responder.muid()));
    let second = rig.send(invalidate(rig.responder.muid()));
    let newest = rig.responder.muid();
    // The port brings both Discoveries back only now, the first from a MUID
    // that the responder no longer has.
    for (group, bytes) in first.iter().chain(&second) {
        assert!(rig.send_bytes(*group, bytes).is_empty());
    }
    assert!(rig.tick().is_empty());
    assert_eq!(rig.responder.muid(), newest);
}

#[test]
fn a_late_echo_gets_nothing_after_the_device_announces_itself_many_times() {
    let mut rig = Rig::new(TestDevice::piano());
    let mut first = Vec::new();
    rig.responder
        .announce(&mut |group, bytes: &[u8]| first.push((group, bytes.to_vec())));
    rig.send(invalidate(rig.responder.muid()));
    // A MIDI-CI Start button pressed again and again announces the new MUID
    // each time, which pushes out no older MUID.
    for _ in 0..8 {
        rig.responder.announce(&mut |_, _: &[u8]| {});
    }
    let newest = rig.responder.muid();
    let (group, bytes) = &first[0];
    assert!(rig.send_bytes(*group, bytes).is_empty(), "no reply");
    assert_eq!(rig.responder.muid(), newest);
}

#[test]
fn a_discovery_like_its_own_from_a_muid_that_it_never_sent_one_from_is_a_collision() {
    // Two units of one model that took the same MUID, of which only one
    // announces itself.
    let mut rig = Rig::new(TestDevice::piano());
    let mut twin = Rig::new(TestDevice::piano());
    let mine = rig.responder.muid();
    assert_eq!(twin.responder.muid(), mine);
    let mut sent = Vec::new();
    twin.responder
        .announce(&mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())));
    // The responder sent no Discovery from its MUID, so the twin's is a
    // collision, which it resolves before it has used the MUID.
    let (group, bytes) = &sent[0];
    let replied = rig.send_bytes(*group, bytes);
    let reply = read(&replied)[0];
    assert!(
        matches!(reply.body, Body::DiscoveryReply { .. }),
        "{reply:?}"
    );
    assert_ne!(rig.responder.muid(), mine);
    assert_eq!(
        (reply.source, reply.destination),
        (rig.responder.muid(), mine)
    );
}

#[test]
fn the_replies_to_its_discovery_get_nothing() {
    let rigs = [
        Rig::new(TestDevice::piano()),
        #[cfg(feature = "pe")]
        common::pe::pe_rig(TestDevice::piano()),
    ];
    for mut rig in rigs {
        rig.send(invalidate(rig.responder.muid()));
        rig.tick();
        let fresh = rig.responder.muid();
        let another = Muid::new(0x0123_4567).expect("28 bits");
        for (initiator, output_path) in [(daw(), 0), (another, 3)] {
            let reply = Message::new(
                0,
                Address::FunctionBlock,
                initiator,
                fresh,
                Body::DiscoveryReply {
                    device: announced(4096, output_path),
                    function_block: Some(1),
                },
            );
            assert!(rig.send(reply).is_empty(), "no NAK");
        }
        assert!(rig.tick().is_empty());
        assert_eq!(rig.responder.muid(), fresh);
    }
}

#[test]
fn a_device_that_starts_announces_its_muid_on_its_first_group_and_so_uses_it() {
    let mut config = Config::new(identity());
    config.function_block = Some(1);
    config.first_group = 3;
    config.groups = 2;
    config.max_sysex = 4096;
    let mut rig = Rig::with(config.clone(), TestDevice::piano());
    let mine = rig.responder.muid();
    let mut sent = Vec::new();
    rig.responder
        .announce(&mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())));
    let messages = read(&sent);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(sent[0].0, 3, "on the first group");
    let announcement = messages[0];
    assert_eq!(
        (
            announcement.source,
            announcement.destination,
            announcement.address
        ),
        (mine, Muid::BROADCAST, Address::FunctionBlock)
    );
    assert_eq!(rig.responder.muid(), mine);
    // It carries what a Reply to Discovery carries, with output path 0, as a
    // twin's reply shows.
    let mut twin = Rig::with(config, TestDevice::piano());
    let replied = twin.send(Message {
        group: 3,
        ..discovery(512)
    });
    let Body::DiscoveryReply { device, .. } = read(&replied)[0].body else {
        panic!("not a Reply to Discovery");
    };
    let device = Discovery {
        output_path: 0,
        ..device
    };
    assert_eq!(announcement.body, Body::Discovery(device));
    // Its echo gets nothing. The Discovery used the MUID, so another
    // device's Discovery from it gets an Invalidate MUID.
    let (group, bytes) = &sent[0];
    assert!(rig.send_bytes(*group, bytes).is_empty());
    let collides = Message {
        group: 3,
        source: mine,
        ..discovery(512)
    };
    let sent = rig.send(collides);
    assert_eq!(read(&sent)[0].body, Body::InvalidateMuid { target: mine });
}

/// Returns a rig whose responder takes its MUID from `random`, for a device
/// of `model`.
fn unit(random: u32, model: u16) -> Rig {
    let mut config = Config::new(hapto_ci::Identity {
        model,
        ..identity()
    });
    config.max_sysex = 4096;
    Rig {
        responder: Responder::new(config, random).expect("a valid configuration"),
        device: TestDevice::piano(),
    }
}

/// Starts `rigs` on one port that brings each message back to its sender
/// too, and passes each message to every rig until none is left. Returns
/// each message with the index of the rig that sent it.
fn on_one_port(rigs: &mut [Rig]) -> Vec<(usize, u8, Vec<u8>)> {
    let mut waiting = std::collections::VecDeque::new();
    for (index, rig) in rigs.iter_mut().enumerate() {
        rig.responder.announce(&mut |group, bytes: &[u8]| {
            waiting.push_back((index, group, bytes.to_vec()));
        });
    }
    settle(rigs, waiting)
}

/// Passes each message in `waiting`, and each that a rig sends in reply, to
/// every rig on one port, its sender included, until none is left. Returns
/// each message with the index of the rig that sent it.
fn settle(
    rigs: &mut [Rig],
    mut waiting: std::collections::VecDeque<(usize, u8, Vec<u8>)>,
) -> Vec<(usize, u8, Vec<u8>)> {
    let mut sent = Vec::new();
    while let Some((from, group, bytes)) = waiting.pop_front() {
        assert!(sent.len() < 64, "the messages never end");
        for (index, rig) in rigs.iter_mut().enumerate() {
            let replies = rig.send_bytes(group, &bytes).into_iter().chain(rig.tick());
            waiting.extend(replies.map(|(group, bytes)| (index, group, bytes)));
        }
        sent.push((from, group, bytes));
    }
    sent
}

#[test]
fn two_devices_on_one_port_each_announce_once_and_reply_once_to_the_other() {
    // Two units of one model, and then units of two models, as two plugins
    // that a host puts on one port.
    for other in [1, 2] {
        let mut rigs = [unit(0x5EED_0001, 1), unit(0x5EED_0002, other)];
        let muids = [rigs[0].responder.muid(), rigs[1].responder.muid()];
        assert_ne!(muids[0], muids[1]);
        let sent = on_one_port(&mut rigs);
        assert_eq!(sent.len(), 4, "{sent:?}");
        for (index, rig) in rigs.iter().enumerate() {
            let own: Vec<Message<'_>> = sent
                .iter()
                .filter(|(from, ..)| *from == index)
                .map(|(_, group, bytes)| Message::read(*group, bytes).expect("a message"))
                .collect();
            // One Discovery, then one Reply to Discovery, to the other
            // device alone, so its own echo got no reply.
            let [discovered, reply] = own.as_slice() else {
                panic!("two messages from rig {index}: {own:?}");
            };
            assert!(matches!(discovered.body, Body::Discovery(_)), "{own:?}");
            assert_eq!(
                (discovered.source, discovered.destination),
                (muids[index], Muid::BROADCAST)
            );
            assert!(matches!(reply.body, Body::DiscoveryReply { .. }), "{own:?}");
            assert_eq!(
                (reply.source, reply.destination),
                (muids[index], muids[1 - index])
            );
            assert_eq!(rig.responder.muid(), muids[index]);
        }
    }
}

#[test]
fn two_models_that_took_one_muid_from_the_same_bits_settle_on_two() {
    // Each announces itself, and each Discovery collides with the other.
    let mut rigs = [unit(0x5EED, 1), unit(0x5EED, 2)];
    assert_eq!(rigs[0].responder.muid(), rigs[1].responder.muid());
    on_one_port(&mut rigs);
    assert_ne!(rigs[0].responder.muid(), rigs[1].responder.muid());
    // An initiator invalidates the MUID that they share, and both take a new
    // one, which isn't the same.
    let mut rigs = [unit(0x5EED, 1), unit(0x5EED, 2)];
    let mut bytes = Vec::new();
    invalidate(rigs[0].responder.muid())
        .write(&mut bytes)
        .expect("a message");
    let initiator = rigs.len();
    settle(&mut rigs, [(initiator, 0, bytes)].into());
    assert_ne!(rigs[0].responder.muid(), rigs[1].responder.muid());
}

#[test]
fn a_device_that_shuts_down_invalidates_its_muid() {
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.first_group = 3;
    let mut responder = Responder::new(config, 9).expect("a valid configuration");
    let old = responder.muid();
    let mut sent = Vec::new();
    responder.invalidate(&mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())));
    let message = read(&sent)[0];
    assert_eq!(sent[0].0, 3);
    assert_eq!(message.body, Body::InvalidateMuid { target: old });
    assert_eq!(message.source, responder.muid());
    assert_ne!(responder.muid(), old);
}

#[test]
fn two_units_with_the_same_random_bits_take_different_new_muids() {
    let unit = |id: &str| {
        let mut config = Config::new(identity());
        config.product_instance_id = Some(id.into());
        let mut responder = Responder::new(config, 77).expect("a valid configuration");
        responder.invalidate(&mut |_, _: &[u8]| {});
        responder.muid()
    };
    assert_ne!(unit("SN-0001"), unit("SN-0002"));
}

#[test]
fn a_reply_larger_than_the_initiator_takes_becomes_a_nak_at_the_exact_size() {
    // A Reply to Profile Details Inquiry is 23 bytes and its data, with the
    // `F0` and the `F7`.
    let details = |len| TestDevice {
        details: Some(vec![0x11; len]),
        ..TestDevice::piano()
    };
    let inquiry = |rig: &Rig| {
        rig.to_responder(
            Address::Channel(0),
            Body::DetailsInquiry {
                profile: PIANO,
                target: 0x40,
            },
        )
    };
    let mut fits = Rig::new(details(105));
    fits.send(discovery(128));
    let sent = fits.send(inquiry(&fits));
    assert!(matches!(read(&sent)[0].body, Body::DetailsReply { .. }));

    let mut over = Rig::new(details(106));
    over.send(discovery(128));
    let sent = over.send(inquiry(&over));
    let (to, refusal) = the_nak(&sent);
    assert_eq!(to, daw());
    assert_eq!(
        (refusal.original, refusal.status, refusal.details),
        (0x28, nak::NAK, PIANO.0)
    );
    // An Invalidate MUID for the initiator forgets how much it takes, and
    // 512 bytes are assumed of an initiator that sent neither a Discovery nor
    // a Reply to Discovery.
    over.send(Message {
        source: piano(),
        ..invalidate(daw())
    });
    let sent = over.send(inquiry(&over));
    assert!(matches!(read(&sent)[0].body, Body::DetailsReply { data, .. } if data.len() == 106));
    let mut unknown = Rig::new(details(490));
    let sent = unknown.send(inquiry(&unknown));
    assert_eq!(the_nak(&sent).1.original, 0x28);

    // The device's own limit applies too, whatever the initiator takes.
    let mut config = Config::new(identity());
    config.max_reply = Some(128);
    let mut capped = Rig::with(config.clone(), details(105));
    capped.send(discovery(4096));
    let sent = capped.send(inquiry(&capped));
    assert!(matches!(read(&sent)[0].body, Body::DetailsReply { .. }));
    let mut capped = Rig::with(config, details(106));
    capped.send(discovery(4096));
    let sent = capped.send(inquiry(&capped));
    assert_eq!(the_nak(&sent).1.original, 0x28);
}

#[test]
fn a_nak_in_place_of_a_reply_names_the_inquiry_that_it_answers() {
    let mut device = TestDevice::piano();
    for number in 0..30 {
        device.offers.push(Offer::channel(
            ProfileId([0x7D, 0, 0, 0, number]),
            0,
            0,
            false,
        ));
    }
    let mut rig = Rig::new(device);
    rig.send(discovery(128));
    let sent = rig.send(rig.to_responder(Address::Channel(0), Body::ProfileInquiry));
    let (_, refusal) = the_nak(&sent);
    assert_eq!((refusal.original, refusal.details), (0x20, [0; 5]));
    let data = [7; 110];
    let sent = rig.send(rig.to_responder(
        Address::Channel(0),
        Body::ProfileData {
            profile: PIANO,
            data: &data,
        },
    ));
    let (_, refusal) = the_nak(&sent);
    assert_eq!((refusal.original, refusal.details), (0x2F, PIANO.0));
}

#[test]
fn an_initiator_that_announces_less_than_128_bytes_still_gets_replies() {
    let mut rig = Rig::new(TestDevice::piano());
    let sent = rig.send(discovery(16));
    assert!(matches!(read(&sent)[0].body, Body::DiscoveryReply { .. }));
}

#[test]
fn the_initiator_heard_from_longest_ago_is_forgotten_first() {
    let mut rig = Rig::new(TestDevice {
        details: Some(vec![0x11; 200]),
        ..TestDevice::piano()
    });
    rig.send(discovery(128));
    for number in 1..=31 {
        let other = Muid::new(0x100 + number).expect("28 bits");
        rig.send(Message {
            source: other,
            ..discovery(4096)
        });
    }
    // The initiator's second Discovery makes it the latest, so the 33rd
    // initiator pushes out another.
    rig.send(discovery(128));
    rig.send(Message {
        source: Muid::new(0x200).expect("28 bits"),
        ..discovery(4096)
    });
    let sent = rig.send(rig.to_responder(
        Address::Channel(0),
        Body::DetailsInquiry {
            profile: PIANO,
            target: 0x40,
        },
    ));
    assert_eq!(the_nak(&sent).1.original, 0x28);
}

#[test]
fn an_endpoint_inquiry_gets_the_product_instance_id_or_a_nak() {
    let mut rig = Rig::new(TestDevice::piano());
    let sent =
        rig.send(rig.to_responder(Address::FunctionBlock, Body::EndpointInquiry { status: 0 }));
    assert_eq!(
        read(&sent)[0].body,
        Body::EndpointReply {
            status: 0,
            data: b"UNIT-0001",
        }
    );
    let sent =
        rig.send(rig.to_responder(Address::FunctionBlock, Body::EndpointInquiry { status: 1 }));
    assert_eq!(the_nak(&sent).1.original, 0x72);
    let mut without = Rig::with(Config::new(identity()), TestDevice::piano());
    let sent = without
        .send(without.to_responder(Address::FunctionBlock, Body::EndpointInquiry { status: 0 }));
    assert_eq!(the_nak(&sent).1.status, nak::NAK);
}

#[test]
fn a_profile_inquiry_at_a_channel_or_a_group_lists_its_offers() {
    let mut rig = Rig::new(TestDevice::piano());
    let sent = rig.send(rig.to_responder(Address::Channel(0), Body::ProfileInquiry));
    assert_eq!(
        read(&sent)[0].body,
        Body::ProfileReply {
            enabled: ProfileIds::new(&[PIANO]),
            disabled: ProfileIds::new(&[DEFAULT_CC]),
        }
    );
    let sent = rig.send(rig.to_responder(Address::Group, Body::ProfileInquiry));
    assert_eq!(
        read(&sent)[0].body,
        Body::ProfileReply {
            enabled: ProfileIds::NONE,
            disabled: ProfileIds::new(&[RESEARCH_GROUP]),
        }
    );
    // A channel with no offers gets empty lists.
    let sent = rig.send(rig.to_responder(Address::Channel(9), Body::ProfileInquiry));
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
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.groups = 2;
    let mut rig = Rig::with(config, device);
    let sent = rig.send(rig.to_responder(Address::FunctionBlock, Body::ProfileInquiry));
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
    let sent = empty.send(empty.to_responder(Address::FunctionBlock, Body::ProfileInquiry));
    assert_eq!(read(&sent).len(), 1);
}

#[test]
fn an_offer_on_another_group_or_listed_twice_is_dropped() {
    let mut device = TestDevice::piano();
    device.offers.push(Offer::channel(PIANO, 0, 0, true));
    device.offers.push(Offer::channel(MPE, 5, 0, true));
    let mut rig = Rig::new(device);
    let sent = rig.send(rig.to_responder(Address::FunctionBlock, Body::ProfileInquiry));
    let replies = read(&sent);
    assert!(replies.iter().all(|reply| reply.group == 0));
    assert_eq!(
        replies[0].body,
        Body::ProfileReply {
            enabled: ProfileIds::new(&[PIANO]),
            disabled: ProfileIds::new(&[DEFAULT_CC]),
        }
    );
}

#[test]
fn set_profile_on_and_off_change_the_device_and_report_it_to_every_device() {
    let mut rig = Rig::new(TestDevice::piano());
    let on = Body::SetProfileOn {
        profile: DEFAULT_CC.with_level(0x7F),
        channels: 1,
    };
    let sent = rig.send(rig.to_responder(Address::Channel(0), on));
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
    let sent = rig.send(rig.to_responder(Address::Channel(0), off));
    assert_eq!(
        reports(&sent),
        [(DISABLED, DEFAULT_CC, Address::Channel(0))]
    );
    assert!(!rig.device.is_on(DEFAULT_CC, Address::Channel(0)));
}

#[test]
fn a_disabled_report_counts_the_channels_that_were_turned_off() {
    // An MPE synth that lists no channels once MPE is off.
    let mut rig = Rig::new(TestDevice {
        no_channels_when_off: true,
        ..TestDevice::piano()
    });
    let on = Body::SetProfileOn {
        profile: MPE,
        channels: 8,
    };
    let off = Body::ProfileDisabled {
        profile: MPE,
        channels: 8,
    };
    rig.send(rig.to_responder(Address::Channel(1), on));
    let sent =
        rig.send(rig.to_responder(Address::Channel(1), Body::SetProfileOff { profile: MPE }));
    assert_eq!(read(&sent)[0].body, off);

    // The same when the synth turns MPE off itself.
    rig.send(rig.to_responder(Address::Channel(1), on));
    for offer in rig
        .device
        .offers
        .iter_mut()
        .filter(|offer| offer.profile == MPE)
    {
        (offer.on, offer.channels) = (false, 0);
    }
    let sent = rig.tick();
    assert_eq!(read(&sent)[0].body, off);
}

#[test]
fn a_profile_that_stays_on_with_another_channel_count_is_reported_with_the_new_count() {
    let mut rig = Rig::new(TestDevice::piano());
    let on = Body::SetProfileOn {
        profile: MPE,
        channels: 4,
    };
    rig.send(rig.to_responder(Address::Channel(1), on));
    for channels in [8, 2] {
        for offer in rig
            .device
            .offers
            .iter_mut()
            .filter(|offer| offer.profile == MPE)
        {
            offer.channels = channels;
        }
        let sent = rig.tick();
        assert_eq!(
            read(&sent)[0].body,
            Body::ProfileEnabled {
                profile: MPE,
                channels,
            }
        );
        assert!(rig.tick().is_empty(), "reported once");
    }
}

#[test]
fn a_function_block_s_report_goes_on_the_request_s_group_or_the_first() {
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.first_group = 2;
    config.groups = 2;
    let mut rig = Rig::with(config, TestDevice::piano());
    let on = Message {
        group: 3,
        ..rig.to_responder(
            Address::FunctionBlock,
            Body::SetProfileOn {
                profile: GM2,
                channels: 0,
            },
        )
    };
    let sent = rig.send(on);
    assert_eq!(reports(&sent), [(ENABLED, GM2, Address::FunctionBlock)]);
    assert_eq!(sent[0].0, 3);
    // A change that the device makes itself goes out on the first group.
    rig.device.offers[4].on = false;
    let sent = rig.tick();
    assert_eq!(reports(&sent), [(DISABLED, GM2, Address::FunctionBlock)]);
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
    let sent = rig.send(rig.to_responder(Address::Channel(0), on));
    assert_eq!(
        reports(&sent),
        [(DISABLED, DEFAULT_CC, Address::Channel(0))]
    );
    let off = Body::SetProfileOff { profile: PIANO };
    let sent = rig.send(rig.to_responder(Address::Channel(0), off));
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
    let sent = rig.send(rig.to_responder(Address::Channel(0), on));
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
        ..rig.to_responder(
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
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.groups = 2;
    let mut rig = Rig::with(config, TestDevice::piano());
    for (group, address, body, profile) in [
        (
            0,
            Address::Channel(5),
            Body::SetProfileOn {
                profile: PIANO,
                channels: 1,
            },
            PIANO,
        ),
        // The Piano Profile is on group 0's channel 1, not group 1's.
        (
            1,
            Address::Channel(0),
            Body::SetProfileOn {
                profile: PIANO,
                channels: 1,
            },
            PIANO,
        ),
        (
            0,
            Address::Channel(0),
            Body::SetProfileOff { profile: MPE },
            MPE,
        ),
        (
            0,
            Address::Group,
            Body::DetailsInquiry {
                profile: PIANO,
                target: 0,
            },
            PIANO,
        ),
        (
            0,
            Address::FunctionBlock,
            Body::ProfileData {
                profile: MPE,
                data: &[0],
            },
            MPE,
        ),
    ] {
        let message = Message {
            group,
            ..rig.to_responder(address, body)
        };
        let sent = rig.send(message);
        let (_, refusal) = the_nak(&sent);
        assert_eq!(refusal.original, body.sub_id());
        assert_eq!(refusal.status, nak::PROFILE_NOT_SUPPORTED);
        assert_eq!(refusal.details, profile.0);
        assert_eq!((sent[0].0, read(&sent)[0].address), (group, address));
    }
    assert!(rig.device.changes.is_empty());
}

#[test]
fn details_target_0_counts_the_channels_in_use_and_the_most() {
    let mut rig = Rig::new(TestDevice::piano());
    let inquiry = rig.to_responder(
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
    rig.send(rig.to_responder(Address::Channel(1), on));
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
fn details_target_0_writes_counts_past_127_in_two_bytes() {
    let mut device = TestDevice::default();
    device.offers.push(Offer {
        channels: 200,
        max_channels: 300,
        ..Offer::channel(MPE, 0, 0, true)
    });
    let mut rig = Rig::new(device);
    let sent = rig.send(rig.to_responder(
        Address::Channel(0),
        Body::DetailsInquiry {
            profile: MPE,
            target: 0,
        },
    ));
    let expected = [200 & 0x7F, 200 >> 7, (300 & 0x7F) as u8, (300 >> 7) as u8];
    assert!(matches!(read(&sent)[0].body, Body::DetailsReply { data, .. } if data == expected));
}

#[test]
fn details_target_0_with_a_count_past_14_bits_becomes_a_nak() {
    // The most past 14 bits, then the channels in use.
    for (channels, max_channels) in [(1, 0x4000), (0x4000, 0x3FFF)] {
        let mut device = TestDevice::default();
        device.offers.push(Offer {
            channels,
            max_channels,
            ..Offer::channel(MPE, 0, 0, true)
        });
        let mut rig = Rig::new(device);
        let sent = rig.send(rig.to_responder(
            Address::Channel(0),
            Body::DetailsInquiry {
                profile: MPE,
                target: 0,
            },
        ));
        let (_, refusal) = the_nak(&sent);
        assert_eq!(
            (refusal.original, refusal.status, refusal.details),
            (0x28, nak::NAK, MPE.0),
            "{channels} of {max_channels}"
        );
    }
}

#[test]
fn details_target_0_counts_16_channels_for_each_group_of_a_profile_there() {
    let mut device = TestDevice::default();
    device.offers.push(Offer::group(RESEARCH_GROUP, 0, true));
    device.offers.push(Offer::function_block(GM2, false));
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.groups = 2;
    let mut rig = Rig::with(config, device);
    let ask = |rig: &Rig, address, profile| {
        rig.to_responder(address, Body::DetailsInquiry { profile, target: 0 })
    };
    let sent = rig.send(ask(&rig, Address::Group, RESEARCH_GROUP));
    assert!(matches!(
        read(&sent)[0].body,
        Body::DetailsReply {
            data: [16, 0, 16, 0],
            ..
        }
    ));
    let sent = rig.send(ask(&rig, Address::FunctionBlock, GM2));
    assert!(matches!(
        read(&sent)[0].body,
        Body::DetailsReply {
            data: [0, 0, 32, 0],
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
    let inquiry = |target| Body::DetailsInquiry {
        profile: PIANO,
        target,
    };
    let sent = rig.send(rig.to_responder(Address::Channel(0), inquiry(0x40)));
    assert_eq!(
        read(&sent)[0].body,
        Body::DetailsReply {
            profile: PIANO,
            target: 0x40,
            data: &PIANO_DETAILS,
        }
    );
    let sent = rig.send(rig.to_responder(Address::Channel(0), inquiry(0x41)));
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
    let sent = rig.send(rig.to_responder(Address::Channel(0), inquiry));
    let (_, refusal) = the_nak(&sent);
    assert_eq!((refusal.original, refusal.details), (0x28, PIANO.0));
}

#[test]
fn a_report_that_cannot_be_written_goes_to_no_device() {
    let mut device = TestDevice::default();
    device.offers.push(Offer {
        channels: 0x4000,
        max_channels: 0x4000,
        ..Offer::channel(MPE, 0, 0, false)
    });
    let mut rig = Rig::new(device);
    let on = Body::SetProfileOn {
        profile: MPE,
        channels: 0,
    };
    assert!(
        rig.send(rig.to_responder(Address::Channel(0), on))
            .is_empty()
    );
}

#[test]
fn profile_specific_data_reaches_the_device_and_its_reply_goes_back() {
    let mut rig = Rig::new(TestDevice::piano());
    let data = Body::ProfileData {
        profile: PIANO,
        data: &[1, 2, 3],
    };
    let sent = rig.send(rig.to_responder(Address::Channel(0), data));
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
fn profile_specific_data_that_a_device_ignores_sends_nothing_back() {
    struct Plain;
    impl Device for Plain {
        fn offers(&self, offers: &mut Vec<Offer>) {
            offers.push(Offer::channel(PIANO, 0, 0, true));
        }
        fn set_profile(&mut self, _: &ProfileChange) {}
    }
    let mut responder = Responder::new(Config::new(identity()), 1).expect("a valid configuration");
    let mut bytes = Vec::new();
    Message::new(
        0,
        Address::Channel(0),
        daw(),
        responder.muid(),
        Body::ProfileData {
            profile: PIANO,
            data: &[1],
        },
    )
    .write(&mut bytes)
    .expect("a message");
    let mut sent = 0;
    responder.receive(0, &bytes, &mut Plain, &mut |_, _: &[u8]| sent += 1);
    assert_eq!(sent, 0);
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
        let sent = rig.send(rig.to_responder(Address::FunctionBlock, body));
        let (to, refusal) = the_nak(&sent);
        assert_eq!(to, daw());
        assert_eq!(
            (refusal.original, refusal.status, refusal.details),
            (body.sub_id(), nak::MESSAGE_NOT_SUPPORTED, [0; 5])
        );
    }
    // A Property Exchange request's NAK names its request id and chunk.
    let get = Body::PropertyGet(PropertyChunk {
        request: 9,
        header: br#"{"resource":"DeviceInfo"}"#,
        chunks: 1,
        chunk: 1,
        data: b"",
    });
    let sent = rig.send(rig.to_responder(Address::FunctionBlock, get));
    assert_eq!(the_nak(&sent).1.details, [9, 1, 0, 0, 0]);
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
        ..rig.to_responder(Address::Channel(0), Body::ProfileInquiry)
    };
    let sent = rig.send(future);
    let (_, refusal) = the_nak(&sent);
    assert_eq!(
        (refusal.original, refusal.status),
        (0x20, nak::VERSION_NOT_SUPPORTED)
    );
    let inquiry = rig.to_responder(
        Address::Channel(0),
        Body::DetailsInquiry {
            profile: PIANO,
            target: 0,
        },
    );
    let sent = rig.send_bytes(0, &cut(inquiry));
    let (_, refusal) = the_nak(&sent);
    assert_eq!((refusal.original, refusal.status), (0x28, nak::MALFORMED));
    assert_eq!(read(&sent)[0].address, Address::Channel(0));
    // A malformed Discovery goes to every device, so it gets a NAK too.
    let mut bytes = Vec::new();
    discovery(512).write(&mut bytes).expect("a Discovery");
    bytes.truncate(20);
    assert_eq!(the_nak(&rig.send_bytes(0, &bytes)).1.status, nak::MALFORMED);
}

#[test]
fn a_malformed_message_for_every_device_or_from_the_responder_gets_no_nak() {
    let mut rig = Rig::new(TestDevice::piano());
    let to_all = Message {
        destination: Muid::BROADCAST,
        ..rig.to_responder(
            Address::Channel(0),
            Body::ProfileData {
                profile: PIANO,
                data: &[],
            },
        )
    };
    assert!(rig.send_bytes(0, &cut(to_all)).is_empty());
    let mine = rig.responder.muid();
    let echo = Message {
        source: mine,
        ..rig.to_responder(
            Address::Channel(0),
            Body::DetailsInquiry {
                profile: PIANO,
                target: 0,
            },
        )
    };
    assert!(rig.send_bytes(0, &cut(echo)).is_empty());
}

#[test]
fn a_malformed_ack_or_nak_gets_no_nak() {
    let mut rig = Rig::new(TestDevice::piano());
    for body in [
        Body::Ack(Acknowledgement::default()),
        Body::Nak(Acknowledgement::default()),
    ] {
        let message = rig.to_responder(Address::FunctionBlock, body);
        assert!(rig.send_bytes(0, &cut(message)).is_empty());
    }
}

#[test]
fn replies_and_reports_from_an_initiator_get_no_reply() {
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
        assert!(
            rig.send(rig.to_responder(Address::Channel(0), body))
                .is_empty()
        );
    }
    let report = Message {
        destination: Muid::BROADCAST,
        ..rig.to_responder(
            Address::Channel(0),
            Body::ProfileEnabled {
                profile: PIANO,
                channels: 1,
            },
        )
    };
    assert!(rig.send(report).is_empty());
}

#[test]
fn a_change_that_the_device_makes_is_reported_at_the_next_tick() {
    let mut rig = Rig::new(TestDevice::piano());
    // The first tick only keeps the list.
    assert!(rig.tick().is_empty());
    rig.device.offers[1].on = true;
    assert_eq!(
        reports(&rig.tick()),
        [(ENABLED, DEFAULT_CC, Address::Channel(0))]
    );
    assert!(rig.tick().is_empty());
}

#[test]
fn a_swap_that_the_device_makes_itself_reports_the_profile_turned_off_first() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.device.offers[2].on = true;
    rig.tick();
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
fn an_added_or_removed_profile_is_reported_as_such_only_after_a_profile_inquiry() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.tick();
    // Before an inquiry, only the state is reported.
    let piano = rig.device.offers.remove(0);
    let default_cc = rig.device.offers.remove(0);
    rig.device.offers.push(Offer::channel(MPE, 0, 4, true));
    assert_eq!(
        reports(&rig.tick()),
        [
            (DISABLED, PIANO, Address::Channel(0)),
            (ENABLED, MPE, Address::Channel(4)),
        ]
    );
    rig.send(rig.to_responder(Address::FunctionBlock, Body::ProfileInquiry));
    rig.device.offers.pop();
    rig.device.offers.push(default_cc);
    assert_eq!(
        reports(&rig.tick()),
        [
            (DISABLED, MPE, Address::Channel(4)),
            (REMOVED, MPE, Address::Channel(4)),
            (ADDED, DEFAULT_CC, Address::Channel(0)),
        ]
    );
    // A change waiting for the tick is reported before the reply to an
    // inquiry about profiles.
    rig.device.offers.push(piano);
    let sent = rig.send(rig.to_responder(Address::Channel(0), Body::ProfileInquiry));
    let kinds: Vec<u8> = read(&sent)
        .iter()
        .map(|message| message.body.sub_id())
        .collect();
    assert_eq!(kinds, [ADDED, ENABLED, 0x21]);
}

#[test]
fn an_invalidate_muid_for_the_responder_holds_back_added_reports_until_the_next_inquiry() {
    let mut rig = Rig::new(TestDevice::piano());
    rig.send(rig.to_responder(Address::FunctionBlock, Body::ProfileInquiry));
    rig.send(invalidate(rig.responder.muid()));
    rig.device.offers.push(Offer::channel(MPE, 0, 4, false));
    assert!(rig.tick().is_empty());
}

#[test]
fn a_configuration_that_midi_ci_does_not_allow_is_refused() {
    let base = Config::new(identity());
    let with = |change: &dyn Fn(&mut Config)| {
        let mut config = base.clone();
        change(&mut config);
        config
    };
    let cases: Vec<(Config, ConfigError)> = vec![
        (with(&|c| c.max_sysex = 511), ConfigError::SysExSize),
        (
            with(&|c| {
                c.profiles = false;
                c.max_sysex = 127;
            }),
            ConfigError::SysExSize,
        ),
        (with(&|c| c.max_sysex = 0x1000_0000), ConfigError::SysExSize),
        (with(&|c| c.identity.family = 0x4000), ConfigError::Identity),
        (
            with(&|c| c.identity.manufacturer = [0x80, 0, 0]),
            ConfigError::Identity,
        ),
        (
            with(&|c| c.function_block = Some(32)),
            ConfigError::FunctionBlock,
        ),
        (with(&|c| c.groups = 0), ConfigError::Groups),
        (with(&|c| c.groups = 2), ConfigError::Groups),
        (
            with(&|c| {
                c.function_block = Some(0);
                c.first_group = 15;
                c.groups = 2;
            }),
            ConfigError::Groups,
        ),
        (
            with(&|c| c.product_instance_id = Some(String::new())),
            ConfigError::ProductInstanceId,
        ),
        (
            with(&|c| c.product_instance_id = Some("UNIT\u{1F}".into())),
            ConfigError::ProductInstanceId,
        ),
        (
            with(&|c| c.product_instance_id = Some("A".repeat(43))),
            ConfigError::ProductInstanceId,
        ),
    ];
    for (config, error) in cases {
        assert_eq!(
            Responder::new(config.clone(), 1).err(),
            Some(error),
            "{config:?}"
        );
    }
    for allowed in [
        with(&|c| c.max_sysex = 512),
        with(&|c| {
            c.profiles = false;
            c.max_sysex = 128;
        }),
        with(&|c| c.max_sysex = 0x0FFF_FFFF),
        with(&|c| {
            c.function_block = Some(31);
            c.first_group = 14;
            c.groups = 2;
        }),
        with(&|c| c.product_instance_id = Some(" ~".repeat(21))),
    ] {
        assert!(Responder::new(allowed.clone(), 1).is_ok(), "{allowed:?}");
    }
}
