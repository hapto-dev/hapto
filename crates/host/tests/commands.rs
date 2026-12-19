//! A plugin's commands: what `#[commands]` writes, the TypeScript of them,
//! and how the plugin's tick runs a page's call, through the standalone
//! exporter.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::error::Error;
use std::rc::Rc;

use hapto_host::layout::Stereo;
use hapto_host::standalone::Standalone;
use hapto_host::{
    AuCodes, Block, Category, Commands, Driver, Editor, EditorParts, ParentWindow, Parts, Plugin,
    PluginInfo, ProcessSetup, Processor, Size, Status,
};
use hapto_testkit::contract::expect_contract_panic;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value as Json, json};

/// What a lookup found, which the page reads.
#[derive(Debug, Serialize, Deserialize, ts_rs::TS)]
struct Found {
    /// Its length in frames.
    frames: u64,
    /// What kind of sample it is.
    kind: Kind,
}

/// JSON text that a command returns as it is, as text that a plugin read
/// from a file would be.
#[derive(Debug, Serialize, ts_rs::TS)]
struct Verbatim {
    /// The text.
    #[ts(type = "unknown")]
    json: Box<RawValue>,
}

/// A kind of sample.
#[derive(Debug, Serialize, Deserialize, ts_rs::TS)]
enum Kind {
    /// One that repeats.
    Loop,
    /// One that plays once.
    OneShot,
}

thread_local! {
    /// The parts of the counter's last editor, through which a test calls
    /// its commands as a page does.
    static PARTS: RefCell<Option<EditorParts>> = const { RefCell::new(None) };
    /// What the counter did, in order: its commands and its idle.
    static LOG: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    /// Whether the editor's parts said that a command runs, as one ran.
    static SEEN_IN_COMMAND: Cell<Option<bool>> = const { Cell::new(None) };
    /// Where the results of the calls that a command makes land.
    static LATER: Results = Results::default();
}

/// A plugin whose page counts clicks.
struct Counter {
    clicks: u32,
}

/// Logs `entry`.
fn log(entry: &'static str) {
    LOG.with(|log| log.borrow_mut().push(entry));
}

/// Returns the log.
fn logged() -> Vec<&'static str> {
    LOG.with(|log| log.borrow().clone())
}

#[hapto_host::commands]
impl Counter {
    /// Counts a click, and returns how many there have been.
    fn click(&mut self) -> u32 {
        log("click");
        let parts = PARTS.with(|parts| parts.borrow().as_ref().map(EditorParts::in_command));
        SEEN_IN_COMMAND.set(parts);
        self.clicks += 1;
        self.clicks
    }

    /// Adds `by` clicks, which may not be 0.
    fn add(&mut self, by: u32, note: Option<String>) -> Result<u32, String> {
        let _ = note;
        if by == 0 {
            return Err("nothing to add".to_owned());
        }
        self.clicks += by;
        Ok(self.clicks)
    }

    /// Looks up the sample named `name`, which takes no plugin.
    fn find(name: String) -> Found {
        let kind = if name.ends_with("loop") {
            Kind::Loop
        } else {
            Kind::OneShot
        };
        Found {
            frames: name.len() as u64,
            kind,
        }
    }

    /// A command that panics.
    fn break_now(&self) {
        panic!("the command breaks");
    }

    /// Returns a level whose `f32` a `serde_json::Value` would widen.
    fn level() -> f32 {
        -23.4
    }

    /// Returns levels that no JSON number holds.
    fn silence() -> [f32; 3] {
        [f32::NAN, f32::INFINITY, f32::NEG_INFINITY]
    }

    /// Returns a map that JSON can't hold, because its keys are pairs.
    fn pairs() -> BTreeMap<(u8, u8), u8> {
        BTreeMap::from([((1, 2), 3)])
    }

