//! MIDI-CI's MIDI Message Report through the C interface, for a plugin that
//! declares kinds to report and one that doesn't:
//! - The Reply to Discovery announces Process Inquiry, and the capabilities
//!   reply sets the report's bit. A plugin that declares no kind announces
//!   neither and refuses both inquiries with NAK 0x01.
//! - A full report at the function block goes out in the block after the
//!   tick that read the inquiry, at frame 0, ahead of the plugin's own MIDI:
//!   the reply, the processor's messages in MIDI-CI's order, a note-off
//!   after each note-on at the end of its channel, and the end. The kinds
//!   that the plugin doesn't declare, the note-offs and the actions that the
//!   processor sends are left out, and each note-on keeps its velocity and
//!   attribute.
//! - A report at a channel covers that channel alone.
//! - A report that a profile's change precedes in the same block holds the
//!   state after the change.
//! - The processor's own MIDI keeps its whole room beside a report.
//! - A report played into a second instance leaves both in the same state.
//! - To a host that takes MIDI 1.0, a registered controller goes out as four
//!   control changes followed by the null number, the bank select before its
//!   program, and the beginning announces no per-note kind.
//! - Control changes below 64 keep the order that the processor sent them
//!   in, and bank select and the parameter numbers sent as control changes
//!   are left out.
//! - A block returns `HAPTO_STATUS_CONTINUE` until the tick has read the
//!   inquiry, and the processor's status once the report has gone out.
//! - A report of no data waits behind a report of data asked for before it.
//! - A plugin whose caller turns reports off with
//!   `HAPTO_HOST_NO_MIDI_REPORT` acts as one that declares no kind, and its
//!   profiles still reply.

#![cfg(all(feature = "cabi", feature = "test-host"))]

use hapto_ci::{Address, Body, Categories, Message, Muid, ReportKinds, nak, report};
use hapto_host::cabi::{HOST_NO_MIDI_REPORT, HaptoPacket, STATUS_CONTINUE, STATUS_SLEEP, TestHost};
use hapto_host::layout::Width;
use hapto_ump::{Attribute, Bank, ChannelMessage, Event, SysExJoin};

mod reporting;

use reporting::*;

#[test]
fn a_plugin_that_declares_kinds_announces_process_inquiry_and_one_that_declares_none_refuses_it() {
    let host = TestHost::<Reporter>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let (piano, categories) = discover(&host);
    assert_eq!(
        categories,
        Categories::PROFILES | Categories::PROPERTY_EXCHANGE | Categories::PROCESS_INQUIRY
    );
    let capabilities = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        piano,
        Body::ProcessCapabilities,
    );
    let sent = read(&exchange(&host, &[capabilities], false));
    assert_eq!(
        sent,
        [Sent::Ci(
            Address::FunctionBlock,
            Body::ProcessCapabilitiesReply {
                features: report::FEATURE
            }
        )]
    );

    let host = TestHost::<Silent>::new();
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    let (silent, categories) = discover(&host);
    assert_eq!(
        categories,
        Categories::PROFILES | Categories::PROPERTY_EXCHANGE
    );
    for body in [
        Body::ProcessCapabilities,
        inquiry(silent, Address::FunctionBlock, report::FULL).body,
    ] {
        let asked = Message::new(0, Address::FunctionBlock, daw(), silent, body);
        let sent = read(&exchange(&host, &[asked], false));
        let [Sent::Ci(_, Body::Nak(refusal))] = sent.as_slice() else {
            panic!("not one NAK: {sent:?}");
        };
        assert_eq!(refusal.status, nak::MESSAGE_NOT_SUPPORTED);
    }
    assert_eq!(host.faults(), 0);
}

#[test]
fn with_reports_turned_off_a_plugin_that_declares_kinds_acts_as_one_that_declares_none() {
    let host = TestHost::<Reporter>::with_host_flags(HOST_NO_MIDI_REPORT);
    assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
    play(&host, &a_state());
    let (piano, categories) = discover(&host);
    assert_eq!(
        categories,
        Categories::PROFILES | Categories::PROPERTY_EXCHANGE
    );
    // The capabilities, a full report, and a report of no data.
    let capabilities = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        piano,
        Body::ProcessCapabilities,
    );
    for asked in [
        capabilities,
        inquiry(piano, Address::FunctionBlock, report::FULL),
        inquiry(piano, Address::Channel(0), report::NONE),
    ] {
        let sent = read(&exchange(&host, &[asked], false));
        let [Sent::Ci(_, Body::Nak(refusal))] = sent.as_slice() else {
            panic!("not one NAK: {sent:?}");
        };
        assert_eq!(refusal.status, nak::MESSAGE_NOT_SUPPORTED);
    }
    assert!(play(&host, &[]).is_empty(), "no report waits");
    // The profile's replies don't change.
    let profiles = Message::new(0, Address::Channel(0), daw(), piano, Body::ProfileInquiry);
    let sent = read(&exchange(&host, &[profiles], false));
    assert!(
        matches!(sent.as_slice(), [Sent::Ci(_, Body::ProfileReply { .. })]),
        "{sent:?}"
    );
    assert_eq!(host.faults(), 0);
}

