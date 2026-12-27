//! Tests what the app's own endpoint declares for a plugin, from the
//! author's choices and the plugin's declarations, the product instance id
//! that the app makes and tries for each copy, the block's name cut to fit,
//! its hint and the block that declares MIDI-CI, the author's mistakes that
//! panic, which failures it tries again after, and the line that says
//! whether the endpoint was made on the system
//! that runs the tests. On Windows MIDI Services, MIDI-CI through the
//! endpoint reaches the plugin's responder, and the app makes the endpoint
//! again after the service restarts.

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
                registered_controllers: &[],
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
    // A plugin that sends no MIDI of its own still sends MIDI-CI's replies,
    // and a UI shows its block as a receiver.
    assert_eq!(
        direction(endpoint.info::<QuietReplying>("x")),
        (BlockDirection::Bidirectional, 2)
    );
    let quiet = endpoint.info::<QuietReplying>("x");
    assert_eq!(quiet.blocks[0].ui_hint, BlockDirection::Input);
    let replying = endpoint.info::<Replying>("x");
    assert_eq!(replying.blocks[0].ui_hint, BlockDirection::Bidirectional);
}

#[test]
fn a_long_name_cuts_the_filled_in_blocks_name_to_91_bytes() {
    // 95 bytes, which a name holds and a block's name doesn't, with a
    // character of two bytes across the cut.
    let name = format!("{}\u{e9}{}", "x".repeat(90), "y".repeat(3));
    assert_eq!(name.len(), 95);
    let info = Endpoint::new()
        .with_name(name.clone())
        .info::<Listening>("x");
    assert_eq!(info.name, name);
    assert_eq!(info.blocks[0].name, "x".repeat(90), "cut before the e");
    assert_eq!(info.check(), Ok(()));
    let info = Endpoint::new().info::<Listening>(&"z".repeat(98));
    assert_eq!(info.blocks[0].name, "z".repeat(91));
}

#[test]
fn only_the_block_that_holds_group_1_declares_midi_ci() {
    let keys = FunctionBlock::new("Keys", 4, 1, BlockDirection::Output);
    let synth = FunctionBlock::new("Synth", 0, 2, BlockDirection::Bidirectional);
    let info = Endpoint::new()
        .with_block(keys.clone())
        .with_block(synth.clone())
        .info::<Replying>("x");
    let versions: Vec<u8> = info
        .blocks
        .iter()
        .map(|block| block.midi_ci_version)
        .collect();
    assert_eq!(versions, [0, 2]);
    // A plugin that doesn't reply declares MIDI-CI on no block.
    let info = Endpoint::new().with_block(synth).info::<Listening>("x");
    assert_eq!(info.blocks[0].midi_ci_version, 0);
}

#[test]
#[should_panic(expected = "declares MIDI-CI, which only the block that holds group 1")]
fn a_block_off_group_1_that_declares_midi_ci_is_the_authors_mistake() {
    let mut keys = FunctionBlock::new("Keys", 4, 1, BlockDirection::Output);
    keys.midi_ci_version = 2;
    let synth = FunctionBlock::new("Synth", 0, 1, BlockDirection::Bidirectional);
    let _ = Endpoint::new()
        .with_block(synth)
        .with_block(keys)
        .info::<Replying>("x");
}

#[test]
#[should_panic(expected = "no block of the endpoint holds group 1")]
fn a_plugin_that_replies_needs_a_block_that_holds_group_1() {
    let keys = FunctionBlock::new("Keys", 4, 1, BlockDirection::Output);
    let _ = Endpoint::new().with_block(keys).info::<Replying>("x");
}

#[test]
#[should_panic(expected = "Endpoint::with_identity gives an identity other than the plugin's")]
fn an_identity_other_than_the_plugins_midi_ci_identity_is_the_authors_mistake() {
    let other = Identity {
        manufacturer: [0x00, 0x21, 0x09],
        ..PROBE
    };
    let _ = Endpoint::new().with_identity(other).info::<Replying>("x");
}

