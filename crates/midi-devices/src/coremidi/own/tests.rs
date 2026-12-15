//! Tests the app's own endpoint against CoreMIDI itself, on macOS 15 and
//! later, which CI's macOS runner has. A port of the app's client stands in
//! for another app, such as a DAW, on the endpoint's source and destination.
//! They check that:
//! - the list leaves the endpoint out, another app's list holds it, and it
//!   goes when it drops;
//! - another app discovers its name, product instance id, identity and
//!   function blocks, once, in the packets that the platform-neutral replies
//!   hold, so a reply of CoreMIDI's own would show as a second one;
//! - a Stream Configuration Request gets one notification;
//! - notes sent to the endpoint reach the app's input, with no UMP Stream
//!   message among them, and what the app sends reaches the other app as
//!   MIDI 2.0 on its group;
//! - a second endpoint with a product instance id that one has is refused;
//! - a second input on the endpoint is refused, and the first still reads;
//! - once the endpoint drops, an output open on it closes at its tick, its
//!   devices don't open, and a send on it finds it gone.

use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use hapto_testkit::sync::wait_until;
use hapto_ump::{Event, Packets};
use objc2_core_midi::MIDIEventList;

use super::super::client::{InputPort, OutputPort};
use super::super::endpoint::{Endpoint as Side, Protocol};
use super::super::events::{self, Outgoing};
use super::super::find;
use crate::backend_tests::read_until;
use crate::endpoint::stream::Replies;
use crate::{
    BlockDirection, Direction, EndpointError, EndpointInfo, FunctionBlock, Identity, Instant,
    OpenError, VirtualEndpoint, inputs, outputs,
};

/// Returns an endpoint named `name` whose product instance id is `id`, with a
/// block on group 1 and one that sends on group 3.
fn info(name: &str, id: &str) -> EndpointInfo {
    let identity = Identity {
        manufacturer: [0x7D, 0, 0],
        family: 0x48,
        model: 2,
        revision: [0, 1, 2, 3],
    };
    EndpointInfo::new(name, id, identity)
        .with_block(FunctionBlock::new(
            "Synth",
            0,
            1,
            BlockDirection::Bidirectional,
        ))
        .with_block(FunctionBlock::new(
            "Arpeggiator",
            2,
            1,
            BlockDirection::Output,
        ))
}

/// Makes the endpoint that `info` declares, which macOS 15 and later do, and
/// panics with the whole reason if CoreMIDI refuses it.
fn made(info: EndpointInfo) -> VirtualEndpoint {
    VirtualEndpoint::new(info).unwrap_or_else(|why| panic!("macOS 15 makes the endpoint: {why}"))
}

/// Another app on the endpoint: a port that reads its source, and one that
/// sends to its destination.
struct Peer {
    _reading: InputPort,
    sending: OutputPort,
    destination: Side,
    heard: Arc<Mutex<Vec<u32>>>,
}

impl Peer {
    fn new(endpoint: &VirtualEndpoint) -> Peer {
        let side = |direction| {
            let device = endpoint
                .others_devices_for_tests()
                .into_iter()
                .find(|device| device.direction() == direction)
                .expect("another app's list holds the endpoint");
            find(direction, device.id()).expect("its side is there")
        };
        let (source, destination) = (side(Direction::Input), side(Direction::Output));
        let heard = Arc::<Mutex<Vec<u32>>>::default();
        let hearing = Arc::clone(&heard);
        let reading = InputPort::connect(
            "the test's DAW",
            source,
            Protocol::Midi2,
            move |list: NonNull<MIDIEventList>| {
                let mut heard = hearing.lock().unwrap_or_else(PoisonError::into_inner);
                // SAFETY: CoreMIDI hands the block a whole list that lives
                // through the call.
                unsafe {
                    events::for_each_packet(list, |_, words| heard.extend_from_slice(words));
                }
            },
        )
        .expect("a port reads the endpoint");
        Peer {
            _reading: reading,
            sending: OutputPort::new("the test's DAW").expect("a port sends"),
            destination,
            heard,
        }
    }

    /// Sends `words`, whole MIDI 2.0 messages, now.
    fn send(&self, words: &[u32]) {
        let mut list = Outgoing::new(Protocol::Midi2);
        for event in Packets::new(words, 0).map(|packet| packet.expect("whole")) {
            list.push(0, &event.words[..event.message_type().words()]);
        }
        self.sending
            .send(self.destination, &list)
            .expect("CoreMIDI takes it");
    }

    /// Returns the words heard since the last call, once `done` accepts
    /// them.
    fn heard(&self, done: impl Fn(&[u32]) -> bool) -> Vec<u32> {
        let mut words = Vec::new();
        wait_until("the other app to hear it", || {
            words.extend(self.taken());
            done(&words)
        });
        words
    }

