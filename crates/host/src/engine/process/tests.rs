use std::num::NonZeroUsize;
use std::sync::Arc;

use hapto_learn::{Config, Control, Learn, Learned, Mapping, Source, Takes};
use hapto_midi::controller::{MOD_WHEEL, VOLUME};
use hapto_midi::{Channel, Group, Key, Message, NoteOn};
use hapto_params::{Kind, ParamDecl, ParamId, ParamSet};
use hapto_ump::{
    Attribute, ChannelMessage, ChannelVoice, EventList, Midi1Message, Midi1Voice, Origin, Upgrade,
};

use super::super::tied::Tied;
use super::{Active, HostBlock, Rank, Role, ends_a_sound, fill, keep, pieces, whole_within};
use crate::layout::{AnyLayout, Width};
use crate::midi_sender::{MidiInbox, MidiSender, ROOM};
use crate::{Block, Event, Processor, Status, TimeSignature, Transport};

/// What one piece handed the processor: its frames, each event's offset and
/// tag, and the drops its list reported.
#[derive(Debug, PartialEq)]
struct Piece {
    frames: usize,
    events: Vec<(u32, u32)>,
    dropped: u64,
}

/// Records each piece, and sends every event it gets back at the same
/// frame of its piece.
#[derive(Debug, Default)]
struct Echo {
    pieces: Vec<Piece>,
}

impl Processor for Echo {
    type Layout = AnyLayout;

    fn process(&mut self, mut block: Block<'_, AnyLayout>) -> Status {
        let events = block.midi.packets().map(|event| tagged(&event)).collect();
        self.pieces.push(Piece {
            frames: block.audio.frames(),
            events,
            dropped: block.midi.dropped().messages,
        });
        block.midi_out.extend(block.midi.packets());
        Status::Continue
    }
}

/// Runs [`pieces`] for a plugin that ties no registered controller.
///
/// # Safety
///
/// As [`pieces`].
unsafe fn untied<R: Processor>(
    audio: &mut Active<R>,
    inbox: &MidiInbox,
    frames: usize,
    inputs: &[*mut f32],
    outputs: &[*mut f32],
) -> Status {
    let set = ParamSet::from_decls([]).expect("no declarations");
    let route = (&Tied::default(), &set.audio());
    let block = HostBlock {
        frames,
        inputs,
        outputs,
        transport: Transport::default(),
    };
    // SAFETY: the caller's contract.
    unsafe { pieces(audio, inbox, route, block) }
}

/// A note-on at `offset` whose velocity is `tag`, so a test can follow it.
fn note(offset: u32, tag: u32) -> Event {
    Event::new(offset, [0x2090_3C00 | tag, 0, 0, 0])
}

fn tagged(event: &Event) -> (u32, u32) {
    (event.offset, event.words[0] & 0x7F)
}

/// The rank of a queue's first point at its frame, for a controller of
/// `role`.
fn queued(role: Role) -> Rank {
    Rank::Queued { place: 0, role }
}

/// Room for 6 events in and 5 out, in pieces of up to 64 frames.
fn audio() -> Active<Echo> {
    let max_frames = NonZeroUsize::new(64).expect("not 0");
    let echo = Box::new(Echo::default());
    Active::around(echo, Width::new(0, 0), max_frames, 6, 5, 16)
}

#[test]
fn each_piece_gets_its_own_events_and_what_it_sends_lands_at_the_block_s_frames() {
    let mut audio = audio();
    // In delivery order. One is past the block's end, and the last has no
    // room in the block's list.
    for (offset, tag) in [
        (10, 1),
        (63, 2),
        (64, 3),
        (100, 4),
        (149, 5),
        (400, 6),
        (20, 7),
    ] {
        audio.events.push(note(offset, tag));
    }
    // SAFETY: a layout of no channels, so no buffer is read or written.
    let status = unsafe { untied(&mut audio, &MidiInbox::default(), 150, &[], &[]) };
    assert_eq!(status, Status::Continue);

    let piece = |frames, events: &[(u32, u32)], dropped| Piece {
        frames,
        events: events.to_vec(),
        dropped,
    };
    assert_eq!(
        audio.processor.pieces,
        [
            piece(64, &[(10, 1), (63, 2)], 1),
            piece(64, &[(0, 3), (36, 4)], 0),
            // The event past the end lands at the block's last frame.
            piece(22, &[(21, 5), (21, 6)], 0),
        ],
        "each piece its own events, from its own start; the first reports \
         the block's drops"
    );
    let sent: Vec<_> = audio.out_events.as_slice().iter().map(tagged).collect();
    assert_eq!(sent, [(10, 1), (63, 2), (64, 3), (100, 4), (149, 5)]);
    assert_eq!(audio.out_events.dropped(), 1, "the sixth had no room");
}