/// Returns the packets of a full report of [`a_state`] at the function
/// block, as [`decoded`] reads them, in the order that MIDI-CI gives.
fn full_report_of_a_state() -> Vec<(u8, u8, Option<ChannelMessage>)> {
    let bank = Some(Bank { msb: 2, lsb: 5 });
    let release = |note| ChannelMessage::NoteOff {
        note,
        velocity: 0x8000,
        attribute: Attribute::NONE,
    };
    vec![
        // Song Position first, as the group's system message.
        (0, 0xF2, None),
        (0, 0, Some(ChannelMessage::PitchBend { value: 0x9000_0000 })),
        // The control changes by number, and no Reset All Controllers.
        (
            0,
            0,
            Some(ChannelMessage::ControlChange {
                controller: 1,
                value: 0x4000_0000,
            }),
        ),
        (
            0,
            0,
            Some(ChannelMessage::ControlChange {
                controller: 11,
                value: 0x7000_0000,
            }),
        ),
        (
            0,
            0,
            Some(ChannelMessage::RegisteredController {
                bank: 0,
                index: 0,
                value: 0x0600_0000,
            }),
        ),
        (
            0,
            0,
            Some(ChannelMessage::ProgramChange { program: 9, bank }),
        ),
        // No channel pressure, which the plugin doesn't declare. The notes
        // as they came, in the order held.
        (
            0,
            0,
            Some(ChannelMessage::NoteOn {
                note: 60,
                velocity: 0xC000,
                attribute: Attribute::pitch(60.5),
            }),
        ),
        (
            0,
            0,
            Some(ChannelMessage::NoteOn {
                note: 67,
                velocity: 0x4000,
                attribute: Attribute::NONE,
            }),
        ),
        (
            0,
            0,
            Some(ChannelMessage::PolyPressure {
                note: 60,
                value: 0x2000_0000,
            }),
        ),
        // A note-off for each note-on, at the end of the channel.
        (0, 0, Some(release(60))),
        (0, 0, Some(release(67))),
        // Then channel 3.
        (
            0,
            2,
            Some(ChannelMessage::ControlChange {
                controller: 74,
                value: 0x1234_5678,
            }),
        ),
        (
            0,
            2,
            Some(ChannelMessage::NoteOn {
                note: 64,
                velocity: 0x9000,
                attribute: Attribute::NONE,
            }),
        ),
        (0, 2, Some(release(64))),
    ]
}

#[test]
fn a_full_report_goes_out_whole_in_midi_ci_s_order_ahead_of_the_plugin_s_own_midi() {
    let (host, piano) = instance::<Chatty>();
    play(&host, &a_state());
    let out = exchange(
        &host,
        &[inquiry(piano, Address::FunctionBlock, report::FULL)],
        false,
    );
    // The report at frame 0, then every note that the processor sent itself,
    // which kept its whole room.
    let report_ends = out
        .iter()
        .position(|packet| packet.frame != 0)
        .expect("the plugin's own notes");
    let own = &out[report_ends..];
    assert_eq!(own.len(), hapto_host::MAX_EVENTS);
    assert!(
        own.iter()
            .all(|packet| (packet.frame, packet.words) == (3, OWN_NOTE))
    );
    let sent = read(&out[..report_ends]);
    assert!(matches!(
        sent.last(),
        Some(Sent::Ci(Address::FunctionBlock, Body::ReportEnd))
    ));
    let (kinds, report) = report_of(&sent);
    assert_eq!(kinds, KINDS, "what was asked for and is reported");
    let report: Vec<_> = report.into_iter().map(decoded).collect();
    assert_eq!(report, full_report_of_a_state());
    assert_eq!(host.faults(), 0);
}

