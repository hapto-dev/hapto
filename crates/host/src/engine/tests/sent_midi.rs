//! The MIDI that a plugin sends to its own processor, through every shell and
//! the standalone exporter: where it lands in a block, when it's dropped, and
//! how the processor passes it on to the host.

use std::cell::RefCell;

use hapto_midi::{Channel, Group, Key, NoteOff, NoteOn, controller};

use super::{Probe, Shell};
use crate::layout::Stereo;
#[cfg(any(feature = "cabi", feature = "standalone"))]
use crate::layout::Width;
use crate::midi_sender::ROOM;
use crate::{
    Block, Driver, Message, MidiSender, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status,
};

/// The key that a test presses on the plugin's page.
const PAGE_KEY: Key = Key::A4;

/// The key that a test's host plays.
const HOST_KEY: Key = Key::C4;

/// A message that the processor read, at its frame of the block.
#[derive(Debug, PartialEq, Eq)]
enum Read {
    On(usize, Key),
    Off(usize, Key),
    /// A controller, by its number.
    Control(usize, u8),
}

thread_local! {
    /// The sender of the plugin made last, which its page's commands would
    /// use.
    static SENDER: RefCell<Option<MidiSender>> = const { RefCell::new(None) };
    /// The driver of the plugin made last.
    static DRIVER: RefCell<Option<Driver>> = const { RefCell::new(None) };
    /// What the processor read since a test last took it.
    static READ: RefCell<Vec<Read>> = const { RefCell::new(Vec::new()) };
}

fn send(message: impl Into<Message<'static>>) {
    SENDER.with_borrow(|sender| {
        sender.as_ref().expect("a plugin was made").send(message);
    });
}

/// Presses the page's key.
fn press() {
    send(NoteOn::new(PAGE_KEY, 1.0));
}

/// Lets go of the page's key.
fn release() {
    send(NoteOff::new(PAGE_KEY, 0.5));
}

/// Takes what the processor read.
fn read() -> Vec<Read> {
    READ.take()
}

/// A plugin whose page has a keyboard.
struct Keys;

/// Keeps what it reads for the test, and passes it on to the host.
struct Reader;

impl Processor for Reader {
    type Layout = Stereo;

    fn process(&mut self, block: Block<'_, Stereo>) -> Status {
        let Block {
            midi, mut midi_out, ..
        } = block;
        for (frame, message) in midi {
            let message = match message {
                Message::NoteOn(note) => Read::On(frame, note.key),
                Message::NoteOff(note) => Read::Off(frame, note.key),
                Message::Control { controller, .. } => Read::Control(frame, controller),
                other => panic!("no test sends {other}"),
            };
            READ.with_borrow_mut(|read| read.push(message));
        }
        midi_out.thru(midi);
        Status::Continue
    }
}

impl Plugin for Keys {
    const INFO: PluginInfo = PluginInfo {
        midi_input: true,
        midi_output: true,
        ..Probe::INFO
    };
    type Params = ();
    type Processor = Reader;

    fn new(_: (), parts: Parts) -> Self {
        SENDER.set(Some(parts.midi_sender()));
        DRIVER.set(Some(Driver::of(&parts)));
        press();
        Keys
    }

    fn activate(&mut self, _: &ProcessSetup) -> Reader {
        press();
        Reader
    }
}

through_every_shell!(
    Keys:
    what_a_plugin_sends_lands_at_frame_0_of_the_next_block_ahead_of_the_host_s_midi,
    an_activation_drops_what_was_sent_before_it_ends,
    a_block_after_half_a_second_without_one_drops_the_note_ons_that_wait,
    a_reset_leaves_what_was_sent_before_it,
    a_note_off_waits_behind_a_fader_s_moves_that_filled_their_room,
    a_driver_takes_no_sent_midi_from_a_plugin_that_a_host_runs,
);

fn what_a_plugin_sends_lands_at_frame_0_of_the_next_block_ahead_of_the_host_s_midi<S: Shell>() {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    host.start();
    press();
    host.play_c4();
    assert_eq!(read(), [Read::On(0, PAGE_KEY), Read::On(0, HOST_KEY)]);
    release();
    press();
    host.play(0.0);
    assert_eq!(
        read(),
        [Read::Off(0, PAGE_KEY), Read::On(0, PAGE_KEY)],
        "in the order sent"
    );
    host.play(0.0);
    assert_eq!(read(), [], "each played once");
}

