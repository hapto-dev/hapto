//! Fuzzes reading a MIDI-CI message from a SysEx's bytes, as a responder reads
//! what a device sends it. It checks these properties:
//! - Nothing panics.
//! - A message that reads writes back, to as many bytes as `wire_len` says.
//! - What it writes reads again as the same message.
#![no_main]

use hapto_ci::Message;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(read) = Message::read(0, data) else {
        return;
    };
    let mut out = Vec::new();
    read.write(&mut out).expect("a message that reads writes back");
    assert_eq!(read.wire_len(), Ok(out.len()));
    assert_eq!(Message::read(0, &out), Ok(read));
});
