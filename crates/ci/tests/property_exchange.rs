//! Tests of Property Exchange between the responder and the initiator:
//! - The Reply to Discovery announces it, and the capabilities inquiry gets
//!   the responder's requests at once and version 0.0.
//! - A Get of each resource is chunked to the initiator's largest SysEx, at
//!   the least that any device and any initiator of Property Exchange may
//!   announce and at a large one, and joined again whole. A Get of more data
//!   than the configuration's `max_data` gets status 413 without data.
//! - The initiator joins chunks whose count is unknown, and fails a reply
//!   that ends early or comes out of order, with NAK 0x21 to the device.
//! - The responder sends NAK 0x21 for a Set's chunk out of order, and status
//!   343 past its requests at once. The initiator never has more requests
//!   under way than the device takes.
//! - zlib with Mcoded7 each way, and a reply that would inflate past the
//!   initiator's cap.
//! - The timeouts, on a clock that the test sets, with an ACK's Timeout Wait
//!   and a Notify of status 100.
//! - A subscription to `ChannelList` from start to end, which follows a profile
//!   turned off, and the subscriptions that the responder refuses.
//! - An Invalidate MUID of either side ends a subscription and a Set under
//!   way.
//! - The responder sends a notify to an initiator that takes one request at
//!   a time only after the last one's reply. An ACK of another branch gives
//!   the initiator's request no longer, and the initiator caps data that
//!   comes as it is and encodes a Set as its header names.
//! - A responder without Property Exchange refuses it, as before.

#![cfg(feature = "pe")]

mod common;

use core::time::Duration;

use common::pe::{Link, chunks, pe_config, pe_rig, set_chunks};
use common::rig::{Rig, TestDevice, identity, read};
use common::{PIANO, daw};
use hapto_ci::property::{CHUNK_OVERHEAD, Command, DataError, Encoding, Header, status};
use hapto_ci::{
    Acknowledgement, Address, Body, Categories, Message, Muid, PropertyCapabilities, PropertyChunk,
    PropertyError, PropertyEvent, PropertyFailure, PropertyRequest, ack, nak,
};
use serde_json::{Value, json};

const GET_REPLY: u8 = 0x35;
const SET_REPLY: u8 = 0x37;
const SUBSCRIPTION: u8 = 0x38;

/// Returns the header line of `header`.
fn line(header: &Header) -> Vec<u8> {
    let mut bytes = Vec::new();
    header.write(&mut bytes);
    bytes
}

/// Returns a message from the initiator of `link` to its responder.
fn to_responder<'a>(link: &Link, body: Body<'a>) -> Message<'a> {
    Message::new(
        0,
        Address::FunctionBlock,
        link.initiator.muid(),
        link.device(),
        body,
    )
}

/// Sends `body` from the initiator of `link` to its responder alone, and
/// returns what the responder sent back.
fn send(link: &mut Link, body: Body<'_>) -> common::rig::Sent {
    let message = to_responder(link, body);
    link.rig.send(message)
}

/// Returns the header of the one reply in `sent`, with its Sub-ID#2.
fn reply_header(sent: &common::rig::Sent) -> (u8, Header) {
    let found = chunks(sent);
    let [(sub_id, _, chunk, _)] = found.as_slice() else {
        panic!("not one reply: {found:?}");
    };
    (*sub_id, Header::read(chunk.header).expect("a header"))
}

/// Returns the NAK in `sent`.
fn the_nak(sent: &common::rig::Sent) -> Acknowledgement<'_> {
    let messages = read(sent);
    let [message] = messages.as_slice() else {
        panic!("not one message: {messages:?}");
    };
    let Body::Nak(refusal) = message.body else {
        panic!("not a NAK: {message:?}");
    };
    refusal
}

