//! Tests the feed with a ring and, for what reaches a block, with the reader:
//! SysEx on two groups at once, other messages meanwhile, a SysEx cut short,
//! what is past the room, a loss before the feed, and a close.

use hapto_ump::{EventList, SysExJoin};

use super::*;
use crate::inputs::InputsReader;
use crate::ring::{Consumer, ring};

fn at(millis: u64) -> Instant {
    Instant::from_nanos(millis * 1_000_000)
}

/// Returns a SysEx packet of `form` on `group` with six bytes of `tag`, or one
/// byte for an end.
fn part(group: u8, form: SysExForm, tag: u8) -> [u32; 4] {
    let count = if form == SysExForm::End { 1 } else { 6 };
    SysEx7::new(group, form, &[tag; 6][..count]).words()
}

/// Returns a MIDI 2.0 note-on of key 60 on `group`.
fn note(group: u32) -> [u32; 4] {
    [0x4090_3C00 | group << 24, 0xC800_0000, 0, 0]
}

/// MIDI clock on group 4.
const CLOCK: [u32; 4] = [0x13F8_0000, 0, 0, 0];

/// Returns a feed into a ring of `room` packets, and the ring's other end.
fn rig(room: usize) -> (UmpFeed, Consumer) {
    let (producer, consumer) = ring(room);
    (UmpFeed::new(producer), consumer)
}

/// Takes what the feed has put into the ring, each packet with its time in
/// milliseconds.
fn taken(ring: &mut Consumer) -> Vec<(u64, [u32; 4])> {
    std::iter::from_fn(|| ring.pop())
        .map(|entry| (entry.at.nanos() / 1_000_000, entry.words))
        .collect()
}

#[test]
fn a_sysex_on_each_of_two_groups_goes_into_the_ring_whole_at_its_end() {
    let (mut feed, mut ring) = rig(16);
    feed.push(at(1), part(0, SysExForm::Start, 1));
    feed.push(at(2), part(1, SysExForm::Start, 2));
    feed.push(at(3), part(0, SysExForm::Continue, 3));
    assert_eq!(taken(&mut ring), [], "neither has ended");
    feed.push(at(4), part(0, SysExForm::End, 4));
    feed.push(at(5), part(1, SysExForm::End, 5));
    assert_eq!(
        taken(&mut ring),
        [
            (4, part(0, SysExForm::Start, 1)),
            (4, part(0, SysExForm::Continue, 3)),
            (4, part(0, SysExForm::End, 4)),
            (5, part(1, SysExForm::Start, 2)),
            (5, part(1, SysExForm::End, 5)),
        ]
    );
}

#[test]
fn what_may_come_during_a_sysex_goes_into_the_ring_at_once() {
    let (mut feed, mut ring) = rig(16);
    // An endpoint discovery message has no group.
    let discovery = [0xF000_0101, 0x0000_001F, 0, 0];
    let other = part(2, SysExForm::Complete, 9);
    feed.push(at(1), part(3, SysExForm::Start, 1));
    for (time, words) in [(2, CLOCK), (3, note(5)), (4, other), (5, discovery)] {
        feed.push(at(time), words);
    }
    assert_eq!(
        taken(&mut ring),
        [(2, CLOCK), (3, note(5)), (4, other), (5, discovery)]
    );
    feed.push(at(6), part(3, SysExForm::End, 2));
    assert_eq!(
        taken(&mut ring),
        [
            (6, part(3, SysExForm::Start, 1)),
            (6, part(3, SysExForm::End, 2))
        ]
    );
}

