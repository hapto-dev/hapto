//! Tests the app's own UMP endpoint against CoreMIDI, on macOS 15 and later,
//! which CI's runner has. On an older macOS every test is ignored, unless
//! `HAPTO_UMP_ENDPOINTS` is set, as CI sets it, and elsewhere there is none.
//!
//! Apple asks for every call to CoreMIDI's `MIDIUMPMutableEndpoint` to be
//! made on the main thread. libtest runs each test on a thread of its own,
//! so the file runs its tests itself, through `libtest-mimic`, one at a time
//! on the main thread, and runs the main thread's run loop while a test
//! waits. Before any test, it prints whether the endpoint is made off the
//! main thread, on it with no function block, and on it with two blocks,
//! with the reason for each refusal.
//!
//! A CoreMIDI client of the test's own stands in for another app, such as a
//! DAW, on the endpoint's source and destination. The tests check that:
//! - the endpoint is refused off the main thread, with a reason that says so;
//! - the app's list leaves the endpoint out, another app's list holds it, and
//!   it goes when it drops;
//! - the endpoint holds exactly the blocks that it registered, and not a
//!   list with one missing, one more, or another name, which is how the app
//!   checks a registration that macOS 15 says failed without an error;
//! - CoreMIDI's `MIDIUMPEndpointManager`, which a DAW on macOS reads, lists
//!   its name, product instance id, identity, protocol and static blocks,
//!   each with its name, direction and groups, as the `EndpointInfo`
//!   declares them, and stops listing it when it drops. macOS 15 lists
//!   every block's direction as 0, which the test accepts there alone, and
//!   says so;
//! - another app discovers its name, product instance id, identity and
//!   blocks, once each, so a reply of CoreMIDI's own would show as a second
//!   one;
//! - a Stream Configuration Request gets one notification;
//! - notes sent to the endpoint reach the app's input, with no UMP Stream
//!   message among them, and what the app sends reaches the other app as
//!   MIDI 2.0 on its group;
//! - notes go both ways between the endpoint and another app's ports that
//!   the crate opens;
//! - a second endpoint with a product instance id that one has is refused;
//! - a second input on the endpoint is refused, and the first still reads;
//! - once the endpoint drops, an output open on it closes at its tick, and
//!   its devices don't open;
//! - an endpoint that drops before the output on it ends the output's notes;
//! - another app's port named as the endpoint, before it and after it, opens
//!   as itself, and never as the endpoint's own side;
//! - what the app sends on its endpoint carries the host's time;
//! - an id that another app's endpoint has is taken;
//! - another app's endpoint's devices are found by its product instance id,
//!   as the app finds its other copies' endpoints;
//! - an endpoint with no block is listed with static blocks;
//! - another process's endpoint, which the binary makes as that process, is
//!   Taken at once by its product instance id, and its devices are found by
//!   it at once, before this process's run loop turns, as a second copy of
//!   the app needs as it starts. The test prints the tags of its sides and
//!   when CoreMIDI's manager lists it.
//!
//! CoreMIDI's manager numbers blocks from 1, which the manager's test
//! checks, where the app's replies number them from 0.
//!
//! Ignored tests print what they find: whether releasing an endpoint that is
//! on removes it from the manager's list without the call that turns it off,
//! whether an endpoint's sides are listed before it is on and after a
//! release without it, and what MIDI 1.0 that another app sends reaches the
//! app as, after CoreMIDI's translation. One more tries variants of the
//! blocks and of how they
//! are registered, each on an endpoint of its own that it releases before
//! the next, and prints a line for each: what registering the blocks and
//! turning the endpoint on returned, which blocks the endpoint then holds,
//! and what CoreMIDI's manager lists of it.

fn main() -> std::process::ExitCode {
    // The binary that a test runs as another process, which makes an
    // endpoint and holds it.
    #[cfg(target_os = "macos")]
    if let Some(endpoint) = std::env::var_os(macos::OTHER_PROCESS) {
        return macos::other_process(&endpoint);
    }
    let mut arguments = libtest_mimic::Arguments::from_args();
    arguments.test_threads = Some(1);
    #[cfg(target_os = "macos")]
    let trials = macos::trials(arguments.list || macos::diagnose());
    #[cfg(not(target_os = "macos"))]
    let trials = Vec::new();
    libtest_mimic::run(&arguments, trials).exit_code()
}

#[cfg(target_os = "macos")]
mod macos {
    use std::time::Duration;

    use hapto_midi_devices::{
        BlockDirection, Device, Devices, Direction, EndpointError, EndpointInfo, Event, EventList,
        FunctionBlock, Identity, InputsReader, Instant, OpenError, VirtualEndpoint,
        endpoint_devices, inputs, outputs,
    };
    use libtest_mimic::Trial;

    use super::coremidi::{self, Block, DeviceInfo, Listed, Peer, Sides};

    /// Each test, by its name.
    macro_rules! trial {
        ($test:ident) => {
            Trial::test(stringify!($test), || {
                $test();
                Ok(())
            })
        };
    }

    /// Returns every test, in the order they run, each ignored unless
    /// `runs`.
    pub(crate) fn trials(runs: bool) -> Vec<Trial> {
        let trials = vec![
            trial!(the_endpoint_is_refused_off_the_main_thread_with_a_reason_that_says_so),
            trial!(the_list_leaves_the_endpoint_out_and_another_apps_holds_it_until_it_drops),
            trial!(the_endpoint_holds_exactly_its_blocks_and_not_another_list),
            trial!(coremidis_manager_lists_the_endpoint_as_it_declares_itself_until_it_drops),
            trial!(another_app_discovers_the_endpoint_as_it_declares_itself_once),
            trial!(a_stream_configuration_request_gets_one_notification),
            trial!(notes_reach_the_apps_input_and_what_the_app_sends_reaches_the_other_app),
            trial!(notes_go_both_ways_with_another_apps_ports_that_the_crate_opens),
            trial!(a_second_endpoint_with_a_product_instance_id_that_one_has_is_refused),
            trial!(a_second_input_on_the_endpoint_is_refused_and_the_first_still_reads),
            trial!(once_the_endpoint_drops_an_output_on_it_closes_and_its_devices_dont_open),
            trial!(an_endpoint_that_drops_first_ends_the_notes_of_its_output),
            trial!(a_port_named_as_the_endpoint_opens_as_itself_and_not_as_the_endpoint),
            trial!(what_the_app_sends_on_its_endpoint_carries_the_hosts_time),
            trial!(an_id_that_another_apps_endpoint_has_is_taken),
            trial!(another_apps_endpoint_is_found_by_its_product_instance_id),
            trial!(an_endpoint_with_no_block_is_listed_with_static_blocks),
            trial!(another_process_endpoints_id_is_taken_and_its_devices_found_at_once),
        ];
        let probes = [
            trial!(releasing_an_endpoint_that_is_on_removes_it_from_the_managers_list),
            trial!(each_variant_of_the_function_blocks_prints_how_it_went),
            trial!(an_endpoints_sides_before_it_is_on_and_after_a_release_without_it),
            trial!(midi_1_sent_to_the_endpoint_reaches_the_app_as_coremidi_translates_it),
        ];
        trials
            .into_iter()
            .map(|trial| trial.with_ignored_flag(!runs))
            .chain(probes.map(|probe| probe.with_ignored_flag(true)))
            .collect()
    }

    /// Prints whether the endpoint is made off the main thread, on it with
    /// no block, and on it with two blocks, with the reason for each
    /// refusal, before any test, so a refusal shows whichever test fails.
    /// Returns whether this macOS has UMP endpoints.
    pub(crate) fn diagnose() -> bool {
        let off = std::thread::spawn(|| {
            let made = VirtualEndpoint::new(info("Hapto Own Off Main", "hapto-own-off-main"));
            said("off the main thread", &made)
        })
        .join()
        .expect("the thread ends");
        println!("{off}");
        let bare = VirtualEndpoint::new(EndpointInfo::new(
            "Hapto Own Bare",
            "hapto-own-bare",
            identity(),
        ));
        println!("{}", said("on the main thread with no block", &bare));
        drop(bare);
        let full = VirtualEndpoint::new(info("Hapto Own Full", "hapto-own-full"));
        println!("{}", said("on the main thread with two blocks", &full));
        let has_endpoints = !matches!(full, Err(EndpointError::OldMacOs));
        drop(full);
        if !has_endpoints {
            assert!(
                std::env::var_os("HAPTO_UMP_ENDPOINTS").is_none_or(|asks| asks.is_empty()),
                "HAPTO_UMP_ENDPOINTS asks for UMP endpoints, which this macOS lacks"
            );
            println!("this macOS has no UMP endpoint, so every test is ignored");
        }
        has_endpoints
    }

    /// Returns a line that says whether `made` made the endpoint, or why not.
    fn said(how: &str, made: &Result<VirtualEndpoint, EndpointError>) -> String {
        match made {
            Ok(_) => format!("{how}: made"),
            Err(why) => format!("{how}: not made, because {why}"),
        }
    }

    /// The identity that the tests' endpoints declare.
    fn identity() -> Identity {
        Identity {
            manufacturer: [0x7D, 0, 0],
            family: 0x48,
            model: 2,
            revision: [0, 1, 2, 3],
        }
    }

    /// Returns an endpoint named `name` whose product instance id is `id`,
    /// with a block on group 1 and one that sends on group 3.
    fn info(name: &str, id: &str) -> EndpointInfo {
        EndpointInfo::new(name, id, identity())
            .with_block(FunctionBlock::new(
                "Synth",
                0,
                1,
                BlockDirection::Bidirectional,
            ))
            .with_block(FunctionBlock::new(
                "Arpeggiator",
                2,
                1,
                BlockDirection::Output,
            ))
    }

    /// Makes the endpoint that `info` declares, and panics with the whole
    /// reason if it is refused.
    fn made(info: EndpointInfo) -> VirtualEndpoint {
        VirtualEndpoint::new(info)
            .unwrap_or_else(|why| panic!("macOS 15 makes the endpoint on the main thread: {why}"))
    }

    /// Returns the MIDI read into blocks of 512 frames, once `done` accepts
    /// it, running the main thread's run loop meanwhile.
    fn read_until(reader: &mut InputsReader, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
        let mut read = Vec::new();
        coremidi::pump_until("the input to read it", || {
            let mut block = EventList::with_capacity(1024);
            reader.read(Instant::now(), 512, &mut block);
            read.extend_from_slice(block.as_slice());
            done(&read)
        });
        read
    }

    fn the_endpoint_is_refused_off_the_main_thread_with_a_reason_that_says_so() {
        let made = std::thread::spawn(|| {
            VirtualEndpoint::new(info("Hapto Own Off Main", "hapto-own-off-main")).err()
        })
        .join()
        .expect("the thread ends");
        match made {
            Some(EndpointError::Refused(why)) => assert!(why.contains("main thread"), "{why}"),
            other => panic!("the endpoint is refused off the main thread: {other:?}"),
        }
    }