#[test]
fn the_reply_to_discovery_announces_property_exchange_and_the_capabilities_follow() {
    let mut rig = pe_rig(TestDevice::piano());
    let discovery = rig.to_responder(
        Address::FunctionBlock,
        Body::Discovery(common::rig::announced(4096, 0)),
    );
    let discovery = Message {
        destination: Muid::BROADCAST,
        ..discovery
    };
    let messages = rig.send(discovery);
    let Body::DiscoveryReply { device, .. } = read(&messages)[0].body else {
        panic!("not a Reply to Discovery");
    };
    assert!(device.categories.contains(Categories::PROPERTY_EXCHANGE));
    assert!(device.categories.contains(Categories::PROFILES));

    let ours = PropertyCapabilities {
        requests: 2,
        major: 0,
        minor: 0,
    };
    let sent = rig.send(rig.to_responder(Address::FunctionBlock, Body::PropertyCapabilities(ours)));
    let reply = read(&sent);
    assert_eq!(
        reply[0].body,
        Body::PropertyCapabilitiesReply(PropertyCapabilities {
            requests: 4,
            major: 0,
            minor: 0
        })
    );
    assert_eq!(reply[0].address, Address::FunctionBlock);
}

#[test]
fn each_resource_comes_whole_through_chunks_at_the_least_and_a_large_largest_sysex() {
    let mut device = TestDevice::piano();
    // Every profile on, so `ChannelList` is as long as it gets.
    for offer in &mut device.offers {
        offer.on = true;
    }
    let mut whole = Link::new(pe_rig(device), 4096);
    let mut expected = Vec::new();
    for resource in ["ResourceList", "DeviceInfo", "ChannelList"] {
        let (header, data) = whole.get(resource);
        assert_eq!(header.status, Some(status::OK));
        let sent = chunks(&whole.from_responder);
        assert_eq!(sent.len(), 1, "{resource} in one chunk at 4096 bytes");
        expected.push(data);
    }
    // 128 bytes is the least that any MIDI-CI device takes, and 512 the
    // least that an initiator of Property Exchange may announce.
    for max_sysex in [128, 512] {
        let mut link = Link::new(
            pe_rig(TestDevice {
                offers: whole.rig.device.offers.clone(),
                ..TestDevice::default()
            }),
            max_sysex,
        );
        for (resource, expected) in ["ResourceList", "DeviceInfo", "ChannelList"]
            .iter()
            .zip(&expected)
        {
            let (header, data) = link.get(resource);
            assert_eq!(header.status, Some(status::OK), "{resource}");
            assert_eq!(&data, expected, "{resource} at {max_sysex} bytes");
            let sent = chunks(&link.from_responder);
            let count = u16::try_from(sent.len()).expect("a count");
            for (index, (sub_id, to, chunk, len)) in sent.iter().enumerate() {
                assert_eq!((*sub_id, *to), (GET_REPLY, link.initiator.muid()));
                assert!(*len <= max_sysex as usize, "{len} bytes past {max_sysex}");
                assert_eq!(chunk.chunks, count);
                assert_eq!(usize::from(chunk.chunk), index + 1);
                assert_eq!(
                    chunk.header.is_empty(),
                    index > 0,
                    "the header in the first chunk only"
                );
            }
            if max_sysex == 128 && *resource == "DeviceInfo" {
                assert!(count > 1, "{resource} needs chunks at 128 bytes");
            }
        }
    }
}

#[test]
fn chunks_fill_each_message_to_the_byte() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 128);
    link.get("DeviceInfo");
    let sent = chunks(&link.from_responder);
    let (last, full) = sent.split_last().expect("chunks");
    for (_, _, chunk, len) in full {
        assert_eq!(*len, 128);
        assert_eq!(*len, CHUNK_OVERHEAD + chunk.header.len() + chunk.data.len());
    }
    assert!(last.3 <= 128);
}

#[test]
fn a_get_of_more_data_than_max_data_gets_status_413_without_data() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let (_, expected) = link.get("DeviceInfo");
    let size: usize = chunks(&link.from_responder)
        .iter()
        .map(|(_, _, chunk, _)| chunk.data.len())
        .sum();
    for (most, fits) in [(size, true), (size - 1, false)] {
        let mut config = pe_config();
        if let Some(pe) = &mut config.property_exchange {
            pe.max_data = Some(most);
        }
        let mut link = Link::new(Rig::with(config, TestDevice::piano()), 4096);
        let (header, data) = link.get("DeviceInfo");
        if fits {
            assert_eq!((header.status, &data), (Some(status::OK), &expected));
        } else {
            assert_eq!(
                (header.status, data),
                (Some(status::PAYLOAD_TOO_LARGE), Value::Null)
            );
            let sent = chunks(&link.from_responder);
            assert!(sent.iter().all(|(_, _, chunk, _)| chunk.data.is_empty()));
        }
    }
}

