//! What learn writes again after a Program Change has loaded a preset: the
//! last value of each target that a controller moved after it, on any group
//! and channel, through a load that restores the mappings and a new audio
//! side. A target that learn writes on the UI thread takes it at once, inside
//! a burst, and waits while the user holds it. A target that is unmapped or
//! detached gets nothing.

mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use common::{Rig, cc, midi2, on};
use hapto_learn::{Config, Control, CustomId, Mapping, Source, Target};
use hapto_params::{Declarer, FloatDecl, HostEvent};
use hapto_ump::{Bank, ChannelMessage, Event, Midi1Message};

/// Returns a Program Change on channel 1 of group 0, as a MIDI 1.0 sender
/// sends it.
fn program_change() -> Event {
    on(0, 0, Midi1Message::ProgramChange { program: 5 })
}

/// Returns the mapping of `controller` on any group and channel.
fn any(controller: u8) -> Mapping {
    Mapping::new(Source::any(Control::Cc(controller)))
}

/// Returns a rig whose parameters `p0` and `p1` learned controllers 20 and
/// 21.
fn rig() -> Rig {
    told_rig(false)
}

/// Returns [`rig`] with learn telling the host what it writes, or not.
fn told_rig(tell_host: bool) -> Rig {
    let mut config = Config::default();
    config.tell_host = tell_host;
    let mut rig = Rig::new(2, 0.5, config);
    rig.map(0, any(20).source);
    rig.map(1, any(21).source);
    rig
}

/// Writes 0.25 to both parameters, as a preset's load does, after learn has
/// looked for newer writes, and then has learn write again what follows the
/// last Program Change.
fn load(rig: &mut Rig) {
    rig.learn.forget_replaced();
    let load = rig.set.program().load();
    for &id in &rig.ids {
        load.restore(id, 0.25);
    }
    rig.learn.write_again_after(rig.audio.program_changes());
}

#[test]
fn only_a_controller_after_the_last_program_change_is_written_again() {
    let mut rig = rig();
    rig.block(&[
        cc(20, 0),
        program_change(),
        cc(20, 127),
        cc(21, 0),
        program_change(),
        cc(21, 127),
    ]);
    assert_eq!(rig.audio.program_changes(), 2);
    load(&mut rig);
    assert_eq!((rig.value(0), rig.value(1)), (0.25, 1.0));
}

#[test]
fn a_program_change_counts_on_any_group_and_channel_in_midi_1_and_2() {
    let mut rig = rig();
    let midi2 = |bank| midi2(3, 9, ChannelMessage::ProgramChange { program: 5, bank });
    for change in [
        midi2(None),
        midi2(Some(Bank { msb: 2, lsb: 1 })),
        on(1, 15, Midi1Message::ProgramChange { program: 5 }),
    ] {
        rig.block(&[cc(20, 127), change, cc(21, 127)]);
        load(&mut rig);
        assert_eq!((rig.value(0), rig.value(1)), (0.25, 1.0));
    }
}

/// A load restores the mappings too, which are the same afterwards, and a host
/// may activate the plugin again before the tick.
#[test]
fn a_restore_of_the_mappings_and_a_new_audio_side_keep_the_last_value() {
    let mut rig = rig();
    rig.block(&[program_change(), cc(20, 127)]);
    let saved = rig.learn.save();
    rig.learn.restore(Some(&saved)).expect("readable");
    rig.audio = rig.learn.replace_audio();
    rig.block(&[cc(21, 0)]);
    load(&mut rig);
    assert_eq!((rig.value(0), rig.value(1)), (1.0, 0.0));

    // The new audio side counts on, so what came before its own Program
    // Change stays behind.
    rig.block(&[program_change(), cc(21, 127)]);
    assert_eq!(rig.audio.program_changes(), 2);
    load(&mut rig);
    assert_eq!((rig.value(0), rig.value(1)), (0.25, 1.0));
}

#[test]
fn a_curve_shapes_the_value_that_is_written_again_as_it_did_in_the_block() {
    let mut rig = rig();
    let inverted = any(20).curve.inverted();
    rig.learn
        .map(rig.ids[0], any(20).with_curve(inverted))
        .expect("legal");
    rig.block(&[program_change(), cc(20, 127)]);
    load(&mut rig);
    assert_eq!(rig.value(0), 0.0);
}

