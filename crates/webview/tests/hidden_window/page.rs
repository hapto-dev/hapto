//! The page tests and the probes that they open, which `main.rs` runs.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use exporter::{Host, expect_faults, level, turn, view};
use hapto_host::layout::{AnyLayout, Width};
use hapto_host::vst3::HiddenWindow;
use hapto_host::{
    AuCodes, Block, Category, Commands, Editor, EditorParts, Parts, Plugin, PluginInfo,
    ProcessSetup, Processor, Size, Status, ValueFields, Values,
};
use hapto_params::{Declarer, Float, FloatDecl, Params, Value};
use hapto_webview::{Asset, Page, Panel};
use libtest_mimic::Trial;

/// A page that speaks the protocol by hand, as `@hapto/page`'s client does:
/// it listens, sends `ready`, and once the snapshot arrives reports the
/// level and the label in it through a command, sets the level to 0.75 and
/// the label to "Page". Then it tries to leave for another address and,
/// still there a moment later, reports that it stayed. It reports each
/// label the native side sends it after the snapshot. After a click it
/// reports whether it has the focus, and a click on its right part gives the
/// keyboard back, as `@hapto/page`'s transport does after a click on a control
/// that needs no keys. It gives the keyboard back too when the native side
/// sets the label to "hand back", for a test that sends no clicks.
const PAGE: &[Asset] = &[Asset {
    path: "index.html",
    bytes: br#"<!doctype html>
<html><body><p>page</p><script>
  const send = (message) => window.ipc.postMessage(JSON.stringify(message));
  const handBack = () => window.ipc.postMessage('{"shell":"releaseKeys"}');
  let call = 0;
  const seen = (text) => send({ type: "invoke", call: ++call, command: "seen", args: { text } });
  window.__hapto = {
    receive(text) {
      const message = JSON.parse(text);
      if (message.type === "snapshot") {
        seen(message.params[0].text);
        seen(`label ${message.values[0].value}`);
        send({ type: "set", param: "level", normalized: 0.75 });
        send({ type: "setValue", key: "label", value: "Page" });
        location.href = "http://127.0.0.1:9/";
        setTimeout(() => seen("stayed"), 300);
      }
      if (message.type === "value") {
        seen(`label ${message.state.value}`);
        if (message.state.value === "hand back") handBack();
      }
    },
  };
  const focus = (when) => setTimeout(() => seen(`${when}: focus ${document.hasFocus()}`), 200);
  addEventListener("mousedown", (event) => event.clientX <= 300 && focus("clicked"), true);
  addEventListener("mouseup", (event) => {
    if (event.clientX > 300) {
      handBack();
      focus("handed back");
    }
  });
  send({ type: "ready", protocol: 9 });
</script></body></html>"#,
}];

thread_local! {
    /// What the page reported it saw.
    static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The label of the last probe made, as the test writes it natively.
    static LABEL: RefCell<Option<Value<String>>> = const { RefCell::new(None) };
}

struct ProbeParams {
    #[expect(
        dead_code,
        reason = "declared for the host and the page; read through the host"
    )]
    level: Float,
}

impl Params for ProbeParams {
    fn declare(p: &mut Declarer) -> Self {
        ProbeParams {
            level: p.add(FloatDecl::new("level", "Level", 0.0..=100.0, 50.0).with_unit("%")),
        }
    }
}

struct Through;

impl Processor for Through {
    type Layout = AnyLayout;

    fn process(&mut self, _block: Block<'_, AnyLayout>) -> Status {
        Status::Continue
    }
}

/// The probe's one value, which its page shows and writes.
#[derive(ValueFields)]
struct ProbeValues {
    label: Value<String>,
}

struct Probe {
    values: ProbeValues,
}

#[hapto_host::commands]
impl Probe {
    /// Keeps what the page reports it saw.
    fn seen(&mut self, text: String) {
        SEEN.with(|seen| seen.borrow_mut().push(text));
    }
}

impl Plugin for Probe {
    const INFO: PluginInfo = PluginInfo {
        name: "Hapto WebView Probe",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.webview-probe",
        vst3_class_id: [9; 16],
        au_codes: AuCodes {
            subtype: *b"wvpr",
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
    const COMMANDS: Commands<Self> = Commands::methods();
    const VALUES: Values = Values::fields::<ProbeValues>();
    type Params = ProbeParams;
    type Processor = Through;

    fn new(_params: ProbeParams, parts: Parts) -> Self {
        let label = Value::new(String::from("Init"), parts.set());
        LABEL.with(|shared| *shared.borrow_mut() = Some(label.clone()));
        Probe {
            values: ProbeValues { label },
        }
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }

    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        Page::new(parts, PAGE)
            .with_size(Size {
                width: 400,
                height: 300,
            })
            .values(&self.values)
            .into_editor()
    }
}

/// A plugin whose page cannot start: a file stands where its data folder
/// would be, so the editor can't make the engine's folder in it.
struct Unstartable;

impl Plugin for Unstartable {
    const INFO: PluginInfo = PluginInfo {
        name: "Hapto WebView Probe That Cannot Start",
        id: "dev.hapto.webview-probe-unstartable",
        vst3_class_id: [10; 16],
        au_codes: AuCodes {
            subtype: *b"wvpu",
            manufacturer: *b"Hapt",
        },
        ..Probe::INFO
    };
    type Params = ProbeParams;
    type Processor = Through;

