//! The values that the host should show and not record, through each way that
//! the C interface has for them: the callback inside `idle`, the list of a
//! block, and for a caller that takes neither, a request to re-read every
//! value. Each way, the host also hears that its project changed, at most once
//! a second. And the check of a value that the host sends back.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

use hapto_params::{AudioParams, ParamId};

use super::super::{
    HaptoHost, HaptoInstance, HaptoPlugin, HaptoProcess, HaptoShown, HostCall, RESTART_STATE,
    RESTART_VALUES, TestHost, plugin,
};
use super::{BYPASS, GAIN, MODE, Probe, Table};
use crate::layout::{AnyLayout, Width};
use crate::{Block, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};

thread_local! {
    /// What the next block syncs, each a parameter's key and its value.
    static SYNCS: RefCell<Vec<(&'static str, f32)>> = const { RefCell::new(Vec::new()) };
}

/// What a caller hears that is told nothing.
const NOTHING: [u32; 0] = [];

/// Syncs what [`SYNCS`] holds from its processor, as a plugin does for a
/// message that the host records itself.
struct Follower {
    parts: Parts,
}

struct Following {
    audio: AudioParams,
    ids: [(&'static str, ParamId); 3],
}

impl Plugin for Follower {
    const INFO: PluginInfo = Probe::INFO;
    type Params = Table;
    type Processor = Following;

    fn new(_: Table, parts: Parts) -> Self {
        Follower { parts }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Following {
        let set = self.parts.set();
        Following {
            audio: set.audio(),
            ids: ["gain", "mode", "bypass"].map(|key| (key, set.id(key).expect("declared"))),
        }
    }
}

impl Processor for Following {
    type Layout = AnyLayout;

    fn process(&mut self, _: Block<'_, AnyLayout>) -> Status {
        for (key, value) in SYNCS.take() {
            let (_, id) = self.ids.iter().find(|(known, _)| *known == key).unwrap();
            assert!(self.audio.sync(*id, value));
        }
        Status::Continue
    }
}

/// A caller that leaves `show_value` null, and counts what `restart` told it.
struct Mute {
    instance: *mut HaptoInstance,
    /// Shared and not in a `Box`, because the instance points to it too, and a
    /// `Box` that moves ends every other pointer to what it holds.
    restarts: Rc<Cell<Vec<u32>>>,
}

unsafe extern "C" fn count_restart(context: *mut c_void, flags: u32) {
    // SAFETY: the context is the `Cell` that `Mute` holds, which outlives the
    // instance, and is only ever shared.
    let restarts = unsafe { &*context.cast::<Cell<Vec<u32>>>() };
    let mut told = restarts.take();
    told.push(flags);
    restarts.set(told);
}

impl Mute {
    const TABLE: &'static HaptoPlugin = plugin::<Follower>();

    fn new() -> Mute {
        let restarts = Rc::new(Cell::new(Vec::new()));
        let host = HaptoHost {
            context: Rc::as_ptr(&restarts).cast_mut().cast(),
            restart: Some(count_restart),
            ..HaptoHost::NONE
        };
        let stereo = super::HaptoLayout {
            inputs: 2,
            outputs: 2,
        };
        // SAFETY: `host` is readable for the call, its callback never
        // unwinds, and its context outlives the instance. The activation is on
        // the instance's main thread.
        let instance = unsafe {
            let instance = (Self::TABLE.create)(&host);
            assert!((Self::TABLE.activate)(instance, 48_000.0, 8, stereo));
            instance
        };
        Mute { instance, restarts }
    }

    /// Plays a block of 8 frames with room for `room` values, or with no list
    /// for `None`, and returns the values that it wrote.
    fn play(&self, room: Option<usize>) -> Vec<(u32, f64)> {
        let mut shown = vec![HaptoShown::NONE; room.unwrap_or(0)];
        // Not 0, so a count left unwritten shows.
        let mut count = u32::MAX;
        let mut block = HaptoProcess {
            frames: 8,
            ..HaptoProcess::NONE
        };
        if room.is_some() {
            block.shown = shown.as_mut_ptr();
            block.shown_count = &raw mut count;
            block.shown_capacity = shown.len() as u32;
        }
        // SAFETY: the live instance, and a block whose list and count are
        // writable until the call returns.
        unsafe { (Self::TABLE.process)(self.instance, &raw const block) };
        let wrote = if room.is_some() { count as usize } else { 0 };
        let values = shown.iter().take(wrote);
        values
            .map(|value| (value.index, value.normalized))
            .collect()
    }

    fn idle(&self, count: u32) -> Vec<u32> {
        for _ in 0..count {
            // SAFETY: the live instance, on its main thread.
            unsafe { (Self::TABLE.idle)(self.instance) };
        }
        self.restarts.take()
    }
}

impl Drop for Mute {
    fn drop(&mut self) {
        // SAFETY: the live instance, on its main thread, freed once.
        unsafe { (Self::TABLE.destroy)(self.instance) };
    }
}

#[test]
fn a_block_s_list_takes_the_values_it_has_room_for_and_the_rest_wait() {
    let host = Mute::new();
    host.idle(1);
    assert_eq!(host.play(Some(4)), [], "nothing moved");
    SYNCS.set(vec![
        ("gain", 12.0),
        ("mode", 2.0),
        ("gain", 24.0),
        ("bypass", 1.0),
    ]);
    assert_eq!(host.play(Some(2)), [(GAIN, 1.0), (MODE, 1.0)]);
    assert_eq!(host.play(Some(2)), [(BYPASS, 1.0)]);
    assert_eq!(host.play(Some(2)), []);
    assert_eq!(host.idle(30), [RESTART_STATE], "nothing left to re-read");
}

#[test]
fn a_caller_that_takes_no_values_is_asked_to_re_read_them() {
    let host = Mute::new();
    host.idle(1);
    SYNCS.set(vec![("gain", 12.0)]);
    host.play(None);
    assert_eq!(host.idle(29), [RESTART_STATE]);
    assert_eq!(host.idle(1), [RESTART_VALUES]);
    assert_eq!(host.idle(30), NOTHING);
    // A list with no room takes nothing either.
    SYNCS.set(vec![("gain", 6.0)]);
    let mut heard = Vec::new();
    for _ in 0..29 {
        assert_eq!(host.play(Some(0)), []);
        heard.extend(host.idle(1));
    }
    assert_eq!(heard, [RESTART_STATE]);
    host.play(Some(0));
    assert_eq!(host.idle(1), [RESTART_VALUES]);
}

#[test]
fn a_write_of_a_value_that_the_host_was_shown_is_an_echo_once() {
    let host = TestHost::<Follower>::new();
    assert_eq!(host.activate(48_000.0, 8, Width::STEREO), Ok(()));
    let play = || {
        let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
        host.process_in_place(&mut [&mut left, &mut right], 8);
        host.idle();
        host.calls()
    };
    play();
    let echo = |index: u32, normalized: f64| {
        // SAFETY: the host's live instance, and no pointer besides.
        unsafe { (host.table().take_echo)(host.instance(), index, normalized) }
    };
    assert!(!echo(GAIN, 0.5));
    SYNCS.set(vec![("gain", 12.0)]);
    let changed = HostCall::Restart(RESTART_STATE);
    assert_eq!(play(), [HostCall::Show(GAIN, 0.75), changed]);
    SYNCS.set(vec![("gain", 24.0)]);
    assert_eq!(play(), [HostCall::Show(GAIN, 1.0)]);
    assert!(!echo(MODE, 0.75), "another parameter's");
    assert!(!echo(GAIN, 0.5), "never shown");
    assert!(!echo(99, 0.75), "no parameter");
    assert!(echo(GAIN, 0.75));
    assert!(!echo(GAIN, 0.75), "forgotten");
    assert_eq!(host.get(GAIN), 1.0, "asking writes nothing");
    // `set` doesn't ask, so automation of a value just shown lands.
    SYNCS.set(vec![("gain", 0.0)]);
    play();
    host.set(GAIN, 1.0);
    assert_eq!(host.get(GAIN), 1.0);
    // SAFETY: a null instance, which every call takes.
    assert!(!unsafe { (host.table().take_echo)(std::ptr::null_mut(), GAIN, 1.0) });
}