fn an_activation_drops_what_was_sent_before_it_ends<S: Shell>() {
    let mut host = S::create();
    press();
    assert_eq!(host.activate(), Ok(()));
    host.start();
    host.play(0.0);
    assert_eq!(read(), [], "from `new`, the page and `activate`");

    press();
    assert_eq!(host.activate(), Ok(()), "again, while active");
    host.play(0.0);
    assert_eq!(read(), [], "to the processor that went back");

    press();
    host.deactivate();
    press();
    assert_eq!(host.activate(), Ok(()));
    host.start();
    host.play(0.0);
    assert_eq!(read(), [], "before and during the deactivation");

    press();
    host.play(0.0);
    assert_eq!(read(), [Read::On(0, PAGE_KEY)]);
}

fn a_block_after_half_a_second_without_one_drops_the_note_ons_that_wait<S: Shell>() {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    host.start();
    let wait = |host: &mut S, ticks| {
        for _ in 0..ticks {
            host.tick();
        }
    };
    // Half a second is 30 ticks.
    for (ticks, sounds) in [(30, true), (31, false), (0, true)] {
        press();
        send(controller::VOLUME.message(Group::FIRST, Channel::FIRST, 0.5));
        release();
        wait(&mut host, ticks);
        host.play(0.0);
        let rest = [Read::Control(0, 7), Read::Off(0, PAGE_KEY)];
        let expected: Vec<Read> = sounds
            .then_some(Read::On(0, PAGE_KEY))
            .into_iter()
            .chain(rest)
            .collect();
        assert_eq!(read(), expected, "after {ticks} ticks with no block");
    }

    wait(&mut host, 31);
    host.play(0.0);
    press();
    host.play(0.0);
    assert_eq!(read(), [Read::On(0, PAGE_KEY)], "after an empty block");

    wait(&mut host, 31);
    assert_eq!(host.activate(), Ok(()));
    press();
    host.play(0.0);
    assert_eq!(read(), [Read::On(0, PAGE_KEY)], "after an activation");
}

fn a_reset_leaves_what_was_sent_before_it<S: Shell>() {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    host.start();
    press();
    host.ask_reset();
    host.play(0.0);
    assert_eq!(read(), [Read::On(0, PAGE_KEY)]);
}

fn a_note_off_waits_behind_a_fader_s_moves_that_filled_their_room<S: Shell>() {
    let mut host = S::create();
    assert_eq!(host.activate(), Ok(()));
    host.start();
    press();
    host.play(0.0);
    assert_eq!(read(), [Read::On(0, PAGE_KEY)]);
    for _ in 0..ROOM {
        send(controller::VOLUME.message(Group::FIRST, Channel::FIRST, 0.5));
    }
    release();
    host.play(0.0);
    assert_eq!(read().last(), Some(&Read::Off(0, PAGE_KEY)));
}

fn a_driver_takes_no_sent_midi_from_a_plugin_that_a_host_runs<S: Shell>() {
    use hapto_testkit::contract::expect_contract_panic;

    let _host = S::create();
    let driver = DRIVER.take().expect("a plugin was made");
    expect_contract_panic("for a test with no host", || {
        driver.sent_midi();
    });
}

/// The first message a plugin sends makes its inbox's queue, so this one is
/// sent after the blocks that found none.
#[cfg(feature = "cabi")]
#[test]
fn a_block_before_the_first_message_sent_counts_as_one() {
    let host = crate::cabi::TestHost::<Quiet>::new();
    assert_eq!(host.activate(48_000.0, 64, Width::STEREO), Ok(()));
    for _ in 0..31 {
        host.idle();
    }
    host.process_in_place(&mut [&mut [0.0; 8], &mut [0.0; 8]], 8);
    press();
    host.process_in_place(&mut [&mut [0.0; 8], &mut [0.0; 8]], 8);
    assert_eq!(read(), [Read::On(0, PAGE_KEY)]);
}

/// A [`Keys`] that sends nothing itself.
#[cfg(feature = "cabi")]
struct Quiet;

#[cfg(feature = "cabi")]
impl Plugin for Quiet {
    const INFO: PluginInfo = Keys::INFO;
    type Params = ();
    type Processor = Reader;

    fn new(_: (), parts: Parts) -> Self {
        SENDER.set(Some(parts.midi_sender()));
        Quiet
    }

    fn activate(&mut self, _: &ProcessSetup) -> Reader {
        Reader
    }
}

