//! Controllers that learn shares with the plugin. A shared controller that
//! drives a parameter, that learn captures, that is a remap's own or that plays
//! a remap still reaches the plugin on its channels. Every other group, channel
//! and controller, a note or an NRPN of the same number, and an empty list,
//! leave learn as it was. Also what the list holds, a project loaded while a
//! list is shared, and the copies in a list that is short of room, which keeps
//! the last that fit, by example and as a property.

mod common;

use hapto_learn::{Config, Control, Learned, Mapping, Remap, SharedControllers, Source, Takes};
use hapto_midi::{Channel, Group};
use hapto_ump::{ChannelMessage, Event, EventList, Midi1Message};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

use common::{Rig, midi2, on, upgraded};

const SUSTAIN: Remap = Remap::new("sustain", 64);
const SOFT: Remap = Remap::new("soft", 67);

/// A piano's config, exclusive or not, with its sustain and soft pedals as
/// remaps.
fn piano(exclusive: bool) -> Config {
    let mut config = Config::default();
    config.exclusive = exclusive;
    config.remaps = vec![SUSTAIN, SOFT];
    config
}

/// The controllers of the Piano Profile that a piano shares on the first
/// channel of the first group.
fn profile() -> SharedControllers {
    let mut shared = SharedControllers::new();
    shared.share(Group::FIRST, Channel::FIRST, [7, 11, 64, 66, 67, 72, 74]);
    shared
}

/// The mapping of controller `number` on any group and channel.
fn any_cc(number: u8) -> Mapping {
    Mapping::new(Source::any(Control::Cc(number)))
}

/// A MIDI 1.0 controller on group 0 and `channel`, 0 for channel 1.
fn cc(channel: u8, controller: u8, value: u8) -> Event {
    on(
        0,
        channel,
        Midi1Message::ControlChange { controller, value },
    )
}

/// Runs `sent` through `rig` as one block, each message at the frame of its
/// place, and returns each message that the plugin then reads as its frame,
/// channel, controller and 7-bit value.
fn read(rig: &mut Rig, sent: &[Event]) -> Vec<(u32, u8, u8, u8)> {
    let mut events = upgraded(&mut rig.upgrade, sent);
    rig.audio.process(&mut events);
    events.as_slice().iter().map(controller).collect()
}

/// The frame, channel, controller and 7-bit value of `event`.
fn controller(event: &Event) -> (u32, u8, u8, u8) {
    match event.channel_voice() {
        Some(voice) => match voice.message {
            ChannelMessage::ControlChange { controller, value } => {
                (event.offset, voice.channel, controller, (value >> 25) as u8)
            }
            other => panic!("a controller, not {other:?}"),
        },
        None => panic!("a channel voice message, not {event:?}"),
    }
}

#[test]
fn a_learned_slider_moves_and_the_plugin_still_reads_its_controller_where_it_s_shared() {
    let mut rig = Rig::new(1, 0.5, piano(true));
    rig.learn.map(rig.ids[0], any_cc(11)).expect("legal");

    // With nothing shared, an exclusive learn takes the pedal on every
    // channel.
    assert_eq!(read(&mut rig, &[cc(0, 11, 0), cc(1, 11, 0)]), []);
    assert_eq!(rig.value(0), 0.0);

    // Shared on channel 1, the pedal moves the slider on both, and the
    // plugin reads it on channel 1 alone.
    rig.learn.set_shared(&profile());
    let read_back = read(&mut rig, &[cc(0, 11, 127), cc(1, 11, 64), cc(0, 11, 127)]);
    assert_eq!(read_back, [(0, 0, 11, 127), (2, 0, 11, 127)]);
    assert_eq!(rig.value(0), 1.0);
    assert_eq!(read(&mut rig, &[cc(1, 11, 0)]), []);
    assert_eq!(rig.value(0), 0.0);

    // Off the list again, learn takes it again.
    rig.learn.set_shared(&SharedControllers::new());
    assert_eq!(read(&mut rig, &[cc(0, 11, 127)]), []);
    assert_eq!(rig.value(0), 1.0);
}

