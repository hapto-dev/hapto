//! The values that every shell has its host show and not record, because they
//! follow from MIDI that the host records itself: a learned controller's while
//! learn's relay is off, and the processor's own syncs. The host is asked to
//! re-read every value only when no block takes them, and a value that a host
//! writes back late never steps the parameter back. The host counts its
//! project as changed, REAPER too, which is shown none of them.

use hapto_params::RELAY_IDLE_TICKS;

use super::relay::{EDIT, Own, Relayed, assert_heard, controller, kit, map, settled, ticks};
use super::{Edit, Shell};

/// How many ticks values wait for a block before the host is asked to re-read
/// every value.
#[cfg(feature = "vst3")]
const LATE_TICKS: u32 = 30;

fn shown(normalized: f64) -> Edit {
    Edit::Shown(Some(normalized))
}

/// Plays a block and ticks once, so the shell shows its host what waits,
/// whichever of the two it shows a value in. Returns what the host heard of
/// the gain since it was last asked.
fn played<S: Shell>(host: &mut S) -> Vec<Edit> {
    host.play(0.0);
    ticks(host, 1)
}

/// A new instance that is processing, with learn's relay off and controller 7
/// mapped to the gain.
fn mapped<S: Shell>() -> S {
    let mut host = settled::<S>(false);
    map(&mut host);
    assert_eq!(host.activate(), Ok(()));
    host.start();
    played(&mut host);
    host
}

through_every_shell!(
    Relayed:
    a_learned_value_is_shown_once_with_its_newest_value_and_never_recorded,
    the_processor_s_own_sync_is_shown_and_drops_an_edit_waiting,
    a_shown_value_waits_while_the_user_holds_the_parameter,
    a_value_that_the_user_replaced_is_not_shown,
);

fn a_learned_value_is_shown_once_with_its_newest_value_and_never_recorded<S: Shell>() {
    let mut host = mapped::<S>();
    // 30 of 127 is 2.36, which snaps to 2.5.
    controller(100);
    controller(30);
    assert_heard(&played(&mut host), &[shown(0.25)]);
    assert_eq!(kit(|kit| kit.gain.get()), 2.5, "learn wrote the gain");
    // Moved within one step, it changes nothing, so there is nothing to show.
    controller(31);
    assert_heard(&played(&mut host), &[]);
    assert_heard(&ticks(&mut host, 2 * RELAY_IDLE_TICKS), &[]);
    host.expect_faults(0);
}

fn the_processor_s_own_sync_is_shown_and_drops_an_edit_waiting<S: Shell>() {
    let mut host = mapped::<S>();
    EDIT.set(Some(Own::Sync(4.0)));
    assert_heard(&played(&mut host), &[shown(0.4)]);
    // An edit, and then a sync before the tick: the host hears no edit and is
    // shown the sync's value alone.
    EDIT.set(Some(Own::Edit(9.0)));
    host.play(0.0);
    EDIT.set(Some(Own::Sync(1.0)));
    assert_heard(&played(&mut host), &[shown(0.1)]);
    assert_heard(&played(&mut host), &[]);
    assert_heard(&ticks(&mut host, 2 * RELAY_IDLE_TICKS), &[]);
    assert_eq!(kit(|kit| kit.gain.get()), 1.0);
    host.expect_faults(0);
}

fn a_shown_value_waits_while_the_user_holds_the_parameter<S: Shell>() {
    let mut host = mapped::<S>();
    let drag = kit(|kit| kit.parts.borrow().ui().begin(&kit.gain));
    assert_heard(&played(&mut host), &[Edit::Begin]);
    // Inside the user's gesture, the host would record it.
    controller(127);
    for _ in 0..3 {
        assert_heard(&played(&mut host), &[]);
    }
    drop(drag);
    assert_heard(&ticks(&mut host, 1)[..1], &[Edit::End]);
    controller(64);
    assert_heard(&played(&mut host), &[shown(0.5)]);
    host.expect_faults(0);
}

fn a_value_that_the_user_replaced_is_not_shown<S: Shell>() {
    let mut host = mapped::<S>();
    controller(127);
    kit(|kit| assert!(kit.parts.borrow().ui().write(&kit.gain, 3.0)));
    host.tick();
    assert_heard(
        &played(&mut host),
        &[Edit::Begin, Edit::Value(Some(0.3)), Edit::End],
    );
    assert_eq!(kit(|kit| kit.gain.get()), 3.0);
    host.expect_faults(0);
}

