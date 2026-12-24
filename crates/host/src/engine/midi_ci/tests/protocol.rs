//! The protocol that keeps the processor in step with the plugin's offers,
//! with the real responder, `CiMain::tick`, `CiQueues::start`,
//! `before_process` and `Told`, one step at a time on one thread:
//! - Every order of blocks, each split into its start and the rest, and
//!   ticks, some of which push their changes after the next block's start
//!   has drained the queue, with each block's request, each of six ways
//!   for the plugin to answer, and an activation between blocks, ends with
//!   the processor in step with the plugin. No change before `process`
//!   repeats what the processor had, and each comes from a tick that had
//!   read the last request that the processor took at its frame.
//! - Requests past the room of the numbers' queue and of the inbox, a
//!   changes' queue full for many ticks, and request numbers that wrap past
//!   `u32::MAX` end in step.
//! - A list of offers as full as its room turns off an offer that it heard
//!   of as on, and a request that names a profile that the plugin offers at
//!   two levels at one place reaches the processor at the tick, as the
//!   offer that the plugin turns.

use hapto_ci::{Address, Body, Identity, Message, Muid, Offer, ProfileChange, ProfileId};

use super::{CHANGES, CiMain, CiQueues, MPE, PIANO, Quiet, ROOM, Taking, Timed, To, Told};
use super::{before_process, keep_first, no_state, packets, queues};
use crate::engine::midi_ci::CiLists;
use crate::{Event, EventList, Plugin, PluginInfo, Processor, Status};

/// How the plugin answers a Set Profile On or Off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Policy {
    /// Does as asked.
    Grant,
    /// Leaves its offers as they are.
    Refuse,
    /// Does as asked, and turning one profile on turns the other off.
    Exclusive,
    /// Does as asked, but grants MPE one channel fewer than it asks for.
    Fewer,
    /// Does as asked, and at the second tick turns the piano over itself.
    Own,
    /// Does as asked, and at the second tick stops listing MPE.
    Hide,
}

const POLICIES: [Policy; 6] = [
    Policy::Grant,
    Policy::Refuse,
    Policy::Exclusive,
    Policy::Fewer,
    Policy::Own,
    Policy::Hide,
];

/// A plugin whose offers are a list that the test sets.
struct Lists {
    offers: Vec<Offer>,
    policy: Policy,
}

fn piano(on: bool) -> Offer {
    Offer::channel(PIANO, 0, 0, on)
}

fn mpe(on: bool, channels: u16) -> Offer {
    Offer {
        channels,
        max_channels: 16,
        ..Offer::channel(MPE, 0, 1, on)
    }
}

fn same_place(a: &Offer, b: &Offer) -> bool {
    super::super::changes::same_place(a, b)
}

impl Lists {
    fn new(offers: Vec<Offer>, policy: Policy) -> Lists {
        Lists { offers, policy }
    }

    fn set(&mut self, place: &Offer, on: bool, channels: u16) {
        if let Some(offer) = self
            .offers
            .iter_mut()
            .find(|offer| same_place(offer, place))
        {
            offer.on = on;
            if on && matches!(offer.address, Address::Channel(_)) {
                let asked = if channels == 0 {
                    offer.channels
                } else {
                    channels
                };
                offer.channels = asked.clamp(1, offer.max_channels.max(1));
            }
        }
    }
}

