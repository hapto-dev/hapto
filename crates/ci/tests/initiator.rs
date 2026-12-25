//! Tests of the initiator:
//! - Its Discovery goes to every device with what it announces, and it finds
//!   a responder that replies.
//! - It keeps the latest reply of each device, with its group and version,
//!   and ignores messages for other devices, its own echo and the broadcast
//!   MUID.
//! - Two devices that reply with one MUID get an Invalidate MUID, whether
//!   they announce one identity or two, and one for the initiator's own MUID
//!   gives it a new one.
//! - It replies to a device's Discovery with what it announces and the
//!   Discovery's output path, on the Discovery's group, and lists nothing
//!   from it. The next Discovery finds a device under the new MUID that the
//!   device's own Discovery came from.
//! - It sends no reply to a Discovery for another device, from its own MUID
//!   or from the broadcast MUID.
//! - Two initiators that share a port that echoes find each other, and each
//!   Discovery gets one reply, as a late echo of one from an old MUID does.
//! - A Discovery that MIDI-CI doesn't allow an initiator is refused.

#![cfg(feature = "alloc")]

mod common;

use common::rig::{Rig, TestDevice, announced, read};
use common::{PIANO, daw, piano};
use hapto_ci::{
    Address, Body, Categories, ConfigError, Discovered, Discovery, Identity, Initiator, Message,
    Muid, ProfileIds,
};

/// What the initiator sends, each SysEx with its group.
type Sent = Vec<(u8, Vec<u8>)>;

/// Returns an initiator that takes SysEx up to 4096 bytes.
fn initiator() -> Initiator {
    Initiator::new(announced(4096, 2), 0xDA3).expect("a valid Discovery")
}

/// Returns the bytes of a Reply to Discovery from `from` to `to`, announcing
/// `model` and `max_sysex`, at `version`.
fn reply(from: Muid, to: Muid, model: u16, max_sysex: u32, version: u8) -> Vec<u8> {
    let device = Discovery {
        identity: Identity {
            model,
            ..announced(512, 0).identity
        },
        ..announced(max_sysex, 2)
    };
    let body = Body::DiscoveryReply {
        device,
        function_block: Some(0),
    };
    let message = Message {
        version,
        ..Message::new(0, Address::FunctionBlock, from, to, body)
    };
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a reply");
    bytes
}

/// Returns the bytes of an Invalidate MUID for `target` from the initiator's
/// peer.
fn invalidate(target: Muid) -> Vec<u8> {
    let mut bytes = Vec::new();
    Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::InvalidateMuid { target },
    )
    .write(&mut bytes)
    .expect("an Invalidate MUID");
    bytes
}

#[test]
fn a_discovery_goes_to_every_device_with_what_the_initiator_announces() {
    let mut initiator = initiator();
    let mut sent: Sent = Vec::new();
    initiator.discovery(3, &mut |group, bytes: &[u8]| {
        sent.push((group, bytes.to_vec()))
    });
    let discovery = read(&sent)[0];
    assert_eq!(discovery.group, 3);
    assert_eq!(discovery.address, Address::FunctionBlock);
    assert_eq!(
        (discovery.source, discovery.destination),
        (initiator.muid(), Muid::BROADCAST)
    );
    assert_eq!(discovery.body, Body::Discovery(announced(4096, 2)));
    // Its own Discovery, echoed back, is ignored.
    assert!(
        initiator
            .receive(3, &sent[0].1, &mut |_, _: &[u8]| {})
            .is_none()
    );
}