/// With learn's relay on, the host hears the controller's value after the
/// load, and never the preset's. With it off, the host hears nothing.
#[test]
fn the_host_hears_the_value_that_is_written_again_only_from_learn_s_relay() {
    for tell_host in [false, true] {
        let mut rig = rig();
        rig.learn.set_tell_host(tell_host);
        let mut host = rig.set.take_host_event_drain().expect("the first drain");
        rig.block(&[program_change(), cc(20, 127)]);
        load(&mut rig);
        assert_eq!(rig.value(0), 1.0);
        let mut heard = Vec::new();
        host.drain(|event| heard.push(event));
        let id = rig.ids[0];
        let top = HostEvent::Value {
            id,
            normalized: 1.0,
        };
        let told = [HostEvent::Begin(id), top];
        let expected: &[HostEvent] = if tell_host { &told } else { &[] };
        assert_eq!(heard, expected, "{tell_host}");
        host.finish(|_| {});
    }
}

/// A load clears the mapping of a parameter made at run time, and whatever
/// saved the parameter maps it again.
#[test]
fn a_parameter_made_at_run_time_keeps_its_last_value_when_it_is_mapped_again() {
    let mut rig = rig();
    let decl = FloatDecl::new("volume", "Volume", 0.0..=1.0, 0.5);
    let (volume, _) = Declarer::run_time_one(&rig.set, Box::new(|_| None), decl);
    rig.learn.map(&volume, any(23)).expect("legal");
    rig.block(&[program_change(), cc(23, 127)]);
    rig.learn.restore(None).expect("readable");
    assert!(rig.set.audio().sync(&volume, 0.25));
    rig.learn.map(&volume, any(23)).expect("legal");
    rig.learn.write_again_after(1);
    assert_eq!(volume.get(), 1.0);
}

/// A target that logs what learn does to it.
struct Logged {
    log: Rc<RefCell<Vec<String>>>,
    held: Rc<Cell<bool>>,
}

impl Target for Logged {
    fn begin(&mut self) {
        self.log.borrow_mut().push("begin".into());
    }

    fn apply(&mut self, normalized: f64) {
        self.log.borrow_mut().push(format!("apply {normalized}"));
    }

    fn end(&mut self) {
        self.log.borrow_mut().push("end".into());
    }

    fn held(&self) -> bool {
        self.held.get()
    }
}

/// Returns a rig with a registered target that learned controller 22, its log
/// and whether the user holds it.
#[allow(clippy::type_complexity, reason = "one test helper's return")]
fn logged() -> (Rig, CustomId, Rc<RefCell<Vec<String>>>, Rc<Cell<bool>>) {
    let mut rig = Rig::new(0, 0.0, Config::default());
    let (log, held) = (Rc::<RefCell<_>>::default(), Rc::<Cell<_>>::default());
    let logged = Logged {
        log: Rc::clone(&log),
        held: Rc::clone(&held),
    };
    let target = rig.learn.register("zoom", Box::new(logged)).expect("free");
    rig.learn.map(target, any(22)).expect("legal");
    (rig, target, log, held)
}

#[test]
fn a_registered_target_takes_its_last_value_at_once_in_the_open_burst() {
    let (mut rig, _, log, _) = logged();
    rig.block(&[program_change(), cc(22, 127)]);
    rig.learn.poll();
    // The preset's section would apply here, and overwrite the target.
    rig.learn.write_again_after(1);
    assert_eq!(*log.borrow(), ["begin", "apply 1", "apply 1"]);

    // The load restores the mappings between the two, which closes the burst.
    log.borrow_mut().clear();
    rig.block(&[program_change(), cc(22, 0)]);
    rig.learn.poll();
    let saved = rig.learn.save();
    rig.learn.restore(Some(&saved)).expect("readable");
    rig.learn.write_again_after(2);
    assert_eq!(*log.borrow(), ["apply 0", "end", "begin", "apply 0"]);
}

#[test]
fn a_registered_target_that_the_user_holds_takes_its_last_value_once_they_let_go() {
    let (mut rig, _, log, held) = logged();
    rig.block(&[program_change(), cc(22, 127)]);
    rig.learn.poll();
    log.borrow_mut().clear();
    held.set(true);
    rig.learn.write_again_after(1);
    assert_eq!(*log.borrow(), ["end"]);
    held.set(false);
    rig.learn.poll();
    assert_eq!(*log.borrow(), ["end", "begin", "apply 1"]);
}

