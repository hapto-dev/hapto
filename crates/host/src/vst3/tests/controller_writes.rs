//! What a host writes through the controller, as its own panel does: ignored
//! while the host's song plays, and landed at once while the song is stopped,
//! once the host has stopped sending blocks, and while the plugin isn't
//! active, so the next save has it.

use ::vst3::Steinberg::Vst::IProcessContextRequirements_::Flags_::kNeedTransportState;
use ::vst3::Steinberg::Vst::IProcessContextRequirementsTrait;
use ::vst3::Steinberg::uint32;

use super::super::TestHost;
use super::{GAIN, Probe, running};

/// More ticks than the half second with no block, after which blocks count
/// as stopped.
const HALF_A_SECOND: usize = 40;

/// Plays a block of 8 frames, after `changes`.
fn play(host: &mut TestHost<Probe>, changes: &[(u32, f64)]) {
    let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
    let block = &mut [&mut left[..], &mut right[..]];
    assert_eq!(host.process_in_place(block, 8, changes), Ok(()));
}

/// Writes `value` through the controller, and returns the gain that a new
/// instance has once it has loaded what `host` saves then.
fn written_and_saved(host: &TestHost<Probe>, value: f64) -> f64 {
    assert_eq!(host.set_normalized(GAIN, value), Ok(()));
    let saved = host.save().expect("saved");
    let again = TestHost::<Probe>::new();
    assert_eq!(again.load(&saved), Ok(()));
    again.normalized(GAIN)
}

#[test]
fn a_write_while_the_song_is_stopped_is_saved() {
    let mut host = running(64);
    play(&mut host, &[(GAIN, 0.25)]);
    assert_eq!(written_and_saved(&host, 0.75), 0.75);
}

#[test]
fn a_write_while_the_song_plays_never_replaces_the_automation() {
    let mut host = running(64);
    host.play_song(true);
    play(&mut host, &[(GAIN, 0.75)]);
    assert_eq!(written_and_saved(&host, 0.25), 0.75);

    host.play_song(false);
    play(&mut host, &[]);
    assert_eq!(written_and_saved(&host, 0.25), 0.25, "the song stopped");
}

#[test]
fn a_write_once_blocks_have_stopped_is_saved() {
    let mut host = running(64);
    host.play_song(true);
    play(&mut host, &[(GAIN, 0.25)]);
    for _ in 0..HALF_A_SECOND {
        host.tick();
    }
    assert_eq!(written_and_saved(&host, 0.75), 0.75);
}

#[test]
fn a_write_once_the_host_has_stopped_processing_is_saved() {
    let mut host = running(64);
    host.play_song(true);
    play(&mut host, &[(GAIN, 0.25)]);
    assert_eq!(host.stop(), Ok(()));
    assert_eq!(written_and_saved(&host, 0.75), 0.75);
}

#[test]
fn a_write_while_inactive_is_saved_whatever_else_the_host_calls() {
    let mut host = running(64);
    host.play_song(true);
    play(&mut host, &[(GAIN, 0.25)]);
    assert_eq!(host.deactivate(), Ok(()));
    assert_eq!(written_and_saved(&host, 0.75), 0.75);

    assert_eq!(host.start(), Ok(()), "processing with no activation");
    play(&mut host, &[]);
    for _ in 0..HALF_A_SECOND {
        host.tick();
    }
    assert_eq!(written_and_saved(&host, 0.5), 0.5, "no block played");
}

#[test]
fn the_host_is_asked_whether_its_song_plays() {
    let host = running(64);
    // SAFETY: the call passes no pointer.
    let needs = unsafe { host.component().getProcessContextRequirements() };
    assert_eq!(needs, kNeedTransportState as uint32);
}