#[test]
fn a_message_on_its_group_cuts_a_sysex_short_and_leaves_another_groups_waiting() {
    let (mut feed, mut ring) = rig(16);
    feed.push(at(1), part(0, SysExForm::Start, 1));
    feed.push(at(2), part(1, SysExForm::Start, 2));
    feed.push(at(3), note(0));
    assert_eq!(
        taken(&mut ring),
        [(3, part(0, SysExForm::Start, 1)), (3, note(0))]
    );
    // A new SysEx on its group cuts one short too, and so does a whole one.
    let whole = part(1, SysExForm::Complete, 4);
    feed.push(at(4), part(1, SysExForm::Start, 3));
    feed.push(at(5), whole);
    assert_eq!(
        taken(&mut ring),
        [
            (4, part(1, SysExForm::Start, 2)),
            (5, part(1, SysExForm::Start, 3)),
            (5, whole)
        ]
    );
}

#[test]
fn past_the_room_every_sysex_goes_into_the_ring_as_it_comes() {
    // A ring of 8 lets 4 packets of SysEx wait.
    let (mut feed, mut ring) = rig(8);
    feed.push(at(1), part(1, SysExForm::Start, 1));
    feed.push(at(2), part(0, SysExForm::Start, 2));
    feed.push(at(3), part(0, SysExForm::Continue, 3));
    feed.push(at(4), part(0, SysExForm::Continue, 4));
    assert_eq!(taken(&mut ring), []);
    feed.push(at(5), part(0, SysExForm::Continue, 5));
    feed.push(at(6), part(1, SysExForm::Continue, 6));
    feed.push(at(7), part(0, SysExForm::End, 7));
    assert_eq!(
        taken(&mut ring),
        [
            (5, part(1, SysExForm::Start, 1)),
            (5, part(0, SysExForm::Start, 2)),
            (5, part(0, SysExForm::Continue, 3)),
            (5, part(0, SysExForm::Continue, 4)),
            (5, part(0, SysExForm::Continue, 5)),
            (6, part(1, SysExForm::Continue, 6)),
            (7, part(0, SysExForm::End, 7)),
        ]
    );
    // The next one waits again, while the other group's goes on.
    feed.push(at(8), part(0, SysExForm::Start, 8));
    feed.push(at(9), part(1, SysExForm::End, 9));
    assert_eq!(taken(&mut ring), [(9, part(1, SysExForm::End, 9))]);
}

#[test]
fn what_the_ring_still_holds_counts_against_the_room() {
    // A ring of 8 lets 4 packets of SysEx wait, and the reader took nothing
    // of the three notes.
    let (mut feed, mut ring) = rig(8);
    for time in 1..4 {
        feed.push(at(time), note(2));
    }
    feed.push(at(4), part(0, SysExForm::Start, 1));
    assert_eq!(ring.len(), 3, "the start waits");
    feed.push(at(5), part(0, SysExForm::Continue, 2));
    assert_eq!(
        taken(&mut ring)[3..],
        [
            (5, part(0, SysExForm::Start, 1)),
            (5, part(0, SysExForm::Continue, 2))
        ]
    );
}

#[test]
fn a_sysex_waits_for_its_end_up_to_the_readers_own_room() {
    let (mut feed, ring) = rig(1024);
    feed.push(at(1), part(0, SysExForm::Start, 1));
    for _ in 1..852 {
        feed.push(at(1), part(0, SysExForm::Continue, 2));
    }
    assert_eq!(ring.len(), 0);
    feed.push(at(1), part(0, SysExForm::Continue, 3));
    assert_eq!(ring.len(), 853);
}

#[test]
fn a_cut_ends_each_sysex_under_way_and_drops_the_rest_of_it() {
    let (mut feed, mut ring) = rig(16);
    feed.push(at(1), part(3, SysExForm::Start, 1));
    feed.push(at(2), part(5, SysExForm::Start, 2));
    feed.cut(at(3));
    let end = |group| SysEx7::new(group, SysExForm::End, &[]).words();
    assert_eq!(
        taken(&mut ring),
        [
            (3, part(3, SysExForm::Start, 1)),
            (3, end(3)),
            (3, part(5, SysExForm::Start, 2)),
            (3, end(5))
        ]
    );
    // The rest is dropped, even after a note on its group, and the next
    // SysEx passes.
    feed.push(at(4), part(3, SysExForm::Continue, 3));
    feed.push(at(5), note(3));
    feed.push(at(6), part(3, SysExForm::End, 4));
    feed.push(at(7), part(3, SysExForm::Complete, 5));
    feed.push(at(8), part(5, SysExForm::Complete, 6));
    assert_eq!(
        taken(&mut ring),
        [
            (5, note(3)),
            (7, part(3, SysExForm::Complete, 5)),
            (8, part(5, SysExForm::Complete, 6))
        ]
    );
    // With nothing under way, a cut ends nothing.
    feed.cut(at(9));
    assert_eq!(taken(&mut ring), []);
}