#[test]
fn the_initiator_finds_a_responder_and_asks_it_about_profiles() {
    let mut initiator = initiator();
    let mut rig = Rig::new(TestDevice::piano());
    let mut sent: Sent = Vec::new();
    initiator.discovery(0, &mut |group, bytes: &[u8]| {
        sent.push((group, bytes.to_vec()))
    });
    for (group, bytes) in rig.send_bytes(sent[0].0, &sent[0].1) {
        initiator.receive(group, &bytes, &mut |_, _: &[u8]| {});
    }
    let found = initiator.discovered()[0];
    assert_eq!(found.muid, rig.responder.muid());
    assert_eq!(found.function_block, Some(0));
    assert_eq!(found.device.output_path, 2);

    sent.clear();
    initiator
        .send(
            0,
            Address::Channel(0),
            found.muid,
            Body::ProfileInquiry,
            &mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())),
        )
        .expect("an inquiry");
    let replies = rig.send_bytes(sent[0].0, &sent[0].1);
    let answer = initiator
        .receive(0, &replies[0].1, &mut |_, _: &[u8]| {})
        .expect("a reply for the initiator");
    assert!(matches!(
        answer.body,
        Body::ProfileReply { enabled, .. } if enabled == ProfileIds::new(&[PIANO])
    ));
}

#[test]
fn messages_for_another_device_its_own_and_the_broadcast_muid_s_are_ignored() {
    let mut initiator = initiator();
    let me = initiator.muid();
    let mut quiet = |_: u8, _: &[u8]| {};
    assert!(
        initiator
            .receive(0, &reply(piano(), daw(), 1, 512, 2), &mut quiet)
            .is_none()
    );
    assert!(
        initiator
            .receive(0, &reply(me, me, 1, 512, 2), &mut quiet)
            .is_none()
    );
    let from_all = reply(Muid::BROADCAST, me, 1, 512, 2);
    assert!(initiator.receive(0, &from_all, &mut quiet).is_none());
    assert!(initiator.discovered().is_empty());
}

#[test]
fn the_latest_reply_of_each_device_is_kept_with_its_group_and_version() {
    let mut initiator = initiator();
    let me = initiator.muid();
    let mut quiet = |_: u8, _: &[u8]| {};
    initiator.discovery(0, &mut quiet);
    initiator.receive(0, &reply(piano(), me, 1, 512, 2), &mut quiet);
    initiator.discovery(3, &mut quiet);
    initiator.receive(3, &reply(piano(), me, 1, 1024, 1), &mut quiet);
    let expected = Discovered {
        muid: piano(),
        group: 3,
        version: 1,
        device: Discovery {
            identity: Identity {
                model: 1,
                ..announced(512, 0).identity
            },
            // Version 1 has no output path.
            output_path: 0,
            ..announced(1024, 2)
        },
        function_block: None,
    };
    assert_eq!(initiator.discovered(), [expected]);
}

#[test]
fn two_devices_that_reply_with_one_muid_get_an_invalidate_muid() {
    for second_model in [2, 1] {
        let mut initiator = initiator();
        let me = initiator.muid();
        let mut sent: Sent = Vec::new();
        let mut keep = |group: u8, bytes: &[u8]| sent.push((group, bytes.to_vec()));
        initiator.discovery(0, &mut |_, _: &[u8]| {});
        initiator.receive(0, &reply(piano(), me, 1, 512, 2), &mut keep);
        // Of another model, or of the same one, which only the second reply
        // to one Discovery shows.
        initiator.receive(0, &reply(piano(), me, second_model, 512, 2), &mut keep);
        assert!(initiator.discovered().is_empty(), "model {second_model}");
        // A third reply in the round is ignored, because the MUID was already
        // invalidated.
        initiator.receive(0, &reply(piano(), me, 1, 512, 2), &mut keep);
        assert_eq!(sent.len(), 1);
        let invalidate = read(&sent)[0];
        assert_eq!(invalidate.body, Body::InvalidateMuid { target: piano() });
        assert_eq!(invalidate.destination, Muid::BROADCAST);
        assert!(initiator.discovered().is_empty());
    }
    // Two identities with one MUID collide, even in replies on two groups.
    let mut initiator = initiator();
    let me = initiator.muid();
    let mut sent: Sent = Vec::new();
    let mut keep = |group: u8, bytes: &[u8]| sent.push((group, bytes.to_vec()));
    initiator.receive(0, &reply(piano(), me, 1, 512, 2), &mut keep);
    initiator.receive(3, &reply(piano(), me, 2, 512, 2), &mut keep);
    assert!(initiator.discovered().is_empty());
    assert_eq!(
        read(&sent)[0].body,
        Body::InvalidateMuid { target: piano() }
    );
}

