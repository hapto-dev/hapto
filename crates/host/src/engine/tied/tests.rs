//! Tests of the routing of tied registered controllers: the bins of MIDI 2.0's
//! bit scaling for a stepped parameter, the 32 bits as 0 to 1 for any other,
//! the messages that the route takes out of the block, the re-reads that it
//! asks the host for, a write that follows a Program Change, and the channels
//! that a profile's claim leaves.

use std::sync::Arc;

use hapto_ci::{Offer, ProfileId};
use hapto_params::{Kind, ParamDecl, ParamSet};
use hapto_ump::{ChannelMessage, ChannelVoice, Event, EventList};

use super::{RESCAN_TICKS, Route, Tied};
use crate::controllers::listed_steps;

const PIANO: ProfileId = ProfileId::standard(0x20, 0x00, 0x01, 0x01);

/// The Piano Profile's lid positions, in the order of their ranges of the 32
/// bits.
const LID: &[&str] = &[
    "Closed",
    "Short Stick",
    "Half Stick",
    "Full Stick",
    "Lid Off",
];

/// The Piano Profile's lid (0x41 0x07), resting at Full Stick as the profile
/// says, its sordino (0x41 0x20), a level, and a count of 0 to 10.
fn set() -> Arc<ParamSet> {
    ParamSet::from_decls([
        ParamDecl::new("lid", "Lid", Kind::Choice(LID), 3.0),
        ParamDecl::new("sordino", "Sordino", Kind::Bool, 0.0),
        ParamDecl::new("level", "Level", Kind::continuous(0.0, 1.0, 0.0, None), 0.5),
        ParamDecl::new(
            "count",
            "Count",
            Kind::continuous(0.0, 10.0, 1.0, None),
            0.0,
        ),
    ])
    .expect("valid declarations")
}

/// Returns a route of registered controller `index` of `bank` to the
/// parameter `key` of `set`, on every channel.
fn route(set: &ParamSet, bank: u8, index: u8, key: &str) -> Route {
    let id = set.id(key).expect("declared");
    Route::new(bank, index, id, set.decl(id).kind)
}

/// Returns `message` on `channel` of `group`.
fn on(group: u8, channel: u8, message: ChannelMessage) -> Event {
    let voice = ChannelVoice {
        group,
        channel,
        message,
    };
    Event::new(0, voice.words())
}

/// Returns registered controller `index` of `bank` at `value` on `channel`
/// of `group`.
fn registered(group: u8, channel: u8, bank: u8, index: u8, value: u32) -> Event {
    on(
        group,
        channel,
        ChannelMessage::RegisteredController { bank, index, value },
    )
}

/// Returns a Program Change of program 1 on channel 1 of group 0.
fn program_change() -> Event {
    on(
        0,
        0,
        ChannelMessage::ProgramChange {
            program: 0,
            bank: None,
        },
    )
}

/// Returns `events` as a block's list.
fn block(events: &[Event]) -> EventList {
    let mut list = EventList::with_capacity(events.len());
    for &event in events {
        list.push(event);
    }
    list
}

/// The lid at 0x41 0x07 and the level at 0 0x01.
fn lid_and_level(set: &ParamSet) -> Tied {
    Tied::with(Box::new([
        route(set, 0x41, 7, "lid"),
        route(set, 0, 1, "level"),
    ]))
}

