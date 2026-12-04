//! Tests the output thread's own WinMM work without a device: packing a
//! message as WinMM takes it, the pieces a SysEx goes out in, and the second
//! try of a busy device.

use windows::Win32::Media::Audio::MIDIERR_NOTREADY;
use windows::Win32::Media::MMSYSERR_NOERROR;

use super::*;

#[test]
fn a_message_is_packed_its_status_in_the_low_byte() {
    assert_eq!(pack(&[0x90, 0x3C, 0x7F]), 0x007F_3C90);
    assert_eq!(pack(&[0xC0, 0x05]), 0x0000_05C0);
    assert_eq!(pack(&[0xF8]), 0x0000_00F8);
}

#[test]
fn a_long_sysex_goes_out_in_pieces_and_a_short_one_in_one() {
    let ranges: Vec<_> = pieces(900).collect();
    assert_eq!(ranges, [0..256, 256..512, 512..768, 768..900]);
    let short: Vec<_> = pieces(4).map(|range| (range.start, range.end)).collect();
    assert_eq!(short, [(0, 4)]);
    assert_eq!(pieces(0).count(), 0);
}

#[test]
fn a_device_busy_with_other_data_is_sent_a_message_once_more() {
    let mut answers = [MIDIERR_NOTREADY, MMSYSERR_NOERROR].into_iter();
    let mut calls = 0;
    let sent = again_if_busy(|| {
        calls += 1;
        answers.next().expect("two answers")
    });
    assert_eq!((sent, calls), (MMSYSERR_NOERROR, 2));
    // Busy twice is a refusal, which the output counts.
    let mut calls = 0;
    let sent = again_if_busy(|| {
        calls += 1;
        MIDIERR_NOTREADY
    });
    assert_eq!((sent, calls), (MIDIERR_NOTREADY, 2));
}
