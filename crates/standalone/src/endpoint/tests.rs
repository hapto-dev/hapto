//! Tests what the app's own endpoint declares for a plugin, from the
//! author's choices and the plugin's declarations, the product instance id
//! that the app makes, and the line that says whether the endpoint was made
//! on the system that runs the tests.

use hapto_host::ci::Identity;
use hapto_host::layout::StereoOut;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_midi_devices::{BlockDirection, FunctionBlock};

use super::{Endpoint, product_instance_id};

/// A processor that does nothing.
struct Quiet;

impl Processor for Quiet {
    type Layout = StereoOut;

    fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
        Status::Continue
    }
}

/// Declares a plugin `$name` that takes MIDI if `$takes`, sends it if
/// `$sends`, on `$groups` groups, with the MIDI-CI identity `$ci`.
macro_rules! plugin {
    ($name:ident, $takes:expr, $sends:expr, $groups:expr, $ci:expr) => {
        struct $name;

        impl Plugin for $name {
            const INFO: PluginInfo = PluginInfo {
                name: stringify!($name),
                vendor: "Hapto",
                url: "",
                email: "",
                description: "",
                version: "0.1.0",
                id: "dev.hapto.endpoint test",
                vst3_class_id: [0; 16],
                au_codes: AuCodes {
                    subtype: *b"Endp",
                    manufacturer: *b"Hapt",
                },
                category: Category::Instrument,
                features: &[],
                layouts: &[],
                midi_input: $takes,
                midi_output: $sends,
                midi_groups: $groups,
                note_controllers: &[],
            };
            const MIDI_CI: Option<Identity> = $ci;
            type Params = ();
            type Processor = Quiet;

            fn new(_: (), _: Parts) -> Self {
                $name
            }

            fn activate(&mut self, _: &ProcessSetup) -> Quiet {
                Quiet
            }
        }
    };
}

const PROBE: Identity = Identity {
    manufacturer: [0x7D, 0, 0],
    family: 0x48,
    model: 1,
    revision: [0, 1, 0, 0],
};

plugin!(Replying, true, true, 2, Some(PROBE));
plugin!(Listening, true, false, 1, None);
plugin!(Sending, false, true, 1, None);
plugin!(QuietReplying, true, false, 1, Some(PROBE));

#[test]
fn what_the_author_leaves_out_comes_from_the_plugin() {
    let info = Endpoint::new().info::<Replying>("Probe");
    assert_eq!(info.name, "Probe");
    assert_eq!(info.product_instance_id, "dev-hapto-endpoint-test");
    assert_eq!(info.identity, PROBE);
    // One block over the plugin's two groups, both ways, which replies to
    // MIDI-CI 1.2.
    let mut block = FunctionBlock::new("Probe", 0, 2, BlockDirection::Bidirectional);
    block.midi_ci_version = 2;
    assert_eq!(info.blocks, [block]);
}

#[test]
fn the_block_takes_and_sends_what_the_plugin_does() {
    let direction = |info: hapto_midi_devices::EndpointInfo| {
        let [block] = info.blocks.as_slice() else {
            panic!("one block: {info:?}");
        };
        (block.direction, block.midi_ci_version)
    };
    let endpoint = Endpoint::new();
    assert_eq!(
        direction(endpoint.info::<Listening>("x")),
        (BlockDirection::Input, 0)
    );
    assert_eq!(
        direction(endpoint.info::<Sending>("x")),
        (BlockDirection::Output, 0)
    );
    // A plugin that sends no MIDI of its own still sends MIDI-CI's replies.
    assert_eq!(
        direction(endpoint.info::<QuietReplying>("x")),
        (BlockDirection::Bidirectional, 2)
    );
}

#[test]
fn a_plugin_with_no_midi_ci_identity_declares_the_research_manufacturer() {
    let info = Endpoint::new().info::<Listening>("x");
    assert_eq!(
        info.identity,
        Identity {
            manufacturer: [0x7D, 0, 0],
            family: 0,
            model: 0,
            revision: [0; 4],
        }
    );
}

#[test]
fn the_authors_choices_replace_the_plugins() {
    let identity = Identity {
        manufacturer: [0x00, 0x21, 0x09],
        family: 2,
        model: 3,
        revision: [1, 2, 3, 4],
    };
    let keys = FunctionBlock::new("Keys", 4, 1, BlockDirection::Output);
    let endpoint = Endpoint::new()
        .with_name("Mine")
        .with_product_instance_id("serial-1")
        .with_identity(identity)
        .with_block(keys.clone());
    let info = endpoint.info::<Replying>("Probe");
    assert_eq!(info.name, "Mine");
    assert_eq!(info.product_instance_id, "serial-1");
    assert_eq!(info.identity, identity);
    assert_eq!(info.blocks, [keys]);
    assert!(endpoint.fixes_its_id());
    assert!(!Endpoint::new().fixes_its_id());
}

