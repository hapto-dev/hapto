//! MIDI-CI in VST3, where a host handles it for its plugins, and the test
//! host's option that lets the plugin reply itself:
//! - With the option, the plugin passes `hapto-ci`'s conformance suite
//!   through the events of its VST3 buses, whether or not it sends MIDI of
//!   its own.
//! - A plugin that sends no MIDI has an event output bus while it replies,
//!   and none without the option or once it's off.
//! - Without the option, and once it's off after the plugin has replied, the
//!   processor receives MIDI-CI as any other SysEx, and nothing replies.
//! - Replies go out beside a block of the plugin's own MIDI that fills its
//!   room, of notes or of SysEx, and neither loses a message, even when the
//!   replies fill their own room.
//! - A MIDI Message Report comes back between its beginning and its end, as
//!   MIDI 1.0. It ends a registered controller with the null parameter number,
//!   and its beginning names no kind that MIDI 1.0 lacks.
//! - No block allocates.
//! - The option does nothing for a plugin without an identity or MIDI in, and
//!   turning it on or off there is refused.

#![cfg(all(feature = "vst3", feature = "test-host"))]

hapto_testkit::install_alloc_gate!();

use hapto_ci::conformance::{self, Port};
use hapto_ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange, ProfileId,
    ReportKinds, report,
};
use hapto_host::layout::{StereoOut, Width};
use hapto_host::midi::{Channel, Group, Message as MidiMessage};
use hapto_host::vst3::{AudioSide, Options, TestHost};
use hapto_host::{
    AuCodes, Block, Category, EventList, MAX_EVENTS, MidiReport, Parts, Plugin, PluginInfo,
    ProcessSetup, Processor, Status,
};
use hapto_testkit::alloc::assert_no_allocations;
use hapto_ump::{Event, SysEx7, SysExJoin};

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const FRAMES: usize = 32;
/// The most packets that a block's replies take beside the plugin's own MIDI.
const REPLIES: usize = 1024;

const INFO: PluginInfo = PluginInfo {
    name: "Replies",
    vendor: "Hapto",
    url: "",
    email: "",
    description: "",
    version: "0.1.0",
    id: "dev.hapto.replies",
    vst3_class_id: [21; 16],
    au_codes: AuCodes {
        subtype: *b"Rply",
        manufacturer: *b"Hapt",
    },
    category: Category::Instrument,
    features: &[],
    layouts: &[],
    midi_input: true,
    midi_output: false,
    midi_groups: 1,
    note_controllers: &[],
    registered_controllers: &[],
};

const IDENTITY: Identity = Identity {
    manufacturer: [0x7D, 0, 0],
    family: 1,
    model: 1,
    revision: [0, 1, 0, 0],
};

/// A piano of `GROUPS` groups that offers the Piano Profile. It names an
/// identity if `ID`, takes MIDI if `IN`, and sends MIDI if `OUT`.
struct Piano<const ID: bool, const IN: bool, const OUT: bool, const GROUPS: u8 = 1> {
    on: bool,
}

