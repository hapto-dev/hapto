//! What hapto-host runs over and over does not allocate:
//!
//! - The per-block event list that a format exporter fills and a processor
//!   reads.
//! - A block's spans with their messages.
//! - A block through an exporter with learn's audio side in it, and one whose
//!   controllers the plugin shares with learn, with the ticks that read the
//!   plugin's list.
//! - A block of the host's MIDI through the VST3 exporter, in and back out.
//! - Registered controllers that the VST3 test host's audio side sends to the
//!   parameters that a plugin ties them to.
//! - MIDI past every room and note table, through the C interface and VST3.
//! - A block with the MIDI that a plugin sends to its own processor.
//! - The standalone exporter's audio side around the engine.
//! - A render through the Audio Units exporter, as AudioToolbox calls it,
//!   with the host's MIDI and parameter writes between renders, and renders
//!   that send the plugin's MIDI out through each of the host's output
//!   callbacks: a few messages, lists that fill, the longest SysEx, and
//!   MIDI-CI's replies, one alone and a burst that the exporter's budget
//!   spreads over two renders.
//! - A processor's take of a value that the plugin handed it.
//! - A plugin's idle tick when nothing changed, which every instance runs
//!   about 60 times a second, with a preset loaded too, and the quiet ticks of
//!   a burst that the host hears. The same for a plugin with MIDI-CI that ties
//!   a controller that its profile claims, whose tick sets the channels where
//!   the controller moves its parameter.
//! - MIDI-CI through the C interface: the block that carries an initiator's
//!   message, the tick that replies to it, and the block that sends the
//!   reply. The same through the standalone exporter, with each packet's
//!   port, and each reply read with where it goes.
//! - Property Exchange through the C interface: the blocks that carry a Get
//!   and a Subscription, and those that send their replies in chunks. The
//!   tick between them builds the replies' JSON on the main thread, which
//!   may allocate. It also gates the ticks of a plugin with factory presets
//!   while an initiator subscribes to `ChannelList` and `ProgramList` and
//!   nothing changes, though each tick reads the programs, the current one
//!   and the controllers, and of one that names controllers while an
//!   initiator subscribes to the lists of controllers too.
//! - A block through the C interface that carries a bank select and a
//!   Program Change, which the engine keeps for the next tick to select.
//! - A MIDI Message Report through the C interface: the tick that accepts
//!   it, and the block that writes the processor's state, puts it in order
//!   and sends it, or the NAK that refuses one too large. Sixteen reports
//!   in one tick, with a NAK for a seventeenth, and reports that wait for a
//!   later block.

hapto_testkit::install_alloc_gate!();

use hapto_host::layout::{AnyLayout, Width};
use hapto_host::{
    AuCodes, Block, Category, Driver, Event, EventList, Parts, Plugin, PluginInfo, ProcessSetup,
    Processor, Status,
};
#[cfg(all(feature = "cabi", feature = "test-host"))]
use hapto_learn::Takes;
use hapto_learn::{Config, Control, Mapping, Source};
use hapto_params::{Declarer, Float, FloatDecl, Params};
use hapto_testkit::alloc::assert_no_allocations;
use hapto_undo::Bound;

#[test]
fn walking_a_blocks_spans_does_not_allocate() {
    use hapto_host::AudioBuf;
    use hapto_host::layout::Stereo;
    use hapto_host::midi::MidiList;

    let mut packets = EventList::with_capacity(8);
    for offset in [0, 3, 3, 40, 255] {
        packets.push(Event::new(offset, [0x40D0_0000, offset, 0, 0]));
    }
    let mut list = MidiList::new();
    let mut buffer = AudioBuf::<Stereo>::new(256);
    let seen = assert_no_allocations("a block's spans walked", || {
        let mut seen = (0, 0);
        for _ in 0..3 {
            list.read(&packets, 256);
            for span in hapto_host::Spans::new(buffer.audio(), list.midi()) {
                seen.0 += 1;
                seen.1 += span.midi.messages().len();
            }
        }
        seen
    });
    // Messages at frames 0, 3, 40 and 255 start four spans, and each pass
    // sees every message once.
    assert_eq!(seen, (3 * 4, 3 * 5));
}

#[test]
fn filling_and_reading_a_block_of_events_does_not_allocate() {
    let mut events = EventList::with_capacity(512);
    assert_no_allocations("an event list over many blocks, overflow included", || {
        for block in 0..64u32 {
            events.clear();
            for offset in 0..600u32 {
                events.push(Event::new(offset, [0x2090_3C00 | (block & 0x7F), 0, 0, 0]));
            }
            let sum: u32 = events.as_slice().iter().map(|event| event.offset).sum();
            std::hint::black_box((sum, events.dropped()));
        }
    });
}

struct Gain {
    _gain: Float,
}

impl Params for Gain {
    fn declare(p: &mut Declarer) -> Self {
        Gain {
            _gain: p.add(FloatDecl::new("gain", "Gain", 0.0..=1.0, 0.5)),
        }
    }
}

struct Silent;

impl Processor for Silent {
    type Layout = AnyLayout;

    fn process(&mut self, _: Block<'_, AnyLayout>) -> Status {
        Status::Sleep
    }
}

/// Sends on every message that it reads, at its frame.
#[cfg(all(feature = "test-host", any(feature = "vst3", feature = "cabi")))]
struct Echo;

#[cfg(all(feature = "test-host", any(feature = "vst3", feature = "cabi")))]
impl Processor for Echo {
    type Layout = AnyLayout;

    fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
        let Block {
            midi, mut midi_out, ..
        } = block;
        for (frame, message) in midi {
            midi_out.send(frame, message);
        }
        Status::Continue
    }
}

/// A plugin that takes MIDI and sends what it reads back out.
#[cfg(all(feature = "vst3", feature = "test-host"))]
struct Echoing;

#[cfg(all(feature = "vst3", feature = "test-host"))]
impl Plugin for Echoing {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.echoing",
        midi_output: true,
        ..Listening::INFO
    };
    type Params = Gain;
    type Processor = Echo;

    fn new(_: Gain, _: Parts) -> Self {
        Echoing
    }

    fn activate(&mut self, _: &ProcessSetup) -> Echo {
        Echo
    }
}

/// A plugin that takes MIDI, for parts with learn on; its parts are used
/// with no plugin built.
struct Listening;

impl Plugin for Listening {
    const INFO: PluginInfo = PluginInfo {
        name: "Listening",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.listening",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"lstn",
            manufacturer: *b"Hapt",
        },
        category: Category::Effect,
        features: &[],
        layouts: &[Width::STEREO],
        midi_input: true,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = Gain;
    type Processor = Silent;