#[test]
fn a_stepped_parameter_takes_a_share_of_the_32_bits_for_each_step() {
    let set = set();
    let lid = route(&set, 0x41, 7, "lid");
    assert_eq!(lid.steps, Some(5));
    // TRUNC(value * 5 / 2^32), at the edges of the profile's ranges.
    for (bits, position) in [
        (0, 0.0),
        (0x3333_3333, 0.0),
        (0x3333_3334, 1.0),
        (0x6666_6666, 1.0),
        (0x6666_6667, 2.0),
        (0x9999_9999, 2.0),
        (0x9999_999A, 3.0),
        (0xCCCC_CCCC, 3.0),
        (0xCCCC_CCCD, 4.0),
        (u32::MAX, 4.0),
    ] {
        assert_eq!(lid.value(bits), position, "{bits:#x}");
    }
    // Each label's own value, which CtrlMapList lists, selects it, and Full
    // Stick's is the profile's default.
    for step in 0..5 {
        let bits = hapto_ci::step_value(step, 5).expect("a step");
        assert_eq!(lid.value(bits), step as f32);
    }
    assert_eq!(hapto_ci::step_value(3, 5), Some(0xB333_3333));
    let sordino = route(&set, 0x41, 0x20, "sordino");
    assert_eq!(
        (sordino.value(0x7FFF_FFFF), sordino.value(0x8000_0000)),
        (0.0, 1.0)
    );
    let count = route(&set, 0, 5, "count");
    assert_eq!(count.steps, Some(11));
    assert_eq!(count.value(0), 0.0);
    assert_eq!(count.value(u32::MAX / 2), 5.0);
    assert_eq!(count.value(u32::MAX), 10.0);
}

#[test]
fn any_other_parameter_takes_the_32_bits_as_its_0_to_1() {
    let set = set();
    let level = route(&set, 0, 1, "level");
    assert_eq!(level.steps, None);
    assert_eq!(level.value(0), 0.0);
    assert!((level.value(0x8000_0000) - 0.5).abs() < 1e-6);
    assert_eq!(level.value(u32::MAX), 1.0);
}

#[test]
fn a_tied_controller_moves_its_parameter_and_leaves_the_block() {
    let set = set();
    let tied = lid_and_level(&set);
    let lid = set.id("lid").expect("declared");
    let level = set.id("level").expect("declared");
    let mut drain = set.take_host_event_drain().expect("the first drain");
    let relative = on(
        0,
        0,
        ChannelMessage::RelativeRegisteredController {
            bank: 0x41,
            index: 7,
            change: 5,
        },
    );
    // Two messages to the lid end at the last. Another index of its bank and
    // a relative controller stay in the block and move nothing.
    let mut events = block(&[
        registered(0, 0, 0x41, 7, 0),
        registered(0, 0, 0x41, 7, u32::MAX),
        registered(0, 0, 0x41, 8, 0),
        relative,
        registered(0, 3, 0, 1, 0x4000_0000),
    ]);
    tied.apply(&mut events, &set.audio());
    assert_eq!(set.value(lid), 4.0);
    assert!((set.value(level) - 0.25).abs() < 1e-6);
    assert_eq!(events.as_slice(), [registered(0, 0, 0x41, 8, 0), relative]);
    // The write asks for no re-read, because the tick asks for it, and the
    // host hears of no gesture to record.
    assert!(!set.take_rescan());
    drain.drain(|event| panic!("no gesture: {event:?}"));
    // A plugin that ties nothing leaves the block as it is.
    let mut events = block(&[registered(0, 0, 0x41, 7, 0)]);
    Tied::default().apply(&mut events, &set.audio());
    assert_eq!(events.as_slice().len(), 1);
    assert_eq!(set.value(lid), 4.0);
}

#[test]
fn the_host_re_reads_at_once_then_every_few_ticks_while_they_move_and_once_at_rest() {
    let set = set();
    let tied = lid_and_level(&set);
    let audio = set.audio();
    // Nothing moved: nothing to tell.
    assert!(!tied.rescan_due());
    // A sweep through 25 ticks, a block a tick.
    let mut value = 0_u32;
    let mut told = Vec::new();
    for tick in 0..25 {
        value = value.wrapping_add(0x0100_0000);
        tied.apply(&mut block(&[registered(0, 0, 0, 1, value)]), &audio);
        if tied.rescan_due() {
            told.push(tick);
        }
    }
    let every = usize::try_from(RESCAN_TICKS).expect("a few");
    assert_eq!(told, [0, every, 2 * every]);
    // It rests: told once more, and then nothing.
    assert!(tied.rescan_due());
    assert!(!tied.rescan_due());
    // A message at the value that the parameter holds moves nothing to tell.
    tied.apply(&mut block(&[registered(0, 0, 0, 1, value)]), &audio);
    assert!(!tied.rescan_due());
    // A move soon after the last re-read waits for the tick after it rests.
    tied.apply(&mut block(&[registered(0, 0, 0, 1, 0)]), &audio);
    assert!(!tied.rescan_due());
    assert!(tied.rescan_due());
    // A move long after it is told at once.
    for _ in 0..RESCAN_TICKS {
        assert!(!tied.rescan_due());
    }
    tied.apply(&mut block(&[registered(0, 0, 0, 1, u32::MAX)]), &audio);
    assert!(tied.rescan_due());
}

