//! Makes the app's own UMP endpoint on the main thread, where Apple asks for
//! every call to CoreMIDI's `MIDIUMPMutableEndpoint` to be made, as the
//! standalone app makes it. It runs on macOS 15 and later, which CI's runner
//! has, and does nothing elsewhere.
//!
//! It is a binary of its own without libtest's harness, because libtest runs
//! each test on a thread of its own, and because CoreMIDI's list of UMP
//! endpoints may follow changes through the main thread's run loop, which it
//! runs while it waits. It checks that:
//! - the endpoint is made on the main thread, and it prints whether it is made
//!   on another thread and with no function block, with CoreMIDI's reason for
//!   each refusal;
//! - CoreMIDI's `MIDIUMPEndpointManager`, which a DAW on macOS reads, lists
//!   the endpoint's name, product instance id, device identity, protocol and
//!   static function blocks, each with its name, direction and groups, as the
//!   `EndpointInfo` declares them;
//! - notes go both ways between the endpoint and another app's ports, through
//!   the crate's public API;
//! - the manager no longer lists the endpoint once it drops.
//!
//! Last, it prints whether releasing a mutable endpoint without turning it
//! off removes it from the manager's list too.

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

    use super::listed::{self, Listed};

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

    /// Returns what CoreMIDI's manager should list for the endpoint that
    /// `info` declares: the MIDI 2.0 Protocol, static blocks, and each block
    /// on, with its direction as CoreMIDI numbers it.
    fn expected(info: &EndpointInfo) -> Listed {
        Listed {
            name: info.name.clone(),
            product_instance_id: info.product_instance_id.clone(),
            manufacturer: info.identity.manufacturer,
            family: info.identity.family,
            model: info.identity.model,
            revision: info.identity.revision,
            protocol: 2,
            static_blocks: true,
            blocks: info
                .blocks
                .iter()
                .map(|block| listed::Block {
                    name: block.name.clone(),
                    direction: match block.direction {
                        BlockDirection::Input => 1,
                        BlockDirection::Output => 2,
                        BlockDirection::Bidirectional => 3,
                    },
                    first_group: block.first_group,
                    groups: block.groups,
                    enabled: true,
                })
                .collect(),
        }
    }

    /// Runs the main thread's run loop until `done` accepts, for at most
    /// `limit`, and returns whether it accepted.
    fn pump_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let start = std::time::Instant::now();
        while !done() {
            if start.elapsed() > limit {
                return false;
            }
            listed::run_loop(Duration::from_millis(20));
        }
        true
    }

    /// Returns the MIDI read into blocks of 512 frames, once `done` accepts
    /// it, running the main thread's run loop meanwhile.
    fn read_until(reader: &mut InputsReader, done: impl Fn(&[Event]) -> bool) -> Vec<Event> {
        let mut read = Vec::new();
        let came = pump_until(Duration::from_secs(10), || {
            let mut block = EventList::with_capacity(1024);
            reader.read(Instant::now(), 512, &mut block);
            read.extend_from_slice(block.as_slice());
            done(&read)
        });
        assert!(came, "the input read nothing that it waited for: {read:?}");
        read
    }

    pub(crate) fn run() {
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
        let declared = info("Hapto Own Main", "hapto-own-main", true);
        let made = VirtualEndpoint::new(declared.clone());
        println!("{}", said("on the main thread", &made));
        let endpoint = made
            .unwrap_or_else(|why| panic!("macOS 15 makes the endpoint on the main thread: {why}"));
        let (name, id) = (&declared.name, &declared.product_instance_id);
        let listed = pump_until(Duration::from_secs(10), || listed::find(name, id).is_some());
        assert!(listed, "CoreMIDI's manager lists the endpoint");
        assert_eq!(listed::find(name, id), Some(expected(&declared)));
        println!("CoreMIDI's manager lists the endpoint as it declares itself");
        plays_both_ways(&endpoint);
        drop(endpoint);
        let gone = pump_until(Duration::from_secs(10), || listed::find(name, id).is_none());
        assert!(
            gone,
            "CoreMIDI's manager still lists the endpoint after it dropped"
        );
        println!("the endpoint left CoreMIDI's manager when it dropped");
        let released = listed::released_alone(
            || {
                pump_until(Duration::from_secs(5), || {
                    listed::find("Hapto Own Released", "hapto-own-released").is_some()
                })
            },
            || {
                pump_until(Duration::from_secs(5), || {
                    listed::find("Hapto Own Released", "hapto-own-released").is_none()
                })
            },
        );
        println!("releasing an endpoint that is on removes it from the manager's list: {released}");
    }

    /// Checks that notes go both ways between `endpoint` and another app's
    /// ports, which the test opens through the same crate.
    fn plays_both_ways(endpoint: &VirtualEndpoint) {
        let others = endpoint.others_devices_for_tests();
        let directions: Vec<Direction> = others.iter().map(Device::direction).collect();
        assert_eq!(directions, [Direction::Input, Direction::Output]);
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
        println!("the endpoint made on the main thread plays both ways");
    }
}

/// What CoreMIDI lists to other apps, read through its Objective-C classes.
#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "CoreMIDI's Objective-C classes, which every call into is unsafe"
)]
mod listed {
    use std::ffi::c_void;
    use std::ptr::NonNull;
    use std::time::Duration;