impl Plugin for Lists {
    const INFO: PluginInfo = PluginInfo {
        name: "Lists",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.hapto.lists",
        vst3_class_id: [0; 16],
        au_codes: crate::AuCodes {
            subtype: *b"Lsts",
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
    type Processor = Quiet;

    fn new(_: (), _: crate::Parts) -> Self {
        Lists::new(Vec::new(), Policy::Grant)
    }

    fn activate(&mut self, _: &crate::ProcessSetup) -> Quiet {
        Quiet
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.extend_from_slice(&self.offers);
    }

    fn set_profile(&mut self, change: &ProfileChange) {
        let offer = change.offer;
        match self.policy {
            Policy::Refuse => {}
            Policy::Fewer if offer.profile == MPE && change.on => {
                let fewer = change.channels.saturating_sub(1).max(1);
                self.set(&offer, true, fewer);
            }
            Policy::Exclusive if change.on => {
                for other in self.offers.clone() {
                    if !same_place(&other, &offer) {
                        self.set(&other, false, 0);
                    }
                }
                self.set(&offer, true, change.channels);
            }
            _ => self.set(&offer, change.on, change.channels),
        }
    }
}

/// Keeps each offer that it receives.
#[derive(Debug, Default)]
struct Log {
    offers: Vec<Offer>,
}

impl Processor for Log {
    type Layout = crate::layout::AnyLayout;

    fn process(&mut self, _: crate::Block<'_, crate::layout::AnyLayout>) -> Status {
        Status::Sleep
    }

    fn profile(&mut self, offer: &Offer) {
        self.offers.push(*offer);
    }
}

impl Log {
    /// Returns what it received since the last call.
    fn took(&mut self) -> Vec<Offer> {
        std::mem::take(&mut self.offers)
    }
}

/// The audio thread's side of a block, as `Active` keeps it.
struct Side {
    taking: Taking,
    told: Told,
    changes: Vec<Timed>,
    to: Vec<To>,
    /// The block's MIDI in and out, emptied at each block.
    midi: EventList,
    out: EventList,
}

impl Side {
    /// The side of a processor that `plugin` builds now.
    fn new(plugin: &Lists) -> Side {
        let mut offers = Vec::new();
        plugin.profiles(&mut offers);
        keep_first(&mut offers);
        Side {
            taking: Taking::default(),
            told: Told::new(offers),
            changes: Vec::with_capacity(CHANGES),
            to: Vec::with_capacity(ROOM),
            midi: EventList::with_capacity(64),
            out: EventList::with_capacity(ROOM),
        }
    }

    /// The start of a block: the changes, then the take of `events`.
    fn take(&mut self, queues: &CiQueues, events: &[Event]) {
        self.midi.clear();
        for &event in events {
            self.midi.push(event);
        }
        let found = self.told.found();
        queues.start(
            true,
            &mut self.midi,
            &[],
            &mut self.taking,
            found,
            &mut self.changes,
        );
    }

    /// The rest of the block. Returns what reached `processor` before
    /// `process` and what reached it at the requests' frames.
    fn rest(&mut self, queues: &CiQueues, processor: &mut Log) -> (Vec<Offer>, Vec<Offer>) {
        self.out.clear();
        let lists = CiLists {
            to: &mut self.to,
            changes: &mut self.changes,
            reports: None,
            told: &mut self.told,
        };
        before_process(queues, true, processor, &mut self.out, lists);
        let before = processor.took();
        self.told.pass_until(u32::MAX, processor);
        (before, processor.took())
    }

    fn play(&mut self, queues: &CiQueues, processor: &mut Log, events: &[Event]) -> Vec<Offer> {
        self.take(queues, events);
        let (mut before, at) = self.rest(queues, processor);
        before.extend(at);
        before
    }
}

fn daw() -> Muid {
    Muid::new(0x0A1B2C3).expect("28 bits")
}

/// Returns `body` at `address` from the DAW to `to` as a block's packets at
/// `frame`.
fn request(to: Muid, address: Address, body: Body<'_>, frame: u32) -> Vec<Event> {
    let mut bytes = Vec::new();
    Message::new(0, address, daw(), to, body)
        .write(&mut bytes)
        .expect("a message");
    packets(0, &bytes)
        .into_iter()
        .map(|event| Event::new(frame, event.words))
        .collect()
}

/// A request that a block carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    None,
    PianoOn,
    PianoOff,
    MpeOn(u16),
    MpeOff,
}

const ASKS: [Ask; 5] = [
    Ask::None,
    Ask::PianoOn,
    Ask::PianoOff,
    Ask::MpeOn(3),
    Ask::MpeOff,
];

impl Ask {
    fn events(self, to: Muid) -> Vec<Event> {
        let piano = Address::Channel(0);
        let mpe = Address::Channel(1);
        match self {
            Ask::None => Vec::new(),
            Ask::PianoOn => request(
                to,
                piano,
                Body::SetProfileOn {
                    profile: PIANO,
                    channels: 1,
                },
                5,
            ),
            Ask::PianoOff => request(to, piano, Body::SetProfileOff { profile: PIANO }, 5),
            Ask::MpeOn(channels) => request(
                to,
                mpe,
                Body::SetProfileOn {
                    profile: MPE,
                    channels,
                },
                7,
            ),
            Ask::MpeOff => request(to, mpe, Body::SetProfileOff { profile: MPE }, 7),
        }
    }
}

/// When a tick's changes reach the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Push {
    /// All of them before the next step.
    Now,
    /// The first `n` of them before the next step, and the rest after the
    /// next block's start has drained the queue, as when the tick read the
    /// inbox before that block's take and pushed after its drain.
    Keep(usize),
}

