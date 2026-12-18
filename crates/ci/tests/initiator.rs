//! Tests of the initiator:
//! - Its Discovery goes to every device with what it announces, and it finds
//!   a responder that replies.
//! - It keeps the latest reply of each device, with its group and version,
//!   and ignores messages for other devices, its own echo and the broadcast
//!   MUID.
//! - Two devices that reply with one MUID get an Invalidate MUID, whether
//!   they announce one identity or two, and one for the initiator's own MUID
//!   gives it a new one.
//! - The Discovery that a device sends after an Invalidate MUID for its MUID
//!   is returned, lists nothing and gets no reply, and the next Discovery
//!   finds the device under its new MUID.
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

#[test]
fn a_device_s_discovery_after_an_invalidate_muid_lists_nothing_and_gets_no_reply() {
    let mut rig = Rig::new(TestDevice::piano());
    let mut initiator = initiator();
    let old = rig.responder.muid();
    let mut sent: Sent = Vec::new();
    initiator
        .send(
            0,
            Address::FunctionBlock,
            Muid::BROADCAST,
            Body::InvalidateMuid { target: old },
            &mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())),
        )
        .expect("an Invalidate MUID");
    let announced = rig.send_bytes(sent[0].0, &sent[0].1);
    let mut answered: Sent = Vec::new();
    let message = initiator
        .receive(0, &announced[0].1, &mut |group, bytes: &[u8]| {
            answered.push((group, bytes.to_vec()))
        })
        .expect("a message for every device");
    assert!(matches!(message.body, Body::Discovery(_)), "{message:?}");
    let new = message.source;
    assert_ne!(new, old);
    assert!(answered.is_empty(), "no reply");
    assert!(initiator.discovered().is_empty(), "a Discovery is no reply");
    // The next Discovery finds the device under the MUID that its own came
    // from.
    sent.clear();
    initiator.discovery(0, &mut |group, bytes: &[u8]| {
        sent.push((group, bytes.to_vec()))
    });
    let replied = rig.send_bytes(sent[0].0, &sent[0].1);
    initiator.receive(0, &replied[0].1, &mut |_, _: &[u8]| {});
    assert_eq!(initiator.discovered()[0].muid, new);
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