impl<const ID: bool, const IN: bool, const OUT: bool, const GROUPS: u8> Plugin
    for Piano<ID, IN, OUT, GROUPS>
{
    const INFO: PluginInfo = PluginInfo {
        midi_input: IN,
        midi_output: OUT,
        midi_groups: GROUPS,
        ..INFO
    };
    const MIDI_CI: Option<Identity> = if ID { Some(IDENTITY) } else { None };
    const MIDI_REPORT: ReportKinds = REPORTED.union(ReportKinds::NOTE_ASSIGNABLE);
    type Params = ();
    type Processor = Fills;

    fn new(_: (), _: Parts) -> Self {
        Piano { on: true }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Fills {
        Fills { sends: OUT }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.on = change.on;
    }
}

/// A plugin that replies itself and sends no MIDI of its own.
type Silent = Piano<true, true, false>;
/// A plugin that replies itself and sends MIDI of its own.
type Sends = Piano<true, true, true>;

/// The kinds that [`Fills`] reports, which MIDI 1.0 has.
const REPORTED: ReportKinds = ReportKinds::CONTROL_CHANGE.union(ReportKinds::REGISTERED);

/// The most bytes of a SysEx, without its F0 and F7, that fill 1,024 packets.
const LONG: usize = 6142;

/// Sends back the MIDI that it receives if its plugin `sends` MIDI, as many
/// times as it takes to fill its room when the block holds a note or a SysEx
/// that fills one packet, and twice for one of [`LONG`] bytes. It reports its
/// volume and its azimuth at half.
struct Fills {
    sends: bool,
}

impl Processor for Fills {
    type Layout = StereoOut;

    fn process(&mut self, block: Block<'_, StereoOut>) -> Status {
        let Block {
            midi, mut midi_out, ..
        } = block;
        let times = midi.iter().map(|(_, message)| match message {
            MidiMessage::NoteOn { .. } => MAX_EVENTS,
            MidiMessage::SysEx { data, .. } if data.len() == 6 => MAX_EVENTS,
            MidiMessage::SysEx { data, .. } if data.len() == LONG => 2,
            _ => 1,
        });
        let times = if self.sends { times.max() } else { None };
        for _ in 0..times.unwrap_or(0) {
            midi_out.thru(midi);
        }
        Status::Continue
    }

    fn report(&self, report: &mut MidiReport<'_>) {
        report.send(MidiMessage::Control {
            group: Group::FIRST,
            channel: Channel::FIRST,
            controller: 7,
            value: 0.5,
        });
        report.send(MidiMessage::Registered {
            group: Group::FIRST,
            channel: Channel::FIRST,
            bank: 0x3D,
            index: 0x01,
            value: 0.5,
        });
    }
}

/// Returns a host of plugin `P` that plays, made with the option if
/// `in_band`.
fn playing<P: Plugin>(in_band: bool) -> TestHost<P> {
    let host = TestHost::with(Options {
        midi_ci_in_band: in_band,
        ..Options::default()
    });
    start(&host);
    host
}

/// Starts `host` with blocks of up to [`FRAMES`] frames.
fn start<P: Plugin>(host: &TestHost<P>) {
    host.arrange(Width::STEREO_OUT).expect("the layout");
    host.setup(48_000.0, FRAMES).expect("the setup");
    host.activate().expect("active");
    host.start().expect("processing");
}

/// Stops `host`, turns its in-band replies `on` or off, and starts it again.
fn switch<P: Plugin>(host: &TestHost<P>, on: bool) {
    host.stop().expect("stopped");
    host.deactivate().expect("inactive");
    host.set_midi_ci_in_band(on);
    start(host);
}

/// Plays one block with `midi` and returns what the plugin sent. Nothing is
/// dropped in either direction, and nothing allocates.
fn play(side: &mut AudioSide<'_>, midi: &[Event]) -> Vec<Event> {
    let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
    let outputs = &mut [&mut left[..], &mut right[..]];
    let mut out = EventList::with_capacity(MAX_EVENTS + REPLIES);
    let dropped = assert_no_allocations("a block", || {
        side.process_midi(&[], outputs, FRAMES, &[], midi, &mut out)
    });
    assert_eq!(dropped, Ok(0), "every packet reached the plugin");
    assert_eq!(out.dropped(), 0, "every packet came back");
    out.as_slice().to_vec()
}

/// Returns the packets of `sysex` on `group`.
fn packets(group: u8, sysex: &[u8]) -> Vec<Event> {
    let mut packets = Vec::new();
    SysEx7::packets(group, sysex, |words| packets.push(Event::new(0, words)));
    packets
}

/// Returns the bytes of a message from the initiator with `body`, at the
/// function block, to `to`.
fn message(to: Muid, body: Body<'_>) -> Vec<u8> {
    let mut bytes = Vec::new();
    Message::new(0, Address::FunctionBlock, initiator(), to, body)
        .write(&mut bytes)
        .expect("a message");
    bytes
}

fn initiator() -> Muid {
    Muid::new(0x0A1_B2C3).expect("28 bits")
}

fn discovery() -> Vec<u8> {
    let me = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    message(Muid::BROADCAST, Body::Discovery(me))
}

/// Returns each whole SysEx in `sent`, with its group.
fn joined(sent: &[Event]) -> Vec<(u8, Vec<u8>)> {
    let mut join = SysExJoin::with_room(8192);
    sent.iter()
        .filter_map(|packet| {
            let whole = join.push(packet).whole;
            whole.map(|message| (message.group, message.data().to_vec()))
        })
        .collect()
}

/// Sends `sysex` in one block and returns the SysEx that the plugin sent in
/// the block after its tick.
fn ask<P: Plugin>(
    host: &TestHost<P>,
    side: &mut AudioSide<'_>,
    sysex: &[u8],
) -> Vec<(u8, Vec<u8>)> {
    let mut replies = joined(&play(side, &packets(0, sysex)));
    host.tick();
    replies.extend(joined(&play(side, &[])));
    replies
}

/// The conformance suite's way to the plugin through its event buses.
struct Buses<'a, P: Plugin> {
    host: &'a TestHost<P>,
    side: AudioSide<'a>,
}