#[test]
fn a_report_at_a_channel_covers_that_channel_alone() {
    let (host, piano) = instance::<Reporter>();
    play(&host, &a_state());
    let sent = read(&exchange(
        &host,
        &[inquiry(piano, Address::Channel(2), report::CHANGED)],
        false,
    ));
    assert!(matches!(
        sent.first(),
        Some(Sent::Ci(Address::Channel(2), _))
    ));
    assert!(matches!(
        sent.last(),
        Some(Sent::Ci(Address::Channel(2), Body::ReportEnd))
    ));
    let (kinds, report) = report_of(&sent);
    assert_eq!(
        kinds.system, 0,
        "system messages only at the function block"
    );
    let channels: Vec<u8> = report.iter().map(|&words| decoded(words).1).collect();
    assert_eq!(channels, [2, 2, 2]);
}

#[test]
fn a_report_holds_the_state_after_a_profile_s_change_in_the_same_block() {
    let (host, piano) = instance::<Reporter>();
    let off = Message::new(
        0,
        Address::Channel(0),
        daw(),
        piano,
        Body::SetProfileOff { profile: BULKY },
    );
    let report = inquiry(piano, Address::Channel(15), report::FULL);
    let sent = read(&exchange(&host, &[off, report], false));
    let (_, reported) = report_of(&sent);
    assert_eq!(reported, [control(15, 3, 0).words], "the profile is off");
}

/// Returns the report of what `host` holds, as packets, without its notes.
fn controllers(host: &TestHost<Reporter>, piano: Muid) -> Vec<[u32; 4]> {
    let sent = read(&exchange(
        host,
        &[inquiry(piano, Address::FunctionBlock, report::FULL)],
        false,
    ));
    let (_, report) = report_of(&sent);
    report
        .into_iter()
        .filter(|&words| {
            !matches!(
                decoded(words).2,
                Some(ChannelMessage::NoteOn { .. } | ChannelMessage::NoteOff { .. })
            )
        })
        .collect()
}

#[test]
fn a_report_played_into_a_second_instance_leaves_both_in_the_same_state() {
    let (first, first_muid) = instance::<Reporter>();
    play(&first, &a_state());
    let sent = read(&exchange(
        &first,
        &[inquiry(first_muid, Address::FunctionBlock, report::FULL)],
        false,
    ));
    let (_, report) = report_of(&sent);
    let (second, second_muid) = instance::<Reporter>();
    let replay: Vec<HaptoPacket> = report
        .iter()
        .map(|&words| HaptoPacket { frame: 0, words })
        .collect();
    play(&second, &replay);
    // The same messages, though control changes below 64 keep the order
    // that each instance read them in.
    let mut first_state = controllers(&first, first_muid);
    let mut second_state = controllers(&second, second_muid);
    first_state.sort_unstable();
    second_state.sort_unstable();
    assert!(first_state.len() > 5, "{first_state:x?}");
    assert_eq!(second_state, first_state);
    // Each note sounds once in the second instance and ends, so the notes
    // that the first holds come back from its report alone.
    let notes = |host: &TestHost<Reporter>, muid| {
        let sent = read(&exchange(
            host,
            &[inquiry(muid, Address::FunctionBlock, report::FULL)],
            false,
        ));
        report_of(&sent)
            .1
            .into_iter()
            .filter(|&words| matches!(decoded(words).2, Some(ChannelMessage::NoteOn { .. })))
            .count()
    };
    assert_eq!(notes(&first, first_muid), 3);
    assert_eq!(notes(&second, second_muid), 0);
    assert_eq!(first.faults() + second.faults(), 0);
}

#[test]
fn to_a_host_that_takes_midi_1_0_a_report_ends_its_parameter_numbers_and_leaves_out_per_note_kinds()
{
    let (host, piano) = instance::<Reporter>();
    play(&host, &a_state());
    let out = exchange(
        &host,
        &[inquiry(piano, Address::Channel(0), report::FULL)],
        true,
    );
    let messages: Vec<u32> = out
        .iter()
        .filter(|packet| packet.words[0] >> 28 == 0x2)
        .map(|packet| packet.words[0] & 0x00FF_FFFF)
        .collect();
    assert_eq!(
        messages,
        [
            0xE0_0048, // the bend
            0xB0_0120, // modulation
            0xB0_0B38, // expression
            // The bend range, as its number and its data entry, then the
            // null number after the last registered controller.
            0xB0_6500, 0xB0_6400, 0xB0_0603, 0xB0_2600, 0xB0_657F, 0xB0_647F,
            // The bank, then the program.
            0xB0_0002, 0xB0_2005, 0xC0_0900, 0x90_3C60, 0x90_4320, // the notes
            0xA0_3C10, // the pressure
            0x80_3C40, 0x80_4340, // their ends
        ]
    );
    // The beginning announces no per-note kind, which MIDI 1.0 can't carry.
    let mut join = SysExJoin::with_room(4096);
    let begin = out
        .iter()
        .find_map(|packet| {
            let whole = join.push(&Event::new(0, packet.words)).whole;
            whole.map(|message| message.data().to_vec())
        })
        .expect("a Reply to MIDI Message Report");
    let begin = Message::read(0, &begin).expect("MIDI-CI");
    let expected = ReportKinds {
        system: 0,
        note: KINDS.note & !ReportKinds::NOTE_PITCH_BEND.note,
        ..KINDS
    };
    assert_eq!(begin.body, Body::ReportReply(expected));
}