#[test]
fn a_registered_target_that_is_unmapped_or_detached_gets_nothing() {
    for detach in [false, true] {
        let (mut rig, target, log, _) = logged();
        rig.block(&[program_change(), cc(22, 127)]);
        rig.learn.poll();
        if detach {
            assert!(rig.learn.detach(target));
        } else {
            assert!(rig.learn.unmap(target).is_some());
        }
        log.borrow_mut().clear();
        rig.learn.write_again_after(1);
        assert_eq!(*log.borrow(), [""; 0], "detached: {detach}");
    }
}

/// Each of these comes after the controller, so the controller's older value
/// isn't brought back over it. A write that the load doesn't touch stays, and
/// one that it does gives way to the preset, as it always has.
#[test]
fn a_write_that_is_newer_than_the_controller_is_left_alone() {
    let writes: [fn(&mut Rig); 5] = [
        |rig| rig.set.audio().host_write(rig.ids[0], 0.75),
        |rig| assert!(rig.set.audio().sync_untold(rig.ids[0], 0.75)),
        |rig| {
            let ui = rig.set.take_ui().expect("the first UI handle");
            assert!(ui.write(rig.ids[0], 0.75));
        },
        |rig| {
            let ui = rig.set.take_ui().expect("the first UI handle");
            assert!(ui.replay(rig.ids[0], 0.75));
        },
        |rig| rig.set.program().load().restore(rig.ids[0], 0.75),
    ];
    for tell_host in [false, true] {
        for (index, write) in writes.iter().enumerate() {
            let mut rig = told_rig(tell_host);
            rig.block(&[program_change(), cc(20, 127), cc(21, 127)]);
            write(&mut rig);
            // This preset keeps the first parameter.
            rig.learn.forget_replaced();
            rig.set.program().load().restore(rig.ids[1], 0.25);
            rig.learn.write_again_after(1);
            assert_eq!((rig.value(0), rig.value(1)), (0.75, 1.0), "write {index}");

            let mut rig = told_rig(tell_host);
            rig.block(&[program_change(), cc(20, 127), cc(21, 127)]);
            write(&mut rig);
            load(&mut rig);
            assert_eq!((rig.value(0), rig.value(1)), (0.25, 1.0), "write {index}");
        }
    }
}

#[test]
fn a_user_s_edit_of_a_parameter_made_at_run_time_is_left_alone_too() {
    let mut rig = rig();
    let decl = FloatDecl::new("volume", "Volume", 0.0..=1.0, 0.5);
    let (volume, _) = Declarer::run_time_one(&rig.set, Box::new(|_| None), decl);
    rig.learn.map(&volume, any(23)).expect("legal");
    rig.block(&[program_change(), cc(23, 127)]);
    let ui = rig.set.take_ui().expect("the first UI handle");
    assert!(ui.write(&volume, 0.25));
    rig.learn.forget_replaced();
    rig.learn.write_again_after(1);
    assert_eq!(volume.get(), 0.25);
}

/// Learn writes nothing over an equal value while it tells the host, so the
/// parameter's last writer is then the host, although the controller came
/// later.
#[test]
fn a_controller_that_found_its_value_there_already_is_written_again() {
    for tell_host in [false, true] {
        let mut rig = told_rig(tell_host);
        rig.set.audio().host_write(rig.ids[0], 1.0);
        rig.block(&[program_change(), cc(20, 127)]);
        load(&mut rig);
        assert_eq!(rig.value(0), 1.0);
    }
}

#[test]
fn automation_that_comes_between_the_load_and_the_write_is_left_alone() {
    let mut rig = rig();
    rig.block(&[program_change(), cc(20, 127), cc(21, 127)]);
    rig.learn.forget_replaced();
    let load = rig.set.program().load();
    for &id in &rig.ids {
        load.restore(id, 0.25);
    }
    rig.set.audio().host_write(rig.ids[0], 0.75);
    rig.learn.write_again_after(1);
    assert_eq!((rig.value(0), rig.value(1)), (0.75, 1.0));
}
