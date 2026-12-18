//! What the MIDI Message Report's tests share: plugins that keep what MIDI
//! sets and report it, and the C interface's test host driven as an
//! initiator drives a plugin.

#![allow(dead_code, reason = "each test binary uses only some of it")]

use hapto_ci::{
    Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange, ProfileId,
    ReportKinds,
};
use hapto_host::cabi::{HaptoPacket, MidiBlock, TestHost};
use hapto_host::layout::Width;
use hapto_host::{
    AuCodes, Block, Category, MidiReport, Parts, Plugin, PluginInfo, ProcessSetup, Processor,
    Status,
};
use hapto_ump::{Attribute, Bank, ChannelMessage, ChannelVoice, Event, SysEx7, SysExJoin};

pub(crate) const FRAMES: usize = 32;

/// A profile whose details at target 0x40 fill most of the replies' room.
pub(crate) const BULKY: ProfileId = ProfileId([0x7D, 0x00, 0x00, 0x02, 0x00]);

/// What the reporter reports: no channel pressure, and of the notes' own
/// controllers only their pitch bends.
pub(crate) const KINDS: ReportKinds = ReportKinds::PITCH_BEND
    .union(ReportKinds::CONTROL_CHANGE)
    .union(ReportKinds::REGISTERED)
    .union(ReportKinds::PROGRAM)
    .union(ReportKinds::NOTES)
    .union(ReportKinds::POLY_PRESSURE)
    .union(ReportKinds::NOTE_PITCH_BEND)
    .union(ReportKinds::SONG_POSITION);

