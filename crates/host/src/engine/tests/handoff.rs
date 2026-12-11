//! What a plugin hands its processor, through every shell: when the processor
//! plays it, what an activation makes of it, and when a value that nothing
//! needs any more is freed.

use std::cell::RefCell;
#[cfg(feature = "cabi")]
use std::sync::Mutex;

use hapto_params::audio_thread;

use super::{Gain, Probe, Shell};
use crate::layout::Stereo;
use crate::{
    Block, Handoff, HandoffReceiver, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};

/// What [`freed`] returns once nothing was freed.
const NONE: [f32; 0] = [];

thread_local! {
    /// The handoff of the last plugin made, which a test takes.
    static HANDOFF: RefCell<Option<Handoff<Level>>> = const { RefCell::new(None) };
    /// The amount of each level freed, in order.
    static FREED: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

/// What the plugin hands its processor, which adds it to every sample.
struct Level {
    amount: f32,
    /// Whether its drop panics.
    faulty: bool,
}

impl Drop for Level {
    fn drop(&mut self) {
        assert!(!audio_thread::is_here(), "freed on the audio thread");
        FREED.with_borrow_mut(|freed| freed.push(self.amount));
        assert!(!self.faulty, "the plugin's drop panics");
    }
}

/// Returns a level of `amount`.
fn level(amount: f32) -> Level {
    Level {
        amount,
        faulty: false,
    }
}

/// Takes the amounts of the levels freed since the last call.
fn freed() -> Vec<f32> {
    FREED.take()
}

/// A plugin that keeps a handoff and drops its parts.
struct Leveller {
    level: Handoff<Level>,
}

impl Plugin for Leveller {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Gain;
    type Processor = Levelled;

    fn new(_: Gain, parts: Parts) -> Self {
        let level = parts.handoff();
        HANDOFF.set(Some(level.clone()));
        Leveller { level }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Levelled {
        Levelled {
            level: self.level.receiver(),
        }
    }
}

struct Levelled {
    level: HandoffReceiver<Level>,
}

impl Processor for Levelled {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
        self.level.take_newest();
        if let Some(level) = self.level.get_mut() {
            for channel in block.audio.channels_mut() {
                for sample in channel {
                    *sample += level.amount;
                }
            }
        }
        Status::Continue
    }
}

/// An active instance and its handoff.
fn active<S: Shell>() -> (S, Handoff<Level>) {
    let mut host = S::create();
    let handoff = HANDOFF.take().expect("a plugin was made");
    activate(&mut host);
    (host, handoff)
}

/// One whose processor plays a level of 10.
fn playing<S: Shell>() -> (S, Handoff<Level>) {
    let (mut host, handoff) = active::<S>();
    handoff.send(level(10.0));
    assert_eq!(host.play(1.0), [11.0; 8]);
    (host, handoff)
}

fn activate<S: Shell>(host: &mut S) {
    assert_eq!(host.activate(), Ok(()));
    host.start();
}

through_every_shell!(
    Leveller:
    a_processor_plays_a_value_from_the_block_after_the_send,
    a_tick_frees_the_value_that_the_processor_replaced,
    a_deactivation_frees_the_value_that_the_processor_replaced,
    a_value_plays_on_after_a_deactivation_and_an_activation,
    a_value_sent_while_inactive_plays_once_active,
    a_value_plays_on_after_an_activation_while_active,
    a_value_cleared_plays_no_more_and_the_tick_frees_it,
    the_last_value_is_freed_as_the_instance_ends,
    a_value_whose_drop_panics_is_one_fault,
);

fn a_processor_plays_a_value_from_the_block_after_the_send<S: Shell>() {
    let (mut host, handoff) = active::<S>();
    assert_eq!(host.play(1.0), [1.0; 8], "none was sent");
    handoff.send(level(10.0));
    for _ in 0..2 {
        assert_eq!(host.play(1.0), [11.0; 8]);
    }
}

fn a_tick_frees_the_value_that_the_processor_replaced<S: Shell>() {
    let (mut host, handoff) = playing::<S>();
    handoff.send(level(20.0));
    assert_eq!(host.play(1.0), [21.0; 8]);
    assert_eq!(freed(), NONE, "not in the block");
    host.tick();
    assert_eq!(freed(), [10.0]);
}

fn a_deactivation_frees_the_value_that_the_processor_replaced<S: Shell>() {
    let (mut host, handoff) = playing::<S>();
    handoff.send(level(20.0));
    host.play(1.0);
    host.deactivate();
    assert_eq!(freed(), [10.0], "with no tick");
}

fn a_value_plays_on_after_a_deactivation_and_an_activation<S: Shell>() {
    let (mut host, _handoff) = playing::<S>();
    host.deactivate();
    activate(&mut host);
    assert_eq!(host.play(1.0), [11.0; 8]);
    assert_eq!(freed(), NONE);
}

fn a_value_sent_while_inactive_plays_once_active<S: Shell>() {
    let mut host = S::create();
    let handoff = HANDOFF.take().expect("a plugin was made");
    handoff.send(level(10.0));
    activate(&mut host);
    assert_eq!(host.play(1.0), [11.0; 8]);
    host.deactivate();
    handoff.send(level(20.0));
    assert_eq!(freed(), [10.0], "which waited for the next activation");
    activate(&mut host);
    assert_eq!(host.play(1.0), [21.0; 8]);
}

fn a_value_plays_on_after_an_activation_while_active<S: Shell>() {
    let (mut host, handoff) = playing::<S>();
    activate(&mut host);
    assert_eq!(host.play(1.0), [11.0; 8]);
    assert_eq!(freed(), NONE);
    handoff.send(level(20.0));
    assert_eq!(host.play(1.0), [21.0; 8], "to the new processor");
}

fn a_value_cleared_plays_no_more_and_the_tick_frees_it<S: Shell>() {
    let (mut host, handoff) = playing::<S>();
    handoff.clear();
    assert_eq!(host.play(1.0), [1.0; 8]);
    host.tick();
    assert_eq!(freed(), [10.0]);
}

fn the_last_value_is_freed_as_the_instance_ends<S: Shell>() {
    let (host, handoff) = playing::<S>();
    drop(handoff);
    assert_eq!(freed(), NONE, "the plugin has the other handle");
    drop(host);
    assert_eq!(freed(), [10.0]);
}

fn a_value_whose_drop_panics_is_one_fault<S: Shell>() {
    let (mut host, handoff) = playing::<S>();
    let faulty = true;
    handoff.send(Level {
        amount: 20.0,
        faulty,
    });
    host.play(1.0);
    handoff.send(level(30.0));
    assert_eq!(host.play(1.0), [31.0; 8]);
    host.expect_faults(1);
    host.tick();
    host.tick();
    assert_eq!(freed(), [10.0, 20.0], "once");
    assert_eq!(host.play(1.0), [31.0; 8], "and the plugin plays on");
}

/// The handoff of [`Roaming`], whose plugin is made on another thread.
#[cfg(feature = "cabi")]
static ROAMING: Mutex<Option<Handoff<Level>>> = Mutex::new(None);

/// A [`Leveller`] that the C interface binds to no thread, so its engine has
/// no link to its parts.
#[cfg(feature = "cabi")]
struct Roaming(Leveller);

#[cfg(feature = "cabi")]
impl Plugin for Roaming {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Gain;
    type Processor = Levelled;

    fn new(params: Gain, parts: Parts) -> Self {
        let leveller = Leveller::new(params, parts);
        *ROAMING.lock().expect("the handoff's lock") = HANDOFF.take();
        Roaming(leveller)
    }

    fn activate(&mut self, setup: &ProcessSetup) -> Levelled {
        self.0.activate(setup)
    }
}

#[cfg(feature = "cabi")]
#[test]
fn a_tick_of_an_instance_bound_to_no_thread_frees_the_value_replaced_too() {
    let mut host = crate::cabi::TestHost::<Roaming>::created_elsewhere();
    let handoff = ROAMING
        .lock()
        .expect("the handoff's lock")
        .take()
        .expect("a plugin was made");
    activate(&mut host);
    for amount in [10.0, 20.0] {
        handoff.send(level(amount));
        assert_eq!(host.play(1.0), [1.0 + amount; 8]);
    }
    assert_eq!(freed(), NONE);
    host.idle();
    assert_eq!(freed(), [10.0]);
}
