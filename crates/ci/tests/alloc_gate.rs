//! Tests that reading a MIDI-CI message allocates nothing, and that writing
//! one into a buffer with room for it allocates nothing either. The same holds
//! for each profile's details replies and Profile Specific Data.

hapto_testkit::install_alloc_gate!();

mod common;

use common::{PIANO_DETAILS, bodies, bytes, message};
use hapto_ci::Message;
use hapto_ci::profiles::{Channels, drawbar_organ, drum_map, mpe, orchestral, piano};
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
