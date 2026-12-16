//! What a preset's load and save read: the state as it is at the call, not
//! as the last tick captured it. A value, a section or a learned mapping set
//! just before a load is kept, and one set just before a save is in the
//! file. A host's save right after the user's names the user's preset, and
//! one right after a host's load writes the preset as the load read it. A
//! registration that ends leaves the preset unmodified, and a host's load
//! and a preset's in one tick each win as their order says.

mod preset_rig;

use std::cell::RefCell;
use std::rc::Rc;

use hapto_learn::{Control, Mapping, Source};
use hapto_session::{ApplyError, Participant, Section};
use preset_rig::{Rig, factory, user};
use serde_json::{Value as Json, json};

fn file(rig: &Rig, name: &str) -> Json {
    let bytes = std::fs::read(rig.folder.0.join(format!("{name}.json"))).expect("the file");
    serde_json::from_slice(&bytes).expect("JSON")
}

fn ticks(rig: &Rig) {
    rig.driver.tick();
    rig.driver.tick();
}

/// Learn's own methods reach the session at the next tick, as the page's
/// `with_learn` does.
#[test]
fn a_mapping_made_just_before_a_load_is_kept() {
    let rig = Rig::new();
    let pedal = Mapping::new(Source::any(Control::Cc(74)));
    rig.synth
        .parts
        .learn()
        .map(&rig.synth.params.cutoff, pedal)
        .expect("mapped");
    rig.library.load(&factory("Bright")).expect("loaded");
    ticks(&rig);
    assert_eq!(rig.synth.params.cutoff.get(), 8_000.0);
    let learned = rig
        .synth
        .parts
        .learn()
        .mapping(rig.synth.params.cutoff.id())
        .copied();
    assert_eq!(learned, Some(pedal));
}

/// A saved value reaches the session at the tick's sync.
#[test]
fn a_kept_value_set_just_before_a_load_is_kept() {
    let rig = Rig::new();
    rig.synth.window.set(4);
    rig.library.load(&factory("Bright")).expect("loaded");
    ticks(&rig);
    assert_eq!(rig.synth.params.cutoff.get(), 8_000.0);
    assert_eq!(rig.synth.window.get(), 4);
}

#[test]
fn a_value_set_just_before_a_save_is_in_the_file_and_leaves_it_unmodified() {
    let rig = Rig::new();
    rig.synth.sample.set("new.wav".into());
    rig.library.save("Mine").expect("saved");
    assert_eq!(file(&rig, "Mine")["extra"]["sample"], "new.wav");
    ticks(&rig);
    let current = rig.current().expect("current");
    assert_eq!((current.preset, current.modified), (user("Mine"), false));
}

/// The page sends `loadPreset`, then `savePreset`, both before the load's
/// tick.
#[test]
fn a_save_while_a_load_waits_for_its_tick_holds_the_loaded_preset() {
    let rig = Rig::new();
    rig.library.load(&factory("Bright")).expect("loaded");
    rig.library.save("Copy").expect("saved");
    let copy = file(&rig, "Copy");
    assert_eq!(copy["parameters"]["cutoff"], 8_000.0);
    assert_eq!(copy["extra"]["sample"], "bright.wav");
    ticks(&rig);
    assert_eq!(rig.synth.sample.get(), "bright.wav");
}

/// The session still holds the loaded preset's section until the load's
/// tick, but a save writes the user's preset that is current now.
#[test]
fn a_hosts_save_right_after_a_users_save_names_the_users_preset() {
    let rig = Rig::new();
    rig.library.load(&factory("Bright")).expect("loaded");
    rig.library.save("Mine").expect("saved");
    assert_eq!(
        rig.saved()["extra"]["haptoPreset"]["preset"],
        json!({"user": "Mine"})
    );
    ticks(&rig);
    assert_eq!(
        rig.saved()["extra"]["haptoPreset"],
        json!({"preset": {"user": "Mine"}, "modified": false, "program": 1})
    );
}

/// A section of the test's own, which it registers and ends as it likes.
struct Slot(Json);

impl Participant for Slot {
    fn capture(&self) -> Section {
        self.0.clone()
    }

    fn apply(&mut self, section: Option<&Section>) -> Result<(), ApplyError> {
        self.0 = section.cloned().unwrap_or(json!(0));
        Ok(())
    }
}