    fn new(_: Gain, _: Parts) -> Self {
        Listening
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

#[test]
fn a_processor_s_take_of_a_value_handed_to_it_does_not_allocate() {
    let (_params, parts) = Parts::for_plugin::<Listening>().expect("valid declarations");
    let driver = Driver::of(&parts);
    let handoff = parts.handoff::<Vec<f32>>();
    let mut receiver = handoff.receiver();
    for length in 1..8 {
        handoff.send(vec![0.0; length]);
        let held = assert_no_allocations("blocks that take a value in place of another", || {
            assert!(receiver.take_newest());
            assert!(!receiver.take_newest());
            receiver.get_mut().map(|samples| samples.len())
        });
        assert_eq!(held, Some(length));
        driver.tick();
    }
    handoff.clear();
    assert_no_allocations("a block whose value the plugin cleared", || {
        assert!(receiver.take_newest());
        assert!(receiver.get_mut().is_none());
    });
}

#[test]
fn an_idle_tick_of_a_plugin_s_parts_does_not_allocate() {
    let (_params, mut parts) = Parts::for_plugin::<Listening>().expect("valid declarations");
    let _history = parts.undo(Bound::default());
    parts.midi_learn(Config::default());
    let handoff = parts.handoff::<Vec<f32>>();
    let _receiver = handoff.receiver();
    let driver = Driver::of(&parts);
    let _audio = driver.learn_audio();
    driver.tick();
    assert_no_allocations("idle ticks of parts with undo, learn and a handoff", || {
        for _ in 0..64 {
            driver.tick();
        }
    });
}

/// A plugin with a factory preset, whose load a tick then compares with.
struct Presetted;

impl Plugin for Presetted {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.presetted",
        ..Listening::INFO
    };
    const PRESETS: hapto_host::Presets = hapto_host::Presets::new(&[hapto_host::Preset::new(
        "Half",
        r#"{"haptoStateVersion":1,"parameters":{"gain":0.5}}"#,
    )])
    .with_kept(&["window"]);
    type Params = Gain;
    type Processor = Silent;

    fn new(_: Gain, _: Parts) -> Self {
        Presetted
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

#[test]
fn an_idle_tick_with_a_preset_loaded_does_not_allocate() {
    let (_params, mut parts) = Parts::for_plugin::<Presetted>().expect("valid declarations");
    parts.midi_learn(Config::default());
    let driver = Driver::of(&parts);
    let preset = hapto_host::PresetRef::Factory("Half".into());
    parts.presets().load(&preset).expect("loaded");
    driver.tick();
    driver.tick();
    assert!(
        parts
            .presets()
            .current()
            .is_some_and(|current| !current.modified)
    );
    assert_no_allocations("idle ticks that compare the state with a preset's", || {
        for _ in 0..64 {
            driver.tick();
        }
    });
}

#[test]
fn an_idle_tick_with_ten_thousand_parameters_made_at_run_time_does_not_allocate() {
    let (_params, mut parts) = Parts::for_plugin::<Listening>().expect("valid declarations");
    let _history = parts.undo(Bound::default());
    parts.midi_learn(Config::default());
    let driver = Driver::of(&parts);
    let _audio = driver.learn_audio();
    let made: Vec<Float> = (0..10_000)
        .map(|node| {
            let decl = FloatDecl::new("level", "Level", 0.0..=1.0, 0.5);
            parts.add(&format!("node/{node}"), decl)
        })
        .collect();
    // A few learned, so learn's poll walks them.
    for (number, param) in (20..28).zip(&made) {
        let mapping = Mapping::new(Source::any(Control::Cc(number)));
        parts.learn().map(param, mapping).expect("legal");
    }
    driver.tick();
    assert_no_allocations(
        "idle ticks with ten thousand parameters made at run time",
        || {
            for _ in 0..64 {
                driver.tick();
            }
        },
    );
}

/// A plugin with undo and learn on, so each tick of the engine has their
/// work to do.
#[cfg(any(all(feature = "cabi", feature = "test-host"), feature = "standalone"))]
struct UndoAndLearn;

#[cfg(any(all(feature = "cabi", feature = "test-host"), feature = "standalone"))]
impl Plugin for UndoAndLearn {
    const INFO: PluginInfo = Listening::INFO;
    type Params = Gain;
    type Processor = Silent;

    fn new(_: Gain, mut parts: Parts) -> Self {
        parts.undo(Bound::default());
        parts.midi_learn(Config::default());
        UndoAndLearn
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

/// A plugin that offers the Piano Profile under a MIDI-CI identity, so the
/// engine replies to MIDI-CI for it through the C interface and the
/// standalone exporter.
#[cfg(any(all(feature = "cabi", feature = "test-host"), feature = "standalone"))]
struct Profiled {
    on: bool,
}

#[cfg(any(all(feature = "cabi", feature = "test-host"), feature = "standalone"))]
const PIANO: hapto_ci::ProfileId = hapto_ci::ProfileId::standard(0x20, 0x00, 0x01, 0x01);

#[cfg(any(all(feature = "cabi", feature = "test-host"), feature = "standalone"))]
impl Plugin for Profiled {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.profiled",
        ..Listening::INFO
    };
    const MIDI_CI: Option<hapto_ci::Identity> = Some(hapto_ci::Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 1,
        revision: [0, 1, 0, 0],
    });
    type Params = Gain;
    type Processor = Silent;

    fn new(_: Gain, _: Parts) -> Self {
        Profiled { on: true }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn profiles(&self, offers: &mut Vec<hapto_ci::Offer>) {
        offers.push(hapto_ci::Offer::channel(PIANO, 0, 0, self.on));
    }

    fn set_profile(&mut self, change: &hapto_ci::ProfileChange) {
        self.on = change.on;
    }
}

/// Returns `message` as packets at `frame`.
#[cfg(all(feature = "cabi", feature = "test-host"))]
fn ci_packets(message: &hapto_ci::Message<'_>, frame: u32) -> Vec<hapto_host::cabi::HaptoPacket> {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    let mut packets = Vec::new();
    hapto_ump::SysEx7::packets(0, &bytes, |words| {
        packets.push(hapto_host::cabi::HaptoPacket { frame, words });
    });
    packets
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn midi_ci_through_the_c_interface_and_the_tick_that_replies_do_not_allocate() {
    use hapto_ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};
    use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};

    let host = TestHost::<Profiled>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    let daw = Muid::new(0x0A1B2C3).expect("28 bits");
    let discovery = ci_packets(
        &Message::new(
            0,
            Address::FunctionBlock,
            daw,
            Muid::BROADCAST,
            Body::Discovery(Discovery {
                identity: Identity::default(),
                categories: Categories::PROFILES,
                max_sysex: 4096,
                output_path: 0,
            }),
        ),
        0,
    );
    let mut out = [HaptoPacket::NONE; 256];
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    // A block with `midi_in`, the tick, and the block after it, which
    // returns how many packets it sent.
    let mut exchange = |midi_in: &[HaptoPacket], out: &mut [HaptoPacket]| {
        let midi = MidiBlock {
            midi_in,
            midi_out: out,
            midi_1_out: false,
            midi_in_dropped: 0,
        };
        host.process_with_midi(&mut [&mut left[..], &mut right[..]], 256, midi);
        host.idle();
        let midi = MidiBlock {
            midi_in: &[],
            midi_out: out,
            midi_1_out: false,
            midi_in_dropped: 0,
        };
        host.process_with_midi(&mut [&mut left[..], &mut right[..]], 256, midi)
            .1
    };
    // The reply names the responder's MUID, which the other messages go to.
    let sent = exchange(&discovery, &mut out);
    let piano = replier(&out[..sent]);
    let to_piano =
        |address, body, frame| ci_packets(&Message::new(0, address, daw, piano, body), frame);
    let piano_off = Body::SetProfileOff { profile: PIANO };
    let piano_on = Body::SetProfileOn {
        profile: PIANO,
        channels: 1,
    };
    let details = Body::DetailsInquiry {
        profile: PIANO,
        target: 0,
    };
    let round = [
        discovery,
        to_piano(Address::FunctionBlock, Body::ProfileInquiry, 0),
        to_piano(Address::Channel(0), details, 0),
        // At frame 100 of the block's 256, so the block splits there.
        to_piano(Address::Channel(0), piano_off, 100),
        to_piano(Address::Channel(0), piano_on, 0),
    ];
    // Once, so the responder's lists reach the room they keep.
    let mut warm = 0;
    for message in &round {
        warm += exchange(message, &mut out);
    }
    assert!(warm > 0, "the responder replied");
    // A new processor, whose blocks find room for the changes already
    // there, from its first block on.
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    let rounds = assert_no_allocations(
        "MIDI-CI in the first blocks after an activation, the tick that replies, and the block \
         that sends the reply",
        || {
            let mut rounds = [0; 3];
            for sent in &mut rounds {
                for message in &round {
                    *sent += exchange(message, &mut out);
                }
            }
            rounds
        },
    );
    assert_eq!(rounds, [warm; 3], "each round sends what the first did");
    assert_eq!(host.faults(), 0);
}

/// Returns the SysEx of each whole message among `packets`.
#[cfg(all(feature = "cabi", feature = "test-host"))]
fn whole_messages(packets: &[hapto_host::cabi::HaptoPacket]) -> Vec<Vec<u8>> {
    let mut join = hapto_ump::SysExJoin::with_room(4096);
    packets
        .iter()
        .filter_map(|packet| {
            let whole = join.push(&hapto_ump::Event::new(0, packet.words)).whole?;
            Some(whole.data().to_vec())
        })
        .collect()
}

/// Returns the MUID that the Reply to Discovery among `packets` came from.
/// The Discovery that the plugin sends when it starts may come with it.
#[cfg(all(feature = "cabi", feature = "test-host"))]
fn replier(packets: &[hapto_host::cabi::HaptoPacket]) -> hapto_ci::Muid {
    whole_messages(packets)
        .iter()
        .find_map(|bytes| {
            let message = hapto_ci::Message::read(0, bytes).ok()?;
            let reply = matches!(message.body, hapto_ci::Body::DiscoveryReply { .. });
            reply.then_some(message.source)
        })
        .expect("a Reply to Discovery")
}

/// Returns the UMP packets of `message`, at frame 0.
#[cfg(all(feature = "cabi", feature = "test-host"))]
fn packets_of(message: &hapto_ci::Message<'_>) -> Vec<hapto_host::cabi::HaptoPacket> {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    let mut packets = Vec::new();
    hapto_ump::SysEx7::packets(0, &bytes, |words| {
        packets.push(hapto_host::cabi::HaptoPacket { frame: 0, words });
    });
    packets
}

/// A DAW's side of Property Exchange with a plugin through the C interface:
/// the host, the blocks' room, and the MUIDs of the DAW and the plugin that
/// it found.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct PeBlocks<P: Plugin> {
    host: hapto_host::cabi::TestHost<P>,
    out: Vec<hapto_host::cabi::HaptoPacket>,
    left: Vec<f32>,
    right: Vec<f32>,
    daw: hapto_ci::Muid,
    plugin: hapto_ci::Muid,
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl<P: Plugin> PeBlocks<P> {
    /// Activates `P`, and has a DAW that takes `max_sysex` bytes discover it.
    fn found(max_sysex: u32) -> PeBlocks<P> {
        use hapto_ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};

        let host = hapto_host::cabi::TestHost::<P>::new();
        assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
        let daw = Muid::new(0x0A1B2C3).expect("28 bits");
        let mut blocks = PeBlocks {
            host,
            out: vec![hapto_host::cabi::HaptoPacket::NONE; 1024],
            left: vec![0.0; 256],
            right: vec![0.0; 256],
            daw,
            plugin: Muid::BROADCAST,
        };
        let discovery = packets_of(&Message::new(
            0,
            Address::FunctionBlock,
            daw,
            Muid::BROADCAST,
            Body::Discovery(Discovery {
                identity: Identity::default(),
                categories: Categories::PROPERTY_EXCHANGE,
                max_sysex,
                output_path: 0,
            }),
        ));
        blocks.block(&discovery);
        blocks.host.idle();
        let sent = blocks.block(&[]);
        blocks.plugin = replier(&blocks.out[..sent]);
        blocks
    }

    /// Plays a block with `midi_in`, and returns how many packets it sent
    /// into `out`.
    fn block(&mut self, midi_in: &[hapto_host::cabi::HaptoPacket]) -> usize {
        let midi = hapto_host::cabi::MidiBlock {
            midi_in,
            midi_out: &mut self.out,
            midi_1_out: false,
            midi_in_dropped: 0,
        };
        let audio = &mut [&mut self.left[..], &mut self.right[..]];
        self.host.process_with_midi(audio, 256, midi).1
    }

    /// Returns the packets of a message with `body` from the DAW to the
    /// plugin.
    fn to_plugin(&self, body: hapto_ci::Body<'_>) -> Vec<hapto_host::cabi::HaptoPacket> {
        let message = hapto_ci::Message::new(
            0,
            hapto_ci::Address::FunctionBlock,
            self.daw,
            self.plugin,
            body,
        );
        packets_of(&message)
    }
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn the_blocks_that_carry_property_exchange_and_its_chunked_replies_do_not_allocate() {
    use hapto_ci::{Body, Message, PropertyChunk};

    // An initiator that takes 128 bytes, so each reply comes in chunks.
    let mut blocks = PeBlocks::<Profiled>::found(128);
    let one = |header| PropertyChunk {
        request: 1,
        header,
        chunks: 1,
        chunk: 1,
        data: b"",
    };
    // Each request, with the Sub-ID#2 of its reply and whether the reply
    // needs more than one chunk of 128 bytes.
    let round = [
        (
            blocks.to_plugin(Body::PropertyGet(one(br#"{"resource":"DeviceInfo"}"#))),
            0x35,
            true,
        ),
        (
            blocks.to_plugin(Body::PropertyGet(one(br#"{"resource":"ResourceList"}"#))),
            0x35,
            true,
        ),
        (
            blocks.to_plugin(Body::Subscription(one(
                br#"{"command":"start","resource":"ChannelList"}"#,
            ))),
            0x39,
            false,
        ),
    ];
    for (index, (message, reply_to, chunked)) in round.iter().enumerate() {
        assert_no_allocations("a block that carries Property Exchange", || {
            blocks.block(message)
        });
        blocks.host.idle();
        let sent =
            assert_no_allocations("a block that sends a reply's chunks", || blocks.block(&[]));
        let replies = whole_messages(&blocks.out[..sent]);
        assert_eq!(replies.len() > 1, *chunked, "message {index}: {replies:?}");
        for reply in &replies {
            let message = Message::read(0, reply).expect("a reply");
            assert_eq!(message.body.sub_id(), *reply_to, "message {index}");
            if let Body::SubscriptionReply(chunk) = message.body {
                let header = hapto_ci::property::Header::read(chunk.header).expect("a header");
                assert_eq!(header.status, Some(200), "the subscription started");
            }
        }
    }
    assert_eq!(blocks.host.faults(), 0);
}

/// A plugin like [`Profiled`] whose factory presets MIDI Program Change
/// loads, so it serves `ProgramList`, and which names two controllers, so it
/// serves the controller lists.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct Programs;

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Plugin for Programs {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.programs",
        ..Listening::INFO
    };
    const MIDI_CI: Option<hapto_ci::Identity> = Profiled::MIDI_CI;
    const PRESETS: hapto_host::Presets = hapto_host::Presets::new(&[
        hapto_host::Preset::new(
            "Low",
            r#"{"haptoStateVersion":1,"parameters":{"gain":0.1}}"#,
        )
        .with_category("Quiet"),
        hapto_host::Preset::new(
            "High",
            r#"{"haptoStateVersion":1,"parameters":{"gain":0.9}}"#,
        ),
    ])
    .with_program_change();
    const CONTROLLERS: &'static [hapto_host::ListedController] = &[
        hapto_host::ListedController::control_change(64, "Sustain").momentary(),
        hapto_host::ListedController::control_change(80, "Room").with_labels(&["Small", "Hall"]),
    ];
    type Params = Gain;
    type Processor = Silent;

    fn new(_: Gain, _: Parts) -> Self {
        Programs
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn ticks_while_an_initiator_subscribes_to_the_lists_do_not_allocate() {
    use hapto_ci::property::{Command, Header};
    use hapto_ci::{Body, PropertyChunk};
    use hapto_host::cabi::HaptoPacket;

    let mut blocks = PeBlocks::<Programs>::found(4096);
    let mut channels = Header::request("ChannelList");
    channels.command = Some(Command::Start);
    let mut programs = Header::request("ProgramList");
    programs.res_id = Some("programs".into());
    programs.command = Some(Command::Start);
    let mut controllers = Header::request("ChCtrlList");
    controllers.res_id = Some("controllers".into());
    controllers.command = Some(Command::Start);
    let mut all = Header::request("AllCtrlList");
    all.command = Some(Command::Start);
    for (request, start) in [(1, channels), (2, programs), (3, controllers), (4, all)] {
        let mut line = Vec::new();
        start.write(&mut line);
        let chunk = PropertyChunk {
            request,
            header: &line,
            chunks: 1,
            chunk: 1,
            data: b"",
        };
        let message = blocks.to_plugin(Body::Subscription(chunk));
        blocks.block(&message);
        blocks.host.idle();
        blocks.block(&[]);
    }
    // Program Change loads "High", so the current program has a title.
    let program_change = [HaptoPacket {
        frame: 0,
        words: [0x20C0_0100, 0, 0, 0],
    }];
    blocks.block(&program_change);
    blocks.host.idle();
    for _ in 0..2 {
        blocks.block(&[]);
        blocks.host.idle();
    }
    let sent = assert_no_allocations("ticks with subscribers of both lists", || {
        let mut sent = 0;
        for _ in 0..8 {
            sent += blocks.block(&[]);
            blocks.host.idle();
        }
        sent
    });
    assert_eq!(sent, 0, "nothing changed, so no notify went out");
    assert_eq!(blocks.host.get(0), f64::from(0.9_f32), "the gain is 0 to 1");
    assert_eq!(blocks.host.faults(), 0);
}

/// A plugin like [`Profiled`] whose processor reports its state, which
/// [`Holds`] holds.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct Reporting;

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Plugin for Reporting {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.reporting",
        ..Listening::INFO
    };
    const MIDI_CI: Option<hapto_ci::Identity> = Profiled::MIDI_CI;
    const MIDI_REPORT: hapto_ci::ReportKinds = hapto_ci::ReportKinds::ALL;
    type Params = Gain;
    type Processor = Holds;

    fn new(_: Gain, _: Parts) -> Self {
        Reporting
    }

    fn activate(&mut self, _: &ProcessSetup) -> Holds {
        Holds { controls: 4 }
    }
}

/// A processor that reports a control change of each of its first
/// `controls` numbers and a note on every channel, in the reverse of
/// MIDI-CI's order.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct Holds {
    controls: u8,
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Processor for Holds {
    type Layout = AnyLayout;

    fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
        // A note-on asks for a report of the whole room next.
        if block.midi.messages().next().is_some() {
            self.controls = 127;
        }
        Status::Sleep
    }

    fn report(&self, report: &mut hapto_host::MidiReport<'_>) {
        use hapto_host::midi::{Channel, Group, Key, Message, NoteOn};
        for number in (1..=16).rev() {
            let channel = Channel::number(number);
            let mut note = NoteOn::new(Key::A4, 0.5);
            note.channel = channel;
            report.send(note);
            for controller in (1..=self.controls).rev() {
                let group = Group::FIRST;
                report.send(Message::Control {
                    group,
                    channel,
                    controller,
                    value: 0.5,
                });
            }
        }
    }
}

/// An instance of [`Reporting`] through the C interface, with the room that
/// its blocks write to.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct ReportRig {
    host: hapto_host::cabi::TestHost<Reporting>,
    out: Vec<hapto_host::cabi::HaptoPacket>,
    left: Vec<f32>,
    right: Vec<f32>,
    /// The MUID of the initiator that asks.
    daw: hapto_ci::Muid,
    /// The plugin's MUID, once it replied to the Discovery.
    piano: hapto_ci::Muid,
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl ReportRig {
    /// Activates an instance and discovers it.
    fn new() -> ReportRig {
        use hapto_ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};
        use hapto_host::cabi::{HaptoPacket, TestHost};

        let host = TestHost::<Reporting>::new();
        assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
        let daw = Muid::new(0x0A1B2C3).expect("28 bits");
        let mut rig = ReportRig {
            host,
            out: vec![HaptoPacket::NONE; 4096],
            left: vec![0.0; 256],
            right: vec![0.0; 256],
            daw,
            piano: Muid::BROADCAST,
        };
        let discovery = Self::packets(Message::new(
            0,
            Address::FunctionBlock,
            daw,
            Muid::BROADCAST,
            Body::Discovery(Discovery {
                identity: Identity::default(),
                categories: Categories::PROFILES,
                max_sysex: 4096,
                output_path: 0,
            }),
        ));
        let sent = rig.exchange(&discovery, 1);
        rig.piano = replier(&rig.out[..sent]);
        rig
    }

    /// Returns `message` as SysEx7 packets at frame 0.
    fn packets(message: hapto_ci::Message<'_>) -> Vec<hapto_host::cabi::HaptoPacket> {
        use hapto_host::cabi::HaptoPacket;
        let mut bytes = Vec::new();
        message.write(&mut bytes).expect("a message");
        let mut packets = Vec::new();
        hapto_ump::SysEx7::packets(0, &bytes, |words| {
            packets.push(HaptoPacket { frame: 0, words })
        });
        packets
    }

    /// Returns an inquiry for a report of every kind at `address`.
    fn ask(&self, address: hapto_ci::Address, control: u8) -> Vec<hapto_host::cabi::HaptoPacket> {
        use hapto_ci::{Body, Message, ReportKinds};
        let kinds = ReportKinds::ALL;
        Self::packets(Message::new(
            0,
            address,
            self.daw,
            self.piano,
            Body::ReportInquiry { control, kinds },
        ))
    }

    /// Plays a block with `midi_in`, ticks, and plays `blocks` blocks after
    /// the tick, and returns how many packets those sent.
    fn exchange(&mut self, midi_in: &[hapto_host::cabi::HaptoPacket], blocks: usize) -> usize {
        use hapto_host::cabi::MidiBlock;
        let ReportRig {
            host,
            out,
            left,
            right,
            ..
        } = self;
        let midi = MidiBlock {
            midi_in,
            midi_out: out,
            midi_1_out: true,
            midi_in_dropped: 0,
        };
        host.process_with_midi(&mut [&mut left[..], &mut right[..]], 256, midi);
        host.idle();
        let mut sent = 0;
        for _ in 0..blocks {
            let midi = MidiBlock {
                midi_in: &[],
                midi_out: out,
                midi_1_out: true,
                midi_in_dropped: 0,
            };
            sent += host
                .process_with_midi(&mut [&mut left[..], &mut right[..]], 256, midi)
                .1;
        }
        sent
    }
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn a_midi_message_report_through_the_c_interface_does_not_allocate() {
    use hapto_ci::Address;
    use hapto_host::cabi::HaptoPacket;
    use hapto_ump::SysEx7;

    let mut rig = ReportRig::new();
    let round = [
        rig.ask(Address::FunctionBlock, hapto_ci::report::FULL),
        rig.ask(Address::Channel(3), hapto_ci::report::CHANGED),
    ];
    // Once, so the responder's lists reach the room they keep.
    let mut warm = 0;
    for message in &round {
        warm += rig.exchange(message, 1);
    }
    // A note-on, four control changes and a note-off on each channel that
    // a report covers, sixteen and then one, each report between a
    // beginning and an end of three packets each.
    assert_eq!(warm, (16 * 6 + 6) + (6 + 6));
    let rounds = assert_no_allocations("a MIDI Message Report through the C interface", || {
        let mut rounds = [0; 3];
        for sent in &mut rounds {
            for message in &round {
                *sent += rig.exchange(message, 1);
            }
        }
        rounds
    });
    assert_eq!(rounds, [warm; 3], "each round sends what the first did");
    // A note-on makes the report too large, and it is refused.
    let note = [HaptoPacket {
        frame: 0,
        words: [0x4090_3C00, 0xFFFF_0000, 0, 0],
    }];
    rig.exchange(&note, 1);
    let refused = assert_no_allocations("a MIDI Message Report refused for its size", || {
        rig.exchange(&round[0], 1)
    });
    assert_eq!(refused, SysEx7::count(23), "a NAK");
    assert_eq!(rig.host.faults(), 0);
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn sixteen_midi_message_reports_in_a_tick_and_those_that_wait_do_not_allocate() {
    use hapto_ci::Address;
    use hapto_host::cabi::HaptoPacket;

    let mut rig = ReportRig::new();
    let full = rig.ask(Address::FunctionBlock, hapto_ci::report::FULL);
    let changed = rig.ask(Address::Channel(3), hapto_ci::report::CHANGED);
    // Seventeen reports in one tick, of which sixteen wait and the last gets
    // a NAK, then twelve full ones, of which ten fit the next block and two
    // wait for the one after.
    let seventeen: Vec<HaptoPacket> = (0..17).flat_map(|_| changed.clone()).collect();
    let twelve: Vec<HaptoPacket> = (0..12).flat_map(|_| full.clone()).collect();
    let many = |rig: &mut ReportRig| rig.exchange(&seventeen, 1) + rig.exchange(&twelve, 2);
    let warm = many(&mut rig);
    let again = assert_no_allocations(
        "sixteen MIDI Message Reports in a tick, and reports that wait",
        || many(&mut rig),
    );
    // Sixteen of 12 packets and a NAK of 4, then twelve of 102.
    assert_eq!((warm, again), (16 * 12 + 4 + 12 * 102, warm));
    assert_eq!(rig.host.faults(), 0);
}

/// A [`Profiled`] that ties the Piano Profile's lid (0x41 0x07) to its gain,
/// so each tick sets the channels where the lid moves it.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct TiedProfiled(Profiled);

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Plugin for TiedProfiled {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.tied-profiled",
        registered_controllers: &[hapto_host::RegisteredController::new(0x41, 7, "gain")],
        ..Profiled::INFO
    };
    const MIDI_CI: Option<hapto_ci::Identity> = Profiled::MIDI_CI;
    type Params = Gain;
    type Processor = Silent;

    fn new(gain: Gain, parts: Parts) -> Self {
        TiedProfiled(Profiled::new(gain, parts))
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn profiles(&self, offers: &mut Vec<hapto_ci::Offer>) {
        self.0.profiles(offers);
    }
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn an_idle_tick_of_a_plugin_that_ties_a_claimed_controller_does_not_allocate() {
    let host = hapto_host::cabi::TestHost::<TiedProfiled>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    host.idle();
    assert_no_allocations("idle ticks that set a tied controller's channels", || {
        for _ in 0..64 {
            host.idle();
        }
    });
    assert_eq!(host.faults(), 0);
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn an_idle_tick_through_the_engine_does_not_allocate() {
    let host = hapto_host::cabi::TestHost::<UndoAndLearn>::new();
    host.idle();
    assert_no_allocations("the engine's idle ticks with undo and learn on", || {
        for _ in 0..64 {
            host.idle();
        }
    });
    assert_eq!(host.faults(), 0);
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn a_block_through_the_engine_with_learn_on_does_not_allocate() {
    let host = hapto_host::cabi::TestHost::<UndoAndLearn>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    let (mut left, mut right) = (vec![0.25f32; 600], vec![-0.25f32; 600]);
    host.process_in_place(&mut [&mut left, &mut right], 256);
    assert_no_allocations(
        "blocks that run learn's audio side, then the processor",
        || {
            for frames in [256, 600, 1, 255] {
                host.process_in_place(&mut [&mut left, &mut right], frames);
            }
        },
    );
    assert_eq!(host.faults(), 0);
}

/// A plugin with learn on, a controller mapped and its target armed, which
/// sends what it reads back out.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct Learned;

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Plugin for Learned {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.learned",
        midi_output: true,
        ..Listening::INFO
    };
    type Params = Gain;
    type Processor = Echo;

    fn new(_: Gain, mut parts: Parts) -> Self {
        parts.midi_learn(Config::default());
        let gain = parts.set().id("gain").expect("declared");
        let volume = Mapping::new(Source::any(Control::Cc(7)));
        parts.learn().map(gain, volume).expect("legal");
        parts.learn().arm(gain, Takes::CONTROLLER).expect("known");
        Learned
    }

    fn activate(&mut self, _: &ProcessSetup) -> Echo {
        Echo
    }
}

/// A plugin whose learn tells the host what a controller writes, with
/// controller 7 mapped to its gain.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct Telling;

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Plugin for Telling {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.telling",
        ..Listening::INFO
    };
    type Params = Gain;
    type Processor = Silent;

    fn new(_: Gain, mut parts: Parts) -> Self {
        let mut config = Config::default();
        config.tell_host = true;
        parts.midi_learn(config);
        let gain = parts.set().id("gain").expect("declared");
        let volume = Mapping::new(Source::any(Control::Cc(7)));
        parts.learn().map(gain, volume).expect("legal");
        Telling
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn a_learned_write_that_the_host_hears_and_the_quiet_ticks_after_it_do_not_allocate() {
    use hapto_host::cabi::{HaptoPacket, HostCall, MidiBlock, TestHost};

    let host = TestHost::<Telling>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    let mut out = [HaptoPacket::NONE; 4];
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut block = |value: u32| {
        let midi_in = [HaptoPacket {
            frame: 0,
            words: [0x20B0_0700 | value, 0, 0, 0],
        }];
        let midi = MidiBlock {
            midi_in: &midi_in,
            midi_out: &mut out,
            midi_1_out: false,
            midi_in_dropped: 0,
        };
        host.process_with_midi(&mut [&mut left[..], &mut right[..]], 256, midi);
    };
    block(10);
    host.idle();
    host.calls();
    assert_no_allocations("blocks whose learned writes the host will hear", || {
        for value in 20..40 {
            block(value);
        }
    });
    host.idle();
    assert_eq!(host.calls().len(), 1, "the newest value");
    assert_no_allocations("the quiet ticks of a burst", || {
        for _ in 1..hapto_params::RELAY_IDLE_TICKS {
            host.idle();
        }
    });
    host.idle();
    assert_eq!(host.calls(), [HostCall::End(0)]);
    assert_eq!(host.faults(), 0);
}

/// A VST3 host is shown a learned value with each block, and writes each one
/// back a block late, as Cubase does. The song is stopped, so only the memory
/// of the shown values keeps the old ones off.
#[cfg(all(feature = "vst3", feature = "test-host"))]
#[test]
fn a_learned_value_shown_with_each_block_and_written_back_does_not_allocate() {
    use hapto_host::vst3::{BusEvent, TestHost};

    let mut host = TestHost::<Learned>::new();
    host.setup(48_000.0, 256).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
    let volume = host.midi_mapping(0, 7).expect("mapped");
    let gain = hapto_params::host_id("gain");
    let events: [BusEvent<'_>; 0] = [];
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut play = |host: &mut TestHost<Learned>, value: f64| {
        let block = &mut [&mut left[..], &mut right[..]];
        let points: &[(i32, f64)] = &[(0, value)];
        host.process_events(block, 256, &events, &[(volume, points)])
            .expect("played");
    };
    // Learn is armed, so it takes the first message as the mapping, which the
    // tick keeps.
    play(&mut host, 0.25);
    host.tick();
    host.calls();
    play(&mut host, 0.5);
    assert_eq!(host.output_changes().len(), 1);
    let mut late = host.normalized(gain);
    // The first tick told the host that its project changed. At the 60th tick
    // after it the host hears it again, and the test host allocates as it
    // keeps the call.
    assert_no_allocations("learned values shown with each block", || {
        for step in 1..60_u8 {
            play(&mut host, f64::from(step) / 64.0);
            let shown = host.normalized(gain);
            host.set_normalized(gain, late).expect("written back");
            assert_eq!(host.normalized(gain), shown, "never stepped back");
            late = shown;
            host.tick();
        }
    });
    let shown = host.output_changes();
    assert_eq!(shown, [(gain, host.normalized(gain))], "the last block's");
    assert_eq!(host.calls(), [], "and no re-read");
    assert_eq!(host.faults(), 0);
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn midi_through_the_c_interface_with_learn_mapped_and_armed_does_not_allocate() {
    use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};

    let host = TestHost::<Learned>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    let packet = |frame, first, second| HaptoPacket {
        frame,
        words: [first, second, 0, 0],
    };
    // MIDI 1.0 as a JUCE host hands it over (a note, the mapped controller,
    // an NRPN whose high byte the upgrade sends at once, and a SysEx), then a
    // MIDI 2.0 note-off.
    let midi_in = [
        packet(0, 0x2090_3C7F, 0),
        packet(1, 0x20B0_0764, 0),
        packet(2, 0x20B0_6302, 0),
        packet(2, 0x20B0_622C, 0),
        packet(3, 0x20B0_0640, 0),
        packet(4, 0x3016_7E7F, 0x0601_0203),
        packet(4, 0x3032_0405, 0),
        packet(5, 0x4080_3C00, 0x8000_0000),
    ];
    let mut out = [HaptoPacket::NONE; 64];
    let (mut left, mut right) = (vec![0.25f32; 600], vec![-0.25f32; 600]);
    let mut sent = 0;
    assert_no_allocations(
        "blocks of MIDI through the C interface, learn reading them, sent back",
        || {
            for midi_1_out in [false, true] {
                for frames in [256, 600, 1, 255] {
                    let midi = MidiBlock {
                        midi_in: &midi_in,
                        midi_out: &mut out,
                        midi_1_out,
                        midi_in_dropped: 0,
                    };
                    let block = &mut [&mut left[..frames], &mut right[..frames]];
                    sent += host.process_with_midi(block, frames, midi).1;
                }
            }
        },
    );
    assert!(sent > 0, "it sent what it read");
    assert_eq!(host.faults(), 0);
}

/// A plugin with an exclusive learn that shares controllers 4, 7 and 64 on the
/// first channel. Controller 7 is mapped to its gain, and controller 4 plays
/// its sustain pedal.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct Sharing;

#[cfg(all(feature = "cabi", feature = "test-host"))]
const SUSTAIN: hapto_learn::Remap = hapto_learn::Remap::new("sustain", 64);

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Plugin for Sharing {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.sharing",
        midi_output: true,
        ..Listening::INFO
    };
    const REMAPS: &'static [hapto_learn::Remap] = &[SUSTAIN];
    type Params = Gain;
    type Processor = Echo;

    fn new(_: Gain, mut parts: Parts) -> Self {
        let mut config = Config::default();
        config.exclusive = true;
        parts.midi_learn(config);
        let gain = parts.set().id("gain").expect("declared");
        let any = |number| Mapping::new(Source::any(Control::Cc(number)));
        parts.learn().map(gain, any(7)).expect("legal");
        parts.learn().map(SUSTAIN, any(4)).expect("legal");
        Sharing
    }

    fn activate(&mut self, _: &ProcessSetup) -> Echo {
        Echo
    }

    fn shared_controllers(&self, shared: &mut hapto_learn::SharedControllers) {
        use hapto_midi::{Channel, Group};
        shared.share(Group::FIRST, Channel::FIRST, [4, 7, 64]);
    }
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn shared_controllers_through_the_c_interface_and_the_ticks_that_read_them_do_not_allocate() {
    use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};

    let host = TestHost::<Sharing>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    host.idle();
    assert_no_allocations("ticks that read a list that didn't change", || {
        for _ in 0..64 {
            host.idle();
        }
    });
    // On the first channel, the mapped controller and the pedal's own, which
    // stay, and controller 4, which stays and plays the pedal. On the second,
    // the mapped controller, which goes, and controller 4, which plays the
    // pedal.
    let midi_in = [
        0x20B0_0764,
        0x20B0_407F,
        0x20B0_047F,
        0x20B1_0764,
        0x20B1_0400,
    ]
    .map(|first| HaptoPacket {
        frame: 0,
        words: [first, 0, 0, 0],
    });
    let mut out = [HaptoPacket::NONE; 16];
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut sent = 0;
    assert_no_allocations("blocks whose shared controllers stay", || {
        for _ in 0..8 {
            let midi = MidiBlock {
                midi_in: &midi_in,
                midi_out: &mut out,
                midi_1_out: true,
                midi_in_dropped: 0,
            };
            sent = host
                .process_with_midi(&mut [&mut left[..], &mut right[..]], 256, midi)
                .1;
        }
    });
    let read: Vec<u32> = out[..sent].iter().map(|packet| packet.words[0]).collect();
    assert_eq!(
        read,
        [
            0x20B0_0764,
            0x20B0_407F,
            0x20B0_047F,
            0x20B0_407F,
            0x20B1_4000
        ],
        "the processor read what the list keeps"
    );
    assert_eq!(host.faults(), 0);
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn a_block_of_no_frames_and_the_block_after_it_through_the_c_interface_do_not_allocate() {
    use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};

    let host = TestHost::<Learned>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    let packet = |frame, first, second| HaptoPacket {
        frame,
        words: [first, second, 0, 0],
    };
    // A note and a SysEx of two packets that a block of no frames keeps,
    // then a MIDI 2.0 note-off in the block after it.
    let kept = [
        packet(0, 0x2090_3C7F, 0),
        packet(4, 0x3016_7E7F, 0x0601_0203),
        packet(4, 0x3032_0405, 0),
    ];
    let own = [packet(5, 0x4080_3C00, 0x8000_0000)];
    let mut out = [HaptoPacket::NONE; 64];
    let (mut left, mut right) = (vec![0.25f32; 256], vec![-0.25f32; 256]);
    let mut sent = 0;
    assert_no_allocations("blocks of no frames, each with the block after it", || {
        for midi_1_out in [false, true] {
            for _ in 0..4 {
                for (midi_in, frames) in [(&kept[..], 0), (&own[..], 256)] {
                    let midi = MidiBlock {
                        midi_in,
                        midi_out: &mut out,
                        midi_1_out,
                        midi_in_dropped: 0,
                    };
                    let block = &mut [&mut left[..frames], &mut right[..frames]];
                    sent += host.process_with_midi(block, frames, midi).1;
                }
            }
        }
    });
    // The note, the SysEx's two packets and the note-off, each time.
    assert_eq!(sent, 8 * 4, "it sent what it kept and what it read");
    assert_eq!(host.faults(), 0);
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn a_block_that_fills_the_room_past_the_part_kept_for_a_note_off_does_not_allocate() {
    use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};

    let host = TestHost::<Learned>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    // 2,100 points of the mod wheel, more than a block's room, then a
    // note-off, which takes the part of the room kept for what ends a sound.
    let mut midi_in: Vec<HaptoPacket> = (0..2_100_u32)
        .map(|index| HaptoPacket {
            frame: index / 10,
            words: [0x20B0_0100 | (index % 128), 0, 0, 0],
        })
        .collect();
    midi_in.push(HaptoPacket {
        frame: 255,
        words: [0x2080_3C40, 0, 0, 0],
    });
    let mut out = vec![HaptoPacket::NONE; 2_048];
    let (mut left, mut right) = (vec![0.25f32; 256], vec![-0.25f32; 256]);
    let mut sent = 0;
    assert_no_allocations("blocks that fill the room past the part kept", || {
        for midi_1_out in [false, true] {
            for _ in 0..4 {
                let midi = MidiBlock {
                    midi_in: &midi_in,
                    midi_out: &mut out,
                    midi_1_out,
                    midi_in_dropped: 0,
                };
                let block = &mut [&mut left[..], &mut right[..]];
                sent += host.process_with_midi(block, 256, midi).1;
            }
        }
    });
    // The 1,792 of the wheel's points that end no sound fit, then the
    // note-off, each time.
    assert_eq!(sent, 8 * (1_792 + 1));
    assert_eq!(host.faults(), 0);
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
std::thread_local! {
    /// The sender of the [`Sending`] made last.
    static SENDER: std::cell::RefCell<Option<hapto_host::MidiSender>> =
        const { std::cell::RefCell::new(None) };
}

/// A [`Learned`] that sends MIDI to its own processor.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct Sending {
    _learned: Learned,
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Plugin for Sending {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.sending",
        ..Learned::INFO
    };
    type Params = Gain;
    type Processor = Echo;

    fn new(params: Gain, parts: Parts) -> Self {
        SENDER.set(Some(parts.midi_sender()));
        Sending {
            _learned: Learned::new(params, parts),
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Echo {
        Echo
    }
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn a_block_with_what_the_plugin_sent_does_not_allocate() {
    use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};
    use hapto_host::midi::{Group, Key, Message, NoteOn};

    let host = TestHost::<Sending>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    let sender = SENDER.take().expect("a plugin was made");
    let sysex = Message::SysEx {
        group: Group::FIRST,
        data: &[1],
    };
    let packet = |words| HaptoPacket { frame: 0, words };
    let note = [packet([0x4090_4500, 0xFFFF_0000, 0, 0])];
    let mut out = vec![HaptoPacket::NONE; 2_048];
    let (mut left, mut right) = (vec![0.25f32; 600], vec![-0.25f32; 600]);
    // Plays a block, and returns how many packets the plugin read.
    let mut play = |midi_in: &[HaptoPacket], frames: usize| {
        assert_no_allocations("a block with what the plugin sent", || {
            let midi = MidiBlock {
                midi_in,
                midi_out: &mut out,
                midi_1_out: false,
                midi_in_dropped: 0,
            };
            let block = &mut [&mut left[..frames], &mut right[..frames]];
            host.process_with_midi(block, frames, midi).1
        })
    };
    // How many notes are sent before a SysEx, up to more than find room, the
    // block's frames, and how many packets it plays with the host's note. The
    // 256 places kept for what ends a sound take no note.
    for (notes, frames, packets) in [(1, 256, 3), (0, 256, 2), (3_000, 600, 1_793), (2, 1, 4)] {
        for _ in 0..notes {
            sender.send(NoteOn::new(Key::C4, 1.0));
        }
        sender.send(sysex);
        assert_eq!(play(&note, frames), packets, "{notes} notes sent");
    }
    // The host's pedal releases leave room for one of two notes, and the next
    // block takes the other.
    let releases = vec![packet([0x40B0_4000, 0, 0, 0]); 2_047];
    for _ in 0..2 {
        sender.send(NoteOn::new(Key::C4, 1.0));
    }
    assert_eq!([play(&releases, 256), play(&note, 256)], [2_048, 2]);
    assert_eq!(host.faults(), 0);
}

/// A dump of 3,000 bytes, which a flood sends each block.
#[cfg(all(feature = "cabi", feature = "test-host"))]
static DUMP: [u8; 3_000] = [0x11; 3_000];

/// Sends on every message that it reads, then [`DUMP`] as a SysEx.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct Flood;

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Processor for Flood {
    type Layout = AnyLayout;

    fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
        let Block {
            midi, mut midi_out, ..
        } = block;
        for (frame, message) in midi {
            midi_out.send(frame, message);
        }
        let group = hapto_host::midi::Group::FIRST;
        midi_out.send(0, hapto_host::midi::Message::SysEx { group, data: &DUMP });
        Status::Continue
    }
}

/// A plugin whose processor is a [`Flood`].
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct Flooding;

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Plugin for Flooding {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.flooding",
        midi_output: true,
        ..Listening::INFO
    };
    type Params = Gain;
    type Processor = Flood;

    fn new(_: Gain, _: Parts) -> Self {
        Flooding
    }

    fn activate(&mut self, _: &ProcessSetup) -> Flood {
        Flood
    }
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn full_midi_rooms_through_the_c_interface_do_not_allocate() {
    use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};

    let host = TestHost::<Flooding>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    let packet = |frame, first, second| HaptoPacket {
        frame,
        words: [first, second, 0, 0],
    };
    // 300 notes on one key, past the 256 that the decoder holds, and the
    // note-off that ends them; an NRPN whose high byte comes at the block's
    // last frame; a SysEx begun there; then the mod wheel past the room's
    // open part and sustain releases past the whole room, to 4,096 packets.
    let mut first: Vec<HaptoPacket> = (0..300)
        .map(|_| packet(0, 0x4090_3C00, 0xFFFF_0000))
        .collect();
    first.extend([
        packet(1, 0x4080_3C00, 0x8000_0000),
        packet(2, 0x20B0_6302, 0),
        packet(2, 0x20B0_622C, 0),
        packet(255, 0x20B0_0640, 0),
        packet(255, 0x3016_7E7F, 0x0601_0203),
    ]);
    let wheel = (0..1_900).map(|index| HaptoPacket {
        frame: 3 + index % 250,
        words: [0x20B0_0100 | (index % 128), 0, 0, 0],
    });
    first.extend(wheel);
    let releases = (0..4_096 - first.len() as u32).map(|index| HaptoPacket {
        frame: 3 + index % 250,
        words: [0x20B0_4000, 0, 0, 0],
    });
    first.extend(releases);
    // The SysEx's end and the NRPN's low byte, in the next block.
    let second = [packet(0, 0x3032_0405, 0), packet(0, 0x20B0_2601, 0)];
    // Room for 16 packets out, far less than the flood sends.
    let mut out = [HaptoPacket::NONE; 16];
    let (mut left, mut right) = (vec![0.25f32; 600], vec![-0.25f32; 600]);
    let mut sent = 0;
    assert_no_allocations("full MIDI rooms through the C interface", || {
        for midi_1_out in [false, true] {
            for frames in [256, 600] {
                for midi_in in [&first[..], &second[..]] {
                    let midi = MidiBlock {
                        midi_in,
                        midi_out: &mut out,
                        midi_1_out,
                        midi_in_dropped: 0,
                    };
                    let block = &mut [&mut left[..frames], &mut right[..frames]];
                    let (_, written) = host.process_with_midi(block, frames, midi);
                    assert!(written <= 16, "{written} packets into room for 16");
                    sent += written;
                }
            }
        }
    });
    assert!(sent > 0, "it sent what fit");
    assert_eq!(host.faults(), 0);
}

#[cfg(all(feature = "vst3", feature = "test-host"))]
#[test]
fn a_block_of_notes_controllers_and_sysex_through_the_vst3_exporter_does_not_allocate() {
    vst3_midi_blocks::<Listening>("blocks with MIDI in through the VST3 exporter");
}

#[cfg(all(feature = "vst3", feature = "test-host"))]
#[test]
fn a_plugin_sending_its_midi_back_through_the_vst3_exporter_does_not_allocate() {
    vst3_midi_blocks::<Echoing>("blocks with MIDI in and back out through the VST3 exporter");
}

#[cfg(all(feature = "vst3", feature = "test-host"))]
#[test]
fn full_note_tables_and_sysex_rooms_through_the_vst3_exporter_do_not_allocate() {
    use hapto_host::vst3::{BusEvent, TestHost};

    let mut host = TestHost::<Echoing>::new();
    host.setup(48_000.0, 256).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
    // 300 notes, each named by its host and moved by an expression, past the
    // 256 that the exporter and the decoder hold, and five dumps of 4,000
    // bytes, past the block's room; then the notes' note-offs.
    let dump = [0x22; 4_000];
    let mut notes = Vec::new();
    let mut offs = Vec::new();
    for id in 1..=300 {
        let pitch = (id % 128) as i16;
        let channel = (id / 128) as i16;
        notes.push(BusEvent::NoteOn {
            offset: 0,
            channel,
            pitch,
            velocity: 1.0,
            tuning: 0.0,
            id,
        });
        notes.push(BusEvent::Expression {
            offset: 1,
            id,
            kind: 2,
            value: 0.6,
        });
        offs.push(BusEvent::NoteOff {
            offset: 0,
            channel,
            pitch,
            velocity: 0.5,
            id,
        });
    }
    let dumps = (2..7).map(|offset| BusEvent::SysEx {
        offset,
        bytes: &dump,
    });
    notes.extend(dumps.clone());
    // One block first, as long as the notes' and with the same dumps, which
    // grows the test host's own lists to their size. Its note-offs name no
    // note, so it leaves the exporter's tables as they were, and a guard
    // that let them grow would show below.
    let mut first: Vec<BusEvent<'_>> = offs.iter().chain(&offs).copied().collect();
    first.extend(dumps);
    let (mut left, mut right) = (vec![0.25f32; 256], vec![-0.25f32; 256]);
    let block = &mut [&mut left[..], &mut right[..]];
    host.process_events(block, 256, &first, &[])
        .expect("played");
    assert_no_allocations("full note tables and SysEx rooms through VST3", || {
        for _ in 0..4 {
            for events in [&notes, &offs] {
                let block = &mut [&mut left[..], &mut right[..]];
                host.process_events(block, 256, events, &[])
                    .expect("played");
            }
        }
    });
    assert_eq!(host.faults(), 0);
}

/// The fine tuning and the azimuth, which [`Tuned`] ties to registered
/// controllers.
#[cfg(all(feature = "test-host", any(feature = "vst3", feature = "cabi")))]
struct Tuning {
    _fine: Float,
    _azimuth: Float,
}

#[cfg(all(feature = "test-host", any(feature = "vst3", feature = "cabi")))]
impl Params for Tuning {
    fn declare(p: &mut Declarer) -> Self {
        Tuning {
            _fine: p.add(FloatDecl::new("fine", "Fine Tuning", -100.0..=100.0, 0.0)),
            _azimuth: p.add(FloatDecl::new("azimuth", "Azimuth", -180.0..=180.0, 0.0)),
        }
    }
}

/// Listens, and ties the channel's fine tuning (bank 0, index 1) and the 3D
/// sound controllers' azimuth (bank 0x3D, index 0) to its parameters.
#[cfg(all(feature = "test-host", any(feature = "vst3", feature = "cabi")))]
struct Tuned;

#[cfg(all(feature = "test-host", any(feature = "vst3", feature = "cabi")))]
impl Plugin for Tuned {
    const INFO: PluginInfo = PluginInfo {
        name: "Tuned",
        id: "dev.hapto.tuned",
        registered_controllers: &[
            hapto_host::RegisteredController::new(0, 1, "fine"),
            hapto_host::RegisteredController::new(0x3D, 0, "azimuth"),
        ],
        ..Listening::INFO
    };
    type Params = Tuning;
    type Processor = Silent;

    fn new(_: Tuning, _: Parts) -> Self {
        Tuned
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

#[cfg(all(feature = "vst3", feature = "test-host"))]
#[test]
fn registered_controllers_through_the_vst3_test_host_s_audio_side_do_not_allocate() {
    use hapto_host::vst3::TestHost;
    use hapto_ump::{ChannelMessage, ChannelVoice};

    let host = TestHost::<Tuned>::new();
    host.setup(48_000.0, 256).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
    // The two tied controllers on every channel, and one that the plugin
    // ties to nothing, which goes to the controller proxies as an RPN.
    let mut midi = Vec::new();
    for channel in 0..16_u8 {
        for (bank, index) in [(0, 1), (0x3D, 0), (0x3D, 1)] {
            let message = ChannelMessage::RegisteredController {
                bank,
                index,
                value: u32::from(channel) << 27,
            };
            let voice = ChannelVoice {
                group: 0,
                channel,
                message,
            };
            midi.push(voice.event(u32::from(channel) * 8));
        }
    }
    let mut side = host.audio_side();
    let mut out = EventList::with_capacity(hapto_host::MAX_EVENTS);
    let input = vec![0.0f32; 256];
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut play = |side: &mut hapto_host::vst3::AudioSide<'_>| {
        let outputs = &mut [&mut left[..], &mut right[..]];
        let dropped = side
            .process_midi(&[&input, &input], outputs, 256, &[], &midi, &mut out)
            .expect("played");
        assert_eq!(dropped, 0, "every controller reached the plugin");
    };
    // One block first, which grows the test host's own lists to their size.
    play(&mut side);
    assert_no_allocations("registered controllers through the VST3 test host", || {
        for _ in 0..8 {
            play(&mut side);
        }
    });
    drop(side);
    // The last channel's value moved each tied parameter.
    let last = hapto_ump::scale::unit_of_32(15 << 27);
    for key in ["fine", "azimuth"] {
        let moved = host.normalized(hapto_params::host_id(key));
        assert!((moved - last).abs() < 1e-6, "{key} at {moved}");
    }
    assert_eq!(host.faults(), 0);
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn tied_controllers_through_the_c_interface_move_their_parameters_without_allocating() {
    use hapto_host::cabi::{HaptoPacket, HostCall, MidiBlock, TestHost};
    use hapto_ump::{ChannelMessage, ChannelVoice};

    let host = TestHost::<Tuned>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    // The two tied controllers on every channel, which the engine routes to
    // their parameters, and one tied to nothing.
    let mut midi = Vec::new();
    for channel in 0..16_u8 {
        for (bank, index) in [(0, 1), (0x3D, 0), (0x3D, 1)] {
            let message = ChannelMessage::RegisteredController {
                bank,
                index,
                value: u32::from(channel) << 27,
            };
            let voice = ChannelVoice {
                group: 0,
                channel,
                message,
            };
            midi.push(HaptoPacket {
                frame: u32::from(channel) * 8,
                words: voice.words(),
            });
        }
    }
    let mut out = [HaptoPacket::NONE; 16];
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut play = || {
        let block = MidiBlock {
            midi_in: &midi,
            midi_out: &mut out,
            midi_1_out: false,
            midi_in_dropped: 0,
        };
        host.process_with_midi(&mut [&mut left[..], &mut right[..]], 256, block);
        // The tick shows the host both values.
        host.idle();
    };
    // Enough first that the test host's list of calls has room for the rest.
    for _ in 0..40 {
        play();
    }
    let shown = || {
        let calls = host.calls();
        let shown = calls
            .iter()
            .filter(|call| matches!(call, HostCall::Show(..)));
        (shown.count(), calls)
    };
    let (warm, calls) = shown();
    assert_eq!(warm, 80, "{calls:?}");
    for _ in 0..40 {
        play();
    }
    assert_no_allocations("tied controllers through the C interface, shown", || {
        for _ in 0..8 {
            play();
        }
    });
    assert_eq!(shown().0, 96);
    // The last channel's value moved each tied parameter.
    let last = hapto_ump::scale::unit_of_32(15 << 27);
    for index in 0..2 {
        let moved = host.get(index);
        assert!((moved - last).abs() < 1e-6, "parameter {index} at {moved}");
    }
    assert_eq!(host.faults(), 0);
}

/// Runs blocks with a note, its expression and pressure, a SysEx and
/// controllers through the VST3 exporter, including the first block after
/// activation.
#[cfg(all(feature = "vst3", feature = "test-host"))]
fn vst3_midi_blocks<P: Plugin>(what: &str) {
    use hapto_host::vst3::{BusEvent, TestHost};

    let mut host = TestHost::<P>::new();
    host.setup(48_000.0, 256).expect("set up");
    host.activate().expect("active");
    host.start().expect("started");
    let volume = host.midi_mapping(0, 7).expect("mapped");
    let bend = host.midi_mapping(0, 129).expect("mapped");
    let sysex = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];
    let events = [
        BusEvent::NoteOn {
            offset: 0,
            channel: 0,
            pitch: 60,
            velocity: 1.0,
            tuning: 25.0,
            id: 1,
        },
        BusEvent::Expression {
            offset: 2,
            id: 1,
            kind: 2,
            value: 0.6,
        },
        BusEvent::Pressure {
            offset: 3,
            channel: 0,
            pitch: 60,
            pressure: 0.5,
            id: 1,
        },
        BusEvent::SysEx {
            offset: 4,
            bytes: &sysex,
        },
        BusEvent::NoteOff {
            offset: 5,
            channel: 0,
            pitch: 60,
            velocity: 0.5,
            id: 1,
        },
    ];
    let volume_points: &[(i32, f64)] = &[(1, 0.5), (6, 1.0)];
    let bend_points: &[(i32, f64)] = &[(0, 0.5)];
    // A proxy of the pool after the grid's 16 × 130, which carries no
    // controller here, so its point is looked up and dropped.
    let pool = *hapto_params::RESERVED_HOST_IDS.start() + 16 * 130;
    let pool_points: &[(i32, f64)] = &[(2, 0.75)];
    let queues = [
        (volume, volume_points),
        (bend, bend_points),
        (pool, pool_points),
    ];
    let (mut left, mut right) = (vec![0.25f32; 600], vec![-0.25f32; 600]);
    assert_no_allocations(what, || {
        for frames in [256, 256, 600, 1, 255] {
            let block = &mut [&mut left[..frames], &mut right[..frames]];
            host.process_events(block, frames, &events, &queues)
                .expect("played");
        }
    });
    assert_eq!(host.faults(), 0);
}

#[cfg(feature = "standalone")]
#[test]
fn a_block_through_the_standalone_exporter_does_not_allocate() {
    use hapto_host::standalone::{MAX_CHANNELS, Standalone, StandaloneBlock};

    let app = Standalone::<UndoAndLearn>::new();
    let mut audio = app.audio();
    let input = vec![0.25f32; 600];
    let (mut left, mut right) = (vec![0.0f32; 600], vec![0.0f32; 600]);
    let mut wide = vec![vec![0.0f32; 64]; MAX_CHANNELS + 1];
    let mut outputs: Vec<&mut [f32]> = wide.iter_mut().map(|c| &mut c[..]).collect();
    // A controller, and an NRPN whose high byte the upgrade sends at once, at
    // frame 3, past the shortest block's end.
    let midi = [0x00B0_0764, 0x00B0_6302, 0x00B0_622C, 0x00B0_0640]
        .map(|bytes: u32| hapto_host::Event::new(3, [0x2000_0000 | bytes, 0, 0, 0]));
    assert_no_allocations("a block before the activation, which is silence", || {
        audio.process(
            StandaloneBlock::new(&[&input, &input], &mut [&mut left, &mut right]),
            |_| {},
        );
    });
    assert_eq!(app.activate(48_000.0, 256, Width::STEREO), Ok(()));
    assert_no_allocations(
        "blocks through the standalone exporter, the first after activation on",
        || {
            for frames in [256, 600, 1, 255] {
                let inputs = [&input[..frames], &input[..frames]];
                audio.process(
                    StandaloneBlock::new(&inputs, &mut [&mut left[..frames], &mut right[..frames]])
                        .with_midi(frames, &midi),
                    |_| {},
                );
            }
            // An input shorter than the outputs, inputs that share part of
            // one buffer, and more outputs than the most.
            audio.process(
                StandaloneBlock::new(
                    &[&input[..100], &input[..100]],
                    &mut [&mut left, &mut right],
                ),
                |_| {},
            );
            let shifted = [&input[..256], &input[1..257]];
            audio.process(
                StandaloneBlock::new(&shifted, &mut [&mut left[..256], &mut right[..256]]),
                |_| {},
            );
            audio.process(StandaloneBlock::new(&[], &mut outputs), |_| {});
        },
    );
    assert_eq!(app.faults(), 0);
    drop(audio);
}

#[cfg(feature = "standalone")]
#[test]
fn midi_ci_through_the_standalone_exporter_with_ports_does_not_allocate() {
    use hapto_ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};
    use hapto_host::standalone::{Port, ReplyTo, Standalone, StandaloneBlock};
    use hapto_ump::SysEx7;

    let app = Standalone::<Profiled>::new();
    assert_eq!(app.activate(48_000.0, 256, Width::STEREO), Ok(()));
    let mut audio = app.audio();
    let daw = Muid::new(0x0A1B2C3).expect("28 bits");
    let packets = |message: Message<'_>| {
        let mut bytes = Vec::new();
        message.write(&mut bytes).expect("a message");
        let mut packets = Vec::new();
        SysEx7::packets(0, &bytes, |words| packets.push(Event::new(0, words)));
        packets
    };
    let discovery = packets(Message::new(
        0,
        Address::FunctionBlock,
        daw,
        Muid::BROADCAST,
        Body::Discovery(Discovery {
            identity: Identity::default(),
            categories: Categories::PROFILES,
            max_sysex: 4096,
            output_path: 0,
        }),
    ));
    // Every packet of the Discovery from the app's fifth port.
    let ports: Vec<Port> = (0..discovery.len()).map(|_| Port(4)).collect();
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    // A block with the Discovery, the tick, and the block after it, which
    // returns how many reply packets went to port 4.
    let mut exchange = || {
        let outputs = &mut [&mut left[..], &mut right[..]];
        let block = StandaloneBlock::new(&[], outputs)
            .with_midi(256, &discovery)
            .with_midi_ci(&ports);
        audio.process_routed(block, |_| {});
        app.tick();
        let mut replied = 0;
        let outputs = &mut [&mut left[..], &mut right[..]];
        let block = StandaloneBlock::new(&[], outputs).with_midi_ci(&[]);
        audio.process_routed(block, |sent| {
            for (to, packets) in sent.replies() {
                if to == ReplyTo::Port(Port(4)) {
                    replied += packets.len();
                }
            }
        });
        replied
    };
    // Once, so the responder's lists reach the room they keep.
    let warm = exchange();
    assert!(warm > 0, "the responder replied to port 4");
    let rounds = assert_no_allocations(
        "MIDI-CI through the standalone exporter, with ports, the tick that replies, and the \
         block that sends the reply",
        || [exchange(), exchange(), exchange()],
    );
    assert_eq!(rounds, [warm; 3], "each round sends what the first did");
    assert_eq!(app.faults(), 0);
    drop(audio);
}

/// The Audio Units exporter, through its test host, which registers the
/// plugin in this process and calls it through AudioToolbox, as a host on
/// macOS calls it.
#[cfg(all(feature = "au", feature = "test-host", target_os = "macos"))]
#[allow(
    unsafe_code,
    reason = "AudioToolbox's call that adds a render notification, which says why it holds"
)]
mod audio_units {
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::sync::atomic::{AtomicU8, Ordering};

    use hapto_host::au::{MidiOut, MidiOutCallback, MidiProtocol, Output, TestHost};
    use hapto_host::layout::AnyLayout;
    use hapto_host::{Block, Event, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};
    use hapto_params::host_id;
    use hapto_testkit::alloc::assert_no_allocations;
    use hapto_ump::SysEx7;
    use objc2_audio_toolbox::{AudioUnitAddRenderNotify, AudioUnitRenderActionFlags};
    use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp};

    use super::{Gain, Listening};

    /// Adds a hundredth to its input for each message it reads.
    struct Reader;

    impl Processor for Reader {
        type Layout = AnyLayout;

        fn process(&mut self, mut block: Block<'_, AnyLayout>) -> Status {
            let heard = block.midi.iter().count() as f32 * 0.01;
            for channel in block.audio.channels_mut() {
                for sample in channel {
                    *sample += heard;
                }
            }
            Status::Continue
        }
    }

    /// An effect that takes MIDI, an `aumf`, as `Listening` is.
    struct Reading;

    impl Plugin for Reading {
        const INFO: PluginInfo = PluginInfo {
            id: "dev.hapto.au-reading",
            ..Listening::INFO
        };
        type Params = Gain;
        type Processor = Reader;

        fn new(_: Gain, _: Parts) -> Self {
            Reading
        }

        fn activate(&mut self, _: &ProcessSetup) -> Reader {
            Reader
        }
    }

    /// What a [`Flood`] sends: nothing, 2,048 registered controllers, or a
    /// SysEx of 8,192 bytes. Only one test sets it, and only a [`Flood`]
    /// reads it, so it changes nothing in the tests that run beside it.
    static EXTRA: AtomicU8 = AtomicU8::new(NOTHING);
    const NOTHING: u8 = 0;
    const CONTROLLERS: u8 = 1;
    const LONGEST_SYSEX: u8 = 2;

    /// The longest SysEx that the engine takes whole.
    static LONGEST: [u8; 8192] = [0x11; 8192];

    /// Sends each block's MIDI back out as it came.
    struct Relay;

    impl Processor for Relay {
        type Layout = AnyLayout;

        fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
            let mut midi_out = block.midi_out;
            midi_out.thru(block.midi);
            Status::Continue
        }
    }

    /// Sends what [`EXTRA`] names.
    struct Flood;

    impl Processor for Flood {
        type Layout = AnyLayout;

        fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
            let mut midi_out = block.midi_out;
            match EXTRA.load(Ordering::Relaxed) {
                CONTROLLERS => {
                    for index in 0..2048_u32 {
                        let words = [0x4020_0000 | (index & 0x7F), index, 0, 0];
                        midi_out.send_packet(Event::new(index / 64, words));
                    }
                }
                LONGEST_SYSEX => {
                    SysEx7::packets(0, &LONGEST, |words| {
                        midi_out.send_packet(Event::new(0, words));
                    });
                }
                _ => {}
            }
            Status::Continue
        }
    }

    /// An effect that takes MIDI and sends it back out, an `aumf`.
    struct Relaying;

    impl Plugin for Relaying {
        const INFO: PluginInfo = PluginInfo {
            id: "dev.hapto.au-relaying",
            midi_output: true,
            ..Listening::INFO
        };
        type Params = Gain;
        type Processor = Relay;

        fn new(_: Gain, _: Parts) -> Self {
            Relaying
        }

        fn activate(&mut self, _: &ProcessSetup) -> Relay {
            Relay
        }
    }

    /// An effect that sends what [`EXTRA`] names, an `aumf`.
    struct Flooding;

    impl Plugin for Flooding {
        const INFO: PluginInfo = PluginInfo {
            id: "dev.hapto.au-flooding",
            midi_output: true,
            ..Listening::INFO
        };
        type Params = Gain;
        type Processor = Flood;

        fn new(_: Gain, _: Parts) -> Self {
            Flooding
        }

        fn activate(&mut self, _: &ProcessSetup) -> Flood {
            Flood
        }
    }

    /// The hosts that the gates run: each protocol and callback through
    /// AudioToolbox, then each callback set in the component itself, which
    /// the packet list's alone reaches, because on macOS 26.3 AudioToolbox
    /// sets both of the component's callbacks.
    const HOSTS: [(Option<MidiProtocol>, MidiOutCallback, bool); 6] = [
        (Some(MidiProtocol::Midi2), MidiOutCallback::EventList, false),
        (Some(MidiProtocol::Midi1), MidiOutCallback::EventList, false),
        (None, MidiOutCallback::PacketList, false),
        (Some(MidiProtocol::Midi2), MidiOutCallback::EventList, true),
        (Some(MidiProtocol::Midi1), MidiOutCallback::EventList, true),
        (None, MidiOutCallback::PacketList, true),
    ];

    /// Opens an instance of `P` for a host that sets `protocol` and
    /// `callback`, through AudioToolbox or `in_component`, and feeds it.
    fn host<P: Plugin>(
        (protocol, callback, in_component): (Option<MidiProtocol>, MidiOutCallback, bool),
    ) -> TestHost<P> {
        let host = TestHost::<P>::new();
        if let Some(protocol) = protocol {
            assert_eq!(host.set_host_protocol(protocol), Ok(()));
        }
        if in_component {
            assert_eq!(host.set_midi_out_in_component(callback, true), Ok(()));
        } else {
            assert_eq!(host.record_midi_out(callback), Ok(()));
        }
        assert_eq!(host.feed(), Ok(()));
        host
    }

    /// Returns how many note-ons and how many SysEx messages `lists` hold,
    /// read from each message's status, whatever packets carry them.
    fn notes_and_sysex(lists: &[MidiOut]) -> (usize, usize) {
        let (mut notes, mut sysex) = (0, 0);
        for list in lists {
            match list {
                MidiOut::EventList { events, .. } => {
                    for event in events {
                        let [kind, status] = [event.words[0] >> 28, event.words[0] >> 20 & 0xF];
                        notes += usize::from(matches!(kind, 2 | 4) && status == 0x9);
                        // A SysEx's whole or starting packet.
                        sysex += usize::from(kind == 3 && status <= 1);
                    }
                }
                MidiOut::PacketList { packets, .. } => {
                    for (_, bytes) in packets {
                        notes += bytes.iter().filter(|&&byte| byte & 0xF0 == 0x90).count();
                        sysex += bytes.iter().filter(|&&byte| byte == 0xF0).count();
                    }
                }
            }
        }
        (notes, sysex)
    }

    #[test]
    fn a_render_that_sends_midi_out_through_the_audio_units_exporter_does_not_allocate() {
        for case in HOSTS {
            let host = host::<Relaying>(case);
            let mut output = Output::new(2, 512);
            let render = |output: &mut Output, frames| {
                assert_eq!(host.midi([0x90, 60, 100], 0), Ok(()), "a note");
                assert_eq!(host.sysex(&[0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7]), Ok(()));
                assert_eq!(host.render_into(output, frames), Ok(()));
            };
            // AudioToolbox sets up what it needs at the first calls, so the
            // instance renders once and is then initialized again.
            assert_eq!(host.initialize(), Ok(()));
            render(&mut output, 512);
            assert_eq!(notes_and_sysex(&host.midi_out()), (1, 1), "{case:?}");
            assert_eq!(host.uninitialize(), Ok(()));
            assert_eq!(host.initialize(), Ok(()));

            assert_no_allocations(
                "renders that send MIDI out through the Audio Units exporter",
                || {
                    for frames in [512, 1, 256] {
                        render(&mut output, frames);
                    }
                },
            );
            assert_eq!(notes_and_sysex(&host.midi_out()), (3, 3), "{case:?}");
            assert_eq!(host.faults(), 0);
        }
    }

    #[test]
    fn renders_that_fill_a_list_or_send_the_longest_sysex_do_not_allocate() {
        for case in HOSTS.into_iter().filter(|&(.., in_component)| in_component) {
            for extra in [CONTROLLERS, LONGEST_SYSEX] {
                let host = host::<Flooding>(case);
                let mut output = Output::new(2, 512);
                EXTRA.store(extra, Ordering::Relaxed);
                assert_eq!(host.initialize(), Ok(()));
                assert_eq!(host.render_into(&mut output, 512), Ok(()));
                let first = host.midi_out();
                assert_eq!(host.uninitialize(), Ok(()));
                assert_eq!(host.initialize(), Ok(()));
                assert_no_allocations("renders that fill a list or send a long SysEx", || {
                    for frames in [512, 64] {
                        assert_eq!(host.render_into(&mut output, frames), Ok(()));
                    }
                });
                EXTRA.store(NOTHING, Ordering::Relaxed);
                let lists = host.midi_out();
                assert_eq!(lists.len(), 2 * first.len(), "{case:?} {extra}");
                if extra == LONGEST_SYSEX {
                    assert_eq!(notes_and_sysex(&lists), (0, 2), "{case:?}");
                }
                assert_eq!(host.faults(), 0);
            }
        }
    }

    /// An effect that names a MIDI-CI identity and sends no MIDI of its own.
    struct Identified;

    impl Plugin for Identified {
        const INFO: PluginInfo = PluginInfo {
            id: "dev.hapto.au-identified",
            ..Listening::INFO
        };
        const MIDI_CI: Option<hapto_ci::Identity> = Some(hapto_ci::Identity {
            manufacturer: [0x7D, 0, 0],
            family: 1,
            model: 1,
            revision: [0, 1, 0, 0],
        });
        type Params = Gain;
        type Processor = super::Silent;

        fn new(_: Gain, _: Parts) -> Self {
            Identified
        }

        fn activate(&mut self, _: &ProcessSetup) -> super::Silent {
            super::Silent
        }
    }

    /// Returns a Discovery, as packets of the first group at frame 0.
    fn discovery() -> Vec<Event> {
        discovery_from(0x0A1B2C3)
    }

    /// Returns a Discovery from the initiator whose MUID is `from`, as
    /// packets of the first group at frame 0.
    fn discovery_from(from: u32) -> Vec<Event> {
        use hapto_ci::{Address, Body, Categories, Discovery, Identity, Message, Muid};
        let message = Message::new(
            0,
            Address::FunctionBlock,
            Muid::new(from).expect("28 bits"),
            Muid::BROADCAST,
            Body::Discovery(Discovery {
                identity: Identity::default(),
                categories: Categories::PROFILES,
                max_sysex: 4096,
                output_path: 0,
            }),
        );
        let mut bytes = Vec::new();
        message.write(&mut bytes).expect("a message");
        let mut packets = Vec::new();
        SysEx7::packets(0, &bytes, |words| packets.push(Event::new(0, words)));
        packets
    }

    #[test]
    fn the_renders_that_take_a_discovery_and_send_the_reply_do_not_allocate() {
        for case in [HOSTS[0], HOSTS[4], HOSTS[5]] {
            let host = host::<Identified>(case);
            let mut output = Output::new(2, 512);
            let protocol = case.0.unwrap_or(MidiProtocol::Midi1);
            let discovery = discovery();
            // A first round outside the gate, so that AudioToolbox and the
            // responder set up what they need.
            assert_eq!(host.initialize(), Ok(()));
            assert_eq!(host.midi_list(protocol, &discovery), Ok(()));
            assert_eq!(host.render_into(&mut output, 512), Ok(()));
            host.tick();
            assert_eq!(host.render_into(&mut output, 512), Ok(()));
            // The reply, and the Discovery that the plugin sends when it
            // starts, once for the instance.
            assert_eq!(notes_and_sysex(&host.midi_out()), (0, 2), "{case:?}");
            assert_eq!(host.uninitialize(), Ok(()));
            assert_eq!(host.initialize(), Ok(()));
            assert_eq!(host.midi_list(protocol, &discovery), Ok(()));
            assert_no_allocations("the render that takes a Discovery", || {
                assert_eq!(host.render_into(&mut output, 512), Ok(()));
            });
            host.tick();
            assert_no_allocations("the render that sends the reply", || {
                assert_eq!(host.render_into(&mut output, 512), Ok(()));
            });
            assert_eq!(notes_and_sysex(&host.midi_out()), (0, 1), "{case:?}");
            assert_eq!(host.faults(), 0);
        }
    }

    #[test]
    fn renders_that_send_a_burst_of_replies_a_budget_at_a_time_do_not_allocate() {
        let burst: Vec<Event> = (1..=30)
            .flat_map(|index| discovery_from(0x0A1B_2C00 + index))
            .collect();
        for case in [HOSTS[0], HOSTS[4], HOSTS[5]] {
            let host = host::<Identified>(case);
            let mut output = Output::new(2, 512);
            let protocol = case.0.unwrap_or(MidiProtocol::Midi1);
            // A first round outside the gate, as above.
            assert_eq!(host.initialize(), Ok(()));
            assert_eq!(host.midi_list(protocol, &burst), Ok(()));
            assert_eq!(host.render_into(&mut output, 512), Ok(()));
            host.tick();
            for _ in 0..2 {
                assert_eq!(host.render_into(&mut output, 512), Ok(()));
            }
            // The replies, and the Discovery that the plugin sends when it
            // starts.
            assert_eq!(notes_and_sysex(&host.midi_out()), (0, 31), "{case:?}");
            assert_eq!(host.uninitialize(), Ok(()));
            assert_eq!(host.initialize(), Ok(()));
            assert_eq!(host.midi_list(protocol, &burst), Ok(()));
            assert_no_allocations("the render that takes 30 Discoveries", || {
                assert_eq!(host.render_into(&mut output, 512), Ok(()));
            });
            host.tick();
            // Each render sends what fits the budget, 16 replies of six
            // packets, and leaves the rest for the next.
            let mut sent = Vec::new();
            for _ in 0..2 {
                assert_no_allocations("a render that sends replies and leaves some", || {
                    assert_eq!(host.render_into(&mut output, 512), Ok(()));
                });
                sent.push(notes_and_sysex(&host.midi_out()));
            }
            assert_eq!(sent, [(0, 16), (0, 14)], "{case:?}");
            assert_eq!(host.faults(), 0);
        }
    }

    /// The host's render notification, which counts the calls at `data`.
    unsafe extern "C-unwind" fn notified(
        data: NonNull<c_void>,
        _flags: NonNull<AudioUnitRenderActionFlags>,
        _time: NonNull<AudioTimeStamp>,
        _bus: u32,
        _frames: u32,
        _list: *mut AudioBufferList,
    ) -> i32 {
        // SAFETY: the test's own count, which outlives the instance.
        unsafe { *data.cast::<u32>().as_mut() += 1 };
        0
    }

    #[test]
    fn a_render_through_the_audio_units_exporter_does_not_allocate() {
        let mut notifications = 0_u32;
        let host = TestHost::<Reading>::new();
        assert_eq!(host.feed(), Ok(()), "fed with 0.25");
        let count = NonNull::from(&mut notifications).cast().as_ptr();
        // SAFETY: an open instance, and a count that outlives it.
        let status = unsafe { AudioUnitAddRenderNotify(host.unit(), Some(notified), count) };
        assert_eq!(status, 0, "notified");

        let gain = host_id("gain");
        let between = || {
            assert_eq!(host.midi([0x90, 60, 100], 0), Ok(()), "a note");
            assert_eq!(host.set_parameter(gain, 0.25), Ok(()), "a write");
            assert_eq!(host.parameter(gain), Ok(0.25), "a read");
        };
        // The host's buffers, made before the gate.
        let mut output = Output::new(2, 512);

        // AudioToolbox sets up what it needs at a unit's first calls, so the
        // instance renders once and is then initialized again for the gate.
        assert_eq!(host.initialize(), Ok(()));
        between();
        assert_eq!(host.render_into(&mut output, 512), Ok(()));
        assert_eq!(host.uninitialize(), Ok(()));
        assert_eq!(host.initialize(), Ok(()));

        assert_no_allocations(
            "renders through the Audio Units exporter, the first after Initialize on",
            || {
                for frames in [512, 1, 256] {
                    between();
                    assert_eq!(host.render_into(&mut output, frames), Ok(()));
                }
            },
        );
        assert_eq!(output.channel(0)[0], 0.26, "the input and the note");
        drop(host);
        assert_eq!(notifications, 2 * 4, "before and after each render");
    }
}

/// A plugin whose factory presets MIDI Program Change loads.
#[cfg(all(feature = "cabi", feature = "test-host"))]
struct Programmed;

#[cfg(all(feature = "cabi", feature = "test-host"))]
impl Plugin for Programmed {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.programmed",
        ..Listening::INFO
    };
    const PRESETS: hapto_host::Presets = hapto_host::Presets::new(&[
        hapto_host::Preset::new(
            "Low",
            r#"{"haptoStateVersion":1,"parameters":{"gain":0.1}}"#,
        ),
        hapto_host::Preset::new(
            "High",
            r#"{"haptoStateVersion":1,"parameters":{"gain":0.9}}"#,
        )
        .with_program(129, hapto_host::midi::Program::number(3)),
    ])
    .with_program_change();
    type Params = Gain;
    type Processor = Silent;

    fn new(_: Gain, _: Parts) -> Self {
        Programmed
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

#[cfg(all(feature = "cabi", feature = "test-host"))]
#[test]
fn a_block_with_a_program_change_does_not_allocate() {
    use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};

    let host = TestHost::<Programmed>::new();
    assert_eq!(host.activate(48_000.0, 256, Width::STEREO), Ok(()));
    let packet = |frame, word| HaptoPacket {
        frame,
        words: [word, 0, 0, 0],
    };
    // Bank 129 as bank select's halves, 1 and 1, then program 3, as MIDI 1.0
    // on the first channel.
    let midi_in = [
        packet(0, 0x20B0_0001),
        packet(0, 0x20B0_2001),
        packet(1, 0x20C0_0200),
    ];
    let mut out = [HaptoPacket::NONE; 16];
    let (mut left, mut right) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    assert_no_allocations("blocks with a program change", || {
        for _ in 0..4 {
            let midi = MidiBlock {
                midi_in: &midi_in,
                midi_out: &mut out,
                midi_1_out: true,
                midi_in_dropped: 0,
            };
            host.process_with_midi(&mut [&mut left[..], &mut right[..]], 256, midi);
        }
    });
    // The next tick loads the preset that the block asked for.
    host.idle();
    assert_eq!(host.get(0), f64::from(0.9_f32), "the gain is 0 to 1");
    assert_eq!(host.faults(), 0);
}