#[test]
fn the_product_instance_id_keeps_what_every_system_takes_and_leaves_room_for_a_copy() {
    assert_eq!(
        product_instance_id("dev.hapto.midi-probe"),
        "dev-hapto-midi-probe"
    );
    assert_eq!(
        product_instance_id("com.example.my_synth"),
        "com-example-my_synth"
    );
    assert_eq!(product_instance_id("caf\u{e9} au lait"), "caf--au-lait");
    assert_eq!(product_instance_id(&"x".repeat(50)).len(), 38);
    assert_eq!(product_instance_id(""), "hapto");
}

#[cfg(hapto_app)]
#[test]
fn the_offer_says_whether_this_system_made_the_endpoint() {
    use super::Offer;

    let info = Endpoint::new().info::<Replying>("Hapto Endpoint Test");
    let (offer, line) = Offer::new("Test", info, false);
    // CI's macOS runner may make it, and Windows without Windows MIDI
    // Services and Linux can't, which the line says.
    if offer.devices().is_empty() {
        assert!(
            line.starts_with("Test: offers no MIDI 2.0 endpoint, because "),
            "{line}"
        );
    } else {
        assert!(
            line.starts_with("Test: offers the MIDI 2.0 endpoint Hapto Endpoint Test"),
            "{line}"
        );
    }
}

/// The tests that need Windows MIDI Services, which
/// `scripts/run-midi-services-tests.sh` runs on a PC with Windows 11 25H2 or
/// later, from a folder with Microsoft's `Windows.Devices.Midi2.dll`.
#[cfg(windows)]
mod services {
    use std::sync::Arc;
    use std::time::Duration;

    use hapto_host::ci::{
        Address, Body, Categories, Discovery, Identity, Message, Muid, Offer as ProfileOffer,
        ProfileChange, ProfileId,
    };
    use hapto_host::layout::{StereoOut, Width};
    use hapto_host::standalone::{Standalone, StandaloneAudio};
    use hapto_host::{
        AuCodes, Block, Category, Event, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
    };
    use hapto_midi_devices::{Device, Direction, EventList, Instant, MidiApi, inputs, outputs};
    use hapto_ump::{SysEx7, SysExJoin};

    use crate::block::{Plan, Player};
    use crate::endpoint::Endpoint;
    use crate::midi::Midi;
    use crate::routing::{Filters, MidiCiOutputs};
    use crate::settings::Blocks;
    use crate::signal::Signal;

