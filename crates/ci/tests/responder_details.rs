//! Tests of the details that the responder sends without an inquiry, as the
//! Default Drum Note Map Profile asks when they change:
//! - They go once to each initiator that announced Profile Configuration at
//!   MIDI-CI version 1.2 or later, at its own MUID, from the offer's channel
//!   and group. An initiator that only replied to the responder's Discovery
//!   gets them too, on whatever group its reply came. One whose MUID was
//!   invalidated, or whose MUID MIDI-CI reserves, doesn't.
//! - The last Discovery from a MUID counts, or the last Reply to Discovery
//!   from one that sent no Discovery. A new MUID of the responder's own
//!   changes nothing about the initiators, and is none of theirs.
//! - The first tick that reads the details sends nothing, nor does one that
//!   reads the same details, details that are gone or a new level alone.
//!   Details that come do, those of an offer that comes included, and so do
//!   details that change with the offer's level or while the profile is off.
//! - Bytes that the device writes without having the details aren't details.
//! - Each channel's details are followed on their own.
//! - No tick reads the details of another profile, or of a drum map while no
//!   initiator gets them.
//! - An initiator that takes no SysEx as large gets neither the details nor a
//!   NAK, and those after it still get them.
//! - An inquiry about profiles or a Property Exchange Get that finds a change
//!   sends the details before its reply.
//! - A Reply to Discovery says how large a SysEx its sender takes. It changes
//!   nothing about an initiator that sent a Discovery, and pushes none out.

#![cfg(feature = "alloc")]

mod common;

use common::rig::{Rig, Sent, TestDevice, announced, identity, read};
use common::{DEFAULT_CC, PIANO, daw};
use hapto_ci::profiles::drum_map::{self, Features, Sounds};
use hapto_ci::{
    Address, Body, Categories, Config, Device, Discovery, Message, Muid, Offer, ProfileChange,
    ProfileId, Responder, level, nak,
};

/// The channel that the drum map is on, unless a test says otherwise.
const DRUMS: Address = Address::Channel(9);

/// Returns the details of a kit with a sound on each of `notes`.
fn kit(notes: &[u8]) -> Vec<u8> {
    let sounds = notes
        .iter()
        .fold(Sounds::NONE, |sounds, &note| sounds.with(note));
    let details = drum_map::Details {
        features: Features::NONE,
        sounds,
    };
    details.to_bytes().to_vec()
}

/// Returns a drum machine with the drum map on at channel 10 and a kick
/// alone.
fn drum_machine() -> TestDevice {
    TestDevice {
        offers: vec![Offer::channel(drum_map::ID, 0, 9, true)],
        drums: vec![(0, DRUMS, kit(&[36]))],
        ..TestDevice::default()
    }
}

/// Returns the MUID of another initiator.
fn initiator(number: u32) -> Muid {
    Muid::new(0x100 + number).expect("28 bits")
}

/// Returns a Discovery from `from`, which announces `theirs`.
fn discovery(from: Muid, theirs: Discovery) -> Message<'static> {
    let body = Body::Discovery(theirs);
    Message::new(0, Address::FunctionBlock, from, Muid::BROADCAST, body)
}

/// Returns a Reply to Discovery from `from` to the rig's responder, which
/// announces `theirs`.
fn discovery_reply(rig: &Rig, from: Muid, theirs: Discovery) -> Message<'static> {
    let body = Body::DiscoveryReply {
        device: theirs,
        function_block: None,
    };
    Message::new(0, Address::FunctionBlock, from, rig.responder.muid(), body)
}

/// Returns the initiators that get the details of another kit, which the
/// drum machine changes to `note` alone.
fn told(rig: &mut Rig, note: u8) -> Vec<Muid> {
    rig.device.drums[0].2 = kit(&[note]);
    let sent = rig.tick();
    destinations(rig, &sent)
}

/// Returns the Sub-ID#2 of each message in `sent`.
fn kinds(sent: &Sent) -> Vec<u8> {
    let messages = read(sent);
    messages.iter().map(|sent| sent.body.sub_id()).collect()
}

