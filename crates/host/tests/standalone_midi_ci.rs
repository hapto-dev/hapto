//! MIDI-CI through the standalone exporter, for an app with several MIDI
//! ports:
//! - Each reply goes to the port that its inquiry came on. Two initiators on
//!   two ports each get their own, and so does one initiator that sends an
//!   inquiry on each of two ports.
//! - A message keeps the port of its first packet, in a block with frames
//!   and in one of no frames.
//! - A message to the broadcast MUID goes to every port: a report of a
//!   change that the plugin made itself, at the tick or ahead of a reply to
//!   one port, the report that follows one initiator's Set Profile On, and
//!   the Discovery that follows an Invalidate MUID for the plugin's MUID,
//!   whose replies get nothing, and the Discovery that the plugin sends
//!   once, after its first block that the app marks for MIDI-CI.
//! - A drum map's changed details, which no initiator asked for, go to each
//!   initiator's own port.
//! - The plugin's own MIDI comes after the replies, apart from them.
//! - A MIDI Message Report, its channel messages included, goes to the port
//!   that asked for it alone, ahead of the plugin's own MIDI.
//! - A block that the app doesn't mark for MIDI-CI gets no reply, even after
//!   a block that sent replies, and its processor receives MIDI-CI as any
//!   SysEx.
//! - A Set Profile On from one port reaches the processor at its frame,
//!   between the block's pieces, and the tick doesn't pass it again.

#![cfg(feature = "standalone")]

use std::cell::{Cell, RefCell};

use hapto_ci::profiles::drum_map::{self, Details, Features, Sounds};
use hapto_ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange, ProfileId,
    ReportKinds, report,
};
use hapto_host::layout::{StereoOut, Width};
use hapto_host::standalone::{Port, ReplyTo, Sent, Standalone, StandaloneAudio, StandaloneBlock};
use hapto_host::{
    AuCodes, Block, Category, Event, MidiReport, Parts, Plugin, PluginInfo, ProcessSetup,
    Processor, Status,
};
use hapto_ump::{SysEx7, SysExJoin};

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const FRAMES: usize = 32;

thread_local! {
    /// Set to have a [`Piano`] plugin turn its profile on in its next idle,
    /// on the test's own thread, which ticks the plugin.
    static TURN_ON: Cell<bool> = const { Cell::new(false) };
    /// Set to have a [`Piano`] plugin offer the drum map on channel 10 too, on,
    /// with a sound on this note alone.
    static DRUM: Cell<Option<u8>> = const { Cell::new(None) };
    /// What an [`Echo`] on the test's thread received, in order.
    static SEEN: RefCell<Vec<Seen>> = const { RefCell::new(Vec::new()) };
}

/// What an [`Echo`] received.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// A piece of this many frames.
    Piece(usize),
    /// The Piano Profile, on or off.
    Piano(bool),
}

/// Returns what the test's [`Echo`] received since the last call.
fn seen() -> Vec<Seen> {
    SEEN.with_borrow_mut(std::mem::take)
}

/// A piano with a MIDI-CI identity that offers the Piano Profile, off until
/// it turns it on itself, and whose processor sends back every SysEx that
/// it receives and a note in each block, and reports [`VOLUME`].
struct Piano {
    on: bool,
}