/// One step of a schedule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// The start of block `k`: its drain of the changes, then its take.
    Take(usize),
    /// The rest of block `k`.
    Rest(usize),
    /// A tick, and when its changes reach the queue.
    Tick(Push),
    /// An activation builds a new processor from the plugin.
    Build,
    /// The activation installs it, and drops the changes that wait.
    Install,
}

/// What the processor believes of each place.
#[derive(Debug, Clone)]
struct View {
    offers: Vec<Offer>,
}

impl View {
    /// Applies an offer passed before `process`, and returns whether it
    /// changed what the processor believed, which a change from a tick
    /// must.
    fn apply(&mut self, offer: Offer) -> bool {
        match self.offers.iter_mut().find(|was| same_place(was, &offer)) {
            Some(was) => {
                let changed = was.on != offer.on || (offer.on && was.channels != offer.channels);
                *was = offer;
                changed
            }
            None => {
                self.offers.push(offer);
                offer.on
            }
        }
    }

    /// Returns where the view and the plugin's offers disagree.
    fn differs(&self, plugin: &[Offer]) -> Vec<(Option<Offer>, Option<Offer>)> {
        let mut wrong = Vec::new();
        for offer in plugin {
            let mine = self.offers.iter().find(|was| same_place(was, offer));
            let ok =
                mine.is_some_and(|was| agrees(Some(offer), was)) || (mine.is_none() && !offer.on);
            if !ok {
                wrong.push((mine.copied(), Some(*offer)));
            }
        }
        for mine in &self.offers {
            if mine.on && !plugin.iter().any(|offer| same_place(offer, mine)) {
                wrong.push((Some(*mine), None));
            }
        }
        wrong
    }
}

/// Returns whether `told` is the state of the plugin's `offer` at its place,
/// off where the plugin lists none.
fn agrees(offer: Option<&Offer>, told: &Offer) -> bool {
    match offer {
        Some(offer) => offer.on == told.on && (!told.on || offer.channels == told.channels),
        None => !told.on,
    }
}

/// What one tick saw and left.
struct Ticked {
    /// The blocks whose take came before it, whose requests the plugin had
    /// by its end.
    read: Vec<usize>,
    /// The plugin's offers at its end.
    offers: Vec<Offer>,
}

/// The run of one schedule, with what the test tracks beside the engine.
struct Run {
    queues: CiQueues,
    plugin: Lists,
    main: CiMain,
    muid: Muid,
    side: Side,
    view: View,
    processor: Log,
    built: Option<(Side, View)>,
    ticks: Vec<Ticked>,
    /// The tick of each packet in the changes' queue, in order.
    queued: Vec<usize>,
    /// The packets that a tick has yet to push, and their ticks.
    held: Vec<(Timed, usize)>,
    /// The ticks whose changes the current block drained at its start.
    delivered: Vec<usize>,
    /// The blocks whose take has run.
    taken: Vec<usize>,
    /// For the current processor, the block of the last request that it
    /// took at its frame for each place.
    at: Vec<(Offer, usize)>,
    /// What each step did, if the run keeps a log.
    log: Option<Vec<String>>,
}

