//! Tests the callback's reading with the messages that WinMM sends, so no
//! device is needed.

use windows::Win32::Media::{MMSYSERR_ALLOCATED, MMSYSERR_BADDEVICEID, MMSYSERR_NOMEM};

use super::super::refusal;
use super::*;
use crate::ring::{Consumer, ring};

/// Well after every stamp the tests use, so none is clamped.
const LATER: Instant = Instant::from_nanos(10_000_000_000);

/// Hands `shared` a WinMM message that came by [`LATER`].
fn message(shared: &Shared, message: u32, first: usize, second: usize) {
    shared.message(message, first, second, LATER);
}

fn shared() -> (Shared, Consumer) {
    let (producer, consumer) = ring(16);
    let wake = EventHandle::new().expect("an event");
    let shared = Shared::new(producer, wake);
    // The device started at one second.
    shared.started.store(1_000_000_000, Ordering::Release);
    (shared, consumer)
}

/// Returns each packet's time in the ring, in milliseconds, and its first
/// two words.
fn taken(consumer: &mut Consumer) -> Vec<(u64, [u32; 2])> {
    let mut taken = Vec::new();
    while let Some(entry) = consumer.pop() {
        let [first, second, ..] = entry.words;
        taken.push((entry.at.nanos() / 1_000_000, [first, second]));
    }
    taken
}

/// Hands back a SysEx buffer as the driver does, with `bytes` recorded, at
/// `index` among the input's buffers.
fn long_data(shared: &Shared, bytes: &mut [u8], index: usize, millis: usize) {
    let header = MIDIHDR {
        lpData: PSTR(bytes.as_mut_ptr()),
        dwBufferLength: bytes.len() as u32,
        dwBytesRecorded: bytes.len() as u32,
        dwUser: index,
        ..MIDIHDR::default()
    };
    message(
        shared,
        MM_MIM_LONGDATA,
        (&raw const header) as usize,
        millis,
    );
}

#[test]
fn a_short_message_is_read_into_a_packet_stamped_from_the_start() {
    let (shared, mut consumer) = shared();
    message(&shared, MM_MIM_DATA, 0x007F_3C90, 5);
    // A clock is one byte and a program change two, so the rest of the word
    // isn't read.
    message(&shared, MM_MIM_DATA, 0x00AA_BBF8, 6);
    message(&shared, MM_MIM_DATA, 0x00AA_05C1, 7);
    assert_eq!(
        taken(&mut consumer),
        [
            (1005, [0x2090_3C7F, 0]),
            (1006, [0x10F8_0000, 0]),
            (1007, [0x20C1_0500, 0])
        ]
    );
}

#[test]
fn a_sysex_buffer_is_read_and_marked_to_be_handed_back() {
    let (shared, mut consumer) = shared();
    let mut identity = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];
    long_data(&shared, &mut identity, 3, 9);
    assert_eq!(taken(&mut consumer), [(1009, [0x3004_7E7F, 0x0601_0000])]);
    let marked: Vec<bool> = shared
        .returned
        .iter()
        .map(|flag| flag.load(Ordering::Acquire))
        .collect();
    assert!(marked[3] && marked.iter().filter(|&&marked| marked).count() == 1);
}

#[test]
fn a_sysex_across_buffers_reads_as_one() {
    let (shared, mut consumer) = shared();
    let mut first = [0xF0, 1, 2, 3, 4];
    let mut second = [5, 6, 7, 0xF7];
    long_data(&shared, &mut first, 0, 1);
    long_data(&shared, &mut second, 1, 2);
    // A Start of six bytes, once the seventh shows that more follows, then
    // the End.
    assert_eq!(
        taken(&mut consumer),
        [(1002, [0x3016_0102, 0x0304_0506]), (1002, [0x3031_0700, 0])]
    );
}

