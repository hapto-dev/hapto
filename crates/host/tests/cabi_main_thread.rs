//! An instance of the C interface that the process's main thread created, as
//! macOS's out-of-process hosting of Audio Units creates the JUCE adapter's:
//! with `HAPTO_HOST_WAITS_FOR_MAIN`, a plugin that can't move between threads
//! runs the `activate` and `deactivate` that another thread calls on the main
//! thread.
//!
//! libtest runs each test on a thread of its own. So the file runs its tests
//! itself, through `libtest-mimic`, which takes libtest's arguments, one at a
//! time on the main thread. Its tests run on macOS, the only system that hands
//! a call over, and need the `cabi` and `test-host` features.

fn main() -> std::process::ExitCode {
    let mut arguments = libtest_mimic::Arguments::from_args();
    arguments.test_threads = Some(1);
    #[cfg(target_os = "macos")]
    let trials = handed_over::trials();
    #[cfg(not(target_os = "macos"))]
    let trials = Vec::new();
    libtest_mimic::run(&arguments, trials).exit_code()
}

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "the calls come from another thread, so the tests make them through the table"
)]
mod handed_over {
    use std::ffi::c_void;
    use std::marker::PhantomData;
    use std::sync::Mutex;
    use std::thread::ThreadId;
    use std::time::{Duration, Instant};

    use hapto_host::cabi::{
        HOST_WAITS_FOR_MAIN, HaptoHost, HaptoInstance, HaptoLayout, HaptoPlugin, TestHost,
        plugin_moving,
    };
    use hapto_host::layout::Stereo;
    use hapto_host::{
        AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
    };
    use libtest_mimic::Trial;

    /// The threads that a plugin was activated and deactivated on, in order.
    static CALLS: Mutex<Vec<(&str, ThreadId)>> = Mutex::new(Vec::new());

    /// Each test, by its name. The tests share this thread, so each starts
    /// with nothing recorded, whatever a test before it left.
    macro_rules! trial {
        ($test:ident) => {
            Trial::test(stringify!($test), || {
                calls();
                $test();
                Ok(())
            })
        };
    }

    pub(crate) fn trials() -> Vec<Trial> {
        vec![
            trial!(an_activate_and_a_deactivate_from_another_thread_run_on_the_main_thread),
            trial!(an_activate_from_another_thread_is_refused_when_the_main_thread_never_takes_it),
            trial!(an_activate_from_another_thread_is_refused_at_once_without_the_flag),
            trial!(a_plugin_that_can_move_is_activated_on_the_calling_thread),
        ]
    }

    fn calls() -> Vec<(&'static str, ThreadId)> {
        std::mem::take(&mut CALLS.lock().expect("the calls"))
    }

    fn record(call: &'static str) {
        let here = std::thread::current().id();
        CALLS.lock().expect("the calls").push((call, here));
    }

    /// An effect that doubles its input. `Mark` makes it one that can move
    /// between threads or one that can't.
    struct Doubler<Mark>(PhantomData<Mark>);

    /// Not `Send`, as a plugin with an undo history is.
    type Bound = Doubler<*const ()>;
    type Moving = Doubler<()>;

    struct Doubling;

    impl<Mark: 'static> Plugin for Doubler<Mark> {
        const INFO: PluginInfo = PluginInfo {
            name: "Doubler",
            vendor: "Hapto",
            url: "",
            email: "",
            description: "",
            version: "0.1.0",
            id: "dev.hapto.cabi-doubler",
            vst3_class_id: [0; 16],
            au_codes: AuCodes {
                subtype: *b"dblr",
                manufacturer: *b"Hapt",
            },
            category: Category::Effect,
            features: &[],
            layouts: &[],
            midi_input: false,
            midi_output: false,
            midi_groups: 1,
            note_controllers: &[],
            registered_controllers: &[],
        };
        type Params = ();
        type Processor = Doubling;

        fn new(_params: (), _parts: Parts) -> Self {
            Doubler(PhantomData)
        }

        fn activate(&mut self, _setup: &ProcessSetup) -> Doubling {
            record("activate");
            Doubling
        }