impl Run {
    fn new(policy: Policy, logs: bool) -> Run {
        let queues = queues(true);
        let plugin = Lists::new(vec![piano(true), mpe(false, 1)], policy);
        let main = CiMain::new(
            &plugin,
            &queues,
            &hapto_params::ParamSetBuilder::new().build(),
        );
        let muid = queues.muid().expect("a responder");
        let side = Side::new(&plugin);
        let view = View {
            offers: plugin.offers.clone(),
        };
        Run {
            queues,
            plugin,
            main,
            muid,
            side,
            view,
            processor: Log::default(),
            built: None,
            ticks: Vec::new(),
            queued: Vec::new(),
            held: Vec::new(),
            delivered: Vec::new(),
            taken: Vec::new(),
            at: Vec::new(),
            log: logs.then(Vec::new),
        }
    }

    /// Adds `line` to the log, if the run keeps one.
    fn note(&mut self, line: impl FnOnce(&Self) -> String) {
        if self.log.is_some() {
            let line = line(self);
            self.log.get_or_insert_default().push(line);
        }
    }

    /// Returns the packets that wait in the changes' queue, and leaves them
    /// there.
    fn waiting(&self) -> Vec<Timed> {
        let mut all = Vec::new();
        self.queues.changes.drain(|packet| all.push(packet));
        assert!(self.queues.changes.push_whole(&all));
        all
    }

    /// Pushes what a tick held back.
    fn release(&mut self) {
        for (packet, tick) in std::mem::take(&mut self.held) {
            assert!(self.queues.changes.push_whole(&[packet]));
            self.queued.push(tick);
        }
    }

    fn tick(&mut self, push: Push) {
        self.release();
        let number = self.ticks.len();
        if number == 1 {
            match self.plugin.policy {
                Policy::Own => {
                    let on = self.plugin.offers[0].on;
                    self.plugin.offers[0].on = !on;
                }
                Policy::Hide => self.plugin.offers.retain(|offer| offer.profile != MPE),
                _ => {}
            }
        }
        let before = self.queued.len();
        self.main.tick(&mut self.plugin, &self.queues, &no_state());
        let mut all = self.waiting();
        let kept = match push {
            Push::Now => all.len(),
            Push::Keep(count) => (before + count).min(all.len()),
        };
        self.queues.changes.clear();
        assert!(self.queues.changes.push_whole(&all[..kept]));
        self.queued.resize(kept, number);
        self.held = all.drain(kept..).map(|packet| (packet, number)).collect();
        self.ticks.push(Ticked {
            read: self.taken.clone(),
            offers: self.plugin.offers.clone(),
        });
        self.note(|run| format!("Tick {number} {push:?}: plugin {:?}", run.plugin.offers));
    }

    fn take(&mut self, k: usize, ask: Ask) {
        let events = ask.events(self.muid);
        self.side.take(&self.queues, &events);
        self.delivered = std::mem::take(&mut self.queued);
        self.delivered.dedup();
        self.taken.push(k);
        // A tick that read the inbox before this take pushes the rest now.
        self.release();
    }

    /// Checks that a change passed before `process` at `step` is one that a
    /// tick whose changes the block drained sent, which had read the last
    /// request that the processor took at its frame for the place.
    fn check_change(&self, step: Step, offer: &Offer) -> Result<(), String> {
        let last = self
            .at
            .iter()
            .find(|(place, _)| same_place(place, offer))
            .map(|&(_, block)| block);
        let fresh = self.delivered.iter().any(|&tick| {
            let ticked = &self.ticks[tick];
            let now = ticked.offers.iter().find(|now| same_place(now, offer));
            agrees(now, offer) && last.is_none_or(|block| ticked.read.contains(&block))
        });
        if fresh {
            Ok(())
        } else {
            Err(format!(
                "{step:?}: {offer:?} is no tick's state that followed the last request at \
                 its frame, from block {last:?}"
            ))
        }
    }

    fn rest(&mut self, k: usize) -> Result<(), String> {
        let (before, at) = self.side.rest(&self.queues, &mut self.processor);
        for offer in &before {
            self.check_change(Step::Rest(k), offer)?;
            if !self.view.apply(*offer) {
                return Err(format!(
                    "Rest({k}): a change that the processor had: {offer:?} in {before:?}"
                ));
            }
        }
        for offer in &at {
            self.view.apply(*offer);
            self.at.retain(|(place, _)| !same_place(place, offer));
            self.at.push((*offer, k));
        }
        self.note(|_| format!("Rest({k}): before {before:?} at {at:?}"));
        Ok(())
    }

