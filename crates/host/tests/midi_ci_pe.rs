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

#![cfg(all(feature = "cabi", feature = "test-host"))]

use std::cell::Cell;
use std::time::Duration;

use hapto_ci::property::{Command, Header, status};
use hapto_ci::{
    Address, Body, Categories, Discovery, Identity, Initiator, Message, Muid, Offer, ProfileChange,
    ProfileId, PropertyChunk, PropertyEvent, PropertyReply, nak,
};
use hapto_host::cabi::{HaptoPacket, MidiBlock, STATUS_CONTINUE, TestHost};
use hapto_host::layout::Width;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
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
        self.play(&packets);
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
        let device = self.device;
        self.send(|initiator, out| {
            initiator
                .get(0, device, &Header::request(resource), out)
                .expect("room");
        });
        self.reply()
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