#[test]
fn a_cut_ends_a_sysex_that_goes_into_the_ring_as_it_comes() {
    let (mut feed, mut ring) = rig(2);
    feed.push(at(1), part(0, SysExForm::Start, 1));
    feed.push(at(2), part(0, SysExForm::Continue, 2));
    assert_eq!(taken(&mut ring).len(), 2, "no room for a second packet");
    feed.cut(at(3));
    let end = SysEx7::new(0, SysExForm::End, &[]).words();
    assert_eq!(taken(&mut ring), [(3, end)]);
    // A note ends one too, so a cut after it has nothing to end.
    feed.push(at(4), part(0, SysExForm::Start, 3));
    feed.push(at(5), part(0, SysExForm::Continue, 4));
    feed.push(at(6), note(0));
    assert_eq!(taken(&mut ring).len(), 2, "the ring has room for two");
    feed.cut(at(7));
    assert_eq!(taken(&mut ring), []);
}

#[test]
fn a_close_leaves_what_came_of_each_sysex_with_no_end() {
    let (mut feed, mut ring) = rig(16);
    feed.push(at(1), part(0, SysExForm::Start, 1));
    feed.push(at(2), part(1, SysExForm::Start, 2));
    feed.push(at(3), part(0, SysExForm::Continue, 3));
    let _producer = feed.into_ring();
    let words: Vec<_> = taken(&mut ring)
        .into_iter()
        .map(|(_, words)| words)
        .collect();
    assert_eq!(
        words,
        [
            part(0, SysExForm::Start, 1),
            part(1, SysExForm::Start, 2),
            part(0, SysExForm::Continue, 3)
        ]
    );
}

/// Returns a join for each of the first two groups, because one join holds
/// one SysEx at a time.
fn joins() -> [SysExJoin; 2] {
    std::array::from_fn(|_| SysExJoin::with_room(8192))
}

/// Returns each SysEx that `joins` make whole of `events`, as its group and
/// its first byte.
fn wholes(joins: &mut [SysExJoin; 2], events: &EventList) -> Vec<(u8, u8)> {
    events
        .as_slice()
        .iter()
        .filter_map(|event| {
            let join = joins.get_mut(usize::from(event.group()))?;
            let whole = join.push(event).whole?;
            Some((whole.group, whole.data()[0]))
        })
        .collect()
}

#[test]
fn sysex_on_two_groups_at_once_reach_a_block_whole_at_the_frames_of_their_ends() {
    let (mut feed, ring) = rig(64);
    let mut reader = InputsReader::new(vec![ring]);
    let mut out = EventList::with_capacity(64);
    reader.read(at(0), 10, &mut out);
    // The issue's order: both begin, then the first ends, then the second.
    feed.push(at(1), part(0, SysExForm::Start, 1));
    feed.push(at(2), part(1, SysExForm::Start, 2));
    feed.push(at(3), note(2));
    feed.push(at(4), part(0, SysExForm::End, 1));
    feed.push(at(7), part(1, SysExForm::End, 2));
    reader.read(at(10), 10, &mut out);
    let frames: Vec<_> = out.as_slice().iter().map(|event| event.offset).collect();
    assert_eq!(frames, [3, 4, 4, 7, 7]);
    // Each comes in one run, so one join takes both.
    let mut join = SysExJoin::with_room(1024);
    let wholes: Vec<_> = out
        .as_slice()
        .iter()
        .filter_map(|event| join.push(event).whole.map(|whole| whole.group))
        .collect();
    assert_eq!(wholes, [0, 1]);
}

