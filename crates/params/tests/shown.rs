//! The values that the host shows and doesn't record: a sync from the audio
//! thread, a learned write and the write of a host that maps a controller to
//! the parameter itself, each parameter once with its newest value,
//! after the gesture that the host hears on it. A value that nothing shows has
//! the host re-read every value, and a value that the host writes back is
//! known as an echo.

use std::sync::Arc;

use hapto_params::{
    Declarer, FloatDecl, HostEvent, HostEventDrain, Kind, Origin, ParamDecl, ParamId, ParamSet,
    ParamSetBuilder, RELAY_IDLE_TICKS,
};

/// How many ticks values wait before the host re-reads every value.
const LATE_TICKS: usize = 30;

/// How many ticks a shown value is remembered.
const ECHO_TICKS: usize = 30;

/// Parameters from 0 to 10 in steps of 1, at 5, under `keys`.
fn set_of(keys: &[&'static str]) -> Arc<ParamSet> {
    let mut builder = ParamSetBuilder::new();
    for &key in keys {
        let kind = Kind::continuous(0.0, 10.0, 1.0, None);
        builder
            .add(ParamDecl::new(key, key, kind, 5.0))
            .expect("valid");
    }
    builder.build()
}

/// What an exporter shows its host now, each value in real units.
fn shown(set: &ParamSet) -> Vec<(ParamId, f32)> {
    let mut shown = Vec::new();
    set.show_values(|id, normalized| {
        shown.push((id, (normalized * 10.0) as f32));
        true
    });
    shown
}

/// One main-thread tick, after which nothing waits for the drain. Returns
/// what the host heard.
fn tick(drain: &mut HostEventDrain) -> Vec<HostEvent> {
    let mut heard = Vec::new();
    drain.drain(|event| heard.push(event));
    drain.tick(|event| heard.push(event));
    heard
}

#[test]
fn a_sync_and_a_learned_write_are_shown_once_with_the_newest_value() {
    let set = set_of(&["a", "b", "c"]);
    let [a, b, _] = ["a", "b", "c"].map(|key| set.id(key).expect("declared"));
    let audio = set.audio();
    assert_eq!(shown(&set), []);
    assert!(audio.sync(b, 7.4), "snapped to 7");
    audio.learned_write(a, 0.2);
    assert!(audio.sync(b, 8.0));
    // In the order that they first moved, each one once.
    assert_eq!(shown(&set), [(b, 8.0), (a, 2.0)]);
    assert_eq!(shown(&set), []);
    assert!(!set.take_rescan(), "no re-read");

    // A write that changes nothing, and a value that isn't finite.
    assert!(!audio.sync(b, 8.3));
    assert!(!audio.sync(b, f32::NAN));
    audio.learned_write(a, 0.21);
    audio.learned_write(a, f64::NAN);
    assert_eq!(shown(&set), []);
    // Every place of the ring is used again, many times.
    for round in 0..20_u8 {
        let real = f32::from(round % 2);
        assert!(audio.sync(a, real));
        assert!(audio.sync(b, real));
        assert_eq!(shown(&set), [(a, real), (b, real)], "round {round}");
    }
}

#[test]
fn a_write_by_a_host_that_maps_the_controller_is_shown_when_it_changes_the_value() {
    let set = set_of(&["a"]);
    let a = set.id("a").expect("declared");
    let audio = set.audio();
    let changes = set.changes(a);
    audio.mapped_write(a, 0.72);
    let written = set.read(a);
    assert_eq!((written.value, written.origin), (7.0, Origin::Mapped));
    assert!(written.changes > changes, "a write as any other");
    assert_eq!(shown(&set), [(a, 7.0)], "snapped, as the plugin holds it");
    // What the host writes back late is known, once.
    assert!(set.take_echo(a, 0.7));
    assert!(!set.take_echo(a, 0.7));

    // The same value again, as a host sends one in every block.
    audio.mapped_write(a, 0.72);
    assert_eq!(shown(&set), []);
    // One that the host's automation or its own control replaced.
    audio.mapped_write(a, 0.2);
    audio.host_write(a, 0.4);
    assert_eq!(shown(&set), []);
    // Two before anything shows them, and one that isn't finite.
    audio.mapped_write(a, 0.6);
    audio.mapped_write(a, f64::NAN);
    assert_eq!(shown(&set), [(a, 0.0)]);
}

#[test]
fn a_parameter_made_at_run_time_is_never_shown() {
    let set = set_of(&["a"]);
    let decl = FloatDecl::new("drive", "Drive", 0.0..=1.0, 0.0);
    let (drive, _) = Declarer::run_time_one(&set, Box::new(|_| None), decl);
    // The listed parameter holds a sync's value too, so that showing it in
    // place of the other one would be seen.
    assert!(set.audio().sync(set.id("a").expect("declared"), 1.0));
    assert_eq!(shown(&set).len(), 1);
    assert!(set.audio().sync(&drive, 0.5));
    assert_eq!(drive.get(), 0.5);
    assert_eq!(shown(&set), []);
}

#[test]
fn a_value_that_another_write_replaced_is_not_shown() {
    let set = set_of(&["a"]);
    let a = set.id("a").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    // The host's own write, which it knows.
    audio.sync(a, 7.0);
    audio.host_write(a, 0.3);
    assert_eq!(shown(&set), []);
    // A load's, after which the host reads every value.
    audio.sync(a, 7.0);
    set.program().load().restore(a, 4.0);
    assert_eq!(shown(&set), []);
    // The user's, which the host hears as an edit.
    audio.sync(a, 7.0);
    assert!(ui.write(a, 2.0));
    tick(&mut drain);
    assert_eq!(shown(&set), []);
    // Moved again, it's shown again.
    audio.sync(a, 7.0);
    assert_eq!(shown(&set), [(a, 7.0)]);
}

#[test]
fn a_value_waits_for_the_end_of_the_gesture_that_the_host_hears() {
    let set = set_of(&["a", "b"]);
    let [a, b] = ["a", "b"].map(|key| set.id(key).expect("declared"));
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    // The user holds one parameter. The other one is shown at once.
    let drag = ui.begin(a);
    drag.write(1.0);
    audio.sync(a, 7.0);
    audio.sync(b, 3.0);
    assert_eq!(shown(&set), [(b, 3.0)]);
    tick(&mut drain);
    assert_eq!(shown(&set), [], "the user holds it still");
    drop(drag);
    assert_eq!(shown(&set), [], "the host hasn't heard the end");
    tick(&mut drain);
    assert_eq!(shown(&set), [(a, 7.0)]);

    // A click that the host hasn't heard of yet: shown before it, the newer
    // value would be the older one on the host's screen.
    assert!(ui.write(a, 2.0));
    audio.sync(a, 9.0);
    assert_eq!(shown(&set), []);
    tick(&mut drain);
    assert_eq!(shown(&set), [(a, 9.0)]);

    // A relayed burst, which ends once the parameter has rested.
    audio.edit(a, 1.0);
    tick(&mut drain);
    audio.sync(a, 6.0);
    for _ in 1..RELAY_IDLE_TICKS {
        tick(&mut drain);
        assert_eq!(shown(&set), []);
    }
    tick(&mut drain);
    assert_eq!(shown(&set), [(a, 6.0)]);
}

#[test]
fn a_block_that_plays_while_the_host_hears_a_gesture_shows_nothing_inside_it() {
    let set = set_of(&["a"]);
    let a = set.id("a").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    // Each call to the host is one that a block plays during.
    let mut heard = Vec::new();
    let mut hears = |event| {
        assert_eq!(shown(&set), [], "during {event:?}");
        heard.push(event);
    };
    // A click that the host hears whole.
    assert!(ui.write(a, 1.0));
    audio.sync(a, 7.0);
    drain.drain(&mut hears);
    assert_eq!(shown(&set), [(a, 7.0)]);
    // A drag that the host hears end.
    let drag = ui.begin(a);
    drag.write(2.0);
    drain.drain(&mut hears);
    audio.sync(a, 8.0);
    drop(drag);
    drain.drain(&mut hears);
    assert_eq!(shown(&set), [(a, 8.0)]);
    // A relayed burst, which a tick ends.
    audio.sync(a, 3.0);
    audio.edit(a, 4.0);
    drain.drain(&mut hears);
    audio.sync(a, 5.0);
    for _ in 0..=RELAY_IDLE_TICKS {
        drain.tick(&mut hears);
    }
    assert_eq!(shown(&set), [(a, 5.0)]);
    // One that ends with the instance.
    audio.edit(a, 4.0);
    drain.drain(&mut hears);
    audio.sync(a, 6.0);
    drain.end_bursts(&mut hears);
    assert_eq!(shown(&set), [(a, 6.0)]);
    // One that a finish ends.
    audio.edit(a, 4.0);
    drain.drain(&mut hears);
    audio.sync(a, 7.0);
    drain.finish(&mut hears);
    assert_eq!(shown(&set), [(a, 7.0)]);
    let ends = heard.iter().filter(|event| **event == HostEvent::End(a));
    assert_eq!(ends.count(), 5, "{heard:?}");
}

#[test]
fn a_gesture_that_ended_before_a_new_drain_holds_no_value_back() {
    let set = set_of(&["a"]);
    let a = set.id("a").expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let drag = ui.begin(a);
    tick(&mut drain);
    drain.finish(|_| {});
    drop(drain);
    // The user still holds it, and the next host hears that at its first
    // tick.
    let mut drain = set.take_host_event_drain().expect("the next drain");
    set.audio().sync(a, 7.0);
    assert_eq!(shown(&set), []);
    assert_eq!(tick(&mut drain), [HostEvent::Begin(a)]);
    drain.finish(|_| {});
    drop((drain, drag));
    // A click that no drain was there for.
    assert!(ui.write(a, 1.0));
    let mut drain = set.take_host_event_drain().expect("the next drain");
    set.audio().sync(a, 7.0);
    assert_eq!(shown(&set), [(a, 7.0)]);
    assert_eq!(tick(&mut drain), []);
    // A drain that its owner dropped inside a gesture, which panics in a
    // debug build.
    if !cfg!(debug_assertions) {
        let drag = ui.begin(a);
        tick(&mut drain);
        drop((drain, drag));
        let _drain = set.take_host_event_drain().expect("the next drain");
        set.audio().sync(a, 8.0);
        assert_eq!(shown(&set), [(a, 8.0)]);
    }
}

#[test]
fn a_host_that_panics_as_it_hears_a_burst_begin_holds_no_value_back() {
    let set = set_of(&["a"]);
    let a = set.id("a").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    set.audio().edit(a, 7.0);
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        drain.drain(|_| panic!("a host's bug"));
    }));
    assert!(panicked.is_err());
    set.audio().sync(a, 8.0);
    assert_eq!(shown(&set), [(a, 8.0)]);
}