    use block2::RcBlock;
    use objc2::AllocAnyThread;
    use objc2_core_foundation::{CFRunLoop, kCFRunLoopDefaultMode};
    use objc2_core_midi::{
        MIDI2DeviceInfo, MIDI2DeviceManufacturer, MIDI2DeviceRevisionLevel, MIDIEventList,
        MIDIProtocolID, MIDIUMPEndpoint, MIDIUMPEndpointManager, MIDIUMPMutableEndpoint,
    };
    use objc2_foundation::NSString;

    /// What CoreMIDI's UMP endpoint manager, which a DAW on macOS reads,
    /// holds for one endpoint.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct Listed {
        pub(crate) name: String,
        pub(crate) product_instance_id: String,
        pub(crate) manufacturer: [u8; 3],
        pub(crate) family: u16,
        pub(crate) model: u16,
        pub(crate) revision: [u8; 4],
        /// The protocol's number, 2 for MIDI 2.0.
        pub(crate) protocol: i32,
        pub(crate) static_blocks: bool,
        pub(crate) blocks: Vec<Block>,
    }

    /// One function block as the manager lists it.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) struct Block {
        pub(crate) name: String,
        /// CoreMIDI's number for the direction: 1 for input, 2 for output and
        /// 3 for both.
        pub(crate) direction: i32,
        pub(crate) first_group: u8,
        pub(crate) groups: u8,
        pub(crate) enabled: bool,
    }

    /// Returns what the manager lists for the endpoint named `name` whose
    /// product instance id is `id`, if it lists one.
    pub(crate) fn find(name: &str, id: &str) -> Option<Listed> {
        // SAFETY: the manager is CoreMIDI's singleton, and its list is a copy
        // that the call returns.
        let endpoints = unsafe { MIDIUMPEndpointManager::sharedInstance().UMPEndpoints() };
        endpoints
            .to_vec()
            .iter()
            .map(|endpoint| read(endpoint))
            .find(|listed| listed.name == name && listed.product_instance_id == id)
    }

    /// Returns what the manager lists of `endpoint`.
    fn read(endpoint: &MIDIUMPEndpoint) -> Listed {
        // SAFETY: each call reads a property of an endpoint that the
        // manager's list holds while this reads it.
        unsafe {
            let device = endpoint.deviceInfo();
            Listed {
                name: endpoint.name().to_string(),
                product_instance_id: endpoint.productInstanceID().to_string(),
                manufacturer: device.manufacturerID().sysExIDByte,
                family: device.family(),
                model: device.modelNumber(),
                revision: device.revisionLevel().revisionLevel,
                protocol: endpoint.MIDIProtocol().0,
                static_blocks: endpoint.hasStaticFunctionBlocks(),
                blocks: endpoint
                    .functionBlocks()
                    .to_vec()
                    .iter()
                    .map(|block| Block {
                        name: block.name().to_string(),
                        direction: block.direction().0,
                        first_group: block.firstGroup(),
                        groups: block.totalGroupsSpanned(),
                        enabled: block.isEnabled(),
                    })
                    .collect(),
            }
        }
    }

    /// Runs the calling thread's run loop for `time`.
    pub(crate) fn run_loop(time: Duration) {
        // SAFETY: the mode is CoreFoundation's constant, which never changes.
        let mode = unsafe { kCFRunLoopDefaultMode };
        CFRunLoop::run_in_mode(mode, time.as_secs_f64(), false);
    }

    /// Makes an endpoint named "Hapto Own Released" with no block, turns it
    /// on, waits with `listed` for the manager to list it, then releases it
    /// without turning it off, and returns what `gone` says: whether the
    /// manager then stops listing it. Returns `false` if it was never made
    /// or listed.
    pub(crate) fn released_alone(
        listed: impl FnOnce() -> bool,
        gone: impl FnOnce() -> bool,
    ) -> bool {
        let receive: RcBlock<dyn Fn(NonNull<MIDIEventList>, *mut c_void)> =
            RcBlock::new(|_: NonNull<MIDIEventList>, _: *mut c_void| {});
        // SAFETY: the fields are within their widths.
        let device = unsafe {
            MIDI2DeviceInfo::initWithManufacturerID_family_modelNumber_revisionLevel(
                MIDI2DeviceInfo::alloc(),
                MIDI2DeviceManufacturer {
                    sysExIDByte: [0x7D, 0, 0],
                },
                1,
                1,
                MIDI2DeviceRevisionLevel {
                    revisionLevel: [0, 1, 0, 0],
                },
            )
        };
        // SAFETY: the strings and the device's information live through the
        // call, and CoreMIDI keeps its own copy of the block.
        let endpoint = unsafe {
            MIDIUMPMutableEndpoint::initWithName_deviceInfo_productInstanceID_MIDIProtocol_destinationCallback(
                MIDIUMPMutableEndpoint::alloc(),
                &NSString::from_str("Hapto Own Released"),
                &device,
                &NSString::from_str("hapto-own-released"),
                MIDIProtocolID::Protocol_2_0,
                RcBlock::as_ptr(&receive),
            )
        };
        let Some(endpoint) = endpoint else {
            return false;
        };
        // SAFETY: the endpoint is whole, made on this thread.
        if unsafe { endpoint.setEnabled_error(true) }.is_err() || !listed() {
            return false;
        }
        drop(endpoint);
        gone()
    }
}