    fn step(&mut self, step: Step, asks: &[Ask]) -> Result<(), String> {
        match step {
            Step::Take(k) => self.take(k, asks.get(k).copied().unwrap_or(Ask::None)),
            Step::Rest(k) => self.rest(k)?,
            Step::Tick(push) => self.tick(push),
            Step::Build => {
                self.release();
                let side = Side::new(&self.plugin);
                let view = View {
                    offers: self.plugin.offers.clone(),
                };
                self.built = Some((side, view));
                self.note(|run| format!("Build: plugin {:?}", run.plugin.offers));
            }
            Step::Install => {
                assert!(self.held.is_empty(), "no tick runs during an activation");
                let (side, view) = self.built.take().expect("built");
                self.queues.clear_changes();
                self.queued.clear();
                self.side = side;
                self.view = view;
                self.processor = Log::default();
                self.at.clear();
                self.note(|_| "Install".into());
            }
        }
        Ok(())
    }
}

/// Runs `steps` with `asks`, one for each block, and then two quiet ticks
/// each followed by a block. Returns an error that names what went wrong and
/// holds the run's log.
fn run(steps: &[Step], asks: &[Ask], policy: Policy) -> Result<(), String> {
    let mut run = Run::new(policy, false);
    follow_steps(&mut run, steps, asks).map_err(|error| {
        // A run does the same each time, so only one that fails runs again
        // to write its log, which takes about as long as the rest of it.
        let mut run = Run::new(policy, true);
        let _ = follow_steps(&mut run, steps, asks);
        format!("{error}\n{}", run.log.unwrap_or_default().join("\n"))
    })
}

/// Takes `run` through `steps` and the quiet ticks after them, as [`run`]
/// says.
fn follow_steps(run: &mut Run, steps: &[Step], asks: &[Ask]) -> Result<(), String> {
    let quiet = [
        Step::Tick(Push::Now),
        Step::Take(9),
        Step::Rest(9),
        Step::Tick(Push::Now),
        Step::Take(9),
        Step::Rest(9),
    ];
    for &step in steps.iter().chain(&quiet) {
        run.step(step, asks)?;
    }
    let wrong = run.view.differs(&run.plugin.offers);
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("the processor and the plugin disagree: {wrong:?}"))
    }
}

/// Returns every order of the steps of `blocks` blocks, each a take then
/// the rest, and `ticks` ticks, each pushing as one of `pushes`.
fn schedules(blocks: usize, ticks: usize, pushes: &[Push]) -> Vec<Vec<Step>> {
    fn go(
        all: &mut Vec<Vec<Step>>,
        now: &mut Vec<Step>,
        next: usize,
        blocks: usize,
        ticks: usize,
        pushes: &[Push],
    ) {
        if next == 2 * blocks && ticks == 0 {
            all.push(now.clone());
            return;
        }
        if next < 2 * blocks {
            let k = next / 2;
            now.push(if next.is_multiple_of(2) {
                Step::Take(k)
            } else {
                Step::Rest(k)
            });
            go(all, now, next + 1, blocks, ticks, pushes);
            now.pop();
        }
        if ticks > 0 {
            for &push in pushes {
                now.push(Step::Tick(push));
                go(all, now, next, blocks, ticks - 1, pushes);
                now.pop();
            }
        }
    }
    let mut all = Vec::new();
    go(&mut all, &mut Vec::new(), 0, blocks, ticks, pushes);
    all
}

/// Returns `steps` with an activation whose install comes before a take
/// or at the end, built at any step before it with no tick between.
fn with_activations(steps: &[Step]) -> Vec<Vec<Step>> {
    let mut all = Vec::new();
    for install in 0..=steps.len() {
        let between = install == steps.len() || matches!(steps[install], Step::Take(_));
        if !between {
            continue;
        }
        let mut build = install;
        loop {
            let mut with = steps.to_vec();
            with.insert(install, Step::Install);
            with.insert(build, Step::Build);
            all.push(with);
            if build == 0 || matches!(steps[build - 1], Step::Tick(_)) {
                break;
            }
            build -= 1;
        }
    }
    all
}