/// Returns a rig whose initiator has sent its Discovery, after the tick that
/// read the details first.
fn heard(device: TestDevice) -> Rig {
    let mut rig = Rig::new(device);
    rig.send(discovery(daw(), announced(4096, 0)));
    assert!(rig.tick().is_empty(), "the first read sends nothing");
    rig
}

/// Returns the group, address, destination and data of each drum map's
/// details in `sent`, which holds nothing else.
fn details(rig: &Rig, sent: &Sent) -> Vec<(u8, Address, Muid, Vec<u8>)> {
    read(sent)
        .iter()
        .map(|message| {
            assert_eq!(message.source, rig.responder.muid());
            match message.body {
                Body::DetailsReply {
                    profile,
                    target: drum_map::DETAILS,
                    data,
                } if profile.same_profile(drum_map::ID) => (
                    message.group,
                    message.address,
                    message.destination,
                    data.to_vec(),
                ),
                other => panic!("not a drum map's details: {other:?}"),
            }
        })
        .collect()
}

/// Returns the destinations of the details in `sent`.
fn destinations(rig: &Rig, sent: &Sent) -> Vec<Muid> {
    details(rig, sent)
        .into_iter()
        .map(|(.., to, _)| to)
        .collect()
}

#[test]
fn a_drum_map_s_changed_details_go_once_to_each_initiator_that_announced_profiles() {
    let mut rig = heard(drum_machine());
    rig.send(discovery(initiator(1), announced(512, 0)));
    // One without Profile Configuration, and one of MIDI-CI version 1.1, which
    // has no Profile Details.
    let properties = Discovery {
        categories: Categories::PROPERTY_EXCHANGE,
        ..announced(4096, 0)
    };
    rig.send(discovery(initiator(2), properties));
    rig.send(Message {
        version: 0x01,
        ..discovery(initiator(3), announced(4096, 0))
    });
    assert!(rig.tick().is_empty());
    let louder = kit(&[36, 38, 42]);
    rig.device.drums[0].2 = louder.clone();
    let sent = rig.tick();
    assert_eq!(
        details(&rig, &sent),
        [
            (0, DRUMS, daw(), louder.clone()),
            (0, DRUMS, initiator(1), louder),
        ]
    );
    // 33 bytes with the `F0` and the `F7`.
    assert_eq!(sent[0].1.len(), 31);
    assert!(rig.tick().is_empty(), "sent once");
}

#[test]
fn an_initiator_that_only_replied_to_the_responder_s_discovery_gets_the_details() {
    let mut rig = Rig::new(drum_machine());
    rig.responder.announce(&mut |_, _: &[u8]| {});
    let quiet = Discovery {
        categories: Categories::NONE,
        ..announced(512, 0)
    };
    for (from, theirs) in [(daw(), announced(512, 0)), (initiator(1), quiet)] {
        let reply = discovery_reply(&rig, from, theirs);
        assert!(rig.send(reply).is_empty());
    }
    assert!(rig.tick().is_empty());
    rig.device.drums[0].2 = kit(&[38]);
    let sent = rig.tick();
    assert_eq!(destinations(&rig, &sent), [daw()]);
    // The same Reply to Discovery for another device says nothing to this
    // one.
    let elsewhere = Message {
        destination: initiator(9),
        ..discovery_reply(&rig, initiator(2), announced(512, 0))
    };
    rig.send(elsewhere);
    rig.device.drums[0].2 = kit(&[40]);
    let sent = rig.tick();
    assert_eq!(destinations(&rig, &sent), [daw()]);
}

#[test]
fn a_reply_to_discovery_counts_from_midi_ci_1_2_on_and_on_any_group() {
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.groups = 2;
    let mut rig = Rig::with(config, drum_machine());
    for (number, version, group) in [(1, 0x01, 0), (2, 0x02, 0), (3, 0x03, 0), (4, 0x02, 1)] {
        let reply = Message {
            version,
            group,
            ..discovery_reply(&rig, initiator(number), announced(512, 0))
        };
        assert!(rig.send(reply).is_empty());
    }
    assert!(rig.tick().is_empty());
    let expected = [initiator(2), initiator(3), initiator(4)];
    assert_eq!(told(&mut rig, 38), expected);
}