#[test]
fn a_learned_write_that_repeats_an_edit_s_value_leaves_the_edit_to_be_heard() {
    let set = set_of(&["a"]);
    let a = set.id("a").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let changes = set.changes(a);
    assert!(set.audio().edit(a, 7.0));
    set.audio().learned_write(a, 0.7);
    assert_eq!(set.changes(a), changes + 1, "it changes nothing");
    let value = HostEvent::Value {
        id: a,
        normalized: 0.7,
    };
    assert_eq!(tick(&mut drain), [HostEvent::Begin(a), value]);
    drain.finish(|_| {});
}

#[test]
fn a_value_that_the_exporter_could_not_show_waits_with_those_after_it() {
    let set = set_of(&["a", "b", "c"]);
    let ids = ["a", "b", "c"].map(|key| set.id(key).expect("declared"));
    for id in ids {
        assert!(set.audio().sync(id, 1.0));
    }
    let mut offered = Vec::new();
    set.show_values(|id, _| {
        offered.push(id);
        offered.len() < 2
    });
    assert_eq!(offered, [ids[0], ids[1]], "it stops at the one refused");
    let mut later = shown(&set);
    later.sort_by_key(|(id, _)| id.index());
    assert_eq!(later, [(ids[1], 1.0), (ids[2], 1.0)]);
    // A panic in the exporter leaves the way free for the next call.
    assert!(set.audio().sync(ids[0], 2.0));
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        set.show_values(|_, _| panic!("a host's bug"));
    }));
    assert!(panicked.is_err());
    assert!(set.audio().sync(ids[1], 2.0));
    assert_eq!(shown(&set), [(ids[1], 2.0)]);
}

