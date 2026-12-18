//! The Audio Units editor's view, as a host makes it on the main thread: the
//! view factory makes a view, the plugin's editor opens in it once the host
//! puts the view in a window, the view passes the editor the sizes that the
//! host gives it, and the view's release, or the instance's close, closes the
//! editor. And an instance that the main thread opened, as macOS's
//! out-of-process hosting opens one, runs the `Initialize` and `Uninitialize`
//! that another thread calls on the main thread.
//!
//! AppKit makes views only on the main thread, but libtest runs each test on
//! a thread of its own. So the file runs its tests itself, through
//! `libtest-mimic`, which takes libtest's arguments, one at a time on the
//! main thread. Its tests run on macOS, and need the `au` and `test-host`
//! features.

fn main() -> std::process::ExitCode {
    let mut arguments = libtest_mimic::Arguments::from_args();
    arguments.test_threads = Some(1);
    #[cfg(target_os = "macos")]
    let trials = view::trials();
    #[cfg(not(target_os = "macos"))]
    let trials = Vec::new();
    libtest_mimic::run(&arguments, trials).exit_code()
}

#[cfg(target_os = "macos")]
mod view {
    use std::cell::RefCell;
    use std::error::Error;
    use std::ffi::c_void;

    use hapto_host::au::{Refused, Shown, TestHost};
    use hapto_host::layout::{AnyLayout, Width};
    use hapto_host::{
        AuCodes, Block, Category, Editor, EditorParts, ParentWindow, Parts, Plugin, PluginInfo,
        ProcessSetup, Processor, Size, Status,
    };
    use libtest_mimic::Trial;
    use objc2::rc::{Retained, autoreleasepool};
    use objc2_app_kit::NSView;
    use objc2_audio_toolbox::kAudioUnitErr_CannotDoInCurrentContext;
    use objc2_foundation::NSSize;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// Each test, by its name. The tests share this thread, so each starts
    /// with nothing recorded, whatever a test before it left.
    macro_rules! trial {
        ($test:ident) => {
            Trial::test(stringify!($test), || {
                CALLS.take();
                PARENTS.take();
                $test();
                Ok(())
            })
        };
    }

    pub(crate) fn trials() -> Vec<Trial> {
        vec![
            trial!(a_view_opens_the_editor_passes_it_the_host_s_sizes_and_closes_it_when_freed),
            trial!(the_editor_waits_until_the_host_puts_the_view_in_a_window),
            trial!(a_view_that_moves_to_another_window_keeps_its_editor),
            trial!(closing_the_instance_closes_the_editor_of_a_view_that_the_host_still_holds),
            trial!(a_view_put_in_a_window_after_the_instance_closed_opens_nothing),
            trial!(each_view_has_an_editor_of_its_own_and_the_first_is_the_one_made_at_open),
            trial!(a_plugin_that_makes_no_editor_offers_no_view),
            trial!(an_initialize_and_an_uninitialize_from_another_thread_run_on_the_main_thread),
            trial!(
                an_initialize_from_another_thread_is_refused_when_the_main_thread_never_takes_it
            ),
        ]
    }

    thread_local! {
        /// The editors' calls, on this thread, which is the main thread.
        static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        /// The view that each editor opened in, by its address.
        static PARENTS: RefCell<Vec<*mut c_void>> = const { RefCell::new(Vec::new()) };
    }

    /// Takes the editors' calls since the last call.
    fn calls() -> Vec<String> {
        CALLS.take()
    }

    fn record(call: String) {
        CALLS.with_borrow_mut(|calls| calls.push(call));
    }

    /// An editor that records each of its calls.
    struct Recorder;

    impl Editor for Recorder {
        fn size(&self) -> Size {
            Size {
                width: 320,
                height: 200,
            }
        }

        fn open(&mut self, parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
            let handle = parent
                .window_handle()
                .map_err(|error| format!("no handle: {error:?}"))?;
            let view = match handle.as_raw() {
                RawWindowHandle::AppKit(handle) => handle.ns_view.as_ptr(),
                other => return Err(format!("not a view: {other:?}").into()),
            };
            PARENTS.with_borrow_mut(|parents| parents.push(view));
            record("open".to_owned());
            Ok(())
        }

        fn close(&mut self) {
            record("close".to_owned());
        }

        fn set_size(&mut self, size: Size) {
            record(format!("size {}x{}", size.width, size.height));
        }

        fn set_scale(&mut self, _scale: f64) {}
        fn tick(&mut self) {}
    }

    /// Plays nothing.
    struct Silent;

    impl Processor for Silent {
        type Layout = AnyLayout;