#[test]
fn an_invalidate_muid_gives_the_initiator_a_new_muid_or_forgets_a_device() {
    let mut initiator = initiator();
    let old = initiator.muid();
    let mut quiet = |_: u8, _: &[u8]| {};
    initiator.receive(0, &reply(piano(), old, 1, 512, 2), &mut quiet);
    assert!(
        initiator
            .receive(0, &invalidate(piano()), &mut quiet)
            .is_some()
    );
    assert!(initiator.discovered().is_empty());

    initiator.discovery(0, &mut quiet);
    initiator.receive(0, &reply(piano(), old, 1, 512, 2), &mut quiet);
    initiator.receive(0, &invalidate(old), &mut quiet);
    assert_ne!(initiator.muid(), old);
    let none: &[Discovered] = &[];
    assert_eq!(initiator.discovered(), none);
}

/// Passes `sysex` to the initiator on `group`, and returns what it returned
/// and what it sent.
fn receive<'s>(
    initiator: &mut Initiator,
    group: u8,
    sysex: &'s [u8],
) -> (Option<Message<'s>>, Sent) {
    let mut sent: Sent = Vec::new();
    let message = initiator.receive(group, sysex, &mut |group, bytes: &[u8]| {
        sent.push((group, bytes.to_vec()))
    });
    (message, sent)
}

/// Returns the bytes of a Discovery from `from` to `to`, announcing another
/// model and largest SysEx than the initiator's and output path 9, at
/// `version`.
fn discovery(from: Muid, to: Muid, version: u8) -> Vec<u8> {
    let device = Discovery {
        identity: Identity {
            model: 7,
            ..announced(512, 0).identity
        },
        ..announced(512, 9)
    };
    let body = Body::Discovery(device);
    let message = Message {
        version,
        ..Message::new(0, Address::FunctionBlock, from, to, body)
    };
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a Discovery");
    bytes
}

#[test]
fn a_discovery_gets_a_reply_with_what_the_initiator_announces_and_lists_nothing() {
    let mut initiator = initiator();
    // Version 1 has no output path, so the reply to it carries 0.
    for (version, output_path) in [(2, 9), (1, 0)] {
        for to in [Muid::BROADCAST, initiator.muid()] {
            let sysex = discovery(piano(), to, version);
            let (message, sent) = receive(&mut initiator, 5, &sysex);
            let message = message.expect("the Discovery");
            assert!(matches!(message.body, Body::Discovery(_)), "{message:?}");
            assert_eq!(message.source, piano());
            let body = Body::DiscoveryReply {
                device: announced(4096, output_path),
                function_block: None,
            };
            let reply = Message::new(5, Address::FunctionBlock, initiator.muid(), piano(), body);
            assert_eq!(read(&sent), [reply]);
            assert!(initiator.discovered().is_empty(), "a Discovery is no reply");
        }
    }
}

#[test]
fn a_discovery_for_another_device_or_from_the_initiator_s_own_muid_gets_no_reply() {
    let mut initiator = initiator();
    let me = initiator.muid();
    for (from, to) in [
        (piano(), daw()),
        (me, Muid::BROADCAST),
        (Muid::BROADCAST, Muid::BROADCAST),
    ] {
        let sysex = discovery(from, to, 2);
        let (message, sent) = receive(&mut initiator, 0, &sysex);
        assert_eq!(message, None, "from {from:?} to {to:?}");
        assert!(sent.is_empty(), "from {from:?} to {to:?}");
    }
    assert_eq!(initiator.muid(), me);
}