#[test]
fn a_shared_controller_is_learned_as_any_other_and_stays_while_learn_captures_it() {
    for exclusive in [false, true] {
        let mut rig = Rig::new(1, 0.5, piano(exclusive));
        rig.learn.set_shared(&profile());
        rig.learn.arm(rig.ids[0], Takes::CONTROLLER).expect("known");
        // While a parameter is armed, and while a remap is.
        assert_eq!(read(&mut rig, &[cc(0, 11, 9)]), [(0, 0, 11, 9)]);
        let learned = rig.learn.poll();
        let mapping = Mapping::new(Source {
            control: Control::Cc(11),
            group: Some(0),
            channel: Some(0),
        });
        let mapped = Learned::Mapped {
            target: rig.ids[0].into(),
            mapping,
        };
        assert_eq!(learned, Some(mapped), "exclusive: {exclusive}");
        rig.learn.arm(SOFT, Takes::CONTROLLER).expect("a remap");
        assert_eq!(read(&mut rig, &[cc(0, 72, 9)]), [(0, 0, 72, 9)]);
        assert!(matches!(rig.learn.poll(), Some(Learned::Mapped { .. })));
        // A controller that isn't shared is taken while a remap learns it.
        rig.learn.arm(SOFT, Takes::CONTROLLER).expect("a remap");
        assert_eq!(read(&mut rig, &[cc(0, 4, 9)]), []);
    }
}

#[test]
fn a_remapped_pedal_and_its_own_shared_controller_both_play_it() {
    let mut rig = Rig::new(1, 0.5, piano(false));
    rig.learn.map(SUSTAIN, any_cc(4)).expect("legal");
    rig.learn.set_shared(&profile());
    let sent = [
        cc(0, 4, 127),
        cc(0, 64, 0),
        cc(0, 64, 127),
        cc(0, 4, 0),
        // The pedal's own controller on channel 2 plays nothing, as before.
        cc(1, 64, 127),
        cc(1, 4, 127),
    ];
    let expected = [
        (0, 0, 64, 127),
        (1, 0, 64, 0),
        (2, 0, 64, 127),
        (3, 0, 64, 0),
        (5, 1, 64, 127),
    ];
    assert_eq!(read(&mut rig, &sent), expected);
}

#[test]
fn a_shared_controller_that_plays_a_remap_is_read_as_itself_and_then_as_the_remap() {
    let mut rig = Rig::new(1, 0.5, piano(true));
    // The expression pedal plays the sustain pedal.
    rig.learn.map(SUSTAIN, any_cc(11)).expect("legal");
    rig.learn.set_shared(&profile());
    let sent = [cc(0, 11, 100), cc(1, 11, 100), cc(0, 11, 0)];
    let expected = [
        (0, 0, 11, 100),
        (0, 0, 64, 100),
        (1, 1, 64, 100),
        (2, 0, 11, 0),
        (2, 0, 64, 0),
    ];
    assert_eq!(read(&mut rig, &sent), expected);
}

#[test]
fn two_pedals_swapped_on_shared_controllers_each_play_both() {
    let mut rig = Rig::new(1, 0.5, piano(false));
    rig.learn.map(SUSTAIN, any_cc(67)).expect("legal");
    rig.learn.map(SOFT, any_cc(64)).expect("legal");
    rig.learn.set_shared(&profile());
    // Each controller reaches the plugin as itself, then as the other pedal,
    // and the one rewritten into the other is never copied again.
    let sent = [cc(0, 64, 127), cc(0, 67, 30), cc(1, 64, 127)];
    let expected = [
        (0, 0, 64, 127),
        (0, 0, 67, 127),
        (1, 0, 67, 30),
        (1, 0, 64, 30),
        (2, 1, 67, 127),
    ];
    assert_eq!(read(&mut rig, &sent), expected);
}

#[test]
fn a_pedal_reversed_on_its_own_shared_controller_is_read_once_reversed() {
    let mut rig = Rig::new(1, 0.5, piano(false));
    rig.learn.set_reversed(SOFT, true).expect("a remap");
    rig.learn.set_shared(&profile());
    let sent = [cc(0, 67, 127), cc(0, 67, 0)];
    assert_eq!(read(&mut rig, &sent), [(0, 0, 67, 0), (1, 0, 67, 127)]);
}