    /// Returns the words heard since the last call.
    fn taken(&self) -> Vec<u32> {
        std::mem::take(&mut *self.heard.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Returns the words of the replies that `info`'s endpoint sends to
/// `request`.
fn replies(info: &EndpointInfo, request: [u32; 4]) -> Vec<u32> {
    let mut words = Vec::new();
    Replies::new(info).answer(request, |packet| words.extend(packet));
    words
}

#[test]
fn the_list_leaves_the_endpoint_out_and_another_apps_holds_it_until_it_drops() {
    let endpoint = made(info("Hapto Own Listed", "hapto-own-listed"));
    let others = endpoint.others_devices_for_tests();
    let directions: Vec<Direction> = others.iter().map(crate::Device::direction).collect();
    assert_eq!(directions, [Direction::Input, Direction::Output]);
    assert!(
        super::super::list()
            .iter()
            .all(|device| !others.contains(device)),
        "the app's own list"
    );
    let ids: Vec<_> = others.iter().map(|device| device.id().clone()).collect();
    drop(endpoint);
    wait_until("the endpoint to go", || {
        ids.iter().all(|id| {
            [Direction::Input, Direction::Output]
                .iter()
                .all(|d| find(*d, id).is_none())
        })
    });
}

#[test]
fn another_app_discovers_the_endpoint_as_it_declares_itself_once() {
    let declared = info("Hapto Own Discovery", "hapto-own-discovery");
    let endpoint = made(declared.clone());
    let peer = Peer::new(&endpoint);
    for request in [[0xF000_0101, 0x1F, 0, 0], [0xF010_FF03, 0, 0, 0]] {
        peer.send(&request);
        let expected = replies(&declared, request);
        let heard = peer.heard(|heard| heard.len() >= expected.len());
        assert_eq!(heard, expected);
    }
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(peer.taken(), Vec::<u32>::new(), "one reply each");
}

#[test]
fn a_stream_configuration_request_gets_one_notification() {
    let endpoint = made(info("Hapto Own Configuration", "hapto-own-config"));
    let peer = Peer::new(&endpoint);
    peer.send(&[0xF005_0100, 0, 0, 0]);
    let heard = peer.heard(|heard| heard.len() >= 4);
    assert_eq!(heard, [0xF006_0200, 0, 0, 0]);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(peer.taken(), Vec::<u32>::new(), "one notification");
}

#[test]
fn notes_reach_the_apps_input_and_what_the_app_sends_reaches_the_other_app() {
    let endpoint = made(info("Hapto Own Notes", "hapto-own-notes"));
    let (mut ins, mut reader) = inputs(1024);
    let (mut outs, mut writer) = outputs(1024);
    ins.open(endpoint.input()).expect("the input opens");
    outs.open(endpoint.output()).expect("the output opens");
    let peer = Peer::new(&endpoint);
    // A request between two notes on group 3: the app reads the notes alone.
    let note = [0x4290_3C00, 0xC800_0000];
    let other = [0x4290_3E00, 0xC800_0000];
    peer.send(&[note[0], note[1], 0xF005_0200, 0, 0, 0, other[0], other[1]]);
    let read = read_until(&mut reader, |read| read.len() >= 2);
    let words: Vec<[u32; 2]> = read
        .iter()
        .map(|event| [event.words[0], event.words[1]])
        .collect();
    assert_eq!(words, [note, other]);
    assert_eq!(peer.heard(|heard| heard.len() >= 4), [0xF006_0200, 0, 0, 0]);
    // What the app sends goes out as it is, MIDI 2.0 on its group.
    let sent = [0x4190_4000, 0x8000_0000, 0, 0];
    writer.write(Instant::now(), 48_000.0, &[Event::new(0, sent)]);
    assert_eq!(peer.heard(|heard| heard.len() >= 2), sent[..2]);
    assert!(ins.close(endpoint.input().id()));
    assert!(outs.close(endpoint.output().id()));
}

#[test]
fn a_second_endpoint_with_a_product_instance_id_that_one_has_is_refused() {
    let _first = made(info("Hapto Own Twice", "hapto-own-twice"));
    assert_eq!(
        VirtualEndpoint::new(info("Hapto Own Twice", "hapto-own-twice")).err(),
        Some(EndpointError::Taken)
    );
    let _second = made(info("Hapto Own Twice", "hapto-own-twice-2"));
}

#[test]
fn a_second_input_on_the_endpoint_is_refused_and_the_first_still_reads() {
    let endpoint = made(info("Hapto Own One Input", "hapto-own-one-input"));
    let (mut first, mut reader) = inputs(1024);
    first.open(endpoint.input()).expect("the first input opens");
    let (mut second, _other) = inputs(1024);
    assert_eq!(second.open(endpoint.input()), Err(OpenError::InUse));
    let peer = Peer::new(&endpoint);
    let note = [0x4090_3C00, 0xC800_0000];
    peer.send(&note);
    let read = read_until(&mut reader, |read| !read.is_empty());
    assert_eq!(read[0].words[..2], note, "{read:?}");
}

#[test]
fn once_the_endpoint_drops_its_devices_dont_open_and_a_send_finds_it_gone() {
    let endpoint = made(info("Hapto Own Dropped", "hapto-own-dropped"));
    let (input, output) = (endpoint.input().clone(), endpoint.output().clone());
    let shared = super::find(output.id()).expect("the endpoint is the app's own");
    let (mut outs, _writer) = outputs(1024);
    outs.open(&output).expect("the output opens");
    drop(endpoint);
    // An output open on it closes at the next tick.
    wait_until("the output to close", || outs.tick() == [output.clone()]);
    let (mut ins, _reader) = inputs(1024);
    assert_eq!(ins.open(&input), Err(OpenError::Gone));
    assert_eq!(outs.open(&output), Err(OpenError::Gone));
    let mut list = Outgoing::new(Protocol::Midi2);
    list.push(0, &[0x4090_3C00, 0xC800_0000]);
    assert_eq!(shared.send(&list), Err(OpenError::Gone));
}