/// A device that replies to the initiator's Get with chunks that a test
/// writes.
fn initiator_with_get() -> (Link, u8) {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let device = link.device();
    let mut sent = Vec::new();
    let request = link
        .initiator
        .get(
            0,
            device,
            &Header::request("DeviceInfo"),
            &mut |group, bytes: &[u8]| {
                sent.push((group, bytes.to_vec()));
            },
        )
        .expect("room");
    (link, request)
}

/// Passes chunks of a reply from the link's responder's MUID to its
/// initiator, and returns what the initiator sent back.
fn reply_with(link: &mut Link, chunks: &[PropertyChunk<'_>]) -> common::rig::Sent {
    let device = link.device();
    let to = link.initiator.muid();
    let mut back = Vec::new();
    for chunk in chunks {
        let message = Message::new(
            0,
            Address::FunctionBlock,
            device,
            to,
            Body::PropertyGetReply(*chunk),
        );
        let mut bytes = Vec::new();
        message.write(&mut bytes).expect("a chunk");
        link.initiator
            .receive(0, &bytes, &mut |group, bytes: &[u8]| {
                back.push((group, bytes.to_vec()))
            });
    }
    back
}

#[test]
fn the_initiator_joins_chunks_whose_count_comes_only_with_the_last() {
    let (mut link, request) = initiator_with_get();
    let header = line(&Header::reply(status::OK));
    let parts: [&[u8]; 3] = [b"[{\"a\"", b":1},", b"{\"b\":2}]"];
    let chunks: Vec<PropertyChunk<'_>> = parts
        .iter()
        .enumerate()
        .map(|(index, data)| PropertyChunk {
            request,
            header: if index == 0 { &header } else { b"" },
            // Unknown until the last chunk, which gives its own number.
            chunks: if index == 2 { 3 } else { 0 },
            chunk: u16::try_from(index + 1).expect("a number"),
            data,
        })
        .collect();
    assert!(reply_with(&mut link, &chunks).is_empty());
    let reply = link.reply();
    assert_eq!(
        serde_json::from_slice::<Value>(&reply.data).expect("JSON"),
        json!([{"a": 1}, {"b": 2}])
    );
    assert_eq!((reply.request, reply.kind), (request, PropertyRequest::Get));
}

#[test]
fn a_reply_that_ends_early_or_out_of_order_fails() {
    let header = line(&Header::reply(status::OK));
    // A last chunk numbered 0 says that the data is bad.
    let (mut link, request) = initiator_with_get();
    let first = PropertyChunk {
        request,
        header: &header,
        chunks: 3,
        chunk: 1,
        data: b"[",
    };
    let bad = PropertyChunk {
        request,
        header: b"",
        chunks: 3,
        chunk: 0,
        data: b"",
    };
    assert!(reply_with(&mut link, &[first, bad]).is_empty());
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Failed {
            failure: PropertyFailure::Incomplete,
            ..
        }]
    ));
    // Chunk 3 after chunk 1 is out of order, which the device hears of in a
    // NAK that names the Get.
    let (mut link, request) = initiator_with_get();
    let third = PropertyChunk {
        request,
        header: b"",
        chunks: 3,
        chunk: 3,
        data: b"]",
    };
    let back = reply_with(&mut link, &[first.with_request(request), third]);
    let refusal = the_nak(&back);
    assert_eq!(
        (refusal.original, refusal.status, refusal.details),
        (0x34, nak::OUT_OF_SEQUENCE, [request, 3, 0, 0, 0])
    );
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Failed {
            failure: PropertyFailure::OutOfSequence,
            ..
        }]
    ));
    // A reply that starts at chunk 2 is out of order too.
    let (mut link, request) = initiator_with_get();
    let second = PropertyChunk {
        request,
        header: &header,
        chunks: 2,
        chunk: 2,
        data: b"[]",
    };
    assert_eq!(
        the_nak(&reply_with(&mut link, &[second])).status,
        nak::OUT_OF_SEQUENCE
    );
}

/// Sets a chunk's request id.
trait WithRequest {
    fn with_request(self, request: u8) -> Self;
}

impl WithRequest for PropertyChunk<'_> {
    fn with_request(self, request: u8) -> Self {
        PropertyChunk { request, ..self }
    }
}

