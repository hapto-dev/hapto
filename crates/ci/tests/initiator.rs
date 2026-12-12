//! Tests of the initiator:
//! - Its Discovery goes to every device with what it announces, and it finds
//!   a responder that replies.
//! - It keeps the replies to its Discovery, and ignores messages for other
//!   devices and its own echo.
//! - Two devices that reply with one MUID get an Invalidate MUID, and one for
//!   the initiator's own MUID gives it a new one.
//! - A largest SysEx that MIDI-CI doesn't allow an initiator is refused.

mod common;

use common::rig::{Rig, TestDevice, asking, read};
use common::{PIANO, daw, piano};
use hapto_ci::{
    Address, Body, Categories, Discovered, Discovery, Identity, Initiator, Message, Muid,
    ProfileIds, RuleError,
};

/// What the initiator sends, each SysEx with its group.
type Sent = Vec<(u8, Vec<u8>)>;

/// Returns an initiator that takes SysEx up to 4096 bytes.
fn initiator() -> Initiator {
    Initiator::new(asking(4096, 2), 0xDA3).expect("a valid Discovery")
}

/// Returns the bytes of a Reply to Discovery from `from` to `to`, announcing
/// `model`.
fn reply(from: Muid, to: Muid, model: u16) -> Vec<u8> {
    let device = Discovery {
        identity: Identity {
            model,
            ..asking(512, 0).identity
        },
        ..asking(512, 2)
    };
    let body = Body::DiscoveryReply {
        device,
        function_block: Some(0),
    };
    let mut bytes = Vec::new();
    Message::new(0, Address::FunctionBlock, from, to, body)
        .write(&mut bytes)
        .expect("a reply");
    bytes
}

#[test]
fn a_discovery_goes_to_every_device_with_what_the_initiator_announces() {
    let mut initiator = initiator();
    let mut sent: Sent = Vec::new();
    initiator
        .discovery(3, &mut |group, bytes: &[u8]| {
            sent.push((group, bytes.to_vec()))
        })
        .expect("a Discovery");
    let discovery = read(&sent)[0];
    assert_eq!(discovery.group, 3);
    assert_eq!(discovery.address, Address::FunctionBlock);
    assert_eq!(
        (discovery.source, discovery.destination),
        (initiator.muid(), Muid::BROADCAST)
    );
    assert_eq!(discovery.body, Body::Discovery(asking(4096, 2)));
}

#[test]
fn the_initiator_finds_a_responder_and_asks_it_about_profiles() {
    let mut initiator = initiator();
    let mut rig = Rig::new(TestDevice::piano());
    let mut sent: Sent = Vec::new();
    initiator
        .discovery(0, &mut |group, bytes: &[u8]| {
            sent.push((group, bytes.to_vec()))
        })
        .expect("a Discovery");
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
fn messages_for_another_device_and_the_initiator_s_own_echo_are_ignored() {
    let mut initiator = initiator();
    let me = initiator.muid();
    let mut quiet = |_: u8, _: &[u8]| {};
    assert!(
        initiator
            .receive(0, &reply(piano(), daw(), 1), &mut quiet)
            .is_none()
    );
    assert!(
        initiator
            .receive(0, &reply(me, me, 1), &mut quiet)
            .is_none()
    );
    assert!(initiator.discovered().is_empty());
    // A device that replies twice is kept once, with its latest reply.
    initiator.receive(0, &reply(piano(), me, 1), &mut quiet);
    initiator.receive(0, &reply(piano(), me, 1), &mut quiet);
    assert_eq!(initiator.discovered().len(), 1);
}

#[test]
fn two_devices_that_reply_with_one_muid_get_an_invalidate_muid() {
    let mut initiator = initiator();
    let me = initiator.muid();
    let mut sent: Sent = Vec::new();
    let mut keep = |group: u8, bytes: &[u8]| sent.push((group, bytes.to_vec()));
    initiator.receive(0, &reply(piano(), me, 1), &mut keep);
    initiator.receive(0, &reply(piano(), me, 2), &mut keep);
    assert!(initiator.discovered().is_empty());
    let invalidate = read(&sent)[0];
    assert_eq!(invalidate.body, Body::InvalidateMuid { target: piano() });
    assert_eq!(invalidate.destination, Muid::BROADCAST);
}

#[test]
fn an_invalidate_muid_gives_the_initiator_a_new_muid_or_forgets_a_device() {
    let mut initiator = initiator();
    let old = initiator.muid();
    let mut quiet = |_: u8, _: &[u8]| {};
    initiator.receive(0, &reply(piano(), old, 1), &mut quiet);
    let invalidate = |target| {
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
    };
    assert!(
        initiator
            .receive(0, &invalidate(piano()), &mut quiet)
            .is_some()
    );
    assert!(initiator.discovered().is_empty());

    initiator.receive(0, &reply(piano(), old, 1), &mut quiet);
    initiator.receive(0, &invalidate(old), &mut quiet);
    assert_ne!(initiator.muid(), old);
    let none: &[Discovered] = &[];
    assert_eq!(initiator.discovered(), none);
}

#[test]
fn a_largest_sysex_that_midi_ci_does_not_allow_an_initiator_is_refused() {
    let profiles = asking(511, 0);
    assert_eq!(
        Initiator::new(profiles, 1).err(),
        Some(RuleError::SysExSize)
    );
    let plain = Discovery {
        categories: Categories::NONE,
        max_sysex: 128,
        ..profiles
    };
    assert!(Initiator::new(plain, 1).is_ok());
    let tiny = Discovery {
        max_sysex: 127,
        ..plain
    };
    assert_eq!(Initiator::new(tiny, 1).err(), Some(RuleError::SysExSize));
}