    fn new(_params: ProbeParams, _parts: Parts) -> Self {
        Unstartable
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }

    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        Page::new(parts, PAGE).into_editor()
    }
}

/// A file where a plugin's WebView data folder would be made, removed
/// when dropped.
struct Blocker(PathBuf);

impl Blocker {
    fn new(id: &str) -> Self {
        let path = hapto_host::data_folder(id).expect("the user's data folder");
        // On a new account, such as a CI runner's, the folder that holds the
        // plugins' data folders may not exist yet.
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the folder that holds the data folders");
        }
        std::fs::write(&path, b"").expect("a file where the data folder would be");
        Blocker(path)
    }
}

impl Drop for Blocker {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The editor through the VST3 exporter, as a host drives it.
mod exporter {
    use hapto_host::Plugin;
    use hapto_host::vst3::{TestHost, TestView};
    use raw_window_handle::HasWindowHandle;

    pub(crate) type Host<P> = TestHost<P>;

    /// The plugin's view, as the host asked for it.
    pub(crate) struct View(TestView);

    /// Returns the view of `host`'s plugin. On Linux its page opens in the
    /// helper that Cargo builds for this test with `--features helper`.
    pub(crate) fn view<P: Plugin>(host: &Host<P>) -> View {
        #[cfg(target_os = "linux")]
        hapto_webview::set_helper(env!("CARGO_BIN_EXE_hapto-webview-helper").into());
        View(host.view().expect("an editor"))
    }

    impl View {
        /// Attaches the view to `window`.
        pub(crate) fn open(&self, window: &impl HasWindowHandle) -> Result<(), String> {
            self.0
                .attach(window)
                .map_err(|refused| format!("{refused:?}"))
        }

        /// Resizes the view, as a host does when its window resizes.
        #[cfg(target_os = "macos")]
        pub(crate) fn resize(&self, width: i32, height: i32) -> Result<(), String> {
            self.0
                .resize(width, height)
                .map_err(|refused| format!("{refused:?}"))
        }

        /// Removes the view from its window.
        pub(crate) fn close(&self) {
            assert_eq!(self.0.remove(), Ok(()));
        }
    }

    /// Runs this thread's message loop for about 10 ms, as a host's would,
    /// because `pump_until`'s check returns true at its second call.
    pub(crate) fn turn<P: Plugin>(host: &Host<P>) {
        let mut asked = false;
        host.pump_until(|| std::mem::replace(&mut asked, true));
    }

    /// Says that `count` faults of `host`'s plugin are expected.
    pub(crate) fn expect_faults<P: Plugin>(host: &Host<P>, count: u64) {
        host.expect_faults(count);
    }