/// Records the host's song at each piece.
#[derive(Debug, Default)]
struct Follows(Vec<Transport>);

impl Processor for Follows {
    type Layout = AnyLayout;

    fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
        self.0.push(block.transport);
        Status::Continue
    }
}

/// Returns the host's song at each piece of a block of 150 frames, in pieces
/// of up to 64, when it's `transport` at the block's first frame.
fn followed(transport: Transport) -> Vec<Transport> {
    let max_frames = NonZeroUsize::new(64).expect("not 0");
    let follows = Box::new(Follows::default());
    let mut audio = Active::around(follows, Width::new(0, 0), max_frames, 6, 5, 16);
    audio.sample_rate = 6_400.0;
    let set = ParamSet::from_decls([]).expect("no declarations");
    let route = (&Tied::default(), &set.audio());
    let block = HostBlock {
        frames: 150,
        inputs: &[],
        outputs: &[],
        transport,
    };
    // SAFETY: a layout of no channels, so no buffer is read or written.
    unsafe { pieces(&mut audio, &MidiInbox::default(), route, block) };
    audio.processor.0
}

#[test]
fn each_piece_gets_the_host_s_song_at_its_own_start() {
    // At 6,400 Hz and 150 beats per minute, 64 frames are a fortieth of a
    // beat, and the third bar starts in the first piece.
    let song = Transport {
        playing: Some(true),
        recording: Some(false),
        looping: Some(false),
        tempo: Some(150.0),
        time_signature: Some(TimeSignature {
            numerator: 4,
            denominator: 4,
        }),
        position_beats: Some(7.99),
        position_samples: Some(-100),
        bar_start: Some(4.0),
        loop_points: None,
    };
    let places = |heard: &[Transport]| -> Vec<_> {
        heard
            .iter()
            .map(|at| {
                let beats = at.position_beats.map(|beats| (beats * 1e6).round() / 1e6);
                (at.position_samples, beats, at.bar_start)
            })
            .collect()
    };
    let heard = followed(song);
    assert_eq!(heard[0], song, "the block's own start");
    assert_eq!(
        places(&heard),
        [
            (Some(-100), Some(7.99), Some(4.0)),
            (Some(-36), Some(8.015), Some(8.0)),
            (Some(28), Some(8.04), Some(8.0)),
        ]
    );
    assert!(heard.iter().all(|at| at.tempo == Some(150.0)));

    let stopped = Transport {
        playing: Some(false),
        ..song
    };
    assert_eq!(followed(stopped), [stopped; 3], "it stands still");
}

#[test]
fn a_processor_never_reads_a_tempo_that_no_song_has() {
    let broken = Transport {
        playing: Some(true),
        tempo: Some(0.0),
        position_beats: Some(f64::NAN),
        ..Transport::default()
    };
    let expected = Transport {
        playing: Some(true),
        ..Transport::default()
    };
    assert_eq!(followed(broken), [expected; 3]);
}

#[test]
fn a_block_of_one_piece_hands_its_events_on_and_the_next_starts_clean() {
    let mut audio = audio();
    audio.events.push(note(5, 1));
    audio.events.push(note(80, 2));
    // SAFETY: as above.
    unsafe { untied(&mut audio, &MidiInbox::default(), 32, &[], &[]) };
    audio.events.clear();
    // SAFETY: as above.
    unsafe { untied(&mut audio, &MidiInbox::default(), 16, &[], &[]) };

    assert_eq!(
        audio.processor.pieces,
        [
            Piece {
                frames: 32,
                events: vec![(5, 1), (31, 2)],
                dropped: 0,
            },
            Piece {
                frames: 16,
                events: Vec::new(),
                dropped: 0,
            },
        ]
    );
    assert!(
        audio.out_events.as_slice().is_empty(),
        "the last block sent none"
    );
}

/// Records, for each piece, the gain it read and the controllers it was
/// handed.
#[derive(Debug)]
struct Reads {
    set: Arc<ParamSet>,
    gain: ParamId,
    pieces: Vec<(f32, usize)>,
}

impl Processor for Reads {
    type Layout = AnyLayout;

    fn process(&mut self, block: Block<'_, AnyLayout>) -> Status {
        let events = block.midi.packets().len();
        self.pieces.push((self.set.value(self.gain), events));
        Status::Continue
    }
}

/// A gain from 0 to 1 that starts at 0, learn over it, and block state whose
/// processor reads the gain, with learn's audio side in it, in pieces of up
/// to 64 frames.
fn learning() -> (Learn, Active<Reads>, ParamId) {
    learning_with(Config::default())
}