#[test]
#[should_panic(expected = "give Endpoint::with_name, or App::with_midi_name, a name of 1 to 98")]
fn a_name_that_the_endpoint_cant_declare_is_the_authors_mistake() {
    let _ = Endpoint::new()
        .with_name("x".repeat(99))
        .info::<Listening>("x");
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
    // An identity of the author's, for a plugin that names none.
    let info = endpoint.info::<Sending>("Probe");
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
        "com-example-my-synth"
    );
    assert_eq!(product_instance_id("caf\u{e9} au lait"), "caf--au-lait");
    // Each copy's id, to -9, within the 32 characters that Windows MIDI
    // Services keeps.
    let long = product_instance_id(&"x".repeat(50));
    assert_eq!(format!("{long}_9").len(), 32);
    // DAWs store it, so it must never change.
    assert_eq!(
        product_instance_id("com.longvendorname.instruments.synth"),
        "com-longvendorname-in-402c409b"
    );
    assert_ne!(
        product_instance_id("com.longvendorname.instruments.synth"),
        product_instance_id("com.longvendorname.instruments.bass")
    );
    assert_eq!(product_instance_id(""), "hapto");
}

#[cfg(hapto_app)]
#[test]
fn each_copys_id_is_tried_while_one_is_taken_and_the_authors_alone() {
    use hapto_midi_devices::EndpointError;

    use super::offer::each_copy;

    let info = Endpoint::new().info::<Replying>("Probe");
    // The first two copies' ids are taken, so the third copy's is made.
    let mut tried = Vec::new();
    let made = each_copy(&info, false, |info| {
        tried.push(info.product_instance_id.clone());
        if tried.len() < 3 {
            Err(EndpointError::Taken)
        } else {
            Ok(info.product_instance_id)
        }
    });
    assert_eq!(made.as_deref(), Ok("dev-hapto-endpoint-test_3"));
    assert_eq!(
        tried,
        [
            "dev-hapto-endpoint-test_1",
            "dev-hapto-endpoint-test_2",
            "dev-hapto-endpoint-test_3"
        ]
    );
    // Another failure ends the tries, and the author's id is tried alone.
    let mut count = 0;
    let refused = each_copy(&info, false, |_| -> Result<(), _> {
        count += 1;
        Err(EndpointError::Refused("no".to_owned()))
    });
    assert_eq!(
        (refused, count),
        (Err(EndpointError::Refused("no".to_owned())), 1)
    );
    let mut count = 0;
    let taken = each_copy(&info, true, |_| -> Result<(), _> {
        count += 1;
        Err(EndpointError::Taken)
    });
    assert_eq!((taken, count), (Err(EndpointError::Taken), 1));
    // Every copy's id is taken, up to the ninth.
    let mut last = String::new();
    let all = each_copy(&info, false, |info| -> Result<(), _> {
        last = info.product_instance_id;
        Err(EndpointError::Taken)
    });
    assert_eq!(all, Err(EndpointError::Taken));
    assert_eq!(last, "dev-hapto-endpoint-test_9");
}

#[cfg(hapto_app)]
#[test]
fn a_failure_that_may_pass_is_tried_again_and_one_that_cant_is_not() {
    use hapto_midi_devices::{ApiError, EndpointError};

    use super::offer::may_pass;

    for why in [
        EndpointError::Taken,
        EndpointError::Refused("no".to_owned()),
        EndpointError::Api(ApiError::ServiceOff),
        EndpointError::Api(ApiError::TimedOut),
    ] {
        assert!(may_pass(&why), "{why:?}");
    }
    for why in [
        EndpointError::NotOnThisSystem,
        EndpointError::OldMacOs,
        EndpointError::Api(ApiError::OldWindows),
        EndpointError::Api(ApiError::NoApi),
        EndpointError::Name,
        EndpointError::Blocks,
    ] {
        assert!(!may_pass(&why), "{why:?}");
    }
}