impl<P: Plugin> Port for Buses<'_, P> {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        replies.extend(joined(&play(&mut self.side, &packets(group, sysex))));
        // A reply that comes in chunks takes a tick for each.
        for _ in 0..8 {
            self.host.tick();
            replies.extend(joined(&play(&mut self.side, &[])));
        }
    }
}

/// Runs the conformance suite against plugin `P` through its event buses.
fn passes<P: Plugin>() {
    let host = playing::<P>(true);
    let mut port = Buses {
        side: host.audio_side(),
        host: &host,
    };
    let results = conformance::run(&mut port, 0, 0x5EED);
    assert!(results.passed(), "{results:#?}");
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_plugin_that_replies_in_band_passes_the_suite_through_its_event_buses() {
    passes::<Silent>();
    passes::<Sends>();
}

#[test]
fn a_plugin_that_sends_no_midi_has_an_event_output_bus_while_it_replies() {
    let plain = TestHost::<Silent>::new();
    assert_eq!((plain.event_inputs(), plain.event_outputs()), (1, 0));
    let host = playing::<Silent>(true);
    assert_eq!((host.event_inputs(), host.event_outputs()), (1, 1));
    switch(&host, false);
    assert_eq!((host.event_inputs(), host.event_outputs()), (1, 0));
    // One that sends MIDI has a bus for each of its groups either way.
    assert_eq!(playing::<Sends>(false).event_outputs(), 1);
    assert_eq!(playing::<Sends>(true).event_outputs(), 1);
    // The replies go out on the first group alone.
    let two = playing::<Piano<true, true, false, 2>>(true);
    assert_eq!((two.event_inputs(), two.event_outputs()), (2, 1));
    let two = playing::<Piano<true, true, true, 2>>(true);
    assert_eq!((two.event_inputs(), two.event_outputs()), (2, 2));
}

#[test]
fn without_the_option_the_processor_receives_midi_ci_and_nothing_replies() {
    // The processor sends back what it receives, so its thru is the
    // Discovery that it received.
    let echo = vec![(0, discovery())];
    let host = playing::<Sends>(false);
    assert_eq!(ask(&host, &mut host.audio_side(), &discovery()), echo);
    let silent = playing::<Silent>(false);
    let sent = ask(&silent, &mut silent.audio_side(), &discovery());
    assert_eq!(sent, [], "no event output bus");

    // With it on, the engine takes the message out of the block and replies.
    let host = playing::<Sends>(true);
    let replies = |sent: &[(u8, Vec<u8>)]| -> Vec<&str> {
        sent.iter()
            .map(|(group, sysex)| {
                let message = Message::read(*group, sysex).expect("MIDI-CI");
                match message.body {
                    Body::DiscoveryReply { .. } => "reply",
                    Body::Discovery(_) => "its own Discovery",
                    _ => "another",
                }
            })
            .collect()
    };
    let sent = ask(&host, &mut host.audio_side(), &discovery());
    assert_eq!(replies(&sent), ["reply", "its own Discovery"]);
    // Off after a block that replied, and on again.
    switch(&host, false);
    assert_eq!(ask(&host, &mut host.audio_side(), &discovery()), echo);
    switch(&host, true);
    let sent = ask(&host, &mut host.audio_side(), &discovery());
    assert_eq!(replies(&sent), ["reply"]);
}

/// Has the replies to `asked` Discoveries wait, and the plugin's own
/// Discovery, and returns what the plugin sends in the block that takes them
/// and `filler`, which its processor sends until its room is full.
fn filled(asked: usize, filler: &[Event]) -> Vec<Event> {
    let host = playing::<Sends>(true);
    let mut side = host.audio_side();
    let asked: Vec<Event> = (0..asked).flat_map(|_| packets(0, &discovery())).collect();
    let _ = play(&mut side, &asked);
    host.tick();
    play(&mut side, filler)
}

#[test]
fn replies_go_out_beside_a_block_that_fills_the_plugin_s_own_room() {
    // A MIDI 2.0 note-on.
    let sent = filled(40, &[Event::new(3, [0x4090_3C00, 0x8000_0000, 0, 0])]);
    let replies = joined(&sent);
    assert_eq!(replies.len(), 41, "40 replies and the plugin's Discovery");
    let notes = sent.iter().filter(|event| event.sysex7().is_none()).count();
    assert_eq!(notes, MAX_EVENTS);
    assert!(
        sent.iter()
            .take_while(|event| event.sysex7().is_some())
            .all(|event| event.offset == 0),
        "the replies go first, at frame 0"
    );
}

#[test]
fn replies_go_out_beside_as_much_sysex_as_the_plugin_may_send() {
    // With its F0 and F7, 8 bytes, which take the plugin's 16 KiB of SysEx
    // when they go out in each of its packets.
    let own = [0x7D, 1, 2, 3, 4, 5];
    let sent = joined(&filled(40, &packets(0, &own)));
    let (own, replies): (Vec<_>, Vec<_>) = sent.iter().partition(|(_, data)| data == &own);
    assert_eq!(own.len(), MAX_EVENTS);
    assert_eq!(replies.len(), 41, "40 replies and the plugin's Discovery");
}

#[test]
fn replies_that_fill_their_room_go_out_beside_sysex_that_fills_the_plugin_s() {
    let mut own = vec![0x7D; LONG];
    own[1..].fill(5);
    // 6 packets each, so the plugin's Discovery waits for the next block.
    let sent = joined(&filled(REPLIES / 6, &packets(0, &own)));
    let (own, replies): (Vec<_>, Vec<_>) = sent.iter().partition(|(_, data)| data == &own);
    assert_eq!((own.len(), replies.len()), (2, REPLIES / 6));
}

#[test]
fn a_report_comes_back_between_its_beginning_and_its_end() {
    let host = playing::<Silent>(true);
    let mut side = host.audio_side();
    let replies = ask(&host, &mut side, &discovery());
    let plugin = Message::read(0, &replies[0].1).expect("a reply").source;
    let inquiry = Body::ReportInquiry {
        control: report::FULL,
        kinds: ReportKinds::ALL,
    };
    let _ = play(&mut side, &packets(0, &message(plugin, inquiry)));
    host.tick();
    let sent = play(&mut side, &[]);
    let first = sent.iter().position(|event| event.sysex7().is_none());
    let last = sent.iter().rposition(|event| event.sysex7().is_none());
    let (first, last) = (first.expect("the volume"), last.expect("the volume"));
    let read = |part: &[Event]| -> Vec<u8> {
        joined(part)
            .iter()
            .filter_map(|(_, sysex)| sysex.get(3).copied())
            .collect()
    };
    // MIDI-CI's sub-IDs of the Reply to MIDI Message Report and its end.
    assert_eq!(read(&sent[..first]), [0x43]);
    assert_eq!(read(&sent[last..]), [0x44]);
    let begin = &joined(&sent[..first])[0].1;
    let begin = Message::read(0, begin).expect("the beginning").body;
    assert_eq!(begin, Body::ReportReply(REPORTED), "no per-note kind");
    // VST3 carries both as MIDI 1.0 controllers on channel 1: the volume, then
    // the azimuth's number and value, and the null number that ends it.
    let words: Vec<u32> = sent[first..=last]
        .iter()
        .map(|event| event.words[0])
        .collect();
    let azimuth = [0x20B0_653D, 0x20B0_6401, 0x20B0_0640, 0x20B0_2600];
    let null = [0x20B0_657F, 0x20B0_647F];
    assert_eq!(words, [&[0x20B0_0740], &azimuth[..], &null[..]].concat());
}

#[test]
fn the_option_does_nothing_for_a_plugin_that_takes_no_part_in_midi_ci() {
    let unnamed = playing::<Piano<false, true, false>>(true);
    assert_eq!((unnamed.event_inputs(), unnamed.event_outputs()), (1, 0));
    let deaf = playing::<Piano<true, false, false>>(true);
    assert_eq!((deaf.event_inputs(), deaf.event_outputs()), (0, 0));
    let refused =
        |set: &dyn Fn()| std::panic::catch_unwind(std::panic::AssertUnwindSafe(set)).is_err();
    assert!(refused(&|| unnamed.set_midi_ci_in_band(false)));
    assert!(refused(&|| deaf.set_midi_ci_in_band(true)));
    let without = playing::<Silent>(false);
    assert!(refused(&|| without.set_midi_ci_in_band(true)));
}
