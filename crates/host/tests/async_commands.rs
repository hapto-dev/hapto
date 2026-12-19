//! A plugin's async commands, its handle and its channels, through the
//! standalone exporter's tick: a decode and keep flow with its progress, a
//! panic at each stage, the end of the instance mid-flow, a closure that a
//! thread of the plugin's own sends, and a channel whose page is gone.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::panic::{self, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use hapto_host::async_runtime::{self, spawn_blocking};
use hapto_host::ipc::{Channel, Reply};
use hapto_host::layout::Stereo;
use hapto_host::standalone::Standalone;
use hapto_host::{
    AuCodes, Block, Category, Commands, Driver, Editor, EditorParts, Ended, ParentWindow, Parts,
    Plugin, PluginHandle, PluginInfo, ProcessSetup, Processor, Size, Status,
};
use hapto_testkit::sync::{PATIENCE, wait_until};
use serde_json::value::RawValue;
use serde_json::{Value as Json, json};

thread_local! {
    /// The parts of the sampler's last editor, through which a test calls
    /// its commands as a page does.
    static PARTS: RefCell<Option<EditorParts>> = const { RefCell::new(None) };
    /// What the sampler did on the main thread, in order: what it kept and
    /// its idle.
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Whether the editor's parts said that a command runs, as a closure
    /// that a handle sent ran.
    static SEEN_IN_COMMAND: Cell<Option<bool>> = const { Cell::new(None) };
}

/// The gate that `outlive`'s blocking work waits behind, and the sender
/// through which it says what its `post` returned.
type Outlive = (Receiver<()>, Sender<Result<(), Ended>>);

/// What the test of `outlive` hands the command, which runs on another
/// thread.
static OUTLIVE: Mutex<Option<Outlive>> = Mutex::new(None);

/// Set when the future of `forever` first runs.
static FOREVER_STARTED: AtomicBool = AtomicBool::new(false);

/// Set when the future of `forever` is dropped, as an abort drops it.
static FOREVER_DROPPED: AtomicBool = AtomicBool::new(false);

/// A plugin that loads samples.
struct Sampler {
    kept: Vec<String>,
    /// The handle that the folder watcher's thread sends through.
    handle: PluginHandle<Self>,
    /// The folder watcher's thread, which the sampler joins when it drops.
    watcher: Option<JoinHandle<Result<(), Ended>>>,
}

/// Logs `entry`.
fn log(entry: impl Into<String>) {
    LOG.with(|log| log.borrow_mut().push(entry.into()));
}

/// Returns the log.
fn logged() -> Vec<String> {
    LOG.with(|log| log.borrow().clone())
}

/// Sets [`FOREVER_DROPPED`] when it drops.
struct DropFlag;

impl Drop for DropFlag {
    fn drop(&mut self) {
        FOREVER_DROPPED.store(true, Ordering::Release);
    }
}

#[hapto_host::commands]
impl Sampler {
    /// Decodes the sample named `name` away from the host's threads, keeps it
    /// at the plugin's next tick, and returns how many are kept.
    async fn load(
        plugin: PluginHandle<Self>,
        name: String,
        progress: Channel<String>,
    ) -> Result<usize, String> {
        progress.send("decoding".to_owned())?;
        let decoded = spawn_blocking(move || format!("{name}, decoded")).await?;
        progress.send("keeping".to_owned())?;
        let count = plugin
            .with(move |sampler| {
                log(format!("kept {decoded}"));
                sampler.kept.push(decoded);
                sampler.kept.len()
            })
            .await?;
        Ok(count)
    }

    /// Counts to two through `progress`, and returns 2.
    fn count_to_two(progress: Channel<u32>) -> Result<u32, String> {
        progress.send(1)?;
        progress.send(2)?;
        Ok(2)
    }

    /// Sends levels through `levels` until its page is gone, and returns how
    /// many it sent.
    async fn meter(levels: Channel<f32>) -> Result<usize, String> {
        let mut sent = 0;
        while !levels.is_closed() {
            levels.send(0.5)?;
            sent += 1;
            yield_now().await;
        }
        Ok(sent)
    }

    /// Says what the editor's parts read inside a closure at the tick.
    async fn look_inside(plugin: PluginHandle<Self>) -> Result<(), String> {
        plugin
            .with(|_| {
                let inside =
                    PARTS.with(|parts| parts.borrow().as_ref().map(EditorParts::in_command));
                SEEN_IN_COMMAND.set(inside);
            })
            .await?;
        Ok(())
    }