/// The section stays saved when its registration ends, so the block is the
/// same.
#[test]
fn a_registration_that_ends_after_a_load_leaves_the_preset_unmodified() {
    let rig = Rig::new();
    let slot = Rc::new(RefCell::new(Slot(json!(1))));
    let registration = rig
        .synth
        .parts
        .session()
        .register("slot", &slot)
        .expect("free");
    slot.borrow_mut().0 = json!(2);
    registration.changed();
    rig.library.load(&factory("Bright")).expect("loaded");
    ticks(&rig);
    assert!(!rig.current().expect("current").modified);
    let before = rig.synth.parts.saved().save();

    drop(registration);
    ticks(&rig);
    assert_eq!(rig.synth.parts.saved().save(), before);
    assert!(!rig.current().expect("current").modified);
}

/// A host's load while a preset's load waits for its tick wins whole, and a
/// preset's load while a host's waits keeps the host's learn and kept
/// sections.
#[test]
fn a_hosts_load_and_a_presets_in_one_tick_each_win_as_their_order_says() {
    let pedal = Mapping::new(Source::any(Control::Cc(7)));
    let host_block = {
        let rig = Rig::new();
        rig.synth
            .parts
            .learn()
            .map(&rig.synth.params.cutoff, pedal)
            .expect("mapped");
        rig.synth.window.set(6);
        ticks(&rig);
        rig.library.load(&factory("Init")).expect("loaded");
        ticks(&rig);
        rig.synth.parts.saved().save()
    };
    let learned = |rig: &Rig| {
        rig.synth
            .parts
            .learn()
            .mapping(rig.synth.params.cutoff.id())
            .copied()
    };

    let rig = Rig::new();
    rig.library.load(&factory("Bright")).expect("loaded");
    rig.synth.parts.saved().load(&host_block).expect("loaded");
    ticks(&rig);
    let current = rig.current().expect("current");
    assert_eq!((current.preset, current.modified), (factory("Init"), false));
    assert_eq!(rig.synth.params.cutoff.get(), 1_000.0);
    assert_eq!(rig.synth.window.get(), 6);
    assert_eq!(learned(&rig), Some(pedal));

    let rig = Rig::new();
    rig.synth.parts.saved().load(&host_block).expect("loaded");
    rig.library.load(&factory("Bright")).expect("loaded");
    ticks(&rig);
    let current = rig.current().expect("current");
    assert_eq!(
        (current.preset, current.modified),
        (factory("Bright"), false)
    );
    assert_eq!(rig.synth.params.cutoff.get(), 8_000.0);
    assert_eq!(rig.synth.window.get(), 6, "the host's window, kept");
    assert_eq!(learned(&rig), Some(pedal), "the host's learn, kept");
    assert_eq!(rig.synth.drive.get(), 0.75);
}

/// A plugin with presets that loads none saves the same block as one
/// without presets, and a block from before presets saves back without the
/// section.
#[test]
fn an_instance_that_loads_no_preset_saves_no_section() {
    let rig = Rig::new();
    ticks(&rig);
    assert!(rig.saved()["extra"].get("haptoPreset").is_none());
    rig.synth
        .parts
        .saved()
        .load(br#"{"haptoStateVersion":1,"parameters":{"cutoff":300.0},"extra":{"window":2}}"#)
        .expect("loaded");
    ticks(&rig);
    let bytes = String::from_utf8(rig.synth.parts.saved().save()).expect("UTF-8");
    assert!(!bytes.contains("haptoPreset"), "{bytes}");
}

/// The block's section names no preset, so the load reads none current, and
/// a save before the tick that applies it writes no section, though the
/// session still holds the block's.
#[test]
fn a_hosts_save_right_after_its_load_writes_the_preset_as_the_load_read_it() {
    let rig = Rig::new();
    let block = br#"{"haptoStateVersion":1,"parameters":{"cutoff":300.0},"extra":{"haptoPreset":{"modified":true}}}"#;
    rig.synth.parts.saved().load(block).expect("loaded");
    assert_eq!(rig.current(), None);
    assert!(
        rig.saved()["extra"].get("haptoPreset").is_none(),
        "{}",
        rig.saved()
    );
    ticks(&rig);
    assert!(
        rig.saved()["extra"].get("haptoPreset").is_none(),
        "{}",
        rig.saved()
    );
}
