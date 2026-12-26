//! Tests the app's routing with three inputs and three outputs, through the
//! MIDI devices' test hooks, which stand in for devices, and the main
//! thread's work that sets the routes:
//! - The plugin's own MIDI goes to the outputs that the routes name for it,
//!   and every output gets all of it without routes.
//! - A MIDI-CI reply goes to the output that pairs with the input that the
//!   inquiry came on, and to no other, behind other inputs' MIDI too.
//! - A message to the broadcast MUID goes once to each output that pairs
//!   with an input: the Discovery that the plugin sends when it starts, a
//!   report of the plugin's own change, and the report of one of two
//!   initiators' Set Profile On.
//! - A reply to an input that pairs with no output goes nowhere.
//! - A MIDI Message Report, its channel messages included, goes to the
//!   output that pairs with the inquiry's input, and not to the outputs of
//!   the plugin's own MIDI.
//! - An output that pairs with an open input opens whatever the outputs'
//!   filter says, and gets none of the plugin's own MIDI unless the filter
//!   passes it. By default every such output opens.
//! - An output that loses the plugin's own MIDI is told apart from one that
//!   keeps it, whether or not it stays open for the replies.
//! - An output that the filter of MIDI-CI's outputs refuses doesn't open as
//!   a pair. Its input's MIDI-CI still doesn't reach the processor, and the
//!   replies to that input go nowhere. Even while the outputs' filter opens
//!   the output for the plugin's own MIDI, it gets no reply and none of the
//!   reports sent to every paired output.
//! - The filter of MIDI-CI's outputs is called with a pair that appears
//!   later.
//! - Each input pairs with the open output of its port, and a line says
//!   where its replies go, or why they go nowhere, once for each change.
//! - A plugin with a MIDI-CI identity that takes MIDI gets the app's MIDI
//!   for MIDI-CI, and no other plugin does.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::time::Instant as SystemInstant;

use hapto_host::ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange, ProfileId,
    ReportKinds, report,
};
use hapto_host::layout::{StereoOut, Width};
use hapto_host::standalone::{Standalone, StandaloneAudio};
use hapto_host::{
    AuCodes, Block, Category, Event, MidiReport, Parts, Plugin, PluginInfo, ProcessSetup,
    Processor, Status,
};
use hapto_midi_devices::{
    Device, Direction, InputSlot, Inputs, Instant, OutputSlot, Outputs, inputs, outputs,
};
use hapto_ump::{SysEx7, SysExJoin};

use super::{Paired, Port, RepliesSaid, Routes, opens, own, pairs, pairs_to_open, replies_line};
use crate::block::{Plan, Player};
use crate::settings::Blocks;
use crate::signal::Signal;

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);

/// The note that a [`Piano`]'s processor sends at the first frame of each
/// block.
const NOTE: [u32; 4] = [0x4090_3C00, 0xFFFF_0000, 0, 0];

/// The control change that a [`Piano`]'s processor reports, the volume of
/// channel 1.
const VOLUME: [u32; 4] = [0x40B0_0700, 0x8000_0000, 0, 0];

thread_local! {
    /// Set to have a [`Piano`] turn its profile on in its next idle, on the
    /// test's own thread, which ticks the plugin.
    static TURN_ON: Cell<bool> = const { Cell::new(false) };
}

