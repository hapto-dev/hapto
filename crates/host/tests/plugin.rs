//! The plugin trait: a plugin with main-thread state that is not `Send`.

mod common;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use hapto_host::layout::{AnyLayout, Width};
use hapto_host::{
    AuCodes, Block, Category, Driver, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};
use hapto_params::{Bool, BoolDecl, Declarer, Kind, ParamDecl, ParamSet, Params};
use hapto_session::Session;
use serde_json::json;

const PARAMS: &[ParamDecl] = &[ParamDecl::new("on", "On", Kind::Bool, 1.0)];

#[derive(Debug, Clone)]
struct OnParams {
    on: Bool,
}

impl Params for OnParams {
    fn declare(p: &mut Declarer) -> Self {
        OnParams {
            on: p.add(BoolDecl::new("on", "On", true)),
        }
    }
}

struct Silent;

impl Processor for Silent {
    type Layout = AnyLayout;

    fn process(&mut self, _: Block<'_, AnyLayout>) -> Status {
        Status::Sleep
    }
}

/// Owns main-thread state that is not `Send`: its parts and an `Rc`.
struct Minimal {
    parts: Parts,
    params: OnParams,
    ticks: Rc<Cell<u32>>,
}

impl Plugin for Minimal {
    const INFO: PluginInfo = PluginInfo {
        name: "Minimal",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.minimal",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"mini",
            manufacturer: *b"Hapt",
        },
        category: Category::Effect,
        features: &[],
        layouts: &[Width::STEREO],
        midi_input: false,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
    };
    type Params = OnParams;
    type Processor = Silent;

    fn new(params: OnParams, parts: Parts) -> Self {
        Minimal {
            parts,
            params,
            ticks: Rc::default(),
        }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn idle(&mut self) {
        self.ticks.set(self.ticks.get() + 1);
    }
}

#[test]
fn a_plugin_owning_main_thread_state_saves_and_loads_from_another_thread() {
    // The plugin stays on the main thread, and the host's state calls go
    // through the saved state its parts hold.
    let (params, parts) = Parts::for_plugin::<Minimal>().expect("valid declarations");
    let mut plugin = Minimal::new(params, parts);
    let saved = Arc::clone(plugin.parts.saved());
    assert!(
        Arc::ptr_eq(saved.set(), plugin.parts.set()),
        "one set: the host's, the saved block's and the plugin's"
    );
    let block = json!({"haptoStateVersion": 1, "parameters": {"on": false}}).to_string();
    let bytes = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                assert!(saved.load(block.as_bytes()).is_ok());
                saved.save()
            })
            .join()
            .expect("the host's state thread")
    });
    let read: serde_json::Value = serde_json::from_slice(&bytes).expect("JSON");
    assert_eq!(read["parameters"]["on"], false);
    assert!(
        !plugin.params.on.get(),
        "the load wrote the parameter the plugin holds"
    );
    plugin.idle();
    assert_eq!(plugin.ticks.get(), 1);
}

#[test]
fn a_mapping_learned_after_the_session_ticks_waits_a_tick_for_the_save() {
    // Why `Driver::tick` polls learn before it ticks the session.
    use std::cell::RefCell;

    use hapto_learn::{Config, Learn, SESSION_KEY, Takes};

    let set = ParamSet::from_decls(PARAMS.iter().copied()).expect("valid");
    let session = Session::new(&set);
    let ui = session.take_ui().expect("the first UI handle");
    let (learn, mut audio) = Learn::new(&set, Config::default());
    let learn = Rc::new(RefCell::new(learn));
    Learn::attach(&learn, &ui).expect("learn's key is free");
    let on = set.id("on").expect("declared");
    learn
        .borrow_mut()
        .arm(on, Takes::CONTROLLER)
        .expect("a target");
    audio.process(&common::upgraded_cc(74, 64));
    // The first mapping's target, as the next save would write it.
    let saved = || {
        session.save().and_then(|saved| {
            saved[SESSION_KEY]["mappings"][0]["target"]
                .as_str()
                .map(str::to_owned)
        })
    };

    ui.tick();
    let _learned = learn.borrow_mut().poll();
    assert_eq!(saved(), None, "the tick came first");
    ui.tick();
    assert_eq!(saved().as_deref(), Some("on"), "the next one captures it");
}