#[test]
fn an_error_drops_what_came_of_a_sysex() {
    let (shared, mut consumer) = shared();
    let mut cut = [0xF0, 1, 2];
    long_data(&shared, &mut cut, 0, 1);
    message(&shared, MM_MIM_ERROR, 0, 2);
    let mut rest = [3, 0xF7];
    long_data(&shared, &mut rest, 1, 3);
    assert_eq!(taken(&mut consumer), []);
}

#[test]
fn while_closing_nothing_is_read_or_handed_back() {
    let (shared, mut consumer) = shared();
    shared.closing.store(true, Ordering::Release);
    message(&shared, MM_MIM_DATA, 0x007F_3C90, 1);
    let mut identity = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];
    long_data(&shared, &mut identity, 0, 2);
    assert_eq!(taken(&mut consumer), []);
    assert!(!shared.returned[0].load(Ordering::Acquire));
    message(&shared, MM_MIM_CLOSE, 0, 0);
    assert!(
        !shared.closed.load(Ordering::Acquire),
        "the input closed it"
    );
}

#[test]
fn a_refused_close_takes_the_ring_back_from_what_the_driver_still_holds() {
    let (shared, mut consumer) = shared();
    let shared = Arc::new(shared);
    // What WinMM keeps once it refuses the close, as it does for a device
    // that was unplugged while open.
    let driver = Arc::clone(&shared);
    shared.closing.store(true, Ordering::SeqCst);
    let mut producer = shared.take_producer().expect("the ring's producer");
    // A callback that saw no close before the producer was taken reads
    // nothing into the ring.
    driver.read(LATER, &[0x90, 0x3C, 0x7F]);
    driver.cut(LATER);
    assert_eq!(taken(&mut consumer), []);
    // The producer still writes the close's mark, which ends the notes.
    producer.close(LATER);
    assert!(consumer.pop().is_some_and(|entry| entry.mark.is_close()));
}

#[test]
fn a_close_the_input_did_not_ask_for_means_the_device_left() {
    let (shared, _consumer) = shared();
    message(&shared, MM_MIM_CLOSE, 0, 0);
    assert!(shared.closed.load(Ordering::Acquire));
}

#[test]
fn a_stamp_ahead_of_the_clock_is_read_as_now() {
    let (shared, mut consumer) = shared();
    // Stamped 3 s after the device started, but the callback's clock read
    // 1.5 s.
    let now = Instant::from_nanos(1_500_000_000);
    shared.message(MM_MIM_DATA, 0x007F_3C90, 3_000, now);
    shared.message(MM_MIM_DATA, 0x007F_3E90, 400, now);
    assert_eq!(
        taken(&mut consumer),
        [(1500, [0x2090_3C7F, 0]), (1400, [0x2090_3E7F, 0])]
    );
}

#[test]
fn a_refusal_names_what_the_system_said() {
    assert_eq!(refusal(MMSYSERR_ALLOCATED), OpenError::InUse);
    assert_eq!(refusal(MMSYSERR_BADDEVICEID), OpenError::Gone);
    assert_eq!(refusal(MMSYSERR_NODRIVER), OpenError::Gone);
    assert_eq!(refusal(MMSYSERR_NOMEM), OpenError::NoMemory);
    assert_eq!(refusal(11), OpenError::System(11));
}

#[test]
fn an_input_whose_handle_is_refused_counts_as_left() {
    let (shared, _consumer) = shared();
    let (shared, buffers) = (&shared, Buffers::new());
    std::thread::scope(|scope| {
        // No device has this handle, so WinMM refuses it, as it refuses the
        // handle of a device that left.
        scope.spawn(move || hand_back(Handle(HMIDIIN::default()), buffers, shared));
        let start = std::time::Instant::now();
        while !shared.has_left() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        // Ends the thread, whatever it found.
        shared.closing.store(true, Ordering::SeqCst);
        shared.wake.set();
    });
    // SAFETY: no device ever got these buffers, and the thread has ended.
    unsafe { buffers.free() };
    assert!(shared.has_left());
}