/// An instrument with a MIDI-CI identity that offers the Piano Profile, off
/// until it turns it on itself or an initiator does, whose processor is
/// [`Notes`].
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
        id: "dev.hapto.app-routed-piano",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"Arpn",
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
        model: 3,
        revision: [0, 1, 0, 0],
    });
    const MIDI_REPORT: ReportKinds = ReportKinds::CONTROL_CHANGE;
    type Params = ();
    type Processor = Notes;

    fn new(_: (), _: Parts) -> Self {
        Piano { on: false }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Notes {
        Notes
    }

    fn idle(&mut self) {
        if TURN_ON.replace(false) {
            self.on = true;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.on = change.on;
    }
}

/// Sends [`NOTE`] at the first frame of each block, then each SysEx7
/// packet that it receives, so MIDI-CI that reached the processor would show
/// among the plugin's own MIDI. It reports [`VOLUME`].
struct Notes;

impl Processor for Notes {
    type Layout = StereoOut;

    fn process(&mut self, block: Block<'_, StereoOut>) -> Status {
        let mut out = block.midi_out;
        out.send_packet(Event::new(0, NOTE));
        for packet in block.midi.packets() {
            if packet.sysex7().is_some() {
                out.send_packet(packet);
            }
        }
        Status::Continue
    }

    fn report(&self, report: &mut MidiReport<'_>) {
        report.send_packet(Event::new(0, VOLUME));
    }
}

/// Returns the input slot at `index`.
fn input(index: usize) -> InputSlot {
    InputSlot::new(index).expect("a slot")
}

/// Returns the output slot at `index`.
fn output(index: usize) -> OutputSlot {
    OutputSlot::new(index).expect("a slot")
}

/// The app with [`Piano`] activated, playing to a stereo device in blocks
/// of 64 frames, and its routes. The player, which holds the audio side,
/// drops before the app.
struct Rig {
    player: Player<StandaloneAudio<Piano>>,
    app: Standalone<Piano>,
    inputs: Inputs,
    outputs: Outputs,
    routes: Arc<Routes>,
    /// The second that the next block plays at.
    second: u64,
}

impl Rig {
    /// Returns the rig as [`unstarted`](Self::unstarted) does, after
    /// [`start`](Self::start).
    fn new() -> Rig {
        let mut rig = Rig::unstarted();
        rig.start();
        rig
    }

    /// Plays the blocks and the tick that send the Discovery that the plugin
    /// sends when it starts, and takes what they sent from every output.
    /// Checks that each paired output, 0 and 2, got that Discovery as its
    /// only MIDI-CI, and that outputs 1 and 3 got nothing, and returns the
    /// MUID that it came from.
    fn start(&mut self) -> Muid {
        self.exchange(0, &[]);
        let mut sources = Vec::new();
        for index in [0, 2] {
            let sent = messages(&self.taken(index));
            let [discovery] = sent.as_slice() else {
                panic!("one message on output {index}: {sent:?}");
            };
            assert!(
                matches!(discovery.body, Body::Discovery(_)),
                "{discovery:?}"
            );
            assert_eq!(discovery.destination, Muid::BROADCAST);
            sources.push(discovery.source);
        }
        assert_eq!(sources[0], sources[1], "the same Discovery");
        assert_eq!(self.taken(1), Vec::<[u32; 4]>::new());
        assert_eq!(self.taken(3), Vec::<[u32; 4]>::new());
        sources[0]
    }

    /// Returns the rig, with outputs 0 to 3 read as open devices read them,
    /// the plugin's own MIDI to output 0, input 0 paired with output 0 and
    /// input 1 with output 2, and input 2 with none. Nothing routes to
    /// output 1. No block has played.
    fn unstarted() -> Rig {
        let app = Standalone::<Piano>::new();
        assert_eq!(app.activate(48_000.0, 64, Width::STEREO_OUT), Ok(()));
        let routes = Arc::new(Routes::new(true));
        routes.set([output(0)], [(input(0), output(0)), (input(1), output(2))]);
        let (inputs, reader) = inputs(1024);
        let (mut outputs, writer) = outputs(4096);
        for index in 0..4 {
            outputs.take(index);
        }
        let plan = Plan::new(Blocks::Fixed, Signal::Silence);
        let player = Player::new(app.audio(), Width::STEREO_OUT, 2, 48_000.0, 64, plan)
            .with_midi(Some(reader))
            .with_midi_out(Some(writer))
            .with_routes(Some(Arc::clone(&routes)));
        Rig {
            player,
            app,
            inputs,
            outputs,
            routes,
            second: 1,
        }
    }

    /// Plays one block, a second after the last.
    fn play(&mut self) {
        let mut buffer = vec![0.0_f32; 64 * 2];
        let at = Instant::from_nanos(self.second * 1_000_000_000);
        self.second += 1;
        self.player.play_at(&mut buffer, at);
    }

    /// Plays `packets` in from input `index`, then the tick that replies to
    /// them, then the block that sends the replies.
    fn exchange(&mut self, index: usize, packets: &[[u32; 4]]) {
        for &words in packets {
            assert!(self.inputs.push(index, Instant::from_nanos(0), words));
        }
        self.play();
        self.app.tick();
        self.play();
    }

    /// Returns the packets that wait in output `index`'s room.
    fn taken(&mut self, index: usize) -> Vec<[u32; 4]> {
        let taken = self.outputs.take(index).expect("no device there");
        taken.into_iter().map(|(_, words)| words).collect()
    }
}

/// Returns the MIDI-CI messages that the SysEx in `packets` joins into.
fn messages(packets: &[[u32; 4]]) -> Vec<Message<'static>> {
    let mut join = SysExJoin::with_room(4096);
    packets
        .iter()
        .filter(|words| words[0] >> 28 == 0x3)
        .filter_map(|&words| {
            let whole = join.push(&Event::new(0, words)).whole?;
            let bytes: &'static [u8] = whole.data().to_vec().leak();
            Some(Message::read(0, bytes).expect("a MIDI-CI message"))
        })
        .collect()
}