impl Plugin for Piano {
    const INFO: PluginInfo = PluginInfo {
        name: "Piano",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.routed-piano",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"Rpno",
            manufacturer: *b"Hapt",
        },
        category: Category::Instrument,
        features: &[],
        layouts: &[],
        midi_input: true,
        midi_output: true,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 2,
        revision: [0, 1, 0, 0],
    });
    const MIDI_REPORT: ReportKinds = ReportKinds::CONTROL_CHANGE;
    type Params = ();
    type Processor = Echo;

    fn new(_: (), _: Parts) -> Self {
        Piano { on: false }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Echo {
        Echo
    }

    fn idle(&mut self) {
        if TURN_ON.replace(false) {
            self.on = true;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
        if DRUM.get().is_some() {
            offers.push(Offer::channel(drum_map::ID, 0, 9, true));
        }
    }

    fn profile_details(&self, offer: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        let Some(note) = DRUM.get() else {
            return false;
        };
        if (offer.profile, target) != (drum_map::ID, drum_map::DETAILS) {
            return false;
        }
        reply.extend(drum(note).to_bytes());
        true
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.on = change.on;
    }
}

/// Returns the details of a drum map with a sound on `note` alone.
fn drum(note: u8) -> Details {
    Details {
        features: Features::NONE,
        sounds: Sounds::NONE.with(note),
    }
}

/// The note that an [`Echo`] sends in each block, at frame 5.
const NOTE: Event = Event::new(5, [0x4090_3C00, 0xFFFF_0000, 0, 0]);

/// The control change that an [`Echo`] reports, the volume of channel 1.
const VOLUME: Event = Event::new(0, [0x40B0_0700, 0x8000_0000, 0, 0]);

/// Sends back each SysEx packet that it receives, then [`NOTE`].
struct Echo;

impl Processor for Echo {
    type Layout = StereoOut;

    fn process(&mut self, block: Block<'_, StereoOut>) -> Status {
        SEEN.with_borrow_mut(|seen| seen.push(Seen::Piece(block.audio.frames())));
        let mut out = block.midi_out;
        for packet in block.midi.packets() {
            if packet.sysex7().is_some() {
                out.send_packet(packet);
            }
        }
        out.send_packet(NOTE);
        Status::Continue
    }

    fn report(&self, report: &mut MidiReport<'_>) {
        report.send_packet(VOLUME);
    }

    fn profile(&mut self, offer: &Offer) {
        SEEN.with_borrow_mut(|seen| seen.push(Seen::Piano(offer.on)));
    }
}

/// What a block sent: each reply message with where it goes, each run of
/// packets with where it goes, and the plugin's own MIDI.
#[derive(Debug, Default)]
struct Out {
    replies: Vec<(ReplyTo, Message<'static>)>,
    runs: Vec<(ReplyTo, Vec<Event>)>,
    own: Vec<Event>,
}

/// Returns the replies and own MIDI of `sent`, each reply read whole.
fn out(sent: Sent<'_>) -> Out {
    let mut replies = Vec::new();
    let mut runs = Vec::new();
    for (to, packets) in sent.replies() {
        runs.push((to, packets.to_vec()));
        let mut join = SysExJoin::with_room(4096);
        for packet in packets {
            assert_eq!(packet.offset, 0, "a reply at frame 0");
            if let Some(whole) = join.push(packet).whole {
                let bytes: &'static [u8] = whole.data().to_vec().leak();
                let message = Message::read(0, bytes).expect("a MIDI-CI message");
                replies.push((to, message));
            }
        }
    }
    Out {
        replies,
        runs,
        own: sent.own().to_vec(),
    }
}

/// Plays a block of `midi`, each packet from its port in `ports`, through
/// `audio`, marked for MIDI-CI if `midi_ci`, and returns what it sent.
fn play(audio: &mut StandaloneAudio<Piano>, midi: &[Event], ports: &[Port], midi_ci: bool) -> Out {
    let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
    let outputs = &mut [&mut left[..], &mut right[..]];
    let mut block = StandaloneBlock::new(&[], outputs).with_midi(FRAMES, midi);
    if midi_ci {
        block = block.with_midi_ci(ports);
    }
    let mut sent = Out::default();
    let played = audio.process_routed(block, |routed| sent = out(routed));
    assert!(played.is_some(), "the block played");
    sent
}

/// Returns an initiator's MUID, from 28 bits.
fn muid(bits: u32) -> Muid {
    Muid::new(bits).expect("28 bits")
}

/// Returns the packets of a Discovery from `from`, each at frame 0.
fn discovery(from: Muid) -> Vec<Event> {
    let initiator = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    packets(
        Address::FunctionBlock,
        from,
        Muid::BROADCAST,
        Body::Discovery(initiator),
    )
}

/// Returns the packets of a message with `body` from `from` to `to`, at
/// `address`, each at frame 0.
fn packets(address: Address, from: Muid, to: Muid, body: Body<'_>) -> Vec<Event> {
    let mut bytes = Vec::new();
    Message::new(0, address, from, to, body)
        .write(&mut bytes)
        .expect("a message");
    let mut packets = Vec::new();
    SysEx7::packets(0, &bytes, |words| packets.push(Event::new(0, words)));
    packets
}

/// Plays a block of `midi`, every packet from `port`, marked for MIDI-CI.
fn play_from(audio: &mut StandaloneAudio<Piano>, midi: &[Event], port: Port) -> Out {
    let ports = vec![port; midi.len()];
    play(audio, midi, &ports, true)
}

/// Discovers the plugin from `initiator` on `port`, and returns the
/// plugin's MUID.
fn discover(
    app: &Standalone<Piano>,
    audio: &mut StandaloneAudio<Piano>,
    initiator: Muid,
    port: Port,
) -> Muid {
    play_from(audio, &discovery(initiator), port);
    app.tick();
    let replied = play(audio, &[], &[], true);
    assert_eq!(destinations(&replied), [(initiator, ReplyTo::Port(port))]);
    replied.replies[0].1.source
}

/// Returns the app, activated, and its audio side, before any block.
fn unstarted() -> (Standalone<Piano>, StandaloneAudio<Piano>) {
    let app = Standalone::<Piano>::new();
    assert_eq!(app.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let audio = app.audio();
    (app, audio)
}

/// Plays a block marked for MIDI-CI, the tick after it, and the block that
/// sends the Discovery that the plugin sends when it starts. Checks that the
/// block sends that alone, to every port, and returns the MUID that it came
/// from.
fn start(app: &Standalone<Piano>, audio: &mut StandaloneAudio<Piano>) -> Muid {
    assert!(play(audio, &[], &[], true).replies.is_empty());
    app.tick();
    let sent = play(audio, &[], &[], true);
    let [(to, discovery)] = sent.replies.as_slice() else {
        panic!("the plugin's Discovery alone: {:?}", sent.replies);
    };
    assert_eq!(*to, ReplyTo::Every, "to every port");
    assert!(
        matches!(discovery.body, Body::Discovery(_)),
        "{discovery:?}"
    );
    assert_eq!(discovery.destination, Muid::BROADCAST);
    discovery.source
}

/// Returns the app, activated, and its audio side, after the blocks and the
/// tick that sent the Discovery that the plugin sends when it starts.
fn app() -> (Standalone<Piano>, StandaloneAudio<Piano>) {
    let (app, mut audio) = unstarted();
    start(&app, &mut audio);
    (app, audio)
}

/// Returns the destination MUID of each Reply to Discovery and where it
/// goes, in order.
fn destinations(out: &Out) -> Vec<(Muid, ReplyTo)> {
    out.replies
        .iter()
        .map(|(to, message)| {
            assert!(
                matches!(message.body, Body::DiscoveryReply { .. }),
                "{message:?}"
            );
            (message.destination, *to)
        })
        .collect()
}

#[test]
fn each_reply_goes_to_the_port_that_its_inquiry_came_on() {
    let (app, mut audio) = app();
    // Two initiators, the first on port 3 and the second on port 1, then the
    // first again on port 0, as one initiator that sends an inquiry on each
    // of two ports.
    let (first, second) = (muid(0x00A1_B2C3), muid(0x00D4_E5F6));
    let mut midi = discovery(first);
    let mut ports = vec![Port(3); midi.len()];
    for (from, port) in [(second, Port(1)), (first, Port(0))] {
        let inquiry = discovery(from);
        ports.extend(std::iter::repeat_n(port, inquiry.len()));
        midi.extend(inquiry);
    }
    let taken = play(&mut audio, &midi, &ports, true);
    assert_eq!(taken.own, [NOTE], "the processor received no MIDI-CI");
    assert!(taken.replies.is_empty(), "no reply before the tick");
    app.tick();
    let replied = play(&mut audio, &[], &[], true);
    assert_eq!(
        destinations(&replied),
        [
            (first, ReplyTo::Port(Port(3))),
            (second, ReplyTo::Port(Port(1))),
            (first, ReplyTo::Port(Port(0))),
        ]
    );
    assert_eq!(replied.own, [NOTE], "after the replies, apart from them");
    assert_eq!(app.faults(), 0);
}

#[test]
fn a_report_goes_to_the_port_that_asked_alone_ahead_of_the_plugin_s_own_midi() {
    let (app, mut audio) = app();
    let asking = muid(0x0034_5678);
    let piano = discover(&app, &mut audio, asking, Port(2));
    let body = Body::ReportInquiry {
        control: report::FULL,
        kinds: ReportKinds::ALL,
    };
    play_from(
        &mut audio,
        &packets(Address::FunctionBlock, asking, piano, body),
        Port(2),
    );
    app.tick();
    let reported = play(&mut audio, &[], &[], true);
    let [(to, run)] = reported.runs.as_slice() else {
        panic!("one run: {:?}", reported.runs);
    };
    assert_eq!(*to, ReplyTo::Port(Port(2)));
    // The beginning and the end, three packets each, around the volume.
    assert_eq!(run.len(), 7);
    assert_eq!(run[3], VOLUME);
    let bodies: Vec<u8> = reported
        .replies
        .iter()
        .map(|(_, message)| message.body.sub_id())
        .collect();
    assert_eq!(bodies, [0x43, 0x44]);
    assert_eq!(reported.own, [NOTE], "after the report, apart from it");
    assert_eq!(app.faults(), 0);
}

#[test]
fn a_message_keeps_the_port_of_its_first_packet() {
    let (app, mut audio) = app();
    let asking = muid(0x0012_3456);
    let midi = discovery(asking);
    // Only the first packet names its port, so the rest are on port 0.
    play(&mut audio, &midi, &[Port(2)], true);
    app.tick();
    let replied = play(&mut audio, &[], &[], true);
    assert_eq!(destinations(&replied), [(asking, ReplyTo::Port(Port(2)))]);
}

#[test]
fn a_report_of_the_plugins_own_change_goes_to_every_port() {
    let (app, mut audio) = app();
    // A block marked for MIDI-CI, then a tick that reads the offers once.
    play(&mut audio, &[], &[], true);
    app.tick();
    // The plugin turns its profile on in its idle, which the tick runs before
    // MIDI-CI's part.
    TURN_ON.set(true);
    app.tick();
    let reported = play(&mut audio, &[], &[], true);
    let [(to, report)] = reported.replies.as_slice() else {
        panic!("one report: {:?}", reported.replies);
    };
    assert_eq!(*to, ReplyTo::Every);
    assert_eq!(report.destination, Muid::BROADCAST);
    assert!(
        matches!(report.body, Body::ProfileEnabled { profile: PIANO, .. }),
        "{report:?}"
    );
}

#[test]
fn a_drum_map_s_changed_details_go_to_each_initiator_s_own_port() {
    DRUM.set(Some(36));
    let (app, mut audio) = app();
    let (first, second) = (muid(0x00A1_B2C3), muid(0x00D4_E5F6));
    discover(&app, &mut audio, first, Port(3));
    discover(&app, &mut audio, second, Port(1));
    DRUM.set(Some(38));
    app.tick();
    let sent = play(&mut audio, &[], &[], true);
    let expected = drum(38).to_bytes();
    let to: Vec<(Muid, ReplyTo)> = sent
        .replies
        .iter()
        .map(|(to, message)| {
            assert!(
                matches!(message.body, Body::DetailsReply { data, .. } if data == expected),
                "{message:?}"
            );
            (message.destination, *to)
        })
        .collect();
    let ports = [
        (first, ReplyTo::Port(Port(3))),
        (second, ReplyTo::Port(Port(1))),
    ];
    assert_eq!(to, ports);
    assert_eq!(app.faults(), 0);
}

#[test]
fn the_discovery_after_an_invalidate_muid_goes_to_every_port() {
    let (app, mut audio) = app();
    let asking = muid(0x0045_6789);
    let piano = discover(&app, &mut audio, asking, Port(2));
    let body = Body::InvalidateMuid { target: piano };
    play_from(
        &mut audio,
        &packets(Address::FunctionBlock, asking, Muid::BROADCAST, body),
        Port(2),
    );
    app.tick();
    let sent = play(&mut audio, &[], &[], true);
    let [(to, discovery)] = sent.replies.as_slice() else {
        panic!("one message: {:?}", sent.replies);
    };
    assert_eq!(*to, ReplyTo::Every, "not only to the port that asked");
    assert_eq!(discovery.destination, Muid::BROADCAST);
    assert_ne!(discovery.source, piano);
    assert!(
        matches!(discovery.body, Body::Discovery(_)),
        "{discovery:?}"
    );
    // A Reply to Discovery from an initiator on another port gets nothing.
    let reply = Body::DiscoveryReply {
        device: Discovery {
            identity: Identity::default(),
            categories: Categories::PROFILES,
            max_sysex: 4096,
            output_path: 0,
        },
        function_block: None,
    };
    let other = muid(0x0056_789A);
    play_from(
        &mut audio,
        &packets(Address::FunctionBlock, other, discovery.source, reply),
        Port(1),
    );
    app.tick();
    assert!(play(&mut audio, &[], &[], true).replies.is_empty());
    assert_eq!(app.faults(), 0);
}

#[test]
fn the_plugins_discovery_at_start_goes_to_every_port_after_its_first_block_marked_for_midi_ci() {
    let (app, mut audio) = unstarted();
    // Blocks that the app doesn't mark for MIDI-CI give it nowhere to go.
    for _ in 0..2 {
        assert!(play(&mut audio, &[], &[], false).replies.is_empty());
        app.tick();
    }
    // The start checks that the Discovery goes to every port.
    let announced = start(&app, &mut audio);
    // The plugin replies from the MUID that it announced, and announces it
    // no more.
    let piano = discover(&app, &mut audio, muid(0x0034_5678), Port(1));
    assert_eq!(piano, announced);
    app.tick();
    assert!(play(&mut audio, &[], &[], true).replies.is_empty());
    assert_eq!(app.faults(), 0);
}

#[test]
fn a_block_not_marked_for_midi_ci_gets_no_reply_and_its_processor_receives_midi_ci() {
    let (app, mut audio) = app();
    let midi = discovery(muid(0x00FE_DCBA));
    let echoed = play(&mut audio, &midi, &[], false);
    assert!(echoed.replies.is_empty());
    let mut expected = midi.clone();
    expected.push(NOTE);
    assert_eq!(
        echoed
            .own
            .iter()
            .map(|event| event.words)
            .collect::<Vec<_>>(),
        expected.iter().map(|event| event.words).collect::<Vec<_>>(),
        "the processor sends the Discovery back, then its note"
    );
    app.tick();
    let after = play(&mut audio, &[], &[], false);
    assert!(after.replies.is_empty(), "no reply");
    assert_eq!(after.own, [NOTE]);
}

#[test]
fn a_message_in_a_block_of_no_frames_keeps_its_port() {
    let (app, mut audio) = app();
    for (bits, port) in [(0x0012_0001, Port(3)), (0x0012_0002, Port(5))] {
        let initiator = muid(bits);
        let midi = discovery(initiator);
        let ports = vec![port; midi.len()];
        let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
        let outputs = &mut [&mut left[..], &mut right[..]];
        let block = StandaloneBlock::new(&[], outputs)
            .with_midi(0, &midi)
            .with_midi_ci(&ports);
        audio.process_routed(block, |_| {});
        // The next block with frames takes what the block of no frames kept.
        play(&mut audio, &[], &[], true);
        app.tick();
        let replied = play(&mut audio, &[], &[], true);
        assert_eq!(destinations(&replied), [(initiator, ReplyTo::Port(port))]);
    }
}

#[test]
fn a_block_not_marked_after_one_that_sent_replies_sends_only_the_plugins_own() {
    let (app, mut audio) = app();
    play_from(&mut audio, &discovery(muid(0x0013_0001)), Port(2));
    app.tick();
    let replied = play(&mut audio, &[], &[], true);
    assert_eq!(replied.replies.len(), 1);
    let after = play(&mut audio, &[], &[], false);
    assert!(after.replies.is_empty(), "{:?}", after.replies);
    assert_eq!(after.own, [NOTE]);
}

#[test]
fn a_report_of_the_plugins_own_change_ahead_of_a_reply_goes_to_every_port() {
    let (app, mut audio) = app();
    let initiator = muid(0x0011_2233);
    let plugin = discover(&app, &mut audio, initiator, Port(1));
    // The plugin turns its profile on in the tick that replies to a Profile
    // Inquiry, and the responder reports the change before it replies.
    TURN_ON.set(true);
    let inquiry = packets(
        Address::FunctionBlock,
        initiator,
        plugin,
        Body::ProfileInquiry,
    );
    play_from(&mut audio, &inquiry, Port(1));
    app.tick();
    let sent = play(&mut audio, &[], &[], true);
    let (to, report) = sent
        .replies
        .iter()
        .find(|(_, message)| matches!(message.body, Body::ProfileEnabled { .. }))
        .expect("a report of the change");
    assert_eq!(report.destination, Muid::BROADCAST);
    assert_eq!(*to, ReplyTo::Every);
    let reply = sent
        .replies
        .iter()
        .find(|(_, message)| matches!(message.body, Body::ProfileReply { .. }))
        .expect("the reply to the inquiry");
    assert_eq!(reply.0, ReplyTo::Port(Port(1)), "the reply to its port");
}

#[test]
fn the_report_of_one_initiators_set_profile_on_goes_to_every_port() {
    let (app, mut audio) = app();
    discover(&app, &mut audio, muid(0x0044_5566), Port(1));
    let second = muid(0x0044_7788);
    let plugin = discover(&app, &mut audio, second, Port(2));
    let set = packets(
        Address::Channel(0),
        second,
        plugin,
        Body::SetProfileOn {
            profile: PIANO,
            channels: 1,
        },
    );
    play_from(&mut audio, &set, Port(2));
    app.tick();
    let sent = play(&mut audio, &[], &[], true);
    let [(to, report)] = sent.replies.as_slice() else {
        panic!("one report: {:?}", sent.replies);
    };
    assert!(
        matches!(report.body, Body::ProfileEnabled { profile: PIANO, .. }),
        "{report:?}"
    );
    assert_eq!(report.destination, Muid::BROADCAST);
    assert_eq!(*to, ReplyTo::Every, "so the first initiator reads it too");
}

#[test]
fn a_set_profile_on_from_one_port_reaches_the_processor_at_its_frame() {
    let (app, mut audio) = app();
    let initiator = muid(0x0044_9900);
    let plugin = discover(&app, &mut audio, initiator, Port(3));
    let set: Vec<Event> = packets(
        Address::Channel(0),
        initiator,
        plugin,
        Body::SetProfileOn {
            profile: PIANO,
            channels: 1,
        },
    )
    .into_iter()
    .map(|packet| Event::new(10, packet.words))
    .collect();
    seen();
    play_from(&mut audio, &set, Port(3));
    assert_eq!(
        seen(),
        [Seen::Piece(10), Seen::Piano(true), Seen::Piece(22)]
    );
    app.tick();
    let sent = play(&mut audio, &[], &[], true);
    assert_eq!(seen(), [Seen::Piece(32)], "not passed again");
    assert!(
        matches!(
            sent.replies.as_slice(),
            [(
                _,
                Message {
                    body: Body::ProfileEnabled { profile: PIANO, .. },
                    ..
                }
            )]
        ),
        "{:?}",
        sent.replies
    );
}