/// [`learning`] with a learn of `config`.
fn learning_with(config: Config) -> (Learn, Active<Reads>, ParamId) {
    let decl = ParamDecl::new("gain", "Gain", Kind::continuous(0.0, 1.0, 0.0, None), 0.0);
    let set = ParamSet::from_decls([decl]).expect("valid");
    let gain = set.id("gain").expect("declared");
    let (learn, learn_audio) = Learn::new(&set, config);
    let reads = Reads {
        set,
        gain,
        pieces: Vec::new(),
    };
    let max_frames = NonZeroUsize::new(64).expect("not 0");
    let mut audio = Active::around(Box::new(reads), Width::new(0, 0), max_frames, 4, 0, 16);
    audio.learn = Some(learn_audio);
    (learn, audio, gain)
}

/// Returns a MIDI 1.0 control change on group 0, channel 0, at `offset`,
/// upgraded to the MIDI 2.0 that learn reads.
pub(in crate::engine) fn upgraded_cc(offset: u32, controller: u8, value: u8) -> Event {
    let message = Midi1Message::ControlChange { controller, value };
    let sent = Midi1Voice {
        group: 0,
        channel: 0,
        message,
    }
    .event(offset);
    let mut upgraded = EventList::with_capacity(1);
    Upgrade::new().block(&[sent], &mut upgraded);
    *upgraded
        .as_slice()
        .first()
        .expect("one controller upgrades to one")
}

#[test]
fn a_learned_controller_is_written_before_the_processor_reads_in_its_own_block() {
    let (mut learn, mut audio, gain) = learning();
    learn
        .map(gain, Mapping::new(Source::any(Control::Cc(7))))
        .expect("mapped");
    audio.events.push(upgraded_cc(10, 7, 127));
    // SAFETY: a layout of no channels, so no buffer is read or written.
    unsafe { untied(&mut audio, &MidiInbox::default(), 32, &[], &[]) };

    assert_eq!(
        audio.processor.pieces,
        [(1.0, 1)],
        "the controller's value, and the controller itself"
    );
}

/// [`learning`] with an exclusive learn.
fn learning_exclusively() -> (Learn, Active<Reads>, ParamId) {
    let mut config = Config::default();
    config.exclusive = true;
    learning_with(config)
}

#[test]
fn an_exclusive_learn_s_controller_moves_its_parameter_and_never_reaches_the_processor() {
    let (mut learn, mut audio, gain) = learning_exclusively();
    learn
        .map(gain, Mapping::new(Source::any(Control::Cc(7))))
        .expect("mapped");
    audio.events.push(upgraded_cc(10, 7, 127));
    // SAFETY: as above.
    unsafe { untied(&mut audio, &MidiInbox::default(), 32, &[], &[]) };
    assert_eq!(
        audio.processor.pieces,
        [(1.0, 0)],
        "the block's one message"
    );
    let dropped = audio.midi.midi().dropped();
    assert_eq!(dropped.messages, 0, "learn's messages aren't dropped ones");

    // Another controller in the same block still arrives, and so does the
    // learned one once it's unmapped.
    learn.unmap(gain).expect("mapped");
    audio.events.clear();
    audio.events.push(upgraded_cc(10, 7, 0));
    audio.events.push(upgraded_cc(11, 8, 0));
    audio.processor.pieces.clear();
    // SAFETY: as above.
    unsafe { untied(&mut audio, &MidiInbox::default(), 32, &[], &[]) };
    assert_eq!(audio.processor.pieces, [(1.0, 2)]);
}

#[test]
fn a_note_whose_note_on_an_exclusive_learn_removed_still_gets_its_note_off() {
    let (mut learn, mut audio, gain) = learning_exclusively();
    learn
        .map(gain, Mapping::new(Source::any(Control::Note(60))))
        .expect("mapped");
    // A host that names its notes, as VST3 does, and one that doesn't.
    for origin in [Origin::Note { id: 7 }, Origin::Midi2] {
        for (status, offset) in [(0x9, 0), (0x8, 8)] {
            let words = [0x4000_3C00 | status << 20, 0xFFFF_0000, 0, 0];
            audio.events.push(Event {
                origin,
                ..Event::new(offset, words)
            });
        }
        // SAFETY: as above.
        unsafe { untied(&mut audio, &MidiInbox::default(), 32, &[], &[]) };
        // The note-off arrives alone, in case the plugin held the key before
        // it was mapped.
        let read: Vec<_> = audio.midi.midi().iter().collect();
        assert!(
            matches!(read[..], [(8, Message::NoteOff(off))] if off.key == Key::C4),
            "{read:?}"
        );
        audio.events.clear();
    }
    assert_eq!(audio.processor.pieces, [(1.0, 1), (1.0, 1)]);
}