    /// Returns the plugin's level, as the host reads it.
    pub(crate) fn level<P: Plugin>(host: &Host<P>) -> f64 {
        let id = hapto_params::host_id("level");
        host.plain(id, host.normalized(id))
    }
}

/// Ticks `hosts` and runs one turn of this thread's loop until `done` holds,
/// for at most `patience`, and returns whether it holds.
fn until(hosts: &[Host<Probe>], patience: Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + patience;
    while Instant::now() < end {
        for host in hosts {
            host.tick();
        }
        if done() {
            return true;
        }
        turn(&hosts[0]);
    }
    done()
}

/// Ticks `hosts` and runs this thread's loop for `time`.
fn tick_for(hosts: &[Host<Probe>], time: Duration) {
    until(hosts, time, || false);
}

/// Keeps the editors open, ticking, for 20 seconds when `HAPTO_HOLD_OPEN`
/// is set: time to read their processes and memory from outside.
fn hold_open(hosts: &[Host<Probe>]) {
    if std::env::var_os("HAPTO_HOLD_OPEN").is_some() {
        tick_for(hosts, Duration::from_secs(20));
    }
}

/// What the pages reported, in order.
fn seen() -> Vec<String> {
    SEEN.with(|seen| seen.borrow().clone())
}

/// Whether the pages reported `text`.
fn has_seen(text: &str) -> bool {
    SEEN.with(|seen| seen.borrow().iter().any(|seen| seen == text))
}

/// The label of the last probe made.
fn label() -> Value<String> {
    LABEL.with(|label| label.borrow().clone().expect("a probe was made"))
}

/// Returns the test `name`, which runs `test`. It opens a real web engine, so
/// it is ignored in a normal run. A runner thread may run several tests, so
/// each starts with no report of an earlier page, no probe, and on Windows no
/// `WM_QUIT` that a failed test left.
fn page(name: &str, test: fn()) -> Trial {
    Trial::test(name, move || {
        SEEN.with(|seen| seen.borrow_mut().clear());
        LABEL.with(|label| label.borrow_mut().take());
        #[cfg(windows)]
        let _ = starting::takes_quit();
        test();
        Ok(())
    })
    .with_ignored_flag(true)
}

/// Returns the page test that runs the function `$test`, named after it.
macro_rules! page {
    ($test:ident) => {
        page(stringify!($test), $test)
    };
}

/// Returns the tests.
pub(crate) fn trials() -> Vec<Trial> {
    vec![
        page!(a_page_in_a_hidden_window_is_answered_and_its_set_reaches_the_parameter),
        page!(a_page_whose_data_folder_cant_be_made_fails_to_open_and_shows_nothing),
        page!(a_panel_s_page_reaches_its_tool_and_stays_on_its_page),
        page!(a_page_has_the_size_that_it_was_opened_and_placed_with),
        page!(sixteen_editors_open_in_one_process),
        #[cfg(windows)]
        page!(a_page_whose_host_s_window_closes_as_it_starts_fails_to_open),
        #[cfg(windows)]
        page!(a_quit_as_a_page_starts_still_reaches_the_host_s_loop),
        #[cfg(windows)]
        page!(a_page_opens_in_a_window_of_another_dpi_awareness),
        #[cfg(target_os = "macos")]
        page!(a_page_opens_only_in_a_view_in_a_window),
        #[cfg(target_os = "macos")]
        page!(the_hand_back_makes_the_host_s_view_the_first_responder),
        #[cfg(target_os = "linux")]
        page!(a_page_in_a_mapped_window_draws_its_pixels),
        #[cfg(target_os = "linux")]
        page!(a_key_over_the_page_reaches_the_host_unless_the_page_holds_the_keyboard),
        #[cfg(target_os = "linux")]
        page!(a_page_smaller_than_gtk_s_default_keeps_its_size),
        #[cfg(target_os = "linux")]
        Trial::test(
            stringify!(the_helper_is_built_under_the_name_that_the_editor_looks_for),
            || {
                the_helper_is_built_under_the_name_that_the_editor_looks_for();
                Ok(())
            },
        ),
    ]
}

fn a_page_in_a_hidden_window_is_answered_and_its_set_reaches_the_parameter() {
    let host = Host::<Probe>::new();
    let window = HiddenWindow::new().expect("a window");
    let view = view(&host);
    let started = Instant::now();
    assert_eq!(view.open(&window), Ok(()));
    let opened = started.elapsed();
    assert_eq!(
        window.shown_children(),
        1,
        "the WebView shows once it started"
    );
    let hosts = [host];
    let answered = until(&hosts, Duration::from_secs(30), || {
        level(&hosts[0]) == 75.0 && has_seen("label Page") && has_seen("stayed")
    });
    println!(
        "open returned after {} ms; the page's set arrived after {} ms",
        opened.as_millis(),
        started.elapsed().as_millis()
    );
    assert!(
        answered,
        "the page's set, its value's answer or its stay never arrived"
    );
    hold_open(&hosts);
    // The snapshot held the label, the page's write reached it and was
    // answered, and the page's navigation was cancelled, so it stayed to
    // say so.
    assert_eq!(seen()[..2], ["50.00 %", "label Init"]);
    assert_eq!(label().get(), "Page");
    // The plugin renames itself: the next tick tells the page.
    label().set(String::from("Native"));
    let heard = until(&hosts, Duration::from_secs(10), || has_seen("label Native"));
    assert!(heard, "the page never heard the plugin's rename");
    let first = seen();
    assert_eq!(first.len(), 5, "{first:?}");
    view.close();
    // Closed: ticks reach no page.
    label().set(String::from("Closed"));
    tick_for(&hosts, Duration::from_millis(200));
    assert_eq!(seen().len(), 5);
    // Opened again: a new page asks for its snapshot and reports it.
    assert_eq!(view.open(&window), Ok(()));
    let reopened = until(&hosts, Duration::from_secs(30), || {
        seen().len() == 9 && seen().iter().filter(|seen| *seen == "stayed").count() == 2
    });
    assert!(reopened, "the reopened page never reported: {:?}", seen());
    assert_eq!(seen()[5..7], ["75.00 %", "label Closed"]);
    view.close();
    assert_eq!(window.shown_children(), 0, "closed, it left nothing");
    drop(view);
}

fn a_page_whose_data_folder_cant_be_made_fails_to_open_and_shows_nothing() {
    let _blocker = Blocker::new(Unstartable::INFO.id);
    let host = Host::<Unstartable>::new();
    let window = HiddenWindow::new().expect("a window");
    let view = view(&host);
    assert!(
        view.open(&window).is_err(),
        "the WebView has no data folder"
    );
    expect_faults(&host, 1);
    assert_eq!(window.shown_children(), 0);
    drop(view);
}

/// A tool's page, as the dev host's bar is: it posts as it loads, tries to
/// leave for another address, and, still there a moment later, posts that
/// it stayed.
const PANEL_PAGE: &[Asset] = &[Asset {
    path: "index.html",
    bytes: br#"<!doctype html>
<html><body><p>panel</p><script>
  window.ipc.postMessage("loaded");
  location.href = "http://127.0.0.1:9/";
  setTimeout(() => window.ipc.postMessage("stayed"), 300);
</script></body></html>"#,
}];

fn a_panel_s_page_reaches_its_tool_and_stays_on_its_page() {
    #[cfg(target_os = "linux")]
    hapto_webview::set_helper(env!("CARGO_BIN_EXE_hapto-webview-helper").into());
    // A host's turn runs this thread's loop, which WebView2 needs.
    let host = Host::<Probe>::new();
    let window = HiddenWindow::new().expect("a window");
    // One folder for every run, because on macOS its path names a WebKit
    // store, which outlives the folder.
    let folder = std::env::temp_dir().join("hapto-panel-test");
    let size = Size {
        width: 320,
        height: 200,
    };
    let panel = Panel::open(&window, PANEL_PAGE, size, 1.0, &folder).expect("the panel opens");
    let mut posted = Vec::new();
    let end = Instant::now() + Duration::from_secs(30);
    while posted.len() < 2 && Instant::now() < end {
        posted.extend(panel.poll().expect("the page is there"));
        turn(&host);
    }
    drop(panel);
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(posted, ["loaded", "stayed"]);
}

/// A page that posts its size as it loads and each time that it changes.
const SIZE_PAGE: &[Asset] = &[Asset {
    path: "index.html",
    bytes: br#"<!doctype html>
<html><body><script>
  const post = () => window.ipc.postMessage(`${innerWidth} by ${innerHeight}`);
  addEventListener("resize", post);
  post();
</script></body></html>"#,
}];

fn a_page_has_the_size_that_it_was_opened_and_placed_with() {
    #[cfg(target_os = "linux")]
    hapto_webview::set_helper(env!("CARGO_BIN_EXE_hapto-webview-helper").into());
    // A host's turn runs this thread's loop, which WebView2 needs.
    let host = Host::<Probe>::new();
    let window = HiddenWindow::new().expect("a window");
    // A folder of its own, because a folder has one page.
    let folder = std::env::temp_dir().join("hapto-panel-size-test");
    let size = |width, height| Size { width, height };
    // Two scales, so that the screen's own can't be right for both.
    let panel =
        Panel::open(&window, SIZE_PAGE, size(320, 240), 1.5, &folder).expect("the panel opens");
    let last = |expected: &str| {
        let mut last = String::new();
        let end = Instant::now() + Duration::from_secs(30);
        while last != expected && Instant::now() < end {
            if let Some(posted) = panel.poll().expect("the page is there").pop() {
                last = posted;
            }
            turn(&host);
        }
        last
    };
    assert_eq!(last("320 by 240"), "320 by 240", "as it opened");
    panel.place(size(240, 200), 1.25);
    assert_eq!(last("240 by 200"), "240 by 200", "as it was placed");
    drop(panel);
    let _ = std::fs::remove_dir_all(&folder);
}

fn sixteen_editors_open_in_one_process() {
    let hosts: Vec<Host<Probe>> = (0..16).map(|_| Host::<Probe>::new()).collect();
    let windows: Vec<HiddenWindow> = (0..16)
        .map(|_| HiddenWindow::new().expect("a window"))
        .collect();
    let views: Vec<_> = hosts.iter().map(view).collect();
    let started = Instant::now();
    for (view, window) in views.iter().zip(&windows) {
        assert_eq!(view.open(window), Ok(()));
    }
    let opened = started.elapsed();
    let answered = until(&hosts, Duration::from_secs(60), || {
        hosts.iter().all(|host| level(host) == 75.0)
    });
    println!(
        "sixteen opens returned after {} ms; every page's set arrived after {} ms",
        opened.as_millis(),
        started.elapsed().as_millis()
    );
    assert!(answered, "not every page's set reached its parameter");
    hold_open(&hosts);
    for view in &views {
        view.close();
    }
}

/// A page's start runs the host's message loop on Windows, so a player who
/// closes the editor at once closes its window inside the open.
#[cfg(windows)]
fn a_page_whose_host_s_window_closes_as_it_starts_fails_to_open() {
    let host = Host::<Probe>::new();
    let view = view(&host);
    // On a busy computer a start may be over before the close comes.
    let closed_in_time = (0..20).find_map(|_| {
        let window = HiddenWindow::new().expect("a window");
        let opened = starting::close_meanwhile(&window, || view.open(&window));
        if opened.is_none() {
            view.close();
        }
        opened
    });
    let opened = closed_in_time.expect("one close of twenty comes in time");
    assert!(opened.is_err(), "the page has no window to be in");
    expect_faults(&host, 1);
    let next = HiddenWindow::new().expect("a window");
    assert_eq!(
        view.open(&next),
        Ok(()),
        "the player opens the editor again"
    );
    view.close();
}

/// A host that quits posts `WM_QUIT`, which its own loop ends at.
#[cfg(windows)]
fn a_quit_as_a_page_starts_still_reaches_the_host_s_loop() {
    let host = Host::<Probe>::new();
    let view = view(&host);
    let window = HiddenWindow::new().expect("a window");
    starting::post_quit();
    assert!(view.open(&window).is_err(), "the page doesn't start");
    expect_faults(&host, 1);
    assert!(starting::takes_quit(), "the host's loop never ends");
}

/// A host may open its plugins' windows at another DPI awareness than its
/// thread's, as one that has Windows scale them does.
#[cfg(windows)]
fn a_page_opens_in_a_window_of_another_dpi_awareness() {
    let window = starting::per_monitor_aware(HiddenWindow::new).expect("a window");
    // A folder of its own, because WebView2 has one awareness for a folder.
    let folder = std::env::temp_dir().join("hapto-panel-awareness-test");
    let size = Size {
        width: 320,
        height: 240,
    };
    let panel = Panel::open(&window, PANEL_PAGE, size, 1.0, &folder).expect("the panel opens");
    assert_eq!(window.shown_children(), 1);
    drop(panel);
    let _ = std::fs::remove_dir_all(&folder);
}

/// What a Windows host does to its windows and its message loop around a
/// page's start.
#[cfg(windows)]
#[allow(unsafe_code, reason = "Win32 has only unsafe calls")]
mod starting {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant};

