//! Instruction counts for a mono source written into a stereo block, through
//! a typed layout's own frames and placed by pan through a `VoiceAudio`'s,
//! and for a `Poly` that takes notes and renders its voices.
//!
//! CI runs them with iai-callgrind and compares them with the pull request's
//! base. The first two show whether placing a voice keeps it at a typed
//! layout's speed. The rest show what a change to `Poly` costs each note and
//! each block, with a voice that does almost nothing, so the counts are
//! `Poly`'s own. A note that its host names, as VST3 does, starts from the
//! defaults. Any other note starts from what its key was left at, and finding
//! that searches a table of 256 keys, which costs more here than the rest of
//! its note-on, so both kinds are counted.

#![allow(missing_docs, reason = "the benchmark macros generate public items")]

use std::hint::black_box;

use hapto_audio::AudioBuf;
use hapto_audio::layout::StereoOut;
use hapto_midi::{
    Centred, Channel, Expression, Group, Key, Message, NoteId, NoteOff, NoteOn, Poly, Voice,
    VoiceAudio,
};
use iai_callgrind::{library_benchmark, library_benchmark_group, main};

/// A block's frames: a common host block size.
const FRAMES: usize = 512;

#[library_benchmark]
#[bench::block(AudioBuf::<StereoOut>::new(FRAMES))]
fn a_mono_source_into_a_typed_frame(mut buffer: AudioBuf<StereoOut>) -> AudioBuf<StereoOut> {
    let level = black_box(0.25_f32);
    for [left, right] in buffer.audio().frames_mut() {
        *left += level;
        *right += level;
    }
    buffer
}

#[library_benchmark]
#[bench::block(AudioBuf::<StereoOut>::new(FRAMES))]
fn a_mono_voice_placed_by_pan(mut buffer: AudioBuf<StereoOut>) -> AudioBuf<StereoOut> {
    let level = black_box(0.25_f32);
    let mut out = VoiceAudio::new(buffer.audio(), black_box(Centred::new(0.3)));
    for frame in out.frames_mut() {
        frame.add(level);
    }
    buffer
}

/// How many notes a player holds at once.
const NOTES: u8 = 16;

/// The sustain pedal's controller.
const SUSTAIN: u8 = 64;

/// A voice that adds one sample, so that a count is `Poly`'s walk and the
/// values it gathers for the voice. It reads them through a `black_box`,
/// which keeps the compiler from dropping the ones that it doesn't use.
#[derive(Debug, Default)]
struct Tick {
    on: bool,
}

impl Voice for Tick {
    fn start(&mut self, _: &NoteOn) {
        self.on = true;
    }

    fn release(&mut self, _: &NoteOff) {
        self.on = false;
    }

    fn render(&mut self, expression: &Expression<'_>, out: &mut VoiceAudio<'_>) {
        let level = black_box(expression).pitch.hz() * 1e-6;
        if let Some(frame) = out.frames_mut().next() {
            frame.add(level);
        }
    }

    fn is_done(&self) -> bool {
        !self.on
    }
}

/// Returns a `Poly` of `voices` voices with nothing playing.
fn idle(voices: u8) -> Poly<Tick> {
    Poly::new(usize::from(voices), Tick::default)
}

/// Returns a `Poly` of `voices` voices, each playing a note.
fn playing(voices: u8) -> Poly<Tick> {
    let mut poly = idle(voices);
    for key in 0..voices {
        poly.handle(&on(note(key)));
    }
    poly
}

/// Returns a note on the `index`th key, as a host that names no notes sends
/// it.
fn note(index: u8) -> NoteOn {
    NoteOn::new(Key::from_wire(index), 0.8)
}

/// Returns a note on the `index`th key that its host names.
fn named(index: u8) -> NoteOn {
    note(index).with_id(NoteId::hosts(u32::from(index)))
}

/// Returns the message that starts `note`.
fn on(note: NoteOn) -> Message<'static> {
    Message::NoteOn(note)
}

/// Returns the message that ends `note`.
fn off(note: NoteOn) -> Message<'static> {
    Message::NoteOff(note.off(0.5))
}

/// Returns the sustain pedal at `value`, 1 for down and 0 for up.
fn sustain(value: f32) -> Message<'static> {
    Message::Control {
        group: Group::FIRST,
        channel: Channel::FIRST,
        controller: SUSTAIN,
        value,
    }
}

#[library_benchmark]
#[bench::a_voice_for_each(idle(NOTES))]
#[bench::half_as_many_voices(idle(NOTES / 2))]
fn notes_started_and_released(mut poly: Poly<Tick>) -> Poly<Tick> {
    for key in 0..NOTES {
        poly.handle(black_box(&on(note(key))));
    }
    for key in 0..NOTES {
        poly.handle(black_box(&off(note(key))));
    }
    poly
}

#[library_benchmark]
#[bench::a_voice_for_each(idle(NOTES))]
#[bench::half_as_many_voices(idle(NOTES / 2))]
fn host_named_notes_started_and_released(mut poly: Poly<Tick>) -> Poly<Tick> {
    for key in 0..NOTES {
        poly.handle(black_box(&on(named(key))));
    }
    for key in 0..NOTES {
        poly.handle(black_box(&off(named(key))));
    }
    poly
}

#[library_benchmark]
#[bench::a_voice_for_each(idle(NOTES))]
fn notes_held_by_the_sustain_pedal(mut poly: Poly<Tick>) -> Poly<Tick> {
    poly.handle(black_box(&sustain(1.0)));
    for key in 0..NOTES {
        poly.handle(black_box(&on(note(key))));
    }
    for key in 0..NOTES {
        poly.handle(black_box(&off(note(key))));
    }
    poly.handle(black_box(&sustain(0.0)));
    poly
}

#[library_benchmark]
#[bench::a_chord(playing(NOTES), AudioBuf::<StereoOut>::new(FRAMES))]
#[bench::every_key(playing(128), AudioBuf::<StereoOut>::new(FRAMES))]
fn voices_rendered(
    mut poly: Poly<Tick>,
    mut buffer: AudioBuf<StereoOut>,
) -> (Poly<Tick>, AudioBuf<StereoOut>) {
    poly.render(&mut buffer.audio());
    (poly, buffer)
}

library_benchmark_group!(
    name = voices;
    benchmarks = a_mono_source_into_a_typed_frame, a_mono_voice_placed_by_pan
);
library_benchmark_group!(
    name = poly;
    benchmarks =
        notes_started_and_released,
        host_named_notes_started_and_released,
        notes_held_by_the_sustain_pedal,
        voices_rendered
);
main!(library_benchmark_groups = voices, poly);
