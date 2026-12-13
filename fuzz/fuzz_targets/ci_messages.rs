//! Fuzzes reading a MIDI-CI message from a SysEx's bytes, as a responder reads
//! what a device sends it. It checks these properties:
//! - Nothing panics.
//! - A message that reads writes back, to as many bytes as `wire_len` says.
//! - What it writes reads again as the same message.
//! - The data of a details reply or of Profile Specific Data, read as each
//!   profile's format that it fits, gives the same bytes when what was read
//!   is written.
#![no_main]

use hapto_ci::profiles::{Channels, drawbar_organ, drum_map, mpe, orchestral, piano};
use hapto_ci::{Body, Message};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(read) = Message::read(0, data) else {
        return;
    };
    let mut out = Vec::new();
    read.write(&mut out).expect("a message that reads writes back");
    assert_eq!(read.wire_len(), Ok(out.len()));
    assert_eq!(Message::read(0, &out), Ok(read));
    if let Body::DetailsReply { data, .. } | Body::ProfileData { data, .. } = read.body {
        profiles(data);
    }
});

/// Reads `data` as each profile's format, and checks that writing what it
/// read gives the same bytes. Bytes after a format are ignored.
fn profiles(data: &[u8]) {
    let same = |written: &[u8]| assert_eq!(data.get(..written.len()), Some(written));
    if let Ok(reply) = Channels::read(data) {
        same(&reply.to_bytes().expect("a count read fits 14 bits"));
    }
    if let Ok(details) = piano::Details::read(data) {
        same(&details.to_bytes().expect("details read write back"));
    }
    if let Ok(curve) = piano::Curve::read(data) {
        let mut out = Vec::new();
        curve.write(&mut out).expect("a curve read writes back");
        assert_eq!(curve.wire_len(), Ok(out.len()));
        same(&out);
    }
    if let Ok(details) = orchestral::Details::read(data) {
        same(&details.to_bytes().expect("details read write back"));
    }
    if let Ok(custom) = orchestral::Custom::read(data) {
        same(&custom.to_bytes().expect("details read write back"));
    }
    if let Ok(details) = drum_map::Details::read(data) {
        same(&details.to_bytes());
    }
    if let Ok(details) = mpe::Details::read(data) {
        same(&details.to_bytes());
    }
    if let Ok(response) = mpe::Response::read(data) {
        same(&response.to_bytes());
    }
    if let Ok(details) = drawbar_organ::Details::read(data) {
        same(&details.to_bytes());
    }
}
