//! The probe's MIDI-CI through the C interface, as a host that passes SysEx
//! drives it:
//! - It passes every check of hapto-ci's conformance suite, its controller
//!   lists' included, but for those of `ProgramList`, which the suite skips
//!   because the probe lists no program, and the maps' check, because none
//!   of its controllers has labels.
//! - An initiator finds it under its manifest's identity, lists its profile
//!   and turns it off and on.
//! - The MIDI-CI that the engine replies to never reaches the probe's
//!   processor, which sends the rest of its MIDI back out.
//! - A MIDI Message Report holds the control changes that it read and the
//!   notes held, each note-on as it came, with a note-off after it. It
//!   holds no bank select, which the program change carries, and only the
//!   current mode of the mode messages.
//! - A report of one channel, or of the notes alone, fits beside more
//!   control changes on the other channels than the replies' room holds.

use hapto_example_midi_probe::MidiProbe;
use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};
use hapto_host::ci::conformance::{self, Outcome, Port};
use hapto_host::ci::{
    Address, Body, Categories, Discovery, Identity, Initiator, Message, Muid, ProfileId,
    ReportKinds, report,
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
        // Room for the plugin's own MIDI and MIDI-CI's replies beside it,
        // as the C interface asks of a caller that sets `HAPTO_MIDI_CI`.
        let mut out = vec![HaptoPacket::NONE; 4096];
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
    /// Sends the SysEx in one block, ticks, and adds what the blocks after
    /// it send back to `replies`, ticking between them, until one sends
    /// nothing, since a reply of several chunks can pass one block's room.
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
        for _ in 0..64 {
            let sent = self.play(&[]);
            if sent.is_empty() {
                break;
            }
            for packet in sent {
                let joined = self.join.push(&Event::new(0, packet.words));
                if let Some(message) = joined.whole {
                    replies.push((message.group, message.data().to_vec()));
                }
            }
            self.host.idle();
        }
    }
}