/// Runs each schedule with each policy and each request in each block, and
/// returns how many runs there were. Miri takes seconds for each, so it runs
/// two of them, each with another schedule.
fn run_all(schedules: &[Vec<Step>], blocks: usize) -> usize {
    let mut runs = 0_usize;
    let mut failures = Vec::new();
    let mut asks = vec![Ask::None; blocks];
    let combinations = ASKS.len().pow(u32::try_from(blocks).expect("few"));
    let stride = if cfg!(miri) {
        POLICIES.len() * combinations * schedules.len() / 2 + schedules.len() / 2
    } else {
        1
    };
    for policy in POLICIES {
        for combination in 0..combinations {
            let mut rest = combination;
            for ask in &mut asks {
                *ask = ASKS[rest % ASKS.len()];
                rest /= ASKS.len();
            }
            for steps in schedules {
                runs += 1;
                if !(runs - 1).is_multiple_of(stride) {
                    continue;
                }
                if let Err(error) = run(steps, &asks, policy) {
                    failures.push(format!("{policy:?} {asks:?} {steps:?}\n{error}"));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {runs} runs failed, the first:\n{}",
        failures.len(),
        failures[0]
    );
    runs
}

/// Whether the runs below take their full size, as in an optimised build,
/// which the full run uses. A debug build, which a pull request's run uses,
/// takes two blocks and two ticks, which meet each rule above, in a second
/// in place of half a minute.
const FULL: bool = !cfg!(debug_assertions);

#[test]
fn every_order_of_blocks_and_ticks_ends_with_the_processor_in_step_and_no_stale_change() {
    let (blocks, ticks) = if FULL { (3, 3) } else { (2, 2) };
    let schedules = schedules(blocks, ticks, &[Push::Now]);
    assert_eq!(schedules.len(), if FULL { 84 } else { 15 });
    run_all(&schedules, blocks);
}

#[test]
fn every_order_with_a_tick_that_pushes_after_a_block_s_start_ends_in_step() {
    let schedules = if FULL {
        schedules(3, 2, &[Push::Now, Push::Keep(0), Push::Keep(1)])
    } else {
        schedules(2, 2, &[Push::Keep(0), Push::Keep(1)])
    };
    assert_eq!(schedules.len(), if FULL { 28 * 9 } else { 15 * 4 });
    run_all(&schedules, if FULL { 3 } else { 2 });
}

#[test]
fn every_order_with_an_activation_between_blocks_ends_with_the_new_processor_in_step() {
    let pushes: &[Push] = if FULL {
        &[Push::Now, Push::Keep(0)]
    } else {
        &[Push::Now]
    };
    let schedules: Vec<Vec<Step>> = schedules(2, 2, pushes)
        .iter()
        .flat_map(|steps| with_activations(steps))
        .collect();
    let runs = run_all(&schedules, 2);
    assert!(runs > if FULL { 10_000 } else { 1_000 }, "{runs}");
}

/// Returns [`CHANGES`] offers, off, each a profile of its own at a place of
/// its own, which fill a new processor's list of what it was told.
fn many() -> Vec<Offer> {
    (0..16_u8)
        .flat_map(|number| {
            (0..16_u8).map(move |channel| {
                Offer::channel(ProfileId::standard(0x40, number, 1, 1), 0, channel, false)
            })
        })
        .take(CHANGES)
        .collect()
}

#[test]
fn an_offer_that_a_full_list_heard_of_as_on_reaches_the_processor_as_off() {
    let queues = queues(true);
    let mut plugin = Lists::new(many(), Policy::Grant);
    assert_eq!(plugin.offers.len(), CHANGES);
    let mut main = CiMain::new(
        &plugin,
        &queues,
        &hapto_params::ParamSetBuilder::new().build(),
    );
    let mut side = Side::new(&plugin);
    let mut processor = Log::default();
    // The plugin adds the piano, on, as a patch that it loads might.
    plugin.offers.push(piano(true));
    main.tick(&mut plugin, &queues, &no_state());
    assert_eq!(side.play(&queues, &mut processor, &[]), [piano(true)]);
    // Then it turns the piano off.
    plugin.offers.last_mut().expect("the piano").on = false;
    main.tick(&mut plugin, &queues, &no_state());
    assert_eq!(
        side.play(&queues, &mut processor, &[]),
        [piano(false)],
        "the processor still has the piano on"
    );
}

#[test]
fn a_request_for_a_profile_at_two_levels_reaches_the_processor_at_the_tick_as_the_offer_that_the_plugin_turns()
 {
    let queues = queues(true);
    let first = Offer::channel(PIANO.with_level(0x01), 0, 0, false);
    let second = Offer::channel(PIANO.with_level(0x02), 0, 0, false);
    // The processor is built while the plugin offers the second level only.
    let mut plugin = Lists::new(vec![second], Policy::Grant);
    let mut main = CiMain::new(
        &plugin,
        &queues,
        &hapto_params::ParamSetBuilder::new().build(),
    );
    let muid = queues.muid().expect("a responder");
    let mut side = Side::new(&plugin);
    let mut processor = Log::default();
    // Then it offers the first level too, ahead of the second.
    plugin.offers.insert(0, first);
    main.tick(&mut plugin, &queues, &no_state());
    assert_eq!(side.play(&queues, &mut processor, &[]), []);
    // A Set Profile On names the profile at the first level.
    let on = request(
        muid,
        Address::Channel(0),
        Body::SetProfileOn {
            profile: PIANO.with_level(0x01),
            channels: 1,
        },
        10,
    );
    let at_frame = side.play(&queues, &mut processor, &on);
    main.tick(&mut plugin, &queues, &no_state());
    let after = side.play(&queues, &mut processor, &[]);
    assert_eq!(
        plugin.offers,
        [Offer { on: true, ..first }, second],
        "the responder hands the plugin the first offer in its list"
    );
    assert_eq!(at_frame, [], "nothing at the frame");
    assert_eq!(after, [Offer { on: true, ..first }]);
}

/// Returns a Set Profile On or Off of the piano of MIDI-CI version 1, in
/// three packets, at frame 3.
fn piano_v1(to: Muid, on: bool) -> Vec<Event> {
    let body = if on {
        Body::SetProfileOn {
            profile: PIANO,
            channels: 1,
        }
    } else {
        Body::SetProfileOff { profile: PIANO }
    };
    let message = Message {
        version: 0x01,
        ..Message::new(0, Address::Channel(0), daw(), to, body)
    };
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    packets(0, &bytes)
        .into_iter()
        .map(|event| Event::new(3, event.words))
        .collect()
}

/// Applies `offers` to `view`, the piano's state as the processor holds it.
fn follow(view: &mut bool, offers: &[Offer]) {
    for offer in offers {
        if offer.profile == PIANO {
            *view = offer.on;
        }
    }
}

#[test]
#[cfg_attr(miri, ignore = "fills the queues, which are safe code")]
fn requests_past_the_room_of_the_tick_s_queue_and_the_inbox_end_in_step() {
    let queues = queues(true);
    let mut plugin = Lists::new(vec![piano(true), mpe(false, 1)], Policy::Grant);
    let mut main = CiMain::new(
        &plugin,
        &queues,
        &hapto_params::ParamSetBuilder::new().build(),
    );
    let muid = queues.muid().expect("a responder");
    let mut side = Side::new(&plugin);
    let mut processor = Log::default();
    let mut view = true;
    let mut at_frames = 0;
    // 400 blocks with no tick: the numbers fill their queue at `CHANGES`,
    // and the inbox, at three packets a request, at 341.
    for round in 0..400 {
        let took = side.play(&queues, &mut processor, &piano_v1(muid, round % 2 == 1));
        at_frames += took.len();
        follow(&mut view, &took);
    }
    assert_eq!(at_frames, CHANGES);
    for _ in 0..3 {
        main.tick(&mut plugin, &queues, &no_state());
        let took = side.play(&queues, &mut processor, &[]);
        follow(&mut view, &took);
    }
    assert_eq!(view, plugin.offers[0].on, "the processor and the plugin");
    // The plugin read the first 341, the last of which, request 341, turns
    // the piano off.
    assert!(!plugin.offers[0].on);
}

#[test]
#[cfg_attr(miri, ignore = "fills the queues, which are safe code")]
fn a_changes_queue_full_for_many_ticks_ends_in_step() {
    let queues = queues(true);
    let mut plugin = Lists::new(vec![piano(true), mpe(false, 1)], Policy::Refuse);
    let mut main = CiMain::new(
        &plugin,
        &queues,
        &hapto_params::ParamSetBuilder::new().build(),
    );
    let muid = queues.muid().expect("a responder");
    let mut side = Side::new(&plugin);
    let mut processor = Log::default();
    let mut view = true;
    // A request at its frame, which the plugin refuses, then ticks with no
    // block, more than the queue has room for the changes of, in each of
    // which the plugin turns MPE over and the piano over every third. The
    // changes that the queue has room for end with MPE off, and the plugin
    // ends with it on, so a change that is lost shows.
    let took = side.play(&queues, &mut processor, &piano_v1(muid, false));
    follow(&mut view, &took);
    assert!(!view);
    let mut mpe_view = false;
    for round in 0..=3 * CHANGES {
        plugin.offers[1].on = !plugin.offers[1].on;
        if round % 3 == 0 {
            plugin.offers[0].on = !plugin.offers[0].on;
        }
        main.tick(&mut plugin, &queues, &no_state());
    }
    for _ in 0..3 {
        let took = side.play(&queues, &mut processor, &[]);
        follow(&mut view, &took);
        for offer in &took {
            if offer.profile == MPE {
                mpe_view = offer.on;
            }
        }
        main.tick(&mut plugin, &queues, &no_state());
    }
    assert_eq!(
        (view, mpe_view),
        (plugin.offers[0].on, plugin.offers[1].on),
        "the processor and the plugin"
    );
}

#[test]
fn a_stale_change_is_dropped_across_the_wrap_of_the_request_numbers() {
    let queues = queues(true);
    let mut plugin = Lists::new(vec![piano(true), mpe(false, 1)], Policy::Refuse);
    let mut main = CiMain::new(
        &plugin,
        &queues,
        &hapto_params::ParamSetBuilder::new().build(),
    );
    let muid = queues.muid().expect("a responder");
    let mut side = Side::new(&plugin);
    let mut processor = Log::default();
    let states =
        |offers: Vec<Offer>| -> Vec<bool> { offers.iter().map(|offer| offer.on).collect() };
    // As if 2^32 - 2 requests had come, and a tick had read them.
    queues.passed.set_last(u32::MAX - 2);
    main.tick(&mut plugin, &queues, &no_state());
    // Requests u32::MAX - 1 and u32::MAX, which the plugin refuses.
    let off = side.play(&queues, &mut processor, &piano_v1(muid, false));
    let on = side.play(&queues, &mut processor, &piano_v1(muid, true));
    assert_eq!((states(off), states(on)), (vec![false], vec![true]));
    main.tick(&mut plugin, &queues, &no_state());
    assert_eq!(side.play(&queues, &mut processor, &[]), []);
    // The plugin turns the piano off itself in a tick that runs between the
    // take of request 0 and its number, so it sends the piano off as of
    // request u32::MAX.
    plugin.offers[0].on = false;
    side.take(&queues, &piano_v1(muid, true));
    main.tick(&mut plugin, &queues, &no_state());
    let (before, at) = side.rest(&queues, &mut processor);
    assert_eq!((states(before), states(at)), (vec![], vec![true]));
    // Request 0 came after u32::MAX, so the tick's change is dropped.
    assert_eq!(
        side.play(&queues, &mut processor, &[]),
        [],
        "a stale change"
    );
    // The tick that reads request 0 sends the piano as it stands.
    main.tick(&mut plugin, &queues, &no_state());
    assert_eq!(states(side.play(&queues, &mut processor, &[])), [false]);
    main.tick(&mut plugin, &queues, &no_state());
    assert_eq!(side.play(&queues, &mut processor, &[]), []);
    assert!(!plugin.offers[0].on);
}