#[cfg(feature = "cabi")]
#[test]
fn what_a_plugin_sends_waits_through_a_block_of_no_frames() {
    let host = crate::cabi::TestHost::<Keys>::new();
    assert_eq!(host.activate(48_000.0, 64, Width::STEREO), Ok(()));
    press();
    host.process_in_place(&mut [&mut [], &mut []], 0);
    assert_eq!(read(), [], "such a block plays nothing");
    host.process_in_place(&mut [&mut [0.0; 8], &mut [0.0; 8]], 8);
    assert_eq!(read(), [Read::On(0, PAGE_KEY)]);
}

#[cfg(feature = "vst3")]
#[test]
fn what_a_plugin_sends_itself_and_passes_on_goes_out_through_vst3() {
    use crate::vst3::{BusEvent, TestHost};

    let mut host = TestHost::<Keys>::new();
    assert_eq!(Shell::activate(&mut host), Ok(()));
    Shell::start(&mut host);
    press();
    host.play(0.0);
    let on = BusEvent::NoteOn {
        offset: 0,
        channel: 0,
        pitch: 69,
        velocity: 1.0,
        tuning: 0.0,
        id: -1,
    };
    assert_eq!(host.sent(), [on], "a note that the host didn't name");
}

#[cfg(feature = "cabi")]
#[test]
fn what_a_plugin_sends_itself_and_passes_on_goes_out_through_the_c_interface() {
    use crate::cabi::{HaptoPacket, MidiBlock, TestHost};

    let host = TestHost::<Keys>::new();
    assert_eq!(host.activate(48_000.0, 64, Width::STEREO), Ok(()));
    let in_midi_1 = [0x2090_457F, 0, 0, 0];
    let in_midi_2 = [0x4090_4500, 0xFFFF_0000, 0, 0];
    for (midi_1_out, words) in [(false, in_midi_2), (true, in_midi_1)] {
        press();
        let mut out = [HaptoPacket::NONE; 4];
        let midi = MidiBlock {
            midi_in: &[],
            midi_out: &mut out,
            midi_1_out,
            midi_in_dropped: 0,
        };
        let block = &mut [&mut [0.0; 8][..], &mut [0.0; 8]];
        let (_, sent) = host.process_with_midi(block, 8, midi);
        assert_eq!((sent, out[0].words), (1, words));
    }
}

#[cfg(feature = "standalone")]
#[test]
fn what_a_plugin_sends_lands_ahead_of_the_app_s_midi_and_goes_out_with_it() {
    use crate::Event;
    use crate::standalone::{Standalone, StandaloneBlock};

    let app = Standalone::<Keys>::new();
    let mut audio = app.audio();
    assert_eq!(app.activate(48_000.0, 64, Width::STEREO), Ok(()));
    press();
    let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
    let outputs = &mut [&mut left[..], &mut right[..]];
    let midi = [Event::new(0, [0x4090_3C00, 0xFFFF_0000, 0, 0])];
    let block = StandaloneBlock::new(&[], outputs).with_midi(8, &midi);
    let mut out = Vec::new();
    let status = audio.process(block, |sent| out.extend_from_slice(sent));
    assert_eq!(status, Some(Status::Continue));
    assert_eq!(read(), [Read::On(0, PAGE_KEY), Read::On(0, HOST_KEY)]);
    let heads: Vec<u32> = out.iter().map(|event| event.words[0]).collect();
    assert_eq!(heads, [0x4090_4500, 0x4090_3C00]);
}

#[cfg(feature = "standalone")]
#[test]
fn what_finds_no_room_beside_the_host_s_midi_plays_in_the_next_block() {
    use crate::Event;
    use crate::engine::EVENTS;
    use crate::standalone::{Standalone, StandaloneBlock};

    let app = Standalone::<Keys>::new();
    let mut audio = app.audio();
    assert_eq!(app.activate(48_000.0, 64, Width::STEREO), Ok(()));
    let mut play = |midi: &[Event]| {
        let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
        let outputs = &mut [&mut left[..], &mut right[..]];
        let block = StandaloneBlock::new(&[], outputs).with_midi(8, midi);
        assert_eq!(audio.process(block, |_| {}), Some(Status::Continue));
        read()
    };
    press();
    assert_eq!(play(&[]), [Read::On(0, PAGE_KEY)]);

    release();
    // Each lets go of the sustain pedal, so they may fill the whole block.
    let full = vec![Event::new(0, [0x40B0_4000, 0, 0, 0]); EVENTS];
    let host_s = play(&full);
    assert!(host_s.iter().all(|read| *read == Read::Control(0, 64)));
    assert_eq!(host_s.len(), EVENTS, "all of the host's");
    assert_eq!(play(&[]), [Read::Off(0, PAGE_KEY)]);
}
