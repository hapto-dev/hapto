//! Loom models of the protocol that keeps a processor in step with the
//! plugin's offers, on the real queues, `CiQueues::start`,
//! `before_process`, `Told` and `CiMain::tick`:
//! - A block's start, its take and its requests race a tick. Whatever the
//!   interleaving, a request that the plugin grants reaches the processor
//!   once, at its frame, and one that it refuses is undone once, so the
//!   processor ends with the plugin's offers.
//! - The tick's drain of the requests that blocks passed, then of the inbox,
//!   races a block's take and its requests. Whatever the interleaving, a
//!   tick that read a request's number has every packet of the request.
//!
//! The block runs with `in_band` set for its start and not for the rest,
//! so it leaves the replies' queue to the tick and the models race only the
//! queues of the protocol. The request is a Set Profile Off of MIDI-CI
//! version 1, which takes three packets.

use loom::sync::Arc;

use hapto_ci::{Address, Body, Identity, Message, Muid, Offer, ProfileChange, ProfileId};
use hapto_ump::{Event, EventList, SysEx7};

use super::report::Reports;
use super::told::Passed;
use super::{
    AtomicBool, AtomicU32, CiLists, CiMain, CiQueues, NO_MUID, ReportKinds, Taking, Timed, To,
    Told, before_process,
};
use crate::{Plugin, PluginInfo, Processor, SavedState, Status};

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);

/// A piano that offers the Piano Profile on channel 1, on, and does as a
/// Set Profile asks unless `refuse` is set.
struct Piano {
    on: bool,
    refuse: bool,
}

impl Plugin for Piano {
    const INFO: PluginInfo = PluginInfo {
        name: "Loom",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.loom",
        vst3_class_id: [0; 16],
        au_codes: crate::AuCodes {
            subtype: *b"Loom",
            manufacturer: *b"Hapt",
        },
        category: crate::Category::Instrument,
        features: &[],
        layouts: &[],
        midi_input: true,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    const MIDI_CI: Option<Identity> = Some(Identity {
        manufacturer: [0x7D, 0, 0],
        family: 1,
        model: 1,
        revision: [0, 1, 0, 0],
    });
    type Params = ();
    type Processor = Log;

    fn new(_: (), _: crate::Parts) -> Self {
        Piano {
            on: true,
            refuse: false,
        }
    }

    fn activate(&mut self, _: &crate::ProcessSetup) -> Log {
        Log::default()
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        if !self.refuse {
            self.on = change.on;
        }
    }
}

/// Keeps the piano's state from each offer that it receives.
#[derive(Debug, Default)]
struct Log {
    on: Vec<bool>,
}

impl Processor for Log {
    type Layout = crate::layout::AnyLayout;

    fn process(&mut self, _: crate::Block<'_, crate::layout::AnyLayout>) -> Status {
        Status::Sleep
    }

    fn profile(&mut self, offer: &Offer) {
        self.on.push(offer.on);
    }
}

/// Returns the saved state of a plugin without parameters, for a tick that
/// finds no preset current.
fn no_state() -> SavedState {
    let set = hapto_params::ParamSetBuilder::new().build();
    SavedState::new(&set, &hapto_session::Session::new(&set))
}

/// The queues of a shell that replies in-band, whose last block passed
/// MIDI-CI.
fn queues() -> CiQueues {
    CiQueues {
        answers: true,
        report: ReportKinds::NONE,
        in_band: AtomicBool::new(true),
        budget: None,
        inbox: crate::boundary::queue::Queue::new(),
        replies: crate::boundary::queue::Queue::new(),
        changes: crate::boundary::queue::Queue::new(),
        passed: Passed::new(),
        reports: Reports::new(),
        taken: AtomicU32::new(0),
        answered: AtomicU32::new(0),
        pushed: AtomicU32::new(0),
        sent: AtomicU32::new(0),
        muid: AtomicU32::new(NO_MUID),
        // As after the Discovery that the plugin sends when it starts, which
        // the models leave out.
        announced: AtomicBool::new(true),
    }
}

/// The audio thread's side of a block, as `Active` keeps it.
struct Side {
    taking: Taking,
    told: Told,
    changes: Vec<Timed>,
    to: Vec<To>,
    processor: Log,
}

impl Side {
    /// The side of a processor built while the piano is on.
    fn new() -> Side {
        Side::with(true)
    }

    /// The side of a processor built while the piano is `on` or off.
    fn with(on: bool) -> Side {
        Side {
            taking: Taking::default(),
            told: Told::new(vec![Offer::channel(PIANO, 0, 0, on)]),
            changes: Vec::with_capacity(super::CHANGES),
            to: Vec::new(),
            processor: Log::default(),
        }
    }

    /// Starts a block of `events`: drains the changes, then takes its
    /// MIDI-CI.
    fn start(&mut self, queues: &CiQueues, events: &[Event]) {
        let mut list = EventList::with_capacity(8);
        for &event in events {
            list.push(event);
        }
        let found = self.told.found();
        queues.start(
            true,
            &mut list,
            &[],
            &mut self.taking,
            found,
            &mut self.changes,
        );
    }