/// Returns the packets of a message with `body` from `from` to `to`, at
/// `address`.
fn packets(address: Address, from: Muid, to: Muid, body: Body<'_>) -> Vec<[u32; 4]> {
    let mut bytes = Vec::new();
    Message::new(0, address, from, to, body)
        .write(&mut bytes)
        .expect("a message");
    let mut packets = Vec::new();
    SysEx7::packets(0, &bytes, |words| packets.push(words));
    packets
}

/// Returns the packets of a Discovery from `from`.
fn discovery(from: Muid) -> Vec<[u32; 4]> {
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

/// Returns the initiator's MUID from 28 bits.
fn muid(bits: u32) -> Muid {
    Muid::new(bits).expect("28 bits")
}

/// Returns the Profile Enabled Reports among `messages`.
fn enabled(messages: &[Message<'static>]) -> usize {
    messages
        .iter()
        .filter(|message| matches!(message.body, Body::ProfileEnabled { profile: PIANO, .. }))
        .count()
}

#[test]
fn a_reply_goes_to_the_output_paired_with_its_inquirys_input_and_no_other() {
    let mut rig = Rig::new();
    let daw = muid(0x00B0_C0DE);
    // A keyboard plays on input 0 while the Discovery comes in on input 1.
    assert!(
        rig.inputs
            .push(0, Instant::from_nanos(0), [0x2090_3E7F, 0, 0, 0])
    );
    rig.exchange(1, &discovery(daw));
    let replies = messages(&rig.taken(2));
    let [reply] = replies.as_slice() else {
        panic!("one reply on output 2: {replies:?}");
    };
    assert_eq!(reply.destination, daw);
    assert!(
        matches!(reply.body, Body::DiscoveryReply { .. }),
        "{reply:?}"
    );
    // Output 0 gets the plugin's notes alone, one a block, and output 1,
    // which nothing routes to, gets nothing.
    assert_eq!(rig.taken(0), [NOTE, NOTE]);
    assert_eq!(rig.taken(1), Vec::<[u32; 4]>::new());
    assert_eq!(rig.app.faults(), 0);
}

#[test]
fn a_report_goes_to_the_output_paired_with_its_inquirys_input_and_not_with_the_plugins_own_midi() {
    let mut rig = Rig::new();
    let daw = muid(0x00B0_C0DE);
    rig.exchange(1, &discovery(daw));
    let piano = messages(&rig.taken(2))[0].source;
    rig.taken(0);
    let body = Body::ReportInquiry {
        control: report::FULL,
        kinds: ReportKinds::ALL,
    };
    rig.exchange(1, &packets(Address::FunctionBlock, daw, piano, body));
    let sent = rig.taken(2);
    let bodies: Vec<u8> = messages(&sent)
        .iter()
        .map(|message| message.body.sub_id())
        .collect();
    assert_eq!(bodies, [0x43, 0x44]);
    let reported: Vec<[u32; 4]> = sent
        .into_iter()
        .filter(|words| words[0] >> 28 == 0x4)
        .collect();
    assert_eq!(reported, [VOLUME]);
    // The outputs of the plugin's own MIDI get its notes alone.
    assert_eq!(rig.taken(0), [NOTE, NOTE]);
    assert_eq!(rig.taken(1), Vec::<[u32; 4]>::new());
    assert_eq!(rig.app.faults(), 0);
}

#[test]
fn a_reply_keeps_its_inputs_port_behind_many_messages_from_another_input() {
    let mut rig = Rig::new();
    let daw = muid(0x00B0_C0DF);
    for key in 0..12_u32 {
        let note = [0x2090_307F | key << 8, 0, 0, 0];
        assert!(rig.inputs.push(0, Instant::from_nanos(0), note));
    }
    rig.exchange(1, &discovery(daw));
    let replies = messages(&rig.taken(2));
    assert_eq!(replies.len(), 1, "one reply on output 2: {replies:?}");
    assert_eq!(messages(&rig.taken(0)), [], "none on input 0's output");
    assert_eq!(rig.taken(1), Vec::<[u32; 4]>::new());
}

#[test]
fn a_reply_to_an_input_that_pairs_with_no_output_goes_nowhere() {
    let mut rig = Rig::new();
    rig.exchange(2, &discovery(muid(0x00FA_CADE)));
    assert_eq!(rig.taken(0), [NOTE, NOTE], "the notes alone");
    for index in [1, 2, 3] {
        assert_eq!(rig.taken(index), Vec::<[u32; 4]>::new(), "output {index}");
    }
}

#[test]
fn the_plugins_discovery_at_start_reaches_each_paired_output_once() {
    let mut rig = Rig::unstarted();
    // The start checks the Discovery on each output.
    let announced = rig.start();
    // The plugin replies from the MUID that it announced.
    rig.exchange(1, &discovery(muid(0x00B0_C0DE)));
    let replies = messages(&rig.taken(2));
    assert_eq!(replies.len(), 1, "{replies:?}");
    assert_eq!(replies[0].source, announced);
    rig.taken(0);
    // The next blocks send no other Discovery.
    rig.exchange(0, &[]);
    for index in 0..4 {
        assert_eq!(messages(&rig.taken(index)), [], "output {index}");
    }
    assert_eq!(rig.app.faults(), 0);
}

#[test]
fn a_report_of_the_plugins_own_change_reaches_each_paired_output_once() {
    let mut rig = Rig::new();
    // A block marked for MIDI-CI, then a tick that reads the offers once.
    rig.play();
    rig.app.tick();
    TURN_ON.set(true);
    rig.app.tick();
    rig.play();
    for index in [0, 2] {
        let reports = enabled(&messages(&rig.taken(index)));
        assert_eq!(reports, 1, "output {index}");
    }
    assert_eq!(rig.taken(1), Vec::<[u32; 4]>::new());
    assert_eq!(rig.taken(3), Vec::<[u32; 4]>::new());
}

#[test]
fn the_report_of_one_initiators_set_profile_on_reaches_both_initiators_outputs() {
    let mut rig = Rig::new();
    let (first, second) = (muid(0x0044_5566), muid(0x0044_7788));
    rig.exchange(0, &discovery(first));
    rig.exchange(1, &discovery(second));
    let replies = messages(&rig.taken(2));
    let plugin = replies.first().expect("the second's reply").source;
    rig.taken(0);
    let set = packets(
        Address::Channel(0),
        second,
        plugin,
        Body::SetProfileOn {
            profile: PIANO,
            channels: 1,
        },
    );
    rig.exchange(1, &set);
    for index in [0, 2] {
        let reports = enabled(&messages(&rig.taken(index)));
        assert_eq!(reports, 1, "output {index}");
    }
    assert_eq!(rig.taken(1), Vec::<[u32; 4]>::new());
}

#[test]
fn a_change_of_routes_takes_the_next_block() {
    let mut rig = Rig::new();
    rig.play();
    // The plugin's own MIDI moves to output 1, and no input pairs any more.
    rig.routes.set([output(1)], []);
    rig.play();
    rig.routes.clear();
    rig.play();
    assert_eq!(rig.taken(0), [NOTE]);
    assert_eq!(rig.taken(1), [NOTE]);
    assert_eq!(rig.taken(2), Vec::<[u32; 4]>::new());
}

#[test]
fn without_routes_every_output_gets_all_that_the_plugin_sends() {
    let app = Standalone::<Piano>::new();
    assert_eq!(app.activate(48_000.0, 64, Width::STEREO_OUT), Ok(()));
    let (mut outputs, writer) = outputs(64);
    outputs.take(0);
    outputs.take(1);
    let plan = Plan::new(Blocks::Fixed, Signal::Silence);
    let mut player = Player::new(app.audio(), Width::STEREO_OUT, 2, 48_000.0, 64, plan)
        .with_midi_out(Some(writer));
    let mut buffer = vec![0.0_f32; 64 * 2];
    player.play_at(&mut buffer, Instant::from_nanos(1_000_000_000));
    for index in [0, 1] {
        let taken = outputs.take(index).expect("no device there");
        assert_eq!(taken.len(), 1, "output {index}");
    }
}

#[test]
fn every_paired_output_is_named_once() {
    let routes = Routes::new(true);
    // Two inputs paired with one output, and a third with another.
    routes.set(
        [],
        [
            (input(0), output(3)),
            (input(5), output(3)),
            (input(9), output(1)),
        ],
    );
    let paired: Vec<usize> = routes.every_paired().map(OutputSlot::index).collect();
    assert_eq!(paired, [1, 3]);
}

#[test]
fn each_inputs_port_finds_the_output_that_it_pairs_with() {
    let routes = Routes::new(true);
    routes.set([], [(input(0), output(3)), (input(9), output(1))]);
    let ports = [0, 9, 2].map(|index| super::port(input(index)));
    let pairs = ports.map(|port| routes.paired(port).map(OutputSlot::index));
    assert_eq!(pairs, [Some(3), Some(1), None]);
}

#[test]
fn an_output_that_pairs_with_an_open_input_opens_whatever_the_filter_says() {
    let keys = Device::for_tests("Keys", Direction::Output);
    let refuses = |_: &Device| false;
    let passes = |_: &Device| true;
    let paired = [keys.id().clone()];
    assert!(opens(&keys, false, &refuses, &paired), "for the replies");
    assert!(!opens(&keys, true, &refuses, &[]), "not paired, not passed");
    assert!(opens(&keys, true, &passes, &[]), "for the plugin's MIDI");
    assert!(
        !opens(&keys, false, &passes, &[]),
        "a plugin that sends none"
    );
}

#[test]
fn an_output_that_loses_the_plugins_own_midi_is_left_out_though_its_replies_stay() {
    let keys = Device::for_tests("Keys", Direction::Input);
    let synth = Device::for_tests("Synth", Direction::Output);
    let replies = [(input(0), &keys, Paired::Open(output(0), &synth))];
    let routes = Routes::new(true);
    routes.set([output(0), output(1)], [(input(0), output(0))]);
    let all = vec![output(0), output(1), output(2)];
    assert_eq!(routes.store_for_close(all, &replies), []);
    assert_eq!(routes.paired(Port(0)), Some(output(0)));
    let others = vec![output(1), output(2)];
    assert_eq!(routes.store_for_close(others, &replies), [output(0)]);
    // Another device may open in its slot before it opens again.
    assert_eq!(routes.paired(Port(0)), None);
}

#[test]
fn an_output_open_for_the_replies_alone_gets_none_of_the_plugins_own_midi() {
    let keys = Device::for_tests("Keys", Direction::Output);
    let synth = Device::for_tests("Synth", Direction::Output);
    let open = [(output(0), &keys), (output(1), &synth)];
    let synth_only = |device: &Device| device.name() == "Synth";
    assert_eq!(own(&open, true, &synth_only), [output(1)]);
    assert_eq!(
        own(&open, false, &synth_only),
        [],
        "a plugin that sends none"
    );
}

#[test]
fn each_open_input_pairs_with_the_open_output_of_its_port() {
    let keys_in = Device::for_tests("Keys", Direction::Input);
    let keys_out = Device::for_tests("Keys", Direction::Output);
    let pads = Device::for_tests("Pads", Direction::Input);
    let synth = Device::for_tests("Synth", Direction::Output);
    let devices = [
        keys_in.clone(),
        pads.clone(),
        keys_out.clone(),
        synth.clone(),
    ];
    let inputs = [(input(0), &keys_in), (input(1), &pads)];
    let outputs = [(output(0), &synth), (output(2), &keys_out)];
    let every = |_: &Device| true;
    let paired = pairs(&inputs, &outputs, &devices, &[], &every);
    assert_eq!(
        paired,
        [
            (input(0), &keys_in, Paired::Open(output(2), &keys_out)),
            (input(1), &pads, Paired::NoOpenOutput),
        ],
        "the keyboard's output, and none for the pads"
    );
    // An output that isn't open, or that left, pairs with nothing.
    let closed = pairs(&inputs, &outputs[..1], &devices, &[], &every);
    assert_eq!(closed[0].2, Paired::NoOpenOutput);
    let departed = [(keys_out.id().clone(), SystemInstant::now())];
    let left = pairs(&inputs, &outputs, &devices, &departed, &every);
    assert_eq!(left[0].2, Paired::NoOpenOutput);
}

#[test]
fn a_line_says_where_an_inputs_replies_go_or_why_they_go_nowhere() {
    let keys_in = Device::for_tests("Keys", Direction::Input);
    let keys_out = Device::for_tests("Keys", Direction::Output);
    assert_eq!(
        replies_line("Piano", &keys_in, Paired::Open(output(1), &keys_out)),
        "Piano: MIDI-CI's replies to Keys go out to Keys"
    );
    assert_eq!(
        replies_line("Piano", &keys_in, Paired::NoOpenOutput),
        "Piano: MIDI-CI's replies to Keys go nowhere, because no open output pairs with it"
    );
    assert_eq!(
        replies_line("Piano", &keys_in, Paired::Refused(&keys_out)),
        REFUSED_LINE
    );
}

#[test]
fn the_line_about_an_inputs_replies_comes_once_for_each_change() {
    let keys_in = Device::for_tests("Keys", Direction::Input);
    let keys_out = Device::for_tests("Keys", Direction::Output);
    let mut said = RepliesSaid::default();
    let to_keys = [(input(0), &keys_in, Paired::Open(output(1), &keys_out))];
    let nowhere = [(input(0), &keys_in, Paired::NoOpenOutput)];
    let refused = [(input(0), &keys_in, Paired::Refused(&keys_out))];
    assert_eq!(said.lines("Piano", &to_keys).len(), 1, "the first");
    assert!(said.lines("Piano", &to_keys).is_empty(), "no change");
    assert_eq!(said.lines("Piano", &nowhere).len(), 1, "the output left");
    assert!(said.lines("Piano", &nowhere).is_empty(), "no change");
    assert_eq!(said.lines("Piano", &refused).len(), 1, "now refused");
    assert!(said.lines("Piano", &refused).is_empty(), "no change");
    // The input closes, and opens again later with its output.
    assert!(said.lines("Piano", &[]).is_empty());
    assert_eq!(said.lines("Piano", &to_keys).len(), 1, "open again");
}

/// The line that says that MIDI-CI's replies to the keyboard go nowhere,
/// because the filter of MIDI-CI's outputs refuses the keyboard's output.
const REFUSED_LINE: &str = "Piano: MIDI-CI's replies to Keys go nowhere, because the filter of \
                            MIDI-CI's outputs doesn't pass Keys, the output that pairs with it";

/// A keyboard and pads, each with an input and an output of one name, and
/// a synth with an output alone.
struct Gear {
    keys_in: Device,
    keys_out: Device,
    pads_in: Device,
    pads_out: Device,
    synth: Device,
}

impl Gear {
    fn new() -> Gear {
        Gear {
            keys_in: Device::for_tests("Keys", Direction::Input),
            keys_out: Device::for_tests("Keys", Direction::Output),
            pads_in: Device::for_tests("Pads", Direction::Input),
            pads_out: Device::for_tests("Pads", Direction::Output),
            synth: Device::for_tests("Synth", Direction::Output),
        }
    }

    /// Returns every device, as the system lists them.
    fn listed(&self) -> Vec<Device> {
        [
            &self.keys_in,
            &self.pads_in,
            &self.keys_out,
            &self.pads_out,
            &self.synth,
        ]
        .map(Device::clone)
        .to_vec()
    }
}

/// Passes every output but the keyboard's.
fn not_keys(device: &Device) -> bool {
    device.name() != "Keys"
}

#[test]
fn by_default_every_pair_opens_though_the_outputs_filter_passes_none() {
    let gear = Gear::new();
    let listed = gear.listed();
    let app = crate::App::<Piano>::new();
    let (sends_to, ci_outputs) = (&*app.filters.outputs, &*app.midi_ci_outputs.0);
    let inputs = [&gear.keys_in, &gear.pads_in];
    let paired = pairs_to_open(inputs, &listed, &[], ci_outputs);
    assert_eq!(
        paired,
        [gear.keys_out.id().clone(), gear.pads_out.id().clone()]
    );
    for output in [&gear.keys_out, &gear.pads_out] {
        assert!(opens(output, true, sends_to, &paired), "{}", output.name());
    }
    assert!(
        !opens(&gear.synth, true, sends_to, &paired),
        "no input pairs with the synth"
    );
    // Both pairs get MIDI-CI's replies and none of the plugin's own MIDI.
    let open_inputs = [(input(0), &gear.keys_in), (input(1), &gear.pads_in)];
    let open_outputs = [(output(0), &gear.keys_out), (output(1), &gear.pads_out)];
    let pairs = pairs(&open_inputs, &open_outputs, &listed, &[], ci_outputs);
    assert_eq!(pairs[0].2, Paired::Open(output(0), &gear.keys_out));
    assert_eq!(pairs[1].2, Paired::Open(output(1), &gear.pads_out));
    assert_eq!(own(&open_outputs, true, sends_to), []);
}

#[test]
fn a_refused_pair_stays_closed_and_its_midi_ci_gets_no_reply_and_no_processor() {
    let gear = Gear::new();
    let listed = gear.listed();
    // The outputs' filter passes the synth alone.
    let synth_only = |device: &Device| device.name() == "Synth";
    let inputs = [&gear.pads_in, &gear.keys_in];
    let paired = pairs_to_open(inputs, &listed, &[], &not_keys);
    assert_eq!(paired, [gear.pads_out.id().clone()]);
    assert!(!opens(&gear.keys_out, true, &synth_only, &paired));
    // The synth opens in slot 0 and the pads' output in slot 2.
    let open_inputs = [(input(0), &gear.pads_in), (input(1), &gear.keys_in)];
    let open_outputs = [(output(0), &gear.synth), (output(2), &gear.pads_out)];
    let pairs = pairs(&open_inputs, &open_outputs, &listed, &[], &not_keys);
    assert_eq!(pairs[1].2, Paired::Refused(&gear.keys_out));
    let lines = RepliesSaid::default().lines("Piano", &pairs);
    assert_eq!(
        lines,
        [
            "Piano: MIDI-CI's replies to Pads go out to Pads",
            REFUSED_LINE
        ]
    );
    let mut rig = Rig::new();
    rig.routes
        .store(own(&open_outputs, true, &synth_only), &pairs);
    rig.exchange(1, &discovery(muid(0x0012_3456)));
    // The synth gets the notes alone, so the processor received none of the
    // Discovery, and no output gets a reply.
    assert_eq!(rig.taken(0), [NOTE, NOTE]);
    for index in [1, 2, 3] {
        assert_eq!(rig.taken(index), Vec::<[u32; 4]>::new(), "output {index}");
    }
    assert_eq!(rig.app.faults(), 0);
}

#[test]
fn a_refused_pair_that_the_outputs_filter_opens_gets_the_plugins_midi_and_no_reply() {
    let gear = Gear::new();
    let listed = gear.listed();
    // The outputs' filter passes the keyboard's output alone, and the
    // filter of MIDI-CI's outputs every output but that one.
    let keys_only = |device: &Device| device.name() == "Keys";
    let inputs = [&gear.pads_in, &gear.keys_in];
    let paired = pairs_to_open(inputs, &listed, &[], &not_keys);
    assert!(opens(&gear.keys_out, true, &keys_only, &paired));
    // The pads' output opens in slot 0 and the keyboard's in slot 2.
    let open_inputs = [(input(0), &gear.pads_in), (input(1), &gear.keys_in)];
    let open_outputs = [(output(0), &gear.pads_out), (output(2), &gear.keys_out)];
    let pairs = pairs(&open_inputs, &open_outputs, &listed, &[], &not_keys);
    assert_eq!(
        pairs,
        [
            (
                input(0),
                &gear.pads_in,
                Paired::Open(output(0), &gear.pads_out)
            ),
            (input(1), &gear.keys_in, Paired::Refused(&gear.keys_out)),
        ]
    );
    let own = own(&open_outputs, true, &keys_only);
    assert_eq!(own, [output(2)]);
    let mut rig = Rig::new();
    rig.routes.store(own, &pairs);
    // A Discovery from the keyboard gets no reply, and the keyboard's output
    // gets the notes alone.
    rig.exchange(1, &discovery(muid(0x0065_4321)));
    assert_eq!(rig.taken(2), [NOTE, NOTE]);
    assert_eq!(rig.taken(0), Vec::<[u32; 4]>::new());
    // A report of the plugin's own change reaches the pads' output alone.
    TURN_ON.set(true);
    rig.app.tick();
    rig.play();
    assert_eq!(enabled(&messages(&rig.taken(0))), 1);
    assert_eq!(rig.taken(2), [NOTE], "the note alone");
}

#[test]
fn the_filter_of_midi_ci_outputs_is_called_with_a_pair_that_appears_later() {
    let gear = Gear::new();
    let called = RefCell::new(Vec::new());
    let filter = |device: &Device| {
        called.borrow_mut().push(device.name().to_owned());
        not_keys(device)
    };
    // At first the system lists the pads alone.
    let pads = [gear.pads_in.clone(), gear.pads_out.clone()];
    let paired = pairs_to_open([&gear.pads_in], &pads, &[], &filter);
    assert_eq!(paired, [gear.pads_out.id().clone()]);
    assert_eq!(*called.borrow(), ["Pads"]);
    // The keyboard is plugged in, and its input opens.
    let listed = gear.listed();
    let inputs = [&gear.pads_in, &gear.keys_in];
    called.borrow_mut().clear();
    let paired = pairs_to_open(inputs, &listed, &[], &filter);
    assert_eq!(paired, [gear.pads_out.id().clone()], "not the keyboard's");
    assert_eq!(*called.borrow(), ["Pads", "Keys"], "the outputs alone");
    let open_inputs = [(input(0), &gear.pads_in), (input(1), &gear.keys_in)];
    let open_outputs = [(output(0), &gear.pads_out)];
    let pairs = pairs(&open_inputs, &open_outputs, &listed, &[], &filter);
    assert_eq!(pairs[1].2, Paired::Refused(&gear.keys_out));
}

/// Defines a plugin like [`Piano`], with `$info` and `$identity`, for the
/// test of the app's MIDI, which builds only where the app runs.
#[cfg(hapto_app)]
macro_rules! plugin {
    ($name:ident, $info:expr, $identity:expr) => {
        struct $name;

        impl Plugin for $name {
            const INFO: PluginInfo = $info;
            const MIDI_CI: Option<Identity> = $identity;
            type Params = ();
            type Processor = Notes;

            fn new(_: (), _: Parts) -> Self {
                $name
            }

            fn activate(&mut self, _: &ProcessSetup) -> Notes {
                Notes
            }
        }
    };
}

#[cfg(hapto_app)]
plugin!(Plain, Piano::INFO, None);
#[cfg(hapto_app)]
plugin!(
    Deaf,
    PluginInfo {
        midi_input: false,
        ..Piano::INFO
    },
    Piano::MIDI_CI
);
#[cfg(hapto_app)]
plugin!(
    Mute,
    PluginInfo {
        midi_input: false,
        midi_output: false,
        ..Piano::INFO
    },
    None
);

#[cfg(hapto_app)]
#[test]
fn a_plugin_with_an_identity_that_takes_midi_gets_the_apps_midi_for_midi_ci() {
    use crate::midi::Midi;
    use crate::routing::{Filters, MidiCiOutputs};

    let replies = |midi: Option<Midi>| midi.map(|midi| midi.routes().replies());
    let every = MidiCiOutputs::default;
    let piano = Midi::for_plugin::<Piano>(Filters::default(), every(), None, None, "Test");
    assert_eq!(replies(piano.expect("the list reads")), Some(true));
    let plain = Midi::for_plugin::<Plain>(Filters::default(), every(), None, None, "Test");
    assert_eq!(
        replies(plain.expect("the list reads")),
        Some(false),
        "no identity"
    );
    let deaf = Midi::for_plugin::<Deaf>(Filters::default(), every(), None, None, "Test");
    assert_eq!(
        replies(deaf.expect("the list reads")),
        Some(false),
        "no MIDI in"
    );
    let mute = Midi::for_plugin::<Mute>(Filters::default(), every(), None, None, "Test");
    assert!(mute.expect("the list reads").is_none(), "no MIDI at all");
}