    use hapto_host::vst3::HiddenWindow;
    use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, EnumThreadWindows, GW_CHILD, GetWindow, GetWindowThreadProcessId,
        IsWindow, MSG, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage, PostThreadMessageW,
        WM_CLOSE, WM_QUIT,
    };
    use windows::core::BOOL;

    /// How long a browser may take to start on a busy computer.
    const PATIENCE: Duration = Duration::from_secs(30);

    /// Runs `open`, and closes `window` once the browser has made the page's
    /// own. Returns what `open` returned, or `None` if it returned before the
    /// window closed.
    ///
    /// # Panics
    ///
    /// Panics if `open` waits for [`PATIENCE`] after the close, and ends that
    /// wait with a `WM_QUIT`.
    pub(crate) fn close_meanwhile<T>(window: &HiddenWindow, open: impl FnOnce() -> T) -> Option<T> {
        let handle = window.window_handle().expect("the window's handle");
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            panic!("the test host's windows on Windows are Win32 windows");
        };
        let window = handle.hwnd.get();
        let (returned, waiting) = mpsc::channel();
        std::thread::scope(|scope| {
            let player = scope.spawn(move || {
                let window = HWND(window as _);
                let none = (WPARAM(0), LPARAM(0));
                // SAFETY: the calls take a window's handle and a thread's id,
                // which the system checks, and a function of this module.
                unsafe {
                    let thread = GetWindowThreadProcessId(window, None);
                    let end = Instant::now() + PATIENCE;
                    while EnumThreadWindows(thread, Some(has_no_page), LPARAM(0)).as_bool() {
                        assert!(Instant::now() < end, "the browser made no window");
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    PostMessageW(Some(window), WM_CLOSE, none.0, none.1).expect("posted");
                    let by_itself =
                        waiting.recv_timeout(PATIENCE) != Err(RecvTimeoutError::Timeout);
                    if !by_itself {
                        PostThreadMessageW(thread, WM_QUIT, none.0, none.1).expect("posted");
                    }
                    by_itself
                }
            });
            let opened = open();
            // The thread may have panicked, which the join reports.
            let _ = returned.send(());
            let by_itself = player.join().expect("the player closed the window");
            assert!(by_itself, "the open waits for a page whose window is gone");
            // SAFETY: the system checks the handle.
            let closed = !unsafe { IsWindow(Some(HWND(window as _))) }.as_bool();
            closed.then_some(opened)
        })
    }

    /// Returns whether the top-level window `top` has no page in it. The
    /// page's window is inside one of WebView2's, and that is inside wry's.
    unsafe extern "system" fn has_no_page(top: HWND, _: LPARAM) -> BOOL {
        // SAFETY: the calls only read, and the system checks the handles.
        let page = unsafe {
            GetWindow(top, GW_CHILD)
                .and_then(|wry| GetWindow(wry, GW_CHILD))
                .and_then(|webview2| GetWindow(webview2, GW_CHILD))
        };
        page.is_err().into()
    }

    /// Posts a `WM_QUIT` to this thread, as a host that quits does.
    pub(crate) fn post_quit() {
        // SAFETY: the call takes a number and reaches this thread's own queue.
        unsafe { PostQuitMessage(0) };
    }

    /// Dispatches this thread's messages, as a host's loop does, until none is
    /// left or a `WM_QUIT` comes, and returns whether one came.
    pub(crate) fn takes_quit() -> bool {
        let mut message = MSG::default();
        // SAFETY: the calls write to and read a live message.
        unsafe {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return true;
                }
                DispatchMessageW(&message);
            }
        }
        false
    }

    /// Runs `make` with this thread aware of each monitor's DPI, which the
    /// windows that it makes then are too. The test's process isn't.
    pub(crate) fn per_monitor_aware<T>(make: impl FnOnce() -> T) -> T {
        // SAFETY: the call takes one of the system's own contexts.
        let before =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let made = make();
        // SAFETY: the context is the one that this thread had.
        unsafe { SetThreadDpiAwarenessContext(before) };
        made
    }
}