        fn process(&mut self, _block: Block<'_, AnyLayout>) -> Status {
            Status::Continue
        }
    }

    /// An effect with an editor, which counts the editors it makes.
    struct Viewed;

    impl Plugin for Viewed {
        const INFO: PluginInfo = PluginInfo {
            name: "Viewed",
            vendor: "Hapto",
            url: "",
            email: "",
            description: "",
            version: "0.1.0",
            id: "dev.hapto.au-viewed",
            vst3_class_id: [0; 16],
            au_codes: AuCodes {
                subtype: *b"view",
                manufacturer: *b"Hapt",
            },
            category: Category::Effect,
            features: &[],
            layouts: &[Width::STEREO],
            midi_input: false,
            midi_output: false,
            midi_groups: 1,
            note_controllers: &[],
            registered_controllers: &[],
        };
        type Params = ();
        type Processor = Silent;

        fn new(_: (), _: Parts) -> Self {
            Viewed
        }

        fn activate(&mut self, _: &ProcessSetup) -> Silent {
            record("activate".to_owned());
            Silent
        }

        fn editor(&mut self, _parts: &EditorParts) -> Option<Box<dyn Editor>> {
            record("made".to_owned());
            Some(Box::new(Recorder))
        }
    }

    /// An effect with no editor.
    struct Plain;

    impl Plugin for Plain {
        const INFO: PluginInfo = PluginInfo {
            name: "Plain",
            id: "dev.hapto.au-plain",
            ..Viewed::INFO
        };
        type Params = ();
        type Processor = Silent;

        fn new(_: (), _: Parts) -> Self {
            Plain
        }

        fn activate(&mut self, _: &ProcessSetup) -> Silent {
            Silent
        }
    }

    /// The editor's own size, in points.
    const SIZE: NSSize = NSSize::new(320.0, 200.0);

    /// Returns a view that `host` makes and puts in a window, and checks that
    /// its editor opened in it there and not before.
    fn view_of(host: &TestHost<Viewed>) -> (Retained<NSView>, Shown) {
        let view = host.view(SIZE).expect("a view");
        assert_eq!(PARENTS.with_borrow(Vec::len), 0, "no editor in no window");
        let shown = host.show(&view).expect("a window");
        let parent = PARENTS.with_borrow_mut(Vec::pop);
        let address = Retained::as_ptr(&view).cast_mut().cast::<c_void>();
        assert_eq!(parent, Some(address), "the editor opened in the view");
        assert_eq!(view.frame().size, SIZE, "the editor's size");
        (view, shown)
    }

    fn a_view_opens_the_editor_passes_it_the_host_s_sizes_and_closes_it_when_freed() {
        let host = TestHost::<Viewed>::new();
        assert_eq!(calls(), ["made"], "at Open");
        autoreleasepool(|_| {
            let (view, shown) = view_of(&host);
            assert_eq!(calls(), ["size 320x200", "open"]);
            view.setFrameSize(NSSize::new(400.4, 299.6));
            assert_eq!(calls(), ["size 400x300"], "in whole points");
            drop(shown);
            drop(view);
        });
        assert_eq!(calls(), ["close"]);
    }

    /// A host gets the view from the factory and only then puts it in a
    /// window, and an editor such as the page's WebView opens only in a view
    /// that is in one.
    fn the_editor_waits_until_the_host_puts_the_view_in_a_window() {
        let host = TestHost::<Viewed>::new();
        calls();
        autoreleasepool(|_| {
            let view = host.view(SIZE).expect("a view, before the editor opens");
            assert_eq!(calls(), Vec::<String>::new(), "nothing opened yet");
            let shown = host.show(&view).expect("a window");
            assert_eq!(calls(), ["size 320x200", "open"], "opened in the window");
            drop(shown);
            drop(view);
        });
        assert_eq!(calls(), ["close"]);
        assert_eq!(host.faults(), 0, "no editor refused its view");
    }

    fn a_view_that_moves_to_another_window_keeps_its_editor() {
        let host = TestHost::<Viewed>::new();
        calls();
        autoreleasepool(|_| {
            let (view, first) = view_of(&host);
            assert_eq!(calls(), ["size 320x200", "open"]);
            let second = host.show(&view).expect("another window");
            drop(first);
            assert_eq!(calls(), Vec::<String>::new(), "the same editor");
            drop(second);
            drop(view);
        });
        assert_eq!(calls(), ["close"]);
        assert_eq!(host.faults(), 0);
    }