    /// Returns at once, and goes on sending through `progress` from a task.
    async fn finish_later(progress: Channel<String>) {
        async_runtime::spawn(async move {
            let _ = progress.send("after the result".to_owned());
        });
    }

    /// Waits until it is aborted.
    async fn forever() {
        let _flag = DropFlag;
        FOREVER_STARTED.store(true, Ordering::Release);
        std::future::pending::<()>().await;
    }

    /// Panics before it first waits.
    async fn break_at_once() {
        panic!("the command breaks");
    }

    /// Panics in the closure that it sends to the plugin's tick.
    async fn break_at_the_tick(plugin: PluginHandle<Self>) -> Result<(), String> {
        plugin.with(|_| panic!("the closure breaks")).await?;
        Ok(())
    }

    /// Starts blocking work that waits behind the test's gate, then sends
    /// the plugin's tick a closure and tells the test what `post` returned.
    async fn outlive(plugin: PluginHandle<Self>) {
        let (gate, told) = OUTLIVE
            .lock()
            .expect("the gate's lock")
            .take()
            .expect("the test handed over its gate");
        let _ = spawn_blocking(move || {
            let _ = gate.recv();
            let _ = told.send(plugin.post(|_| ()));
        })
        .await;
    }

    /// Starts watching the sample folder: a thread of the plugin's own that
    /// tells the plugin's tick of a new file.
    fn watch(&mut self) {
        let handle = self.handle.clone();
        self.watcher = Some(thread::spawn(move || {
            handle.post(|sampler| {
                log("watched");
                sampler.kept.push("new.wav".to_owned());
            })
        }));
    }

    /// Sends the plugin's tick a closure that panics.
    fn break_later(&self) -> Result<(), String> {
        self.handle.post(|_| panic!("the posted closure breaks"))?;
        Ok(())
    }

    /// Keeps a sample at the tick through the handle that the plugin keeps,
    /// as its own code would.
    async fn keep_through_own(plugin: PluginHandle<Self>, name: String) -> Result<usize, String> {
        let task = async_runtime::spawn(async move {
            plugin
                .with(move |sampler| {
                    sampler.kept.push(name);
                    sampler.kept.len()
                })
                .await
        });
        Ok(task.await??)
    }

    /// How many samples are kept.
    fn count(&self) -> usize {
        self.kept.len()
    }
}

