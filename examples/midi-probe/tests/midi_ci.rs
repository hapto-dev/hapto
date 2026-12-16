//! The probe's MIDI-CI through the C interface, as a host that passes SysEx
//! drives it:
//! - It passes every check of hapto-ci's conformance suite.
//! - An initiator finds it under its manifest's identity, lists its profile
//!   and turns it off and on.
//! - The MIDI-CI that the engine replies to never reaches the probe's
//!   processor, which sends the rest of its MIDI back out.

use hapto_example_midi_probe::MidiProbe;
use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};
use hapto_host::ci::conformance::{self, Outcome, Port};
use hapto_host::ci::{
    Address, Body, Categories, Discovery, Identity, Initiator, Message, ProfileId,
};
use hapto_host::layout::Width;
use hapto_ump::{Event, SysEx7, SysExJoin};

const FRAMES: usize = 64;

const ORCHESTRAL: ProfileId = ProfileId::standard(0x21, 0x01, 0x01, 0x01);

/// The probe through the C interface's test host, as a MIDI-CI port.
struct Probe {
    host: TestHost<MidiProbe>,
    join: SysExJoin,
}

impl Probe {
    fn running() -> Probe {
        let host = TestHost::<MidiProbe>::new();
        assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
        Probe {
            host,
            join: SysExJoin::with_room(8192),
        }
    }

    /// Plays one block with `midi_in` and returns what came back out.
    fn play(&self, midi_in: &[HaptoPacket]) -> Vec<HaptoPacket> {
        let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
        let mut out = [HaptoPacket::NONE; 512];
        let midi = MidiBlock {
            midi_in,
            midi_out: &mut out,
            midi_1_out: false,
            midi_in_dropped: 0,
        };
        let (_, sent) =
            self.host
                .process_with_midi(&mut [&mut left[..], &mut right[..]], FRAMES, midi);
        out[..sent].to_vec()
    }
}

impl Port for Probe {
    /// Sends the SysEx in one block, ticks, and adds what the next block
    /// sends back to `replies`.
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        let mut packets = Vec::new();
        SysEx7::packets(group, sysex, |words| {
            packets.push(HaptoPacket { frame: 0, words });
        });
        let echoed = self.play(&packets);
        assert!(
            echoed.is_empty(),
            "the processor sends none of the MIDI-CI back out"
        );
        self.host.idle();
        for packet in self.play(&[]) {
            let joined = self.join.push(&Event::new(0, packet.words));
            if let Some(message) = joined.whole {
                replies.push((message.group, message.data().to_vec()));
            }
        }
    }
}

#[test]
fn the_probe_passes_every_check_of_the_conformance_suite() {
    let mut probe = Probe::running();
    let results = conformance::run(&mut probe, 0, 0x00C0_FFEE);
    assert!(
        results
            .checks
            .iter()
            .all(|check| check.outcome == Outcome::Passed),
        "{results}"
    );
    assert_eq!(probe.host.faults(), 0);
}

/// SysEx with their groups.
type Sent = Vec<(u8, Vec<u8>)>;

/// Sends `body` from the initiator to the probe it found, at `address`, and
/// returns what came back.
fn send(probe: &mut Probe, initiator: &mut Initiator, address: Address, body: Body<'_>) -> Sent {
    let to = initiator.discovered()[0].muid;
    let mut sent: Sent = Vec::new();
    initiator
        .send(0, address, to, body, &mut |group, bytes: &[u8]| {
            sent.push((group, bytes.to_vec()));
        })
        .expect("a message");
    let mut replies = Vec::new();
    for (group, bytes) in sent {
        probe.exchange(group, &bytes, &mut replies);
    }
    replies
}

/// Returns the enabled and the disabled profiles that a Reply to Profile
/// Inquiry lists.
fn listed(replies: &Sent) -> (Vec<ProfileId>, Vec<ProfileId>) {
    let reply = Message::read(replies[0].0, &replies[0].1).expect("a reply");
    let Body::ProfileReply { enabled, disabled } = reply.body else {
        panic!("not a Reply to Profile Inquiry: {reply:?}");
    };
    (enabled.iter().collect(), disabled.iter().collect())
}

#[test]
fn an_initiator_finds_the_probe_and_turns_its_profile_off_and_on() {
    let mut probe = Probe::running();
    let me = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    let mut initiator = Initiator::new(me, 0x0005_EED5).expect("a valid Discovery");
    let mut sent: Sent = Vec::new();
    initiator.discovery(0, &mut |group, bytes: &[u8]| {
        sent.push((group, bytes.to_vec()))
    });
    let mut replies = Vec::new();
    probe.exchange(sent[0].0, &sent[0].1, &mut replies);
    for (group, bytes) in &replies {
        initiator.receive(*group, bytes, &mut |_, _: &[u8]| {});
    }
    let found = initiator.discovered()[0];
    let version: Vec<u8> = env!("CARGO_PKG_VERSION")
        .split('.')
        .map(|part| part.parse().expect("a number"))
        .collect();
    assert_eq!(
        found.device.identity,
        Identity {
            manufacturer: [0x7D, 0, 0],
            family: 0x48,
            model: 1,
            revision: [version[0], version[1], version[2], 0],
        }
    );
    assert_eq!(
        found.device.categories,
        Categories::PROFILES | Categories::PROPERTY_EXCHANGE
    );

    let inquiry = send(
        &mut probe,
        &mut initiator,
        Address::Channel(0),
        Body::ProfileInquiry,
    );
    assert_eq!(listed(&inquiry), (vec![ORCHESTRAL], vec![]));
    let off = Body::SetProfileOff {
        profile: ORCHESTRAL,
    };
    let report = send(&mut probe, &mut initiator, Address::Channel(0), off);
    let report = Message::read(report[0].0, &report[0].1).expect("a report");
    assert_eq!(
        report.body,
        Body::ProfileDisabled {
            profile: ORCHESTRAL,
            channels: 1,
        }
    );
    let inquiry = send(
        &mut probe,
        &mut initiator,
        Address::Channel(0),
        Body::ProfileInquiry,
    );
    assert_eq!(listed(&inquiry), (vec![], vec![ORCHESTRAL]));

    let on = Body::SetProfileOn {
        profile: ORCHESTRAL,
        channels: 1,
    };
    let report = send(&mut probe, &mut initiator, Address::Channel(0), on);
    let report = Message::read(report[0].0, &report[0].1).expect("a report");
    assert_eq!(
        report.body,
        Body::ProfileEnabled {
            profile: ORCHESTRAL,
            channels: 1,
        }
    );
    let inquiry = send(
        &mut probe,
        &mut initiator,
        Address::Channel(0),
        Body::ProfileInquiry,
    );
    assert_eq!(listed(&inquiry), (vec![ORCHESTRAL], vec![]));
    assert_eq!(probe.host.faults(), 0);
}
