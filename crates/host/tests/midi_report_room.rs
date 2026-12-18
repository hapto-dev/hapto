//! The MIDI Message Report's room and queue through the C interface:
//! - A report of exactly the replies' room goes out, and one packet more
//!   gets NAK 0x20, in control changes and in notes.
//! - A report that never fits gets NAK 0x20, whether the processor keeps more
//!   than the list holds or the report passes the room as the MIDI 1.0 that a
//!   host's downgrade makes of it. The same report fits a host that takes
//!   MIDI 2.0.
//! - What the processor writes on channels and kinds that the request leaves
//!   out takes no room, so a report of one channel, or of the notes alone,
//!   fits beside a large state.
//! - A report that doesn't fit beside the block's other replies, or beside
//!   an earlier report, waits for the next block, and so does a NAK that
//!   doesn't fit, so every inquiry gets its report or a NAK, in order.
//! - Sixteen reports wait at most: each goes out in one block, and a
//!   seventeenth gets NAK 0x40.
//! - A report waits through a deactivation, a reset, and a block whose host
//!   doesn't pass MIDI-CI, and goes out once in the next block that does.
//! - A report goes out from no MUID that an Invalidate MUID or a collision
//!   retired in the same tick, and to no initiator that an Invalidate MUID
//!   named.

#![cfg(all(feature = "cabi", feature = "test-host"))]

mod reporting;

use hapto_ci::{Address, Body, Message, Muid, ReportKinds, nak, report};
use hapto_host::cabi::{HaptoPacket, STATUS_SLEEP, TestHost};
use hapto_host::layout::Width;
use hapto_ump::{Attribute, ChannelMessage, Event, SysExJoin};
use reporting::*;

/// Returns `count` control changes, of each number that a report carries,
/// on channel 1, then channel 2, and so on.
fn controls(count: usize) -> Vec<HaptoPacket> {
    let carried =
        |controller: &u8| !matches!(controller, 0 | 6 | 32 | 38 | 98..=101 | 120 | 121 | 123);
    (0..16)
        .flat_map(|channel| {
            (0..128)
                .filter(carried)
                .map(move |controller| control(channel, controller, 0x4000_0000))
        })
        .take(count)
        .collect()
}

/// Returns `count` note-ons, on channel 1's keys, then channel 2's.
fn notes(count: usize) -> Vec<HaptoPacket> {
    (0..16)
        .flat_map(|channel| {
            (0..128).map(move |note| note_on(channel, note, 0x8000, Attribute::NONE))
        })
        .take(count)
        .collect()
}

/// Plays `state` into `host`, in blocks that its room holds.
fn hold(host: &TestHost<Reporter>, state: &[HaptoPacket]) {
    for chunk in state.chunks(1024) {
        play(host, chunk);
    }
}

/// Returns each MIDI-CI message among `sent` as its Sub-ID#2, and a NAK as
/// its status after `0x7F`, with the count of other packets.
fn shape(sent: &[Sent]) -> (Vec<u8>, usize) {
    let mut bodies = Vec::new();
    for item in sent {
        if let Sent::Ci(_, body) = item {
            bodies.push(body.sub_id());
            if let Body::Nak(refusal) = body {
                bodies.push(refusal.status);
            }
        }
    }
    let others = sent
        .iter()
        .filter(|item| matches!(item, Sent::Packet(_)))
        .count();
    (bodies, others)
}

/// Returns a Profile Details Inquiry to `to` for [`BULKY`]'s long details,
/// whose reply takes 654 packets.
fn details(to: Muid) -> Message<'static> {
    let body = Body::DetailsInquiry {
        profile: BULKY,
        target: 0x40,
    };
    Message::new(0, Address::Channel(0), daw(), to, body)
}

#[test]
fn a_report_of_exactly_the_room_goes_out_and_one_packet_more_gets_nak_0x20() {
    // The beginning and the end take three packets each.
    for (state, fits) in [
        (controls(1018), true),
        (controls(1019), false),
        (notes(509), true),
        (notes(510), false),
    ] {
        let (host, piano) = instance::<Reporter>();
        hold(&host, &state);
        let out = exchange(
            &host,
            &[inquiry(piano, Address::FunctionBlock, report::FULL)],
            false,
        );
        let (bodies, others) = shape(&read(&out));
        if fits {
            assert_eq!(
                (bodies, out.len()),
                (vec![0x43, 0x44], 1024),
                "{}",
                state.len()
            );
        } else {
            assert_eq!(
                (bodies, others),
                (vec![0x7F, nak::TERMINATE], 0),
                "{}",
                state.len()
            );
        }
        assert_eq!(host.faults(), 0);
    }
}