#[test]
fn a_pedal_reversed_on_its_own_shared_controller_stays_reversed_while_learn_captures_it() {
    for exclusive in [false, true] {
        let mut rig = Rig::new(1, 0.5, piano(exclusive));
        rig.learn.set_reversed(SOFT, true).expect("a remap");
        rig.learn.set_shared(&profile());
        rig.learn.arm(rig.ids[0], Takes::CONTROLLER).expect("known");
        // The pedal goes down, which the plugin reads reversed, as before
        // the slider was armed, and which the slider learns.
        assert_eq!(read(&mut rig, &[cc(0, 67, 0)]), [(0, 0, 67, 127)]);
        let learned = rig.learn.poll();
        assert!(
            matches!(learned, Some(Learned::Mapped { .. })),
            "exclusive: {exclusive}"
        );
    }
}

#[test]
fn a_pedal_taught_its_own_shared_controller_stays_while_a_slider_learns() {
    let mut rig = Rig::new(1, 0.5, piano(false));
    rig.learn.set_shared(&profile());
    // The user teaches the sustain pedal the keyboard's own pedal, which
    // sends 64 on channel 1, so 64 plays it on channel 1 alone.
    rig.learn.arm(SUSTAIN, Takes::CONTROLLER).expect("a remap");
    assert_eq!(read(&mut rig, &[cc(0, 64, 127)]), [(0, 0, 64, 127)]);
    assert!(matches!(rig.learn.poll(), Some(Learned::Mapped { .. })));
    let own = Source {
        control: Control::Cc(64),
        group: Some(0),
        channel: Some(0),
    };
    assert_eq!(rig.learn.mapping(SUSTAIN), Some(&Mapping::new(own)));
    // While a slider learns, the pedal still reaches the plugin.
    rig.learn.arm(rig.ids[0], Takes::CONTROLLER).expect("known");
    assert_eq!(read(&mut rig, &[cc(0, 64, 127)]), [(0, 0, 64, 127)]);
}

#[test]
fn a_shared_controller_that_plays_a_remap_plays_no_remap_while_learn_captures_it() {
    let mut rig = Rig::new(1, 0.5, piano(false));
    rig.learn.map(SUSTAIN, any_cc(11)).expect("legal");
    rig.learn.set_shared(&profile());
    rig.learn.arm(rig.ids[0], Takes::CONTROLLER).expect("known");
    // The pedal goes down, which the slider learns. Its release plays the
    // sustain pedal still, as a footswitch's release always does.
    let sent = [cc(0, 11, 127), cc(0, 11, 0)];
    let expected = [(0, 0, 11, 127), (1, 0, 11, 0), (1, 0, 64, 0)];
    assert_eq!(read(&mut rig, &sent), expected);
}

/// Runs `sent` through `rig` as one block in a list with room for `room`
/// events, each message at the frame of its place, and returns what the
/// plugin then reads and how many events the list dropped.
fn read_in(rig: &mut Rig, sent: &[Event], room: usize) -> (Vec<Event>, u32) {
    let sent: Vec<Event> = sent
        .iter()
        .zip(0..)
        .map(|(event, offset)| Event { offset, ..*event })
        .collect();
    let mut events = EventList::with_capacity(room);
    rig.upgrade.block(&sent, &mut events);
    rig.audio.process(&mut events);
    (events.as_slice().to_vec(), events.dropped())
}

#[test]
fn a_full_block_drops_the_earliest_copies_so_a_pedal_ends_at_its_latest_value() {
    let mut rig = Rig::new(1, 0.5, piano(false));
    // The sostenuto pedal (66), which the piano shares, plays the sustain
    // pedal.
    rig.learn.map(SUSTAIN, any_cc(66)).expect("legal");
    rig.learn.set_shared(&profile());
    // The modulation wheel (1), which nothing maps, then the pedal's press
    // and release, in room for one copy, so the sustain pedal comes up with
    // the pedal.
    let sent = [cc(0, 1, 5), cc(0, 66, 127), cc(0, 66, 0)];
    let (read_back, dropped) = read_in(&mut rig, &sent, 4);
    let read_back: Vec<_> = read_back.iter().map(controller).collect();
    let expected = [(0, 0, 1, 5), (1, 0, 66, 127), (2, 0, 66, 0), (2, 0, 64, 0)];
    assert_eq!(read_back, expected);
    assert_eq!(dropped, 1, "the press's copy");

    // With no room left, every copy is dropped.
    let (read_back, dropped) = read_in(&mut rig, &sent, 3);
    let read_back: Vec<_> = read_back.iter().map(controller).collect();
    assert_eq!(read_back, [(0, 0, 1, 5), (1, 0, 66, 127), (2, 0, 66, 0)]);
    assert_eq!(dropped, 2);
}