#[test]
fn a_set_s_chunk_out_of_order_gets_nak_0x21_and_ends_the_set() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let header = line(&Header::request("X-Notes"));
    let data = [b'a'; 30];
    let parts = set_chunks(5, &header, &data, 10);
    assert!(send(&mut link, Body::PropertySet(parts[0])).is_empty());
    // Chunk 3 where chunk 2 belongs.
    let sent = send(&mut link, Body::PropertySet(parts[2]));
    let refusal = the_nak(&sent);
    assert_eq!(
        (refusal.original, refusal.status, refusal.details),
        (0x36, nak::OUT_OF_SEQUENCE, [5, 3, 0, 0, 0])
    );
    // The Set has ended, so its next chunk belongs to nothing.
    let sent = send(&mut link, Body::PropertySet(parts[1]));
    assert_eq!(the_nak(&sent).details, [5, 2, 0, 0, 0]);
}

#[test]
fn a_set_of_several_chunks_gets_its_reply_after_the_last() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    for (resource, expected) in [
        ("DeviceInfo", status::NOT_ALLOWED),
        ("X-Notes", status::NOT_FOUND),
    ] {
        let header = line(&Header::request(resource));
        let data = [b'1'; 25];
        let parts = set_chunks(6, &header, &data, 10);
        assert!(send(&mut link, Body::PropertySet(parts[0])).is_empty());
        assert!(send(&mut link, Body::PropertySet(parts[1])).is_empty());
        let sent = send(&mut link, Body::PropertySet(parts[2]));
        let (sub_id, reply) = reply_header(&sent);
        assert_eq!(
            (sub_id, reply.status),
            (SET_REPLY, Some(expected)),
            "{resource}"
        );
        assert!(reply.message.is_some());
    }
}

#[test]
fn the_responder_takes_its_requests_at_once_and_refuses_one_more_with_status_343() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let header = line(&Header::request("DeviceInfo"));
    let data = [b'1'; 20];
    for request in 0..4 {
        let parts = set_chunks(request, &header, &data, 10);
        assert!(send(&mut link, Body::PropertySet(parts[0])).is_empty());
    }
    let parts = set_chunks(4, &header, &data, 10);
    let sent = send(&mut link, Body::PropertySet(parts[0]));
    assert_eq!(
        reply_header(&sent).1.status,
        Some(status::TOO_MANY_REQUESTS)
    );
    // Another initiator has room of its own.
    let other = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        link.device(),
        Body::PropertySet(parts[0]),
    );
    assert!(link.rig.send(other).is_empty());
}

#[test]
fn the_initiator_never_has_more_requests_under_way_than_the_device_takes() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let device = link.device();
    let mut out = |_: u8, _: &[u8]| {};
    // The device announced 4.
    let ids: Vec<u8> = (0..4)
        .map(|_| {
            link.initiator
                .get(0, device, &Header::request("DeviceInfo"), &mut out)
                .expect("room")
        })
        .collect();
    assert_eq!(ids, [0, 1, 2, 3]);
    assert_eq!(
        link.initiator
            .get(0, device, &Header::request("DeviceInfo"), &mut out),
        Err(PropertyError::Busy)
    );
    // A device that never replied to the capabilities inquiry takes one.
    let stranger = Muid::from_random(0x5EED_0077);
    link.initiator
        .get(0, stranger, &Header::request("DeviceInfo"), &mut out)
        .expect("room");
    assert_eq!(
        link.initiator
            .get(0, stranger, &Header::request("DeviceInfo"), &mut out),
        Err(PropertyError::Busy)
    );
}

#[test]
fn zlib_with_mcoded7_carries_a_get_and_the_initiator_caps_what_it_inflates() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 512);
    let (plain, expected) = link.get("DeviceInfo");
    assert_eq!(plain.mutual_encoding, None);
    for encoding in [Encoding::Mcoded7, Encoding::ZlibMcoded7] {
        let device = link.device();
        let mut get = Header::request("DeviceInfo");
        get.mutual_encoding = Some(encoding);
        link.run(|initiator, out| {
            initiator.get(0, device, &get, out).expect("room");
        });
        let reply = link.reply();
        assert_eq!(reply.header.mutual_encoding, Some(encoding));
        assert_eq!(
            serde_json::from_slice::<Value>(&reply.data).expect("JSON"),
            expected
        );
    }
    // `DeviceInfo` is a few hundred bytes, which a cap of 64 refuses.
    link.initiator.set_data_cap(64);
    let device = link.device();
    let mut get = Header::request("DeviceInfo");
    get.mutual_encoding = Some(Encoding::ZlibMcoded7);
    link.run(|initiator, out| {
        initiator.get(0, device, &get, out).expect("room");
    });
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Failed {
            failure: PropertyFailure::Data(DataError::TooLarge),
            ..
        }]
    ));
}