    fn closing_the_instance_closes_the_editor_of_a_view_that_the_host_still_holds() {
        autoreleasepool(|_| {
            let host = TestHost::<Viewed>::new();
            let (view, shown) = view_of(&host);
            assert_eq!(calls(), ["made", "size 320x200", "open"]);
            drop(host);
            assert_eq!(calls(), ["close"], "as the instance went");
            view.setFrameSize(NSSize::new(640.0, 400.0));
            drop(shown);
            drop(view);
        });
        assert_eq!(calls(), Vec::<String>::new(), "nothing more");
    }

    /// AudioToolbox frees an instance at `Close` even while the host holds
    /// its view, so a view that reaches a window afterwards has no engine to
    /// open its editor with.
    fn a_view_put_in_a_window_after_the_instance_closed_opens_nothing() {
        autoreleasepool(|_| {
            let host = TestHost::<Viewed>::new();
            let view = host.view(SIZE).expect("a view");
            drop(host);
            assert_eq!(calls(), ["made"], "never opened, so nothing closed");
            let shown = host_less_show(&view);
            assert_eq!(calls(), Vec::<String>::new(), "no editor opened");
            assert_eq!(PARENTS.with_borrow(Vec::len), 0);
            drop(shown);
            drop(view);
        });
        assert_eq!(calls(), Vec::<String>::new(), "nothing more");
    }

    /// Puts `view` in a window through a host of another plugin, since the
    /// view's own host is gone.
    fn host_less_show(view: &NSView) -> Shown {
        TestHost::<Plain>::new().show(view).expect("a window")
    }

    fn each_view_has_an_editor_of_its_own_and_the_first_is_the_one_made_at_open() {
        let host = TestHost::<Viewed>::new();
        autoreleasepool(|_| {
            // The first view is freed as this pool drains.
            let second = autoreleasepool(|_| {
                let (first, first_shown) = view_of(&host);
                assert_eq!(calls(), ["made", "size 320x200", "open"]);
                let (second, second_shown) = view_of(&host);
                assert_eq!(calls(), ["made", "size 320x200", "open"], "a new one");
                drop(first_shown);
                drop(first);
                (second, second_shown)
            });
            assert_eq!(calls(), ["close"], "the first's");
            let (second, second_shown) = second;
            second.setFrameSize(NSSize::new(500.0, 300.0));
            assert_eq!(calls(), ["size 500x300"], "the second's own");
            drop(second_shown);
            drop(second);
        });
        assert_eq!(calls(), ["close"]);
    }

    fn a_plugin_that_makes_no_editor_offers_no_view() {
        let host = TestHost::<Plain>::new();
        assert!(host.view(SIZE).is_none());
    }

    /// Runs `call` on another thread while this one, the main thread, runs
    /// its loop, as the main thread of macOS's out-of-process hosting does,
    /// and returns what the call returned.
    fn from_another_thread<R: Send>(host: &TestHost<Viewed>, call: impl FnOnce() -> R + Send) -> R {
        std::thread::scope(|scope| {
            let worker = scope.spawn(call);
            assert!(host.pump_until(|| worker.is_finished()), "the call ended");
            worker.join().expect("the other thread")
        })
    }

    fn an_initialize_and_an_uninitialize_from_another_thread_run_on_the_main_thread() {
        let host = TestHost::<Viewed>::new();
        host.feed().expect("the input fed");
        calls();
        let handle = host.handle();
        assert_eq!(
            from_another_thread(&host, move || handle.initialize()),
            Ok(())
        );
        // The thread's own record holds the call, so it ran on this thread.
        assert_eq!(calls(), ["activate"]);
        host.render(64, 2).expect("an initialized instance renders");
        assert_eq!(
            from_another_thread(&host, move || handle.uninitialize()),
            Ok(())
        );
        assert_eq!(
            host.render(64, 2).err(),
            Some(Refused(objc2_audio_toolbox::kAudioUnitErr_Uninitialized)),
            "uninitialized"
        );
    }

    /// This thread waits for the other one without running its loop, as a
    /// host's main thread might while it waits for the call.
    fn an_initialize_from_another_thread_is_refused_when_the_main_thread_never_takes_it() {
        let host = TestHost::<Viewed>::new();
        calls();
        let handle = host.handle();
        let refused = std::thread::scope(|scope| {
            scope
                .spawn(move || handle.initialize())
                .join()
                .expect("the other thread")
        });
        assert_eq!(
            refused,
            Err(Refused(kAudioUnitErr_CannotDoInCurrentContext))
        );
        // The loop now reaches the queued call, which doesn't run.
        let mut once = false;
        host.pump_until(|| std::mem::replace(&mut once, true));
        assert_eq!(calls(), Vec::<String>::new(), "the plugin wasn't activated");
        host.initialize().expect("initialized on this thread");
        assert_eq!(calls(), ["activate"]);
    }
}