/// The VST3 host's side: values go out with a block, and a host may write each
/// one back a few blocks later through `setParamNormalized`, as Cubase does.
#[cfg(feature = "vst3")]
mod vst3 {
    use std::thread;

    use ::vst3::Steinberg::Vst::IComponentTrait;
    use ::vst3::Steinberg::{kResultFalse, kResultOk};
    use hapto_params::host_id;

    use super::super::relay::TELL_HOST;
    use super::*;
    use crate::vst3::{Refused, TestHost};

    /// Plays a block with `changes` and returns what the plugin showed in it.
    fn block(host: &mut TestHost<Relayed>, changes: &[(u32, f64)]) -> Vec<(u32, f64)> {
        let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
        let channels = &mut [&mut left[..], &mut right[..]];
        assert_eq!(host.process_in_place(channels, 8, changes), Ok(()));
        let points = host.output_points().into_iter();
        let shown = points.map(|(id, frame, value)| {
            assert_eq!(frame, 0, "at the block's first frame");
            (id, value)
        });
        shown.collect()
    }

    /// Moves controller 7 to `value` and returns the value of the gain that
    /// the next block shows.
    fn swept(host: &mut TestHost<Relayed>, value: u8) -> f64 {
        controller(value);
        let shown = block(host, &[]);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].0, host_id("gain"));
        shown[0].1
    }

    fn write_back(host: &TestHost<Relayed>, normalized: f64) {
        assert_eq!(host.set_normalized(host_id("gain"), normalized), Ok(()));
    }

    fn gain() -> f32 {
        kit(|kit| kit.gain.get())
    }

    /// An instance that plays, or that a host which never calls
    /// `setProcessing` plays.
    fn playing(says_so: bool) -> TestHost<Relayed> {
        let mut host = settled::<TestHost<Relayed>>(false);
        map(&mut host);
        assert_eq!(Shell::activate(&mut host), Ok(()));
        if says_so {
            assert_eq!(TestHost::start(&host), Ok(()));
        }
        host
    }

    #[test]
    fn a_host_that_writes_shown_values_back_late_never_steps_the_parameter_back() {
        // The song is stopped, so nothing but the guard keeps its writes off.
        let mut host = playing(false);
        let first = swept(&mut host, 32);
        let second = swept(&mut host, 64);
        let third = swept(&mut host, 96);
        assert_eq!((first, second, third), (0.25, 0.5, 0.75));
        for echo in [first, second, third] {
            write_back(&host, echo);
            assert_eq!(gain(), 7.5, "after {echo}");
        }
        // Each was forgotten as it came back, so the same value again is the
        // user's.
        write_back(&host, first);
        assert_eq!(gain(), 2.5);
    }

    #[test]
    fn values_written_back_after_a_stop_are_ignored_and_a_user_s_are_not() {
        let mut host = playing(true);
        let first = swept(&mut host, 32);
        let second = swept(&mut host, 64);
        // The song is stopped, so only the guard keeps the value off, and it
        // counts as come back.
        write_back(&host, first);
        assert_eq!(gain(), 5.0);
        controller(96);
        assert_eq!(TestHost::stop(&host), Ok(()));
        write_back(&host, second);
        assert_eq!(gain(), 7.5);
        write_back(&host, first);
        assert_eq!(gain(), 2.5);
        // A value that the host was never shown lands at once.
        write_back(&host, 0.1);
        assert_eq!(gain(), 1.0);
    }

    #[test]
    fn a_value_written_back_while_the_song_plays_counts_as_come_back() {
        let mut host = playing(true);
        host.play_song(true);
        let first = swept(&mut host, 32);
        swept(&mut host, 64);
        write_back(&host, first);
        assert_eq!(gain(), 5.0, "the song plays");
        host.play_song(false);
        assert_eq!(block(&mut host, &[]), []);
        // It came back while the song played, so the same value is now the
        // user's.
        write_back(&host, first);
        assert_eq!(gain(), 2.5);
    }

    #[test]
    fn automation_of_a_value_that_was_just_shown_lands() {
        let mut host = playing(true);
        let first = swept(&mut host, 32);
        swept(&mut host, 64);
        assert_eq!(block(&mut host, &[(host_id("gain"), first)]), []);
        assert_eq!(gain(), 2.5);
    }

    #[test]
    fn a_value_that_the_host_never_wrote_back_is_the_user_s_after_half_a_second() {
        let mut host = playing(false);
        let first = swept(&mut host, 32);
        swept(&mut host, 64);
        for _ in 0..31 {
            host.tick();
        }
        write_back(&host, first);
        assert_eq!(gain(), 2.5);
    }

    #[test]
    fn values_that_no_block_takes_end_in_one_re_read() {
        let mut host = playing(true);
        assert_eq!(TestHost::stop(&host), Ok(()));
        // No blocks at all.
        controller(32);
        assert_heard(&ticks(&mut host, LATE_TICKS - 1), &[]);
        assert_heard(&ticks(&mut host, 1), &[Edit::Reread]);
        assert_heard(&ticks(&mut host, LATE_TICKS + 1), &[]);
        assert_eq!(block(&mut host, &[]), [], "the re-read had it");
        // Blocks from a host that lists no output changes, lends no queue for
        // one, or lends it and refuses the value.
        assert_eq!(TestHost::start(&host), Ok(()));
        let hosts: [fn(&mut TestHost<Relayed>); 3] = [
            |host| host.take_output_changes(None),
            |host| host.take_output_changes(Some(0)),
            TestHost::refuse_output_points,
        ];
        for (takes, value) in hosts.into_iter().zip([64, 96, 32]) {
            takes(&mut host);
            controller(value);
            let mut heard = Vec::new();
            for _ in 0..=LATE_TICKS {
                heard.extend(played(&mut host));
            }
            assert_heard(&heard, &[Edit::Reread]);
        }
        // Nothing that the host didn't take counts as shown to it.
        assert_eq!(TestHost::stop(&host), Ok(()));
        controller(0);
        write_back(&host, 0.25);
        assert_eq!(gain(), 2.5);
    }

    #[test]
    fn a_value_that_the_host_has_no_room_for_goes_out_with_the_next_block() {
        let mut host = playing(true);
        host.take_output_changes(Some(0));
        controller(32);
        assert_eq!(block(&mut host, &[]), []);
        host.take_output_changes(Some(1));
        assert_eq!(block(&mut host, &[]), [(host_id("gain"), 0.25)]);
        assert_heard(&ticks(&mut host, LATE_TICKS + 1), &[]);
    }

    #[test]
    fn a_block_that_is_refused_before_an_activation_shows_nothing() {
        let mut host = playing(true);
        host.take_output_changes(Some(0));
        controller(32);
        assert_eq!(block(&mut host, &[]), [], "no room, so it waits");
        host.take_output_changes(Some(1));
        assert_eq!(TestHost::stop(&host), Ok(()));
        assert_eq!(host.deactivate(), Ok(()));
        let component = host.interfaces().0.clone();
        thread::scope(|scope| {
            // SAFETY: `component` holds a reference, and the call passes no
            // pointer.
            let call = scope.spawn(|| unsafe { component.setActive(1) });
            assert_eq!(call.join().expect("returned"), kResultOk);
        });
        let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
        let channels = &mut [&mut left[..], &mut right[..]];
        assert_eq!(
            host.process_in_place(channels, 8, &[]),
            Err(Refused(kResultFalse))
        );
        assert_eq!(host.output_changes(), [], "the host drops a refused block");
        host.tick();
        assert_eq!(block(&mut host, &[]), [(host_id("gain"), 0.25)]);
    }

    #[test]
    fn reaper_is_shown_nothing_and_every_other_host_is() {
        for (name, shows) in [("REAPER", false), ("Cubase", true), ("", true)] {
            TELL_HOST.set(false);
            let mut host = TestHost::<Relayed>::in_host(name);
            map(&mut host);
            assert_eq!(Shell::activate(&mut host), Ok(()));
            assert_eq!(TestHost::start(&host), Ok(()));
            controller(32);
            let values = if shows {
                vec![(host_id("gain"), 0.25)]
            } else {
                vec![]
            };
            assert_eq!(block(&mut host, &[]), values, "{name:?}");
            assert_eq!(gain(), 2.5, "{name:?}");
            host.tick();
            assert_eq!(host.heard().state, 1, "{name:?} saves the change");
            // REAPER was shown nothing, so its write of the same value is the
            // user's.
            controller(64);
            block(&mut host, &[]);
            write_back(&host, 0.25);
            assert_eq!(gain(), if shows { 5.0 } else { 2.5 }, "{name:?}");
            assert_heard(&ticks(&mut host, LATE_TICKS + 1), &[]);
        }
    }

    #[test]
    fn a_flush_without_buses_shows_values_too() {
        let mut host = playing(true);
        controller(32);
        assert_eq!(host.flush(&[], &[]), Ok(()));
        assert_eq!(host.output_changes(), [(host_id("gain"), 0.25)]);
    }
}