#[test]
fn a_controller_in_a_later_piece_is_read_by_every_piece_of_its_block() {
    let (mut learn, mut audio, gain) = learning();
    learn
        .map(gain, Mapping::new(Source::any(Control::Cc(7))))
        .expect("mapped");
    audio.events.push(upgraded_cc(100, 7, 127));
    // SAFETY: as above.
    unsafe { untied(&mut audio, &MidiInbox::default(), 150, &[], &[]) };

    assert_eq!(
        audio.processor.pieces,
        [(1.0, 0), (1.0, 1), (1.0, 0)],
        "learn ran once over the whole block before the first piece, as the \
         host's automation lands, and the controller still reaches its piece"
    );
}

#[test]
fn a_controller_a_block_brings_while_a_target_is_armed_is_learned_at_the_next_poll() {
    let (mut learn, mut audio, gain) = learning();
    learn.arm(gain, Takes::CONTROLLER).expect("a target");
    audio.events.push(upgraded_cc(0, 74, 64));
    // SAFETY: as above.
    unsafe { untied(&mut audio, &MidiInbox::default(), 16, &[], &[]) };

    assert!(
        matches!(learn.poll(), Some(Learned::Mapped { .. })),
        "the block staged it, the poll commits it"
    );
    assert_eq!(
        learn.mapping(gain).map(|mapping| mapping.source.control),
        Some(Control::Cc(74))
    );
}

/// Returns an inbox and a sender into it.
fn inbox() -> (Arc<MidiInbox>, MidiSender) {
    let inbox = Arc::default();
    let sender = MidiSender::new(&inbox, 1);
    (inbox, sender)
}

#[test]
fn what_the_plugin_sends_is_in_the_first_piece_ahead_of_the_block_s_own_events() {
    let mut audio = audio();
    let (inbox, sender) = inbox();
    for velocity in [0.25, 0.5] {
        sender.send(NoteOn::new(Key::C4, velocity));
    }
    for (offset, tag) in [(0, 1), (10, 2), (70, 3)] {
        audio.events.push(note(offset, tag));
    }
    // SAFETY: a layout of no channels, so no buffer is read or written.
    unsafe { untied(&mut audio, &inbox, 100, &[], &[]) };

    let events = audio.events.as_slice();
    let origins: Vec<Origin> = events.iter().map(|event| event.origin).collect();
    let (plugin, host) = (Origin::Plugin, Origin::Midi2);
    assert_eq!(origins, [plugin, plugin, host, host, host]);
    // The sent notes are MIDI 2.0's, with the velocity in the second word.
    let velocities = events.iter().map(|event| event.words[1] >> 24);
    assert_eq!(velocities.collect::<Vec<u32>>(), [0x40, 0x80, 0, 0, 0]);
    let pieces = audio.processor.pieces.iter().map(|piece| &piece.events[..]);
    let pieces: Vec<&[(u32, u32)]> = pieces.collect();
    assert_eq!(pieces, [&[(0, 0), (0, 0), (0, 1), (10, 2)][..], &[(6, 3)]]);
}

#[test]
fn learn_reads_nothing_that_the_plugin_sends() {
    let (mut learn, mut audio, gain) = learning();
    let (inbox, sender) = inbox();
    let (group, channel) = (Group::FIRST, Channel::FIRST);
    learn
        .map(gain, Mapping::new(Source::any(Control::Cc(7))))
        .expect("mapped");
    sender.send(VOLUME.message(group, channel, 1.0));
    // SAFETY: as above.
    unsafe { untied(&mut audio, &inbox, 16, &[], &[]) };
    assert_eq!(
        audio.processor.pieces,
        [(0.0, 1)],
        "the controller, which didn't move the gain"
    );

    audio.events.clear();
    learn
        .arm(gain, Takes::CONTROLLER | Takes::NOTE)
        .expect("a target");
    sender.send(MOD_WHEEL.message(group, channel, 0.5));
    sender.send(NoteOn::new(Key::C4, 1.0));
    // SAFETY: as above.
    unsafe { untied(&mut audio, &inbox, 16, &[], &[]) };
    assert_eq!(audio.processor.pieces.last(), Some(&(0.0, 2)));
    assert!(learn.poll().is_none(), "neither was learned");
}

#[test]
fn sent_messages_that_find_no_room_are_in_the_block_s_drops() {
    let mut audio = audio();
    let (inbox, sender) = inbox();
    // The inbox has room for all but two, and the block for six packets.
    for _ in 0..ROOM + 2 {
        sender.send(NoteOn::new(Key::C4, 1.0));
    }
    sender.send(Message::SysEx {
        group: Group::FIRST,
        data: &[1],
    });
    audio.events.push(note(5, 1));
    // SAFETY: as above.
    unsafe { untied(&mut audio, &inbox, 16, &[], &[]) };
    let midi = audio.midi.midi();
    let dropped = midi.dropped();
    assert_eq!(midi.packets().len(), 6, "five sent, and the host's own");
    let sent = ROOM as u64 + 2;
    assert_eq!(dropped.messages + 5, sent, "all but the five");
    assert_eq!(dropped.sysex, 1);
}

