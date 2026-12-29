//! A plugin whose own struct is large is made and dropped through each
//! exporter, and a large value reaches a processor through a handoff, each on
//! a thread whose stack has room for the copies that making one needs and for
//! less than one more.
//!
//! The engine keeps the plugin in a box, and a handoff boxes its value before
//! it does anything else, so each is on the stack only where the plugin's own
//! code makes it and where it goes into its box. A stack overflow ends the
//! whole process, so these tests have a binary of their own.

#![cfg(feature = "test-host")]

use hapto_host::layout::StereoOut;
use hapto_host::play::Play;
use hapto_host::{
    AuCodes, Block, Category, Handoff, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};

/// The floats in the table, which make it 1 MiB.
const SAMPLES: usize = 256 * 1024;
type Table = [f32; SAMPLES];
/// The stack of the thread that runs the host. A build without optimisation
/// needs about three tables' worth to make a plugin and box it, and an
/// optimised build needs one. So half a table is to spare in both, and one more
/// copy of the plugin overflows it. A handoff needs two without optimisation,
/// so one more copy of its value shows only in an optimised build.
const STACK: usize = if cfg!(debug_assertions) {
    size_of::<Table>() * 7 / 2
} else {
    size_of::<Table>() * 3 / 2
};

/// A plugin that keeps its table in its own struct.
struct Wavetable {
    table: Table,
}

/// Plays nothing.
struct Quiet;

impl Processor for Quiet {
    type Layout = StereoOut;

    fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
        Status::Continue
    }
}

impl Plugin for Wavetable {
    const INFO: PluginInfo = PluginInfo {
        name: "Wavetable",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.wavetable",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"Wave",
            manufacturer: *b"Hapt",
        },
        category: Category::Instrument,
        features: &[],
        layouts: &[],
        midi_input: false,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = ();
    type Processor = Quiet;

    // A real plugin's `new` is usually too large to inline. This one is marked
    // `#[inline(never)]`, so an optimised build returns the plugin from it as
    // it would a real one.
    #[inline(never)]
    fn new(_: (), _: Parts) -> Self {
        Wavetable {
            table: [0.0; SAMPLES],
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        std::hint::black_box(&self.table);
        Quiet
    }
}

/// Runs `host` on a thread with a stack of [`STACK`] bytes.
fn on_a_small_stack(host: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(host)
        .expect("a thread")
        .join()
        .expect("the host's calls");
}

#[cfg(feature = "vst3")]
#[test]
fn vst3_makes_a_large_plugin_on_a_small_stack() {
    on_a_small_stack(|| {
        let host = hapto_host::vst3::TestHost::<Wavetable>::new();
        assert_eq!(host.setup(48_000.0, 64), Ok(()));
        assert_eq!(host.activate(), Ok(()));
        assert_eq!(host.deactivate(), Ok(()));
    });
}

#[cfg(feature = "cabi")]
#[test]
fn the_c_interface_makes_a_large_plugin_on_a_small_stack() {
    on_a_small_stack(|| {
        let host = hapto_host::cabi::TestHost::<Wavetable>::new();
        let stereo = hapto_host::layout::Width::STEREO_OUT;
        assert_eq!(host.activate(48_000.0, 64, stereo), Ok(()));
        host.deactivate();
    });
}

#[test]
fn the_standalone_app_makes_a_large_plugin_on_a_small_stack() {
    on_a_small_stack(|| {
        let mut play = Play::<Wavetable>::new(48_000.0);
        assert!(play.render(64).is_silent(0..64));
    });
}

#[cfg(all(target_os = "macos", feature = "au"))]
#[test]
fn audio_units_makes_a_large_plugin_on_a_small_stack() {
    on_a_small_stack(|| {
        let host = hapto_host::au::TestHost::<Wavetable>::new();
        assert_eq!(host.initialize(), Ok(()));
        assert_eq!(host.uninitialize(), Ok(()));
    });
}

/// Sends a table whose samples are all `level`, from a frame of its own, so
/// that the test's own frame holds no table.
#[inline(never)]
fn send(handoff: &Handoff<Table>, level: f32) {
    handoff.send([level; SAMPLES]);
}

#[test]
fn a_handoff_takes_a_large_value_on_a_small_stack() {
    on_a_small_stack(|| {
        let (_, parts) = Parts::for_plugin::<Wavetable>().expect("the parts");
        let handoff = parts.handoff();
        let mut receiver = handoff.receiver();
        for level in [1.0, 2.0] {
            send(&handoff, level);
            assert!(receiver.take_newest());
            assert_eq!(receiver.get_mut().map(|table| table[0]), Some(level));
        }
    });
}