#[test]
fn a_copy_takes_the_room_of_a_message_that_learn_removes() {
    let mut rig = Rig::new(1, 0.5, piano(false));
    rig.learn.map(SUSTAIN, any_cc(11)).expect("legal");
    rig.learn.map(SOFT, any_cc(5)).expect("legal");
    rig.learn.set_shared(&profile());
    // A full list. Learn removes the soft pedal's own controller (67) on
    // channel 2, where it isn't shared, because 5 plays the soft pedal. That
    // leaves room for one of the two copies of 11, and the earlier one is
    // dropped.
    let sent = [cc(0, 11, 127), cc(1, 67, 1), cc(0, 5, 3), cc(0, 11, 0)];
    let (read_back, dropped) = read_in(&mut rig, &sent, sent.len());
    let read_back: Vec<_> = read_back.iter().map(controller).collect();
    let expected = [(0, 0, 11, 127), (2, 0, 67, 3), (3, 0, 11, 0), (3, 0, 64, 0)];
    assert_eq!(read_back, expected);
    assert_eq!(dropped, 1);
}

#[test]
fn a_list_on_one_group_leaves_every_other_group_and_channel_as_it_was() {
    let mut rig = Rig::new(1, 0.5, piano(true));
    rig.learn.map(rig.ids[0], any_cc(7)).expect("legal");
    let mut shared = SharedControllers::new();
    shared.share(Group::number(2), Channel::FIRST, [7]);
    rig.learn.set_shared(&shared);
    let on_group = |group, channel| {
        let message = Midi1Message::ControlChange {
            controller: 7,
            value: 1,
        };
        on(group, channel, message)
    };
    // Channel 1 of group 2 alone. Channel 2 of group 1 isn't shared, though
    // a list that added the group's number to the channel's would share it.
    let sent = [
        on_group(0, 0),
        on_group(1, 0),
        on_group(0, 1),
        on_group(1, 1),
    ];
    let mut events = upgraded(&mut rig.upgrade, &sent);
    rig.audio.process(&mut events);
    let read_back: Vec<(u8, u8)> = events
        .as_slice()
        .iter()
        .filter_map(Event::channel_voice)
        .map(|voice| (voice.group, voice.channel))
        .collect();
    assert_eq!(read_back, [(1, 0)]);
}

#[test]
fn a_note_or_an_nrpn_of_a_shared_controller_s_number_is_not_shared() {
    let mut rig = Rig::new(2, 0.5, piano(true));
    let note = Mapping::new(Source::any(Control::Note(64)));
    let nrpn = Mapping::new(Source::any(Control::Nrpn(64)));
    rig.learn.map(rig.ids[0], note).expect("legal");
    rig.learn.map(rig.ids[1], nrpn).expect("legal");
    rig.learn.set_shared(&profile());
    let key = Midi1Message::NoteOn {
        note: 64,
        velocity: 100,
    };
    let assignable = ChannelMessage::AssignableController {
        bank: 0,
        index: 64,
        value: u32::MAX,
    };
    let sent = [on(0, 0, key), midi2(0, 0, assignable)];
    let mut events = upgraded(&mut rig.upgrade, &sent);
    rig.audio.process(&mut events);
    assert_eq!(events.as_slice(), [], "an exclusive learn takes both");
    assert!(rig.value(0) > 0.5 && rig.value(1) == 1.0, "both moved");
}

