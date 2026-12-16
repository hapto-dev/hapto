//! Property Exchange through the standalone exporter, for an app with
//! several MIDI ports:
//! - A Get's reply, in each of its chunks, goes to the port that the Get
//!   came on, and another initiator's to its own.
//! - A notify that the responder sends at a tick, after the plugin changed
//!   its profile itself, goes to the port of its subscriber alone, and so
//!   does one that it sends while it replies to another initiator's Get,
//!   because the Get reads the plugin's offers first.

#![cfg(feature = "standalone")]

use std::cell::Cell;

use hapto_ci::property::{Command, Header, status};
use hapto_ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileId, PropertyChunk,
};
use hapto_host::layout::{StereoOut, Width};
use hapto_host::standalone::{Port, ReplyTo, Sent, Standalone, StandaloneAudio, StandaloneBlock};
use hapto_host::{
    AuCodes, Block, Category, Event, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_ump::{SysEx7, SysExJoin};

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
const FRAMES: usize = 32;

thread_local! {
    /// Set to have a [`Piano`] turn its profile off in its next idle, on the
    /// test's own thread, which ticks the plugin.
    static TURN_OFF: Cell<bool> = const { Cell::new(false) };
}

/// A piano with the Piano Profile on at channel 1.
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
        id: "dev.hapto.routed-pe-piano",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"Rppe",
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
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 3,
        revision: [0, 1, 0, 0],
    });
    type Params = ();
    type Processor = Silent;

    fn new(_: (), _: Parts) -> Self {
        Piano { on: true }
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
}

struct Silent;

impl Processor for Silent {
    type Layout = StereoOut;

    fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
        Status::Sleep
    }
}

/// Returns each reply that `sent` holds, read whole, with where it goes.
fn replies(sent: Sent<'_>) -> Vec<(ReplyTo, Message<'static>)> {
    let mut replies = Vec::new();
    for (to, packets) in sent.replies() {
        let mut join = SysExJoin::with_room(4096);
        for packet in packets {
            if let Some(whole) = join.push(packet).whole {
                let bytes: &'static [u8] = whole.data().to_vec().leak();
                replies.push((to, Message::read(0, bytes).expect("a MIDI-CI message")));
            }
        }
    }
    replies
}

/// Plays a block of `body` from `from` on `port`, or of nothing, runs the
/// tick, and returns what the next block sends.
fn exchange(
    app: &Standalone<Piano>,
    audio: &mut StandaloneAudio<Piano>,
    message: Option<(Message<'_>, Port)>,
) -> Vec<(ReplyTo, Message<'static>)> {
    let mut midi = Vec::new();
    let mut ports = Vec::new();
    if let Some((message, port)) = message {
        let mut bytes = Vec::new();
        message.write(&mut bytes).expect("a message");
        SysEx7::packets(0, &bytes, |words| midi.push(Event::new(0, words)));
        ports = vec![port; midi.len()];
    }
    play(audio, &midi, &ports);
    app.tick();
    play(audio, &[], &[])
}

/// Plays a block of `midi` from `ports`, marked for MIDI-CI.
fn play(
    audio: &mut StandaloneAudio<Piano>,
    midi: &[Event],
    ports: &[Port],
) -> Vec<(ReplyTo, Message<'static>)> {
    let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
    let outputs = &mut [&mut left[..], &mut right[..]];
    let block = StandaloneBlock::new(&[], outputs)
        .with_midi(FRAMES, midi)
        .with_midi_ci(ports);
    let mut sent = Vec::new();
    let played = audio.process_routed(block, |routed| sent = replies(routed));
    assert!(played.is_some(), "the block played");
    sent
}

/// Returns a Discovery from `from`, of an initiator that takes 128 bytes,
/// the least that any device takes, so that `DeviceInfo` needs chunks.
fn discovery(from: Muid) -> Message<'static> {
    let initiator = Discovery {
        identity: Identity::default(),
        categories: Categories::PROPERTY_EXCHANGE,
        max_sysex: 128,
        output_path: 0,
    };
    Message::new(
        0,
        Address::FunctionBlock,
        from,
        Muid::BROADCAST,
        Body::Discovery(initiator),
    )
}

/// Returns a Property Exchange body of one chunk, with `header`.
fn chunk(header: &[u8]) -> PropertyChunk<'_> {
    PropertyChunk {
        request: 1,
        header,
        chunks: 1,
        chunk: 1,
        data: b"",
    }
}