/// On macOS a page opens only in a host's view that is in a window, because
/// wry reads the window as it builds and places the page. A view inside
/// another one leaves the window with it, as a host's may before the host
/// shows it.
#[cfg(target_os = "macos")]
fn a_page_opens_only_in_a_view_in_a_window() {
    use hapto_host::vst3::ChildWindow;

    let host = Host::<Probe>::new();
    let view = view(&host);
    let window = HiddenWindow::new().expect("a window");
    let outer = ChildWindow::new(&window, 0, 0, 400, 300).expect("a view");
    let inner = ChildWindow::new(&outer, 0, 0, 400, 300).expect("a view inside it");
    assert_eq!(view.open(&inner), Ok(()));
    drop(outer);
    assert_eq!(
        view.resize(500, 400),
        Ok(()),
        "a page whose view left its window isn't placed, and the resize goes on"
    );
    view.close();
    assert!(
        view.open(&inner).is_err(),
        "a view in no window takes no page"
    );
    expect_faults(&host, 1);
}

/// The test makes the page's view the first responder, as a click on the page
/// does, and then sets the label that tells the page to give the keyboard
/// back.
#[cfg(target_os = "macos")]
fn the_hand_back_makes_the_host_s_view_the_first_responder() {
    let host = Host::<Probe>::new();
    let window = HiddenWindow::new().expect("a window");
    let view = view(&host);
    assert_eq!(view.open(&window), Ok(()));
    let hosts = [host];
    let answered = until(&hosts, Duration::from_secs(30), || has_seen("stayed"));
    assert!(answered, "the page never answered");
    keyboard::give_to_page(&window);
    label().set(String::from("hand back"));
    let handed = until(&hosts, Duration::from_secs(10), || {
        keyboard::is_with_host(&window)
    });
    assert!(handed, "the hand-back gives the host's view the keyboard");
    view.close();
}