#[test]
fn the_last_announcement_of_an_initiator_counts() {
    let quiet = Discovery {
        categories: Categories::NONE,
        ..announced(512, 0)
    };
    let mut rig = heard(drum_machine());
    let first = discovery_reply(&rig, initiator(1), quiet);
    rig.send(first);
    assert_eq!(told(&mut rig, 38), [daw()]);
    let second = discovery_reply(&rig, initiator(1), announced(512, 0));
    rig.send(second);
    assert_eq!(told(&mut rig, 40), [daw(), initiator(1)]);
    let third = discovery_reply(&rig, initiator(1), quiet);
    rig.send(third);
    assert_eq!(told(&mut rig, 41), [daw()]);
    rig.send(discovery(initiator(1), announced(512, 0)));
    assert_eq!(told(&mut rig, 42), [daw(), initiator(1)]);
    rig.send(discovery(daw(), quiet));
    assert_eq!(told(&mut rig, 43), [initiator(1)]);
}

#[test]
fn a_muid_that_midi_ci_reserves_gets_no_details() {
    let reserved = Muid::new(Muid::BROADCAST.value() - 1).expect("28 bits");
    assert!(reserved.is_reserved());
    let mut rig = heard(drum_machine());
    let reply = discovery_reply(&rig, reserved, announced(512, 0));
    rig.send(reply);
    assert_eq!(told(&mut rig, 38), [daw()]);
    rig.send(discovery(reserved, announced(512, 0)));
    assert_eq!(told(&mut rig, 40), [daw()]);
}

#[test]
fn a_reply_to_discovery_for_every_device_or_from_the_responder_s_muid_is_ignored() {
    let mut rig = heard(drum_machine());
    let to_all = Message {
        destination: Muid::BROADCAST,
        ..discovery_reply(&rig, initiator(1), announced(512, 0))
    };
    rig.send(to_all);
    let mine = rig.responder.muid();
    let echo = discovery_reply(&rig, mine, announced(512, 0));
    rig.send(echo);
    assert_eq!(told(&mut rig, 38), [daw()]);
}

#[test]
fn an_initiator_whose_muid_was_invalidated_gets_no_details() {
    let mut rig = heard(drum_machine());
    rig.send(discovery(initiator(1), announced(512, 0)));
    let reply = discovery_reply(&rig, initiator(2), announced(512, 0));
    rig.send(reply);
    let invalidate = |target: Muid| Message {
        source: initiator(3),
        body: Body::InvalidateMuid { target },
        ..discovery(daw(), announced(512, 0))
    };
    rig.send(invalidate(daw()));
    assert_eq!(told(&mut rig, 38), [initiator(1), initiator(2)]);
    rig.send(invalidate(initiator(2)));
    assert_eq!(told(&mut rig, 40), [initiator(1)]);
}

#[test]
fn a_new_muid_of_the_responder_s_is_none_of_an_initiator_that_only_replied() {
    let renewed = |known: &[Muid]| {
        let mut rig = Rig::new(drum_machine());
        for &from in known {
            let reply = discovery_reply(&rig, from, announced(512, 0));
            rig.send(reply);
        }
        rig.tick();
        rig.responder.invalidate(&mut |_, _: &[u8]| {});
        assert_eq!(told(&mut rig, 38), known, "still known");
        rig.responder.muid()
    };
    // The responders take their new MUIDs from the same bits.
    let next = renewed(&[]);
    assert_eq!(renewed(&[daw()]), next);
    assert_ne!(renewed(&[next]), next);
}

#[test]
fn after_the_responder_takes_a_new_muid_the_details_come_from_it() {
    let mut rig = heard(drum_machine());
    let mine = rig.responder.muid();
    // Another device sends a Discovery from the responder's MUID.
    let theirs = Discovery {
        identity: hapto_ci::Identity::default(),
        ..announced(512, 0)
    };
    rig.send(discovery(mine, theirs));
    assert_ne!(rig.responder.muid(), mine);
    rig.device.drums[0].2 = kit(&[38]);
    let sent = rig.tick();
    // `details` checks that they come from the new MUID.
    assert_eq!(destinations(&rig, &sent), [daw()]);
}