#[test]
fn a_get_names_an_encoding_that_the_common_rules_define_or_gets_status_415() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let header = br#"{"resource":"DeviceInfo","mutualEncoding":"gzip"}"#;
    let get = PropertyChunk {
        request: 1,
        header,
        chunks: 1,
        chunk: 1,
        data: b"",
    };
    let sent = send(&mut link, Body::PropertyGet(get));
    assert_eq!(
        reply_header(&sent).1.status,
        Some(status::UNSUPPORTED_ENCODING)
    );
}

#[test]
fn a_set_that_stops_ends_after_three_seconds_unless_the_initiator_asks_for_longer() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    link.set_time(Duration::from_secs(10));
    let header = line(&Header::request("DeviceInfo"));
    let data = [b'1'; 30];
    let parts = set_chunks(2, &header, &data, 10);
    send(&mut link, Body::PropertySet(parts[0]));
    link.set_time(Duration::from_millis(12_999));
    assert!(link.rig.tick().is_empty());
    // A Timeout Wait of 1.5 seconds.
    let wait = Acknowledgement {
        original: 0x36,
        status: ack::TIMEOUT_WAIT,
        status_data: 15,
        details: [2, 1, 0, 0, 0],
        text: b"",
    };
    assert!(send(&mut link, Body::Ack(wait)).is_empty());
    link.set_time(Duration::from_millis(14_499));
    assert!(link.rig.tick().is_empty());
    link.set_time(Duration::from_millis(14_500));
    let sent = link.rig.tick();
    let refusal = the_nak(&sent);
    assert_eq!(
        (refusal.original, refusal.status, refusal.details),
        (0x36, nak::TIMEOUT, [2, 1, 0, 0, 0])
    );
    // A Notify of status 100 gives a Set three seconds more.
    let parts = set_chunks(3, &header, &data, 10);
    send(&mut link, Body::PropertySet(parts[0]));
    link.set_time(Duration::from_millis(17_000));
    let notify = line(&Header::reply(100));
    let notify = PropertyChunk {
        request: 3,
        header: &notify,
        chunks: 1,
        chunk: 1,
        data: b"",
    };
    assert!(send(&mut link, Body::Notify(notify)).is_empty());
    link.set_time(Duration::from_millis(20_499));
    assert!(link.rig.tick().is_empty());
    link.set_time(Duration::from_millis(20_500));
    assert_eq!(the_nak(&link.rig.tick()).details[0], 3);
}

#[test]
fn a_request_without_a_reply_ends_after_three_seconds_and_the_device_hears() {
    let (mut link, request) = initiator_with_get();
    let mut back = Vec::new();
    link.initiator.set_time(Duration::from_millis(2_999));
    link.initiator
        .tick(&mut |group, bytes: &[u8]| back.push((group, bytes.to_vec())));
    assert!(back.is_empty() && link.events().is_empty());
    // The device asks for 0.5 seconds more.
    let device = link.device();
    let wait = Acknowledgement {
        original: 0x34,
        status: ack::TIMEOUT_WAIT,
        status_data: 5,
        details: [request, 0, 0, 0, 0],
        text: b"",
    };
    let message = Message::new(
        0,
        Address::FunctionBlock,
        device,
        link.initiator.muid(),
        Body::Ack(wait),
    );
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("an ACK");
    link.initiator.receive(0, &bytes, &mut |_, _: &[u8]| {});
    link.initiator.set_time(Duration::from_millis(3_499));
    link.initiator
        .tick(&mut |group, bytes: &[u8]| back.push((group, bytes.to_vec())));
    assert!(back.is_empty());
    link.initiator.set_time(Duration::from_millis(3_500));
    link.initiator
        .tick(&mut |group, bytes: &[u8]| back.push((group, bytes.to_vec())));
    let refusal = the_nak(&back);
    assert_eq!(
        (refusal.original, refusal.status, refusal.details[0]),
        (0x34, nak::TIMEOUT, request)
    );
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Failed {
            failure: PropertyFailure::Timeout,
            kind: PropertyRequest::Get,
            ..
        }]
    ));
}