/// Loads `value` into the parameter `key`, as a preset does, after `tied`
/// has looked for newer writes, and has it write again what follows the last
/// Program Change.
fn load(set: &Arc<ParamSet>, tied: &Tied, key: &str, value: f32) {
    let id = set.id(key).expect("declared");
    tied.forget_replaced(set);
    set.program().load().restore(id, value);
    tied.after_program(&set.audio(), tied.program_changes());
}

#[test]
fn a_tied_controller_after_a_program_change_is_written_again_after_the_load() {
    let set = set();
    let tied = lid_and_level(&set);
    let audio = set.audio();
    let level = set.id("level").expect("declared");
    // The lid before a Program Change, and the level after it.
    let mut events = block(&[
        registered(0, 0, 0x41, 7, 0),
        program_change(),
        registered(0, 0, 0, 1, u32::MAX),
    ]);
    tied.apply(&mut events, &audio);
    assert_eq!(
        events.as_slice(),
        [program_change()],
        "the Program Change stays"
    );
    assert!(tied.rescan_due(), "told of the block's moves");
    load(&set, &tied, "level", 0.5);
    assert_eq!(
        set.value(level),
        1.0,
        "the level followed the Program Change"
    );
    // The write after the load is owed to the host, told once it rests.
    assert_eq!((tied.rescan_due(), tied.rescan_due()), (false, true));
    load(&set, &tied, "lid", 3.0);
    let lid = set.id("lid").expect("declared");
    assert_eq!(set.value(lid), 3.0, "the lid came before it");
    // A preset that no Program Change of the host's asked for.
    set.program().load().restore(level, 0.5);
    tied.after_program(&audio, 0);
    assert_eq!(set.value(level), 0.5);
    // A message before a Program Change in a later block counts for nothing.
    tied.apply(&mut block(&[registered(0, 0, 0, 1, 0)]), &audio);
    tied.apply(&mut block(&[program_change()]), &audio);
    load(&set, &tied, "level", 0.5);
    assert_eq!(set.value(level), 0.5);
    // A Program Change in one block and the message in the next, both before
    // the tick: the message counts.
    tied.apply(&mut block(&[program_change()]), &audio);
    tied.apply(&mut block(&[registered(0, 0, 0, 1, 0)]), &audio);
    load(&set, &tied, "level", 0.5);
    assert_eq!(set.value(level), 0.0);
    // A second Program Change before the tick forgets what followed the
    // first.
    let mut events = block(&[program_change(), registered(0, 0, 0, 1, u32::MAX)]);
    tied.apply(&mut events, &audio);
    tied.apply(&mut block(&[program_change()]), &audio);
    load(&set, &tied, "level", 0.5);
    assert_eq!(set.value(level), 0.5);
}

#[test]
fn a_write_that_is_newer_than_the_tied_controller_stands() {
    let set = set();
    let tied = lid_and_level(&set);
    let audio = set.audio();
    let level = set.id("level").expect("declared");
    let play = || {
        let mut events = block(&[program_change(), registered(0, 0, 0, 1, u32::MAX)]);
        tied.apply(&mut events, &audio);
    };
    // Between the block and the load.
    play();
    audio.host_write(level, 0.25);
    load(&set, &tied, "level", 0.5);
    assert_eq!(set.value(level), 0.5, "the preset's, not the controller's");
    // The same value from the host is as good as the controller's.
    play();
    audio.host_write(level, 1.0);
    load(&set, &tied, "level", 0.5);
    assert_eq!(set.value(level), 1.0);
    // Between the load and the write.
    play();
    tied.forget_replaced(&set);
    set.program().load().restore(level, 0.5);
    audio.host_write(level, 0.25);
    tied.after_program(&audio, tied.program_changes());
    assert_eq!(set.value(level), 0.25, "the host's");
}