#[test]
fn a_device_s_discovery_after_an_invalidate_muid_gets_a_reply_and_the_next_one_lists_it() {
    let mut rig = Rig::new(TestDevice::piano());
    let mut initiator = initiator();
    let old = rig.responder.muid();
    let announced = rig.send_bytes(0, &invalidate(old));
    let (message, answered) = receive(&mut initiator, 0, &announced[0].1);
    let new = message.expect("a message for every device").source;
    assert_ne!(new, old);
    let reply = read(&answered)[0];
    assert!(matches!(reply.body, Body::DiscoveryReply { .. }));
    assert_eq!(reply.destination, new);
    // The reply ends the exchange, because the device sends nothing back.
    assert!(rig.send_bytes(0, &answered[0].1).is_empty());
    assert!(initiator.discovered().is_empty());
    // The next Discovery finds the device under the MUID that its own came
    // from.
    let mut sent: Sent = Vec::new();
    initiator.discovery(0, &mut |group, bytes: &[u8]| {
        sent.push((group, bytes.to_vec()))
    });
    let replied = rig.send_bytes(sent[0].0, &sent[0].1);
    receive(&mut initiator, 0, &replied[0].1);
    assert_eq!(initiator.discovered()[0].muid, new);
}

/// Passes each message to both initiators, the one that sent it included, as
/// a port that echoes does, until neither sends more. Returns how many
/// messages went by.
fn share_a_port(initiators: &mut [Initiator; 2], mut on_the_port: Sent) -> usize {
    let mut count = 0;
    while !on_the_port.is_empty() {
        count += on_the_port.len();
        assert!(count < 100, "the initiators keep sending");
        let mut next = Vec::new();
        for (group, bytes) in on_the_port {
            for initiator in initiators.iter_mut() {
                next.extend(receive(initiator, group, &bytes).1);
            }
        }
        on_the_port = next;
    }
    count
}

#[test]
fn two_initiators_on_a_port_that_echoes_find_each_other_with_one_reply_each() {
    let second = Initiator::new(announced(4096, 0), 0xDA4).expect("a valid Discovery");
    let mut both = [initiator(), second];
    let muids = [both[0].muid(), both[1].muid()];
    for sender in [0, 1] {
        let mut sent: Sent = Vec::new();
        both[sender].discovery(0, &mut |group, bytes: &[u8]| {
            sent.push((group, bytes.to_vec()))
        });
        assert_eq!(share_a_port(&mut both, sent), 2, "a Discovery and a reply");
        let found: Vec<Muid> = both[sender].discovered().iter().map(|d| d.muid).collect();
        assert_eq!(found, [muids[1 - sender]]);
    }
    assert_eq!([both[0].muid(), both[1].muid()], muids);
}

#[test]
fn a_late_echo_of_a_discovery_from_an_old_muid_ends_after_one_reply() {
    let second = Initiator::new(announced(4096, 0), 0xDA4).expect("a valid Discovery");
    let mut both = [initiator(), second];
    let mut echo: Sent = Vec::new();
    both[0].discovery(0, &mut |group, bytes: &[u8]| {
        echo.push((group, bytes.to_vec()))
    });
    let old = both[0].muid();
    receive(&mut both[0], 0, &invalidate(old));
    // The echo comes back once the initiator has a new MUID, and the reply
    // goes to the old one, which no device has.
    let (_, sent) = receive(&mut both[0], 0, &echo[0].1);
    assert_eq!(read(&sent)[0].destination, old);
    assert_eq!(share_a_port(&mut both, sent), 1);
    assert!(
        both.iter()
            .all(|initiator| initiator.discovered().is_empty())
    );
}

#[test]
fn a_discovery_that_midi_ci_does_not_allow_an_initiator_is_refused() {
    let profiles = announced(511, 0);
    assert_eq!(
        Initiator::new(profiles, 1).err(),
        Some(ConfigError::SysExSize)
    );
    let plain = Discovery {
        categories: Categories::NONE,
        max_sysex: 128,
        ..profiles
    };
    assert!(Initiator::new(plain, 1).is_ok());
    for (broken, error) in [
        (
            Discovery {
                max_sysex: 127,
                ..plain
            },
            ConfigError::SysExSize,
        ),
        (
            Discovery {
                max_sysex: 0x1000_0000,
                ..plain
            },
            ConfigError::SysExSize,
        ),
        (
            Discovery {
                identity: Identity {
                    model: 0x4000,
                    ..plain.identity
                },
                ..plain
            },
            ConfigError::Identity,
        ),
    ] {
        assert_eq!(Initiator::new(broken, 1).err(), Some(error));
    }
}