/// The first responder of a hidden window on macOS, read and set through
/// AppKit.
#[cfg(target_os = "macos")]
mod keyboard {
    use hapto_host::vst3::HiddenWindow;
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};

    /// Returns the window's content view, which the page opens in.
    #[allow(
        unsafe_code,
        reason = "the test reads the host's view through the window's handle"
    )]
    fn host_view(window: &HiddenWindow) -> &NSView {
        let handle = window.window_handle().expect("the window's handle");
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            panic!("the test host's windows on macOS are AppKit views");
        };
        // SAFETY: an AppKit handle's pointer is an `NSView`, which `window`
        // keeps for as long as it lives, so the reference lasts no longer than
        // the borrow of `window`. The tests run on the main thread, where
        // AppKit's views are used.
        unsafe { handle.ns_view.cast::<NSView>().as_ref() }
    }

    /// Makes the page's view the window's first responder, as a click on the
    /// page does, and checks that the page took it.
    pub(crate) fn give_to_page(window: &HiddenWindow) {
        let view = host_view(window);
        let page = view.subviews().firstObject().expect("the page's view");
        let window = view.window().expect("a window");
        let taken = window.makeFirstResponder(Some(&page))
            && window
                .firstResponder()
                .is_some_and(|responder| std::ptr::addr_eq(&*responder, &*page));
        assert!(taken, "the page takes the keyboard");
    }

    /// Returns whether the host's view is the window's first responder.
    pub(crate) fn is_with_host(window: &HiddenWindow) -> bool {
        let view = host_view(window);
        view.window()
            .and_then(|window| window.firstResponder())
            .is_some_and(|responder| std::ptr::addr_eq(&*responder, view))
    }
}