#[test]
fn a_claimed_controller_moves_its_parameter_where_its_profile_s_offers_are_on() {
    let set = set();
    // Bank 0x41 is the Piano Profile's, and bank 0 no profile's.
    let tied = lid_and_level(&set);
    let lid = set.id("lid").expect("declared");
    let level = set.id("level").expect("declared");
    let moves = |group: u8, channel: u8| {
        let audio = set.audio();
        audio.host_write(lid, 0.0);
        audio.host_write(level, 0.0);
        let mut events = block(&[
            registered(group, channel, 0x41, 7, u32::MAX),
            registered(group, channel, 0, 1, u32::MAX),
        ]);
        tied.apply(&mut events, &audio);
        (set.value(lid) == 4.0, set.value(level) == 1.0)
    };
    // No offer of the profile: every channel of every group.
    tied.follow(&[]);
    assert_eq!(moves(5, 9), (true, true));
    // Two offers in group 1, at channels 3 and 6: the lid there alone, and
    // the level anywhere.
    tied.follow(&[
        Offer::channel(PIANO, 1, 2, true),
        Offer::channel(PIANO, 1, 5, true),
    ]);
    assert_eq!(moves(1, 2), (true, true));
    assert_eq!(moves(1, 5), (true, true));
    assert_eq!(moves(1, 3), (false, true));
    assert_eq!(moves(0, 2), (false, true));
    // A group's offer covers its channels, and the function block's every
    // group.
    tied.follow(&[Offer::group(PIANO, 2, true)]);
    assert_eq!(moves(2, 15), (true, true));
    assert_eq!(moves(3, 0), (false, true));
    tied.follow(&[Offer::function_block(PIANO, true)]);
    assert_eq!(moves(7, 7), (true, true));
    // Offered but off: nowhere.
    tied.follow(&[Offer::channel(PIANO, 0, 0, false)]);
    assert_eq!(moves(0, 0), (false, true));
}

#[test]
fn a_skewed_or_uneven_range_or_one_of_too_many_steps_has_no_steps() {
    let few_skewed = Kind::continuous(0.0, 4.0, 1.0, Some(1.0));
    let skewed = Kind::continuous(20.0, 20_000.0, 1.0, Some(1_000.0));
    let uneven = Kind::continuous(0.0, 10.0, 3.0, None);
    let by_four = Kind::continuous(0.0, 10.0, 4.0, None);
    let many = Kind::continuous(0.0, 4_096.0, 1.0, None);
    let most = Kind::continuous(0.0, 4_095.0, 1.0, None);
    assert_eq!(listed_steps(&few_skewed), None);
    assert_eq!(listed_steps(&skewed), None);
    assert_eq!(listed_steps(&uneven), None);
    assert_eq!(listed_steps(&by_four), None);
    assert_eq!(listed_steps(&many), None);
    assert_eq!(listed_steps(&most), Some(4_096));
    assert_eq!(listed_steps(&Kind::continuous(0.0, 1.0, 0.0, None)), None);
    assert_eq!(listed_steps(&Kind::Choice(&["Only"])), None);
}

#[test]
#[cfg_attr(miri, ignore = "it checks arithmetic, which is safe code")]
fn a_midi_1_0_sender_reaches_every_step_up_to_the_most() {
    // A sender that puts each step in the middle of its share of 14 bits,
    // as MIDI 2.0's bit scaling sends a stepped value, which the block
    // scales up by Min-Center-Max for an RPN past index 31.
    let lands = |steps: u32| {
        (0..steps).all(|step| {
            let fourteen = (16_384 * step).div_ceil(steps) + 16_384 / (2 * steps);
            let value = u16::try_from(fourteen).expect("14 bits");
            let bits = hapto_ump::scale::up_14_to_32(value);
            (u64::from(bits) * u64::from(steps)) >> 32 == u64::from(step)
        })
    };
    let most = crate::controllers::MOST_STEPS;
    for steps in [3, 5, 11, 64, 100, 128, 1_000, 2_048, 4_093, most] {
        assert!(lands(steps), "{steps} steps");
    }
    // Past 5,497 some step lands one high.
    assert!(!lands(5_498));
}