#[test]
fn a_report_that_never_fits_gets_nak_0x20() {
    // More control changes than the processor's list holds.
    let (host, piano) = instance::<Reporter>();
    hold(&host, &controls(1600));
    let asked = inquiry(piano, Address::FunctionBlock, report::FULL);
    let (bodies, _) = shape(&read(&exchange(&host, &[asked], false)));
    assert_eq!(bodies, [0x7F, nak::TERMINATE]);

    // 300 registered controllers fit the room as MIDI 2.0, but not as the
    // 1,200 control changes and the null numbers that MIDI 1.0 makes of
    // them.
    let (host, piano) = instance::<Reporter>();
    let registered: Vec<HaptoPacket> = (0..3)
        .flat_map(|channel| {
            (0..100).map(move |index| {
                let message = ChannelMessage::RegisteredController {
                    bank: 0,
                    index,
                    value: 0,
                };
                voice(channel, message)
            })
        })
        .collect();
    hold(&host, &registered);
    let asked = inquiry(piano, Address::FunctionBlock, report::FULL);
    let (bodies, others) = shape(&read(&exchange(&host, &[asked], false)));
    assert_eq!((bodies, others), (vec![0x43, 0x44], 300), "as MIDI 2.0");
    let (bodies, _) = shape(&read(&exchange(&host, &[asked], true)));
    assert_eq!(bodies, [0x7F, nak::TERMINATE], "as MIDI 1.0");
}

#[test]
fn what_the_request_leaves_out_takes_no_room() {
    let (host, piano) = instance::<Reporter>();
    // 117 control changes on each of the 16 channels, which pass the room
    // together.
    hold(&host, &controls(16 * 117));
    let one = inquiry(piano, Address::Channel(2), report::FULL);
    let sent = read(&exchange(&host, &[one], false));
    assert_eq!(report_of(&sent).1.len(), 117, "channel 3's control changes");
    let notes = inquiry_of(
        piano,
        Address::FunctionBlock,
        report::FULL,
        ReportKinds::NOTES,
    );
    let (bodies, others) = shape(&read(&exchange(&host, &[notes], false)));
    assert_eq!((bodies, others), (vec![0x43, 0x44], 0), "no note held");
}

#[test]
fn a_report_beside_the_block_s_other_replies_fits_to_the_last_packet_or_waits() {
    // The details' reply takes 654 packets, which leaves 370: 364 control
    // changes and the beginning and the end.
    for (count, fits) in [(364, true), (365, false)] {
        let (host, piano) = instance::<Reporter>();
        hold(&host, &controls(count));
        let asked = inquiry(piano, Address::FunctionBlock, report::FULL);
        let out = exchange(&host, &[details(piano), asked], false);
        let (bodies, others) = shape(&read(&out));
        if fits {
            assert_eq!((bodies, out.len()), (vec![0x29, 0x43, 0x44], 1024));
        } else {
            assert_eq!((bodies, others), (vec![0x29], 0), "the report waits");
            let (bodies, others) = shape(&read(&play(&host, &[])));
            assert_eq!(
                (bodies, others),
                (vec![0x43, 0x44], count),
                "in the next block"
            );
        }
    }
}

#[test]
fn two_reports_that_do_not_fit_one_block_go_out_in_two() {
    let (host, piano) = instance::<Reporter>();
    hold(&host, &controls(600));
    let asked = inquiry(piano, Address::FunctionBlock, report::FULL);
    let (bodies, others) = shape(&read(&exchange(&host, &[asked, asked], false)));
    assert_eq!((bodies, others), (vec![0x43, 0x44], 600));
    let (bodies, others) = shape(&read(&play(&host, &[])));
    assert_eq!((bodies, others), (vec![0x43, 0x44], 600));
    assert!(play(&host, &[]).is_empty());
}

#[test]
fn a_nak_that_does_not_fit_beside_a_report_goes_out_in_the_next_block() {
    // The control changes alone leave four packets, exactly what a NAK
    // takes, or three, and the report of everything never fits.
    for (count, now) in [(1014, true), (1015, false)] {
        let (host, piano) = instance::<Reporter>();
        hold(&host, &controls(count));
        play(&host, &notes(10));
        let controllers = ReportKinds::CONTROL_CHANGE;
        let first = inquiry_of(piano, Address::FunctionBlock, report::FULL, controllers);
        let second = inquiry(piano, Address::FunctionBlock, report::FULL);
        let out = exchange(&host, &[first, second], false);
        let (bodies, others) = shape(&read(&out));
        if now {
            let nak = vec![0x43, 0x44, 0x7F, nak::TERMINATE];
            assert_eq!((bodies, others, out.len()), (nak, count, 1024));
        } else {
            assert_eq!((bodies, others, out.len()), (vec![0x43, 0x44], count, 1021));
            let (bodies, _) = shape(&read(&play(&host, &[])));
            assert_eq!(bodies, [0x7F, nak::TERMINATE], "in the next block");
        }
        assert!(play(&host, &[]).is_empty());
    }
}

