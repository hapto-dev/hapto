//! A plugin whose processor is large activates, activates again and
//! deactivates through each exporter, on a thread whose stack has room for
//! the copies of the processor that an activation needs and for less than
//! one more.
//!
//! The engine keeps the processor in a box, so an activation copies it on the
//! stack only where the plugin returns it and where the plugin takes it back,
//! each in a frame of its own. An engine that held one more copy at once
//! would overflow this stack. A stack overflow ends the whole process, so
//! these tests have a binary of their own.

#![cfg(feature = "test-host")]

use hapto_host::layout::StereoOut;
use hapto_host::play::Play;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};

/// The floats in the processor's delay line, which make it 1 MiB.
const SAMPLES: usize = 256 * 1024;
/// The processor's size, in bytes.
const PROCESSOR: usize = size_of::<Large>();
/// The stack of the thread that runs the host. An activation needs about two
/// processors' worth of stack in a debug build, which inlines nothing, and
/// one in an optimised build. So the stack is two and a half processors in a
/// debug build and one and a half in an optimised one, which leaves about
/// half a processor to spare, and one more copy overflows it.
const STACK: usize = if cfg!(debug_assertions) {
    PROCESSOR * 5 / 2
} else {
    PROCESSOR * 3 / 2
};

/// A processor that plays its delay line, which is silent.
struct Large {
    line: [f32; SAMPLES],
    at: usize,
}

impl Processor for Large {
    type Layout = StereoOut;

    fn process(&mut self, mut block: Block<'_, StereoOut>) -> Status {
        for [left, right] in block.audio.frames_mut() {
            let sample = self.line.get(self.at).copied().unwrap_or_default();
            self.at = (self.at + 1) % SAMPLES;
            *left = sample;
            *right = sample;
        }
        Status::Continue
    }
}

struct Delay;

impl Plugin for Delay {
    const INFO: PluginInfo = PluginInfo {
        name: "Large",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.large",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"Larg",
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
    type Processor = Large;

    fn new(_: (), _: Parts) -> Self {
        Delay
    }

    // A real plugin's `activate` and `deactivate` are usually too large to
    // inline. These are marked `#[inline(never)]`, so an optimised build
    // passes the processor to and from them as it would a real plugin's.
    #[inline(never)]
    fn activate(&mut self, _: &ProcessSetup) -> Large {
        Large {
            line: [0.0; SAMPLES],
            at: 0,
        }
    }

    #[inline(never)]
    fn deactivate(&mut self, processor: Large) {
        std::hint::black_box(&processor);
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
fn vst3_activates_a_large_processor_on_a_small_stack() {
    on_a_small_stack(|| {
        let host = hapto_host::vst3::TestHost::<Delay>::new();
        assert_eq!(host.setup(48_000.0, 64), Ok(()));
        assert_eq!(host.activate(), Ok(()));
        // Again while active, which hands the first processor back.
        assert_eq!(host.activate(), Ok(()));
        assert_eq!(host.deactivate(), Ok(()));
    });
}

#[cfg(feature = "cabi")]
#[test]
fn the_c_interface_activates_a_large_processor_on_a_small_stack() {
    on_a_small_stack(|| {
        let host = hapto_host::cabi::TestHost::<Delay>::new();
        let stereo = hapto_host::layout::Width::STEREO_OUT;
        assert_eq!(host.activate(48_000.0, 64, stereo), Ok(()));
        assert_eq!(host.activate(44_100.0, 64, stereo), Ok(()));
        let mut left = [1.0; 64];
        let mut right = [1.0; 64];
        host.process(&[], &mut [&mut left[..], &mut right[..]], 64);
        assert_eq!((left, right), ([0.0; 64], [0.0; 64]));
        host.deactivate();
    });
}

#[test]
fn the_standalone_app_activates_a_large_processor_on_a_small_stack() {
    on_a_small_stack(|| {
        // `with_blocks` deactivates the plugin and activates it again for its
        // largest block.
        let mut play = Play::<Delay>::new(48_000.0).with_blocks(&[32, 64]);
        assert!(play.render(256).is_silent(0..256));
    });
}

#[cfg(all(target_os = "macos", feature = "au"))]
#[test]
fn audio_units_activates_a_large_processor_on_a_small_stack() {
    on_a_small_stack(|| {
        let host = hapto_host::au::TestHost::<Delay>::new();
        assert_eq!(host.initialize(), Ok(()));
        let channels = host.render(64, 2).expect("a render");
        assert_eq!(channels, [[0.0; 64], [0.0; 64]]);
        assert_eq!(host.uninitialize(), Ok(()));
        assert_eq!(host.initialize(), Ok(()));
    });
}
