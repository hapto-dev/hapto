//! Makes the app's own UMP endpoint on the main thread, where Apple asks for
//! every call to CoreMIDI's `MIDIUMPMutableEndpoint` to be made, as the
//! standalone app makes it. It runs on macOS 15 and later, which CI's runner
//! has, and does nothing elsewhere.
//!
//! It is a binary of its own without libtest's harness, because libtest runs
//! each test on a thread of its own. It prints whether the endpoint is made on
//! the main thread, on another thread, and with no function block, with
//! CoreMIDI's reason for each refusal. Then it checks that the endpoint made
//! on the main thread is listed to other apps, and that notes go both ways
//! between it and another app's ports, through the crate's public API.

fn main() {
    #[cfg(target_os = "macos")]
    macos::run();
}

#[cfg(target_os = "macos")]
mod macos {
    use std::time::Duration;

    use hapto_midi_devices::{
        BlockDirection, Device, Direction, EndpointError, EndpointInfo, Event, EventList,
        FunctionBlock, Identity, InputsReader, Instant, VirtualEndpoint, inputs, outputs,
    };
    use hapto_testkit::sync::wait_until;

    /// Returns an endpoint named `name` whose product instance id is `id`,
    /// with a block on group 1 and, if `blocks`, one that sends on group 3.
    fn info(name: &str, id: &str, blocks: bool) -> EndpointInfo {
        let identity = Identity {
            manufacturer: [0x7D, 0, 0],
            family: 0x48,
            model: 2,
            revision: [0, 1, 2, 3],
        };
        let info = EndpointInfo::new(name, id, identity);
        if blocks {
            info.with_block(FunctionBlock::new(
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
        } else {
            info
        }
    }

    /// Returns a line that says whether `made` made the endpoint, or why not.
    fn said(how: &str, made: &Result<VirtualEndpoint, EndpointError>) -> String {
        match made {
            Ok(_) => format!("{how}: made"),
            Err(why) => format!("{how}: not made, because {why}"),
        }
    }

    /// Returns the MIDI read into blocks of 512 frames, once `done` accepts
    /// it.
    fn read_until(reader: &mut InputsReader, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
        let mut read = Vec::new();
        wait_until("the input to read it", || {
            let mut block = EventList::with_capacity(1024);
            reader.read(Instant::now(), 512, &mut block);
            read.extend_from_slice(block.as_slice());
            done(&read)
        });
        read
    }

    pub(super) fn run() {
        let worker = std::thread::spawn(|| {
            let made = VirtualEndpoint::new(info("Hapto Own Worker", "hapto-own-worker", true));
            said("on another thread", &made)
        })
        .join()
        .expect("the thread ends");
        println!("{worker}");
        let bare = VirtualEndpoint::new(info("Hapto Own Bare", "hapto-own-bare", false));
        println!("{}", said("on the main thread with no block", &bare));
        drop(bare);
        let made = VirtualEndpoint::new(info("Hapto Own Main", "hapto-own-main", true));
        println!("{}", said("on the main thread", &made));
        let endpoint = made
            .unwrap_or_else(|why| panic!("macOS 15 makes the endpoint on the main thread: {why}"));
        let others = endpoint.others_devices_for_tests();
        let directions: Vec<Direction> = others.iter().map(Device::direction).collect();
        assert_eq!(directions, [Direction::Input, Direction::Output]);
        let other = |direction| {
            others
                .iter()
                .find(|device| device.direction() == direction)
                .expect("both ways")
        };
        // The app reads and writes the endpoint, and another app's ports,
        // which the test opens through the same crate, read and write the
        // endpoint's source and destination.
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
        let words = read[0].words;
        assert_eq!(words[0], 0x4090_3C00, "{read:?}");
        drop((ins, outs, their_ins, their_outs));
        drop(endpoint);
        std::thread::sleep(Duration::from_millis(100));
        println!("the endpoint made on the main thread plays both ways");
    }
}