#[test]
fn a_loss_breaks_only_its_own_groups_sysex_and_never_leaves_one_with_a_hole() {
    // A ring of 4 lets 2 packets of SysEx wait, so group 1's goes into the
    // ring as it comes.
    let (mut feed, ring) = rig(4);
    let mut reader = InputsReader::new(vec![ring]);
    let mut joins = joins();
    let mut read = |now| {
        let mut out = EventList::with_capacity(64);
        reader.read(at(now), 10, &mut out);
        wholes(&mut joins, &out)
    };
    feed.push(at(1), part(0, SysExForm::Start, 1));
    for tag in 2..5 {
        feed.push(at(2), part(0, SysExForm::Continue, tag));
    }
    // The ring is full, so this one is lost.
    feed.push(at(3), part(0, SysExForm::Continue, 5));
    assert_eq!(read(10), []);
    // Another group's note and SysEx don't bring the broken one back.
    feed.push(at(11), note(1));
    feed.push(at(12), part(1, SysExForm::Start, 7));
    feed.push(at(13), part(1, SysExForm::End, 7));
    assert_eq!(read(20), [(1, 7)]);
    feed.push(at(21), part(0, SysExForm::Continue, 6));
    feed.push(at(22), part(0, SysExForm::End, 6));
    feed.push(at(23), part(0, SysExForm::Complete, 8));
    assert_eq!(read(30), [(0, 8)], "the broken one never comes whole");
}

#[test]
fn two_dumps_too_long_to_wait_together_lose_nothing_and_hold_up_no_clock() {
    for (counts, per_block) in [([683, 683], 2), ([683, 600], 1), ([850, 850], 8)] {
        let (mut feed, ring) = rig(1024);
        let mut reader = InputsReader::new(vec![ring]);
        let mut joins = joins();
        let mut whole = Vec::new();
        let mut packets = in_turn(counts).into_iter().peekable();
        feed.push(at(1), note(2));
        let (mut notes, mut time) = (0, 0);
        while packets.peek().is_some() {
            for words in packets.by_ref().take(per_block) {
                feed.push(at(time + 1), words);
            }
            feed.push(at(time + 2), CLOCK);
            time += 10;
            let mut out = EventList::with_capacity(2048);
            reader.read(at(time), 10, &mut out);
            let count = |words| {
                let events = out.as_slice().iter();
                events.filter(|event| event.words == words).count()
            };
            assert_eq!(count(CLOCK), 1, "{counts:?} at {time} ms");
            notes += count(note(2));
            // The held note's off would come here after a loss.
            let voices = out.as_slice().iter().filter_map(Event::channel_voice);
            assert_eq!(voices.count(), count(note(2)), "{counts:?}");
            whole.extend(wholes(&mut joins, &out));
        }
        assert_eq!(reader.dropped(), 0, "{counts:?}");
        assert_eq!(notes, 1);
        whole.sort_unstable();
        assert_eq!(whole, [(0, 1), (1, 2)], "{counts:?}");
    }
}

/// Returns a SysEx of `counts` packets on each of the first two groups, whose
/// packets come in turn, with the bytes 1 on the first group and 2 on the
/// second.
fn in_turn(counts: [usize; 2]) -> Vec<[u32; 4]> {
    let form = |index, count| match index {
        0 => SysExForm::Start,
        index if index + 1 == count => SysExForm::End,
        _ => SysExForm::Continue,
    };
    (0..counts[0].max(counts[1]))
        .flat_map(|index| [(0, 1, index, counts[0]), (1, 2, index, counts[1])])
        .filter(|&(_, _, index, count)| index < count)
        .map(|(group, tag, index, count)| part(group, form(index, count), tag))
        .collect()
}