#[cfg(hapto_app)]
#[test]
fn the_offer_says_whether_this_system_made_the_endpoint() {
    use super::Offer;

    let info = Endpoint::new().info::<Replying>("Hapto Endpoint Test");
    let (offer, line) = Offer::new("Test", info, false);
    // A test runs on a thread of its own, where macOS refuses the endpoint,
    // and Windows without Windows MIDI Services and Linux can't make it,
    // which the line says.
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

#[cfg(hapto_app)]
#[test]
fn an_endpoint_with_the_research_manufacturer_says_so_in_a_line() {
    use std::sync::Arc;

    use crate::midi::Midi;
    use crate::routing::{Filters, MidiCiOutputs};

    let filters = || Filters {
        inputs: Arc::new(|_| false),
        outputs: Arc::new(|_| false),
    };
    let ci = MidiCiOutputs::default;
    let lines = |midi: Option<Midi>| midi.expect("the plugin takes MIDI").take_lines();
    let research =
        Midi::for_plugin::<Listening>(filters(), ci(), None, Some(&Endpoint::new()), "x");
    let said = lines(research.expect("the list reads"));
    assert!(
        said.iter()
            .any(|line| line.contains("manufacturer ID 0x7D")),
        "{said:?}"
    );
    let own = Midi::for_plugin::<Replying>(filters(), ci(), None, Some(&Endpoint::new()), "x");
    let said = lines(own.expect("the list reads"));
    assert!(!said.iter().any(|line| line.contains("0x7D")), "{said:?}");
}

#[cfg(hapto_app)]
#[test]
fn an_id_that_the_author_gives_holds_for_every_copy() {
    use std::sync::Arc;

    use crate::midi::Midi;
    use crate::routing::{Filters, MidiCiOutputs};

    let filters = Filters {
        inputs: Arc::new(|_| false),
        outputs: Arc::new(|_| false),
    };
    let endpoint = Endpoint::new().with_product_instance_id("serial-1");
    let midi = Midi::for_plugin::<Listening>(
        filters,
        MidiCiOutputs::default(),
        None,
        Some(&endpoint),
        "x",
    )
    .expect("the list reads")
    .expect("the plugin takes MIDI");
    let offer = midi.endpoint().expect("an endpoint");
    assert_eq!(offer.copies(), ["serial-1"], "no copy takes another id");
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
            registered_controllers: &[],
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
    #[ignore = "needs Windows 11 25H2 or later, with Windows MIDI Services' API beside the test, and an administrator, because it restarts the MIDI service"]
    fn after_the_service_restarts_the_app_makes_its_endpoint_again_and_opens_it_at_once() {
        let Rig {
            mut midi,
            app,
            mut player,
            ..
        } = Rig::new();
        // Every line so far, with when it came.
        let mut seen: Vec<(std::time::Instant, String)> = Vec::new();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        // Ticks the app, about 60 times a second, until a line after the
        // first `from` lines holds `text`, and returns its place.
        let mut tick_until = |text: &str, from: usize| loop {
            if let Some(at) = seen
                .iter()
                .skip(from)
                .position(|(_, line)| line.contains(text))
            {
                return from + at;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no line holds {text:?} after 30 seconds"
            );
            let mut buffer = vec![0.0_f32; 256 * 2];
            player.play(&mut buffer);
            app.tick();
            midi.tick(std::time::Instant::now());
            for line in midi.take_lines() {
                println!("{line}");
                seen.push((std::time::Instant::now(), line));
            }
            std::thread::sleep(Duration::from_millis(16));
        };
        let restarted = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", "Restart-Service midisrv -Force"])
            .status()
            .expect("PowerShell runs");
        assert!(restarted.success(), "the MIDI service restarts");
        let went = tick_until("went, because the system removed it", 0);
        let made = tick_until("offers the MIDI 2.0 endpoint", went);
        // Its input opens again with the endpoint, not after the wait that
        // keeps a device that left from opening.
        let opened = tick_until("MIDI in from Hapto Endpoint Piano", made);
        let (made, opened) = (seen[made].0, seen[opened].0);
        assert!(
            opened.duration_since(made) < Duration::from_secs(2),
            "the input opened {:?} after the endpoint was made",
            opened.duration_since(made)
        );
        midi.stop();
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