/// The window that a page opens in, mapped through a connection to the X
/// server of the test's own, which reads the window's pixels back and sends
/// it input through XTest.
#[cfg(target_os = "linux")]
mod mapped {
    use std::sync::{Mutex, MutexGuard, PoisonError};
    use std::time::{Duration, Instant};

    use hapto_host::vst3::HiddenWindow;
    use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    use x11rb::connection::Connection as _;
    use x11rb::protocol::Event;
    use x11rb::protocol::xproto::{
        BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ChangeWindowAttributesAux, ConnectionExt as _,
        EventMask, ImageFormat, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT,
    };
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;

    /// The X keycode of a key, the letter A on a standard keyboard.
    const KEY: u8 = 38;

    /// Held while a test's window is mapped. Tests run at once, and each
    /// mapped window is at the screen's top left, so one would cover another.
    static SCREEN: Mutex<()> = Mutex::new(());

    pub(crate) struct Mapped {
        x: RustConnection,
        window: u32,
        root: u32,
        _screen: MutexGuard<'static, ()>,
    }

    impl Mapped {
        /// Maps `window` and selects the key presses that reach it, as a
        /// host's window does.
        pub(crate) fn new(window: &HiddenWindow) -> Mapped {
            let alone = SCREEN.lock().unwrap_or_else(PoisonError::into_inner);
            let handle = window.window_handle().expect("the window's handle");
            let RawWindowHandle::Xlib(xlib) = handle.as_raw() else {
                panic!("the test host's windows on Linux are X11 windows");
            };
            let window = u32::try_from(xlib.window).expect("an X11 window's id");
            let (x, screen) = x11rb::connect(None).expect("the X server");
            let root = x.setup().roots.get(screen).expect("the screen").root;
            let keys = ChangeWindowAttributesAux::new().event_mask(EventMask::KEY_PRESS);
            x.change_window_attributes(window, &keys)
                .expect("a request")
                .check()
                .expect("the window takes keys");
            x.map_window(window)
                .expect("a request")
                .check()
                .expect("the window maps");
            Mapped {
                x,
                window,
                root,
                _screen: alone,
            }
        }

        /// Returns how many of the pixels in the window's top left `width`
        /// by `height` are white.
        pub(crate) fn white(&self, width: u16, height: u16) -> usize {
            let image = self
                .x
                .get_image(ImageFormat::Z_PIXMAP, self.window, 0, 0, width, height, !0)
                .expect("a request")
                .reply()
                .expect("the window's pixels");
            let (pixels, _) = image.data.as_chunks::<4>();
            pixels
                .iter()
                .filter(|pixel| pixel.starts_with(&[0xff; 3]))
                .count()
        }

        /// Moves the pointer to `x`, `y` in the window.
        pub(crate) fn point_at(&self, x: i16, y: i16) {
            let at = self
                .x
                .translate_coordinates(self.window, self.root, x, y)
                .expect("a request")
                .reply()
                .expect("the window's place on the screen");
            self.fake(MOTION_NOTIFY_EVENT, 0, at.dst_x, at.dst_y);
        }

        /// Clicks where the pointer is.
        pub(crate) fn click(&self) {
            self.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
            self.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
        }

        /// Presses and releases a key, and returns whether the window got
        /// the press within `patience`, while `turn` keeps the editor going.
        pub(crate) fn key_reaches_the_window(
            &self,
            patience: Duration,
            mut turn: impl FnMut(),
        ) -> bool {
            while self.x.poll_for_event().expect("the X server").is_some() {}
            self.fake(KEY_PRESS_EVENT, KEY, 0, 0);
            self.fake(KEY_RELEASE_EVENT, KEY, 0, 0);
            let end = Instant::now() + patience;
            while Instant::now() < end {
                turn();
                while let Some(event) = self.x.poll_for_event().expect("the X server") {
                    if matches!(event, Event::KeyPress(press) if press.event == self.window) {
                        return true;
                    }
                }
            }
            false
        }

        fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
            self.x
                .xtest_fake_input(kind, detail, 0, self.root, x, y, 0)
                .expect("a request")
                .check()
                .expect("XTest takes the input");
        }
    }

    impl Drop for Mapped {
        /// Unmaps the window before the next test may map its own.
        fn drop(&mut self) {
            if let Ok(unmap) = self.x.unmap_window(self.window) {
                let _ = unmap.check();
            }
        }
    }
}

