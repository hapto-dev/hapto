//! Property Exchange through the C interface, for a plugin that names a
//! MIDI-CI identity, with the crate's initiator on the other side:
//! - The Reply to Discovery announces it, and the plugin serves
//!   `ResourceList`, `DeviceInfo` from its `PluginInfo`, and `ChannelList` from
//!   its profiles, each reply at frame 0.
//! - A subscription to `ChannelList` gets a notify at the tick after the
//!   plugin turns its profile off itself, and a Get then shows the change.
//! - A reply larger than one block's room for replies goes out over several
//!   blocks, in order, and the blocks continue until it has.
//! - A plugin with an empty vendor names itself as the manufacturer, and one
//!   without a name or a version is "Unnamed" at "0.0.0".
//! - A Set whose second chunk never comes ends with NAK 0x42 three seconds
//!   later on the engine's clock.
//! - A plugin whose factory presets turn Program Change on serves them as
//!   `ProgramList`, in pages, and `ChannelList` has the one entry of a device
//!   in Mode 1, which links to it. Without Program Change it serves neither.
//! - A plugin that lists its own programs serves them, with its own current
//!   program, a subscriber of `ProgramList` hears when the list grows, and
//!   bank select and Program Change select one through the plugin.
//! - The current program follows a preset that Program Change or the
//!   plugin's library loads, which a subscriber of `ChannelList` hears of,
//!   while one of `ProgramList` doesn't. A factory preset that the user
//!   modified stays the current program, and a user's preset, even one with
//!   a factory preset's name, is none.
//! - A plugin's controllers reach the controller lists from its
//!   `CONTROLLERS`, from each registered controller that it ties to a
//!   parameter, titled, resting and stepped as the parameter is, with a
//!   choice's labels in `CtrlMapList`, and from its per-note controllers.
//!   `AllCtrlList` lists them on channels 1 to 16, and `ChannelList` links
//!   `ChCtrlList`. A plugin that adds a controller at run time is served it,
//!   and a subscriber hears of it. A plugin without controllers serves no
//!   controller list.
//! - A controller without a default has none in either list, whether the
//!   plugin declares it so or removes its default at run time, which a
//!   subscriber hears of. The conformance suite passes such a plugin.

#![cfg(all(feature = "cabi", feature = "test-host"))]

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::Duration;

use hapto_ci::conformance::{self, Outcome, Port};
use hapto_ci::property::{Command, Header, status};
use hapto_ci::{
    Address, Body, Categories, Discovery, Identity, Initiator, Message, Muid, Offer, ProfileChange,
    ProfileId, PropertyChunk, PropertyEvent, PropertyReply, nak,
};
use hapto_host::cabi::{HaptoPacket, MidiBlock, STATUS_CONTINUE, TestHost};
use hapto_host::ci::{BankPc, Programs};
use hapto_host::ci::{ControllerMessage, Controllers};
use hapto_host::layout::Width;
use hapto_host::midi::Program;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, Preset, PresetLibrary, PresetRef, Presets,
    ProcessSetup, Processor, Status,
};
use hapto_host::{ListedController, NoteController, RegisteredController};
use hapto_params::{
    Bool, BoolDecl, Choice, ChoiceDecl, Choices, Declarer, Float, FloatDecl, Params,
};
use hapto_ump::{Event, SysEx7, SysExJoin};
use serde_json::{Value, json};

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const FRAMES: usize = 32;