#[test]
fn a_subscription_to_channel_list_follows_a_profile_turned_off_until_it_ends() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let device = link.device();
    link.run(|initiator, out| {
        initiator
            .subscribe(0, device, &Header::request("ChannelList"), out)
            .expect("room");
    });
    let reply = link.reply();
    assert_eq!(
        (reply.kind, reply.header.status),
        (PropertyRequest::Subscription, Some(status::OK))
    );
    let id = reply.header.subscribe_id.expect("a subscription id");
    assert!(
        id.len() <= 8
            && id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
    );
    assert!(link.tick().is_empty(), "nothing changed");

    // The piano turns its profile off itself.
    link.rig.device.offers[0].on = false;
    let sent = link.tick();
    let notify = chunks(&sent);
    let (sub_id, to, chunk, _) = notify
        .iter()
        .find(|found| found.0 == SUBSCRIPTION)
        .expect("a notify");
    assert_eq!((*sub_id, *to), (SUBSCRIPTION, link.initiator.muid()));
    let header = Header::read(chunk.header).expect("a header");
    assert_eq!(
        (header.command, header.subscribe_id.as_deref()),
        (Some(Command::Notify), Some(id.as_str()))
    );
    // The initiator replied, and hands the update out.
    let replied = chunks(&link.from_initiator);
    assert!(replied.iter().any(|(sub_id, _, chunk, _)| *sub_id == 0x39
        && Header::read(chunk.header).expect("a header").status == Some(status::OK)));
    let events = link.events();
    let [PropertyEvent::Update(update)] = events.as_slice() else {
        panic!("not one update: {events:?}");
    };
    assert_eq!(update.header.command, Some(Command::Notify));
    // A notify asks for a Get, which shows the change.
    assert_eq!(link.get("ChannelList").1, json!([]));

    link.run(|initiator, out| {
        initiator
            .end_subscription(0, device, &id, out)
            .expect("room");
    });
    assert_eq!(link.reply().header.status, Some(status::OK));
    link.rig.device.offers[0].on = true;
    assert!(chunks(&link.tick()).is_empty(), "no subscriber is left");
}

#[test]
fn a_set_profile_on_reaches_a_subscriber_at_the_next_tick() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let device = link.device();
    link.run(|initiator, out| {
        initiator
            .subscribe(0, device, &Header::request("ChannelList"), out)
            .expect("room");
    });
    link.events();
    let on = Body::SetProfileOn {
        profile: common::MPE,
        channels: 4,
    };
    let message = Message::new(0, Address::Channel(1), link.initiator.muid(), device, on);
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    link.pass(vec![(0, bytes)]);
    link.tick();
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Update(_)]
    ));
    let (_, list) = link.get("ChannelList");
    assert_eq!(
        list,
        json!([
            {"title": "Channel 1", "channel": 1},
            {"title": "Channels 2 to 5", "channel": 2, "clusterChannelStart": 3, "clusterLength": 3, "clusterType": "profile"},
        ])
    );
}

#[test]
fn the_responder_refuses_a_subscription_that_it_can_t_keep() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let device = link.device();
    for (resource, expected) in [
        ("DeviceInfo", status::NOT_ALLOWED),
        ("ResourceList", status::NOT_ALLOWED),
        ("X-Notes", status::NOT_FOUND),
    ] {
        link.run(|initiator, out| {
            initiator
                .subscribe(0, device, &Header::request(resource), out)
                .expect("room");
        });
        assert_eq!(link.reply().header.status, Some(expected), "{resource}");
    }
    link.run(|initiator, out| {
        initiator
            .end_subscription(0, device, "sub9", out)
            .expect("room");
    });
    assert_eq!(link.reply().header.status, Some(status::NOT_FOUND));
    // An initiator sends only start and end.
    let mut full = Header::subscription(Command::Full);
    full.subscribe_id = Some("sub1".into());
    let full = line(&full);
    let chunk = PropertyChunk {
        request: 9,
        header: &full,
        chunks: 1,
        chunk: 1,
        data: b"",
    };
    let sent = send(&mut link, Body::Subscription(chunk));
    assert_eq!(reply_header(&sent).1.status, Some(status::BAD_REQUEST));
}