#[test]
fn the_probe_passes_every_check_of_the_conformance_suite() {
    let mut probe = Probe::running();
    let results = conformance::run(&mut probe, 0, 0x00C0_FFEE);
    // The probe lists no program, and none of its controllers, the two
    // control changes that it names and the per-note modulation that it
    // declares, has labels to map.
    let no_programs = Outcome::Skipped("the device doesn't serve ProgramList".into());
    let no_maps = Outcome::Skipped("no controller names a ctrlMapId".into());
    assert!(
        results.checks.iter().all(|check| match &check.outcome {
            Outcome::Passed => true,
            outcome => {
                (check.rule.contains("ProgramList") && *outcome == no_programs)
                    || (check.rule.starts_with("Each ctrlMapId") && *outcome == no_maps)
            }
        }),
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
        Categories::PROFILES | Categories::PROPERTY_EXCHANGE | Categories::PROCESS_INQUIRY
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

/// Returns an initiator that discovered `probe`, and the probe's MUID.
fn found(probe: &Probe) -> (Initiator, Muid) {
    let me = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    let mut initiator = Initiator::new(me, 0x0005_EED6).expect("a valid Discovery");
    let mut sent: Sent = Vec::new();
    initiator.discovery(0, &mut |group, bytes: &[u8]| {
        sent.push((group, bytes.to_vec()))
    });
    let mut out = probe.play(&packets(&sent[0].1));
    probe.host.idle();
    out.extend(probe.play(&[]));
    let mut join = SysExJoin::with_room(8192);
    for packet in &out {
        if let Some(message) = join.push(&Event::new(0, packet.words)).whole {
            initiator.receive(message.group, message.data(), &mut |_, _: &[u8]| {});
        }
    }
    let muid = initiator.discovered()[0].muid;
    (initiator, muid)
}

/// What the probe sent for a report: its MIDI 2.0 channel voice packets,
/// and the sub-ID of each MIDI-CI message.
struct Reported {
    voice: Vec<[u32; 4]>,
    ci: Vec<u8>,
}

/// Asks `probe` for a full report of `kinds` at `address`, and returns what
/// the block after the tick sent.
fn report_of(probe: &Probe, address: Address, kinds: ReportKinds) -> Reported {
    let (mut initiator, to) = found(probe);
    let mut inquiry = Vec::new();
    let body = Body::ReportInquiry {
        control: report::FULL,
        kinds,
    };
    initiator
        .send(0, address, to, body, &mut |_, bytes: &[u8]| {
            inquiry = bytes.to_vec();
        })
        .expect("an inquiry");
    probe.play(&packets(&inquiry));
    probe.host.idle();
    let out = probe.play(&[]);
    let mut join = SysExJoin::with_room(8192);
    let ci = out
        .iter()
        .filter_map(|packet| {
            let whole = join.push(&Event::new(0, packet.words)).whole;
            whole.and_then(|message| message.data().get(3).copied())
        })
        .collect();
    let voice = out
        .iter()
        .map(|packet| packet.words)
        .filter(|words| words[0] >> 28 == 0x4)
        .collect();
    Reported { voice, ci }
}

/// Returns `word` as a MIDI 1.0 channel voice packet on the first group.
fn midi_1(word: u32) -> HaptoPacket {
    HaptoPacket {
        frame: 0,
        words: [0x2000_0000 | word, 0, 0, 0],
    }
}

#[test]
fn a_report_holds_the_controllers_that_the_probe_read_and_its_notes_held() {
    let probe = Probe::running();
    // The modulation wheel on channel 2, and a note there.
    let played = [
        HaptoPacket {
            frame: 0,
            words: [0x40B1_0100, 0x8000_0000, 0, 0],
        },
        HaptoPacket {
            frame: 0,
            words: [0x4091_4500, 0xC000_0000, 0, 0],
        },
    ];
    probe.play(&played);
    let reported = report_of(&probe, Address::FunctionBlock, ReportKinds::ALL);
    assert_eq!(
        reported.voice,
        [
            [0x40B1_0100, 0x8000_0000, 0, 0],
            [0x4091_4500, 0xC000_0000, 0, 0],
            [0x4081_4500, 0x8000_0000, 0, 0],
        ]
    );
    assert_eq!(probe.host.faults(), 0);
}

#[test]
fn a_report_holds_no_bank_select_and_only_the_current_mode() {
    let probe = Probe::running();
    // Bank 2 and 5, program 10, then Mono On and Poly On, on channel 1.
    probe.play(&[0xB0_0002, 0xB0_2005, 0xC0_0900, 0xB0_7E01, 0xB0_7F00].map(midi_1));
    let reported = report_of(&probe, Address::FunctionBlock, ReportKinds::ALL);
    let controllers: Vec<u32> = reported
        .voice
        .iter()
        .filter(|words| words[0] >> 20 == 0x40B)
        .map(|words| words[0] >> 8 & 0x7F)
        .collect();
    assert_eq!(controllers, [127], "Poly On alone");
    assert_eq!(probe.host.faults(), 0);
}

#[test]
fn a_report_of_one_channel_or_of_the_notes_fits_beside_a_large_state() {
    let probe = Probe::running();
    // Seventy control changes on each of the 16 channels, more than the
    // replies' room holds in all.
    let all: Vec<HaptoPacket> = (0..16)
        .flat_map(|channel: u32| {
            (0..70).map(move |controller: u32| HaptoPacket {
                frame: 0,
                words: [
                    0x40B0_0000 | channel << 16 | controller << 8,
                    0x4000_0000,
                    0,
                    0,
                ],
            })
        })
        .collect();
    for chunk in all.chunks(256) {
        probe.play(chunk);
    }
    // Of channel 1's seventy, all but bank select (0 and 32) and data
    // entry (6 and 38).
    let one = report_of(&probe, Address::Channel(0), ReportKinds::ALL);
    assert_eq!(one.voice.len(), 66);
    assert_eq!(one.ci, [0x43, 0x44], "a beginning and an end");
    let notes = report_of(&probe, Address::FunctionBlock, ReportKinds::NOTES);
    assert!(notes.voice.is_empty(), "no note held");
    assert_eq!(notes.ci, [0x43, 0x44], "a beginning and an end");
    assert_eq!(probe.host.faults(), 0);
}

/// Returns `sysex` as packets on the first group, at frame 0.
fn packets(sysex: &[u8]) -> Vec<HaptoPacket> {
    let mut packets = Vec::new();
    SysEx7::packets(0, sysex, |words| {
        packets.push(HaptoPacket { frame: 0, words });
    });
    packets
}
