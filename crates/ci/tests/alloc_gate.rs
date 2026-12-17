//! Tests that reading a MIDI-CI message allocates nothing, and that writing
//! one into a buffer with room for it allocates nothing either. The same holds
//! for each profile's details replies and Profile Specific Data, for cutting
//! Property Exchange's data into chunks, for Mcoded7 into and out of buffers
//! with room, and for a responder's ticks while initiators subscribe to
//! `ChannelList` and `ProgramList` and nothing changes.

hapto_testkit::install_alloc_gate!();

mod common;

use common::{PIANO_DETAILS, bodies, bytes, message};
use hapto_ci::profiles::{Channels, drawbar_organ, drum_map, mpe, orchestral, piano};
use hapto_ci::property::{Chunks, mcoded7};
use hapto_ci::{Address, Body, Message, Muid};
use hapto_testkit::alloc::assert_no_allocations;

#[test]
fn reading_and_writing_every_message_does_not_allocate() {
    let sent: Vec<Vec<u8>> = bodies()
        .into_iter()
        .map(|body| bytes(&message(body)))
        .collect();
    let mut out = Vec::with_capacity(4096);
    let written = assert_no_allocations("every message read and written back", || {
        let mut written = 0;
        for wire in &sent {
            out.clear();
            let read = Message::read(0, wire).expect("every shared message reads");
            read.write(&mut out).expect("every shared message writes");
            written += out.len();
        }
        written
    });
    assert_eq!(written, sent.iter().map(Vec::len).sum::<usize>());
}

#[test]
fn reading_and_writing_each_profile_s_data_does_not_allocate() {
    let mut curve = vec![0x02, 0x03, 0x00, 0x00, 0x7F];
    curve.extend((0..1025).flat_map(|_| [0x00, 0x00, 0x02]));
    let mut buffer = [0; 5 + 1025 * 3];
    // The same curve from a slice, 0x8000 being the wire's 0x00 0x00 0x02.
    let values = [0x8000_u16; 1025];
    let mut from_slice = [0; 5 + 1025 * 3];
    let written = assert_no_allocations("each profile's data read and written back", || {
        let channels = Channels::read(&[0x08, 0x00, 0x10, 0x00]).unwrap();
        let piano = piano::Details::read(&PIANO_DETAILS).unwrap();
        let read = piano::Curve::read(&curve).unwrap();
        let orchestral = orchestral::Details::read(&[0; 130]).unwrap();
        let custom = orchestral::Custom::read(&[0; 96]).unwrap();
        let drums = drum_map::Details::read(&[0x01; 10]).unwrap();
        let mpe = mpe::Details::read(&[0x01, 0x01, 0x02, 0x01]).unwrap();
        let response = mpe::Response::read(&[0x01]).unwrap();
        let organ = drawbar_organ::Details::read(&[0x1F]).unwrap();
        let mut written = channels.to_bytes().unwrap().len();
        written += piano.to_bytes().unwrap().len();
        written += read.write_to(&mut buffer).unwrap();
        let points = piano::Points::new(&values).unwrap();
        let declared = piano::Curve {
            command: piano::Command::Declare(points),
            ..read
        };
        written += declared.write_to(&mut from_slice).unwrap();
        written += orchestral.to_bytes().unwrap().len();
        written += custom.to_bytes().unwrap().len();
        written += drums.to_bytes().len();
        written += mpe.to_bytes().len();
        written += response.to_bytes().len();
        written + organ.to_bytes().len()
    });
    assert_eq!(
        written,
        4 + 31 + 2 * curve.len() + 130 + 96 + 10 + 4 + 1 + 1
    );
    assert_eq!(&buffer[..], curve.as_slice());
    assert_eq!(&from_slice[..], curve.as_slice());
}

#[test]
fn chunks_and_mcoded7_do_not_allocate() {
    let data: Vec<u8> = (0..=255).collect();
    let mut encoded = Vec::with_capacity(mcoded7::encoded_len(data.len()));
    let mut decoded = Vec::with_capacity(data.len());
    let mut out = [0; 512];
    let (me, them) = (Muid::from_random(1), Muid::from_random(2));
    let sent = assert_no_allocations("chunks and Mcoded7", || {
        mcoded7::encode(&data, &mut encoded);
        mcoded7::decode(&encoded, &mut decoded).expect("Mcoded7");
        let mut sent = 0;
        for chunk in Chunks::new(1, br#"{"status":200}"#, &encoded, 128).expect("chunks") {
            let reply = Message::new(
                0,
                Address::FunctionBlock,
                me,
                them,
                Body::PropertyGetReply(chunk),
            );
            sent += reply.write_to(&mut out).expect("a chunk that fits");
        }
        sent
    });
    assert_eq!(decoded, data);
    assert!(sent > encoded.len());
}

#[cfg(feature = "pe")]
#[test]
fn ticks_with_subscribers_of_the_lists_do_not_allocate_while_nothing_changes() {
    use common::pe::{Link, pe_rig};
    use common::rig::TestDevice;
    use hapto_ci::property::{Command, Header};

    let mut link = Link::new(pe_rig(TestDevice::with_programs()), 4096);
    let device = link.device();
    let mut programs = Header::request("ProgramList");
    programs.res_id = Some("programs".into());
    for mut start in [Header::request("ChannelList"), programs] {
        start.command = Some(Command::Start);
        link.run(|initiator, out| {
            initiator
                .subscribe(0, device, &start, out)
                .expect("room for a request");
        });
    }
    link.events();
    // A change, so the lists that the ticks read into have held both sets of
    // programs.
    link.rig.device.programs[1].0 = "Upright piano".into();
    link.tick();
    link.tick();
    let sent = assert_no_allocations("ticks with subscribers and no change", || {
        let mut sent = 0;
        for _ in 0..10 {
            link.rig
                .responder
                .tick(&link.rig.device, &mut |_, bytes: &[u8]| sent += bytes.len());
        }
        sent
    });
    assert_eq!(sent, 0, "nothing changed");
}
