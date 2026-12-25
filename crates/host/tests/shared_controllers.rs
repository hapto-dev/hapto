//! The controllers that a plugin shares with MIDI learn, which the engine
//! reads at creation and at each tick. A learned slider and a remapped pedal on
//! a shared controller, a list that changes at a tick, a list on one channel,
//! an empty list and one that the plugin never names, played through the
//! engine. The driver of a test with no host, which hands learn nothing while
//! the plugin holds learn and refuses another plugin. Through the C interface,
//! the list from the first block and after a tick, a Set Profile Off that
//! changes the list in its own tick, a plugin without learn, whose list the
//! engine never reads, a panic in the plugin's list at a tick, after which the
//! host is still told what the tick did, and one at creation, which fails it.

#![cfg(feature = "test-host")]

use hapto_host::layout::Bus;
use hapto_host::midi::{Channel, Group};
use hapto_host::play::{Play, Sound};
use hapto_host::{
    AuCodes, Block, Category, Driver, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_learn::{Config, Control, Mapping, Remap, SharedControllers, Source};
use hapto_params::{Bool, BoolDecl, Declarer, Float, FloatDecl, Params};
use hapto_ump::ChannelMessage;

const SUSTAIN: Remap = Remap::new("sustain", 64);

#[derive(Clone)]
struct Knobs {
    level: Float,
    /// Whether the plugin shares its controllers, as a profile that is on
    /// would have it.
    share: Bool,
    /// Whether the plugin's list panics.
    panic: Bool,
}

impl Params for Knobs {
    fn declare(p: &mut Declarer) -> Self {
        Knobs {
            level: p.add(FloatDecl::new("level", "Level", 0.0..=1.0, 0.5)),
            share: p.add(BoolDecl::new("share", "Share", true)),
            panic: p.add(BoolDecl::new("panic", "Panic", false)),
        }
    }
}

/// Plays its level, and sends on each message that it reads.
struct Thru(Knobs);

impl Processor for Thru {
    type Layout = Bus<0, 1>;

    fn process(&mut self, mut block: Block<'_, Bus<0, 1>>) -> Status {
        for [sample] in block.audio.frames_mut() {
            *sample = self.0.level.get();
        }
        block.midi_out.thru(block.midi);
        Status::Continue
    }
}

const INFO: PluginInfo = PluginInfo {
    name: "Sharing",
    vendor: "Hapto",
    url: "",
    email: "",
    description: "",
    version: "0.1.0",
    id: "dev.hapto.test.sharing",
    vst3_class_id: [0; 16],
    au_codes: AuCodes {
        subtype: *b"shar",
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

/// Turns on an exclusive learn with the expression pedal (11) taught to the
/// level and controller 4 to the sustain pedal.
fn learn(knobs: &Knobs, parts: &mut Parts) {
    let mut config = Config::default();
    config.exclusive = true;
    parts.midi_learn(config);
    let any = |number| Mapping::new(Source::any(Control::Cc(number)));
    parts.learn().map(&knobs.level, any(11)).expect("legal");
    parts.learn().map(SUSTAIN, any(4)).expect("legal");
}

/// An instrument whose learn is [`learn`]'s, and which shares the expression
/// and sustain pedals on channel 1 while its `share` is on, as its idle last
/// read it.
struct Sharing {
    knobs: Knobs,
    share: bool,
}

impl Plugin for Sharing {
    const INFO: PluginInfo = INFO;
    const REMAPS: &'static [Remap] = &[SUSTAIN];
    type Params = Knobs;
    type Processor = Thru;

    fn new(knobs: Knobs, mut parts: Parts) -> Self {
        learn(&knobs, &mut parts);
        let share = knobs.share.get();
        Sharing { knobs, share }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Thru {
        Thru(self.knobs.clone())
    }

    fn idle(&mut self) {
        self.share = self.knobs.share.get();
    }

    /// A latency that moves with `panic`, so the tick that panics has
    /// something to tell the host.
    fn latency(&self) -> u32 {
        if self.knobs.panic.get() { 64 } else { 0 }
    }

    fn shared_controllers(&self, shared: &mut SharedControllers) {
        assert!(!self.knobs.panic.get(), "the plugin's list panics");
        if self.share {
            shared.share(Group::FIRST, Channel::FIRST, [11, 64]);
        }
    }
}

/// The same instrument, which names no list.
struct Plain(Knobs);

impl Plugin for Plain {
    const INFO: PluginInfo = INFO;
    const REMAPS: &'static [Remap] = &[SUSTAIN];
    type Params = Knobs;
    type Processor = Thru;

    fn new(knobs: Knobs, mut parts: Parts) -> Self {
        learn(&knobs, &mut parts);
        Plain(knobs)
    }

    fn activate(&mut self, _: &ProcessSetup) -> Thru {
        Thru(self.0.clone())
    }
}

/// The same instrument, which keeps its parts, so a test can hold learn's
/// guard, and shares the sustain pedal on channel 1.
struct Holding {
    knobs: Knobs,
    parts: Parts,
}

impl Plugin for Holding {
    const INFO: PluginInfo = INFO;
    const REMAPS: &'static [Remap] = &[SUSTAIN];
    type Params = Knobs;
    type Processor = Thru;

    fn new(knobs: Knobs, mut parts: Parts) -> Self {
        learn(&knobs, &mut parts);
        Holding { knobs, parts }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Thru {
        Thru(self.knobs.clone())
    }

    fn shared_controllers(&self, shared: &mut SharedControllers) {
        shared.share(Group::FIRST, Channel::FIRST, [64]);
    }
}

/// Returns whether learn shares the sustain pedal on channel 1, or `None`
/// while learn is borrowed.
fn shares_the_sustain_pedal(driver: &Driver) -> Option<bool> {
    driver.with_learn(|learn| learn.shared().contains(Group::FIRST, Channel::FIRST, 64))
}

#[test]
fn the_driver_hands_learn_nothing_while_the_plugin_holds_learn() {
    let (knobs, parts) = Parts::for_plugin::<Holding>().expect("declared");
    let driver = Driver::of(&parts);
    let holding = Holding::new(knobs, parts);
    {
        let _learn = holding.parts.learn();
        driver.read_shared_controllers(&holding);
    }
    assert_eq!(shares_the_sustain_pedal(&driver), Some(false));
    driver.read_shared_controllers(&holding);
    assert_eq!(shares_the_sustain_pedal(&driver), Some(true));
}

#[test]
#[should_panic(expected = "so they can't serve a")]
fn the_driver_refuses_a_plugin_that_its_parts_were_not_made_for() {
    let (knobs, parts) = Parts::for_plugin::<Holding>().expect("declared");
    let driver = Driver::of(&parts);
    let _holding = Holding::new(knobs, parts);
    let (knobs, parts) = Parts::for_plugin::<Sharing>().expect("declared");
    driver.read_shared_controllers(&Sharing::new(knobs, parts));
}

/// A play of `P` that renders one block of 64 frames at a time.
struct Blocks<P: Plugin> {
    play: Play<P>,
    /// The frames played.
    at: usize,
}

impl<P: Plugin> Blocks<P> {
    fn new() -> Self {
        Blocks {
            play: Play::new(48_000.0).with_blocks(&[64]),
            at: 0,
        }
    }

    /// Sets the plugin's parameter `key` as a host does.
    fn set(&self, key: &str, on: bool) {
        let params = self.play.app().params();
        let id = params.id(key).expect("declared");
        params.audio().host_write(id, if on { 1.0 } else { 0.0 });
    }

    /// Ticks the plugin, as its exporter's timer does.
    fn tick(&self) {
        self.play.app().tick();
    }

    /// Plays one block of `sent`, each at the frame of its place, and returns
    /// each controller that the processor read as its channel, from 1, its
    /// number and its 7-bit value, with the level that the block played.
    fn play(&mut self, sent: &[[u8; 3]]) -> (Vec<(u8, u8, u8)>, f32) {
        for (frame, bytes) in sent.iter().enumerate() {
            self.play.midi1(self.at + frame, bytes);
        }
        let sound = self.play.render(64);
        self.at += 64;
        (read(&sound), sound.channels()[0][63])
    }
}

/// A MIDI 1.0 controller on `channel`, 1 to 16, at `value`.
fn cc(channel: u8, controller: u8, value: u8) -> [u8; 3] {
    [0xB0 | (channel - 1), controller, value]
}

/// Each controller that `sound` sent as its channel, from 1, its number and
/// its 7-bit value.
fn read(sound: &Sound) -> Vec<(u8, u8, u8)> {
    sound
        .sent()
        .iter()
        .filter_map(|event| {
            let voice = event.channel_voice()?;
            match voice.message {
                ChannelMessage::ControlChange { controller, value } => {
                    Some((voice.channel + 1, controller, (value >> 25) as u8))
                }
                _ => None,
            }
        })
        .collect()
}

#[test]
fn a_learned_slider_moves_and_the_processor_reads_its_controller_while_it_s_shared() {
    let mut blocks = Blocks::<Sharing>::new();
    // Shared from the first block, on channel 1 alone.
    let sent = [cc(1, 11, 127), cc(2, 11, 0), cc(1, 11, 127)];
    assert_eq!(blocks.play(&sent), (vec![(1, 11, 127), (1, 11, 127)], 1.0));
    assert_eq!(blocks.play(&[cc(2, 11, 0)]), (vec![], 0.0));

    // Off the list, the slider takes its controller on channel 1 too.
    blocks.set("share", false);
    blocks.tick();
    assert_eq!(blocks.play(&[cc(1, 11, 127)]), (vec![], 1.0));
}

#[test]
fn a_remapped_pedal_and_its_own_shared_controller_both_play_it() {
    let mut blocks = Blocks::<Sharing>::new();
    let sent = [
        cc(1, 4, 127),
        cc(1, 64, 0),
        cc(1, 64, 127),
        cc(2, 64, 127),
        cc(2, 4, 0),
    ];
    let expected = [(1, 64, 127), (1, 64, 0), (1, 64, 127), (2, 64, 0)];
    assert_eq!(blocks.play(&sent).0, expected);
}

#[test]
fn a_list_that_changes_at_a_tick_applies_from_the_next_block() {
    let mut blocks = Blocks::<Sharing>::new();
    let pedal = [cc(1, 64, 127)];
    assert_eq!(blocks.play(&pedal).0, [(1, 64, 127)]);
    // The plugin stops sharing, which the engine reads at its next tick.
    blocks.set("share", false);
    assert_eq!(blocks.play(&pedal).0, [(1, 64, 127)], "before the tick");
    blocks.tick();
    assert_eq!(blocks.play(&pedal).0, []);
    blocks.set("share", true);
    blocks.tick();
    assert_eq!(blocks.play(&pedal).0, [(1, 64, 127)]);
}

#[test]
fn a_list_on_channel_1_leaves_every_other_channel_as_it_was() {
    let sent: Vec<[u8; 3]> = (1..=16)
        .flat_map(|channel| {
            [
                cc(channel, 11, 100),
                cc(channel, 64, 127),
                cc(channel, 4, 0),
            ]
        })
        .collect();
    let (with, _) = Blocks::<Sharing>::new().play(&sent);
    let (without, _) = Blocks::<Plain>::new().play(&sent);
    let on = |read: &[(u8, u8, u8)], first: bool| -> Vec<(u8, u8, u8)> {
        let channels = read.iter().filter(|(channel, ..)| (*channel == 1) == first);
        channels.copied().collect()
    };
    assert_eq!(on(&with, false), on(&without, false));
    assert_eq!(on(&without, false).len(), 15, "each one's sustain, from 4");
    assert_eq!(on(&with, true), [(1, 11, 100), (1, 64, 127), (1, 64, 0)]);
    assert_eq!(on(&without, true), [(1, 64, 0)]);
}

#[test]
fn an_empty_list_plays_as_a_plugin_that_names_none() {
    let sent = [cc(1, 11, 127), cc(1, 64, 127), cc(1, 4, 127), cc(1, 1, 5)];
    let mut off = Blocks::<Sharing>::new();
    off.set("share", false);
    off.tick();
    let played = off.play(&sent);
    assert_eq!(played, Blocks::<Plain>::new().play(&sent));
    assert_eq!(played, (vec![(1, 64, 127), (1, 1, 5)], 1.0));
}

#[cfg(feature = "cabi")]
mod c_interface {
    use hapto_ci::{
        Address, Body, Categories, Discovery, Identity, Message, Muid, Offer, ProfileChange,
        ProfileId,
    };
    use hapto_host::cabi::{HaptoPacket, HostCall, MidiBlock, RESTART_LATENCY, TestHost};
    use hapto_host::layout::Width;
    use hapto_ump::{Event, SysEx7, SysExJoin};

    use super::*;

    /// A MIDI 2.0 controller on `channel`, 1 to 16, all the way down or up.
    fn cc2(channel: u8, controller: u8, down: bool) -> HaptoPacket {
        let status = 0x40B0_0000 | u32::from(channel - 1) << 16 | u32::from(controller) << 8;
        let value = if down { u32::MAX } else { 0 };
        HaptoPacket {
            frame: 0,
            words: [status, value, 0, 0],
        }
    }

    /// Plays one block of `midi_in` and returns each controller that the
    /// processor read as its channel, from 1, its number and whether it's
    /// down.
    fn play<P: Plugin>(host: &TestHost<P>, midi_in: &[HaptoPacket]) -> Vec<(u8, u8, bool)> {
        let mut out = [HaptoPacket::NONE; 16];
        let mut samples = [0.0_f32; 16];
        let midi = MidiBlock {
            midi_in,
            midi_out: &mut out,
            midi_1_out: false,
            midi_in_dropped: 0,
        };
        let (_, sent) = host.process_with_midi(&mut [&mut samples[..]], 16, midi);
        let controller = |packet: &HaptoPacket| {
            let [status, value, ..] = packet.words;
            let channel = (status >> 16 & 0xF) as u8 + 1;
            (channel, (status >> 8) as u8, value != 0)
        };
        out[..sent].iter().map(controller).collect()
    }

    fn running<P: Plugin>() -> TestHost<P> {
        let host = TestHost::<P>::new();
        assert_eq!(host.activate(48_000.0, 16, Width::new(0, 1)), Ok(()));
        host
    }

    #[test]
    fn the_c_interface_shares_from_the_first_block_and_follows_each_tick() {
        let host = running::<Sharing>();
        let sent = [
            cc2(1, 4, true),
            cc2(1, 64, false),
            cc2(2, 64, true),
            cc2(1, 11, true),
        ];
        let shared = [(1, 64, true), (1, 64, false), (1, 11, true)];
        assert_eq!(play(&host, &sent), shared);
        // The host turns `share` off, and the tick reads the empty list.
        host.set(1, 0.0);
        host.idle();
        assert_eq!(play(&host, &sent), [(1, 64, true)]);
        host.set(1, 1.0);
        host.idle();
        assert_eq!(play(&host, &sent), shared);
    }

    /// An instrument without learn, whose list panics if the engine reads
    /// it.
    struct Unlearned(Knobs);

    impl Plugin for Unlearned {
        const INFO: PluginInfo = INFO;
        type Params = Knobs;
        type Processor = Thru;

        fn new(knobs: Knobs, _: Parts) -> Self {
            Unlearned(knobs)
        }

        fn activate(&mut self, _: &ProcessSetup) -> Thru {
            Thru(self.0.clone())
        }

        fn shared_controllers(&self, _: &mut SharedControllers) {
            panic!("the engine read the list of a plugin without learn");
        }
    }

    #[test]
    fn the_engine_never_reads_the_list_of_a_plugin_without_learn() {
        let host = running::<Unlearned>();
        for _ in 0..3 {
            host.idle();
        }
        assert_eq!(play(&host, &[cc2(1, 64, true)]), [(1, 64, true)]);
        assert_eq!(host.faults(), 0);
    }

    #[test]
    fn a_panic_in_the_plugin_s_list_is_a_fault_and_learn_keeps_what_it_shared() {
        let host = running::<Sharing>();
        let pedal = [cc2(1, 64, true)];
        // `panic` on, and `share` off, which the panic keeps learn from
        // reading.
        host.set(2, 1.0);
        host.set(1, 0.0);
        assert_eq!(host.latency(), 0);
        let _ = host.calls();
        host.idle();
        assert_eq!(host.faults(), 1);
        host.expect_faults(1);
        let told = host
            .calls()
            .iter()
            .any(|call| matches!(call, HostCall::Restart(flags) if flags & RESTART_LATENCY != 0));
        assert!(told, "the latency's change, told after the panic");
        assert_eq!(play(&host, &pedal), [(1, 64, true)], "still shared");
        host.set(2, 0.0);
        host.idle();
        assert_eq!(play(&host, &pedal), [], "the list read at the next tick");
    }

    /// An instrument with learn, whose list panics at its first read.
    struct Refused(Knobs);

    impl Plugin for Refused {
        const INFO: PluginInfo = INFO;
        const REMAPS: &'static [Remap] = &[SUSTAIN];
        type Params = Knobs;
        type Processor = Thru;

        fn new(knobs: Knobs, mut parts: Parts) -> Self {
            learn(&knobs, &mut parts);
            Refused(knobs)
        }

        fn activate(&mut self, _: &ProcessSetup) -> Thru {
            Thru(self.0.clone())
        }

        fn shared_controllers(&self, _: &mut SharedControllers) {
            panic!("the plugin's list panics at creation");
        }
    }

    #[test]
    #[should_panic(expected = "create answered null")]
    fn a_panic_in_the_plugin_s_list_at_creation_fails_the_creation() {
        TestHost::<Refused>::new();
    }

    /// A piano that offers the Piano Profile, with [`learn`]'s learn, and
    /// shares the expression and sustain pedals on channel 1 while the
    /// profile is on.
    struct Profiled {
        knobs: Knobs,
        on: bool,
    }

    const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);

    impl Plugin for Profiled {
        const INFO: PluginInfo = INFO;
        const MIDI_CI: Option<Identity> = Some(Identity {
            manufacturer: [0x7D, 0, 0],
            family: 1,
            model: 1,
            revision: [0, 1, 0, 0],
        });
        const REMAPS: &'static [Remap] = &[SUSTAIN];
        type Params = Knobs;
        type Processor = Thru;

        fn new(knobs: Knobs, mut parts: Parts) -> Self {
            learn(&knobs, &mut parts);
            Profiled { knobs, on: true }
        }

        fn activate(&mut self, _: &ProcessSetup) -> Thru {
            Thru(self.knobs.clone())
        }

        fn profiles(&self, offers: &mut Vec<Offer>) {
            offers.push(Offer::channel(PIANO, 0, 0, self.on));
        }

        fn set_profile(&mut self, change: &ProfileChange) {
            self.on = change.on;
        }

        fn shared_controllers(&self, shared: &mut SharedControllers) {
            if self.on {
                shared.share(Group::FIRST, Channel::FIRST, [11, 64]);
            }
        }
    }

    /// Returns the packets of a message from an initiator.
    fn packets(message: &Message<'_>) -> Vec<HaptoPacket> {
        let mut bytes = Vec::new();
        message.write(&mut bytes).expect("a message");
        let mut packets = Vec::new();
        SysEx7::packets(0, &bytes, |words| {
            packets.push(HaptoPacket { frame: 0, words })
        });
        packets
    }

    /// Plays one block of `midi_in` and returns the packets that came out.
    fn sent<P: Plugin>(host: &TestHost<P>, midi_in: &[HaptoPacket]) -> Vec<HaptoPacket> {
        let mut out = vec![HaptoPacket::NONE; 4096];
        let mut samples = [0.0_f32; 16];
        let midi = MidiBlock {
            midi_in,
            midi_out: &mut out,
            midi_1_out: false,
            midi_in_dropped: 0,
        };
        let (_, sent) = host.process_with_midi(&mut [&mut samples[..]], 16, midi);
        out.truncate(sent);
        out
    }

    #[test]
    fn a_set_profile_off_stops_the_sharing_from_the_block_after_its_tick() {
        let host = running::<Profiled>();
        let daw = Muid::new(0x0A1B2C3).expect("28 bits");
        let asking = Discovery {
            identity: Identity::default(),
            categories: Categories::PROFILES,
            max_sysex: 4096,
            output_path: 0,
        };
        let discovery = Message::new(
            0,
            Address::FunctionBlock,
            daw,
            Muid::BROADCAST,
            Body::Discovery(asking),
        );
        sent(&host, &packets(&discovery));
        host.idle();
        let mut join = SysExJoin::with_room(4096);
        let reply = sent(&host, &[])
            .iter()
            .find_map(|packet| {
                let whole = join.push(&Event::new(packet.frame, packet.words)).whole?;
                Some(whole.data().to_vec())
            })
            .expect("a Reply to Discovery");
        let piano = Message::read(0, &reply).expect("a reply").source;
        let pedal = [cc2(1, 64, true)];
        assert_eq!(play(&host, &pedal), [(1, 64, true)]);

        let off = Message::new(
            0,
            Address::Channel(0),
            daw,
            piano,
            Body::SetProfileOff { profile: PIANO },
        );
        sent(&host, &packets(&off));
        host.idle();
        let read: Vec<u32> = sent(&host, &pedal)
            .iter()
            .filter(|packet| packet.words[0] >> 28 == 4)
            .map(|packet| packet.words[0])
            .collect();
        let empty: [u32; 0] = [];
        assert_eq!(
            read, empty,
            "the tick that turned the profile off read the list"
        );
    }
}