/// A plugin that takes MIDI, for parts with learn on. Its parts are used
/// with no plugin built.
struct Listening;

impl Plugin for Listening {
    const INFO: PluginInfo = PluginInfo {
        name: "Listening",
        id: "dev.hapto.listening",
        midi_input: true,
        ..Minimal::INFO
    };
    type Params = OnParams;
    type Processor = Silent;

    fn new(_: OnParams, _: Parts) -> Self {
        Listening
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

/// A section of the plugin's own: a zoom level the session restores.
struct Zoom(f64);

impl hapto_session::Participant for Zoom {
    fn capture(&self) -> hapto_session::Section {
        json!(self.0)
    }

    fn apply(
        &mut self,
        section: Option<&hapto_session::Section>,
    ) -> Result<(), hapto_session::ApplyError> {
        self.0 = section.and_then(serde_json::Value::as_f64).unwrap_or(1.0);
        Ok(())
    }
}

#[test]
fn one_tick_applies_a_restore_saves_a_learned_mapping_and_records_a_gesture() {
    use std::cell::RefCell;

    use hapto_learn::{Config, SESSION_KEY, Takes};
    use hapto_undo::Bound;

    let (params, mut parts) = Parts::for_plugin::<Listening>().expect("valid declarations");
    let history = parts.undo(Bound::default());
    parts.midi_learn(Config::default());
    let zoom = Rc::new(RefCell::new(Zoom(1.0)));
    let _registration = parts.session().register("zoom", &zoom).expect("a free key");
    let saved = Arc::clone(parts.saved());
    let driver = Driver::of(&parts);

    // A host's load: the session applies at the next tick.
    let block = json!({
        "haptoStateVersion": 1,
        "parameters": {},
        "extra": {"zoom": 2.0},
    })
    .to_string();
    saved.load(block.as_bytes()).expect("a valid block");
    assert_eq!(zoom.borrow().0, 1.0, "nothing applies before the tick");
    driver.tick();
    assert_eq!(zoom.borrow().0, 2.0, "the tick applied the restore");
    assert!(parts.learn().is_empty());

    // A drag, and a controller learned in the same tick.
    let on = params.on.id();
    parts.ui().write(on, 0.0);
    let mut audio = driver.learn_audio().expect("learn is on");
    parts.learn().arm(on, Takes::CONTROLLER).expect("a target");
    audio.process(&common::upgraded_cc(74, 64));
    driver.tick();
    assert!(
        parts.learn().mapping(on).is_some(),
        "the tick committed the mapping"
    );
    assert_eq!(history.len(), 1, "the drag is one undo step");
    let block: serde_json::Value = serde_json::from_slice(&saved.save()).expect("JSON");
    assert_eq!(
        block["extra"][SESSION_KEY]["mappings"][0]["target"], "on",
        "the same tick's save holds the mapping"
    );
}

#[test]
fn the_driver_hands_out_learn_s_audio_side_only_while_learn_is_on_and_the_parts_live() {
    use hapto_learn::{Config, Control, Mapping, Source};

    let (params, mut parts) = Parts::for_plugin::<Listening>().expect("valid declarations");
    let driver = Driver::of(&parts);
    assert!(driver.learn_audio().is_none(), "learn is off");

    parts.midi_learn(Config::default());
    let on = params.on.id();
    parts
        .learn()
        .map(on, Mapping::new(Source::any(Control::Cc(74))))
        .expect("mapped");
    // Taken after the mapping was made, as a later activation takes it.
    let mut audio = driver.learn_audio().expect("learn is on");
    audio.process(&common::upgraded_cc(74, 0));
    assert!(!params.on.get(), "its first block read the mapping");

    drop(parts);
    assert!(driver.learn_audio().is_none(), "the parts are gone");
}

/// A plugin that saves a label and then drops its parts, as one does whose
/// `new` keeps them in no field.
#[cfg(all(feature = "vst3", feature = "test-host"))]
struct Forgetful;

#[cfg(all(feature = "vst3", feature = "test-host"))]
impl Plugin for Forgetful {
    const INFO: PluginInfo = PluginInfo {
        name: "Forgetful",
        id: "dev.hapto.forgetful",
        ..Minimal::INFO
    };
    type Params = OnParams;
    type Processor = Silent;

    fn new(_: OnParams, mut parts: Parts) -> Self {
        parts
            .saved_value("label", String::new())
            .expect("a free key");
        Forgetful
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }
}

#[cfg(all(feature = "vst3", feature = "test-host"))]
#[test]
fn parts_dropped_with_a_saved_value_in_them_are_one_fault_and_unused_parts_are_none() {
    let host = hapto_host::vst3::TestHost::<Forgetful>::new();
    host.expect_faults(1);
    host.tick();
    host.tick();
    assert_eq!(host.faults(), 1, "counted once, not at each tick");

    // `Listening` drops its parts too, with nothing in them to tick.
    let host = hapto_host::vst3::TestHost::<Listening>::new();
    host.tick();
    assert_eq!(host.faults(), 0);
}

/// A plugin that saves a label and lets its parts go at its first idle.
#[cfg(all(feature = "vst3", feature = "test-host"))]
struct LetsGo(Option<Parts>);

#[cfg(all(feature = "vst3", feature = "test-host"))]
impl Plugin for LetsGo {
    const INFO: PluginInfo = PluginInfo {
        name: "Lets go",
        id: "dev.hapto.lets-go",
        ..Minimal::INFO
    };
    type Params = OnParams;
    type Processor = Silent;

    fn new(_: OnParams, mut parts: Parts) -> Self {
        parts
            .saved_value("label", String::new())
            .expect("a free key");
        LetsGo(Some(parts))
    }

    fn activate(&mut self, _: &ProcessSetup) -> Silent {
        Silent
    }

    fn idle(&mut self) {
        self.0 = None;
    }
}

#[cfg(all(feature = "vst3", feature = "test-host"))]
#[test]
fn parts_dropped_after_new_are_one_fault_at_the_next_tick() {
    let host = hapto_host::vst3::TestHost::<LetsGo>::new();
    host.expect_faults(1);
    // The idle drops the parts after this tick read them.
    host.tick();
    assert_eq!(host.faults(), 0);
    host.tick();
    host.tick();
    assert_eq!(host.faults(), 1, "counted once, not at each tick");
}

#[test]
#[should_panic(expected = "MIDI learn needs MIDI input")]
fn learn_is_refused_to_a_plugin_that_takes_no_midi() {
    let (_, mut parts) = Parts::for_plugin::<Minimal>().expect("valid declarations");
    parts.midi_learn(hapto_learn::Config::default());
}

#[test]
#[should_panic(expected = "MIDI learn's session key is taken")]
fn learn_turned_on_twice_panics() {
    let (_, mut parts) = Parts::for_plugin::<Listening>().expect("valid declarations");
    parts.midi_learn(hapto_learn::Config::default());
    parts.midi_learn(hapto_learn::Config::default());
}

#[test]
fn undo_panics_while_the_plugin_s_own_history_is_alive() {
    use hapto_testkit::contract::expect_contract_panic;
    use hapto_undo::{Bound, History};

    let (params, mut parts) = Parts::for_plugin::<Minimal>().expect("valid declarations");
    let own = History::new(parts.ui(), Bound::default()).expect("the first history");
    expect_contract_panic("use the one Parts::undo returns", || {
        let _ = parts.undo(Bound::default());
    });
    drop(own);

    let history = parts.undo(Bound::default());
    let again = parts.undo(Bound::default());
    let driver = Driver::of(&parts);
    parts.ui().write(params.on.id(), 0.0);
    driver.tick();
    assert_eq!(history.len(), 1);
    assert_eq!(again.len(), 1, "a second call hands back the same history");
}
