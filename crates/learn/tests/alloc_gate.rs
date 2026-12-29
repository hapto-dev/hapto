//! Learn's audio entry neither allocates nor frees, including the
//! first block after a publish, when it takes a new table, a block whose
//! shared controllers it copies, and a block with no room for some copies.
//! Nor does the read of the reassigned controllers, which a plugin may make at
//! each tick.

hapto_testkit::install_alloc_gate!();

mod common;

use std::sync::Arc;

use hapto_learn::{
    CcReservation, Config, Control, Learn, Learned, Mapping, NrpnReservation, Remap,
    SharedControllers, Source, Takes, Target,
};
use hapto_midi::{Channel, Group};
use hapto_params::{
    Declarer, Float, FloatDecl, Kind, ParamDecl, ParamSet, ParamSetBuilder, Range, audio_thread,
};
use hapto_testkit::alloc::assert_no_allocations;
use hapto_ump::{
    Attribute, ChannelMessage, ChannelVoice, Event, EventList, Midi1Message, Midi1Voice, Upgrade,
};

const TARGETS: usize = 256;

fn set() -> Arc<ParamSet> {
    let mut builder = ParamSetBuilder::new();
    for index in 0..TARGETS {
        let key: &'static str = Box::leak(format!("p{index}").into_boxed_str());
        builder
            .add(ParamDecl::new(
                key,
                key,
                Kind::Continuous(
                    Range::new(20.0, 20_000.0, 0.0, Some(1_000.0)).expect("a valid range"),
                ),
                1_000.0,
            ))
            .expect("valid");
    }
    builder.build()
}

fn source(index: usize) -> Source {
    let control = match index % 3 {
        0 => Control::Cc((index / 3 % 5) as u8 + 1),
        1 => Control::Nrpn(300 + (index / 3 % 2) as u16),
        _ => Control::Note(60 + (index / 3 % 2) as u8),
    };
    Source {
        control,
        group: index.is_multiple_of(2).then_some(0),
        channel: (index % 4 < 2).then_some(1),
    }
}

/// Returns one block of everything that learn reads and some that it doesn't,
/// upgraded to MIDI 2.0 as an exporter does.
fn events() -> EventList {
    let on = |message| {
        Midi1Voice {
            group: 0,
            channel: 1,
            message,
        }
        .event(0)
    };
    let midi2 = |message| {
        ChannelVoice {
            group: 0,
            channel: 1,
            message,
        }
        .event(0)
    };
    let cc = |controller, value| on(Midi1Message::ControlChange { controller, value });
    let mut sent = Vec::new();
    for value in [0, 64, 127] {
        sent.extend((1..=5).map(|controller| cc(controller, value)));
        sent.extend([cc(99, 2), cc(98, 44), cc(6, value), cc(38, value)]);
        // NRPN 301's high byte alone: a binding that is not coarse skips
        // it, and an armed capture stages it as waiting for its low byte.
        sent.extend([cc(99, 2), cc(98, 45), cc(6, value)]);
        sent.extend([cc(101, 0), cc(100, 0), cc(6, value)]);
        sent.push(on(Midi1Message::NoteOn {
            note: 60,
            velocity: value,
        }));
        sent.push(on(Midi1Message::NoteOff {
            note: 60,
            velocity: 0,
        }));
    }
    sent.push(midi2(ChannelMessage::ControlChange {
        controller: 2,
        value: u32::MAX,
    }));
    sent.push(midi2(ChannelMessage::AssignableController {
        bank: 2,
        index: 45,
        value: 1 << 30,
    }));
    sent.push(midi2(ChannelMessage::NoteOn {
        note: 61,
        velocity: 0,
        attribute: Attribute::NONE,
    }));
    sent.push(Event::new(0, [0x3016_7E7F, 0x0D70_0201, 0, 0]));
    common::upgraded(&mut Upgrade::new(), &sent)
}

