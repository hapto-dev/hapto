//! Tests that reading a MIDI-CI message allocates nothing, and that writing
//! one into a buffer with room for it allocates nothing either. The same holds
//! for each profile's details replies and Profile Specific Data, for cutting
//! Property Exchange's data into chunks, for Mcoded7 into and out of buffers
//! with room, and for a responder's ticks while nothing changes, with
//! initiators that subscribe to `ChannelList`, `ProgramList` and the lists of
//! controllers, and with one that gets a drum map's details when they change.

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

#[cfg(feature = "alloc")]
#[test]
fn ticks_that_read_a_drum_map_s_details_do_not_allocate_while_nothing_changes() {
    use common::daw;
    use common::rig::{Rig, TestDevice, announced};
    use hapto_ci::Offer;

    let drums = Address::Channel(9);
    let mut rig = Rig::new(TestDevice {
        offers: vec![Offer::channel(drum_map::ID, 0, 9, true)],
        drums: vec![(0, drums, vec![0x01; drum_map::Details::LEN])],
        ..TestDevice::default()
    });
    rig.send(Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Discovery(announced(4096, 0)),
    ));
    rig.tick();
    rig.device.drums[0].2[1] = 0x02;
    assert_eq!(rig.tick().len(), 1, "the change goes out");
    let sent = assert_no_allocations("ticks that read the same details", || {
        let mut sent = 0;
        for _ in 0..10 {
            rig.responder
                .tick(&rig.device, &mut |_, bytes: &[u8]| sent += bytes.len());
        }
        sent
    });
    assert_eq!(sent, 0, "nothing changed");
    assert_eq!(rig.device.detail_reads.get(), 12, "each tick read them");
}

/// Returns a link whose initiator subscribes to `ChannelList`,
/// `ProgramList`, `ChCtrlList` and `AllCtrlList` of a device with programs
/// and two controllers, one with labels.
#[cfg(feature = "pe")]
fn subscribed_to_the_lists() -> common::pe::Link {
    use common::pe::{Link, pe_rig, programs_header, subscribe};
    use common::rig::TestDevice;
    use hapto_ci::ControllerMessage;
    use hapto_ci::property::Header;

    let mut device = TestDevice::with_programs();
    device
        .controllers
        .push("Sustain", ControllerMessage::ControlChange(64))
        .priority(1);
    device
        .controllers
        .push("Mode", ControllerMessage::ControlChange(80))
        .label(0, "Soft")
        .label(u32::MAX, "Loud");
    let mut link = Link::new(pe_rig(device), 4096);
    let mut controllers = Header::request("ChCtrlList");
    controllers.res_id = Some("controllers".into());
    for header in [
        Header::request("ChannelList"),
        programs_header(),
        controllers,
        Header::request("AllCtrlList"),
    ] {
        subscribe(&mut link, &header);
    }
    link.events();
    link
}

/// Asserts that ten ticks of `link`'s responder send nothing and allocate
/// nothing.
#[cfg(feature = "pe")]
fn assert_quiet_ticks(link: &mut common::pe::Link, what: &str) {
    let sent = assert_no_allocations(what, || {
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

#[cfg(feature = "pe")]
#[test]
fn ticks_with_subscribers_of_the_lists_do_not_allocate_while_nothing_changes() {
    let mut link = subscribed_to_the_lists();
    link.tick();
    assert_quiet_ticks(&mut link, "ticks with subscribers and no change");
    // The first tick after a title grows finds the change, and the ticks
    // after it find nothing, though the list that they read into held the
    // shorter title.
    link.rig.device.programs[1].0 = "Upright piano with a longer title".into();
    link.tick();
    link.events();
    assert_quiet_ticks(&mut link, "ticks after a title grew");
    // A profile that turns off changes ChannelList alone.
    link.rig.device.offers[0].on = false;
    link.tick();
    link.events();
    assert_quiet_ticks(&mut link, "ticks after a profile changed");
    // A label that grows changes the lists of controllers.
    if let Some(mut mode) = link.rig.device.controllers.edit(1) {
        mode.label(2_147_483_648, "A label longer than the others");
    }
    link.tick();
    link.events();
    assert_quiet_ticks(&mut link, "ticks after a controller changed");
}
