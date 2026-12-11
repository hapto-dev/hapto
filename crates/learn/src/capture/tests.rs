//! The words capture shares, and the loom model of its block counts.

use super::*;

#[test]
fn a_staged_capture_round_trips_through_its_word() {
    for control in [
        Control::Cc(127),
        Control::Nrpn(16383),
        Control::Note(0),
        Control::Nrpn(0),
    ] {
        for (group, channel) in [(0, 0), (15, 15), (3, 9)] {
            for resolution in [Resolution::Fine, Resolution::Coarse, Resolution::Waiting] {
                let staged = Staged {
                    generation: u32::MAX,
                    source: Source {
                        control,
                        group: Some(group),
                        channel: Some(channel),
                    },
                    resolution,
                };
                assert_eq!(Staged::unpack(staged.pack()), Some(staged));
            }
        }
    }
    assert_eq!(Staged::unpack(0), None, "generation 0 is empty");
}

#[test]
fn an_arm_round_trips_through_its_word_and_disarmed_is_zero() {
    for generation in [1, 2, u32::MAX] {
        for takes in [
            Takes::CONTROLLER,
            Takes::NOTE,
            Takes::CONTROLLER | Takes::NOTE,
        ] {
            for remap in [false, true] {
                let arm = ArmWord {
                    generation,
                    takes,
                    remap,
                };
                assert_eq!(ArmWord::unpack(arm.pack()), arm);
            }
        }
    }
    assert_eq!(ArmWord::DISARMED.pack(), 0, "a fresh slot is disarmed");
    assert_eq!(ArmWord::unpack(0), ArmWord::DISARMED);
}

#[test]
fn takes_debugs_as_the_kinds_it_takes() {
    for (takes, shown) in [
        (Takes::CONTROLLER, "Takes(CONTROLLER)"),
        (Takes::NOTE, "Takes(NOTE)"),
        (Takes::CONTROLLER | Takes::NOTE, "Takes(CONTROLLER | NOTE)"),
        (Takes(0), "Takes(none)"),
    ] {
        assert_eq!(format!("{takes:?}"), shown);
    }
}

#[cfg(loom)]
mod loom_models {
    use std::sync::Arc;
    // `std`'s, because it counts across the interleavings.
    use std::sync::atomic::AtomicUsize;

    use loom::sync::atomic::{AtomicBool, Ordering};

    use super::super::{Arm, Policy, Slots, Stager, Takes};
    use crate::parse::{Message, Value};
    use crate::{Control, CustomId, TargetId};

    /// An arm that takes controllers, and the audio thread's side of it.
    fn armed() -> (Arm, Stager) {
        let slots = Arc::new(Slots::default());
        let mut arm = Arm::new(Arc::clone(&slots));
        arm.arm(TargetId::Custom(CustomId(0)), Takes::CONTROLLER);
        let policy = Policy {
            channel_mode: true,
            ccs: Vec::new(),
            nrpns: Vec::new(),
            remaps: Vec::new(),
        };
        (arm, Stager::new(slots, policy))
    }

    /// NRPN 300's data entry, with its low byte or without.
    fn data_entry(low: Option<u8>) -> Message {
        Message {
            control: Control::Nrpn(300),
            group: 0,
            channel: 0,
            value: Value::Nrpn { high: 64, low },
        }
    }

    /// The audio thread runs two blocks, an NRPN high byte and then its low
    /// byte, while the UI polls three times. However the polls fall, none
    /// settles the high byte as coarse, and a poll after both blocks learns
    /// the 14-bit NRPN. Counting polls alone fails, and so does settling once
    /// the count of blocks begun has moved: a poll can land after the second
    /// block began but before it offered the low byte. Weakening the ended
    /// count's release or acquire fails too.
    #[test]
    fn loom_a_low_byte_in_the_next_block_is_never_missed() {
        loom::model(|| {
            let (mut arm, mut stager) = armed();
            let audio = loom::thread::spawn(move || {
                for message in [data_entry(None), data_entry(Some(5))] {
                    stager.block(|offers| offers.offer(&message));
                }
            });
            let mut learned = None;
            for _ in 0..3 {
                if learned.is_none() {
                    learned = arm.capture();
                }
            }
            audio.join().expect("the audio thread");
            let (_, mapping) = learned
                .or_else(|| arm.capture())
                .expect("a poll after both blocks learns it");
            assert!(!mapping.coarse, "the low byte came in the next block");
        });
    }

    /// The audio thread runs two blocks of one controller while the UI polls
    /// twice, maps it, and arms another target for notes. An exclusive learn
    /// has to remove the controller from both blocks, so each one has to find
    /// it captured or mapped, whichever of the two arms it reads. Weakening
    /// the release of either of the arm's stores fails, and so does weakening
    /// its acquire.
    ///
    /// The model has its own copy of the order in which `Learn::commit`
    /// publishes and disarms, and in which `LearnAudio::process` reads the
    /// table after the arm. Both orders are needed, but a change to either of
    /// those functions fails only the threaded test in `tests/exclusive.rs`.
    #[test]
    fn loom_a_controller_is_captured_or_mapped_in_every_block() {
        // Counts the interleavings in which a poll maps the controller.
        let commits = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&commits);
        loom::model(move || {
            let (mut arm, mut stager) = armed();
            let seven = Message {
                control: Control::Cc(7),
                group: 0,
                channel: 0,
                value: Value::Seven(127),
            };
            // Stands in for the published table, which is std's and not
            // loom's. It's read relaxed, as `triple_buffer` first reads
            // whether a new table is waiting.
            let mapped = Arc::new(AtomicBool::new(false));
            let table = Arc::clone(&mapped);
            let audio = loom::thread::spawn(move || {
                for _ in 0..2 {
                    stager.block(|offers| {
                        let mapped = table.load(Ordering::Relaxed);
                        offers.offer(&seven);
                        assert!(offers.captures(&seven) || mapped);
                    });
                }
            });
            for _ in 0..2 {
                if arm.capture().is_some() {
                    mapped.store(true, Ordering::Relaxed);
                    arm.disarm();
                    arm.arm(TargetId::Custom(CustomId(0)), Takes::NOTE);
                    counted.fetch_add(1, Ordering::Relaxed);
                }
            }
            audio.join().expect("the audio thread");
        });
        assert_ne!(commits.load(Ordering::Relaxed), 0, "no poll mapped it");
    }
}