#[test]
fn dispatch_neither_allocates_nor_frees() {
    let set = set();
    let ids: Vec<_> = set.ids().collect();
    let (mut learn, mut audio) = Learn::new(&set, Config::default());
    let mut events = events();

    assert_no_allocations("a block with nothing mapped", || audio.process(&mut events));

    for (index, &id) in ids.iter().enumerate() {
        learn.map(id, Mapping::new(source(index))).expect("legal");
    }
    assert_no_allocations("the first block after a publish", || {
        audio.process(&mut events)
    });
    assert_no_allocations("warm blocks", || {
        for _ in 0..64 {
            audio.process(&mut events);
        }
    });

    // Every buffer of the snapshot has held a table by now; each publish
    // drops one on this thread, outside the gate, and the block after
    // takes the new one without freeing the old.
    for &id in &ids[..4] {
        learn.unmap(id).expect("mapped");
        assert_no_allocations("a block after a later publish", || {
            audio.process(&mut events)
        });
    }
    // The gate ran real dispatch: every target was reached.
    let moved = ids.iter().filter(|&&id| set.value(id) != 1_000.0).count();
    assert_eq!(moved, TARGETS);

    // Staging a capture while armed allocates nothing either.
    learn
        .arm(ids[0], Takes::CONTROLLER | Takes::NOTE)
        .expect("known");
    assert_no_allocations("armed blocks", || {
        for _ in 0..8 {
            audio.process(&mut events);
        }
    });
    assert!(learn.poll().is_some(), "the gate ran real capture");
}

#[test]
fn dispatch_that_tells_the_host_neither_allocates_nor_frees() {
    let set = set();
    let ids: Vec<_> = set.ids().collect();
    let mut config = Config::default();
    config.tell_host = true;
    let (mut learn, mut audio) = Learn::new(&set, config);
    let mut host = set.take_host_event_drain().expect("the first drain");
    for (index, &id) in ids.iter().enumerate() {
        learn.map(id, Mapping::new(source(index))).expect("legal");
    }
    let mut events = events();
    audio.process(&mut events);
    assert_no_allocations("blocks whose learned writes the host hears", || {
        for _ in 0..64 {
            audio.process(&mut events);
        }
    });
    let mut told = 0_usize;
    host.drain(|_| told += 1);
    assert!(told > TARGETS, "the gate ran real relays");
    host.finish(|_| {});
}

#[test]
fn capturing_with_reservations_neither_allocates_nor_frees() {
    // A plugin that reserves controllers makes every captured controller
    // check them, on the audio thread.
    let set = set();
    let ids: Vec<_> = set.ids().collect();
    let mut config = Config::default();
    config.reserved_ccs = vec![
        CcReservation::new(Some(0), Some(1), 4, 5).expect("legal"),
        CcReservation::new(None, None, 90, 100).expect("legal"),
    ];
    config.reserved_nrpns = vec![NrpnReservation::new(None, Some(2), 5_000, 5_010).expect("legal")];
    let (mut learn, mut audio) = Learn::new(&set, config);
    let mut events = events();

    learn
        .arm(ids[0], Takes::CONTROLLER | Takes::NOTE)
        .expect("known");
    assert_no_allocations("armed blocks with reservations", || {
        for _ in 0..8 {
            audio.process(&mut events);
        }
    });
    let Some(Learned::Mapped { mapping, .. }) = learn.poll() else {
        panic!("the gate ran real capture");
    };
    assert!(
        !matches!(mapping.source.control, Control::Cc(4 | 5)),
        "a reserved controller was captured: {mapping:?}"
    );
}

#[test]
fn an_exclusive_learn_neither_allocates_nor_frees() {
    let set = set();
    let ids: Vec<_> = set.ids().collect();
    let mut config = Config::default();
    config.exclusive = true;
    let (mut learn, mut audio) = Learn::new(&set, config);
    // Runs a block and returns how many messages learn removed. Each block is
    // a new list, because learn removes messages from it.
    let mut removed = |what: &str| {
        let mut block = events();
        let sent = block.as_slice().len();
        assert_no_allocations(what, || audio.process(&mut block));
        sent - block.as_slice().len()
    };

    assert_eq!(removed("a block with nothing mapped"), 0);
    learn
        .arm(ids[0], Takes::CONTROLLER | Takes::NOTE)
        .expect("known");
    assert_ne!(removed("a block that teaches"), 0);
    learn.cancel();
    for (index, &id) in ids.iter().enumerate() {
        learn.map(id, Mapping::new(source(index))).expect("legal");
    }
    assert_ne!(removed("the first block after a publish"), 0);
    for _ in 0..64 {
        assert_ne!(removed("a warm block"), 0);
    }
}