#[test]
fn each_chunk_goes_to_the_asking_port_and_a_notify_to_its_subscriber_s() {
    let app = Standalone::<Piano>::new();
    assert_eq!(app.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let mut audio = app.audio();
    let (first, second) = (
        Muid::new(0x00A1_B2C3).expect("28 bits"),
        Muid::new(0x00D4_E5F6).expect("28 bits"),
    );
    let found = exchange(&app, &mut audio, Some((discovery(first), Port(3))));
    let piano = found[0].1.source;
    exchange(&app, &mut audio, Some((discovery(second), Port(1))));

    // `DeviceInfo` takes chunks at 128 bytes, each to port 3.
    let get = Body::PropertyGet(chunk(br#"{"resource":"DeviceInfo"}"#));
    let sent = exchange(
        &app,
        &mut audio,
        Some((
            Message::new(0, Address::FunctionBlock, first, piano, get),
            Port(3),
        )),
    );
    assert!(sent.len() > 1, "chunks: {sent:?}");
    for (to, message) in &sent {
        assert_eq!((*to, message.destination), (ReplyTo::Port(Port(3)), first));
        assert!(matches!(message.body, Body::PropertyGetReply(_)));
    }

    // The second initiator subscribes to `ChannelList` from port 1.
    let start = Body::Subscription(chunk(br#"{"command":"start","resource":"ChannelList"}"#));
    let sent = exchange(
        &app,
        &mut audio,
        Some((
            Message::new(0, Address::FunctionBlock, second, piano, start),
            Port(1),
        )),
    );
    let [(to, reply)] = sent.as_slice() else {
        panic!("one reply: {sent:?}");
    };
    let Body::SubscriptionReply(started) = reply.body else {
        panic!("not a Reply to Subscription: {reply:?}");
    };
    assert_eq!(*to, ReplyTo::Port(Port(1)));
    assert_eq!(
        Header::read(started.header).expect("a header").status,
        Some(status::OK)
    );

    // The plugin turns its profile off: the report goes everywhere, the
    // notify to port 1 alone.
    TURN_OFF.set(true);
    let sent = exchange(&app, &mut audio, None);
    let notify = sent
        .iter()
        .find(|(_, message)| matches!(message.body, Body::Subscription(_)))
        .expect("a notify");
    assert_eq!(
        (notify.0, notify.1.destination),
        (ReplyTo::Port(Port(1)), second)
    );
    let Body::Subscription(chunk) = notify.1.body else {
        unreachable!("a notify");
    };
    assert_eq!(
        Header::read(chunk.header).expect("a header").command,
        Some(Command::Notify)
    );
    assert!(sent.iter().any(|(to, message)| *to == ReplyTo::Every
        && matches!(message.body, Body::ProfileDisabled { .. })));
    assert_eq!(app.faults(), 0);
}

#[test]
fn a_notify_sent_during_another_initiator_s_get_goes_to_the_subscriber_s_port() {
    let app = Standalone::<Piano>::new();
    assert_eq!(app.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let mut audio = app.audio();
    let (first, second) = (
        Muid::new(0x00A1_B2C3).expect("28 bits"),
        Muid::new(0x00D4_E5F6).expect("28 bits"),
    );
    let found = exchange(&app, &mut audio, Some((discovery(first), Port(3))));
    let piano = found[0].1.source;
    exchange(&app, &mut audio, Some((discovery(second), Port(1))));
    // The second initiator subscribes to `ChannelList` from port 1.
    let start = Body::Subscription(chunk(br#"{"command":"start","resource":"ChannelList"}"#));
    exchange(
        &app,
        &mut audio,
        Some((
            Message::new(0, Address::FunctionBlock, second, piano, start),
            Port(1),
        )),
    );
    // The plugin turns its profile off in the same tick that reads a Get
    // from the first initiator on port 3.
    TURN_OFF.set(true);
    let get = Body::PropertyGet(chunk(br#"{"resource":"ResourceList"}"#));
    let sent = exchange(
        &app,
        &mut audio,
        Some((
            Message::new(0, Address::FunctionBlock, first, piano, get),
            Port(3),
        )),
    );
    let notify = sent
        .iter()
        .find(|(_, message)| matches!(message.body, Body::Subscription(_)))
        .expect("a notify");
    assert_eq!(
        (notify.0, notify.1.destination),
        (ReplyTo::Port(Port(1)), second),
        "the notify to the subscriber on port 1"
    );
}