#[test]
fn each_channel_s_details_are_followed_on_their_own() {
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.first_group = 3;
    config.groups = 2;
    let mut rig = Rig::with(
        config,
        TestDevice {
            // The same channel on two groups, another channel, and the
            // function block, whose offer names no group.
            offers: vec![
                Offer::channel(drum_map::ID, 3, 9, true),
                Offer::channel(drum_map::ID, 4, 9, true),
                Offer::channel(drum_map::ID, 4, 10, false),
                Offer::function_block(drum_map::ID, true),
            ],
            drums: vec![
                (3, DRUMS, kit(&[36])),
                (4, DRUMS, kit(&[36])),
                (4, Address::Channel(10), kit(&[36])),
                (0, Address::FunctionBlock, kit(&[36])),
            ],
            ..TestDevice::default()
        },
    );
    rig.send(Message {
        group: 3,
        ..discovery(daw(), announced(4096, 0))
    });
    assert!(rig.tick().is_empty());
    for (index, group) in [3, 4, 4, 3].into_iter().enumerate() {
        let address = rig.device.drums[index].1;
        rig.device.drums[index].2 = kit(&[38]);
        let sent = rig.tick();
        let expected = (group, address, daw(), kit(&[38]));
        assert_eq!(details(&rig, &sent), [expected]);
    }
    assert!(rig.tick().is_empty());
}

#[test]
fn details_that_come_are_sent_and_details_that_go_are_not() {
    let kick = drum_machine().drums;
    let mut rig = heard(TestDevice {
        drums: Vec::new(),
        ..drum_machine()
    });
    assert!(rig.tick().is_empty());
    rig.device.drums = kick.clone();
    let sent = rig.tick();
    assert_eq!(destinations(&rig, &sent), [daw()]);
    rig.device.drums.clear();
    assert!(rig.tick().is_empty());
    // An initiator that asked meanwhile got a NAK, so the same details are
    // sent again.
    rig.device.drums = kick;
    let sent = rig.tick();
    assert_eq!(destinations(&rig, &sent), [daw()]);
}

#[test]
fn an_offer_that_comes_sends_its_details_after_its_report_and_is_followed_while_off() {
    let mut rig = heard(drum_machine());
    // A program without drums, and then one with another kit.
    let offer = rig.device.offers.remove(0);
    assert_eq!(kinds(&rig.tick()), [0x25], "a Profile Disabled Report");
    rig.device.drums[0].2 = kit(&[38]);
    rig.device.offers.push(offer);
    assert_eq!(kinds(&rig.tick()), [0x24, 0x29], "enabled, then the kit");
    // An offer that comes off sends no report before a Profile Inquiry, so
    // its details are all that an initiator hears.
    rig.device.offers.clear();
    assert_eq!(kinds(&rig.tick()), [0x25]);
    rig.device.offers.push(Offer { on: false, ..offer });
    assert_eq!(kinds(&rig.tick()), [0x29], "the same kit again");
    assert!(rig.tick().is_empty());
    rig.device.offers[0].on = true;
    assert_eq!(kinds(&rig.tick()), [0x24]);
    // The profile turns off as its details change.
    rig.device.offers[0].on = false;
    rig.device.drums[0].2 = kit(&[40]);
    assert_eq!(kinds(&rig.tick()), [0x25, 0x29], "the report first");
    rig.device.drums[0].2 = kit(&[41]);
    assert_eq!(kinds(&rig.tick()), [0x29]);
}

#[test]
fn details_that_change_with_the_offer_s_level_are_sent_with_the_new_level() {
    let mut rig = heard(drum_machine());
    // A kit short of the profile's minimum requirements.
    let partial = drum_map::ID.with_level(level::PARTIAL);
    rig.device.offers[0].profile = partial;
    rig.device.drums[0].2 = kit(&[38]);
    let sent = rig.tick();
    let named: Vec<ProfileId> = read(&sent)
        .iter()
        .filter_map(|message| match message.body {
            Body::DetailsReply { profile, .. } => Some(profile),
            _ => None,
        })
        .collect();
    assert_eq!(named, [partial]);
    // Another level with the same kit sends nothing.
    rig.device.offers[0].profile = drum_map::ID;
    assert!(!kinds(&rig.tick()).contains(&0x29));
    rig.device.offers[0].profile = partial;
    assert!(!kinds(&rig.tick()).contains(&0x29));
    // Of two levels at one place, an inquiry finds the first, so the second
    // is never read.
    rig.device
        .offers
        .push(Offer::channel(drum_map::ID, 0, 9, false));
    rig.tick();
    rig.device.detail_reads.set(0);
    assert!(rig.tick().is_empty());
    assert_eq!(rig.device.detail_reads.get(), 1);
}

