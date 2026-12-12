//! Tests that reading a MIDI-CI message allocates nothing, and that writing
//! one into a buffer with room for it allocates nothing either.

hapto_testkit::install_alloc_gate!();

mod common;

use common::{bodies, bytes, message};
use hapto_ci::Message;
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
