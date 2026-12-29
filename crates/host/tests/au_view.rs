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
    use std::ptr::NonNull;
    use std::sync::Mutex;
    use std::thread::ThreadId;

    use hapto_host::au::{HiddenWindow, Refused, TestHost};
    use hapto_host::layout::{AnyLayout, Width};
    use hapto_host::{
        AuCodes, Block, Category, Editor, EditorParts, ParentWindow, Parts, Plugin, PluginInfo,
        ProcessSetup, Processor, Size, Status,
    };
    use libtest_mimic::Trial;
    use objc2::rc::{Retained, Weak, autoreleasepool};
    use objc2_app_kit::NSView;
    use objc2_audio_toolbox::{
        AudioComponentInstance, AudioUnitAddPropertyListener,
        kAudioUnitErr_CannotDoInCurrentContext, kAudioUnitProperty_AudioUnitMIDIProtocol,
    };
    use objc2_foundation::NSSize;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// Each test, by its name. The tests share this thread, so each starts
    /// with nothing recorded, whatever a test before it left.
    macro_rules! trial {
        ($test:ident) => {
            Trial::test(stringify!($test), || {
                CALLS.take();
                PARENTS.take();
                CLOSING.take();
                $test();
                Ok(())
            })
        };
    }

    pub(crate) fn trials() -> Vec<Trial> {
        vec![
            trial!(a_view_opens_the_editor_passes_it_the_host_s_sizes_and_closes_it_when_freed),
            trial!(the_editor_waits_until_the_host_puts_the_view_in_a_window),
            trial!(a_view_that_moves_to_another_window_keeps_its_editor_and_tells_it_its_size),
            trial!(a_view_out_of_its_window_keeps_its_editor_and_is_placed_again_when_it_returns),
            trial!(an_editor_that_fails_to_open_in_the_window_counts_a_fault),
            trial!(closing_the_instance_closes_the_editor_of_a_view_that_the_host_still_holds),
            trial!(a_view_put_in_a_window_after_the_instance_closed_opens_nothing),
            trial!(a_view_put_in_a_window_after_a_close_that_leaked_the_engine_opens_nothing),
            trial!(an_instance_closed_inside_its_editor_s_open_is_left_alone),
            trial!(each_view_has_an_editor_of_its_own_and_the_first_is_the_one_made_at_open),
            trial!(a_plugin_that_makes_no_editor_offers_no_view),
            trial!(an_initialize_and_an_uninitialize_from_another_thread_run_on_the_main_thread),
            trial!(
                an_initialize_from_another_thread_is_refused_when_the_main_thread_never_takes_it
            ),
            trial!(a_change_of_the_protocol_notifies_on_the_thread_that_made_the_call),
        ]
    }

    thread_local! {
        /// The editors' calls, on this thread, which is the main thread.
        static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        /// The view that each editor opened in, by its address.
        static PARENTS: RefCell<Vec<*mut c_void>> = const { RefCell::new(Vec::new()) };
        /// The host that a [`Closing`] editor drops inside its open.
        static CLOSING: RefCell<Option<TestHost<Closer>>> = const { RefCell::new(None) };
    }

    /// Takes the editors' calls since the last call.
    fn calls() -> Vec<String> {
        CALLS.take()
    }

    fn record(call: String) {
        CALLS.with_borrow_mut(|calls| calls.push(call));
    }

    /// Returns the view that `parent` names, which an editor opens in.
    #[allow(
        unsafe_code,
        reason = "the host's view comes as a pointer, which only an unsafe call reads"
    )]
    fn view_in(parent: &ParentWindow) -> Result<Retained<NSView>, Box<dyn Error>> {
        let handle = parent
            .window_handle()
            .map_err(|error| format!("no handle: {error:?}"))?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return Err("not a view".into());
        };
        // SAFETY: an AppKit handle's pointer is an `NSView`, which the
        // `ParentWindow` holds through the open, on the main thread.
        let view = unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>()) };
        Ok(view.ok_or("a null view")?)
    }

    /// An editor that records each of its calls. Like the page's WebView, it
    /// opens only in a view that is in a window, and holds that view until it
    /// closes.
    #[derive(Default)]
    struct Recorder {
        parent: Option<Retained<NSView>>,
    }

    impl Editor for Recorder {
        fn size(&self) -> Size {
            Size {
                width: 320,
                height: 200,
            }
        }

        fn open(&mut self, parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
            let view = view_in(parent)?;
            if view.window().is_none() {
                return Err("the host's view is in no window".into());
            }
            let address = Retained::as_ptr(&view).cast_mut().cast::<c_void>();
            PARENTS.with_borrow_mut(|parents| parents.push(address));
            self.parent = Some(view);
            record("open".to_owned());
            Ok(())
        }

        fn close(&mut self) {
            self.parent = None;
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
            Some(Box::new(Recorder::default()))
        }
    }

    /// An effect that takes MIDI, so the component has a protocol to report.
    struct Hearing;

    impl Plugin for Hearing {
        const INFO: PluginInfo = PluginInfo {
            name: "Hearing",
            id: "dev.hapto.au-hearing",
            au_codes: AuCodes {
                subtype: *b"hear",
                manufacturer: *b"Hapt",
            },
            midi_input: true,
            ..Viewed::INFO
        };
        type Params = ();
        type Processor = Silent;

        fn new(_: (), _: Parts) -> Self {
            Hearing
        }

        fn activate(&mut self, _: &ProcessSetup) -> Silent {
            record("activate".to_owned());
            Silent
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

    /// An editor that refuses every open, at the [`Recorder`]'s size.
    struct Refusing;

    impl Editor for Refusing {
        fn size(&self) -> Size {
            Recorder::default().size()
        }

        fn open(&mut self, _parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
            record("refused".to_owned());
            Err("refused".into())
        }

        fn close(&mut self) {}
        fn set_size(&mut self, _size: Size) {}
        fn set_scale(&mut self, _scale: f64) {}
        fn tick(&mut self) {}
    }

    /// An effect whose editor refuses to open.
    struct Refuser;

    impl Plugin for Refuser {
        const INFO: PluginInfo = PluginInfo {
            name: "Refuser",
            id: "dev.hapto.au-refuser",
            ..Viewed::INFO
        };
        type Params = ();
        type Processor = Silent;

        fn new(_: (), _: Parts) -> Self {
            Refuser
        }

        fn activate(&mut self, _: &ProcessSetup) -> Silent {
            Silent
        }

        fn editor(&mut self, _parts: &EditorParts) -> Option<Box<dyn Editor>> {
            Some(Box::new(Refusing))
        }
    }

    /// An editor whose open closes its instance, as a host may from inside a
    /// run loop that a WebView's start-up runs, and then refuses.
    struct Closing;

    impl Editor for Closing {
        fn size(&self) -> Size {
            Recorder::default().size()
        }

        fn open(&mut self, _parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
            drop(CLOSING.take());
            record("open".to_owned());
            Err("refused after the instance closed".into())
        }

        fn close(&mut self) {
            record("close".to_owned());
        }

        fn set_size(&mut self, _size: Size) {}
        fn set_scale(&mut self, _scale: f64) {}
        fn tick(&mut self) {}
    }

    /// An effect whose editor closes its instance while it opens.
    struct Closer;

    impl Plugin for Closer {
        const INFO: PluginInfo = PluginInfo {
            name: "Closer",
            id: "dev.hapto.au-closer",
            ..Viewed::INFO
        };
        type Params = ();
        type Processor = Silent;

        fn new(_: (), _: Parts) -> Self {
            Closer
        }

        fn activate(&mut self, _: &ProcessSetup) -> Silent {
            Silent
        }

        fn editor(&mut self, _parts: &EditorParts) -> Option<Box<dyn Editor>> {
            Some(Box::new(Closing))
        }
    }

    /// The editor's own size, in points.
    const SIZE: NSSize = NSSize::new(320.0, 200.0);

    /// Returns a view that `host` makes and puts in a window, and checks that
    /// its editor opened there and not before, in the child view that fills
    /// it.
    fn view_of(host: &TestHost<Viewed>) -> (Retained<NSView>, HiddenWindow) {
        let view = host.view(SIZE).expect("a view");
        assert_eq!(PARENTS.with_borrow(Vec::len), 0, "no editor in no window");
        let window = HiddenWindow::new(&view).expect("a window");
        let parent = PARENTS.with_borrow_mut(Vec::pop);
        let page = view.subviews().firstObject().expect("the page's view");
        let address = Retained::as_ptr(&page).cast_mut().cast::<c_void>();
        assert_eq!(
            parent,
            Some(address),
            "the editor opened in the page's view"
        );
        assert_eq!(view.frame().size, SIZE, "the editor's size");
        assert_eq!(page.frame().size, SIZE, "the page's view fills the view");
        (view, window)
    }

    fn a_view_opens_the_editor_passes_it_the_host_s_sizes_and_closes_it_when_freed() {
        let host = TestHost::<Viewed>::new();
        assert_eq!(calls(), ["made"], "at Open");
        let freed = autoreleasepool(|_| {
            let (view, window) = view_of(&host);
            assert_eq!(calls(), ["size 320x200", "open"]);
            view.setFrameSize(NSSize::new(400.4, 299.6));
            assert_eq!(calls(), ["size 400x300"], "in whole points");
            let page = view.subviews().firstObject().expect("the page's view");
            // AppKit rounds the size that it gives a child view.
            let size = page.frame().size;
            assert!(
                (size.width - 400.4).abs() < 1.0 && (size.height - 299.6).abs() < 1.0,
                "the page's view follows the view: {size:?}"
            );
            let weak = Weak::from_retained(&view);
            drop((window, view, page));
            weak
        });
        // The editor holds the view that it opened in, as the WebView does,
        // and that hold doesn't keep the view itself alive.
        assert!(freed.load().is_none(), "the view was freed");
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
            let window = HiddenWindow::new(&view).expect("a window");
            assert_eq!(calls(), ["size 320x200", "open"], "opened in the window");
            drop((window, view));
        });
        assert_eq!(calls(), ["close"]);
    }

    fn a_view_that_moves_to_another_window_keeps_its_editor_and_tells_it_its_size() {
        let host = TestHost::<Viewed>::new();
        calls();
        autoreleasepool(|_| {
            let (view, first) = view_of(&host);
            assert_eq!(calls(), ["size 320x200", "open"]);
            let second = HiddenWindow::new(&view).expect("another window");
            assert_eq!(calls(), ["size 320x200"], "the same editor, told again");
            drop((first, second, view));
        });
        assert_eq!(calls(), ["close"]);
    }

    /// The page's WebView doesn't place itself while its view is in no
    /// window, so it takes a size that came then once the view is back in
    /// one.
    fn a_view_out_of_its_window_keeps_its_editor_and_is_placed_again_when_it_returns() {
        let host = TestHost::<Viewed>::new();
        calls();
        autoreleasepool(|_| {
            let (view, window) = view_of(&host);
            assert_eq!(calls(), ["size 320x200", "open"]);
            drop(window);
            assert!(view.window().is_none(), "out of its window");
            assert_eq!(calls(), Vec::<String>::new(), "still open");
            view.setFrameSize(NSSize::new(500.0, 300.0));
            assert_eq!(calls(), ["size 500x300"], "told at once");
            let again = HiddenWindow::new(&view).expect("a window again");
            assert_eq!(calls(), ["size 500x300"], "and again in the window");
            drop((again, view));
        });
        assert_eq!(calls(), ["close"]);
    }

    fn an_editor_that_fails_to_open_in_the_window_counts_a_fault() {
        let host = TestHost::<Refuser>::new();
        autoreleasepool(|_| {
            let view = host.view(SIZE).expect("a view, before the editor opens");
            assert_eq!(calls(), Vec::<String>::new(), "nothing refused yet");
            let window = HiddenWindow::new(&view).expect("a window");
            assert_eq!(calls(), ["refused"]);
            host.expect_faults(1);
            assert_eq!(host.faults(), 1, "the refusal, counted once");
            assert!(view.subviews().firstObject().is_some(), "the view stays");
            drop((window, view));
        });
    }

    fn closing_the_instance_closes_the_editor_of_a_view_that_the_host_still_holds() {
        autoreleasepool(|_| {
            let host = TestHost::<Viewed>::new();
            let (view, window) = view_of(&host);
            assert_eq!(calls(), ["made", "size 320x200", "open"]);
            drop(host);
            assert_eq!(calls(), ["close"], "as the instance went");
            view.setFrameSize(NSSize::new(640.0, 400.0));
            drop((window, view));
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
            let window = HiddenWindow::new(&view).expect("a window");
            assert_eq!(calls(), Vec::<String>::new(), "no editor opened");
            assert_eq!(PARENTS.with_borrow(Vec::len), 0, "nothing opened");
            drop((window, view));
        });
        assert_eq!(calls(), Vec::<String>::new(), "nothing more");
    }

    /// A `Close` on another thread can't take the engine's main thread, so
    /// the engine leaks and marks no slot.
    #[allow(
        unsafe_code,
        reason = "the test closes the instance through AudioToolbox on another thread"
    )]
    fn a_view_put_in_a_window_after_a_close_that_leaked_the_engine_opens_nothing() {
        autoreleasepool(|_| {
            let host = TestHost::<Viewed>::new();
            let view = host.view(SIZE).expect("a view");
            let unit = host.unit() as usize;
            let status = std::thread::scope(|scope| {
                scope
                    .spawn(move || {
                        // SAFETY: the open instance, closed once, here.
                        unsafe {
                            objc2_audio_toolbox::AudioComponentInstanceDispose(
                                unit as objc2_audio_toolbox::AudioComponentInstance,
                            )
                        }
                    })
                    .join()
                    .expect("the other thread")
            });
            assert_eq!(status, 0, "AudioToolbox closed it");
            // The instance is gone, so the host has nothing left to check
            // or close.
            std::mem::forget(host);
            assert_eq!(calls(), ["made"]);
            let window = HiddenWindow::new(&view).expect("a window");
            assert_eq!(calls(), Vec::<String>::new(), "no editor opened");
            drop((window, view));
        });
        assert_eq!(calls(), Vec::<String>::new(), "nothing more");
    }

    /// The editor's refusal after the close is counted on no engine, because
    /// the close may have freed it.
    fn an_instance_closed_inside_its_editor_s_open_is_left_alone() {
        autoreleasepool(|_| {
            let host = TestHost::<Closer>::new();
            let view = host.view(SIZE).expect("a view");
            CLOSING.set(Some(host));
            let window = HiddenWindow::new(&view).expect("a window");
            assert_eq!(calls(), ["open"], "the open, which closed the instance");
            assert!(CLOSING.with_borrow(Option::is_none), "the instance closed");
            drop((window, view));
        });
        assert_eq!(calls(), Vec::<String>::new(), "nothing more");
    }

    fn each_view_has_an_editor_of_its_own_and_the_first_is_the_one_made_at_open() {
        let host = TestHost::<Viewed>::new();
        autoreleasepool(|_| {
            // The first view is freed as this pool drains.
            let second = autoreleasepool(|_| {
                let first = view_of(&host);
                assert_eq!(calls(), ["made", "size 320x200", "open"]);
                let second = view_of(&host);
                assert_eq!(calls(), ["made", "size 320x200", "open"], "a new one");
                drop(first);
                second
            });
            assert_eq!(calls(), ["close"], "the first's");
            let (view, window) = second;
            view.setFrameSize(NSSize::new(500.0, 300.0));
            assert_eq!(calls(), ["size 500x300"], "the second's own");
            drop((window, view));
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
    fn from_another_thread<P: Plugin, R: Send>(
        host: &TestHost<P>,
        call: impl FnOnce() -> R + Send,
    ) -> R {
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

    /// Records the thread that a property listener is called on, in the list
    /// at `data`.
    #[allow(
        unsafe_code,
        reason = "the list comes as a pointer, which only an unsafe call reads"
    )]
    unsafe extern "C-unwind" fn heard_on(
        data: NonNull<c_void>,
        _unit: AudioComponentInstance,
        _property: u32,
        _scope: u32,
        _element: u32,
    ) {
        // SAFETY: the test's own list, which outlives the instance.
        let threads = unsafe { data.cast::<Mutex<Vec<ThreadId>>>().as_ref() };
        threads
            .lock()
            .expect("the list")
            .push(std::thread::current().id());
    }

    /// The host set no protocol, so the one that the component reports changes
    /// at both calls.
    #[allow(unsafe_code, reason = "a listener is added with a data pointer")]
    fn a_change_of_the_protocol_notifies_on_the_thread_that_made_the_call() {
        let threads = Mutex::new(Vec::<ThreadId>::new());
        let host = TestHost::<Hearing>::new();
        host.feed().expect("the input fed");
        // SAFETY: an open instance, and a list that outlives it.
        let status = unsafe {
            AudioUnitAddPropertyListener(
                host.unit(),
                kAudioUnitProperty_AudioUnitMIDIProtocol,
                Some(heard_on),
                NonNull::from(&threads).cast::<c_void>().as_ptr(),
            )
        };
        assert_eq!(status, 0);
        let handle = host.handle();
        let caller = from_another_thread(&host, move || {
            handle.initialize().expect("initialized");
            handle.uninitialize().expect("uninitialized");
            std::thread::current().id()
        });
        assert_eq!(calls(), ["activate"], "on this thread, the main one");
        assert_eq!(*threads.lock().expect("the list"), [caller, caller]);
    }
}