#[test]
fn no_tick_reads_details_without_an_initiator_that_gets_them_or_a_drum_map() {
    let mut rig = Rig::new(drum_machine());
    let quiet = Discovery {
        categories: Categories::NONE,
        ..announced(512, 0)
    };
    rig.send(discovery(initiator(1), quiet));
    rig.tick();
    rig.device.drums[0].2 = kit(&[38]);
    rig.tick();
    assert_eq!(rig.device.detail_reads.get(), 0);
    rig.send(discovery(daw(), announced(512, 0)));
    assert!(rig.tick().is_empty(), "the first read");
    assert_eq!(rig.device.detail_reads.get(), 1);
    // The last such initiator leaves, and the next one starts from its own
    // first read.
    let invalidate = Message {
        body: Body::InvalidateMuid { target: daw() },
        ..discovery(daw(), announced(512, 0))
    };
    rig.send(invalidate);
    rig.device.drums[0].2 = kit(&[40]);
    assert!(rig.tick().is_empty());
    rig.send(discovery(initiator(2), announced(512, 0)));
    assert!(rig.tick().is_empty());
    assert_eq!(rig.device.detail_reads.get(), 2);

    // A piano has details of its own at the same target, which its profile
    // doesn't define as a notification.
    let mut piano = heard(TestDevice {
        offers: vec![
            Offer::channel(PIANO, 0, 9, true),
            Offer::channel(DEFAULT_CC, 0, 9, true),
        ],
        ..drum_machine()
    });
    piano.device.drums[0].2 = kit(&[38]);
    assert!(piano.tick().is_empty());
    assert_eq!(piano.device.detail_reads.get(), 0);
}

#[test]
fn an_initiator_that_takes_no_sysex_as_large_gets_neither_the_details_nor_a_nak() {
    let mut rig = Rig::new(drum_machine());
    // The one that takes the least comes first.
    rig.send(discovery(initiator(1), announced(128, 0)));
    rig.send(discovery(daw(), announced(4096, 0)));
    assert!(rig.tick().is_empty());
    // A Reply to Profile Details Inquiry is 23 bytes and its data, with the
    // `F0` and the `F7`.
    rig.device.drums[0].2 = vec![0x11; 105];
    let sent = rig.tick();
    assert_eq!(destinations(&rig, &sent), [initiator(1), daw()]);
    rig.device.drums[0].2 = vec![0x11; 106];
    let sent = rig.tick();
    assert_eq!(destinations(&rig, &sent), [daw()]);
    // A byte with its top bit set can't be written.
    rig.device.drums[0].2 = vec![0x80];
    assert!(rig.tick().is_empty());
}

#[test]
fn an_inquiry_that_finds_a_change_gets_the_details_as_a_notification_and_a_reply() {
    let mut rig = heard(drum_machine());
    rig.device.drums[0].2 = kit(&[38]);
    let inquiry = Body::DetailsInquiry {
        profile: drum_map::ID,
        target: drum_map::DETAILS,
    };
    let sent = rig.send(rig.to_responder(DRUMS, inquiry));
    assert_eq!(destinations(&rig, &sent), [daw(), daw()]);
    assert_eq!(sent[0], sent[1]);
    assert!(rig.tick().is_empty());
}

#[cfg(feature = "pe")]
#[test]
fn a_get_that_finds_a_change_sends_the_details_before_its_reply() {
    use common::pe::{Link, pe_rig};

    let mut link = Link::new(pe_rig(drum_machine()), 4096);
    link.tick();
    link.rig.device.drums[0].2 = kit(&[38]);
    link.get("ResourceList");
    assert_eq!(kinds(&link.from_responder), [0x29, 0x35]);
    assert!(link.tick().is_empty());
}

/// A device that writes its last kit's details while it has none.
struct Unloaded {
    loaded: bool,
}