/// A MIDI 1.0 control change at `offset`, as a host sends it.
fn sent(offset: u32, controller: u8, value: u8) -> Event {
    let message = Midi1Message::ControlChange { controller, value };
    Midi1Voice {
        group: 0,
        channel: 0,
        message,
    }
    .event(offset)
}

#[test]
fn midi_1_an_exporter_hands_over_reaches_the_block_as_midi_2_and_midi_2_as_sent() {
    let mut audio = audio();
    let midi2 = Event::new(9, [0x40B0_0700, 1, 0, 0]);
    fill(&mut audio, |into| {
        into.push(sent(3, 7, 127));
        into.push(midi2);
    });
    let events = audio.events.as_slice();
    assert_eq!(events.len(), 2);
    assert_eq!((events[0].offset, events[0].origin), (3, Origin::Midi1));
    let message = events[0].channel_voice().map(|voice| voice.message);
    let full = ChannelMessage::ControlChange {
        controller: 7,
        value: u32::MAX,
    };
    assert_eq!(message, Some(full));
    assert_eq!(events[1], midi2);
}

#[test]
fn a_high_byte_sent_alone_reaches_its_block_at_its_own_frame_and_the_next_starts_clean() {
    let mut audio = audio();
    fill(&mut audio, |into| {
        into.push(sent(0, 99, 2));
        into.push(sent(0, 98, 44));
        into.push(sent(4, 6, 64));
    });
    let events: Vec<_> = audio
        .events
        .as_slice()
        .iter()
        .map(|event| {
            (
                event.offset,
                event.channel_voice().map(|voice| voice.message),
            )
        })
        .collect();
    let entry = ChannelMessage::AssignableController {
        bank: 2,
        index: 44,
        value: hapto_ump::scale::up_14_to_32(64 << 7),
    };
    assert_eq!(events, [(4, Some(entry))]);
    fill(&mut audio, |_| {});
    assert!(audio.events.as_slice().is_empty(), "nothing held over");
}

#[test]
fn packets_handed_over_out_of_order_reach_the_block_in_time_order_and_at_one_frame_as_they_came() {
    let mut audio = audio();
    let off = Event::new(9, [0x4080_3C00, 0, 0, 0]);
    let on = Event::new(9, [0x4090_3C00, 0xFFFF_0000, 0, 0]);
    // VST3 hands each controller over in its own queue, so here an RPN's data
    // entry comes before its address. At frame 9, a note-off and then a
    // note-on must stay in that order.
    fill(&mut audio, |into| {
        into.push(sent(5, 6, 64));
        into.push(off);
        into.push(sent(2, 101, 0));
        into.push(on);
        into.push(sent(2, 100, 0));
        into.push(sent(5, 38, 0));
    });
    let events: Vec<_> = audio
        .events
        .as_slice()
        .iter()
        .map(|event| (event.offset, event.words))
        .collect();
    let range = ChannelVoice {
        group: 0,
        channel: 0,
        message: ChannelMessage::RegisteredController {
            bank: 0,
            index: 0,
            value: hapto_ump::scale::up_14_to_32(64 << 7),
        },
    };
    assert_eq!(
        events,
        [(5, range.words()), (9, off.words), (9, on.words)],
        "the address first, so the entry has one"
    );
}

#[test]
fn a_packet_pushed_first_goes_before_the_rest_at_its_frame_and_never_to_an_earlier_one() {
    let mut audio = audio();
    fill(&mut audio, |into| {
        into.push(sent(2, 6, 64));
        into.push(sent(1, 7, 100));
        into.push_ranked(sent(2, 101, 0), queued(Role::Address));
        into.push_ranked(sent(2, 100, 0), queued(Role::Address));
    });
    let events: Vec<_> = audio
        .events
        .as_slice()
        .iter()
        .map(|event| {
            (
                event.offset,
                event.channel_voice().map(|voice| voice.message),
            )
        })
        .collect();
    let volume = ChannelMessage::ControlChange {
        controller: 7,
        value: hapto_ump::scale::up_7_to_32(100),
    };
    let range = ChannelMessage::RegisteredController {
        bank: 0,
        index: 0,
        value: hapto_ump::scale::up_14_to_32(64 << 7),
    };
    // The data entry at frame 2 finds the address pushed after it, and goes
    // out at its own frame. The volume at frame 1 still comes first.
    assert_eq!(events, [(1, Some(volume)), (2, Some(range))]);
}