#[test]
fn rewriting_a_remap_s_controllers_neither_allocates_nor_frees() {
    let set = set();
    let remaps = [Remap::new("sustain", 64), Remap::new("soft", 67)];
    let mut config = Config::default();
    config.remaps = remaps.to_vec();
    let (mut learn, mut audio) = Learn::new(&set, config);
    // Runs a block and returns how many of its messages play a remap.
    let mut played = |what: &str| {
        let mut block = events();
        assert_no_allocations(what, || audio.process(&mut block));
        let mut messages = block.as_slice().iter().map(Event::channel_voice);
        let remap = |controller| remaps.iter().any(|remap| remap.controller() == controller);
        messages
            .by_ref()
            .filter(|voice| {
                matches!(
                    voice,
                    Some(ChannelVoice { message: ChannelMessage::ControlChange { controller, .. }, .. })
                        if remap(*controller)
                )
            })
            .count()
    };

    assert_eq!(played("a block with nothing taught"), 0);
    learn.arm(remaps[0], Takes::CONTROLLER).expect("a remap");
    assert_eq!(played("a block that teaches"), 0);
    learn.cancel();
    let mut reversed = Mapping::new(Source::any(Control::Cc(1)));
    reversed.curve = reversed.curve.inverted();
    learn.map(remaps[0], reversed).expect("legal");
    learn
        .map(remaps[1], Mapping::new(Source::any(Control::Nrpn(300))))
        .expect("legal");
    assert_ne!(played("the first block after a publish"), 0);
    for _ in 0..64 {
        assert_ne!(played("a warm block"), 0);
    }
}

#[test]
fn sharing_controllers_neither_allocates_nor_frees() {
    let set = set();
    let ids: Vec<_> = set.ids().collect();
    let remaps = [Remap::new("sustain", 64), Remap::new("soft", 67)];
    let mut config = Config::default();
    config.exclusive = true;
    config.remaps = remaps.to_vec();
    let (mut learn, mut audio) = Learn::new(&set, config);
    // Controller 1 plays the sustain pedal and is shared, so each of its
    // messages is copied. Controller 2 moves a parameter and is shared, and
    // controller 3 plays the soft pedal and isn't, so its rewrite waits for
    // the copies.
    learn
        .map(remaps[0], Mapping::new(Source::any(Control::Cc(1))))
        .expect("legal");
    learn
        .map(ids[0], Mapping::new(Source::any(Control::Cc(2))))
        .expect("legal");
    learn
        .map(remaps[1], Mapping::new(Source::any(Control::Cc(3))))
        .expect("legal");
    let mut shared = SharedControllers::new();
    shared.share(Group::FIRST, Channel::number(2), [1, 2, 64]);
    learn.set_shared(&shared);
    // Runs a block and returns how many messages it gained. Each block is a
    // new list, with room for the copies.
    let mut gained = |what: &str| {
        let mut block = events();
        let sent = block.as_slice().len();
        assert_no_allocations(what, || audio.process(&mut block));
        assert_eq!(block.dropped(), 0, "{what}");
        block.as_slice().len() as isize - sent as isize
    };

    assert!(gained("the first block after a publish") > 0);
    for _ in 0..64 {
        assert!(gained("a warm block") > 0);
    }
    // A list that changes at a tick, published on this thread, reaches the
    // next block, which takes it without freeing the old.
    for controller in [3, 4, 5] {
        shared.share(Group::FIRST, Channel::number(2), [controller]);
        learn.set_shared(&shared);
        gained("a block after the list changed");
    }
    learn.set_shared(&SharedControllers::new());
    assert!(gained("a block after the list was emptied") < 0);
}

#[test]
fn copies_that_find_no_room_neither_allocate_nor_free() {
    let set = set();
    let sustain = Remap::new("sustain", 64);
    let mut config = Config::default();
    config.remaps = vec![sustain];
    let (mut learn, mut audio) = Learn::new(&set, config);
    learn
        .map(sustain, Mapping::new(Source::any(Control::Cc(11))))
        .expect("legal");
    let mut shared = SharedControllers::new();
    shared.share(Group::FIRST, Channel::FIRST, [11, 64]);
    learn.set_shared(&shared);
    // 64 messages of a shared controller that plays the sustain pedal, so
    // each one gets a copy, in lists from no room for a copy to room for all.
    let sent: Vec<Event> = (0..64)
        .map(|value| {
            let message = Midi1Message::ControlChange {
                controller: 11,
                value,
            };
            Midi1Voice {
                group: 0,
                channel: 0,
                message,
            }
            .event(0)
        })
        .collect();
    let mut upgrade = Upgrade::new();
    for room in [64, 65, 100, 127, 128] {
        let mut events = EventList::with_capacity(room);
        upgrade.block(&sent, &mut events);
        assert_no_allocations("a list short of room", || audio.process(&mut events));
        assert_eq!(events.as_slice().len(), room);
        assert_eq!(events.dropped() as usize, 128 - room);
    }
}