#[test]
fn control_changes_below_64_keep_the_order_sent_so_high_bytes_lead_their_low_bytes() {
    let (host, piano) = instance::<Reporter>();
    // Modulation and volume, each high byte followed by its low byte, then
    // sustain, which goes after them by number.
    let pairs = [64, 1, 33, 7, 39].map(|controller| control(0, controller, 0x4000_0000));
    play(&host, &pairs);
    let sent = read(&exchange(
        &host,
        &[inquiry(piano, Address::Channel(0), report::FULL)],
        false,
    ));
    let numbers: Vec<u8> = report_of(&sent)
        .1
        .into_iter()
        .filter_map(|words| match decoded(words).2 {
            Some(ChannelMessage::ControlChange { controller, .. }) => Some(controller),
            _ => None,
        })
        .collect();
    // The reporter writes what it read last first.
    assert_eq!(numbers, [39, 7, 33, 1, 64]);
}

#[test]
fn a_report_leaves_out_bank_select_and_the_parameter_numbers_sent_as_control_changes() {
    let (host, piano) = instance::<Reporter>();
    // MIDI 1.0's bank select, a program and a registered controller, which
    // the upgrade passes on as control changes 0 and 32, the program with
    // its bank, and the controller.
    let midi_1 = |word: u32| HaptoPacket {
        frame: 0,
        words: [word, 0, 0, 0],
    };
    play(
        &host,
        &[
            midi_1(0x20B0_0002),
            midi_1(0x20B0_2005),
            midi_1(0x20C0_0900),
            midi_1(0x20B0_6500),
            midi_1(0x20B0_6400),
            midi_1(0x20B0_0602),
        ],
    );
    let sent = read(&exchange(
        &host,
        &[inquiry(piano, Address::Channel(0), report::FULL)],
        false,
    ));
    let kinds: Vec<&str> = report_of(&sent)
        .1
        .into_iter()
        .map(|words| match decoded(words).2 {
            Some(ChannelMessage::ControlChange { .. }) => "control change",
            Some(ChannelMessage::RegisteredController { .. }) => "registered",
            Some(ChannelMessage::ProgramChange { bank: Some(_), .. }) => "program with bank",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["registered", "program with bank"]);
}

#[test]
fn a_block_continues_until_the_tick_and_sleeps_once_the_report_went_out() {
    let (host, piano) = instance::<Reporter>();
    let asked = packets(&inquiry(piano, Address::FunctionBlock, report::FULL));
    let (status, _) = play_with(&host, &asked, false);
    assert_eq!(status, STATUS_CONTINUE, "the inquiry waits for the tick");
    let (status, _) = play_with(&host, &[], false);
    assert_eq!(status, STATUS_CONTINUE, "still");
    host.idle();
    let (status, out) = play_with(&host, &[], false);
    assert!(read(&out).contains(&Sent::Ci(Address::FunctionBlock, Body::ReportEnd)));
    assert_eq!(
        status, STATUS_SLEEP,
        "the processor's own, once it went out"
    );
}

#[test]
fn a_report_of_no_data_waits_behind_a_report_of_data_asked_before_it() {
    let (host, piano) = instance::<Reporter>();
    play(&host, &a_state());
    let full = inquiry(piano, Address::FunctionBlock, report::FULL);
    let none = inquiry(piano, Address::FunctionBlock, report::NONE);
    let sent = read(&exchange(&host, &[full, none], false));
    let shape: Vec<&str> = sent
        .iter()
        .map(|item| match item {
            Sent::Ci(_, Body::ReportReply(_)) => "begin",
            Sent::Ci(_, Body::ReportEnd) => "end",
            Sent::Ci(..) => "other",
            Sent::Packet(_) => "message",
        })
        .collect();
    let ends = shape.iter().filter(|&&item| item == "end").count();
    assert_eq!(shape.first(), Some(&"begin"));
    assert_eq!(&shape[shape.len() - 3..], ["end", "begin", "end"]);
    assert_eq!(ends, 2);
}