/// Lets the runtime run other tasks before the caller goes on, as
/// `tokio::task::yield_now` does, with no dependency on tokio of the test's
/// own.
async fn yield_now() {
    let mut yielded = false;
    std::future::poll_fn(|cx| {
        if yielded {
            std::task::Poll::Ready(())
        } else {
            yielded = true;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    })
    .await;
}

/// An editor that shows nothing.
struct NoView;

impl Editor for NoView {
    fn size(&self) -> Size {
        Size {
            width: 100,
            height: 100,
        }
    }

    fn open(&mut self, _parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
        Ok(())
    }

    fn close(&mut self) {}

    fn set_size(&mut self, _size: Size) {}

    fn set_scale(&mut self, _scale: f64) {}

    fn tick(&mut self) {}
}

/// The sampler's processor, which passes its audio through.
struct Through;

impl Processor for Through {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

impl Plugin for Sampler {
    const INFO: PluginInfo = PluginInfo {
        name: "Sampler",
        vendor: "Test",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.test.sampler",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"smpl",
            manufacturer: *b"Test",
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
    const COMMANDS: Commands<Self> = Commands::methods();
    type Params = ();
    type Processor = Through;

    fn new(_params: (), parts: Parts) -> Self {
        Sampler {
            kept: Vec::new(),
            handle: PluginHandle::of(&parts),
            watcher: None,
        }
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }

    fn idle(&mut self) {
        log("idle");
    }

    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        PARTS.with(|kept| *kept.borrow_mut() = Some(parts.clone()));
        Some(Box::new(NoView))
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        if let Some(watcher) = self.watcher.take() {
            // Its one post either ran or found the instance ended, so the
            // thread has ended or is about to.
            let _ = watcher.join().expect("the watcher's thread ends");
        }
    }
}

/// What reached a call's reply.
#[derive(Debug, Clone, PartialEq)]
enum Got {
    Message(u32, Json),
    Result(Result<Json, String>),
    End(u32),
}

/// A call's reply, which keeps what reached it, in order, and whose page
/// takes `listening` messages before it is gone.
#[derive(Debug, Clone)]
struct Kept {
    got: Rc<RefCell<Vec<Got>>>,
    listening: Rc<Cell<usize>>,
}

impl Kept {
    /// Returns a reply whose page takes every message.
    fn new() -> Kept {
        Kept::listening(usize::MAX)
    }

    /// Returns a reply whose page takes `messages` messages and is then
    /// gone.
    fn listening(messages: usize) -> Kept {
        Kept {
            got: Rc::default(),
            listening: Rc::new(Cell::new(messages)),
        }
    }

    /// Returns what reached it.
    fn got(&self) -> Vec<Got> {
        self.got.borrow().clone()
    }

    /// Returns the call's result, once it came.
    fn result(&self) -> Option<Result<Json, String>> {
        self.got().into_iter().find_map(|got| match got {
            Got::Result(result) => Some(result),
            _ => None,
        })
    }
}

/// Returns the JSON that the page reads from `text`.
fn read(text: &RawValue) -> Json {
    serde_json::from_str(text.get()).expect("JSON")
}

impl Reply for Kept {
    fn result(&mut self, result: Result<Box<RawValue>, String>) {
        let result = result.map(|text| read(&text));
        self.got.borrow_mut().push(Got::Result(result));
    }

    fn message(&mut self, channel: u32, message: Box<RawValue>) -> bool {
        let left = self.listening.get();
        if left == 0 {
            return false;
        }
        self.listening.set(left - 1);
        self.got
            .borrow_mut()
            .push(Got::Message(channel, read(&message)));
        true
    }

    fn end(&mut self, channel: u32) {
        self.got.borrow_mut().push(Got::End(channel));
    }
}

/// The sampler as an app, with its editor made, so its parts can call.
fn app() -> Standalone<Sampler> {
    let app = Standalone::<Sampler>::new();
    let editor = app.editor().expect("an editor");
    // The parts outlive the editor, because the engine keeps them.
    drop(editor);
    app
}

/// Calls `command` with `args` as a page does, through `reply`.
fn call_with(command: &str, args: Json, reply: impl Reply) {
    PARTS.with(|parts| {
        parts
            .borrow()
            .as_ref()
            .expect("an editor was made")
            .call(command, args, reply);
    });
}

/// Calls `command` with `args` as a page does, and returns its reply.
fn call(command: &str, args: Json) -> Kept {
    let kept = Kept::new();
    call_with(command, args, kept.clone());
    kept
}

/// Ticks `app`, as the host's timer would, until `done` holds.
fn tick_until(app: &Standalone<Sampler>, what: &str, mut done: impl FnMut() -> bool) {
    wait_until(what, || {
        app.tick();
        done()
    });
}

/// The sampler with no host, and the driver that a test calls it through.
fn sampler() -> (Sampler, Driver) {
    let (params, parts) = Parts::for_plugin::<Sampler>().expect("no parameters to refuse");
    let driver = Driver::of(&parts);
    (Sampler::new(params, parts), driver)
}

#[test]
fn a_load_streams_its_progress_decodes_away_and_keeps_at_a_tick() {
    let app = app();
    let load = call(
        "load",
        json!({ "name": "kick.wav", "progress": "__CHANNEL__:3" }),
    );
    tick_until(&app, "the result and the channel's end", || {
        load.result().is_some() && load.got().contains(&Got::End(3))
    });
    let got = load.got();
    let result = got
        .iter()
        .position(|got| matches!(got, Got::Result(_)))
        .expect("the result came");
    assert_eq!(got[result], Got::Result(Ok(json!(1))));
    assert_eq!(
        got[..result]
            .iter()
            .filter(|got| matches!(got, Got::Message(..)))
            .cloned()
            .collect::<Vec<_>>(),
        [
            Got::Message(3, json!("decoding")),
            Got::Message(3, json!("keeping"))
        ],
        "the progress, in order, before the result"
    );
    let log = logged();
    let kept = log
        .iter()
        .position(|entry| entry == "kept kick.wav, decoded")
        .expect("the closure ran");
    assert_eq!(
        log.get(kept + 1).map(String::as_str),
        Some("idle"),
        "kept at a tick, before idle"
    );
}

#[test]
fn a_plain_commands_messages_reach_the_page_before_its_result() {
    let app = app();
    let counted = call("count_to_two", json!({ "progress": "__CHANNEL__:4" }));
    tick_until(&app, "the channel's end", || {
        counted.got().contains(&Got::End(4))
    });
    assert_eq!(
        counted.got(),
        [
            Got::Message(4, json!(1)),
            Got::Message(4, json!(2)),
            // The channel drops as the command returns.
            Got::End(4),
            Got::Result(Ok(json!(2))),
        ]
    );
}

#[test]
fn a_channel_kept_past_the_result_still_reaches_the_page() {
    let app = app();
    let later = call("finish_later", json!({ "progress": "__CHANNEL__:5" }));
    tick_until(&app, "the channel's end", || {
        later.got().contains(&Got::End(5))
    });
    let got = later.got();
    let result = got.iter().position(|got| matches!(got, Got::Result(_)));
    let message = got
        .iter()
        .position(|got| *got == Got::Message(5, json!("after the result")));
    assert!(result.is_some() && message.is_some(), "{got:?}");
}

#[test]
fn a_channel_whose_page_is_gone_closes_and_its_sends_fail() {
    let app = app();
    let meter = call_and_keep("meter", json!({ "levels": "__CHANNEL__:6" }), 3);
    tick_until(&app, "the meter's result", || meter.result().is_some());
    let messages = meter
        .got()
        .iter()
        .filter(|got| matches!(got, Got::Message(..)))
        .count();
    assert_eq!(messages, 3, "the page took three");
    let Some(Ok(sent)) = meter.result() else {
        panic!("the meter returns how many it sent");
    };
    assert!(
        sent.as_u64().is_some_and(|sent| sent >= 4),
        "it stopped once the channel closed, after {sent}"
    );
    assert!(
        !meter.got().contains(&Got::End(6)),
        "no end reaches a page that is gone"
    );
}

/// Calls `command` with `args` through a reply whose page takes `messages`
/// messages, and returns the reply.
fn call_and_keep(command: &str, args: Json, messages: usize) -> Kept {
    let kept = Kept::listening(messages);
    call_with(command, args, kept.clone());
    kept
}

#[test]
fn a_closure_at_the_tick_runs_as_a_command_does() {
    let app = app();
    let look = call("look_inside", Json::Null);
    tick_until(&app, "the closure's result", || look.result().is_some());
    assert_eq!(SEEN_IN_COMMAND.get(), Some(true));
}

#[test]
fn a_reply_that_is_a_closure_closes_the_channels_it_cannot_take() {
    let app = app();
    let results: Rc<RefCell<Vec<Result<Json, String>>>> = Rc::default();
    let into = Rc::clone(&results);
    call_with(
        "meter",
        json!({ "levels": "__CHANNEL__:7" }),
        move |result: Result<Box<RawValue>, String>| {
            into.borrow_mut().push(result.map(|text| read(&text)));
        },
    );
    tick_until(&app, "the meter's result", || !results.borrow().is_empty());
    assert!(matches!(results.borrow()[0], Ok(Json::Number(_))));
}

#[test]
fn a_panic_before_a_wait_in_a_closure_or_in_a_posted_closure_counts_a_fault() {
    let app = app();
    let at_once = call("break_at_once", Json::Null);
    let at_the_tick = call("break_at_the_tick", Json::Null);
    tick_until(&app, "both results", || {
        at_once.result().is_some() && at_the_tick.result().is_some()
    });
    assert_eq!(
        at_once.result(),
        Some(Err(r#"the command "break_at_once" panicked"#.to_owned()))
    );
    assert_eq!(
        at_the_tick.result(),
        Some(Err(r#"the command "break_at_the_tick" panicked"#.to_owned()))
    );
    assert_eq!(app.faults(), 2);

    let later = call("break_later", Json::Null);
    tick_until(&app, "the post's result", || later.result().is_some());
    assert_eq!(later.result(), Some(Ok(Json::Null)));
    assert_eq!(app.faults(), 3, "the closure panicked at the same tick");
    let count = call("count", Json::Null);
    tick_until(&app, "the count", || count.result().is_some());
    assert_eq!(count.result(), Some(Ok(json!(0))), "the plugin goes on");
}

#[test]
fn a_closure_sent_after_the_instance_ended_returns_ended() {
    let (open, gate) = mpsc::channel();
    let (told, said) = mpsc::channel();
    *OUTLIVE.lock().expect("the gate's lock") = Some((gate, told));
    let app = app();
    let outlive = call("outlive", Json::Null);
    tick_until(&app, "the command to take its gate", || {
        OUTLIVE.lock().expect("the gate's lock").is_none()
    });
    drop(app);
    PARTS.with(|parts| *parts.borrow_mut() = None);
    // The end aborted the command, but its blocking work runs to its end.
    open.send(())
        .expect("the blocking work waits behind the gate");
    assert_eq!(said.recv_timeout(PATIENCE), Ok(Err(Ended)));
    assert_eq!(outlive.result(), None, "no page of the instance is left");
}

#[test]
fn the_end_of_the_instance_aborts_its_async_commands() {
    let app = app();
    let forever = call("forever", Json::Null);
    tick_until(&app, "the command to start", || {
        FOREVER_STARTED.load(Ordering::Acquire)
    });
    drop(app);
    PARTS.with(|parts| *parts.borrow_mut() = None);
    wait_until("the command's future to drop", || {
        FOREVER_DROPPED.load(Ordering::Acquire)
    });
    assert_eq!(forever.result(), None);
}

#[test]
fn a_thread_of_the_plugins_own_sends_its_tick_a_closure() {
    let app = app();
    let watch = call("watch", Json::Null);
    tick_until(&app, "the watcher's closure", || {
        logged().iter().any(|entry| entry == "watched")
    });
    assert_eq!(watch.result(), Some(Ok(Json::Null)));
    let log = logged();
    let watched = log
        .iter()
        .position(|entry| entry == "watched")
        .expect("the closure ran");
    assert_eq!(log.get(watched + 1).map(String::as_str), Some("idle"));
    let count = call("count", Json::Null);
    tick_until(&app, "the count", || count.result().is_some());
    assert_eq!(count.result(), Some(Ok(json!(1))));
}

#[test]
fn a_test_drives_an_async_command_through_the_instances_own_mailbox() {
    let (mut sampler, driver) = sampler();
    let loaded = driver.call(
        &mut sampler,
        "load",
        json!({ "name": "snare.wav", "progress": "__CHANNEL__:1" }),
    );
    assert_eq!(loaded, Ok(json!(1)));
    assert_eq!(driver.messages(1), ["decoding", "keeping"]);
    assert!(driver.messages(1).is_empty(), "taken once");
    let through_own = driver.call(&mut sampler, "keep_through_own", json!({ "name": "hat" }));
    assert_eq!(through_own, Ok(json!(2)), "a task's closure runs too");
    driver
        .call(&mut sampler, "watch", Json::Null)
        .expect("it starts");
    let watcher = sampler.watcher.take().expect("the watcher started");
    assert_eq!(watcher.join().expect("the watcher ends"), Ok(()));
    driver.run_posted(&mut sampler);
    assert_eq!(sampler.kept, ["snare.wav, decoded", "hat", "new.wav"]);
}

#[test]
#[should_panic(expected = "the posted closure breaks")]
fn a_closures_panic_reaches_the_test_that_runs_it() {
    let (mut sampler, driver) = sampler();
    let _ = driver.call(&mut sampler, "break_later", Json::Null);
}

#[test]
fn a_handle_is_no_argument_and_a_channel_is_typed_by_its_messages() {
    let bindings = hapto_host::page_bindings::<Sampler>("");
    assert!(
        bindings.contains(
            "load: { args: { name: string; progress: HAPTO_CHANNEL<string> }; returns: number };"
        ),
        "{bindings}"
    );
    assert!(
        bindings.contains("outlive: { args: void; returns: null };"),
        "{bindings}"
    );
}

#[test]
fn a_channel_argument_that_is_no_channel_fails_the_call_and_says_so() {
    let (mut sampler, driver) = sampler();
    for progress in [json!(5), json!("progress")] {
        let error = driver
            .call(
                &mut sampler,
                "load",
                json!({ "name": "kick.wav", "progress": progress }),
            )
            .expect_err("it fails");
        assert!(
            error.starts_with(r#"the argument "progress" of "load" doesn't fit"#)
                && error.contains("a channel, which the page passes as a `Channel`"),
            "{error}"
        );
    }
}

#[test]
fn a_handle_made_for_another_plugin_is_refused_with_both_names() {
    let (_, parts) = Parts::for_plugin::<Sampler>().expect("no parameters to refuse");
    let refused = panic::catch_unwind(AssertUnwindSafe(|| PluginHandle::<u32>::of(&parts)));
    let message = refused
        .expect_err("a handle of another type is refused")
        .downcast::<String>()
        .map(|message| *message)
        .unwrap_or_default();
    assert!(
        message.contains("Sampler") && message.contains("u32"),
        "{message}"
    );
}