    const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);

    /// A processor that does nothing.
    struct Quiet;

    impl Processor for Quiet {
        type Layout = StereoOut;

        fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
            Status::Continue
        }
    }

    /// An instrument with a MIDI-CI identity that offers the Piano Profile on
    /// channel 1, off until an initiator turns it on.
    struct Piano {
        on: bool,
    }

    impl Plugin for Piano {
        const INFO: PluginInfo = PluginInfo {
            name: "Hapto Endpoint Piano",
            vendor: "Hapto",
            url: "",
            email: "",
            description: "",
            version: "0.1.0",
            id: "dev.hapto.endpoint-piano",
            vst3_class_id: [0; 16],
            au_codes: AuCodes {
                subtype: *b"Eppn",
                manufacturer: *b"Hapt",
            },
            category: Category::Instrument,
            features: &[],
            layouts: &[],
            midi_input: true,
            midi_output: false,
            midi_groups: 1,
            note_controllers: &[],
        };
        const MIDI_CI: Option<Identity> = Some(Identity {
            manufacturer: [0x7D, 0, 0],
            family: 1,
            model: 4,
            revision: [0, 1, 0, 0],
        });
        type Params = ();
        type Processor = Quiet;

        fn new(_: (), _: Parts) -> Self {
            Piano { on: false }
        }

        fn activate(&mut self, _: &ProcessSetup) -> Quiet {
            Quiet
        }

        fn profiles(&self, offers: &mut Vec<ProfileOffer>) {
            offers.push(ProfileOffer::channel(PIANO, 0, 0, self.on));
        }

        fn set_profile(&mut self, change: &ProfileChange) {
            self.on = change.on;
        }
    }

    /// Returns the packets of a message with `body` from `from` to `to`, at
    /// `address`, on group 1.
    fn packets(address: Address, from: Muid, to: Muid, body: Body<'_>) -> Vec<Event> {
        let mut bytes = Vec::new();
        Message::new(0, address, from, to, body)
            .write(&mut bytes)
            .expect("a message");
        let mut packets = Vec::new();
        SysEx7::packets(0, &bytes, |words| packets.push(Event::new(0, words)));
        packets
    }

    /// The app for [`Piano`], which opens no device of the computer's,
    /// only its endpoint, its player, and the devices that another app
    /// opens for the endpoint.
    struct Rig {
        midi: Midi,
        app: Standalone<Piano>,
        player: Player<StandaloneAudio<Piano>>,
        others: Vec<Device>,
    }

    impl Rig {
        fn new() -> Rig {
            let filters = Filters {
                inputs: Arc::new(|_| false),
                outputs: Arc::new(|_| false),
            };
            let mut midi = Midi::for_plugin::<Piano>(
                filters,
                MidiCiOutputs::default(),
                Some(MidiApi::WindowsMidiServices),
                Some(&Endpoint::new()),
                Piano::INFO.name,
            )
            .expect("the list reads")
            .expect("the plugin takes MIDI");
            println!("{:#?}", midi.take_lines());
            let others = midi
                .endpoint()
                .and_then(|offer| offer.live())
                .expect("the endpoint is made")
                .others_devices_for_tests();
            let (reader, writer) = midi.streams();
            let app = Standalone::<Piano>::new();
            assert_eq!(app.activate(48_000.0, 256, Width::STEREO_OUT), Ok(()));
            let plan = Plan::new(Blocks::Fixed, Signal::Silence);
            let player = Player::new(app.audio(), Width::STEREO_OUT, 2, 48_000.0, 256, plan)
                .with_midi(reader)
                .with_midi_out(writer)
                .with_routes(Some(midi.routes()));
            println!("{:#?}", midi.take_lines());
            Rig {
                midi,
                app,
                player,
                others,
            }
        }
    }

    /// Returns the packets of a Discovery from `from`.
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

    #[test]
    #[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test"]
    fn midi_ci_sent_to_the_endpoint_gets_the_plugins_replies_on_the_endpoint() {
        let Rig {
            mut midi,
            app,
            mut player,
            others,
        } = Rig::new();
        // The test stands in for a DAW on the endpoint's client side.
        let (mut daw_in, mut daw_reader) = inputs(4096);
        let (mut daw_out, mut daw_writer) = outputs(4096);
        for device in &others {
            match device.direction() {
                Direction::Input => daw_in.open(device).expect("the DAW reads the endpoint"),
                Direction::Output => daw_out.open(device).expect("the DAW sends to it"),
            }
        }
        let daw = Muid::new(0x00D4_0D4E).expect("28 bits");
        let mut join = SysExJoin::with_room(4096);
        // Plays blocks, ticks the plugin and the app, and reads what the DAW
        // hears, until `done` accepts it.
        let mut exchange = |sent: &[Event], done: &dyn Fn(&[Message<'static>]) -> bool| {
            daw_writer.write(Instant::now(), 48_000.0, sent);
            let mut heard = Vec::new();
            let start = std::time::Instant::now();
            while !done(&heard) {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "no reply came: {heard:?}"
                );
                let mut buffer = vec![0.0_f32; 256 * 2];
                player.play(&mut buffer);
                app.tick();
                midi.tick(std::time::Instant::now());
                let mut block = EventList::with_capacity(1024);
                daw_reader.read(Instant::now(), 256, &mut block);
                for event in block.as_slice() {
                    if let Some(whole) = join.push(event).whole {
                        let bytes: &'static [u8] = whole.data().to_vec().leak();
                        heard.extend(Message::read(0, bytes).ok());
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            heard
        };
        let sent = discovery(daw);
        let replied = |heard: &[Message<'static>]| {
            heard
                .iter()
                .any(|message| matches!(message.body, Body::DiscoveryReply { .. }))
        };
        let heard = exchange(&sent, &replied);
        let reply = heard
            .iter()
            .find(|message| matches!(message.body, Body::DiscoveryReply { .. }))
            .expect("a reply");
        assert_eq!(reply.destination, daw);
        let Body::DiscoveryReply { device, .. } = reply.body else {
            unreachable!("found above");
        };
        assert_eq!(Some(device.identity), Piano::MIDI_CI);
        let piano = reply.source;
        let sent = packets(Address::Channel(0), daw, piano, Body::ProfileInquiry);
        let profiles = |heard: &[Message<'static>]| {
            heard
                .iter()
                .any(|message| matches!(message.body, Body::ProfileReply { .. }))
        };
        let heard = exchange(&sent, &profiles);
        let reply = heard
            .iter()
            .find(|message| matches!(message.body, Body::ProfileReply { .. }))
            .expect("a profile reply");
        assert_eq!(reply.destination, daw);
        let Body::ProfileReply { enabled, disabled } = reply.body else {
            unreachable!("found above");
        };
        assert_eq!(enabled.iter().count(), 0, "{reply:?}");
        assert_eq!(disabled.iter().collect::<Vec<_>>(), [PIANO], "{reply:?}");
        midi.stop();
    }
}