    /// The rest of the block: the changes, then its requests, numbered for
    /// the tick and passed at their frames.
    fn rest(&mut self, queues: &CiQueues) {
        let mut out = EventList::with_capacity(8);
        let lists = CiLists {
            to: &mut self.to,
            changes: &mut self.changes,
            reports: None,
            told: &mut self.told,
        };
        before_process(queues, false, &mut self.processor, &mut out, lists);
        self.told.pass_until(u32::MAX, &mut self.processor);
    }
}

/// Returns a Set Profile Off of the piano from an initiator to `to`, of
/// MIDI-CI version 1, as a block's three packets at frame 5.
fn set_off(to: Muid) -> Vec<Event> {
    request(to, Body::SetProfileOff { profile: PIANO })
}

/// Returns a Set Profile On of the piano, as `set_off` does.
fn set_on(to: Muid) -> Vec<Event> {
    request(
        to,
        Body::SetProfileOn {
            profile: PIANO,
            channels: 1,
        },
    )
}

fn request(to: Muid, body: Body<'_>) -> Vec<Event> {
    let from = Muid::new(0x0A1B2C3).expect("28 bits");
    let message = Message {
        version: 0x01,
        ..Message::new(0, Address::Channel(0), from, to, body)
    };
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    let mut events = Vec::new();
    SysEx7::packets(0, &bytes, |words| events.push(Event::new(5, words)));
    assert_eq!(events.len(), 3);
    events
}

/// A block with a Set Profile Off races a tick, and then a quiet tick and a
/// block run twice. Returns what the processor received and the plugin's
/// state.
///
/// The block runs on this thread, which loom runs first, so its first run
/// ticks after every push, and its search then moves the tick earlier. Loom
/// keeps only the last access to each atomic, so a tick that ran first
/// would be hidden by the block's own load of a queue's tail before its
/// store, and loom would find no race to try.
fn a_tick_racing_a_block(refuse: bool) -> (Vec<bool>, bool) {
    let queues = Arc::new(queues());
    let plugin = Piano { on: true, refuse };
    let main = CiMain::new(
        &plugin,
        &queues,
        &hapto_params::ParamSetBuilder::new().build(),
    );
    let request = set_off(queues.muid().expect("a responder"));
    let tick = {
        let queues = Arc::clone(&queues);
        loom::thread::spawn(move || {
            let (mut main, mut plugin) = (main, plugin);
            main.tick(&mut plugin, &queues, &no_state());
            (main, plugin)
        })
    };
    let mut side = Side::new();
    side.start(&queues, &request);
    side.rest(&queues);
    let (mut main, mut plugin) = tick.join().expect("the main thread");
    for _ in 0..2 {
        main.tick(&mut plugin, &queues, &no_state());
        side.start(&queues, &[]);
        side.rest(&queues);
    }
    (side.processor.on, plugin.on)
}

#[test]
fn loom_a_request_that_the_plugin_grants_reaches_the_processor_once_whatever_the_tick_does() {
    loom::model(|| {
        let (on, plugin) = a_tick_racing_a_block(false);
        assert!(!plugin);
        assert_eq!(on, [false], "at its frame, and nothing after");
    });
}

#[test]
fn loom_a_request_that_the_plugin_refuses_is_undone_once_whatever_the_tick_does() {
    loom::model(|| {
        let (on, plugin) = a_tick_racing_a_block(true);
        assert!(plugin);
        assert_eq!(on, [false, true], "at its frame, then undone once");
    });
}

/// A block with a Set Profile On races a tick in which the plugin first
/// turns the piano off itself, and then a quiet tick and a block run twice.
/// Whatever the interleaving, the processor hears the plugin's own change
/// only if its block drained it before the request, and so it never turns
/// the piano off after the request turned it on.
#[test]
fn loom_a_change_that_a_tick_sent_before_it_read_a_request_is_dropped() {
    loom::model(|| {
        let queues = Arc::new(queues());
        let plugin = Piano {
            on: true,
            refuse: false,
        };
        let main = CiMain::new(
            &plugin,
            &queues,
            &hapto_params::ParamSetBuilder::new().build(),
        );
        let request = set_on(queues.muid().expect("a responder"));
        let tick = {
            let queues = Arc::clone(&queues);
            loom::thread::spawn(move || {
                let (mut main, mut plugin) = (main, plugin);
                plugin.on = false;
                main.tick(&mut plugin, &queues, &no_state());
                (main, plugin)
            })
        };
        let mut side = Side::new();
        side.start(&queues, &request);
        side.rest(&queues);
        let (mut main, mut plugin) = tick.join().expect("the main thread");
        for _ in 0..2 {
            main.tick(&mut plugin, &queues, &no_state());
            side.start(&queues, &[]);
            side.rest(&queues);
        }
        assert!(plugin.on, "the request came after the plugin's own change");
        let on = side.processor.on;
        assert!(
            on == [true] || on == [false, true],
            "the request at its frame, after the plugin's own change if the block heard it: {on:?}"
        );
    });
}

/// A block's start written out as `CiQueues::start` runs it, its drain of
/// the changes and then its take, with a yield between the two, so that
/// loom's first run ticks between them. Loom can't stop a block inside
/// `CiQueues::start`, because a tick's push loads a queue's tail before it
/// stores it, which hides the race from its search, so the model of the
/// real `start` above can't tell the two orders apart, and this one shows
/// why the order matters. With `take_first`, the steps run the other way.
fn start_in_two_steps(side: &mut Side, queues: &CiQueues, events: &[Event], take_first: bool) {
    let mut list = EventList::with_capacity(8);
    for &event in events {
        list.push(event);
    }
    let drain = |changes: &mut Vec<Timed>| {
        changes.clear();
        let _ = queues.changes.drain(|packet| changes.push(packet));
    };
    if !take_first {
        drain(&mut side.changes);
        loom::thread::yield_now();
    }
    let found = side.told.found();
    found.clear();
    super::take::take_ci(
        &mut list,
        &[],
        &mut side.taking,
        &queues.inbox,
        &queues.taken,
        found,
    );
    if take_first {
        loom::thread::yield_now();
        drain(&mut side.changes);
    }
}

/// A block whose start is written out in two steps, with a Set Profile On
/// of the piano, off, that the plugin grants, races a tick. Returns what
/// the processor received.
fn a_tick_inside_a_start(take_first: bool) -> Vec<bool> {
    let queues = Arc::new(queues());
    let plugin = Piano {
        on: false,
        refuse: false,
    };
    let main = CiMain::new(
        &plugin,
        &queues,
        &hapto_params::ParamSetBuilder::new().build(),
    );
    let request = set_on(queues.muid().expect("a responder"));
    let tick = {
        let queues = Arc::clone(&queues);
        loom::thread::spawn(move || {
            let (mut main, mut plugin) = (main, plugin);
            main.tick(&mut plugin, &queues, &no_state());
            (main, plugin)
        })
    };
    let mut side = Side::with(false);
    start_in_two_steps(&mut side, &queues, &request, take_first);
    side.rest(&queues);
    let (mut main, mut plugin) = tick.join().expect("the main thread");
    for _ in 0..2 {
        main.tick(&mut plugin, &queues, &no_state());
        side.start(&queues, &[]);
        side.rest(&queues);
    }
    assert!(plugin.on);
    side.processor.on
}

#[test]
fn loom_a_start_that_drains_the_changes_before_its_take_passes_a_request_once() {
    loom::model(|| {
        assert_eq!(a_tick_inside_a_start(false), [true], "once, at its frame");
    });
}

/// The tick's start: the numbers of the requests that blocks passed, then
/// the inbox, as `CiMain::tick` drains them. With `pause`, the tick yields
/// between the two, so loom's search also tries a block that runs whole
/// between them.
fn tick_start(queues: &CiQueues, pause: bool) -> (Vec<Offer>, u32, Vec<[u32; 4]>) {
    let (mut places, mut seen) = (Vec::new(), 0);
    queues.passed.drain(&mut places, &mut seen);
    if pause {
        loom::thread::yield_now();
    }
    let mut packets = Vec::new();
    queues.inbox.drain(|packet| packets.push(packet.words));
    (places, seen, packets)
}

/// A block takes a Set Profile Off and numbers it on this thread, which
/// loom runs first, while the tick drains the numbers and then the inbox.
/// Asserts that a tick that read the request's number has every packet of
/// it.
fn a_tick_s_start_racing_a_block(pause: bool) {
    let queues = Arc::new(queues());
    let muid = Muid::new(0x0123_4567).expect("28 bits");
    queues
        .muid
        .store(muid.value(), std::sync::atomic::Ordering::Relaxed);
    let request = set_off(muid);
    let tick = {
        let queues = Arc::clone(&queues);
        loom::thread::spawn(move || tick_start(&queues, pause))
    };
    let mut side = Side::new();
    side.start(&queues, &request);
    side.rest(&queues);
    assert_eq!(side.processor.on, [false], "at its frame");
    let (places, seen, packets) = tick.join().expect("the main thread");
    let words: Vec<[u32; 4]> = request.iter().map(|event| event.words).collect();
    if seen == 1 {
        assert_eq!(places.len(), 1);
        assert_eq!(packets, words, "a number without its request");
    } else {
        assert_eq!(seen, 0);
        assert!(places.is_empty());
        assert!(words.starts_with(&packets), "{packets:?}");
    }
}

#[test]
fn loom_a_tick_that_read_a_request_s_number_has_all_of_its_packets() {
    loom::model(|| a_tick_s_start_racing_a_block(false));
}

#[test]
fn loom_a_tick_that_read_a_request_s_number_has_all_of_its_packets_after_a_pause() {
    loom::model(|| a_tick_s_start_racing_a_block(true));
}