        fn deactivate(&mut self, _processor: Doubling) {
            record("deactivate");
        }
    }

    impl Processor for Doubling {
        type Layout = Stereo;

        fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
            for frame in block.audio.frames_mut() {
                for sample in frame {
                    *sample *= 2.0;
                }
            }
            Status::Continue
        }
    }

    /// An instance, for another thread to call through its table.
    #[derive(Clone, Copy)]
    struct Shared {
        table: &'static HaptoPlugin,
        instance: *mut HaptoInstance,
    }

    // SAFETY: `activate` and `deactivate`, the only calls made through it, may
    // come from any thread. The instance outlives the thread that makes them.
    unsafe impl Send for Shared {}

    impl Shared {
        fn of<P: Plugin>(host: &TestHost<P>) -> Self {
            Shared {
                table: host.table(),
                instance: host.instance(),
            }
        }

        fn activate(self) -> bool {
            let stereo = HaptoLayout {
                inputs: 2,
                outputs: 2,
            };
            // SAFETY: a live instance, and no `destroy` runs meanwhile.
            unsafe { (self.table.activate)(self.instance, 48_000.0, 64, stereo) }
        }

        fn deactivate(self) {
            // SAFETY: as in `activate`.
            unsafe { (self.table.deactivate)(self.instance) }
        }
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopDefaultMode: *const c_void;
        fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, one_source: u8) -> i32;
    }

    /// Runs this thread's loop for 10 ms, which takes what waits on the main
    /// dispatch queue.
    fn pump() {
        // SAFETY: runs the calling thread's own loop, in a mode that
        // CoreFoundation defines.
        unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, 0) };
    }

    /// Runs `call` on another thread while this one, the main thread, runs
    /// its loop, and returns what the call returned.
    fn from_another_thread<R: Send>(call: impl FnOnce() -> R + Send) -> R {
        std::thread::scope(|scope| {
            let worker = scope.spawn(call);
            let end = Instant::now() + Duration::from_secs(10);
            while !worker.is_finished() {
                assert!(Instant::now() < end, "the call ended");
                pump();
            }
            worker.join().expect("the other thread")
        })
    }

    /// Runs `call` on another thread while this one waits for it without
    /// running its loop, as a host's main thread might.
    fn while_the_loop_stands<R: Send>(call: impl FnOnce() -> R + Send) -> R {
        std::thread::scope(|scope| scope.spawn(call).join()).expect("the other thread")
    }

    fn here() -> ThreadId {
        std::thread::current().id()
    }

    fn an_activate_and_a_deactivate_from_another_thread_run_on_the_main_thread() {
        let host = TestHost::<Bound>::with_host_flags(HOST_WAITS_FOR_MAIN);
        let shared = Shared::of(&host);
        assert!(from_another_thread(move || shared.activate()));
        assert_eq!(calls(), [("activate", here())]);
        let mut channels = [[0.25_f32; 64]; 2];
        let [left, right] = &mut channels;
        host.process_in_place(&mut [left, right], 64);
        assert_eq!(channels, [[0.5; 64]; 2], "the processor plays");
        from_another_thread(move || shared.deactivate());
        assert_eq!(calls(), [("deactivate", here())]);
    }

    fn an_activate_from_another_thread_is_refused_when_the_main_thread_never_takes_it() {
        let host = TestHost::<Bound>::with_host_flags(HOST_WAITS_FOR_MAIN);
        let shared = Shared::of(&host);
        host.expect_faults(1);
        assert!(!while_the_loop_stands(move || shared.activate()));
        assert_eq!(host.faults(), 1);
        // The loop now reaches the queued call, which doesn't run.
        pump();
        assert_eq!(calls(), [], "the plugin wasn't activated");
        assert!(shared.activate(), "on this thread");
        assert_eq!(calls(), [("activate", here())]);
    }

    fn an_activate_from_another_thread_is_refused_at_once_without_the_flag() {
        let host = TestHost::<Bound>::new();
        let shared = Shared::of(&host);
        host.expect_faults(1);
        assert!(!from_another_thread(move || shared.activate()));
        assert_eq!(calls(), []);
    }

    /// This thread doesn't run its loop, so a call that waited for it would
    /// take two seconds and then run here.
    fn a_plugin_that_can_move_is_activated_on_the_calling_thread() {
        let table = plugin_moving::<Moving>();
        let host = HaptoHost {
            flags: HOST_WAITS_FOR_MAIN,
            ..HaptoHost::NONE
        };
        // SAFETY: `host` is readable during the call, which copies it.
        let instance = unsafe { (table.create)(&host) };
        let shared = Shared { table, instance };
        let (activated, thread) =
            while_the_loop_stands(move || (shared.activate(), std::thread::current().id()));
        assert!(activated);
        assert_eq!(calls(), [("activate", thread)]);
        // SAFETY: the live instance, which nothing uses from here on.
        unsafe { (table.destroy)(instance) };
    }
}