    fn the_list_leaves_the_endpoint_out_and_another_apps_holds_it_until_it_drops() {
        let declared = info("Hapto Own Listed", "hapto-own-listed");
        let endpoint = made(declared.clone());
        let others = endpoint.others_devices_for_tests();
        let directions: Vec<Direction> = others.iter().map(Device::direction).collect();
        assert_eq!(directions, [Direction::Input, Direction::Output]);
        assert!(
            Devices::new()
                .all()
                .iter()
                .all(|device| !others.contains(device)),
            "the app's own list"
        );
        let sides = Sides::of(&declared, &others);
        assert!(sides.are_listed(), "CoreMIDI lists the endpoint's sides");
        let dropped = endpoint.drop_for_tests();
        if !coremidi::waited(|| !sides.are_listed()) {
            panic!(
                "still waiting for the endpoint to go: {}",
                sides.left(&dropped)
            );
        }
    }

    fn coremidis_manager_lists_the_endpoint_as_it_declares_itself_until_it_drops() {
        let declared = info("Hapto Own Manager", "hapto-own-manager");
        let endpoint = made(declared.clone());
        let (name, id) = (&declared.name, &declared.product_instance_id);
        coremidi::pump_until("CoreMIDI's manager to list the endpoint", || {
            coremidi::listed(name, id).is_some()
        });
        let mut listed = coremidi::listed(name, id).expect("the manager lists it");
        let expected = expected(&declared);
        if macos_major() == Some(15) {
            accept_direction_zero(&mut listed, &expected);
        }
        assert_eq!(listed, expected);
        let sides = Sides::of(&declared, &endpoint.others_devices_for_tests());
        let dropped = endpoint.drop_for_tests();
        if !coremidi::waited(|| coremidi::listed(name, id).is_none()) {
            kept(
                "still waiting for CoreMIDI's manager to stop listing the endpoint",
                &sides.left(&dropped),
            );
        }
    }

    /// Says that a dropped endpoint stayed, with `left`, what is left of it.
    /// On macOS 15, which keeps it until the app quits, it prints a line,
    /// and the test goes on. Elsewhere it panics with `waiting`.
    fn kept(waiting: &str, left: &str) {
        if macos_major() == Some(15) {
            println!("macOS 15 kept the endpoint after it dropped: {left}");
        } else {
            panic!("{waiting}: {left}");
        }
    }

    /// Returns the major version of macOS, such as 15, as `sw_vers` says it,
    /// or `None` if it doesn't.
    fn macos_major() -> Option<u32> {
        let said = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()?;
        let version = String::from_utf8(said.stdout).ok()?;
        version.trim().split('.').next()?.parse().ok()
    }

    /// Gives each block that `listed` holds with direction 0 the direction
    /// that `expected` gives it, and prints a line that says so, because
    /// macOS 15's manager lists every block's direction as 0.
    fn accept_direction_zero(listed: &mut Listed, expected: &Listed) {
        let (Some(blocks), Some(declared)) = (listed.blocks.as_mut(), expected.blocks.as_ref())
        else {
            return;
        };
        let mut zeros = 0;
        for (block, declared) in blocks.iter_mut().zip(declared) {
            if block.direction == 0 {
                block.direction = declared.direction;
                zeros += 1;
            }
        }
        if zeros > 0 {
            println!(
                "macOS 15's manager lists direction 0 for {zeros} of the endpoint's {} blocks, \
                 which the test accepts on macOS 15 alone",
                blocks.len()
            );
        }
    }

    fn the_endpoint_holds_exactly_its_blocks_and_not_another_list() {
        let declared = info("Hapto Own Held", "hapto-own-held");
        let endpoint = made(declared.clone());
        let blocks = declared.blocks;
        if let Err(held) = endpoint.holds_blocks_for_tests(&blocks) {
            panic!("the endpoint holds its blocks: {held}");
        }
        let renamed = {
            let mut renamed = blocks.clone();
            renamed[1].name = "Arp".to_owned();
            renamed
        };
        let wrong = [
            ("a block missing", blocks[..1].to_vec()),
            ("one more block", [&blocks[..], &blocks[..1]].concat()),
            ("another name", renamed),
        ];
        for (what, list) in wrong {
            assert!(endpoint.holds_blocks_for_tests(&list).is_err(), "{what}");
        }
    }

    /// Returns what CoreMIDI's manager should list for the endpoint that
    /// `info` declares: the MIDI 2.0 Protocol, static blocks, and each block
    /// on, with its direction as CoreMIDI numbers it.
    fn expected(info: &EndpointInfo) -> Listed {
        Listed {
            name: Some(info.name.clone()),
            product_instance_id: Some(info.product_instance_id.clone()),
            device: Some(DeviceInfo {
                manufacturer: info.identity.manufacturer,
                family: info.identity.family,
                model: info.identity.model,
                revision: info.identity.revision,
            }),
            protocol: 2,
            static_blocks: true,
            blocks: Some(
                info.blocks
                    .iter()
                    .zip(1..)
                    .map(|(block, id)| Block {
                        id,
                        name: Some(block.name.clone()),
                        direction: direction(block.direction),
                        first_group: block.first_group,
                        groups: block.groups,
                        enabled: true,
                    })
                    .collect(),
            ),
        }
    }

    /// Returns the number that UMP and CoreMIDI give `direction`: 1 for
    /// input, 2 for output and 3 for both.
    fn direction(direction: BlockDirection) -> u8 {
        match direction {
            BlockDirection::Input => 1,
            BlockDirection::Output => 2,
            BlockDirection::Bidirectional => 3,
        }
    }

    fn another_app_discovers_the_endpoint_as_it_declares_itself_once() {
        let declared = info("Hapto Own Discovery", "hapto-own-discovery");
        let endpoint = made(declared.clone());
        let peer = Peer::new(&endpoint);
        // An Endpoint Discovery that asks for every notification.
        peer.send(&[0xF000_0101, 0x1F, 0, 0]);
        let expected = endpoint_notifications(&declared);
        assert_eq!(peer.heard(|heard| heard.len() >= expected.len()), expected);
        // A Function Block Discovery that asks for each block's info and name.
        peer.send(&[0xF010_FF03, 0, 0, 0]);
        let expected = block_notifications(&declared);
        assert_eq!(peer.heard(|heard| heard.len() >= expected.len()), expected);
        coremidi::run_loop(Duration::from_millis(500));
        assert_eq!(peer.taken(), Vec::<u32>::new(), "one reply each");
    }

    /// Returns the words of the notifications that an Endpoint Discovery of
    /// every kind gets from the endpoint that `info` declares, as the UMP
    /// specification lays them out: its info, its identity, its name, its
    /// product instance id and its stream configuration.
    fn endpoint_notifications(info: &EndpointInfo) -> Vec<u32> {
        let blocks = u32::try_from(info.blocks.len()).expect("32 blocks at most");
        let [m1, m2, m3] = info.identity.manufacturer;
        let low = |value: u16| (value & 0x7F) as u8;
        let high = |value: u16| (value >> 7 & 0x7F) as u8;
        let (family, model) = (info.identity.family, info.identity.model);
        // UMP 1.1, static blocks, their count, and MIDI 2.0 alone.
        let mut words = vec![0xF001_0101, 1 << 31 | blocks << 24 | 1 << 9, 0, 0];
        words.extend([
            0xF002_0000,
            u32::from_be_bytes([0, m1, m2, m3]),
            u32::from_be_bytes([low(family), high(family), low(model), high(model)]),
            u32::from_be_bytes(info.identity.revision),
        ]);
        words.extend(text(0x003, None, &info.name));
        words.extend(text(0x004, None, &info.product_instance_id));
        words.extend([0xF006_0200, 0, 0, 0]);
        words
    }

    /// Returns the words of the notifications that a Function Block
    /// Discovery of each block's info and name gets from the endpoint that
    /// `info` declares.
    fn block_notifications(info: &EndpointInfo) -> Vec<u32> {
        let mut words = Vec::new();
        for (number, block) in (0_u8..).zip(&info.blocks) {
            // Active, with a hint that says what the direction says.
            let way = u32::from(direction(block.direction));
            words.extend([
                0xF011_8000 | u32::from(number) << 8 | way << 4 | way,
                u32::from_be_bytes([block.first_group, block.groups, block.midi_ci_version, 0]),
                0,
                0,
            ]);
            words.extend(text(0x012, Some(number), &block.name));
        }
        words
    }