#[test]
fn values_that_nothing_shows_have_the_host_re_read_every_value_after_a_while() {
    let set = set_of(&["a", "b"]);
    let [a, b] = ["a", "b"].map(|key| set.id(key).expect("declared"));
    let ui = set.take_ui().expect("the first UI handle");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    let mut late = move || {
        tick(&mut drain);
        drain.take_late()
    };
    // Nothing waits, so nothing is ever late.
    assert!((0..LATE_TICKS * 2).all(|_| !late()));
    // Two values wait, one of them written again before every tick. The host
    // is asked again only after the same time.
    audio.sync(a, 1.0);
    for round in 0..LATE_TICKS * 3 {
        audio.sync(b, (round % 10) as f32);
        assert_eq!(late(), (round + 1) % LATE_TICKS == 0, "tick {round}");
    }
    assert_eq!(shown(&set), [], "the re-read covers them");
    assert!((0..LATE_TICKS * 2).all(|_| !late()), "asked once more");
    // A block shows it in time, and the count starts again.
    audio.sync(a, 2.0);
    assert!((1..LATE_TICKS).all(|_| !late()));
    assert_eq!(shown(&set), [(a, 2.0)]);
    audio.sync(a, 3.0);
    // The tick that finds the block's work done counts nothing.
    assert!((0..LATE_TICKS).all(|_| !late()));
    assert!(late());
    // While the user holds it, blocks go on taking it, so it isn't late.
    let drag = ui.begin(a);
    audio.sync(a, 4.0);
    for _ in 0..LATE_TICKS * 3 {
        assert_eq!(shown(&set), []);
        assert!(!late());
    }
    drop(drag);
    assert!(!late());
    assert_eq!(shown(&set), [(a, 4.0)]);
}