#[test]
fn an_invalidate_muid_of_either_side_ends_subscriptions_and_sets_under_way() {
    // From the initiator, or from the broadcast MUID, which some initiators
    // send it from.
    let sources = [daw(), Muid::BROADCAST];
    for (whose, source) in ["initiator", "responder"]
        .into_iter()
        .flat_map(|whose| sources.map(|source| (whose, source)))
    {
        let whose = &format!("{whose} from {:07X}", source.value());
        let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
        let device = link.device();
        link.run(|initiator, out| {
            initiator
                .subscribe(0, device, &Header::request("ChannelList"), out)
                .expect("room");
        });
        link.events();
        let header = line(&Header::request("DeviceInfo"));
        let data = [b'1'; 20];
        let parts = set_chunks(7, &header, &data, 10);
        send(&mut link, Body::PropertySet(parts[0]));
        let target = if whose.starts_with("initiator") {
            link.initiator.muid()
        } else {
            device
        };
        let invalidate = Message::new(
            0,
            Address::FunctionBlock,
            source,
            Muid::BROADCAST,
            Body::InvalidateMuid { target },
        );
        link.rig.send(invalidate);
        link.rig.device.offers[0].on = false;
        assert!(chunks(&link.rig.tick()).is_empty(), "{whose}: no notify");
        // A responder with a new MUID ignores the old one's messages.
        if whose.starts_with("initiator") {
            let sent = send(&mut link, Body::PropertySet(parts[1]));
            assert_eq!(
                the_nak(&sent).status,
                nak::OUT_OF_SEQUENCE,
                "{whose}: the Set ended"
            );
        } else {
            assert_ne!(link.rig.responder.muid(), device);
        }
    }
}

#[test]
fn an_invalidate_muid_ends_the_initiator_s_requests_to_the_device() {
    let (mut link, request) = initiator_with_get();
    let device = link.device();
    let invalidate = Message::new(
        0,
        Address::FunctionBlock,
        device,
        Muid::BROADCAST,
        Body::InvalidateMuid { target: device },
    );
    let mut bytes = Vec::new();
    invalidate.write(&mut bytes).expect("a message");
    link.initiator.receive(0, &bytes, &mut |_, _: &[u8]| {});
    assert_eq!(
        link.events(),
        [PropertyEvent::Failed {
            device,
            request,
            kind: PropertyRequest::Get,
            failure: PropertyFailure::Ended
        }]
    );
}

#[test]
fn a_nak_or_a_notify_from_the_device_ends_a_request() {
    let (mut link, request) = initiator_with_get();
    let device = link.device();
    let to = link.initiator.muid();
    let terminate = Acknowledgement {
        original: 0x34,
        status: nak::TERMINATE,
        details: [request, 0, 0, 0, 0],
        ..Acknowledgement::default()
    };
    let mut bytes = Vec::new();
    Message::new(0, Address::FunctionBlock, device, to, Body::Nak(terminate))
        .write(&mut bytes)
        .expect("a NAK");
    link.initiator.receive(0, &bytes, &mut |_, _: &[u8]| {});
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Failed {
            failure: PropertyFailure::Ended,
            ..
        }]
    ));

    let (mut link, request) = initiator_with_get();
    let notify = line(&Header::reply(144));
    let notify = PropertyChunk {
        request,
        header: &notify,
        chunks: 1,
        chunk: 1,
        data: b"",
    };
    let mut bytes = Vec::new();
    Message::new(0, Address::FunctionBlock, device, to, Body::Notify(notify))
        .write(&mut bytes)
        .expect("a Notify");
    link.initiator.receive(0, &bytes, &mut |_, _: &[u8]| {});
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Failed {
            failure: PropertyFailure::Ended,
            ..
        }]
    ));
}

#[test]
fn a_responder_without_property_exchange_refuses_it_and_doesn_t_announce_it() {
    let mut rig = Rig::new(TestDevice::piano());
    let get = PropertyChunk {
        request: 1,
        header: br#"{"resource":"ResourceList"}"#,
        chunks: 1,
        chunk: 1,
        data: b"",
    };
    let sent = rig.send(rig.to_responder(Address::FunctionBlock, Body::PropertyGet(get)));
    assert_eq!(the_nak(&sent).status, nak::MESSAGE_NOT_SUPPORTED);
    let discovery = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::Discovery(common::rig::announced(4096, 0)),
    );
    let Body::DiscoveryReply { device, .. } = read(&rig.send(discovery))[0].body else {
        panic!("not a Reply to Discovery");
    };
    assert!(!device.categories.contains(Categories::PROPERTY_EXCHANGE));
    assert_eq!(identity(), device.identity);
    let _ = PIANO;
}