#[test]
fn sixteen_reports_go_out_in_one_block_and_a_seventeenth_gets_nak_0x40() {
    let (host, piano) = instance::<Reporter>();
    hold(&host, &controls(1));
    let asks = vec![inquiry(piano, Address::FunctionBlock, report::FULL); 17];
    let (bodies, others) = shape(&read(&exchange(&host, &asks, false)));
    let count = |sub: u8| bodies.iter().filter(|&&body| body == sub).count();
    assert_eq!((count(0x43), count(0x44), others), (16, 16, 16));
    // The seventeenth's NAK is a reply, which goes ahead of the reports.
    assert_eq!(&bodies[..2], [0x7F, nak::ERROR]);
    let (status, out) = play_with(&host, &[], false);
    assert!(out.is_empty());
    assert_eq!(status, STATUS_SLEEP);
}

#[test]
fn a_report_waits_through_a_deactivation_a_reset_and_a_block_without_midi_ci() {
    for case in ["deactivate", "reset", "not in band"] {
        let (host, piano) = instance::<Reporter>();
        hold(&host, &controls(1));
        play(
            &host,
            &packets(&inquiry(piano, Address::FunctionBlock, report::FULL)),
        );
        host.idle();
        // A new processor holds nothing that MIDI set.
        let mut held = 1;
        match case {
            "deactivate" => {
                host.deactivate();
                assert_eq!(host.activate(48_000.0, FRAMES, Width::STEREO_OUT), Ok(()));
                held = 0;
            }
            "reset" => host.reset(),
            _ => {
                host.set_midi_ci(false);
                assert!(play(&host, &[]).is_empty(), "{case}");
                host.set_midi_ci(true);
            }
        }
        let (bodies, others) = shape(&read(&play(&host, &[])));
        assert_eq!((bodies, others), (vec![0x43, 0x44], held), "{case}");
        let (status, out) = play_with(&host, &[], false);
        assert!(out.is_empty(), "{case}");
        assert_eq!(status, STATUS_SLEEP, "{case}");
    }
}

/// Returns the MIDI-CI messages in `out`, each whole.
fn messages(out: &[HaptoPacket]) -> Vec<Message<'static>> {
    let mut join = SysExJoin::with_room(4096);
    out.iter()
        .filter_map(|packet| {
            let whole = join.push(&Event::new(0, packet.words)).whole?;
            let bytes: &'static [u8] = Vec::leak(whole.data().to_vec());
            Some(Message::read(0, bytes).expect("MIDI-CI"))
        })
        .collect()
}

#[test]
fn a_report_goes_out_from_no_muid_that_the_tick_retired() {
    // An Invalidate MUID for the plugin's MUID, after the inquiry.
    let (host, piano) = instance::<Reporter>();
    let invalidate = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::InvalidateMuid { target: piano },
    );
    let asked = inquiry(piano, Address::FunctionBlock, report::FULL);
    let sent = messages(&exchange(&host, &[asked, invalidate], false));
    assert!(
        sent.iter().all(|message| message.source != piano),
        "{sent:?}"
    );
    assert!(play(&host, &[]).is_empty(), "nothing waits");

    // A Discovery from the plugin's own MUID, which collides with it after
    // the report used it.
    let (host, piano) = instance::<Reporter>();
    let collision = Message {
        source: piano,
        ..Message::new(
            0,
            Address::FunctionBlock,
            daw(),
            Muid::BROADCAST,
            Body::Discovery(hapto_ci::Discovery {
                identity: hapto_ci::Identity::default(),
                categories: hapto_ci::Categories::PROFILES,
                max_sysex: 4096,
                output_path: 0,
            }),
        )
    };
    let asked = inquiry(piano, Address::FunctionBlock, report::FULL);
    let sent = messages(&exchange(&host, &[asked, collision], false));
    let bodies: Vec<u8> = sent.iter().map(|message| message.body.sub_id()).collect();
    assert_eq!(
        bodies,
        [0x7E, 0x70],
        "the Invalidate MUID and the new MUID's Discovery alone"
    );
    assert!(play(&host, &[]).is_empty(), "nothing waits");
}

#[test]
fn a_report_goes_to_no_initiator_that_an_invalidate_muid_named() {
    let (host, piano) = instance::<Reporter>();
    let other = Muid::new(0x0123_4567).expect("28 bits");
    let invalidate = Message::new(
        0,
        Address::FunctionBlock,
        other,
        Muid::BROADCAST,
        Body::InvalidateMuid { target: daw() },
    );
    let asked = inquiry(piano, Address::FunctionBlock, report::FULL);
    let sent = messages(&exchange(&host, &[asked, invalidate], false));
    assert!(
        sent.iter().all(|message| message.destination != daw()),
        "{sent:?}"
    );
    assert!(play(&host, &[]).is_empty(), "nothing waits");
    // A later report to another initiator goes out as before.
    let mut later = inquiry(piano, Address::FunctionBlock, report::NONE);
    later.source = other;
    let sent = messages(&exchange(&host, &[later], false));
    let bodies: Vec<u8> = sent.iter().map(|message| message.body.sub_id()).collect();
    assert_eq!(bodies, [0x43, 0x44]);
}