    /// Returns the JSON text `json` as it is, inside an object.
    fn verbatim(json: String) -> Result<Verbatim, String> {
        let json = RawValue::from_string(json).map_err(|error| error.to_string())?;
        Ok(Verbatim { json })
    }

    /// Calls `click` as the page would, while it runs.
    fn click_later(&self) {
        call("click", Json::Null, &LATER.with(Rc::clone));
    }

    /// Lists the files that match a glob, such as `samples/*/kick.wav`.
    ///
    /// The rest is for Rust's readers.
    fn glob(
        r#type: String,
        plugin: u32,
        args: Option<u32>,
        returned: bool,
        cx: u8,
        returns: u8,
    ) -> String {
        format!("{type}:{plugin}:{args:?}:{returned}:{cx}:{returns}")
    }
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

/// The counter's processor, which passes its audio through.
struct Through;

impl Processor for Through {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

impl Plugin for Counter {
    const INFO: PluginInfo = PluginInfo {
        name: "Counter",
        vendor: "Test",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.test.counter",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"cntr",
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

    fn new(_params: (), _parts: Parts) -> Self {
        Counter { clicks: 0 }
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

/// The results of a page's calls, in the order they came, each as the JSON
/// that the page reads.
type Results = Rc<RefCell<Vec<Result<Json, String>>>>;

/// The results of a page's calls, in the order they came, each as the JSON
/// text that the page gets.
type Texts = Rc<RefCell<Vec<Result<Box<RawValue>, String>>>>;

/// The counter as an app, with its editor made, so its parts can call.
fn app() -> Standalone<Counter> {
    let app = Standalone::<Counter>::new();
    let editor = app.editor().expect("an editor");
    // The parts outlive the editor, because the engine keeps them.
    drop(editor);
    app
}

/// Calls `command` with `args` as a page does, and keeps its result in
/// `results`.
fn call(command: &str, args: Json, results: &Results) {
    let results = Rc::clone(results);
    call_with(
        command,
        args,
        move |result: Result<Box<RawValue>, String>| {
            let result = result.map(|text| serde_json::from_str(text.get()).expect("JSON"));
            results.borrow_mut().push(result);
        },
    );
}

/// Calls `command` with `args` as a page does, and keeps its result's text
/// in `texts`.
fn call_for_text(command: &str, args: Json, texts: &Texts) {
    let texts = Rc::clone(texts);
    call_with(command, args, move |result| {
        texts.borrow_mut().push(result);
    });
}

/// Calls `command` with `args` as a page does, through `reply`.
fn call_with(command: &str, args: Json, reply: impl hapto_host::ipc::Reply) {
    PARTS.with(|parts| {
        parts
            .borrow()
            .as_ref()
            .expect("an editor was made")
            .call(command, args, reply);
    });
}

#[test]
fn a_call_waits_for_the_tick_and_runs_before_idle() {
    let app = app();
    let results = Results::default();
    call("click", Json::Null, &results);
    assert!(results.borrow().is_empty(), "nothing runs before the tick");
    app.tick();
    assert_eq!(*results.borrow(), [Ok(json!(1))]);
    app.tick();
    assert_eq!(
        logged(),
        ["click", "idle", "idle"],
        "the command, then idle, at one tick"
    );
}

#[test]
fn the_parts_say_a_command_runs_only_while_one_does() {
    let app = app();
    let results = Results::default();
    call("click", Json::Null, &results);
    app.tick();
    assert_eq!(SEEN_IN_COMMAND.get(), Some(true));
    let outside = PARTS.with(|parts| parts.borrow().as_ref().map(EditorParts::in_command));
    assert_eq!(outside, Some(false));
}

#[test]
fn an_error_reaches_the_page_as_its_text_and_an_ok_as_its_value() {
    let app = app();
    let results = Results::default();
    call("add", json!({ "by": 0 }), &results);
    call("add", json!({ "by": 2, "note": "two" }), &results);
    app.tick();
    assert_eq!(
        *results.borrow(),
        [Err("nothing to add".to_owned()), Ok(json!(2))]
    );
}

#[test]
fn arguments_that_do_not_fit_fail_the_call_and_run_nothing() {
    let app = app();
    let results = Results::default();
    call("add", json!({ "by": "two" }), &results);
    call("add", json!({}), &results);
    call("add", json!({ "by": 1, "extra": true }), &results);
    call("add", json!([1]), &results);
    call("click", json!({ "by": 1 }), &results);
    call("nothing", Json::Null, &results);
    app.tick();
    let errors: Vec<String> = results
        .borrow()
        .iter()
        .map(|result| result.clone().expect_err("each fails"))
        .collect();
    assert!(
        errors[0].starts_with(r#"the argument "by" of "add" doesn't fit"#),
        "{}",
        errors[0]
    );
    assert_eq!(
        errors[1..],
        [
            r#"the call of "add" has no argument "by""#,
            r#"the command "add" has no parameter "extra""#,
            r#"the arguments of "add" are not an object keyed by its parameters' names"#,
            r#"the command "click" has no parameter "by""#,
            r#"the plugin has no command "nothing""#,
        ]
    );
    call("click", Json::Null, &results);
    app.tick();
    assert_eq!(
        results.borrow().last(),
        Some(&Ok(json!(1))),
        "no call before it counted"
    );
}

#[test]
fn a_result_reaches_the_reply_as_the_json_text_that_serde_writes_for_it() {
    let app = app();
    let texts = Texts::default();
    for command in ["level", "silence", "pairs"] {
        call_for_text(command, Json::Null, &texts);
    }
    call_for_text("verbatim", json!({ "json": "1e400" }), &texts);
    app.tick();
    let texts = texts.borrow();
    let texts: Vec<Result<&str, &str>> = texts
        .iter()
        .map(|text| text.as_deref().map(RawValue::get).map_err(String::as_str))
        .collect();
    assert_eq!(
        texts,
        [
            // Through a `serde_json::Value`, -23.399999618530273.
            Ok("-23.4"),
            Ok("[null,null,null]"),
            Err(r#"the result of "pairs" doesn't encode as JSON: key must be a string"#),
            // Text built by hand passes as it is, though the page reads this
            // number as `Infinity`.
            Ok(r#"{"json":1e400}"#),
        ]
    );
}

#[test]
fn a_panic_in_a_command_fails_its_call_and_is_a_fault() {
    let app = app();
    let results = Results::default();
    call("break_now", Json::Null, &results);
    call("click", Json::Null, &results);
    app.tick();
    let results = results.borrow();
    assert_eq!(
        results[0],
        Err(r#"the command "break_now" panicked"#.to_owned())
    );
    assert_eq!(results[1], Ok(json!(1)), "the click after it still runs");
    assert_eq!(app.faults(), 1);
}

/// A counter with no host, and the driver that a test calls it through.
fn counter() -> (Counter, Driver) {
    let (params, parts) = Parts::for_plugin::<Counter>().expect("no parameters to refuse");
    let driver = Driver::of(&parts);
    (Counter::new(params, parts), driver)
}

#[test]
fn a_test_calls_a_command_as_the_page_does() {
    let (mut counter, driver) = counter();
    assert_eq!(driver.call(&mut counter, "click", Json::Null), Ok(json!(1)));
    assert_eq!(
        driver.call(&mut counter, "find", json!({ "name": "drum loop" })),
        Ok(json!({ "frames": 9, "kind": "Loop" }))
    );
    assert_eq!(
        driver.call(&mut counter, "add", json!({ "by": 0 })),
        Err("nothing to add".to_owned())
    );
    assert_eq!(
        driver.call(&mut counter, "nothing", Json::Null),
        Err(r#"the plugin has no command "nothing""#.to_owned())
    );
}

#[test]
fn a_test_reads_a_result_as_the_page_reads_its_text() {
    let (mut counter, driver) = counter();
    let level = driver.call(&mut counter, "level", Json::Null);
    assert_eq!(level, Ok(json!(-23.4)));
    assert_ne!(level, Ok(json!(-23.4_f32)), "the f64 that a tree holds");
    assert_eq!(
        driver.call(&mut counter, "silence", Json::Null),
        Ok(json!([null, null, null]))
    );
}

#[test]
fn a_test_that_cannot_read_a_result_back_panics() {
    let (mut counter, driver) = counter();
    let nested = |levels: usize| {
        // The object around the text is one level.
        let arrays = levels - 1;
        json!({ "json": format!("{}{}", "[".repeat(arrays), "]".repeat(arrays)) })
    };
    assert!(driver.call(&mut counter, "verbatim", nested(127)).is_ok());
    let cannot = "a test can't read back the JSON that the page gets";
    let message = expect_contract_panic(cannot, || {
        let _ = driver.call(&mut counter, "verbatim", nested(128));
    });
    assert!(message.contains("recursion limit exceeded"), "{message}");
    let message = expect_contract_panic(cannot, || {
        let _ = driver.call(&mut counter, "verbatim", json!({ "json": "1e400" }));
    });
    assert!(message.contains("number out of range"), "{message}");
}

#[test]
fn a_call_that_never_runs_drops_its_answer() {
    let app = app();
    let dropped = Rc::new(Cell::new(false));
    let guard = Dropped(Rc::clone(&dropped));
    PARTS.with(|parts| {
        parts
            .borrow()
            .as_ref()
            .expect("an editor was made")
            .call("click", Json::Null, move |_| {
                let _ = &guard;
            });
    });
    drop(app);
    PARTS.with(|parts| *parts.borrow_mut() = None);
    assert!(dropped.get(), "the answer went with the instance");
}

/// Sets its flag when dropped.
struct Dropped(Rc<Cell<bool>>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

#[test]
fn the_typescript_types_each_command_with_its_docs_and_declares_the_plugins_own_types() {
    let bindings = hapto_host::page_bindings::<Counter>("");
    let expected = [
        "  /** Counts a click, and returns how many there have been. */\n  click: { args: void; returns: number };",
        "  add: { args: { by: number; note?: string | null }; returns: number };",
        "  find: { args: { name: string }; returns: Found };",
        "  break_now: { args: void; returns: null };",
    ];
    for line in expected {
        assert!(bindings.contains(line), "{line}\n\nin\n\n{bindings}");
    }
    assert!(bindings.contains("export type Found = { "), "{bindings}");
    assert!(
        bindings.contains("frames: number"),
        "a u64 is a number, as JSON carries it: {bindings}"
    );
    assert!(bindings.contains("export type Kind = "), "{bindings}");
    assert!(
        bindings.contains("/**\n * A kind of sample.\n */\n"),
        "{bindings}"
    );
}

#[test]
fn a_call_made_while_calls_run_waits_for_the_next_tick() {
    let app = app();
    let results = Results::default();
    call("click_later", Json::Null, &results);
    app.tick();
    assert_eq!(*results.borrow(), [Ok(json!(null))]);
    assert!(LATER.with(|later| later.borrow().is_empty()), "not yet");
    app.tick();
    let later = LATER.with(|later| later.borrow().clone());
    assert_eq!(later, [Ok(json!(1))], "at the next tick");
}

#[test]
fn an_option_may_be_left_out_and_a_raw_or_clashing_name_is_a_plain_key() {
    let (mut counter, driver) = counter();
    let called = driver.call(
        &mut counter,
        "glob",
        json!({ "type": "kit", "plugin": 2, "returned": true, "cx": 3, "returns": 4 }),
    );
    assert_eq!(called, Ok(json!("kit:2:None:true:3:4")));
    let bindings = hapto_host::page_bindings::<Counter>("");
    assert!(
        bindings.contains(
            "glob: { args: { type: string; plugin: number; args?: number | null; returned: \
             boolean; cx: number; returns: number }; returns: string };"
        ),
        "{bindings}"
    );
}

#[test]
fn only_a_doc_comments_first_paragraph_reaches_the_typescript_and_its_star_slash_is_escaped() {
    let bindings = hapto_host::page_bindings::<Counter>("");
    assert!(
        bindings.contains(
            "  /** Lists the files that match a glob, such as `samples/*\\/kick.wav`. */\n"
        ),
        "{bindings}"
    );
    assert!(!bindings.contains("Rust's readers"), "{bindings}");
}

/// Writes `impl Plugin` for a test's plugin `$plugin`, which `$new` makes,
/// naming its commands.
macro_rules! test_plugin {
    ($plugin:ty, $new:expr) => {
        impl Plugin for $plugin {
            const INFO: PluginInfo = Counter::INFO;
            const COMMANDS: Commands<Self> = Commands::methods();
            type Params = ();
            type Processor = Through;

            fn new(_params: (), _parts: Parts) -> Self {
                $new
            }

            fn activate(&mut self, _setup: &ProcessSetup) -> Through {
                Through
            }
        }
    };
}

/// A plugin whose commands name two types with one TypeScript name.
struct Clash;

mod first {
    /// One `Info`.
    #[derive(serde::Serialize, ts_rs::TS)]
    pub(crate) struct Info {
        pub(crate) frames: u32,
    }
}

mod second {
    /// Another `Info`.
    #[derive(serde::Serialize, ts_rs::TS)]
    pub(crate) struct Info {
        pub(crate) name: String,
    }
}

#[hapto_host::commands]
impl Clash {
    /// Returns one `Info`.
    fn first() -> first::Info {
        first::Info { frames: 1 }
    }

    /// Returns the other.
    fn second() -> second::Info {
        second::Info {
            name: String::new(),
        }
    }
}

test_plugin!(Clash, Clash);

#[test]
#[should_panic(expected = "two of the page's types are named Info in TypeScript")]
fn two_types_with_one_typescript_name_are_refused() {
    let _ = hapto_host::page_bindings::<Clash>("");
}

/// A plugin whose command returns a type that names itself.
struct Forest;

/// A tree, whose children are trees.
#[derive(serde::Serialize, ts_rs::TS)]
struct Tree {
    /// Its children.
    children: Vec<Tree>,
}

#[hapto_host::commands]
impl Forest {
    /// Returns a tree with no children.
    fn tree() -> Tree {
        Tree {
            children: Vec::new(),
        }
    }
}

test_plugin!(Forest, Forest);

#[test]
fn a_type_that_names_itself_is_declared_once() {
    let bindings = hapto_host::page_bindings::<Forest>("");
    assert_eq!(
        bindings.matches("export type Tree").count(),
        1,
        "{bindings}"
    );
    assert!(bindings.contains("children: Array<Tree>"), "{bindings}");
}

/// A generic holder, whose block the macro doesn't check against a plugin.
struct Holder<T>(T);

#[hapto_host::commands]
impl<T: Clone + serde::Serialize + ts_rs::TS + 'static> Holder<T> {
    /// Returns what it holds.
    fn held(&self) -> T {
        self.0.clone()
    }
}

test_plugin!(Holder<u8>, Holder(7));

#[test]
fn a_generic_block_lists_its_commands_for_each_type() {
    let commands = Commands::<Holder<u8>>::methods();
    assert_eq!(commands.names().collect::<Vec<_>>(), ["held"]);
    let (params, parts) = Parts::for_plugin::<Holder<u8>>().expect("no parameters to refuse");
    let driver = Driver::of(&parts);
    let mut holder = Holder::new(params, parts);
    assert_eq!(driver.call(&mut holder, "held", Json::Null), Ok(json!(7)));
}