/// A target that counts what it is told, allocating nothing.
struct Counting;

impl Target for Counting {
    fn begin(&mut self) {}
    fn apply(&mut self, normalized: f64) {
        std::hint::black_box(normalized);
    }
    fn end(&mut self) {}
}

#[test]
fn staging_ui_targets_and_polling_neither_allocate_nor_free() {
    // The audio thread stages, and a poll tick, busy or idle,
    // allocates nothing.
    let set = set();
    let (mut learn, mut audio) = Learn::new(&set, Config::default());
    for index in 0..16 {
        let key: &'static str = Box::leak(format!("custom{index}").into_boxed_str());
        let id = learn.register(key, Box::new(Counting)).expect("free");
        learn.map(id, Mapping::new(source(index))).expect("legal");
    }
    let mut events = events();
    assert_no_allocations("the first block after a publish", || {
        audio.process(&mut events)
    });
    assert_no_allocations("warm blocks and busy polls", || {
        for _ in 0..8 {
            audio.process(&mut events);
            assert!(learn.poll().is_none());
        }
    });
    assert_no_allocations("idle polls", || {
        for _ in 0..32 {
            assert!(learn.poll().is_none());
        }
    });
}

#[test]
fn dispatch_to_parameters_made_at_run_time_neither_allocates_nor_frees() {
    let set = ParamSetBuilder::new().build();
    let made: Vec<Float> = (0..TARGETS)
        .map(|_| {
            let decl = FloatDecl::new("level", "Level", 20.0..=20_000.0, 1_000.0);
            Declarer::run_time_one(&set, Box::new(|_| None), decl).0
        })
        .collect();
    let (mut learn, mut audio) = Learn::new(&set, Config::default());
    let mut events = events();
    // Under the audio thread's mark too: a store let go here would panic.
    let mut block = |audio: &mut hapto_learn::LearnAudio| {
        let _mark = audio_thread::enter();
        audio.process(&mut events);
    };

    for (index, param) in made.iter().enumerate() {
        learn
            .map(param, Mapping::new(source(index)))
            .expect("legal");
    }
    assert_no_allocations("the first block after a publish", || block(&mut audio));
    assert_no_allocations("warm blocks", || {
        for _ in 0..64 {
            block(&mut audio);
        }
    });
    let moved = made.iter().filter(|param| param.get() != 1_000.0).count();
    assert_eq!(moved, TARGETS, "the gate ran real dispatch");

    // The plugin lets some go: learn unmaps them at its poll and publishes.
    // The block after takes the new table and drops nothing: the old one,
    // which still routes to them, drops on this thread at a later publish.
    let mut made = made;
    made.truncate(TARGETS - 4);
    assert!(learn.poll().is_none());
    assert_eq!(learn.len(), TARGETS - 4);
    assert_no_allocations("the block after a publish that let some go", || {
        block(&mut audio);
    });
}

#[test]
fn reading_the_reassigned_controllers_does_not_allocate() {
    const SUSTAIN: Remap = Remap::new("sustain", 64);
    let set = set();
    let mut config = Config::default();
    config.remaps = vec![SUSTAIN];
    let (mut learn, _audio) = Learn::new(&set, config);
    for (index, id) in set.ids().enumerate() {
        learn.map(id, Mapping::new(source(index))).expect("legal");
    }
    let pedal = Mapping::new(Source::any(Control::Cc(80)));
    learn.map(SUSTAIN, pedal).expect("legal");
    let read = || learn.reassigned_controllers(Group::FIRST, Channel::number(2));
    let mut found = 0;
    assert_no_allocations("reading the controllers", || found = read().count());
    assert!(
        read().any(|(_, controller)| controller == 64),
        "the remap's own"
    );
    assert!(found > 2, "the gate read real mappings");
}