impl Device for Unloaded {
    fn offers(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(drum_map::ID, 0, 9, true));
    }

    fn set_profile(&mut self, _: &ProfileChange) {}

    fn details(&self, _: &Offer, _: u8, reply: &mut Vec<u8>) -> bool {
        reply.extend(kit(&[36]));
        self.loaded
    }
}

#[test]
fn what_a_device_writes_without_having_the_details_is_not_sent() {
    let mut responder = Responder::new(Config::new(identity()), 1).expect("a configuration");
    let mut bytes = Vec::new();
    let asked = discovery(daw(), announced(512, 0));
    asked.write(&mut bytes).expect("a Discovery");
    let mut device = Unloaded { loaded: true };
    responder.receive(0, &bytes, &mut device, &mut |_, _: &[u8]| {});
    // The first tick keeps the details, the second finds them gone, and the
    // last finds them back.
    let mut sent = [0; 4];
    for (count, loaded) in sent.iter_mut().zip([true, false, false, true]) {
        device.loaded = loaded;
        responder.tick(&device, &mut |_, _: &[u8]| *count += 1);
    }
    assert_eq!(sent, [0, 0, 0, 1]);
}

#[test]
fn a_reply_to_discovery_says_how_large_a_sysex_its_sender_takes() {
    let mut rig = Rig::new(TestDevice {
        details: Some(vec![0x11; 600]),
        ..TestDevice::piano()
    });
    let inquiry = Body::DetailsInquiry {
        profile: PIANO,
        target: 0x40,
    };
    let refused = |sent: &Sent| match read(sent)[0].body {
        Body::DetailsReply { .. } => false,
        Body::Nak(refusal) => {
            assert_eq!((refusal.original, refusal.status), (0x28, nak::NAK));
            true
        }
        other => panic!("neither a reply nor a NAK: {other:?}"),
    };
    // 512 bytes are assumed of an initiator that hasn't said.
    assert!(refused(
        &rig.send(rig.to_responder(Address::Channel(0), inquiry))
    ));
    rig.send(discovery_reply(&rig, daw(), announced(4096, 0)));
    assert!(!refused(
        &rig.send(rig.to_responder(Address::Channel(0), inquiry))
    ));
    // What the initiator's Discovery announces counts, whatever a second
    // device with its MUID replies.
    rig.send(discovery(daw(), announced(4096, 0)));
    rig.send(discovery_reply(&rig, daw(), announced(128, 0)));
    assert!(!refused(
        &rig.send(rig.to_responder(Address::Channel(0), inquiry))
    ));
}

#[test]
fn the_replies_to_its_discovery_push_no_initiator_out_that_sent_one() {
    let mut rig = heard(drum_machine());
    let mut next = rig.device.drums[0].2.clone();
    // Changes the kit, and returns the initiators that get the details.
    let mut told_again = |rig: &mut Rig| {
        next[1] ^= 1;
        rig.device.drums[0].2.clone_from(&next);
        let sent = rig.tick();
        destinations(rig, &sent)
    };
    // 32 devices reply, and the one that replied first gives up its place.
    for number in 1..=32 {
        let reply = discovery_reply(&rig, initiator(number), announced(512, 0));
        rig.send(reply);
    }
    let expected: Vec<Muid> = std::iter::once(daw())
        .chain((2..=32).map(initiator))
        .collect();
    assert_eq!(told_again(&mut rig), expected);
    // 31 more initiators send a Discovery, the first of which had replied,
    // and take the places of those that only replied.
    for number in 32..=62 {
        rig.send(discovery(initiator(number), announced(512, 0)));
    }
    let expected: Vec<Muid> = std::iter::once(daw())
        .chain((32..=62).map(initiator))
        .collect();
    assert_eq!(told_again(&mut rig), expected);
    // With every place taken by one that sent a Discovery, a reply takes
    // none, and another Discovery takes that of the first.
    rig.send(discovery_reply(&rig, initiator(70), announced(512, 0)));
    assert_eq!(told_again(&mut rig), expected);
    rig.send(discovery(initiator(71), announced(512, 0)));
    let expected: Vec<Muid> = (32..=62).chain([71]).map(initiator).collect();
    assert_eq!(told_again(&mut rig), expected);
}