    /// Returns the words of the stream message of `status` that carries
    /// `text`, after the byte `fixed` if it has one, in as many packets as it
    /// takes: one whole, or a start, continues and an end.
    fn text(status: u32, fixed: Option<u8>, text: &str) -> Vec<u32> {
        let room = if fixed.is_some() { 13 } else { 14 };
        let chunks: Vec<&[u8]> = text.as_bytes().chunks(room).collect();
        let last = chunks.len() - 1;
        let mut words = Vec::new();
        for (index, chunk) in chunks.into_iter().enumerate() {
            let form: u32 = match index {
                0 if last == 0 => 0,
                0 => 1,
                index if index == last => 3,
                _ => 2,
            };
            let mut bytes = [0_u8; 16];
            bytes[..4].copy_from_slice(&(0xF000_0000 | form << 26 | status << 16).to_be_bytes());
            if let Some(byte) = fixed {
                bytes[2] = byte;
            }
            let start = 16 - room;
            bytes[start..start + chunk.len()].copy_from_slice(chunk);
            words.extend(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|word| u32::from_be_bytes(*word)),
            );
        }
        words
    }

    fn a_stream_configuration_request_gets_one_notification() {
        let endpoint = made(info("Hapto Own Configuration", "hapto-own-config"));
        let peer = Peer::new(&endpoint);
        // MIDI 1.0 asked for, and MIDI 2.0 kept, with no timestamps.
        peer.send(&[0xF005_0100, 0, 0, 0]);
        assert_eq!(peer.heard(|heard| heard.len() >= 4), [0xF006_0200, 0, 0, 0]);
        coremidi::run_loop(Duration::from_millis(500));
        assert_eq!(peer.taken(), Vec::<u32>::new(), "one notification");
    }

    fn notes_reach_the_apps_input_and_what_the_app_sends_reaches_the_other_app() {
        let endpoint = made(info("Hapto Own Notes", "hapto-own-notes"));
        let (mut ins, mut reader) = inputs(1024);
        let (mut outs, mut writer) = outputs(1024);
        ins.open(endpoint.input()).expect("the input opens");
        outs.open(endpoint.output()).expect("the output opens");
        let peer = Peer::new(&endpoint);
        // A request between two notes on group 3: the app reads the notes
        // alone.
        let note = [0x4290_3C00, 0xC800_0000];
        let other = [0x4290_3E00, 0xC800_0000];
        peer.send(&[note[0], note[1], 0xF005_0200, 0, 0, 0, other[0], other[1]]);
        let read = read_until(&mut reader, |read| read.len() >= 2);
        let words: Vec<[u32; 2]> = read
            .iter()
            .map(|event| [event.words[0], event.words[1]])
            .collect();
        assert_eq!(words, [note, other]);
        assert_eq!(peer.heard(|heard| heard.len() >= 4), [0xF006_0200, 0, 0, 0]);
        // What the app sends goes out as it is, MIDI 2.0 on its group.
        let sent = [0x4190_4000, 0x8000_0000, 0, 0];
        writer.write(Instant::now(), 48_000.0, &[Event::new(0, sent)]);
        assert_eq!(peer.heard(|heard| heard.len() >= 2), sent[..2]);
        assert!(ins.close(endpoint.input().id()));
        assert!(outs.close(endpoint.output().id()));
    }

    fn notes_go_both_ways_with_another_apps_ports_that_the_crate_opens() {
        let endpoint = made(info("Hapto Own Both Ways", "hapto-own-both-ways"));
        let others = endpoint.others_devices_for_tests();
        let other = |direction| {
            others
                .iter()
                .find(|device| device.direction() == direction)
                .expect("both ways")
        };
        let (mut ins, mut reader) = inputs(1024);
        let (mut outs, mut writer) = outputs(1024);
        ins.open(endpoint.input())
            .expect("the endpoint's input opens");
        outs.open(endpoint.output())
            .expect("the endpoint's output opens");
        let (mut their_ins, mut their_reader) = inputs(1024);
        let (mut their_outs, mut their_writer) = outputs(1024);
        their_ins
            .open(other(Direction::Input))
            .expect("another app reads the endpoint");
        their_outs
            .open(other(Direction::Output))
            .expect("another app sends to the endpoint");
        // What the app sends reaches the other app as MIDI 2.0 on its group.
        let sent = [0x4190_4000, 0x8000_0000, 0, 0];
        writer.write(Instant::now(), 48_000.0, &[Event::new(0, sent)]);
        let heard = read_until(&mut their_reader, |read| !read.is_empty());
        assert_eq!(heard[0].words, sent, "{heard:?}");
        // What the other app sends, which the crate sends to CoreMIDI as MIDI
        // 1.0, reaches the app's input upgraded on group 1.
        let note = [0x4090_3C00, 0xC800_0000, 0, 0];
        their_writer.write(Instant::now(), 48_000.0, &[Event::new(0, note)]);
        let read = read_until(&mut reader, |read| !read.is_empty());
        assert_eq!(read[0].words[0], 0x4090_3C00, "{read:?}");
    }

    fn a_second_endpoint_with_a_product_instance_id_that_one_has_is_refused() {
        let _first = made(info("Hapto Own Twice", "hapto-own-twice"));
        assert_eq!(
            VirtualEndpoint::new(info("Hapto Own Twice", "hapto-own-twice")).err(),
            Some(EndpointError::Taken)
        );
        let _second = made(info("Hapto Own Twice", "hapto-own-twice-2"));
    }

    fn a_second_input_on_the_endpoint_is_refused_and_the_first_still_reads() {
        let endpoint = made(info("Hapto Own One Input", "hapto-own-one-input"));
        let (mut first, mut reader) = inputs(1024);
        first.open(endpoint.input()).expect("the first input opens");
        let (mut second, _other) = inputs(1024);
        assert_eq!(second.open(endpoint.input()), Err(OpenError::InUse));
        let peer = Peer::new(&endpoint);
        let note = [0x4090_3C00, 0xC800_0000];
        peer.send(&note);
        let read = read_until(&mut reader, |read| !read.is_empty());
        assert_eq!(read[0].words[..2], note, "{read:?}");
    }

    fn once_the_endpoint_drops_an_output_on_it_closes_and_its_devices_dont_open() {
        let endpoint = made(info("Hapto Own Dropped", "hapto-own-dropped"));
        let (input, output) = (endpoint.input().clone(), endpoint.output().clone());
        let (mut outs, _writer) = outputs(1024);
        outs.open(&output).expect("the output opens");
        drop(endpoint);
        coremidi::pump_until("the output to close", || outs.tick() == [output.clone()]);
        let (mut ins, _reader) = inputs(1024);
        assert_eq!(ins.open(&input), Err(OpenError::Gone));
        assert_eq!(outs.open(&output), Err(OpenError::Gone));
    }

    fn an_endpoint_that_drops_first_ends_the_notes_of_its_output() {
        let endpoint = made(info("Hapto Own Notes End", "hapto-own-notes-end"));
        let (mut outs, mut writer) = outputs(1024);
        outs.open(endpoint.output()).expect("the output opens");
        let peer = Peer::new(&endpoint);
        let note = [0x4090_3C00, 0x8000_0000, 0, 0];
        writer.write(Instant::now(), 48_000.0, &[Event::new(0, note)]);
        assert_eq!(peer.heard(|heard| heard.len() >= 2), note[..2]);
        drop(endpoint);
        let heard = peer.heard(|heard| heard.len() >= 2);
        assert_eq!(heard[0], 0x4080_3C00, "a note-off: {heard:?}");
    }

    fn an_id_that_another_apps_endpoint_has_is_taken() {
        let _theirs = coremidi::OtherEndpoint::new("Hapto Own Theirs", "hapto-own-theirs");
        assert_eq!(
            VirtualEndpoint::new(info("Hapto Own Mine", "hapto-own-theirs")).err(),
            Some(EndpointError::Taken)
        );
        let _mine = made(info("Hapto Own Mine", "hapto-own-mine"));
    }

    fn another_apps_endpoint_is_found_by_its_product_instance_id() {
        let _theirs = coremidi::OtherEndpoint::new("Hapto Own Copy", "hapto-own-copy-2");
        let devices = Devices::new();
        let copies = ["hapto-own-copy".to_owned(), "hapto-own-copy-2".to_owned()];
        let found = endpoint_devices(devices.all(), &copies);
        let mut names: Vec<(&str, Direction)> = found
            .iter()
            .map(|device| (device.name(), device.direction()))
            .collect();
        names.sort_by_key(|(_, direction)| *direction == Direction::Output);
        assert_eq!(
            names,
            [
                ("Hapto Own Copy", Direction::Input),
                ("Hapto Own Copy", Direction::Output)
            ]
        );
        let none = endpoint_devices(devices.all(), &["hapto-own-copy-3".to_owned()]);
        assert!(none.is_empty(), "{none:?}");
    }

    /// The variable that has the binary run as another process, with the
    /// name and the product instance id of the endpoint that it makes,
    /// between them a tab.
    pub(crate) const OTHER_PROCESS: &str = "HAPTO_OWN_ENDPOINT_OTHER_PROCESS";

    /// Runs as another process: makes the endpoint that `endpoint` names, as
    /// [`OTHER_PROCESS`] says, prints "made" or why not, and holds it,
    /// running the main thread's run loop, until its input closes or a
    /// minute passes.
    pub(crate) fn other_process(endpoint: &std::ffi::OsStr) -> std::process::ExitCode {
        use std::io::{Read, Write};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let endpoint = endpoint.to_string_lossy();
        let (name, id) = endpoint.split_once('\t').expect("a name and an id");
        let made = VirtualEndpoint::new(info(name, id));
        match &made {
            Ok(_) => println!("made"),
            Err(why) => println!("not made: {why}"),
        }
        let _ = std::io::stdout().flush();
        let closed = Arc::new(AtomicBool::new(false));
        let closing = Arc::clone(&closed);
        std::thread::spawn(move || {
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
            closing.store(true, Ordering::Release);
        });
        let start = std::time::Instant::now();
        while !closed.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(60) {
            coremidi::run_loop(Duration::from_millis(20));
        }
        drop(made);
        std::process::ExitCode::SUCCESS
    }

    fn another_process_endpoints_id_is_taken_and_its_devices_found_at_once() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};

        let (name, id) = ("Hapto Own Other Process", "hapto-own-other-process");
        let mut other = Command::new(std::env::current_exe().expect("the test binary"))
            .env(OTHER_PROCESS, format!("{name}\t{id}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("another process");
        let output = other.stdout.take().expect("its output");
        let (said, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(output)
                .lines()
                .map_while(Result::ok)
            {
                if said.send(line).is_err() {
                    break;
                }
            }
        });
        let line = lines
            .recv_timeout(Duration::from_secs(20))
            .expect("the other process says whether it made its endpoint");
        // At once, as a second copy of the app checks as it starts, before
        // this process's run loop turns.
        let taken = VirtualEndpoint::new(info(name, id)).err();
        let found = endpoint_devices(Devices::new().all(), &[id.to_owned()]).len();
        let tags = coremidi::tags(name);
        let listed = coremidi::listed(name, id).is_some();
        println!(
            "the other process: {line}; at once, taken {taken:?}, its devices found {found}, \
             the tags of the sides named so {tags:?}, the manager lists it {listed}"
        );
        // When the manager lists it, while the run loop turns.
        let start = std::time::Instant::now();
        let listed_after = loop {
            if coremidi::listed(name, id).is_some() {
                break Some(start.elapsed());
            }
            if start.elapsed() > Duration::from_secs(5) {
                break None;
            }
            coremidi::run_loop(Duration::from_millis(10));
        };
        println!("the manager lists it after {listed_after:?}");
        drop(other.stdin.take());
        let _ = other.wait();
        assert_eq!(line, "made");
        assert_eq!(taken, Some(EndpointError::Taken));
        assert_eq!(found, 2, "its source and its destination");
    }

    fn an_endpoint_with_no_block_is_listed_with_static_blocks() {
        let declared = EndpointInfo::new("Hapto Own No Block", "hapto-own-no-block", identity());
        let _endpoint = made(declared.clone());
        let (name, id) = (&declared.name, &declared.product_instance_id);
        coremidi::pump_until("CoreMIDI's manager to list the endpoint", || {
            coremidi::listed(name, id).is_some()
        });
        let listed = coremidi::listed(name, id).expect("listed");
        assert!(listed.static_blocks, "{listed:?}");
        assert_eq!(listed.blocks, Some(Vec::new()));
    }

    fn releasing_an_endpoint_that_is_on_removes_it_from_the_managers_list() {
        println!(
            "releasing an endpoint that is on removes it from the manager's list: {}",
            coremidi::released_alone()
        );
    }

    fn each_variant_of_the_function_blocks_prints_how_it_went() {
        coremidi::try_variants();
    }

    /// Another app's source and destination with the
    /// endpoint's name, one made before the endpoint and one after it, stand
    /// in for a second copy of the app. The app's list holds the two of
    /// them and not the endpoint's own sides. Opening each listed input must
    /// read what that port sends and never what the app sends on its own
    /// endpoint, and what the app sends to each listed output must reach
    /// that port and never the endpoint's own input.
    fn a_port_named_as_the_endpoint_opens_as_itself_and_not_as_the_endpoint() {
        let name = "Hapto Own Twin";
        let before = coremidi::Twin::new(name);
        let endpoint = made(info(name, "hapto-own-twin"));
        let after = coremidi::Twin::new(name);
        coremidi::run_loop(Duration::from_millis(200));
        let listed: Vec<Device> = Devices::new()
            .all()
            .iter()
            .filter(|device| device.name() == name)
            .cloned()
            .collect();
        println!(
            "the app's list: {:?}; another app's list of the endpoint: {:?}; CoreMIDI's sources \
             by that name, in its order: {:?}; the twins' sources {} and {}",
            listed.iter().map(Device::id).collect::<Vec<_>>(),
            endpoint
                .others_devices_for_tests()
                .iter()
                .map(Device::id)
                .collect::<Vec<_>>(),
            coremidi::all_named(Direction::Input, name),
            before.source,
            after.source,
        );
        let listed_inputs: Vec<&Device> = listed
            .iter()
            .filter(|device| device.direction() == Direction::Input)
            .collect();
        let listed_outputs: Vec<&Device> = listed
            .iter()
            .filter(|device| device.direction() == Direction::Output)
            .collect();
        assert_eq!(listed_inputs.len(), 2, "the two twins' sources");
        assert_eq!(listed_outputs.len(), 2, "the two twins' destinations");
        // The listed inputs, and the endpoint's own input on its own.
        let (mut ins, mut reader) = inputs(1024);
        for device in &listed_inputs {
            ins.open(device).expect("a listed input opens");
        }
        let (mut own_ins, mut own_reader) = inputs(1024);
        own_ins
            .open(endpoint.input())
            .expect("the endpoint's input opens");
        // The app's own MIDI goes out on its endpoint.
        let (mut own_outs, mut own_writer) = outputs(1024);
        own_outs
            .open(endpoint.output())
            .expect("the endpoint's output opens");
        own_writer.write(
            Instant::now(),
            48_000.0,
            &[Event::new(0, [0x4090_3E00, 0xC800_0000, 0, 0])],
        );
        before.send(&[0x4090_3C00, 0xC800_0000]);
        after.send(&[0x4090_3D00, 0xC800_0000]);
        coremidi::run_loop(Duration::from_millis(500));
        let mut read = Vec::new();
        let mut block = EventList::with_capacity(1024);
        reader.read(Instant::now(), 512, &mut block);
        read.extend(block.as_slice().iter().map(|event| event.words[0]));
        // What the app sends to the listed outputs.
        let (mut outs, mut writer) = outputs(1024);
        for device in &listed_outputs {
            outs.open(device).expect("a listed output opens");
        }
        writer.write(
            Instant::now(),
            48_000.0,
            &[Event::new(0, [0x4090_3F00, 0xC800_0000, 0, 0])],
        );
        coremidi::run_loop(Duration::from_millis(500));
        let mut own_read = Vec::new();
        let mut block = EventList::with_capacity(1024);
        own_reader.read(Instant::now(), 512, &mut block);
        own_read.extend(block.as_slice().iter().map(|event| event.words[0]));
        let (heard_before, heard_after) = (before.heard(), after.heard());
        println!(
            "the listed inputs read {read:08X?}; the endpoint's own input read {own_read:08X?}; \
             the twins' destinations heard {heard_before:08X?} and {heard_after:08X?}"
        );
        assert!(
            !read.contains(&0x4090_3E00),
            "a listed input read what the app sent on its own endpoint: {read:08X?}"
        );
        assert!(
            read.contains(&0x4090_3C00) && read.contains(&0x4090_3D00),
            "each listed input reads its own port: {read:08X?}"
        );
        assert!(
            !own_read.contains(&0x4090_3F00),
            "what the app sent to a listed output reached its own endpoint: {own_read:08X?}"
        );
    }

    /// `MIDIReceivedEventList`, which a virtual source
    /// sends with, reads a timestamp of 0 as 0, not as now, so the source
    /// must stamp each packet. Another app reads the endpoint's source, and
    /// the app sends a reply to a Stream Configuration Request and a note.
    /// Each packet must carry a host time within a second of now.
    fn what_the_app_sends_on_its_endpoint_carries_the_hosts_time() {
        let endpoint = made(info("Hapto Own Stamps", "hapto-own-stamps"));
        let listener = coremidi::Listener::on_source_of(&endpoint);
        let peer = Peer::new(&endpoint);
        peer.send(&[0xF005_0200, 0, 0, 0]);
        let (mut outs, mut writer) = outputs(1024);
        outs.open(endpoint.output()).expect("the output opens");
        writer.write(
            Instant::now(),
            48_000.0,
            &[Event::new(0, [0x4190_4000, 0x8000_0000, 0, 0])],
        );
        coremidi::run_loop(Duration::from_millis(500));
        let now = coremidi::host_now();
        let heard = listener.heard();
        println!("host time now {now}; heard (stamp, first word): {heard:X?}");
        assert!(
            !heard.is_empty(),
            "the other app hears the reply and the note"
        );
        // The host clock ticks at most a billion times a second.
        assert!(
            heard
                .iter()
                .all(|(stamp, _)| *stamp != 0 && now.saturating_sub(*stamp) < 1_000_000_000),
            "each packet carries a host time: {heard:X?}"
        );
    }

    /// Prints whether CoreMIDI lists an endpoint's source
    /// and destination to other apps before the endpoint is on, while
    /// `made` registers its blocks and tries again, and whether they stay
    /// listed after an endpoint that was never turned on is released, as
    /// `made`'s refusals release it without disposing them.
    fn an_endpoints_sides_before_it_is_on_and_after_a_release_without_it() {
        println!("{}", coremidi::sides_before_on_and_after_release());
    }

    /// Another app sends MIDI 1.0, as most DAWs do, to the endpoint's MIDI
    /// 2.0 destination: a bank select (controllers 0 and 32), a program
    /// change, and an RPN whose data entry high and low bytes come together.
    /// Prints what the app's input reads, to compare with the crate's own
    /// upgrade of a device's MIDI 1.0, which passes controllers 0 and 32 on
    /// and joins the data entry bytes into one RPN.
    fn midi_1_sent_to_the_endpoint_reaches_the_app_as_coremidi_translates_it() {
        let endpoint = made(info("Hapto Own Midi 1", "hapto-own-midi-1"));
        let (mut ins, mut reader) = inputs(1024);
        ins.open(endpoint.input()).expect("the input opens");
        let peer = Peer::new(&endpoint);
        peer.send_midi_1(&[
            0x20B0_0001, // controller 0, bank MSB 1
            0x20B0_2002, // controller 32, bank LSB 2
            0x20C0_0500, // program 5
            0x20B0_6500, // RPN MSB 0
            0x20B0_6400, // RPN LSB 0
            0x20B0_0602, // data entry MSB 2
            0x20B0_2600, // data entry LSB 0
        ]);
        coremidi::run_loop(Duration::from_millis(500));
        let mut block = EventList::with_capacity(1024);
        reader.read(Instant::now(), 512, &mut block);
        let read: Vec<[u32; 2]> = block
            .as_slice()
            .iter()
            .map(|event| [event.words[0], event.words[1]])
            .collect();
        println!("the app's input read {read:08X?}");
    }
}