#[test]
fn a_high_byte_goes_before_a_low_byte_at_its_frame_whatever_order_they_come_in() {
    let mut audio = audio();
    let entry = |value| ChannelMessage::AssignableController {
        bank: 2,
        index: 44,
        value: hapto_ump::scale::up_14_to_32(value),
    };
    // A first move of NRPN 2/44.
    fill(&mut audio, |into| {
        into.push_ranked(sent(0, 99, 2), queued(Role::Address));
        into.push_ranked(sent(0, 98, 44), queued(Role::Address));
        into.push_ranked(sent(0, 6, 64), queued(Role::HighByte));
        into.push(sent(0, 38, 10));
    });
    // The next move lists its low byte's queue first, and the low byte still
    // refines its own high byte, not the one before.
    fill(&mut audio, |into| {
        into.push(sent(5, 38, 3));
        into.push_ranked(sent(5, 6, 65), queued(Role::HighByte));
    });
    let events: Vec<_> = audio
        .events
        .as_slice()
        .iter()
        .map(|event| {
            (
                event.offset,
                event.channel_voice().map(|voice| voice.message),
            )
        })
        .collect();
    assert_eq!(events, [(5, Some(entry(65 << 7 | 3)))]);
}

/// Sends a note far past the end of every piece it plays.
struct Late;

impl Processor for Late {
    type Layout = AnyLayout;

    fn process(&mut self, mut block: Block<'_, AnyLayout>) -> Status {
        block.midi_out.extend([note(100, 1)]);
        Status::Continue
    }
}

#[test]
fn what_a_piece_sends_past_its_end_goes_at_its_last_frame() {
    let max_frames = NonZeroUsize::new(4).expect("not 0");
    let mut audio = Active::around(Box::new(Late), Width::new(0, 0), max_frames, 0, 4, 16);
    // SAFETY: a layout of no channels, so no buffer is read or written.
    let status = unsafe { untied(&mut audio, &MidiInbox::default(), 10, &[], &[]) };
    assert_eq!(status, Status::Continue);
    let sent: Vec<_> = audio.out_events.as_slice().iter().map(tagged).collect();
    assert_eq!(
        sent,
        [(3, 1), (7, 1), (9, 1)],
        "each in its own piece, in time order, none past the block"
    );
}

#[test]
fn a_packet_on_a_group_past_the_plugin_s_is_dropped_and_a_sysex_counted_once() {
    let max_frames = NonZeroUsize::new(64).expect("not 0");
    let echo = Box::new(Echo::default());
    let mut audio = Active::around(echo, Width::new(0, 0), max_frames, 6, 5, 2);
    fill(&mut audio, |into| {
        // A MIDI 2.0 note-on on each of the first three groups.
        for group in 0..3_u32 {
            into.push(Event::new(
                0,
                [0x4090_3C00 | group << 24, 0xFFFF_0000, 0, 0],
            ));
        }
        // A SysEx of two packets on the third group.
        into.push(Event::new(1, [0x3216_0102, 0x0304_0506, 0, 0]));
        into.push(Event::new(1, [0x3236_0708, 0x090A_0B0C, 0, 0]));
        // A groupless timestamp.
        into.push(Event::new(2, [0x0020_0040, 0, 0, 0]));
    });
    assert_eq!(
        heads(&audio),
        [(0, 0x4090_3C00), (0, 0x4190_3C00), (2, 0x0020_0040)]
    );
    assert_eq!(audio.events.dropped(), 1, "the third group's note-on");
    assert_eq!(audio.sysex_dropped, 1, "the third group's SysEx, once");
}

/// Sends middle C on the second group.
struct Second;

impl Processor for Second {
    type Layout = AnyLayout;

    fn process(&mut self, mut block: Block<'_, AnyLayout>) -> Status {
        block
            .midi_out
            .extend([Event::new(0, [0x2190_3C64, 0, 0, 0])]);
        Status::Continue
    }
}

#[test]
fn what_a_processor_sends_on_a_group_past_the_plugin_s_is_dropped_and_a_debug_build_says_so() {
    let max_frames = NonZeroUsize::new(4).expect("not 0");
    let mut audio = Active::around(Box::new(Second), Width::new(0, 0), max_frames, 0, 4, 1);
    let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: a layout of no channels, so no buffer is read or written.
        unsafe { untied(&mut audio, &MidiInbox::default(), 4, &[], &[]) }
    }));
    assert_eq!(played.is_err(), cfg!(debug_assertions));
    if let Err(panic) = played {
        let message = panic
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| panic.downcast_ref::<String>().map(String::as_str));
        assert!(
            message.is_some_and(|message| message.contains("`midi_groups`")),
            "{message:?}"
        );
    }
    assert!(audio.out_events.as_slice().is_empty(), "dropped");
}