#[test]
fn notifies_go_out_as_many_at_once_as_the_initiator_takes() {
    let mut rig = pe_rig(TestDevice::piano());
    let to_responder = |rig: &Rig, body| {
        Message::new(0, Address::FunctionBlock, daw(), rig.responder.muid(), body)
    };
    // The initiator takes one request at a time, and subscribes twice.
    let one = PropertyCapabilities {
        requests: 1,
        major: 0,
        minor: 0,
    };
    rig.send(to_responder(&rig, Body::PropertyCapabilities(one)));
    let start = line(&{
        let mut start = Header::request("ChannelList");
        start.command = Some(Command::Start);
        start
    });
    for request in [1, 2] {
        let chunk = PropertyChunk {
            request,
            header: &start,
            chunks: 1,
            chunk: 1,
            data: b"",
        };
        assert_eq!(
            reply_header(&rig.send(to_responder(&rig, Body::Subscription(chunk))))
                .1
                .status,
            Some(status::OK)
        );
    }
    rig.device.offers[0].on = false;
    let notifies = |sent: &common::rig::Sent| {
        chunks(sent)
            .iter()
            .filter(|found| found.0 == SUBSCRIPTION)
            .map(|found| found.2.request)
            .collect::<Vec<u8>>()
    };
    let first = notifies(&rig.tick());
    assert_eq!(first.len(), 1, "one at a time");
    assert!(
        notifies(&rig.tick()).is_empty(),
        "the second waits for the first's reply"
    );
    let replied = line(&Header::reply(status::OK));
    let reply = PropertyChunk {
        request: first[0],
        header: &replied,
        chunks: 1,
        chunk: 1,
        data: b"",
    };
    assert!(
        rig.send(to_responder(&rig, Body::SubscriptionReply(reply)))
            .is_empty()
    );
    assert_eq!(notifies(&rig.tick()).len(), 1, "then the second");
}

#[test]
fn an_ack_of_another_branch_gives_a_request_no_longer() {
    let (mut link, request) = initiator_with_get();
    let device = link.device();
    // A Timeout Wait whose details start with the request id, as a profile
    // ID's first byte might, but for a Set Profile On.
    let wait = Acknowledgement {
        original: 0x22,
        status: ack::TIMEOUT_WAIT,
        status_data: 0x7F,
        details: [request, 0, 0, 0, 0],
        text: b"",
    };
    let message = Message::new(
        0,
        Address::FunctionBlock,
        device,
        link.initiator.muid(),
        Body::Ack(wait),
    );
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("an ACK");
    link.initiator.receive(0, &bytes, &mut |_, _: &[u8]| {});
    link.initiator.set_time(Duration::from_secs(3));
    link.initiator.tick(&mut |_, _: &[u8]| {});
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Failed {
            failure: PropertyFailure::Timeout,
            ..
        }]
    ));
}

#[test]
fn the_initiator_caps_data_that_comes_as_it_is_too() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    link.initiator.set_data_cap(64);
    let device = link.device();
    link.run(|initiator, out| {
        initiator
            .get(0, device, &Header::request("DeviceInfo"), out)
            .expect("room");
    });
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Failed {
            failure: PropertyFailure::Data(DataError::TooLarge),
            ..
        }]
    ));
}

#[test]
fn a_set_s_data_goes_out_in_the_encoding_that_its_header_names() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let device = link.device();
    let data = br#"{"note":"set"}"#;
    let mut set = Header::request("X-Notes");
    set.mutual_encoding = Some(Encoding::ZlibMcoded7);
    let sent = link.run(|initiator, out| {
        initiator.set(0, device, &set, data, out).expect("room");
    });
    assert_eq!(reply_header(&sent).1.status, Some(status::NOT_FOUND));
    let found = chunks(&link.from_initiator);
    let (_, _, chunk, _) = found.iter().find(|found| found.0 == 0x36).expect("the Set");
    assert_eq!(
        Encoding::ZlibMcoded7
            .decode(chunk.data, 1024)
            .expect("zlib"),
        data
    );
}