pub(crate) const INFO: PluginInfo = PluginInfo {
    name: "Reporter",
    vendor: "Hapto",
    url: "",
    email: "",
    description: "",
    version: "0.1.0",
    id: "dev.hapto.reporter",
    vst3_class_id: [0; 16],
    au_codes: AuCodes {
        subtype: *b"Rprt",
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

pub(crate) const IDENTITY: Option<Identity> = Some(Identity {
    manufacturer: [0x7D, 0, 0],
    family: 1,
    model: 3,
    revision: [0, 1, 0, 0],
});

/// A plugin that keeps what MIDI sets, reports it, and offers a profile
/// with long details, which an initiator can turn off and on.
pub(crate) struct Reporter {
    bulky: bool,
}

impl Plugin for Reporter {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = IDENTITY;
    const MIDI_REPORT: ReportKinds = KINDS;
    type Params = ();
    type Processor = Keeps;

    fn new(_: (), _: Parts) -> Self {
        Reporter { bulky: true }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Keeps {
        Keeps::default()
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(BULKY, 0, 0, self.bulky));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        self.bulky = change.on;
    }

    fn profile_details(&self, _: &Offer, target: u8, reply: &mut Vec<u8>) -> bool {
        if target != 0x40 {
            return false;
        }
        reply.extend(std::iter::repeat_n(0x11, 3900));
        true
    }
}

/// The same plugin, whose processor fills its own room with notes in each
/// block.
pub(crate) struct Chatty;

impl Plugin for Chatty {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.chatty-reporter",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    const MIDI_REPORT: ReportKinds = KINDS;
    type Params = ();
    type Processor = Keeps;

    fn new(_: (), _: Parts) -> Self {
        Chatty
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Keeps {
        Keeps {
            chatty: setup.max_out_events,
            ..Keeps::default()
        }
    }
}

/// The same plugin, declaring nothing to report.
pub(crate) struct Silent;

impl Plugin for Silent {
    const INFO: PluginInfo = PluginInfo {
        id: "dev.hapto.silent-reporter",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = IDENTITY;
    type Params = ();
    type Processor = Keeps;

    fn new(_: (), _: Parts) -> Self {
        Silent
    }

    fn activate(&mut self, _: &ProcessSetup) -> Keeps {
        Keeps::default()
    }
}

/// What MIDI set, as the packets that set it.
#[derive(Default)]
pub(crate) struct Keeps {
    /// The last of each channel message that holds a value, by kind and
    /// channel.
    channel: Vec<ChannelVoice>,
    /// The notes held, as their note-ons.
    held: Vec<ChannelVoice>,
    song_position: Option<[u32; 4]>,
    /// How many notes of its own it sends in each block.
    chatty: usize,
    /// Whether the profile was on at its last change, if one came.
    bulky: Option<bool>,
}

impl Keeps {
    /// Keeps what `voice` sets.
    fn keep(&mut self, voice: ChannelVoice) {
        let same = |kept: &ChannelVoice| {
            kept.channel == voice.channel
                && match (kept.message, voice.message) {
                    (
                        ChannelMessage::ControlChange { controller: a, .. },
                        ChannelMessage::ControlChange { controller: b, .. },
                    ) => a == b,
                    (
                        ChannelMessage::RegisteredController { bank, index, .. },
                        ChannelMessage::RegisteredController {
                            bank: b, index: i, ..
                        },
                    ) => (bank, index) == (b, i),
                    (
                        ChannelMessage::PolyPressure { note, .. },
                        ChannelMessage::PolyPressure { note: n, .. },
                    ) => note == n,
                    (a, b) => std::mem::discriminant(&a) == std::mem::discriminant(&b),
                }
        };
        match voice.message {
            ChannelMessage::NoteOn { .. } => self.held.push(voice),
            ChannelMessage::NoteOff { note, .. } => self.held.retain(|held| {
                !(held.channel == voice.channel
                    && matches!(held.message, ChannelMessage::NoteOn { note: n, .. } if n == note))
            }),
            _ => {
                self.channel.retain(|kept| !same(kept));
                self.channel.push(voice);
            }
        }
    }
}

impl Processor for Keeps {
    type Layout = hapto_host::layout::StereoOut;

    fn process(&mut self, block: Block<'_, Self::Layout>) -> Status {
        for packet in block.midi.packets() {
            if let Some(voice) = packet.channel_voice() {
                self.keep(voice);
            } else if packet.words[0] >> 16 & 0xFF == 0xF2 {
                self.song_position = Some(packet.words);
            }
        }
        let mut out = block.midi_out;
        for _ in 0..self.chatty {
            out.send_packet(Event::new(3, OWN_NOTE));
        }
        Status::Sleep
    }

    fn profile(&mut self, offer: &Offer) {
        self.bulky = Some(offer.on);
    }

    /// Writes in an order of its own, which the engine puts right, with what
    /// no report carries among it.
    fn report(&self, report: &mut MidiReport<'_>) {
        let reset = ChannelVoice {
            group: 0,
            channel: 0,
            message: ChannelMessage::ControlChange {
                controller: 121,
                value: 0,
            },
        };
        report.send_packet(reset.event(0));
        for voice in &self.held {
            let ChannelMessage::NoteOn { note, .. } = voice.message else {
                continue;
            };
            report.send_packet(voice.event(0));
            // A note-off of its own, which the engine leaves out.
            let off = ChannelMessage::NoteOff {
                note,
                velocity: 0,
                attribute: Attribute::NONE,
            };
            report.send_packet(
                ChannelVoice {
                    message: off,
                    ..*voice
                }
                .event(0),
            );
        }
        for voice in self.channel.iter().rev() {
            report.send_packet(voice.event(0));
        }
        // Channel pressure, which the plugin doesn't declare.
        let pressure = ChannelVoice {
            group: 0,
            channel: 0,
            message: ChannelMessage::ChannelPressure { value: 7 },
        };
        report.send_packet(pressure.event(0));
        if let Some(words) = self.song_position {
            report.send_packet(Event::new(0, words));
        }
        // Channel 16's controller 3 says what the profile's last change left.
        if let Some(on) = self.bulky {
            let value = if on { u32::MAX } else { 0 };
            report.send_packet(Event::new(0, control(15, 3, value).words));
        }
    }
}

/// The note that a [`Chatty`] processor sends of its own.
pub(crate) const OWN_NOTE: [u32; 4] = [0x4091_2400, 0x8000_0000, 0, 0];

/// Returns the packets of a message from the initiator, on group 0.
pub(crate) fn packets(message: &Message<'_>) -> Vec<HaptoPacket> {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    let mut packets = Vec::new();
    SysEx7::packets(0, &bytes, |words| {
        packets.push(HaptoPacket { frame: 0, words })
    });
    packets
}

/// Plays one block with `midi_in` and returns its status and what came out.
pub(crate) fn play_with<P: Plugin>(
    host: &TestHost<P>,
    midi_in: &[HaptoPacket],
    midi_1: bool,
) -> (u32, Vec<HaptoPacket>) {
    let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
    let mut out = vec![HaptoPacket::NONE; 16_384];
    let midi = MidiBlock {
        midi_in,
        midi_out: &mut out,
        midi_1_out: midi_1,
        midi_in_dropped: 0,
    };
    let (status, sent) = host.process_with_midi(&mut [&mut left[..], &mut right[..]], FRAMES, midi);
    (status, out[..sent].to_vec())
}

/// Plays one block with `midi_in` and returns what came out.
pub(crate) fn play<P: Plugin>(host: &TestHost<P>, midi_in: &[HaptoPacket]) -> Vec<HaptoPacket> {
    play_with(host, midi_in, false).1
}

/// Sends `messages` in one block, runs the tick, and returns what the next
/// block sent, as MIDI 1.0 if `midi_1`.
pub(crate) fn exchange<P: Plugin>(
    host: &TestHost<P>,
    messages: &[Message<'_>],
    midi_1: bool,
) -> Vec<HaptoPacket> {
    let midi_in: Vec<HaptoPacket> = messages.iter().flat_map(packets).collect();
    play(host, &midi_in);
    host.idle();
    play_with(host, &[], midi_1).1
}

/// One thing that a block sent: a whole MIDI-CI message, or another packet.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Sent {
    Ci(Address, Body<'static>),
    Packet([u32; 4]),
}

/// Reads what a block sent, joining its SysEx.
pub(crate) fn read(out: &[HaptoPacket]) -> Vec<Sent> {
    let mut join = SysExJoin::with_room(4096);
    let mut sent = Vec::new();
    for packet in out {
        let event = Event::new(packet.frame, packet.words);
        if event.sysex7().is_none() {
            sent.push(Sent::Packet(packet.words));
            continue;
        }
        if let Some(whole) = join.push(&event).whole {
            let bytes: &'static [u8] = Vec::leak(whole.data().to_vec());
            let message = Message::read(0, bytes).expect("MIDI-CI");
            sent.push(Sent::Ci(message.address, message.body));
        }
    }
    sent
}

pub(crate) fn daw() -> Muid {
    Muid::new(0x0A1B2C3).expect("28 bits")
}

/// Discovers the plugin, and returns its MUID and what it announces. The
/// Discovery that the plugin sends when it starts may come after the reply,
/// and nothing else may.
pub(crate) fn discover<P: Plugin>(host: &TestHost<P>) -> (Muid, Categories) {
    let asking = Discovery {
        identity: Identity::default(),
        categories: Categories::PROFILES,
        max_sysex: 4096,
        output_path: 0,
    };
    let discovery = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Discovery(asking),
    );
    let out = exchange(host, &[discovery], false);
    let mut join = SysExJoin::with_room(4096);
    let sent: Vec<Vec<u8>> = out
        .iter()
        .filter_map(|packet| {
            let whole = join.push(&Event::new(0, packet.words)).whole?;
            Some(whole.data().to_vec())
        })
        .collect();
    let messages: Vec<Message<'_>> = sent
        .iter()
        .map(|bytes| Message::read(0, bytes).expect("MIDI-CI"))
        .collect();
    let Some((reply, after)) = messages.split_first() else {
        panic!("a Reply to Discovery");
    };
    let Body::DiscoveryReply { device, .. } = reply.body else {
        panic!("not a Reply to Discovery: {messages:?}");
    };
    for announced in after {
        assert!(matches!(announced.body, Body::Discovery(_)), "{messages:?}");
        assert_eq!(
            (announced.source, announced.destination),
            (reply.source, Muid::BROADCAST)
        );
    }
    assert!(after.len() <= 1, "{messages:?}");
    (reply.source, device.categories)
}

/// Returns an instance, active, that the initiator has discovered, and its
/// MUID.
pub(crate) fn instance<P: Plugin>() -> (TestHost<P>, Muid) {
    let host = TestHost::<P>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let (muid, _) = discover(&host);
    (host, muid)
}

/// Returns an inquiry from the initiator to `to` for a report of `control`
/// at `address`, of every kind.
pub(crate) fn inquiry(to: Muid, address: Address, control: u8) -> Message<'static> {
    inquiry_of(to, address, control, ReportKinds::ALL)
}

/// Returns an inquiry from the initiator to `to` for a report of `control`
/// at `address`, of `kinds`.
pub(crate) fn inquiry_of(
    to: Muid,
    address: Address,
    control: u8,
    kinds: ReportKinds,
) -> Message<'static> {
    let body = Body::ReportInquiry { control, kinds };
    Message::new(0, address, daw(), to, body)
}

pub(crate) fn voice(channel: u8, message: ChannelMessage) -> HaptoPacket {
    HaptoPacket {
        frame: 0,
        words: ChannelVoice {
            group: 0,
            channel,
            message,
        }
        .words(),
    }
}

pub(crate) fn note_on(channel: u8, note: u8, velocity: u16, attribute: Attribute) -> HaptoPacket {
    voice(
        channel,
        ChannelMessage::NoteOn {
            note,
            velocity,
            attribute,
        },
    )
}

pub(crate) fn control(channel: u8, controller: u8, value: u32) -> HaptoPacket {
    voice(channel, ChannelMessage::ControlChange { controller, value })
}

/// Returns the MIDI that sets a state on channels 1 and 3: controllers,
/// a bend, a registered controller, a program with its bank, two notes with
/// a pressure, and Song Position.
pub(crate) fn a_state() -> Vec<HaptoPacket> {
    let bank = Some(Bank { msb: 2, lsb: 5 });
    vec![
        note_on(2, 64, 0x9000, Attribute::NONE),
        control(2, 74, 0x1234_5678),
        control(0, 11, 0x7000_0000),
        control(0, 1, 0x4000_0000),
        voice(0, ChannelMessage::PitchBend { value: 0x9000_0000 }),
        voice(
            0,
            ChannelMessage::RegisteredController {
                bank: 0,
                index: 0,
                value: 0x0600_0000,
            },
        ),
        voice(0, ChannelMessage::ProgramChange { program: 9, bank }),
        note_on(0, 60, 0xC000, Attribute::pitch(60.5)),
        note_on(0, 67, 0x4000, Attribute::NONE),
        voice(
            0,
            ChannelMessage::PolyPressure {
                note: 60,
                value: 0x2000_0000,
            },
        ),
        HaptoPacket {
            frame: 0,
            words: [0x10F2_1020, 0, 0, 0],
        },
    ]
}

/// Returns the packets between the report's reply and its end, and checks
/// that nothing comes before the reply but other MIDI-CI.
pub(crate) fn report_of(sent: &[Sent]) -> (ReportKinds, Vec<[u32; 4]>) {
    let begin = sent
        .iter()
        .position(|item| matches!(item, Sent::Ci(_, Body::ReportReply(_))))
        .expect("a Reply to MIDI Message Report");
    assert!(
        sent[..begin]
            .iter()
            .all(|item| matches!(item, Sent::Ci(..))),
        "{sent:?}"
    );
    let Sent::Ci(_, Body::ReportReply(kinds)) = sent[begin] else {
        unreachable!()
    };
    let end = sent[begin..]
        .iter()
        .position(|item| matches!(item, Sent::Ci(_, Body::ReportEnd)))
        .expect("an End of MIDI Message Report")
        + begin;
    let packets = sent[begin + 1..end]
        .iter()
        .map(|item| match item {
            Sent::Packet(words) => *words,
            Sent::Ci(..) => panic!("MIDI-CI inside the report: {sent:?}"),
        })
        .collect();
    (kinds, packets)
}

/// Returns a packet as its group and channel and its message, or as a
/// system message's status.
pub(crate) fn decoded(words: [u32; 4]) -> (u8, u8, Option<ChannelMessage>) {
    match ChannelVoice::decode(words) {
        Some(voice) => (voice.group, voice.channel, Some(voice.message)),
        None => (0, (words[0] >> 16 & 0xFF) as u8, None),
    }
}