#[test]
fn a_write_that_repeats_a_shown_value_is_an_echo_once() {
    let set = set_of(&["a", "b"]);
    let [a, b] = ["a", "b"].map(|key| set.id(key).expect("declared"));
    let audio = set.audio();
    assert!(!set.take_echo(a, 0.5), "never shown");
    for real in [1.0, 2.0, 1.0, 3.0] {
        audio.sync(a, real);
        assert_eq!(shown(&set), [(a, real)]);
    }
    // A write to another value or of another parameter is a real one.
    assert!(!set.take_echo(a, 0.9));
    let next = f64::from(0.1_f32.next_up());
    assert!(!set.take_echo(a, next), "one step from a shown one");
    assert!(!set.take_echo(b, 0.1));
    // The host writes each one back, in order, one of them as a 32-bit float
    // meanwhile.
    for normalized in [0.1, 0.2, 0.1, f64::from(0.3_f32)] {
        assert!(set.take_echo(a, normalized), "{normalized}");
    }
    assert!(!set.take_echo(a, 0.1), "both were written back");
    // A value that waits hasn't been shown.
    audio.sync(a, 8.0);
    assert!(!set.take_echo(a, 0.8));
}

#[test]
fn a_shown_value_is_forgotten_after_half_a_second() {
    let set = set_of(&["a"]);
    let a = set.id("a").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let audio = set.audio();
    let show = |real: f32| {
        audio.sync(a, real);
        assert_eq!(shown(&set), [(a, real)]);
    };
    // Twice, so that what the first round left behind is met by the second.
    for _ in 0..2 {
        show(1.0);
        for _ in 0..ECHO_TICKS / 2 {
            tick(&mut drain);
        }
        show(2.0);
        for _ in 0..ECHO_TICKS / 2 {
            tick(&mut drain);
        }
        assert!(set.take_echo(a, 0.1), "within the time");
        show(3.0);
        for _ in 0..ECHO_TICKS / 2 + 1 {
            tick(&mut drain);
        }
        assert!(!set.take_echo(a, 0.2), "past it");
        assert!(set.take_echo(a, 0.3), "shown since");
        // Shown with one value twice, the older one comes back first.
        for real in [4.0, 6.0] {
            show(real);
        }
        for _ in 0..ECHO_TICKS / 2 {
            tick(&mut drain);
        }
        show(4.0);
        assert!(set.take_echo(a, 0.4));
        for _ in 0..ECHO_TICKS / 2 + 1 {
            tick(&mut drain);
        }
        assert!(!set.take_echo(a, 0.6), "as old as the first one");
        assert!(set.take_echo(a, 0.4), "the second one");
        for _ in 0..ECHO_TICKS * 2 {
            tick(&mut drain);
        }
    }
}