#[test]
fn a_list_set_again_replaces_the_one_before_and_an_equal_one_changes_nothing() {
    let mut rig = Rig::new(1, 0.5, piano(true));
    rig.learn.map(rig.ids[0], any_cc(7)).expect("legal");
    rig.learn.set_shared(&profile());
    let revision = rig.learn.revision();
    rig.learn.set_shared(&profile());
    assert_eq!(rig.learn.revision(), revision, "nothing published");

    let mut on_two = SharedControllers::new();
    on_two.share(Group::FIRST, Channel::number(2), [7]);
    rig.learn.set_shared(&on_two);
    assert_eq!(rig.learn.shared(), &on_two);
    assert_eq!(read(&mut rig, &[cc(0, 7, 1), cc(1, 7, 2)]), [(1, 1, 7, 2)]);
}

#[test]
fn a_later_activation_s_audio_side_shares_what_learn_shares() {
    let mut rig = Rig::new(1, 0.5, piano(true));
    rig.learn.map(rig.ids[0], any_cc(7)).expect("legal");
    rig.learn.set_shared(&profile());
    rig.audio = rig.learn.replace_audio();
    assert_eq!(read(&mut rig, &[cc(0, 7, 1)]), [(0, 0, 7, 1)]);
}

#[test]
fn an_empty_list_leaves_every_message_as_learn_leaves_it_without_one() {
    let sent = [
        cc(0, 11, 127),
        cc(0, 64, 127),
        cc(0, 4, 127),
        cc(0, 67, 5),
        cc(1, 64, 0),
        cc(0, 1, 2),
    ];
    let run = |share: bool| {
        let mut rig = Rig::new(1, 0.5, piano(true));
        rig.learn.map(rig.ids[0], any_cc(11)).expect("legal");
        rig.learn.map(SUSTAIN, any_cc(4)).expect("legal");
        if share {
            // A list that was shared and then emptied, which publishes a
            // table of its own.
            rig.learn.set_shared(&profile());
            let revision = rig.learn.revision();
            rig.learn.set_shared(&SharedControllers::new());
            assert_ne!(rig.learn.revision(), revision);
        }
        let read_back = read(&mut rig, &sent);
        (read_back, rig.value(0))
    };
    assert_eq!(run(true), run(false));
    let expected = [(2, 0, 64, 127), (3, 0, 67, 5), (5, 0, 1, 2)];
    assert_eq!(run(true).0, expected);
}

#[test]
fn a_list_holds_what_it_shares_on_each_channel_and_compares_by_it() {
    let mut shared = SharedControllers::new();
    assert!(shared.is_empty());
    shared.share(Group::number(2), Channel::number(16), []);
    assert!(shared.is_empty(), "sharing nothing names no channel");

    shared.share(Group::number(2), Channel::number(16), [127, 0]);
    shared.share(Group::FIRST, Channel::FIRST, 64..=69);
    shared.share(Group::number(2), Channel::number(16), [1]);
    let mut same = SharedControllers::new();
    same.share(Group::FIRST, Channel::FIRST, [69, 68, 67, 66, 65, 64]);
    same.share(Group::number(2), Channel::number(16), [0, 1, 127]);
    assert_eq!(shared, same, "the order of the calls doesn't count");
    for controller in [0, 1, 127] {
        assert!(shared.contains(Group::number(2), Channel::number(16), controller));
    }
    assert!(!shared.contains(Group::number(2), Channel::number(16), 2));
    assert!(!shared.contains(Group::number(2), Channel::number(15), 0));
    assert!(!shared.contains(Group::FIRST, Channel::FIRST, 200));

    shared.clear();
    assert!(shared.is_empty());
    assert_ne!(shared, same);

    // Each controller has a bit of its own, so 64 isn't 0 and 127 isn't 63.
    let mut pedals = SharedControllers::new();
    pedals.share(Group::FIRST, Channel::FIRST, [64, 127]);
    for other in [0, 1, 63, 65, 126] {
        assert!(!pedals.contains(Group::FIRST, Channel::FIRST, other));
    }
}