/// Opens a probe's page in a window that the test maps, and waits until the
/// page has answered. The window drops after the view and the mapping.
#[cfg(target_os = "linux")]
fn open_mapped() -> (
    [Host<Probe>; 1],
    exporter::View,
    mapped::Mapped,
    HiddenWindow,
) {
    let host = Host::<Probe>::new();
    let window = HiddenWindow::new().expect("a window");
    let mapped = mapped::Mapped::new(&window);
    let view = view(&host);
    assert_eq!(view.open(&window), Ok(()));
    let hosts = [host];
    let answered = until(&hosts, Duration::from_secs(30), || level(&hosts[0]) == 75.0);
    assert!(answered, "the page never answered");
    (hosts, view, mapped, window)
}

#[cfg(target_os = "linux")]
fn a_page_in_a_mapped_window_draws_its_pixels() {
    let (hosts, view, mapped, _window) = open_mapped();
    // The page is a line of text on WebKit's white background, so nearly
    // all of its area is white once it is drawn. A blank page, WebKitGTK's
    // known failure in virtual machines, leaves the window's own pixels
    // there instead.
    let drawn = until(&hosts, Duration::from_secs(10), || {
        mapped.white(400, 300) > 400 * 300 * 9 / 10
    });
    assert!(
        drawn,
        "only {} of the page's 120000 pixels are its white",
        mapped.white(400, 300)
    );
    view.close();
}

#[cfg(target_os = "linux")]
fn a_key_over_the_page_reaches_the_host_unless_the_page_holds_the_keyboard() {
    let (hosts, view, mapped, _window) = open_mapped();
    let turn = || tick_for(&hosts, Duration::from_millis(20));
    // What the test waits for comes at once when it works, but WebKit's first
    // start on a new machine, as on a CI runner, can take seconds.
    let wait = Duration::from_secs(10);
    mapped.point_at(200, 150);
    assert!(
        mapped.key_reaches_the_window(wait, turn),
        "before any click, a key over the page reaches the host"
    );
    mapped.click();
    let focused = until(&hosts, wait, || has_seen("clicked: focus true"));
    assert!(focused, "a click gives the page the focus: {:?}", seen());
    assert!(
        !mapped.key_reaches_the_window(Duration::from_millis(500), turn),
        "after a click, the page holds the keyboard"
    );
    mapped.point_at(350, 150);
    mapped.click();
    let released = until(&hosts, wait, || has_seen("handed back: focus false"));
    assert!(
        released,
        "the hand-back takes the focus off the page: {:?}",
        seen()
    );
    assert!(
        mapped.key_reaches_the_window(wait, turn),
        "after the hand-back, a key over the page reaches the host"
    );
    view.close();
}

/// GTK takes 200 pixels for each side of a window that asks for no size. The
/// fault came a few milliseconds after a change of size and not at each one,
/// so the test changes it many times and looks again a moment later. The sizes
/// are even, because an odd one isn't a whole number of units at GDK's scale of
/// 2.
#[cfg(target_os = "linux")]
fn a_page_smaller_than_gtk_s_default_keeps_its_size() {
    hapto_webview::set_helper(env!("CARGO_BIN_EXE_hapto-webview-helper").into());
    let host = Host::<Probe>::new();
    let window = HiddenWindow::new().expect("a window");
    // A folder of its own, because a folder has one page.
    let folder = std::env::temp_dir().join("hapto-panel-small-test");
    let size = |width, height| Size { width, height };
    let panel =
        Panel::open(&window, SIZE_PAGE, size(300, 36), 1.0, &folder).expect("the panel opens");
    let mut last = String::new();
    let mut wait = |time: Duration, expected: Option<&str>| {
        let end = Instant::now() + time;
        while expected != Some(last.as_str()) && Instant::now() < end {
            if let Some(posted) = panel.poll().expect("the page is there").pop() {
                last = posted;
            }
            turn(&host);
        }
        last.clone()
    };
    assert_eq!(
        wait(Duration::from_secs(30), Some("300 by 36")),
        "300 by 36"
    );
    for round in 0..20 {
        let (width, height) = (120 + 2 * round, 60 + 2 * round);
        panel.place(size(width, height), 1.0);
        let expected = format!("{width} by {height}");
        wait(Duration::from_secs(10), Some(&expected));
        let settled = wait(Duration::from_millis(50), None);
        assert_eq!(settled, expected, "in round {round}");
    }
    drop(panel);
    let _ = std::fs::remove_dir_all(&folder);
}

#[cfg(target_os = "linux")]
fn the_helper_is_built_under_the_name_that_the_editor_looks_for() {
    let built = std::path::Path::new(env!("CARGO_BIN_EXE_hapto-webview-helper"));
    assert_eq!(
        built.file_name(),
        Some(std::ffi::OsStr::new(hapto_webview::HELPER))
    );
}
