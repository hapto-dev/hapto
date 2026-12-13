//! Tests the app's routing with two inputs and two outputs, through the
//! MIDI devices' test hooks, which stand in for devices:
//! - The plugin's own MIDI goes to the outputs that the routes name for it,
//!   and every output gets all of it without routes.
//! - A MIDI-CI reply goes to the output that pairs with the input that the
//!   inquiry came on, and to no other.
//! - A report for every device goes once to each output that pairs with an
//!   input.
//! - A reply to an input that pairs with no output goes nowhere.

use std::sync::Arc;

use hapto_host::ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};
use hapto_host::layout::{StereoOut, Width};
use hapto_host::standalone::{Standalone, StandaloneAudio};
use hapto_host::{
    AuCodes, Block, Category, Event, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_midi_devices::{InputSlot, Inputs, Instant, OutputSlot, Outputs, inputs, outputs};
use hapto_ump::{SysEx7, SysExJoin};

use super::Routes;
use crate::block::{Plan, Player};
use crate::settings::Blocks;
use crate::signal::Signal;

/// The note that a [`Piano`]'s processor sends at the first frame of each
/// block.
const NOTE: [u32; 4] = [0x4090_3C00, 0xFFFF_0000, 0, 0];

/// An instrument with a MIDI-CI identity, whose processor sends [`NOTE`]
/// in each block.
struct Piano;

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
    };
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 3,
        revision: [0, 1, 0, 0],
    });
    type Params = ();
    type Processor = Notes;

    fn new(_: (), _: Parts) -> Self {
        Piano
    }

    fn activate(&mut self, _: &ProcessSetup) -> Notes {
        Notes
    }
}

/// Sends [`NOTE`] at the first frame of each block.
struct Notes;

impl Processor for Notes {
    type Layout = StereoOut;

    fn process(&mut self, block: Block<'_, StereoOut>) -> Status {
        let mut out = block.midi_out;
        out.send_packet(Event::new(0, NOTE));
        Status::Continue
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
}

impl Rig {
    /// Returns the rig, with every output read as an open device reads it,
    /// the plugin's own MIDI to output 0, input 0 paired with output 0 and
    /// input 1 with output 1, and input 2 with none.
    fn new() -> Rig {
        let app = Standalone::<Piano>::new();
        assert_eq!(app.activate(48_000.0, 64, Width::STEREO_OUT), Ok(()));
        let routes = Arc::new(Routes::new(true));
        routes.set([output(0)], [(input(0), output(0)), (input(1), output(1))]);
        let (inputs, reader) = inputs(1024);
        let (mut outputs, writer) = outputs(4096);
        for index in 0..3 {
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
        }
    }

    /// Plays one block, a second after the last.
    fn play(&mut self, second: u64) {
        let mut buffer = vec![0.0_f32; 64 * 2];
        let at = Instant::from_nanos(second * 1_000_000_000);
        self.player.play_at(&mut buffer, at);
    }

    /// Returns the packets that wait in output `index`'s room.
    fn taken(&mut self, index: usize) -> Vec<[u32; 4]> {
        let taken = self.outputs.take(index).expect("no device there");
        taken.into_iter().map(|(_, words)| words).collect()
    }
}

/// Returns the MIDI-CI messages that `packets` join into.
fn messages(packets: &[[u32; 4]]) -> Vec<Message<'static>> {
    let mut join = SysExJoin::with_room(4096);
    packets
        .iter()
        .filter_map(|&words| {
            let whole = join.push(&Event::new(0, words)).whole?;
            let bytes: &'static [u8] = whole.data().to_vec().leak();
            Some(Message::read(0, bytes).expect("a MIDI-CI message"))
        })
        .collect()
}

/// Returns the packets of a Discovery from `from`.
fn discovery(from: Muid) -> Vec<[u32; 4]> {
    let asking = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    let message = Message::new(
        0,
        Address::FunctionBlock,
        from,
        Muid::BROADCAST,
        Body::Discovery(asking),
    );
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    let mut packets = Vec::new();
    SysEx7::packets(0, &bytes, |words| packets.push(words));
    packets
}

#[test]
fn a_reply_goes_to_the_output_paired_with_the_input_that_asked_and_no_other() {
    let mut rig = Rig::new();
    let daw = Muid::new(0x00B0_C0DE).expect("28 bits");
    // The Discovery comes in on input 1, and a keyboard plays on input 0.
    for words in discovery(daw) {
        assert!(rig.inputs.push(1, Instant::from_nanos(0), words));
    }
    assert!(
        rig.inputs
            .push(0, Instant::from_nanos(0), [0x2090_3E7F, 0, 0, 0])
    );
    rig.play(1);
    rig.app.tick();
    rig.play(2);
    let replies = messages(&rig.taken(1));
    let [reply] = replies.as_slice() else {
        panic!("one reply on output 1: {replies:?}");
    };
    assert_eq!(reply.destination, daw);
    assert!(
        matches!(reply.body, Body::DiscoveryReply { .. }),
        "{reply:?}"
    );
    // Output 0 gets the plugin's notes alone, one a block, and output 2,
    // which nothing routes to, gets nothing.
    assert_eq!(rig.taken(0), [NOTE, NOTE]);
    assert_eq!(rig.taken(2), Vec::<[u32; 4]>::new());
    assert_eq!(rig.app.faults(), 0);
}

#[test]
fn a_reply_to_an_input_that_pairs_with_no_output_goes_nowhere() {
    let mut rig = Rig::new();
    for words in discovery(Muid::new(0x00FA_CADE).expect("28 bits")) {
        assert!(rig.inputs.push(2, Instant::from_nanos(0), words));
    }
    rig.play(1);
    rig.app.tick();
    rig.play(2);
    assert_eq!(rig.taken(0), [NOTE, NOTE], "the notes alone");
    for index in [1, 2] {
        assert_eq!(rig.taken(index), Vec::<[u32; 4]>::new(), "output {index}");
    }
}

#[test]
fn a_change_of_routes_takes_the_next_block() {
    let mut rig = Rig::new();
    rig.play(1);
    // The plugin's own MIDI moves to output 2, and no input pairs any more.
    rig.routes.set([output(2)], []);
    rig.play(2);
    rig.routes.clear();
    rig.play(3);
    assert_eq!(rig.taken(0), [NOTE]);
    assert_eq!(rig.taken(2), [NOTE]);
    assert_eq!(rig.taken(1), Vec::<[u32; 4]>::new());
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
    let ports = [0, 5, 9, 2].map(|index| super::port(input(index)));
    let pairs = ports.map(|port| routes.paired(port).map(OutputSlot::index));
    assert_eq!(pairs, [Some(3), Some(3), Some(1), None]);
}