/// How many values of each parameter are remembered.
const ECHOES: u16 = 64;

/// Parameters from 0 to 1024 in steps of 1, at 0, under `keys`, and what
/// shows one of them its host with the values of a range in order.
fn sweeps(keys: &[&'static str]) -> (Arc<ParamSet>, impl Fn(ParamId, std::ops::Range<u16>)) {
    let kind = || Kind::continuous(0.0, 1024.0, 1.0, None);
    let set = ParamSet::from_decls(
        keys.iter()
            .map(|&key| ParamDecl::new(key, key, kind(), 0.0)),
    )
    .expect("valid");
    let shows = Arc::clone(&set);
    let sweep = move |id: ParamId, values: std::ops::Range<u16>| {
        for real in values {
            assert!(shows.audio().sync(id, f32::from(real)));
            let mut count = 0;
            shows.show_values(|_, _| {
                count += 1;
                true
            });
            assert_eq!(count, 1);
        }
    };
    (set, sweep)
}

/// A value of [`sweeps`] as the host writes it.
fn written(real: u16) -> f64 {
    f64::from(real) / 1024.0
}

#[test]
fn the_last_values_of_each_parameter_are_remembered() {
    let (set, sweep) = sweeps(&["a", "b"]);
    let [a, b] = ["a", "b"].map(|key| set.id(key).expect("declared"));
    let mut drain = set.take_host_event_drain().expect("the first drain");
    // More values between two ticks than there is room for. Another
    // parameter's take none of it.
    sweep(b, 1..3);
    sweep(a, 1..1001);
    let echo = |id, real| set.take_echo(id, written(real));
    assert!(echo(b, 1) && echo(b, 2));
    assert!(!echo(a, 1) && !echo(a, 1000 - ECHOES));
    assert!(echo(a, 1000 - ECHOES + 1) && echo(a, 1000));
    for _ in 0..=ECHO_TICKS {
        tick(&mut drain);
    }
    assert!((1..=1000).all(|real| !echo(a, real)), "all forgotten");
}

#[test]
fn forgetting_an_old_value_keeps_the_newer_one_in_its_place() {
    let (set, sweep) = sweeps(&["a"]);
    let a = set.id("a").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    sweep(a, 1..ECHOES + 11);
    for _ in 0..ECHO_TICKS {
        tick(&mut drain);
    }
    // Places that the older values had, some of them twice.
    sweep(a, 201..200 + ECHOES * 2);
    tick(&mut drain);
    let first = 200 + ECHOES;
    assert!((first..first + ECHOES).all(|real| set.take_echo(a, written(real))));
}

#[test]
fn a_value_that_the_host_refuses_takes_no_other_one_s_place() {
    let (set, sweep) = sweeps(&["a"]);
    let a = set.id("a").expect("declared");
    sweep(a, 1..3);
    set.audio().sync(a, 3.0);
    for _ in 0..ECHOES * 2 {
        set.show_values(|_, _| false);
    }
    assert!(!set.take_echo(a, written(3)), "the host doesn't have it");
    assert!(set.take_echo(a, written(1)) && set.take_echo(a, written(2)));
}