#[test]
fn packets_past_the_room_are_dropped_and_counted_before_they_are_put_in_order() {
    // Room for six.
    let mut audio = audio();
    fill(&mut audio, |into| {
        for frame in (0..8).rev() {
            into.push(Event::new(frame, [0x4090_3C00, 0xFFFF_0000, 0, 0]));
        }
    });
    let frames: Vec<u32> = audio
        .events
        .as_slice()
        .iter()
        .map(|event| event.offset)
        .collect();
    assert_eq!(frames, [2, 3, 4, 5, 6, 7], "the first six handed over");
    assert_eq!(audio.events.dropped(), 2);
}

/// Returns each packet that the block took in, as its frame and first word.
fn heads(audio: &Active<Echo>) -> Vec<(u32, u32)> {
    audio
        .events
        .as_slice()
        .iter()
        .map(|event| (event.offset, event.words[0]))
        .collect()
}

#[test]
fn a_block_of_no_frames_keeps_its_midi_for_the_next_block_at_frame_0_ahead_of_its_own() {
    let mut audio = audio();
    // A note-off in one block of no frames and a note-on in the next, then
    // the key struck again at the first frame of the block that plays.
    keep(&mut audio, |into| {
        into.push(Event::new(5, [0x2080_3C40, 0, 0, 0]))
    });
    keep(&mut audio, |into| {
        into.push(Event::new(2, [0x2090_3E7F, 0, 0, 0]))
    });
    fill(&mut audio, |into| {
        into.push(Event::new(0, [0x2090_3C7F, 0, 0, 0]))
    });
    assert_eq!(
        heads(&audio),
        [(0, 0x4080_3C00), (0, 0x4090_3E00), (0, 0x4090_3C00)],
        "the off before the key's new note"
    );
    fill(&mut audio, |_| {});
    assert!(heads(&audio).is_empty(), "played once");
}

#[test]
fn a_parameter_number_kept_from_a_block_of_no_frames_keeps_its_data_entry() {
    let mut audio = audio();
    let ranked = |controller| match controller {
        101 | 100 => queued(Role::Address),
        _ => queued(Role::HighByte),
    };
    // The bend range of 2 kept, then fine tuning in the next block at frame
    // 0, whose address must not overtake the kept data entry.
    keep(&mut audio, |into| {
        for (controller, value) in [(101, 0), (100, 0), (6, 2)] {
            into.push_ranked(sent(4, controller, value), ranked(controller));
        }
    });
    fill(&mut audio, |into| {
        for (controller, value) in [(101, 0), (100, 1), (6, 64)] {
            into.push_ranked(sent(0, controller, value), ranked(controller));
        }
    });
    let entries: Vec<(u8, u16)> = audio
        .events
        .as_slice()
        .iter()
        .filter_map(|event| match event.channel_voice()?.message {
            ChannelMessage::RegisteredController { index, value, .. } => {
                Some((index, hapto_ump::scale::down_32_to_14(value) >> 7))
            }
            _ => None,
        })
        .collect();
    assert_eq!(entries, [(0, 2), (1, 64)]);
}

#[test]
fn kept_midi_shares_the_next_block_s_room_and_its_drops_travel_with_it() {
    // Room for six.
    let mut audio = audio();
    // A note-on whose key says which block handed it over.
    let keyed = |frame, key: u32| Event::new(frame, [0x2090_007F | key << 8, 0, 0, 0]);
    keep(&mut audio, |into| {
        for frame in 0..4 {
            into.push(keyed(frame, 1));
        }
        into.add_dropped(2);
        assert!(!into.admit_sysex(10_000, 1_667, 0), "too long");
    });
    fill(&mut audio, |into| {
        assert_eq!(into.room(), 2, "what waits takes room");
        for frame in 0..3 {
            into.push(keyed(frame, 2));
        }
    });
    let tags: Vec<(u32, u32)> = heads(&audio)
        .into_iter()
        .map(|(frame, head)| (frame, head >> 8 & 0x7F))
        .collect();
    assert_eq!(tags, [(0, 1), (0, 1), (0, 1), (0, 1), (0, 2), (1, 2)]);
    assert_eq!((audio.events.dropped(), audio.sysex_dropped), (3, 1));
}

#[test]
fn a_panic_while_a_block_of_no_frames_hands_its_midi_over_keeps_none_of_it() {
    let mut audio = audio();
    let handed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        keep(&mut audio, |into| {
            into.push(note(0, 1));
            panic!("the exporter's code");
        });
    }));
    assert!(handed.is_err());
    fill(&mut audio, |_| {});
    assert!(heads(&audio).is_empty());
}

#[test]
fn a_panic_while_a_block_takes_its_midi_never_plays_the_kept_midi_again() {
    let mut audio = audio();
    keep(&mut audio, |into| into.push(note(0, 1)));
    let handed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        fill(&mut audio, |_| panic!("the exporter's code"));
    }));
    assert!(handed.is_err());
    fill(&mut audio, |_| {});
    assert!(
        heads(&audio).is_empty(),
        "the note was the panicked block's"
    );
}