/// CoreMIDI's own API, for what another app does with the endpoint, and for
/// what CoreMIDI lists of it.
#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "CoreMIDI's C functions and Objective-C classes, which every call into is unsafe"
)]
mod coremidi {
    use std::ffi::c_void;
    use std::panic::AssertUnwindSafe;
    use std::ptr::{self, NonNull};
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};
    use std::time::Duration;

    use block2::RcBlock;
    use hapto_midi_devices::{Device, Devices, Direction, EndpointInfo, VirtualEndpoint};
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::NSObjectProtocol;
    use objc2::{AllocAnyThread, msg_send, sel};
    use objc2_core_foundation::{CFRetained, CFRunLoop, CFString, kCFRunLoopDefaultMode};
    use objc2_core_midi::{
        MIDI2DeviceInfo, MIDI2DeviceManufacturer, MIDI2DeviceRevisionLevel,
        MIDIClientCreateWithBlock, MIDIClientRef, MIDIDestinationCreateWithProtocol,
        MIDIEndpointDispose, MIDIEndpointGetEntity, MIDIEndpointRef, MIDIEventList,
        MIDIEventPacket, MIDIGetDestination, MIDIGetNumberOfDestinations, MIDIGetNumberOfSources,
        MIDIGetSource, MIDIInputPortCreateWithProtocol, MIDIObjectGetIntegerProperty,
        MIDIObjectGetStringProperty, MIDIOutputPortCreate, MIDIPortConnectSource, MIDIPortRef,
        MIDIProtocolID, MIDIReceivedEventList, MIDISendEventList, MIDISourceCreateWithProtocol,
        MIDIUMPEndpoint, MIDIUMPEndpointManager, MIDIUMPFunctionBlock,
        MIDIUMPFunctionBlockDirection as Way, MIDIUMPFunctionBlockMIDI1Info as Midi1,
        MIDIUMPFunctionBlockUIHint as Hint, MIDIUMPMutableEndpoint, MIDIUMPMutableFunctionBlock,
        kMIDINotPermitted, kMIDIPropertyDisplayName, kMIDIPropertyName, kMIDIPropertyOffline,
        kMIDIPropertyPrivate, kMIDIPropertyUniqueID,
    };
    use objc2_foundation::{NSArray, NSError, NSString};

    /// How long a test waits for CoreMIDI before it fails.
    const PATIENCE: Duration = Duration::from_secs(10);

    /// Runs the calling thread's run loop for `time`.
    pub(crate) fn run_loop(time: Duration) {
        // SAFETY: the mode is CoreFoundation's constant, which never changes.
        let mode = unsafe { kCFRunLoopDefaultMode };
        CFRunLoop::run_in_mode(mode, time.as_secs_f64(), false);
    }

    /// Runs the main thread's run loop until `done` accepts, and panics with
    /// `what` if it doesn't within ten seconds.
    pub(crate) fn pump_until(what: &str, done: impl FnMut() -> bool) {
        assert!(waited(done), "still waiting for {what}");
    }

    /// Runs the main thread's run loop until `done` accepts, for ten seconds
    /// at most, and returns whether it accepted.
    pub(crate) fn waited(mut done: impl FnMut() -> bool) -> bool {
        let start = std::time::Instant::now();
        while !done() {
            if start.elapsed() > PATIENCE {
                return false;
            }
            run_loop(Duration::from_millis(10));
        }
        true
    }

    /// The source and destination that another app sees of one of the app's
    /// own endpoints, read while it is made, so that a test can say what is
    /// left of it once it drops.
    pub(crate) struct Sides {
        name: String,
        id: String,
        /// Each side's direction, as another app's list names it, its name
        /// and its ref.
        sides: Vec<(Direction, String, MIDIEndpointRef)>,
    }

    impl Sides {
        /// Reads the sides of the endpoint that `info` declares, whose
        /// devices for other apps are `others`.
        pub(crate) fn of(info: &EndpointInfo, others: &[Device]) -> Sides {
            let sides = others
                .iter()
                .filter_map(|device| {
                    let side = named(device.direction(), device.name())?;
                    Some((device.direction(), device.name().to_owned(), side))
                })
                .collect();
            Sides {
                name: info.name.clone(),
                id: info.product_instance_id.clone(),
                sides,
            }
        }

        /// Returns whether CoreMIDI still lists a source or destination by
        /// either side's name.
        pub(crate) fn are_listed(&self) -> bool {
            self.sides
                .iter()
                .any(|(direction, name, _)| named(*direction, name).is_some())
        }

        /// Returns what is left of the endpoint after it dropped, which
        /// `dropped` says how it went: whether each side's ref is still an
        /// object of CoreMIDI's, with its unique id and whether it is
        /// offline, whether CoreMIDI lists it by its name, and whether the
        /// manager still lists the endpoint, and if so whether it is on.
        pub(crate) fn left(&self, dropped: &str) -> String {
            let mut said = vec![dropped.to_owned()];
            for (direction, name, side) in &self.sides {
                let what = match direction {
                    Direction::Input => "its source",
                    Direction::Output => "its destination",
                };
                let listed = if named(*direction, name).is_some() {
                    "listed"
                } else {
                    "not listed"
                };
                // SAFETY: CoreMIDI defines both keys, which never change.
                let (unique, offline) = unsafe { (kMIDIPropertyUniqueID, kMIDIPropertyOffline) };
                let state = match (integer(*side, unique), integer(*side, offline)) {
                    (Ok(id), offline) => {
                        format!("still an object, unique id {id}, offline {offline:?}")
                    }
                    (Err(status), _) => format!("gone, status {status}"),
                };
                said.push(format!("{what} {side}, {name}, {listed} by name, {state}"));
            }
            let manager = match manager_says_on(&self.name, &self.id) {
                None => "the manager doesn't list it".to_owned(),
                Some(Some(on)) => format!("the manager still lists it, on {on}"),
                Some(None) => "the manager still lists it, with no isEnabled".to_owned(),
            };
            said.push(manager);
            said.join("; ")
        }
    }

    /// Returns the integer property `key` of `object`, or CoreMIDI's status
    /// if it has none, as for an object that has gone.
    fn integer(object: MIDIEndpointRef, key: &CFString) -> Result<i32, i32> {
        let mut value = 0;
        // SAFETY: the key is CoreMIDI's, and `value` is a place for the
        // result, which lives through the call.
        let status =
            unsafe { MIDIObjectGetIntegerProperty(object, key, NonNull::from(&mut value)) };
        if status == 0 { Ok(value) } else { Err(status) }
    }

    /// Returns the source, for [`Direction::Input`], or the destination
    /// named `name`, if CoreMIDI lists one.
    pub(crate) fn named(direction: Direction, name: &str) -> Option<MIDIEndpointRef> {
        let is_named = |endpoint: &MIDIEndpointRef| {
            *endpoint != 0 && names(*endpoint).iter().any(|named| named == name)
        };
        match direction {
            Direction::Input => {
                // SAFETY: the call takes nothing.
                let count = unsafe { MIDIGetNumberOfSources() };
                (0..count)
                    // SAFETY: the call takes an index, and one whose source
                    // went since the count returns 0.
                    .map(|index| unsafe { MIDIGetSource(index) })
                    .find(is_named)
            }
            Direction::Output => {
                // SAFETY: the call takes nothing.
                let count = unsafe { MIDIGetNumberOfDestinations() };
                (0..count)
                    // SAFETY: as for a source.
                    .map(|index| unsafe { MIDIGetDestination(index) })
                    .find(is_named)
            }
        }
    }

    /// Returns the display name and the name of `endpoint`, as far as
    /// CoreMIDI has them.
    fn names(endpoint: MIDIEndpointRef) -> Vec<String> {
        // SAFETY: CoreMIDI defines both keys, which never change.
        let keys = unsafe { [kMIDIPropertyDisplayName, kMIDIPropertyName] };
        keys.into_iter()
            .filter_map(|key| {
                let mut value: *const CFString = ptr::null();
                // SAFETY: the key is CoreMIDI's, and `value` is a place for
                // the result, which lives through the call.
                let status = unsafe {
                    MIDIObjectGetStringProperty(endpoint, key, NonNull::from(&mut value))
                };
                let value = NonNull::new(value.cast_mut()).filter(|_| status == 0)?;
                // SAFETY: CoreMIDI returns a string that the caller owns,
                // which `CFRetained` releases when it drops.
                Some(unsafe { CFRetained::from_raw(value) }.to_string())
            })
            .collect()
    }

    /// Returns the test's own CoreMIDI client, made once the crate's own
    /// exists, so CoreMIDI's notifications keep going to the crate's thread.
    fn client() -> MIDIClientRef {
        static CLIENT: OnceLock<MIDIClientRef> = OnceLock::new();
        *CLIENT.get_or_init(|| {
            drop(Devices::new());
            let mut client: MIDIClientRef = 0;
            // SAFETY: the name lives through the call, no block is given,
            // and `client` is a place for the result.
            let status = unsafe {
                MIDIClientCreateWithBlock(
                    &CFString::from_str("Hapto endpoint tests"),
                    NonNull::from(&mut client),
                    ptr::null_mut(),
                )
            };
            assert_eq!(status, 0, "a CoreMIDI client");
            client
        })
    }

    /// The block that CoreMIDI calls with what a port reads.
    type Receive = RcBlock<dyn Fn(NonNull<MIDIEventList>, *mut c_void)>;

    /// Another app on the endpoint: a port of the test's client that reads
    /// its source as MIDI 2.0, and one that sends to its destination.
    pub(crate) struct Peer {
        sending: MIDIPortRef,
        destination: MIDIEndpointRef,
        heard: Arc<Mutex<Vec<u32>>>,
        /// The block that the reading port calls. The port stays connected
        /// to the source for the life of the process.
        _receive: Receive,
    }

    impl Peer {
        /// Connects to `endpoint`'s source and destination, which it finds
        /// by the names that another app's list gives them.
        pub(crate) fn new(endpoint: &VirtualEndpoint) -> Peer {
            let others = endpoint.others_devices_for_tests();
            let side = |direction| {
                let device = others
                    .iter()
                    .find(|device| device.direction() == direction)
                    .expect("another app's list holds the endpoint");
                named(direction, device.name()).expect("CoreMIDI lists the endpoint")
            };
            let (source, destination) = (side(Direction::Input), side(Direction::Output));
            let heard = Arc::<Mutex<Vec<u32>>>::default();
            let hearing = Arc::clone(&heard);
            let receive: Receive =
                RcBlock::new(move |list: NonNull<MIDIEventList>, _: *mut c_void| {
                    let mut heard = hearing.lock().unwrap_or_else(PoisonError::into_inner);
                    // SAFETY: CoreMIDI hands the block a whole list that lives
                    // through the call.
                    unsafe { for_each_packet(list, |words| heard.extend_from_slice(words)) };
                });
            let mut reading: MIDIPortRef = 0;
            // SAFETY: the name and the block live through the call, CoreMIDI
            // keeps its own copy of the block, and `reading` is a place for
            // the result.
            let status = unsafe {
                MIDIInputPortCreateWithProtocol(
                    client(),
                    &CFString::from_str("in"),
                    MIDIProtocolID::Protocol_2_0,
                    NonNull::from(&mut reading),
                    RcBlock::as_ptr(&receive),
                )
            };
            assert_eq!(status, 0, "a port reads");
            // SAFETY: the port is the test's own, and no context is given.
            let status = unsafe { MIDIPortConnectSource(reading, source, ptr::null_mut()) };
            assert_eq!(status, 0, "the port reads the endpoint's source");
            let mut sending: MIDIPortRef = 0;
            // SAFETY: the name lives through the call, and `sending` is a
            // place for the result.
            let status = unsafe {
                MIDIOutputPortCreate(
                    client(),
                    &CFString::from_str("out"),
                    NonNull::from(&mut sending),
                )
            };
            assert_eq!(status, 0, "a port sends");
            Peer {
                sending,
                destination,
                heard,
                _receive: receive,
            }
        }

        /// Sends `words`, whole MIDI 2.0 messages, now, in one packet.
        pub(crate) fn send(&self, words: &[u32]) {
            self.send_in(MIDIProtocolID::Protocol_2_0, words);
        }

        /// Sends `words`, whole MIDI 1.0 packets, now, in
        /// one packet of a MIDI 1.0 list, as a DAW that speaks MIDI 1.0 does.
        pub(crate) fn send_midi_1(&self, words: &[u32]) {
            self.send_in(MIDIProtocolID::Protocol_1_0, words);
        }

        /// Sends `words` now, in one packet of a list of `protocol`.
        fn send_in(&self, protocol: MIDIProtocolID, words: &[u32]) {
            // The list's protocol and its one packet, whose stamp of two
            // words is 0, which is now, and its count of words.
            let mut list = vec![
                protocol.0.cast_unsigned(),
                1,
                0,
                0,
                u32::try_from(words.len()).expect("a short packet"),
            ];
            list.extend_from_slice(words);
            // SAFETY: the list is whole, laid out as CoreMIDI's packed list
            // of four-byte words, and lives through the call, which reads it
            // and keeps no pointer to it.
            let status = unsafe {
                MIDISendEventList(
                    self.sending,
                    self.destination,
                    NonNull::from(&mut list[0]).cast(),
                )
            };
            assert_eq!(status, 0, "CoreMIDI sends it");
        }

        /// Returns the words heard since the last call, once `done` accepts
        /// them.
        pub(crate) fn heard(&self, done: impl Fn(&[u32]) -> bool) -> Vec<u32> {
            let mut words = Vec::new();
            pump_until("the other app to hear it", || {
                words.extend(self.taken());
                done(&words)
            });
            words
        }

        /// Returns the words heard since the last call.
        pub(crate) fn taken(&self) -> Vec<u32> {
            std::mem::take(&mut *self.heard.lock().unwrap_or_else(PoisonError::into_inner))
        }
    }

    /// A virtual source and destination of the test's
    /// client, which stand in for another app's ports with a given name.
    pub(crate) struct Twin {
        pub(crate) source: MIDIEndpointRef,
        heard: Arc<Mutex<Vec<u32>>>,
        _receive: Receive,
    }

    impl Twin {
        /// Makes a MIDI 2.0 source and destination named `name`.
        pub(crate) fn new(name: &str) -> Twin {
            let heard = Arc::<Mutex<Vec<u32>>>::default();
            let hearing = Arc::clone(&heard);
            let receive: Receive =
                RcBlock::new(move |list: NonNull<MIDIEventList>, _: *mut c_void| {
                    let mut heard = hearing.lock().unwrap_or_else(PoisonError::into_inner);
                    // SAFETY: CoreMIDI hands the block a whole list that lives
                    // through the call.
                    unsafe { for_each_packet(list, |words| heard.extend_from_slice(words)) };
                });
            let mut source: MIDIEndpointRef = 0;
            // SAFETY: the name lives through the call, and `source` is a
            // place for the result.
            let status = unsafe {
                MIDISourceCreateWithProtocol(
                    client(),
                    &CFString::from_str(name),
                    MIDIProtocolID::Protocol_2_0,
                    NonNull::from(&mut source),
                )
            };
            assert_eq!(status, 0, "a twin source");
            let mut destination: MIDIEndpointRef = 0;
            // SAFETY: the name and the block live through the call, CoreMIDI
            // keeps its own copy of the block, and `destination` is a place
            // for the result.
            let status = unsafe {
                MIDIDestinationCreateWithProtocol(
                    client(),
                    &CFString::from_str(name),
                    MIDIProtocolID::Protocol_2_0,
                    NonNull::from(&mut destination),
                    RcBlock::as_ptr(&receive),
                )
            };
            assert_eq!(status, 0, "a twin destination");
            Twin {
                source,
                heard,
                _receive: receive,
            }
        }

        /// Sends `words`, whole MIDI 2.0 messages, on the source now.
        pub(crate) fn send(&self, words: &[u32]) {
            let mut list = vec![
                MIDIProtocolID::Protocol_2_0.0.cast_unsigned(),
                1,
                0,
                0,
                u32::try_from(words.len()).expect("a short packet"),
            ];
            list.extend_from_slice(words);
            // SAFETY: the list is whole and lives through the call, and the
            // source is the test client's own virtual source.
            let status =
                unsafe { MIDIReceivedEventList(self.source, NonNull::from(&mut list[0]).cast()) };
            assert_eq!(status, 0, "the twin sends");
        }

        /// Returns the first word of each message that the destination
        /// heard, assuming two-word messages.
        pub(crate) fn heard(&self) -> Vec<u32> {
            let heard = self.heard.lock().unwrap_or_else(PoisonError::into_inner);
            heard.chunks(2).map(|message| message[0]).collect()
        }
    }

    /// One source or destination as [`all_named`]
    /// returns it: its ref, whether it has an entity, and its private and
    /// offline properties, or CoreMIDI's status for each that it lacks.
    #[derive(Debug)]
    #[allow(dead_code, reason = "read through Debug")]
    pub(crate) struct Side {
        side: MIDIEndpointRef,
        entity: bool,
        private: Result<i32, i32>,
        offline: Result<i32, i32>,
    }

    /// Returns every source, for [`Direction::Input`],
    /// or destination named `name`, in CoreMIDI's order, private ones
    /// included.
    pub(crate) fn all_named(direction: Direction, name: &str) -> Vec<Side> {
        // SAFETY: the calls take nothing or an index.
        let all: Vec<MIDIEndpointRef> = unsafe {
            match direction {
                Direction::Input => (0..MIDIGetNumberOfSources())
                    .map(|index| MIDIGetSource(index))
                    .collect(),
                Direction::Output => (0..MIDIGetNumberOfDestinations())
                    .map(|index| MIDIGetDestination(index))
                    .collect(),
            }
        };
        all.into_iter()
            .filter(|endpoint| *endpoint != 0 && names(*endpoint).iter().any(|n| n == name))
            .map(|endpoint| {
                let mut entity = 0;
                // SAFETY: `entity` is a place for the result.
                let status = unsafe { MIDIEndpointGetEntity(endpoint, &raw mut entity) };
                // SAFETY: CoreMIDI defines both keys, which never change.
                let (private, offline) = unsafe { (kMIDIPropertyPrivate, kMIDIPropertyOffline) };
                Side {
                    side: endpoint,
                    entity: status == 0 && entity != 0,
                    private: integer(endpoint, private),
                    offline: integer(endpoint, offline),
                }
            })
            .collect()
    }

    /// Makes an endpoint with the library's two blocks,
    /// and returns a line that says, before its blocks are registered and
    /// before it is on, what its source and destination refs are and
    /// whether CoreMIDI lists them by name, and, after it is released inside
    /// a pool without being turned on and two seconds of the run loop,
    /// whether they are still listed and still CoreMIDI's objects.
    pub(crate) fn sides_before_on_and_after_release() -> String {
        let (name, id) = ("Hapto Own Never On", "hapto-own-never-on");
        let receive = ignore();
        let mut said = Vec::new();
        let sides = autoreleasepool(|_| {
            let endpoint = mutable_endpoint(name, id, MIDIProtocolID::Protocol_2_0, &receive)?;
            // SAFETY: the endpoint is whole, made on this thread.
            let sides = unsafe { (endpoint.MIDISource(), endpoint.MIDIDestination()) };
            run_loop(Duration::from_millis(200));
            said.push(format!(
                "made, not on: source {} listed {:?}, destination {} listed {:?}",
                sides.0,
                all_named(Direction::Input, name),
                sides.1,
                all_named(Direction::Output, name)
            ));
            drop(endpoint);
            Some(sides)
        });
        let Some((source, destination)) = sides else {
            return "the endpoint's initializer returned nil".to_owned();
        };
        run_loop(Duration::from_secs(2));
        // SAFETY: CoreMIDI defines the key, which never changes.
        let unique = unsafe { kMIDIPropertyUniqueID };
        said.push(format!(
            "released without being on: sources by that name {:?}, destinations by that name \
             {:?}, source still an object {:?}, destination still an object {:?}",
            all_named(Direction::Input, name),
            all_named(Direction::Output, name),
            integer(source, unique),
            integer(destination, unique)
        ));
        said.join("; ")
    }

    // Declared here, as the backend declares it.
    unsafe extern "C" {
        fn mach_absolute_time() -> u64;
    }

    /// Returns the host clock now, in the units of
    /// CoreMIDI's timestamps.
    pub(crate) fn host_now() -> u64 {
        // SAFETY: the call takes nothing and only reads the clock.
        unsafe { mach_absolute_time() }
    }

    /// A port of the test's client that reads an
    /// endpoint's source and keeps each packet's stamp and first word.
    pub(crate) struct Listener {
        heard: Arc<Mutex<Vec<(u64, u32)>>>,
        _receive: Receive,
    }

    impl Listener {
        /// Connects to the source of `endpoint`, as another app finds it.
        pub(crate) fn on_source_of(endpoint: &VirtualEndpoint) -> Listener {
            let others = endpoint.others_devices_for_tests();
            let device = others
                .iter()
                .find(|device| device.direction() == Direction::Input)
                .expect("another app's list holds the endpoint's source");
            let source = named(Direction::Input, device.name()).expect("CoreMIDI lists it");
            let heard = Arc::<Mutex<Vec<(u64, u32)>>>::default();
            let hearing = Arc::clone(&heard);
            let receive: Receive =
                RcBlock::new(move |list: NonNull<MIDIEventList>, _: *mut c_void| {
                    let mut heard = hearing.lock().unwrap_or_else(PoisonError::into_inner);
                    let list = list.as_ptr();
                    // SAFETY: CoreMIDI hands the block a whole list that lives
                    // through the call, read as `for_each_packet` reads it.
                    unsafe {
                        let count = (&raw const (*list).numPackets).read_unaligned();
                        let mut packet = (&raw const (*list).packet).cast::<MIDIEventPacket>();
                        for _ in 0..count {
                            let stamp = (&raw const (*packet).timeStamp).read_unaligned();
                            let length = (&raw const (*packet).wordCount).read_unaligned() as usize;
                            let words = (&raw const (*packet).words).cast::<u32>();
                            if length > 0 {
                                heard.push((stamp, words.read()));
                            }
                            packet = words.add(length).cast();
                        }
                    }
                });
            let mut reading: MIDIPortRef = 0;
            // SAFETY: as in `Peer::new`.
            let status = unsafe {
                MIDIInputPortCreateWithProtocol(
                    client(),
                    &CFString::from_str("stamps"),
                    MIDIProtocolID::Protocol_2_0,
                    NonNull::from(&mut reading),
                    RcBlock::as_ptr(&receive),
                )
            };
            assert_eq!(status, 0, "a port reads");
            // SAFETY: the port is the test's own, and no context is given.
            let status = unsafe { MIDIPortConnectSource(reading, source, ptr::null_mut()) };
            assert_eq!(status, 0, "the port reads the endpoint's source");
            Listener {
                heard,
                _receive: receive,
            }
        }

        /// Returns each packet's stamp and first word, heard so far.
        pub(crate) fn heard(&self) -> Vec<(u64, u32)> {
            self.heard
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    /// Calls `each` with the words of every packet in `list`.
    ///
    /// # Safety
    ///
    /// `list` points at a whole event list that lives through the call.
    unsafe fn for_each_packet(list: NonNull<MIDIEventList>, mut each: impl FnMut(&[u32])) {
        let list = list.as_ptr();
        // SAFETY: the caller's list holds `numPackets` packets, one after
        // another, each with its count of words, so every read stays inside
        // it. A packet is packed to four bytes, so its count is read
        // unaligned, and its words are four bytes aligned.
        unsafe {
            let count = (&raw const (*list).numPackets).read_unaligned();
            let mut packet = (&raw const (*list).packet).cast::<MIDIEventPacket>();
            for _ in 0..count {
                let length = (&raw const (*packet).wordCount).read_unaligned() as usize;
                let words = (&raw const (*packet).words).cast::<u32>();
                each(std::slice::from_raw_parts(words, length));
                packet = words.add(length).cast();
            }
        }
    }

    /// What CoreMIDI's UMP endpoint manager, which a DAW on macOS reads,
    /// holds for one endpoint. Each object that the manager may give as nil
    /// is `None` then.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct Listed {
        pub(crate) name: Option<String>,
        pub(crate) product_instance_id: Option<String>,
        pub(crate) device: Option<DeviceInfo>,
        /// The protocol's number, 2 for MIDI 2.0.
        pub(crate) protocol: i32,
        pub(crate) static_blocks: bool,
        pub(crate) blocks: Option<Vec<Block>>,
    }

    /// The identity of an endpoint's device, as the manager lists it.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct DeviceInfo {
        pub(crate) manufacturer: [u8; 3],
        pub(crate) family: u16,
        pub(crate) model: u16,
        pub(crate) revision: [u8; 4],
    }

    /// One function block as the manager lists it.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct Block {
        /// CoreMIDI's id for the block, which it numbers from 1, where the
        /// UMP specification and the app's replies number blocks from 0.
        pub(crate) id: u8,
        pub(crate) name: Option<String>,
        /// CoreMIDI's number for the direction: 1 for input, 2 for output and
        /// 3 for both.
        pub(crate) direction: u8,
        pub(crate) first_group: u8,
        pub(crate) groups: u8,
        pub(crate) enabled: bool,
    }

    /// Returns what the manager lists for the endpoint named `name` whose
    /// product instance id is `id`, if it lists one.
    ///
    /// It reads inside a pool, so that nothing that it reads stays
    /// autoreleased on the main thread, which has no pool of its own, and
    /// keeps the endpoint alive.
    pub(crate) fn listed(name: &str, id: &str) -> Option<Listed> {
        autoreleasepool(|_| find_listed(name, id).map(|endpoint| read(&endpoint)))
    }

    /// Returns the manager's endpoint named `name` whose product instance id
    /// is `id`, if it lists one.
    fn find_listed(name: &str, id: &str) -> Option<Retained<MIDIUMPEndpoint>> {
        // SAFETY: the manager is CoreMIDI's singleton.
        let manager = unsafe { MIDIUMPEndpointManager::sharedInstance() };
        // SAFETY: the getter takes nothing and returns a copy of the list, or
        // nil, which objc2's binding, which says it never does, would panic
        // on.
        let endpoints: Option<Retained<NSArray<MIDIUMPEndpoint>>> =
            unsafe { msg_send![&*manager, UMPEndpoints] };
        endpoints?.to_vec().into_iter().find(|endpoint| {
            // SAFETY: each getter takes nothing and returns a string or nil.
            let (named, identified): (Option<Retained<NSString>>, Option<Retained<NSString>>) =
                unsafe { (msg_send![&**endpoint, name], msg_send![&**endpoint, productInstanceID]) };
            string(named).as_deref() == Some(name) && string(identified).as_deref() == Some(id)
        })
    }

    /// Returns `None` if the manager doesn't list the endpoint named `name`
    /// whose product instance id is `id`, and otherwise whether it is on, if
    /// the manager's object says.
    fn manager_says_on(name: &str, id: &str) -> Option<Option<bool>> {
        autoreleasepool(|_| {
            let endpoint = find_listed(name, id)?;
            if !endpoint.respondsToSelector(sel!(isEnabled)) {
                return Some(None);
            }
            // SAFETY: the object answers `isEnabled`, which takes nothing and
            // returns a boolean.
            let on: bool = unsafe { msg_send![&*endpoint, isEnabled] };
            Some(Some(on))
        })
    }

    /// Returns the string that a getter returned, or `None` for nil.
    fn string(string: Option<Retained<NSString>>) -> Option<String> {
        string.map(|string| string.to_string())
    }

    /// Returns what the manager lists of `endpoint`.
    fn read(endpoint: &MIDIUMPEndpoint) -> Listed {
        // SAFETY: each getter takes nothing, and reads a property of an
        // endpoint or a block that the manager's list holds while this reads
        // it. Each that returns an object is read as optional, because
        // objc2's bindings say that none returns nil and would panic if one
        // did.
        unsafe {
            let name: Option<Retained<NSString>> = msg_send![endpoint, name];
            let id: Option<Retained<NSString>> = msg_send![endpoint, productInstanceID];
            let device: Option<Retained<MIDI2DeviceInfo>> = msg_send![endpoint, deviceInfo];
            let blocks: Option<Retained<NSArray<MIDIUMPFunctionBlock>>> =
                msg_send![endpoint, functionBlocks];
            Listed {
                name: string(name),
                product_instance_id: string(id),
                device: device.map(|device| DeviceInfo {
                    manufacturer: device.manufacturerID().sysExIDByte,
                    family: device.family(),
                    model: device.modelNumber(),
                    revision: device.revisionLevel().revisionLevel,
                }),
                protocol: endpoint.MIDIProtocol().0,
                static_blocks: endpoint.hasStaticFunctionBlocks(),
                blocks: blocks.map(|blocks| {
                    blocks
                        .to_vec()
                        .iter()
                        .map(|block| {
                            let name: Option<Retained<NSString>> = msg_send![&**block, name];
                            Block {
                                id: block.functionBlockID(),
                                name: string(name),
                                direction: u8::try_from(block.direction().0).unwrap_or(u8::MAX),
                                first_group: block.firstGroup(),
                                groups: block.totalGroupsSpanned(),
                                enabled: block.isEnabled(),
                            }
                        })
                        .collect()
                }),
            }
        }
    }

    /// Returns the device information that the variants' endpoints
    /// declare, which the tests' endpoints declare too.
    fn device() -> Retained<MIDI2DeviceInfo> {
        // SAFETY: the fields are within their widths.
        unsafe {
            MIDI2DeviceInfo::initWithManufacturerID_family_modelNumber_revisionLevel(
                MIDI2DeviceInfo::alloc(),
                MIDI2DeviceManufacturer {
                    sysExIDByte: [0x7D, 0, 0],
                },
                0x48,
                2,
                MIDI2DeviceRevisionLevel {
                    revisionLevel: [0, 1, 2, 3],
                },
            )
        }
    }

    /// Returns a mutable endpoint named `name`, whose product instance id is
    /// `id`, that declares `protocol` and calls `receive` with what reaches
    /// it, or `None` if its initializer returns nil.
    fn mutable_endpoint(
        name: &str,
        id: &str,
        protocol: MIDIProtocolID,
        receive: &Receive,
    ) -> Option<Retained<MIDIUMPMutableEndpoint>> {
        // SAFETY: the strings and the device's information live through the
        // call, and CoreMIDI keeps its own copy of the block.
        unsafe {
            MIDIUMPMutableEndpoint::initWithName_deviceInfo_productInstanceID_MIDIProtocol_destinationCallback(
                MIDIUMPMutableEndpoint::alloc(),
                &NSString::from_str(name),
                &device(),
                &NSString::from_str(id),
                protocol,
                RcBlock::as_ptr(receive),
            )
        }
    }

    /// Returns the product instance id that each source, then each
    /// destination, named `name` is tagged with, as an app's own endpoint
    /// made with hapto tags its sides, or `None` for one that isn't.
    pub(crate) fn tags(name: &str) -> Vec<Option<String>> {
        let key = CFString::from_str("dev.hapto.productInstanceID");
        [Direction::Input, Direction::Output]
            .into_iter()
            .flat_map(|direction| all_of(direction, name))
            .map(|side| {
                let mut value: *const CFString = ptr::null();
                // SAFETY: the key lives through the call, and `value` is a
                // place for the result.
                let status =
                    unsafe { MIDIObjectGetStringProperty(side, &key, NonNull::from(&mut value)) };
                let value = NonNull::new(value.cast_mut()).filter(|_| status == 0)?;
                // SAFETY: CoreMIDI returns a string that the caller owns.
                Some(unsafe { CFRetained::from_raw(value) }.to_string())
            })
            .collect()
    }

    /// Returns every source, for [`Direction::Input`], or destination named
    /// `name`, in CoreMIDI's order.
    fn all_of(direction: Direction, name: &str) -> Vec<MIDIEndpointRef> {
        // SAFETY: the calls take nothing or an index.
        let all: Vec<MIDIEndpointRef> = unsafe {
            match direction {
                Direction::Input => (0..MIDIGetNumberOfSources())
                    .map(|index| MIDIGetSource(index))
                    .collect(),
                Direction::Output => (0..MIDIGetNumberOfDestinations())
                    .map(|index| MIDIGetDestination(index))
                    .collect(),
            }
        };
        all.into_iter()
            .filter(|side| *side != 0 && names(*side).iter().any(|named| named == name))
            .collect()
    }

    /// Another app's UMP endpoint, with no block, on and listed by CoreMIDI's
    /// manager, which turns it off and disposes its sides when it drops.
    pub(crate) struct OtherEndpoint {
        endpoint: Retained<MIDIUMPMutableEndpoint>,
        _receive: Receive,
    }

    impl OtherEndpoint {
        /// Makes the endpoint named `name` whose product instance id is
        /// `id`, turns it on, and waits for the manager to list it.
        pub(crate) fn new(name: &str, id: &str) -> OtherEndpoint {
            let receive = ignore();
            let endpoint = mutable_endpoint(name, id, MIDIProtocolID::Protocol_2_0, &receive)
                .expect("another app's endpoint");
            turn_on(&endpoint).expect("another app's endpoint turns on");
            pump_until("CoreMIDI's manager to list another app's endpoint", || {
                listed(name, id).is_some()
            });
            OtherEndpoint {
                endpoint,
                _receive: receive,
            }
        }
    }

    impl Drop for OtherEndpoint {
        fn drop(&mut self) {
            autoreleasepool(|_| {
                // SAFETY: the endpoint is whole, made on this thread, and its
                // sides are its own.
                unsafe {
                    let _ = self.endpoint.setEnabled_error(false);
                    MIDIEndpointDispose(self.endpoint.MIDISource());
                    MIDIEndpointDispose(self.endpoint.MIDIDestination());
                }
            });
        }
    }

    /// Turns `endpoint` on, and returns what the last try returned. CoreMIDI
    /// sometimes refuses the call with `kMIDINotPermitted`, as on macOS 15 just
    /// after another endpoint dropped. After that refusal alone, this tries
    /// again while the run loop runs, for ten seconds at most.
    fn turn_on(endpoint: &MIDIUMPMutableEndpoint) -> Result<(), Retained<NSError>> {
        let start = std::time::Instant::now();
        let mut tries = 0;
        let mut result = Ok(());
        waited(|| {
            tries += 1;
            // SAFETY: the endpoint is whole, made on this thread.
            result = autoreleasepool(|_| unsafe { endpoint.setEnabled_error(true) });
            !matches!(&result, Err(error) if error.code() == kMIDINotPermitted as isize)
        });
        if tries > 1 {
            // The library tries again for two seconds, so a longer time here
            // is one that it would give up in.
            let took = start.elapsed();
            println!("CoreMIDI refused to turn an endpoint on at first: {tries} tries in {took:?}");
        }
        result
    }

    /// Returns a block that does nothing with what reaches an endpoint.
    fn ignore() -> Receive {
        RcBlock::new(|_: NonNull<MIDIEventList>, _: *mut c_void| {})
    }

    /// Makes an endpoint with no block, turns it on, waits for the manager to
    /// list it, releases it without turning it off, and returns whether the
    /// manager then stops listing it within five seconds. Returns `false` if
    /// it was never made or listed.
    pub(crate) fn released_alone() -> bool {
        let (name, id) = ("Hapto Own Released", "hapto-own-released");
        let receive = ignore();
        let Some(endpoint) = mutable_endpoint(name, id, MIDIProtocolID::Protocol_2_0, &receive)
        else {
            return false;
        };
        if turn_on(&endpoint).is_err() {
            return false;
        }
        let comes_to = |shown: bool| {
            let start = std::time::Instant::now();
            while listed(name, id).is_some() != shown {
                if start.elapsed() > Duration::from_secs(5) {
                    return false;
                }
                run_loop(Duration::from_millis(10));
            }
            true
        };
        if !comes_to(true) {
            return false;
        }
        autoreleasepool(|_| drop(endpoint));
        comes_to(false)
    }

    /// One function block that a variant registers, as CoreMIDI's
    /// initializer takes it.
    #[derive(Clone, Copy)]
    struct Shape {
        name: &'static str,
        direction: Way,
        /// The first group, counted from 0.
        first_group: u8,
        groups: u8,
        sysex8_streams: u8,
        midi1: Midi1,
        hint: Hint,
        enabled: bool,
    }

    /// Returns a block named `name` in `direction`, on `groups` groups from
    /// `first_group`, counted from 0, with the hint that says what the
    /// direction says, no SysEx8 stream, no MIDI 1.0, and on, as the library
    /// makes a block.
    fn shape(name: &'static str, direction: Way, first_group: u8, groups: u8) -> Shape {
        let hint = if direction == Way::Input {
            Hint::Receiver
        } else if direction == Way::Output {
            Hint::Sender
        } else {
            Hint::SenderReceiver
        };
        Shape {
            name,
            direction,
            first_group,
            groups,
            sysex8_streams: 0,
            midi1: Midi1::NotMIDI1,
            hint,
            enabled: true,
        }
    }

    /// How a variant registers its blocks.
    #[derive(Clone, Copy)]
    enum Registration {
        /// Once before the endpoint is on, static if `fixed`, as the library
        /// registers them when `fixed`.
        Before { fixed: bool },
        /// Once before the endpoint is on, static, after the run loop ran for
        /// half a second.
        AfterAWait,
        /// Twice before the endpoint is on, static.
        Twice,
        /// Through the setter of the endpoint's `mutableFunctionBlocks`,
        /// before it is on.
        Property,
        /// Once after the endpoint is on, static if `fixed`.
        After { fixed: bool },
    }

    /// One way to make an endpoint with function blocks.
    struct Variant {
        what: &'static str,
        protocol: MIDIProtocolID,
        blocks: Vec<Shape>,
        registration: Registration,
    }

    /// Returns a variant of a MIDI 2.0 endpoint.
    fn variant(what: &'static str, blocks: Vec<Shape>, registration: Registration) -> Variant {
        Variant {
            what,
            protocol: MIDIProtocolID::Protocol_2_0,
            blocks,
            registration,
        }
    }

    /// Returns the variants to try, the library's own first.
    fn variants() -> Vec<Variant> {
        [shapes(), registrations(), fields()]
            .into_iter()
            .flatten()
            .collect()
    }

    /// The block that the library makes for the MIDI probe: both ways on
    /// group 0.
    fn synth() -> Shape {
        shape("Synth", Way::Bidirectional, 0, 1)
    }

    /// The two blocks that the library's tests register: both ways on group
    /// 0, and out on group 2.
    fn ours() -> Vec<Shape> {
        vec![synth(), shape("Arpeggiator", Way::Output, 2, 1)]
    }

    /// Returns the variants of which blocks, on which groups, registered as
    /// static, as the library registers them.
    fn shapes() -> Vec<Variant> {
        let fixed = Registration::Before { fixed: true };
        let mut on_midi_1 = variant(
            "one block both ways on group 0, on a MIDI 1.0 endpoint",
            vec![synth()],
            fixed,
        );
        on_midi_1.protocol = MIDIProtocolID::Protocol_1_0;
        vec![
            variant(
                "the library's two blocks, both ways on group 0 and out on group 2, static",
                ours(),
                fixed,
            ),
            variant(
                "one block both ways on group 0, static, as the MIDI probe's",
                vec![synth()],
                fixed,
            ),
            variant(
                "one block out on group 0",
                vec![shape("Out", Way::Output, 0, 1)],
                fixed,
            ),
            variant(
                "one block in on group 0",
                vec![shape("In", Way::Input, 0, 1)],
                fixed,
            ),
            variant(
                "two blocks both ways on groups 0 and 1",
                vec![synth(), shape("Synth 2", Way::Bidirectional, 1, 1)],
                fixed,
            ),
            variant(
                "one block both ways on all 16 groups",
                vec![shape("Synth", Way::Bidirectional, 0, 16)],
                fixed,
            ),
            variant(
                "one block both ways on group 2",
                vec![shape("Synth", Way::Bidirectional, 2, 1)],
                fixed,
            ),
            variant(
                "no block, an empty list registered as static",
                Vec::new(),
                fixed,
            ),
            on_midi_1,
        ]
    }

    /// Returns the variants of how the library's two blocks are registered.
    fn registrations() -> Vec<Variant> {
        vec![
            variant(
                "the library's two blocks, not static",
                ours(),
                Registration::Before { fixed: false },
            ),
            variant(
                "the library's two blocks, static, after the run loop ran for half a second",
                ours(),
                Registration::AfterAWait,
            ),
            variant(
                "the library's two blocks, static, registered twice",
                ours(),
                Registration::Twice,
            ),
            variant(
                "the library's two blocks, set through mutableFunctionBlocks",
                ours(),
                Registration::Property,
            ),
            variant(
                "the library's two blocks, static, registered once the endpoint is on",
                ours(),
                Registration::After { fixed: true },
            ),
            variant(
                "the library's two blocks, not static, registered once the endpoint is on",
                ours(),
                Registration::After { fixed: false },
            ),
        ]
    }

    /// Returns the variants of one block, both ways on group 0, with one
    /// field changed from what the library gives it.
    fn fields() -> Vec<Variant> {
        let changed = |what, change: fn(&mut Shape), fixed| {
            let mut block = synth();
            change(&mut block);
            variant(what, vec![block], Registration::Before { fixed })
        };
        vec![
            changed(
                "one block with MIDI 1.0 at unrestricted bandwidth",
                |block| block.midi1 = Midi1::UnrestrictedBandwidth,
                true,
            ),
            changed(
                "one block with MIDI 1.0 at restricted bandwidth",
                |block| block.midi1 = Midi1::RestrictedBandwidth,
                true,
            ),
            changed(
                "one block whose UI hint is unknown",
                |block| block.hint = Hint::Unknown,
                true,
            ),
            changed(
                "one block with one SysEx8 stream",
                |block| block.sysex8_streams = 1,
                true,
            ),
            changed(
                "one block that is off, static",
                |block| block.enabled = false,
                true,
            ),
            changed(
                "one block that is off, not static",
                |block| block.enabled = false,
                false,
            ),
            changed("one block named S", |block| block.name = "S", true),
        ]
    }

    /// Prints a line for each variant, as it goes, so a crash still shows
    /// the lines before it. A variant that panics gets a line that says so,
    /// after the panic's message, and the next one runs.
    pub(crate) fn try_variants() {
        println!("variants of the function blocks, each on the main thread:");
        for (number, variant) in (1..).zip(variants()) {
            let line = std::panic::catch_unwind(AssertUnwindSafe(|| tried(number, &variant)))
                .unwrap_or_else(|_| {
                    format!(
                        "{number}. {}: panicked, as the message above says",
                        variant.what
                    )
                });
            println!("{line}");
        }
    }

    /// Makes an endpoint, numbered `number`, with the blocks that `variant`
    /// gives, registered as it says, and returns a line that says how each
    /// step went: registering the blocks, the blocks that the endpoint then
    /// holds, turning it on, and what CoreMIDI's manager lists of it. It
    /// turns the endpoint off and releases it before it returns.
    fn tried(number: u32, variant: &Variant) -> String {
        autoreleasepool(|_| tried_in_a_pool(number, variant))
    }

    /// Does what [`tried`] says, inside the pool that it makes.
    fn tried_in_a_pool(number: u32, variant: &Variant) -> String {
        let name = format!("Hapto Variant {number}");
        let id = format!("hapto-variant-{number}");
        let said = |steps: &[String]| format!("{number}. {}: {}", variant.what, steps.join(", "));
        let receive = ignore();
        let Some(endpoint) = mutable_endpoint(&name, &id, variant.protocol, &receive) else {
            return said(&["the endpoint's initializer returned nil".to_owned()]);
        };
        let mut blocks = Vec::new();
        for shape in &variant.blocks {
            let Some(block) = function_block(shape) else {
                let nil = format!("the initializer of block {} returned nil", shape.name);
                return said(&[nil]);
            };
            blocks.push(block);
        }
        let list = NSArray::from_retained_slice(&blocks);
        let register = |fixed: bool| {
            // SAFETY: the endpoint and its blocks are whole, made on this
            // thread.
            match unsafe { endpoint.registerFunctionBlocks_markAsStatic_error(&list, fixed) } {
                Ok(()) => "registered".to_owned(),
                Err(error) => format!("not registered, {}", reason(&error)),
            }
        };
        let turn_on_once = || {
            // SAFETY: the endpoint is whole, made on this thread.
            match unsafe { endpoint.setEnabled_error(true) } {
                Ok(()) => "turned on".to_owned(),
                Err(error) => format!("not turned on, {}", reason(&error)),
            }
        };
        let mut steps = Vec::new();
        match variant.registration {
            Registration::Before { fixed } => steps.push(register(fixed)),
            Registration::AfterAWait => {
                run_loop(Duration::from_millis(500));
                steps.push(register(true));
            }
            Registration::Twice => {
                steps.push(register(true));
                steps.push(format!("then {}", register(true)));
            }
            Registration::Property => {
                // SAFETY: as for registering.
                unsafe { endpoint.setMutableFunctionBlocks(&list) };
                steps.push("set".to_owned());
            }
            Registration::After { .. } => steps.push(turn_on_once()),
        }
        if let Registration::After { fixed } = variant.registration {
            steps.push(register(fixed));
            steps.push(held(&endpoint, blocks.len()));
        } else {
            steps.push(held(&endpoint, blocks.len()));
            steps.push(turn_on_once());
        }
        // SAFETY: as for registering.
        if unsafe { endpoint.isEnabled() } {
            steps.push(manager_lists(&name, &id));
            // SAFETY: as for registering.
            let _ = unsafe { endpoint.setEnabled_error(false) };
        }
        drop(endpoint);
        said(&steps)
    }

    /// Returns CoreMIDI's block that `shape` describes, or `None` if its
    /// initializer returns nil.
    fn function_block(shape: &Shape) -> Option<Retained<MIDIUMPMutableFunctionBlock>> {
        // SAFETY: the name lives through the call, and the groups are within
        // 16.
        unsafe {
            MIDIUMPMutableFunctionBlock::initWithName_direction_firstGroup_totalGroupsSpanned_maxSysEx8Streams_MIDI1Info_UIHint_isEnabled(
                MIDIUMPMutableFunctionBlock::alloc(),
                &NSString::from_str(shape.name),
                shape.direction,
                shape.first_group,
                shape.groups,
                shape.sysex8_streams,
                shape.midi1,
                shape.hint,
                shape.enabled,
            )
        }
    }

    /// Returns what `error` says: its code, domain and description, or that
    /// there was none, when objc2 made it because CoreMIDI gave none.
    fn reason(error: &NSError) -> String {
        if error.domain().to_string() == "__objc2.missingError" {
            "with no error".to_owned()
        } else {
            format!(
                "error {} in {}: {}",
                error.code(),
                error.domain(),
                error.localizedDescription()
            )
        }
    }

    /// Returns which blocks `endpoint` holds, of the `registered` that were
    /// registered: each one's name, its id, and whether it names the
    /// endpoint as its own, then how many its `functionBlocks` holds, and
    /// whether its blocks are static. A list that CoreMIDI gives as nil, as
    /// after a refused registration, reads "none".
    fn held(endpoint: &MIDIUMPMutableEndpoint, registered: usize) -> String {
        // SAFETY: each getter takes nothing, and reads a property of an
        // endpoint or a block that is whole, on the thread that made it. Each
        // that returns an object is read as optional, because objc2's
        // bindings say that none returns nil and would panic if one did.
        unsafe {
            let mutable: Option<Retained<NSArray<MIDIUMPMutableFunctionBlock>>> =
                msg_send![endpoint, mutableFunctionBlocks];
            let all: Option<Retained<NSArray<MIDIUMPFunctionBlock>>> =
                msg_send![endpoint, functionBlocks];
            let mutable = mutable.map_or_else(
                || "none".to_owned(),
                |blocks| {
                    let blocks: Vec<String> = blocks
                        .to_vec()
                        .iter()
                        .map(|block| {
                            let name: Option<Retained<NSString>> = msg_send![&**block, name];
                            let name = string(name).unwrap_or_else(|| "none".to_owned());
                            let own = block
                                .UMPEndpoint()
                                .is_some_and(|its| ptr::eq(&*its, endpoint));
                            let own = if own { "its own" } else { "not its own" };
                            format!("{name} (id {}, {own})", block.functionBlockID())
                        })
                        .collect();
                    format!(
                        "{} of {registered} blocks [{}]",
                        blocks.len(),
                        blocks.join(", ")
                    )
                },
            );
            let all = all.map_or_else(|| "none".to_owned(), |all| all.len().to_string());
            let fixed = if endpoint.hasStaticFunctionBlocks() {
                "static"
            } else {
                "not static"
            };
            format!("holds {mutable} in mutableFunctionBlocks and {all} in functionBlocks, {fixed}")
        }
    }

    /// Returns what CoreMIDI's manager lists for the endpoint named `name`
    /// whose product instance id is `id`, once it lists it, or that it
    /// doesn't within two seconds.
    fn manager_lists(name: &str, id: &str) -> String {
        let start = std::time::Instant::now();
        loop {
            if let Some(listed) = listed(name, id) {
                let blocks = listed.blocks.map_or_else(
                    || "none".to_owned(),
                    |blocks| {
                        let each: Vec<String> = blocks
                            .iter()
                            .map(|block| {
                                let on = if block.enabled { "on" } else { "off" };
                                format!(
                                    "{} (direction {}, group {}, {} groups, {on})",
                                    block.name.as_deref().unwrap_or("none"),
                                    block.direction,
                                    block.first_group,
                                    block.groups
                                )
                            })
                            .collect();
                        format!("{} blocks [{}]", each.len(), each.join(", "))
                    },
                );
                let fixed = if listed.static_blocks {
                    "static"
                } else {
                    "not static"
                };
                return format!("the manager lists it with {blocks}, {fixed}");
            }
            if start.elapsed() > Duration::from_secs(2) {
                return "the manager doesn't list it within two seconds".to_owned();
            }
            run_loop(Duration::from_millis(10));
        }
    }
}