#[test]
fn sharing_the_sustain_pedal_shares_no_other_controller_of_its_channel() {
    let mut rig = Rig::new(4, 0.5, piano(true));
    for (index, number) in [0, 1, 63, 65].into_iter().enumerate() {
        rig.learn
            .map(rig.ids[index], any_cc(number))
            .expect("legal");
    }
    let mut shared = SharedControllers::new();
    shared.share(Group::FIRST, Channel::FIRST, [64]);
    rig.learn.set_shared(&shared);
    let sent = [
        cc(0, 0, 1),
        cc(0, 1, 1),
        cc(0, 63, 1),
        cc(0, 64, 1),
        cc(0, 65, 1),
    ];
    // An exclusive learn takes every controller that it maps, and the sustain
    // pedal, which it doesn't map, stays.
    assert_eq!(read(&mut rig, &sent), [(3, 0, 64, 1)]);
}

#[test]
fn a_project_loaded_while_a_list_is_shared_keeps_the_list_and_saves_none_of_it() {
    let mut saving = Rig::new(1, 0.5, piano(true));
    saving.learn.map(SUSTAIN, any_cc(11)).expect("legal");
    let project = saving.learn.save();

    let mut rig = Rig::new(1, 0.5, piano(true));
    rig.learn.set_shared(&profile());
    rig.learn.restore(Some(&project)).expect("readable");
    assert_eq!(rig.learn.shared(), &profile());
    // The project's mapping plays the pedal, and the shared expression pedal
    // still reaches the plugin.
    let read_back = read(&mut rig, &[cc(0, 11, 100), cc(1, 11, 100)]);
    assert_eq!(
        read_back,
        [(0, 0, 11, 100), (0, 0, 64, 100), (1, 1, 64, 100)]
    );
    assert_eq!(rig.learn.save(), project, "the list isn't saved");
}

#[test]
#[should_panic(expected = "controller 128 is past 127")]
fn sharing_a_controller_past_127_panics() {
    SharedControllers::new().share(Group::FIRST, Channel::FIRST, [128]);
}

/// A message of the property test below: controller 11 or 66, which play the
/// pedals and are shared on channel 1, the pedals' own, 64 and 67, a
/// controller that moves the slider, or one that nothing maps, on channel 1
/// or 2.
fn message() -> impl Strategy<Value = Event> {
    let number = prop::sample::select(vec![11_u8, 66, 64, 67, 1, 4]);
    (0_u8..2, number, 0_u8..128).prop_map(|(channel, number, value)| cc(channel, number, value))
}

proptest! {
    #![proptest_config(ProptestConfig {
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
            "tests/shared.proptest-regressions",
        ))),
        ..ProptestConfig::default()
    })]

    /// In a list with room for `short` fewer events than learn would leave in
    /// it, though never less room than what was sent, the plugin reads what it
    /// reads with room to spare, less the earliest copies that don't fit, and
    /// the list counts those as dropped.
    #[test]
    fn a_short_list_reads_as_a_roomy_one_less_its_earliest_copies(
        sent in prop::collection::vec(message(), 1..24),
        exclusive: bool,
        armed: bool,
        short in 0_usize..6,
    ) {
        let run = |room: usize| {
            let mut rig = Rig::new(1, 0.5, piano(exclusive));
            rig.learn.map(SUSTAIN, any_cc(11)).expect("legal");
            rig.learn.map(SOFT, any_cc(66)).expect("legal");
            rig.learn.map(rig.ids[0], any_cc(1)).expect("legal");
            rig.learn.set_shared(&profile());
            if armed {
                rig.learn.arm(rig.ids[0], Takes::CONTROLLER).expect("known");
            }
            read_in(&mut rig, &sent, room)
        };
        let (roomy, none) = run(sent.len() * 2);
        prop_assert_eq!(none, 0);
        // Each message is at a frame of its own, so a copy is an event at the
        // frame of the one before it.
        let copies: Vec<usize> = (1..roomy.len())
            .filter(|&at| roomy[at].offset == roomy[at - 1].offset)
            .collect();
        let room = roomy.len().saturating_sub(short).max(sent.len());
        let short = roomy.len().saturating_sub(room);
        let mut expected = roomy.clone();
        for &at in copies.iter().take(short).rev() {
            expected.remove(at);
        }
        let (read_back, dropped) = run(room);
        prop_assert_eq!(read_back, expected);
        prop_assert_eq!(dropped as usize, short);
    }
}