#[test]
fn what_ends_a_sound_is_a_note_off_a_pedal_s_release_or_a_channel_mode_message() {
    let midi_1 = |message| {
        Midi1Voice {
            group: 0,
            channel: 3,
            message,
        }
        .event(0)
    };
    let midi_2 = |message| {
        ChannelVoice {
            group: 2,
            channel: 0,
            message,
        }
        .event(0)
    };
    let cc_1 = |controller, value| midi_1(Midi1Message::ControlChange { controller, value });
    let cc_2 = |controller, value| midi_2(ChannelMessage::ControlChange { controller, value });
    let ends = [
        midi_1(Midi1Message::NoteOff {
            note: 60,
            velocity: 64,
        }),
        midi_1(Midi1Message::NoteOn {
            note: 60,
            velocity: 0,
        }),
        midi_2(ChannelMessage::NoteOff {
            note: 60,
            velocity: 0,
            attribute: Attribute::NONE,
        }),
        cc_1(64, 63),
        cc_1(66, 0),
        cc_1(67, 10),
        cc_2(64, 0x7FFF_FFFF),
        cc_1(120, 0),
        cc_1(123, 0),
        cc_2(127, 0),
    ];
    let others = [
        midi_1(Midi1Message::NoteOn {
            note: 60,
            velocity: 1,
        }),
        // MIDI 2.0 reads a note-on at velocity 0 as a note.
        midi_2(ChannelMessage::NoteOn {
            note: 60,
            velocity: 0,
            attribute: Attribute::NONE,
        }),
        // A pedal pressed, and controllers that end nothing.
        cc_1(64, 64),
        cc_2(64, 0x8000_0000),
        cc_1(65, 0),
        cc_1(1, 0),
        cc_2(119, 0),
        midi_1(Midi1Message::PitchBend { value: 0x2000 }),
        // The timing clock.
        Event::new(0, [0x10F8_0000, 0, 0, 0]),
    ];
    for event in ends {
        assert!(ends_a_sound(&event), "{event:?}");
    }
    for event in others {
        assert!(!ends_a_sound(&event), "{event:?}");
    }
}

#[test]
fn the_room_s_cut_leaves_out_a_sysex_that_it_would_open_and_never_a_reply() {
    use hapto_ump::{SysEx7, SysExForm};
    let note = Event::new(0, [0x2090_3C7F, 0, 0, 0]);
    let part = |form| SysEx7::new(0, form, &[1, 2, 3]).event(0);
    let (start, middle, end) = (
        part(SysExForm::Start),
        part(SysExForm::Continue),
        part(SysExForm::End),
    );
    // Within the room, all of it goes out.
    assert_eq!(whole_within(&[start, middle, end], 0, 3), 3);
    // A cut after a SysEx's end, or after a note, stays where it is.
    assert_eq!(whole_within(&[start, end, note], 0, 2), 2);
    assert_eq!(whole_within(&[note, start, end], 0, 1), 1);
    // A cut inside a SysEx moves back to before its first packet.
    assert_eq!(whole_within(&[note, start, middle, end], 0, 3), 1);
    assert_eq!(whole_within(&[note, start, middle, end], 0, 2), 1);
    assert_eq!(whole_within(&[start, middle, end], 0, 2), 0);
    // Only as far as the SysEx before it, which ended.
    assert_eq!(whole_within(&[start, end, start, end], 0, 3), 2);
    // A reply of two packets stays, whatever the processor sent after it,
    // and with no room of its own the processor sends nothing.
    assert_eq!(whole_within(&[start, end, start, middle, end], 2, 2), 2);
    assert_eq!(whole_within(&[start, end, start, end], 2, 0), 2);
    assert_eq!(whole_within(&[start, middle], 0, 0), 0);
}

#[test]
fn a_queue_s_first_point_at_a_frame_goes_before_any_queue_s_second() {
    let mut audio = audio();
    let queued = |place, role| Rank::Queued { place, role };
    // At frame 0 a note, then the volume's second point, a low byte's first
    // and the mod wheel's high byte, each in its own queue.
    fill(&mut audio, |into| {
        into.push(note(0, 1));
        into.push_ranked(sent(0, 7, 2), queued(1, Role::Rest));
        into.push_ranked(sent(0, 33, 3), queued(0, Role::Rest));
        into.push_ranked(sent(0, 1, 4), queued(0, Role::HighByte));
    });
    let controllers: Vec<u32> = heads(&audio)
        .into_iter()
        .map(|(_, head)| head >> 8 & 0xFF)
        .collect();
    // The first points, the high byte first, then the volume's second, then
    // the note, which no queue holds (its key, 60).
    assert_eq!(controllers, [1, 33, 7, 60]);
}