const INFO: PluginInfo = PluginInfo {
    name: "Upright",
    vendor: "Hapto Tests",
    url: "",
    email: "",
    description: "",
    version: "1.2.3",
    id: "dev.hapto.pe-upright",
    vst3_class_id: [0; 16],
    au_codes: AuCodes {
        subtype: *b"Prpx",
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

const IDENTITY: Option<Identity> = Some(Identity {
    manufacturer: [0x7D, 0, 0],
    family: 0x0101,
    model: 3,
    revision: [1, 2, 3, 0],
});

thread_local! {
    /// Set to have an [`Upright`] turn its profile off in its next idle, on
    /// the test's own thread, which ticks the plugin. Tests run in parallel,
    /// so a shared flag would turn off another test's profile.
    static TURN_OFF: Cell<bool> = const { Cell::new(false) };
}

/// A piano with the Piano Profile on channel 1, which it can turn off
/// itself.
struct Upright {
    on: bool,
}

impl Plugin for Upright {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Silent;

    fn new(_: (), _: Parts) -> Self {
        Upright { on: true }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn idle(&mut self) {
        if TURN_OFF.replace(false) {
            self.on = false;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.on = change.on;
    }
}

/// 6,000 letters, so that `DeviceInfo`, which gives the name three times,
/// takes five chunks of 4,096 bytes, more than three blocks' room for
/// replies.
const LONG: &str = match std::str::from_utf8(&[b'a'; 6_000]) {
    Ok(name) => name,
    Err(_) => panic!("ASCII"),
};

/// A plugin whose name is [`LONG`] and whose vendor is empty.
struct Long;

impl Plugin for Long {
    const INFO: PluginInfo = PluginInfo {
        name: LONG,
        vendor: "",
        id: "dev.hapto.pe-long",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Silent;

    fn new(_: (), _: Parts) -> Self {
        Long
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

/// A plugin without a name, a vendor or a version.
struct Nameless;

impl Plugin for Nameless {
    const INFO: PluginInfo = PluginInfo {
        name: "",
        vendor: "",
        version: "",
        id: "dev.hapto.pe-nameless",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Silent;

    fn new(_: (), _: Parts) -> Self {
        Nameless
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

/// The block of a preset of a plugin without parameters.
const EMPTY: &str = r#"{"haptoStateVersion":1,"parameters":{}}"#;

/// Three factory presets, the last in bank 129 at program 3.
const FACTORY: &[Preset] = &[
    Preset::new("Grand", EMPTY).with_category("Piano"),
    Preset::new("Upright", EMPTY).with_category("Piano"),
    Preset::new("Pad", EMPTY).with_program(129, Program::number(3)),
];

thread_local! {
    /// The factory preset that a [`Presetted`] loads through its library in
    /// its next idle.
    static LOAD: Cell<Option<&'static str>> = const { Cell::new(None) };
    /// The level that a [`Presetted`] sets in its next idle, as a user's
    /// turn of a knob.
    static LEVEL: Cell<Option<f32>> = const { Cell::new(None) };
    /// The folder where a [`Presetted`] saves the user's preset "Upright" in
    /// its next idle.
    static SAVE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// Whether a [`Presetted`]'s current preset was modified, as its last
    /// idle found it.
    static MODIFIED: Cell<Option<bool>> = const { Cell::new(None) };
    /// The instrument pack that a [`Packs`] finds in its next idle.
    static FOUND: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// A plugin's one parameter, which the presets leave alone.
struct Tone {
    level: Float,
}

impl Params for Tone {
    fn declare(p: &mut Declarer) -> Self {
        Tone {
            level: p.add(FloatDecl::new("level", "Level", 0.0..=1.0, 0.5)),
        }
    }
}

/// A plugin whose factory presets MIDI Program Change loads.
struct Presetted {
    tone: Tone,
    parts: Parts,
}

impl Presetted {
    fn presets(&self) -> &PresetLibrary {
        self.parts.presets()
    }
}

impl Plugin for Presetted {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.pe-presetted",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    const PRESETS: Presets = Presets::new(FACTORY).with_program_change();
    type Params = Tone;
    type Processor = Silent;

    fn new(tone: Tone, parts: Parts) -> Self {
        Presetted { tone, parts }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn idle(&mut self) {
        if let Some(name) = LOAD.take() {
            let loaded = self.presets().load(&PresetRef::Factory(name.into()));
            assert!(loaded.is_ok(), "{loaded:?}");
        }
        if let Some(level) = LEVEL.take() {
            self.parts.ui().write(&self.tone.level, level);
        }
        if let Some(folder) = SAVE.take() {
            self.presets().set_folder(folder);
            let saved = self.presets().save("Upright");
            assert!(saved.is_ok(), "{saved:?}");
        }
        MODIFIED.set(self.presets().current().map(|current| current.modified));
    }
}

/// A plugin with the same factory presets, which Program Change doesn't
/// load.
struct Unswitched;

impl Plugin for Unswitched {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.pe-unswitched",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    const PRESETS: Presets = Presets::new(FACTORY);
    type Params = ();
    type Processor = Silent;

    fn new(_: (), _: Parts) -> Self {
        Unswitched
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

/// A piano that lists the instrument packs that it finds, as programs of
/// bank 2, and plays the one that it selected last, at first the second.
struct Packs {
    packs: Vec<String>,
    loaded: Option<usize>,
}

impl Plugin for Packs {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.pe-packs",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Silent;

    fn new(_: (), _: Parts) -> Self {
        Packs {
            packs: vec!["Concert grand".into(), "Felt upright".into()],
            loaded: Some(1),
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn idle(&mut self) {
        if let Some(pack) = FOUND.take() {
            self.packs.push(pack);
        }
    }

    fn programs(&self, programs: &mut Programs, _factory: Option<usize>) {
        for (program, pack) in (0..).zip(&self.packs) {
            let bank_pc = BankPc::new(2, program).expect("7 bits");
            programs
                .push(pack, bank_pc)
                .category("Piano")
                .category("Sampled");
        }
        if let Some(place) = self.loaded {
            programs.set_current(place);
        }
    }

    fn select_program(&mut self, place: usize) -> Option<usize> {
        self.loaded = Some(place);
        None
    }
}

struct Silent;

impl Processor for Silent {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, _: Block<'_, Self::Layout>) -> Status {
        Status::Sleep
    }
}

/// Where the initiator sends its messages in [`Session::send`].
type Out<'a> = &'a mut dyn FnMut(u8, &[u8]);

/// A plugin and the crate's initiator, which have found each other.
struct Session<P: Plugin> {
    host: TestHost<P>,
    initiator: Initiator,
    device: Muid,
}

impl<P: Plugin> Session<P> {
    /// Activates `P` and discovers it from an initiator of Property
    /// Exchange that takes 4,096 bytes.
    fn new() -> Session<P> {
        let host = TestHost::<P>::new();
        assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
        let me = Discovery {
            identity: Identity::default(),
            categories: Categories::PROPERTY_EXCHANGE,
            max_sysex: 4096,
            output_path: 0,
        };
        let initiator = Initiator::new(me, 0xDA3).expect("a Discovery");
        let mut session = Session {
            host,
            initiator,
            device: Muid::BROADCAST,
        };
        session.send(|initiator, out| initiator.discovery(0, out));
        let found = session.initiator.discovered()[0];
        assert!(
            found
                .device
                .categories
                .contains(Categories::PROPERTY_EXCHANGE)
        );
        session.device = found.muid;
        let device = session.device;
        session.send(|initiator, out| initiator.inquire_properties(0, device, out));
        session.initiator.property_events().for_each(drop);
        session
    }

    /// Plays a block with what `send` has the initiator send, runs the
    /// plugin's tick, and plays blocks until one sends nothing, passing what
    /// they send to the initiator. Returns the statuses of the blocks after
    /// the tick.
    fn send(&mut self, send: impl FnOnce(&mut Initiator, &mut Out<'_>)) -> Vec<u32> {
        let mut packets = Vec::new();
        let mut keep = |group: u8, bytes: &[u8]| {
            SysEx7::packets(group, bytes, |words| {
                packets.push(HaptoPacket { frame: 0, words });
            });
        };
        let mut out: Out<'_> = &mut keep;
        send(&mut self.initiator, &mut out);
        self.play_and_answer(&packets)
    }

    /// Plays a block with `packets`, runs the plugin's tick, and plays
    /// blocks as [`Session::send`] does.
    fn play_and_answer(&mut self, packets: &[HaptoPacket]) -> Vec<u32> {
        self.play(packets);
        let mut statuses = Vec::new();
        loop {
            self.host.idle();
            let (status, out) = self.play(&[]);
            statuses.push(status);
            if out.is_empty() {
                return statuses;
            }
            let mut join = SysExJoin::with_room(4096);
            for packet in out {
                assert_eq!(packet.frame, 0, "a reply at frame 0");
                if let Some(message) = join.push(&Event::new(0, packet.words)).whole {
                    let bytes = message.data().to_vec();
                    self.initiator
                        .receive(message.group, &bytes, &mut |_, _: &[u8]| {});
                }
            }
        }
    }

    /// Plays one block with the packets of `message`, runs the plugin's
    /// tick, and returns the messages that the next block sends.
    fn exchange(&mut self, message: Option<Message<'_>>) -> Vec<Vec<u8>> {
        let mut packets = Vec::new();
        if let Some(message) = message {
            let mut bytes = Vec::new();
            message.write(&mut bytes).expect("a message");
            SysEx7::packets(0, &bytes, |words| {
                packets.push(HaptoPacket { frame: 0, words });
            });
        }
        self.play(&packets);
        self.host.idle();
        let (_, out) = self.play(&[]);
        let mut join = SysExJoin::with_room(4096);
        out.iter()
            .filter_map(|packet| {
                let whole = join.push(&Event::new(0, packet.words)).whole?;
                Some(whole.data().to_vec())
            })
            .collect()
    }

    /// Plays one block with `midi_in`, and returns its status and what came
    /// out.
    fn play(&self, midi_in: &[HaptoPacket]) -> (u32, Vec<HaptoPacket>) {
        let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
        let mut out = vec![HaptoPacket::NONE; 4096];
        let midi = MidiBlock {
            midi_in,
            midi_out: &mut out,
            midi_1_out: false,
            midi_in_dropped: 0,
        };
        let (status, sent) =
            self.host
                .process_with_midi(&mut [&mut left[..], &mut right[..]], FRAMES, midi);
        (status, out[..sent].to_vec())
    }

    /// Gets `resource`, and returns the reply.
    fn get(&mut self, resource: &str) -> PropertyReply {
        self.get_with(&Header::request(resource))
    }

    /// Sends a Get with `header`, and returns the reply.
    fn get_with(&mut self, header: &Header) -> PropertyReply {
        let device = self.device;
        self.send(|initiator, out| {
            initiator.get(0, device, header, out).expect("room");
        });
        self.reply()
    }

    /// Starts a subscription with `header`, and returns its id.
    fn subscribe(&mut self, header: &Header) -> String {
        let device = self.device;
        self.send(|initiator, out| {
            initiator.subscribe(0, device, header, out).expect("room");
        });
        let reply = self.reply();
        assert_eq!(reply.header.status, Some(status::OK), "{reply:?}");
        reply.header.subscribe_id.expect("a subscription id")
    }

    /// Returns the subscription id of each update since the last call.
    fn updates(&mut self) -> Vec<String> {
        self.initiator
            .property_events()
            .map(|event| match event {
                PropertyEvent::Update(update) => {
                    update.header.subscribe_id.expect("a subscription id")
                }
                other => panic!("not an update: {other:?}"),
            })
            .collect()
    }

    /// Returns the one event, a reply.
    fn reply(&mut self) -> PropertyReply {
        let events: Vec<PropertyEvent> = self.initiator.property_events().collect();
        match events.as_slice() {
            [PropertyEvent::Reply(reply)] => reply.clone(),
            other => panic!("not one reply: {other:?}"),
        }
    }
}

/// The conformance suite's port to the plugin.
impl<P: Plugin> Port for Session<P> {
    /// Plays a block with `sysex`, runs the plugin's tick, and plays blocks
    /// until one sends nothing.
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        let mut packets = Vec::new();
        SysEx7::packets(group, sysex, |words| {
            packets.push(HaptoPacket { frame: 0, words });
        });
        self.play(&packets);
        let mut join = SysExJoin::with_room(4096);
        loop {
            self.host.idle();
            let (_, out) = self.play(&[]);
            if out.is_empty() {
                return;
            }
            for packet in out {
                if let Some(message) = join.push(&Event::new(0, packet.words)).whole {
                    replies.push((message.group, message.data().to_vec()));
                }
            }
        }
    }
}

/// Returns the header of a request of `ProgramList`'s one collection.
fn programs_header() -> Header {
    let mut header = Header::request("ProgramList");
    header.res_id = Some("programs".into());
    header
}

/// Returns the start of a subscription with `header`.
fn start(mut header: Header) -> Header {
    header.command = Some(Command::Start);
    header
}

/// Returns `ChannelList`'s one entry for a plugin in Mode 1, with the
/// current program's title and `bankPC`, if any.
fn mode_one(current: Option<(&str, [u8; 3])>) -> Value {
    let mut entry = json!({
        "title": "Channels 1 to 16",
        "channel": 1,
        "clusterChannelStart": 1,
        "clusterLength": 16,
        "clusterMidiMode": 1,
        "links": [{"resource": "ProgramList", "resId": "programs", "title": "Programs"}],
    });
    if let Some((title, bank_pc)) = current {
        entry["programTitle"] = json!(title);
        entry["bankPC"] = json!(bank_pc);
    }
    entry
}

/// Returns the MIDI 1.0 packets of a bank select of `bank` and a Program
/// Change to `program`, 0 to 127, on the first channel.
fn program_change(bank: u16, program: u8) -> [HaptoPacket; 3] {
    let packet = |word: u32| HaptoPacket {
        frame: 0,
        words: [word, 0, 0, 0],
    };
    [
        packet(0x20B0_0000 | u32::from(bank >> 7)),
        packet(0x20B0_2000 | u32::from(bank & 0x7F)),
        packet(0x20C0_0000 | u32::from(program) << 8),
    ]
}

/// Returns a reply's data as JSON.
fn json(reply: &PropertyReply) -> Value {
    assert_eq!(reply.header.status, Some(status::OK), "{reply:?}");
    serde_json::from_slice(&reply.data).expect("JSON")
}

#[test]
fn the_plugin_serves_its_resources_from_what_hapto_knows() {
    let mut session = Session::<Upright>::new();
    let list = json(&session.get("ResourceList"));
    let names: Vec<&str> = list
        .as_array()
        .expect("a list")
        .iter()
        .map(|entry| entry["resource"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, ["DeviceInfo", "ChannelList"]);
    assert_eq!(
        json(&session.get("DeviceInfo")),
        json!({
            "manufacturerId": [0x7D, 0, 0],
            "familyId": [1, 2],
            "modelId": [3, 0],
            "versionId": [1, 2, 3, 0],
            "manufacturer": "Hapto Tests",
            "family": "Upright",
            "model": "Upright",
            "version": "1.2.3",
        })
    );
    assert_eq!(
        json(&session.get("ChannelList")),
        json!([{"title": "Channel 1", "channel": 1}])
    );
    assert_eq!(session.host.faults(), 0);
}

#[test]
fn a_subscription_follows_the_plugin_turning_its_profile_off() {
    let mut session = Session::<Upright>::new();
    let device = session.device;
    session.send(|initiator, out| {
        initiator
            .subscribe(0, device, &Header::request("ChannelList"), out)
            .expect("room");
    });
    assert!(session.reply().header.subscribe_id.is_some());
    TURN_OFF.set(true);
    // The tick that runs the plugin's idle reads its offers and notifies.
    session.send(|_, _| {});
    let events: Vec<PropertyEvent> = session.initiator.property_events().collect();
    let [PropertyEvent::Update(update)] = events.as_slice() else {
        panic!("not one update: {events:?}");
    };
    assert_eq!(update.header.command, Some(Command::Notify));
    assert_eq!(json(&session.get("ChannelList")), json!([]));
}

#[test]
fn a_reply_past_a_block_s_room_goes_out_over_blocks_that_continue_until_it_has() {
    let mut session = Session::<Long>::new();
    let device = session.device;
    let statuses = session.send(|initiator, out| {
        initiator
            .get(0, device, &Header::request("DeviceInfo"), out)
            .expect("room");
    });
    // Five chunks of up to 4,096 bytes take four blocks' room, and the
    // block after them sends nothing. Each block continues while a chunk
    // waits.
    assert_eq!(statuses.len(), 5, "{statuses:?}");
    assert!(
        statuses[..3]
            .iter()
            .all(|&status| status == STATUS_CONTINUE),
        "{statuses:?}"
    );
    let info = json(&session.reply());
    assert_eq!(
        (info["model"].as_str(), info["family"].as_str()),
        (Some(LONG), Some(LONG))
    );
    assert_eq!(info["manufacturer"], LONG, "the name for an empty vendor");
    assert_eq!(session.host.faults(), 0);
}

#[test]
fn a_plugin_without_a_name_or_a_version_is_unnamed_at_0_0_0() {
    let mut session = Session::<Nameless>::new();
    let info = json(&session.get("DeviceInfo"));
    for key in ["manufacturer", "family", "model"] {
        assert_eq!(info[key], "Unnamed", "{key}");
    }
    assert_eq!(info["version"], "0.0.0");
}

#[test]
fn a_set_that_stops_ends_three_seconds_later_on_the_engine_s_clock() {
    let mut session = Session::<Upright>::new();
    let first = PropertyChunk {
        request: 5,
        header: br#"{"resource":"DeviceInfo"}"#,
        chunks: 2,
        chunk: 1,
        data: b"{",
    };
    let set = Message::new(
        0,
        Address::FunctionBlock,
        session.initiator.muid(),
        session.device,
        Body::PropertySet(first),
    );
    assert!(session.exchange(Some(set)).is_empty(), "the Set waits");
    std::thread::sleep(Duration::from_millis(3_100));
    let sent = session.exchange(None);
    let [nak] = sent.as_slice() else {
        panic!("not one message: {sent:?}");
    };
    let Body::Nak(timeout) = Message::read(0, nak).expect("a message").body else {
        panic!("not a NAK");
    };
    assert_eq!(
        (timeout.original, timeout.status, timeout.details[0]),
        (0x36, nak::TIMEOUT, 5)
    );
}

#[test]
fn a_plugin_whose_factory_presets_take_program_change_serves_them_as_program_list() {
    let mut session = Session::<Presetted>::new();
    let list = json(&session.get("ResourceList"));
    assert_eq!(
        list[2],
        json!({
            "resource": "ProgramList",
            "canSubscribe": true,
            "encodings": ["ASCII", "Mcoded7", "zlib+Mcoded7"],
        })
    );
    let reply = session.get_with(&programs_header());
    assert_eq!(reply.header.total_count, Some(3));
    assert_eq!(
        json(&reply),
        json!([
            {"title": "Grand", "bankPC": [0, 0, 0], "category": ["Piano"]},
            {"title": "Upright", "bankPC": [0, 0, 1], "category": ["Piano"]},
            {"title": "Pad", "bankPC": [1, 1, 2]},
        ])
    );
    let mut page = programs_header();
    page.offset = Some(1);
    page.limit = Some(1);
    let reply = session.get_with(&page);
    assert_eq!(reply.header.total_count, Some(3));
    assert_eq!(json(&reply)[0]["title"], "Upright");
    // No preset has loaded yet, so no program is current.
    assert_eq!(json(&session.get("ChannelList")), json!([mode_one(None)]));
    assert_eq!(session.host.faults(), 0);
}

#[test]
fn a_plugin_whose_presets_don_t_take_program_change_serves_no_program_list() {
    let mut session = Session::<Unswitched>::new();
    let list = json(&session.get("ResourceList"));
    assert_eq!(list.as_array().map(Vec::len), Some(2));
    assert_eq!(json(&session.get("ChannelList")), json!([]));
    let reply = session.get_with(&programs_header());
    assert_eq!(reply.header.status, Some(status::NOT_FOUND));
}

#[test]
fn a_plugin_that_lists_its_own_programs_serves_them_and_its_subscribers_hear_of_more() {
    let mut session = Session::<Packs>::new();
    let programs = session.subscribe(&{
        let mut start = programs_header();
        start.command = Some(Command::Start);
        start
    });
    assert_eq!(
        json(&session.get_with(&programs_header())),
        json!([
            {"title": "Concert grand", "bankPC": [0, 2, 0], "category": ["Piano", "Sampled"]},
            {"title": "Felt upright", "bankPC": [0, 2, 1], "category": ["Piano", "Sampled"]},
        ])
    );
    assert_eq!(
        json(&session.get("ChannelList")),
        json!([mode_one(Some(("Felt upright", [0, 2, 1])))])
    );
    FOUND.set(Some("Honky-tonk".into()));
    session.send(|_, _| {});
    assert_eq!(session.updates(), [programs]);
    let reply = session.get_with(&programs_header());
    assert_eq!(reply.header.total_count, Some(3));
    assert_eq!(json(&reply)[2]["title"], "Honky-tonk");
    // Program 3 of bank 2 selects the new pack through the plugin, and
    // ChannelList names it.
    session.play_and_answer(&program_change(2, 2));
    assert_eq!(
        json(&session.get("ChannelList")),
        json!([mode_one(Some(("Honky-tonk", [0, 2, 2])))])
    );
    assert_eq!(session.host.faults(), 0);
}

#[test]
fn the_current_program_follows_a_preset_that_program_change_or_the_library_loads() {
    let mut session = Session::<Presetted>::new();
    let mut start = Header::request("ChannelList");
    start.command = Some(Command::Start);
    let channels = session.subscribe(&start);
    let mut start = programs_header();
    start.command = Some(Command::Start);
    session.subscribe(&start);
    // Bank select and Program Change, as an initiator sends them from
    // ProgramList's `bankPC`, load "Pad" at the next tick.
    session.play_and_answer(&program_change(129, 2));
    assert_eq!(session.updates(), [channels.as_str()]);
    assert_eq!(
        json(&session.get("ChannelList")),
        json!([mode_one(Some(("Pad", [1, 1, 2])))])
    );
    LOAD.set(Some("Upright"));
    session.send(|_, _| {});
    assert_eq!(session.updates(), [channels.as_str()]);
    assert_eq!(
        json(&session.get("ChannelList")),
        json!([mode_one(Some(("Upright", [0, 0, 1])))])
    );
    session.send(|_, _| {});
    assert_eq!(session.updates(), Vec::<String>::new());
    assert_eq!(session.host.faults(), 0);
}

#[test]
fn a_modified_factory_preset_stays_the_current_program_and_a_user_preset_is_none() {
    let mut session = Session::<Presetted>::new();
    let channels = session.subscribe(&start(Header::request("ChannelList")));
    LOAD.set(Some("Upright"));
    session.send(|_, _| {});
    assert_eq!(session.updates(), [channels.as_str()]);
    let upright = json!([mode_one(Some(("Upright", [0, 0, 1])))]);
    // The user turns the level, so the preset is modified, and it stays
    // the current program, which no subscriber hears of.
    LEVEL.set(Some(0.9));
    session.send(|_, _| {});
    session.send(|_, _| {});
    assert_eq!(MODIFIED.get(), Some(true));
    assert_eq!(session.updates(), Vec::<String>::new());
    assert_eq!(json(&session.get("ChannelList")), upright);
    // The user saves the sound as their own "Upright", which becomes the
    // current preset, and is no program.
    let folder =
        std::env::temp_dir().join(format!("hapto-pe-user-programs-{}", std::process::id()));
    SAVE.set(Some(folder.clone()));
    session.send(|_, _| {});
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(session.updates(), [channels.as_str()]);
    assert_eq!(json(&session.get("ChannelList")), json!([mode_one(None)]));
    assert_eq!(session.host.faults(), 0);
}

/// The lid of a [`Knobs`] piano, a choice of three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lid {
    Closed,
    Half,
    Open,
}

impl Choices for Lid {
    const LABELS: &'static [&'static str] = &["Closed", "Half", "Open"];

    fn from_index(index: usize) -> Self {
        match index {
            0 => Lid::Closed,
            1 => Lid::Half,
            _ => Lid::Open,
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// The parameters that a [`Knobs`] piano ties registered controllers to: a
/// float in a group, a choice and a bool.
struct KnobParams {
    _hardness: Float,
    _lid: Choice<Lid>,
    _una_corda: Bool,
}

impl Params for KnobParams {
    fn declare(p: &mut Declarer) -> Self {
        KnobParams {
            _hardness: p
                .add(FloatDecl::new("hardness", "Hardness", 0.0..=1.0, 0.25).with_group("Hammers")),
            _lid: p.add(ChoiceDecl::new("lid", "Lid", Lid::Half)),
            _una_corda: p.add(BoolDecl::new("una_corda", "Una corda", false)),
        }
    }
}

thread_local! {
    /// Set to have a [`Knobs`] piano add a knob of its patch in its next
    /// idle.
    static KNOB: Cell<bool> = const { Cell::new(false) };
    /// The channel, from 0, at which a [`Knobs`] piano offers the Piano
    /// Profile, and whether it is on, or `None` for no offer.
    static PIANO_AT: Cell<Option<(u8, bool)>> = const { Cell::new(None) };
}

/// A piano that names its sustain pedal, a room of two labels, a volume of
/// 14 bits and one of the Piano Profile's settings, ties three registered
/// controllers to its parameters, reads two per-note controllers, and adds
/// a knob of its patch once one loads.
struct Knobs {
    knob: bool,
}

impl Plugin for Knobs {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.pe-knobs",
        note_controllers: &[
            NoteController::registered(12),
            NoteController::assignable(74, "Vibrato").with_default(0.5),
        ],
        registered_controllers: &[
            RegisteredController::new(0x41, 1, "hardness"),
            RegisteredController::new(0x41, 2, "lid"),
            RegisteredController::new(0x41, 3, "una_corda"),
        ],
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    const CONTROLLERS: &'static [ListedController] = &[
        ListedController::control_change(80, "Room")
            .with_labels(&["Small", "Hall"])
            .with_default(1.0),
        ListedController::control_change(64, "Sustain")
            .momentary()
            .with_priority(1)
            .with_group("Pedals"),
        ListedController::control_change_14(7, 39, "Volume").with_default(0.5),
        // The Piano Profile claims its bank, 0x41.
        ListedController::registered(0x41, 0x10, "Damper resonance")
            .with_steps(4)
            .with_default(0.5),
    ];
    type Params = KnobParams;
    type Processor = Silent;

    fn new(_: KnobParams, _: Parts) -> Self {
        Knobs { knob: false }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn idle(&mut self) {
        if KNOB.take() {
            self.knob = true;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        if let Some((channel, on)) = PIANO_AT.get() {
            offers.push(Offer::channel(PIANO, 0, channel, on));
        }
    }

    fn controllers(&self, controllers: &mut Controllers) {
        if self.knob {
            let knob = ControllerMessage::Assignable { bank: 1, index: 0 };
            controllers.push("Patch knob", knob).priority(2);
        }
    }
}

/// Returns the header of a request of `ChCtrlList`'s one collection.
fn controllers_header() -> Header {
    let mut header = Header::request("ChCtrlList");
    header.res_id = Some("controllers".into());
    header
}

#[test]
fn a_plugin_s_declared_controllers_reach_the_controller_lists() {
    PIANO_AT.set(None);
    let mut session = Session::<Knobs>::new();
    let half = 2_147_483_648_u32;
    // Then the registered controllers that the plugin ties to its
    // parameters, titled, resting and stepped as each parameter is.
    assert_eq!(
        json(&session.get_with(&controllers_header())),
        json!([
            {"title": "Sustain", "ctrlType": "cc", "ctrlIndex": [64], "priority": 1, "default": 0,
             "transmit": "none", "typeHint": "momentary", "paramPath": "/Pedals/Sustain"},
            {"title": "Room", "ctrlType": "cc", "ctrlIndex": [80], "default": u32::MAX,
             "stepCount": 2, "transmit": "none", "typeHint": "valueSelect", "ctrlMapId": "cc80",
             "paramPath": "/Room"},
            {"title": "Volume", "ctrlType": "cc", "ctrlIndex": [7, 39], "default": half,
             "transmit": "none", "paramPath": "/Volume"},
            // A step's own value: the third of four steps holds 0.5.
            {"title": "Damper resonance", "ctrlType": "rpn", "ctrlIndex": [65, 16],
             "default": 2_684_354_560_u32, "stepCount": 4, "transmit": "none",
             "paramPath": "/Damper resonance"},
            {"title": "Hardness", "ctrlType": "rpn", "ctrlIndex": [65, 1],
             "default": 1_073_741_824, "transmit": "none", "typeHint": "continuous",
             "paramPath": "/Hammers/Hardness"},
            // A choice rests at its label's value.
            {"title": "Lid", "ctrlType": "rpn", "ctrlIndex": [65, 2], "default": half,
             "stepCount": 3, "transmit": "none", "typeHint": "valueSelect",
             "ctrlMapId": "rpn65_2", "paramPath": "/Lid"},
            {"title": "Una corda", "ctrlType": "rpn", "ctrlIndex": [65, 3], "default": 0,
             "stepCount": 2, "transmit": "none", "typeHint": "momentary",
             "paramPath": "/Una corda"},
            {"title": "Playing Position", "ctrlType": "pnrc", "ctrlIndex": [12], "default": half,
             "transmit": "none", "typeHint": "continuous"},
            {"title": "Vibrato", "ctrlType": "pnac", "ctrlIndex": [74], "default": half,
             "transmit": "none", "typeHint": "continuous"},
        ])
    );
    let mut room = Header::request("CtrlMapList");
    room.res_id = Some("cc80".into());
    assert_eq!(
        json(&session.get_with(&room)),
        json!([
            {"value": 0, "title": "Small"},
            {"value": u32::MAX, "title": "Hall"},
        ])
    );
    let mut lid = Header::request("CtrlMapList");
    lid.res_id = Some("rpn65_2".into());
    assert_eq!(
        json(&session.get_with(&lid)),
        json!([
            {"value": 715_827_882, "title": "Closed"},
            {"value": half, "title": "Half"},
            {"value": 3_579_139_413_u32, "title": "Open"},
        ])
    );
    let all = json(&session.get("AllCtrlList"));
    assert_eq!(all.as_array().map(Vec::len), Some(9 * 16));
    assert_eq!(
        (&all[15]["channel"], &all[16]["title"]),
        (&json!(16), &json!("Room"))
    );
    // The plugin is in Mode 1, so the controllers are its cluster's too.
    let channels = json(&session.get("ChannelList"));
    assert_eq!(
        channels[0]["links"],
        json!([
            {"resource": "ChCtrlList", "resId": "controllers", "title": "Controllers"},
            {"resource": "ChCtrlList", "resId": "controllers", "title": "Controllers",
             "role": "cluster"},
        ])
    );
    assert_eq!(session.host.faults(), 0);
}

#[test]
fn a_controller_that_a_plugin_adds_at_run_time_is_served_and_its_subscriber_hears() {
    let mut session = Session::<Knobs>::new();
    let mut start = controllers_header();
    start.command = Some(Command::Start);
    let id = session.subscribe(&start);
    KNOB.set(true);
    session.send(|_, _| {});
    assert_eq!(session.updates(), [id]);
    let list = json(&session.get_with(&controllers_header()));
    assert_eq!(list.as_array().map(Vec::len), Some(10));
    assert_eq!(list[1]["title"], "Patch knob", "by priority");
    assert_eq!(list[1]["ctrlType"], "nrpn");
    assert_eq!(session.host.faults(), 0);
}

#[test]
fn a_controller_that_a_profile_claims_is_listed_only_where_the_profile_is_on() {
    let titles = |list: &Value| -> Vec<String> {
        list.as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["title"].as_str().map(String::from))
            .collect()
    };
    let claimed = |list: &Value| -> Vec<u64> {
        list.as_array()
            .into_iter()
            .flatten()
            .filter(|entry| entry["title"] == "Damper resonance")
            .filter_map(|entry| entry["channel"].as_u64())
            .collect()
    };
    // The profile on at channel 3: the setting applies there alone, so
    // ChCtrlList, for channel 1, leaves it out.
    PIANO_AT.set(Some((2, true)));
    let mut session = Session::<Knobs>::new();
    session.send(|_, _| {});
    assert_eq!(claimed(&json(&session.get("AllCtrlList"))), [3]);
    let channel_1 = json(&session.get_with(&controllers_header()));
    assert!(!titles(&channel_1).contains(&"Damper resonance".to_owned()));
    // Off: listed nowhere.
    PIANO_AT.set(Some((2, false)));
    session.send(|_, _| {});
    assert_eq!(claimed(&json(&session.get("AllCtrlList"))), [0_u64; 0]);
    // On at channel 1: ChCtrlList lists it.
    PIANO_AT.set(Some((0, true)));
    session.send(|_, _| {});
    assert_eq!(claimed(&json(&session.get("AllCtrlList"))), [1]);
    let channel_1 = json(&session.get_with(&controllers_header()));
    assert!(titles(&channel_1).contains(&"Damper resonance".to_owned()));
    assert_eq!(session.host.faults(), 0);
    PIANO_AT.set(None);
}

thread_local! {
    /// Set to have an [`Undamped`] piano serve its lid and its playing
    /// position without a default.
    static LOOSE: Cell<bool> = const { Cell::new(false) };
}

/// A piano whose highest damper and room have no default, whose volume has
/// one again, and which removes the defaults of the lid that it ties to a
/// parameter and of its playing position while [`LOOSE`] is set. It reads
/// each note's pitch too, which has no default.
struct Undamped;

impl Plugin for Undamped {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.pe-undamped",
        note_controllers: &[
            NoteController::registered(12),
            NoteController::registered(3),
        ],
        registered_controllers: &[RegisteredController::new(0x41, 2, "lid")],
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    const CONTROLLERS: &'static [ListedController] = &[
        ListedController::registered(0x41, 0x0A, "Highest damper").without_default(),
        ListedController::control_change(80, "Room")
            .with_labels(&["Small", "Hall"])
            .without_default(),
        ListedController::control_change(7, "Volume")
            .without_default()
            .with_default(0.5),
    ];
    type Params = KnobParams;
    type Processor = Silent;

    fn new(_: KnobParams, _: Parts) -> Self {
        Undamped
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn controllers(&self, controllers: &mut Controllers) {
        if !LOOSE.get() {
            return;
        }
        for message in [
            ControllerMessage::Registered {
                bank: 0x41,
                index: 2,
            },
            ControllerMessage::PerNoteRegistered(12),
        ] {
            let place = controllers.place_of(message).expect("declared");
            controllers.edit(place).expect("listed").without_default();
        }
    }
}

/// Returns the title of each entry of `list`, a controller list, with its
/// `default`, or `None` for an entry without one.
fn defaults(list: &Value) -> Vec<(&str, Option<&Value>)> {
    list.as_array()
        .expect("a list")
        .iter()
        .map(|entry| {
            let title = entry["title"].as_str().expect("a title");
            (title, entry.get("default"))
        })
        .collect()
}

#[test]
fn a_controller_without_a_default_has_none_in_either_list() {
    let mut session = Session::<Undamped>::new();
    let half = json!(2_147_483_648_u32);
    let expected = [
        ("Highest damper", None),
        ("Room", None),
        ("Volume", Some(&half)),
        ("Lid", Some(&half)),
        ("Playing Position", Some(&half)),
        // It rests at its note's own pitch.
        ("Pitch 7.25", None),
    ];
    let channel_1 = json(&session.get_with(&controllers_header()));
    assert_eq!(defaults(&channel_1), expected);
    // The rest of what the entries say is as it would be with a default.
    assert_eq!(
        (&channel_1[0], &channel_1[1]),
        (
            &json!({"title": "Highest damper", "ctrlType": "rpn", "ctrlIndex": [65, 10],
                    "transmit": "none", "paramPath": "/Highest damper"}),
            &json!({"title": "Room", "ctrlType": "cc", "ctrlIndex": [80], "stepCount": 2,
                    "transmit": "none", "typeHint": "valueSelect", "ctrlMapId": "cc80",
                    "paramPath": "/Room"}),
        )
    );
    // AllCtrlList has each controller on 16 channels.
    let all = json(&session.get("AllCtrlList"));
    let on_each_channel: Vec<_> = expected
        .into_iter()
        .flat_map(|entry| std::iter::repeat_n(entry, 16))
        .collect();
    assert_eq!(defaults(&all), on_each_channel);
    assert_eq!(session.host.faults(), 0);
}

#[test]
fn a_subscriber_hears_of_a_default_that_a_plugin_removes_and_gives_back_at_run_time() {
    let mut session = Session::<Undamped>::new();
    let mut start = controllers_header();
    start.command = Some(Command::Start);
    let id = session.subscribe(&start);
    let declared = json(&session.get_with(&controllers_header()));
    assert_eq!(session.updates(), [""; 0], "nothing changed");
    LOOSE.set(true);
    session.send(|_, _| {});
    assert_eq!(session.updates(), [id.as_str()]);
    // The lid and the playing position lose their defaults and nothing else.
    let mut expected = declared.clone();
    for place in [3, 4] {
        let entry = expected[place].as_object_mut().expect("an entry");
        assert!(entry.remove("default").is_some(), "{entry:?}");
    }
    assert_eq!(json(&session.get_with(&controllers_header())), expected);
    session.send(|_, _| {});
    assert_eq!(session.updates(), [""; 0], "still without");
    LOOSE.set(false);
    session.send(|_, _| {});
    assert_eq!(session.updates(), [id.as_str()]);
    let list = json(&session.get_with(&controllers_header()));
    assert_eq!(list, declared);
    assert_eq!(session.host.faults(), 0);
}

#[test]
fn the_conformance_suite_passes_a_plugin_whose_controllers_have_no_default() {
    LOOSE.set(true);
    let mut session = Session::<Undamped>::new();
    let results = conformance::run(&mut session, 0, 0xC0FFEE);
    assert!(results.passed(), "{results}");
    let lists: Vec<_> = results
        .checks
        .iter()
        .filter(|check| check.rule.contains("CtrlList") || check.rule.contains("ctrlMapId"))
        .collect();
    assert_eq!(lists.len(), 3, "the link, the entries and the maps");
    assert!(
        lists.iter().all(|check| check.outcome == Outcome::Passed),
        "{results}"
    );
    assert_eq!(session.host.faults(), 0);
    LOOSE.set(false);
}

/// A plugin with 300 controllers of long titles, whose `AllCtrlList` is past
/// the 512 KiB that the engine lets a reply carry.
struct Crowded;

impl Plugin for Crowded {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Silent;

    fn new(_: (), _: Parts) -> Self {
        Crowded
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn controllers(&self, controllers: &mut Controllers) {
        let title = "A knob whose title says at length what it does. ".repeat(3);
        for place in 0..300_u16 {
            let bank = u8::try_from(place / 128).unwrap_or(0);
            let index = u8::try_from(place % 128).unwrap_or(0);
            let message = ControllerMessage::Assignable { bank, index };
            controllers.push(&title, message);
        }
    }
}

#[test]
fn a_get_past_the_engine_s_room_for_a_reply_gets_status_413() {
    let mut session = Session::<Crowded>::new();
    let all = session.get("AllCtrlList");
    assert_eq!(all.header.status, Some(status::PAYLOAD_TOO_LARGE));
    // ChCtrlList, a sixteenth of it, fits.
    let channel_1 = session.get_with(&controllers_header());
    assert_eq!(channel_1.header.status, Some(status::OK));
    assert_eq!(json(&channel_1).as_array().map(Vec::len), Some(300));
    assert_eq!(session.host.faults(), 0);
}

#[test]
fn a_plugin_without_controllers_serves_no_controller_list() {
    let mut session = Session::<Upright>::new();
    let list = json(&session.get("ResourceList"));
    let names: Vec<&str> = list
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|entry| entry["resource"].as_str())
        .collect();
    assert_eq!(names, ["DeviceInfo", "ChannelList"]);
    assert_eq!(
        session.get("AllCtrlList").header.status,
        Some(status::NOT_FOUND)
    );
}
