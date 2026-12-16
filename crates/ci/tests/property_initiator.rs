//! Tests of the initiator's side of Property Exchange, with a device's
//! messages written by hand:
//! - A device's Subscription message gets status 200 when it is whole and
//!   can be read, 342 with a message when it ends early, and 400 with a
//!   message when its header can't be read, names no command, or starts a
//!   subscription, which only an initiator does.
//! - A device's Subscription message in several chunks comes whole, ends
//!   when no chunk comes for three seconds or an Invalidate MUID names the
//!   device, and the initiator follows at most 8 at once from a device and
//!   32 from every device.
//! - A reply of another kind than the request doesn't answer it. A Notify
//!   of status 408 times a request out, and one of 100 gives it three
//!   seconds more.
//! - A Set of 8-bit data as ASCII is refused and sends nothing. The cap
//!   counts data once it is decoded, and a reply whose encoded data fills
//!   the room that the cap keeps to the byte comes through. A request takes
//!   the id after the last one's, so a late reply to an ended request
//!   answers nothing.
//! - The initiator keeps at most 1,024 events, and the requests at once of
//!   the last 32 devices that announced them.

#![cfg(feature = "pe")]

mod common;

use core::time::Duration;

use common::pe::{Link, chunks, line, one_chunk, pe_rig, the_header, the_nak};
use common::rig::{Sent, TestDevice};
use hapto_ci::property::{Chunks, Command, DataError, Encoding, Header, status};
use hapto_ci::{
    Address, Body, Message, Muid, PropertyCapabilities, PropertyChunk, PropertyError,
    PropertyEvent, PropertyFailure, nak,
};

const SUBSCRIPTION_REPLY: u8 = 0x39;

/// Passes a message of `body` from `from` to the initiator of `link`, and
/// returns what the initiator sent back.
fn from(link: &mut Link, from: Muid, body: Body<'_>) -> Sent {
    let message = Message::new(0, Address::FunctionBlock, from, link.initiator.muid(), body);
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    let mut back = Vec::new();
    link.initiator
        .receive(0, &bytes, &mut |group, bytes: &[u8]| {
            back.push((group, bytes.to_vec()));
        });
    back
}

/// Returns a chunk of a Subscription message with request id `request`.
fn part<'a>(request: u8, header: &'a [u8], chunk: u16, data: &'a [u8]) -> PropertyChunk<'a> {
    PropertyChunk {
        request,
        header,
        // The count stays unknown until the last chunk.
        chunks: if chunk == 2 { 2 } else { 0 },
        chunk,
        data,
    }
}

/// Returns the header line of a device's notify for the subscription
/// `sub1`.
fn notify() -> Vec<u8> {
    let mut notify = Header::subscription(Command::Notify);
    notify.subscribe_id = Some("sub1".into());
    line(&notify)
}

#[test]
fn a_subscription_message_gets_400_unless_only_a_device_may_send_it() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let mut start = Header::request("ChannelList");
    start.command = Some(Command::Start);
    let start = line(&start);
    let no_command = line(&Header::request("ChannelList"));
    for (header, expected) in [
        (&start[..], status::BAD_REQUEST),
        (&no_command[..], status::BAD_REQUEST),
        (&b"not JSON"[..], status::BAD_REQUEST),
        (&notify()[..], status::OK),
    ] {
        let back = link.hear(Body::Subscription(one_chunk(9, header)));
        let (sub_id, request, reply) = the_header(&back);
        assert_eq!(
            (sub_id, request, reply.status),
            (SUBSCRIPTION_REPLY, 9, Some(expected))
        );
        assert_eq!(
            reply.message.is_some(),
            expected != status::OK,
            "{expected}"
        );
    }
    let back = link.hear(Body::Subscription(one_chunk(9, &notify())));
    assert_eq!(the_header(&back).2.subscribe_id.as_deref(), Some("sub1"));
}

#[test]
fn a_subscription_message_that_ends_early_gets_342_with_a_message() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let notify = notify();
    assert!(
        link.hear(Body::Subscription(part(3, &notify, 1, b"[")))
            .is_empty()
    );
    let back = link.hear(Body::Subscription(part(3, b"", 0, b"")));
    let (_, _, reply) = the_header(&back);
    assert_eq!(reply.status, Some(status::BAD_DATA));
    assert!(reply.message.is_some());
    assert!(link.events().is_empty());
}

#[test]
fn a_subscription_message_in_several_chunks_comes_whole_or_ends() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let notify = notify();
    // Whole.
    assert!(
        link.hear(Body::Subscription(part(1, &notify, 1, b"[1,")))
            .is_empty()
    );
    let back = link.hear(Body::Subscription(part(1, b"", 2, b"2]")));
    assert_eq!(the_header(&back).2.status, Some(status::OK));
    let events = link.events();
    let [PropertyEvent::Update(update)] = events.as_slice() else {
        panic!("not one update: {events:?}");
    };
    assert_eq!(update.data, b"[1,2]");
    // No chunk for three seconds.
    link.hear(Body::Subscription(part(2, &notify, 1, b"[")));
    link.initiator.set_time(Duration::from_secs(3));
    link.initiator.tick(&mut |_, _: &[u8]| {});
    let back = link.hear(Body::Subscription(part(2, b"", 2, b"]")));
    assert_eq!(the_nak(&back).status, nak::OUT_OF_SEQUENCE);
    // An Invalidate MUID of the device.
    link.hear(Body::Subscription(part(3, &notify, 1, b"[")));
    let device = link.device();
    let invalidate = Body::InvalidateMuid { target: device };
    from(&mut link, Muid::from_random(0x0700_0000), invalidate);
    let back = from(&mut link, device, Body::Subscription(part(3, b"", 2, b"]")));
    assert_eq!(the_nak(&back).status, nak::OUT_OF_SEQUENCE);
}

#[test]
fn the_initiator_follows_8_subscription_messages_from_a_device_and_32_from_all() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let notify = notify();
    let first = |request| Body::Subscription(part(request, &notify, 1, b"["));
    let device = link.device();
    for request in 0..8 {
        assert!(from(&mut link, device, first(request)).is_empty());
    }
    let back = from(&mut link, device, first(8));
    assert_eq!(the_header(&back).2.status, Some(status::TOO_MANY_REQUESTS));
    // Three more devices bring it to 32.
    for n in 0..3 {
        let other = Muid::from_random(0x0700_0000 + n);
        for request in 0..8 {
            assert!(from(&mut link, other, first(request)).is_empty());
        }
    }
    let other = Muid::from_random(0x0800_0000);
    let back = from(&mut link, other, first(0));
    assert_eq!(the_header(&back).2.status, Some(status::TOO_MANY_REQUESTS));
    // Each one kept comes whole.
    let back = from(&mut link, device, Body::Subscription(part(7, b"", 2, b"]")));
    assert_eq!(the_header(&back).2.status, Some(status::OK));
}

#[test]
fn a_reply_of_another_kind_doesn_t_answer_a_request() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let device = link.device();
    let request = link
        .initiator
        .get(
            0,
            device,
            &Header::request("DeviceInfo"),
            &mut |_, _: &[u8]| {},
        )
        .expect("room");
    let ok = line(&Header::reply(status::OK));
    let mut reply = one_chunk(request, &ok);
    reply.data = b"{}";
    assert!(link.hear(Body::PropertySetReply(reply)).is_empty());
    assert!(link.events().is_empty());
    link.hear(Body::PropertyGetReply(reply));
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Reply(_)]
    ));
}

#[test]
fn a_notify_of_status_408_times_a_request_out_and_one_of_100_gives_it_longer() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let device = link.device();
    let get = |link: &mut Link| {
        link.initiator
            .get(
                0,
                device,
                &Header::request("DeviceInfo"),
                &mut |_, _: &[u8]| {},
            )
            .expect("room")
    };
    let request = get(&mut link);
    let timed_out = line(&Header::reply(408));
    link.hear(Body::Notify(one_chunk(request, &timed_out)));
    assert!(matches!(
        link.events().as_slice(),
        [PropertyEvent::Failed {
            failure: PropertyFailure::Timeout,
            ..
        }]
    ));
    let request = get(&mut link);
    link.initiator.set_time(Duration::from_secs(2));
    let wait = line(&Header::reply(100));
    link.hear(Body::Notify(one_chunk(request, &wait)));
    link.initiator.set_time(Duration::from_millis(5_999));
    link.initiator.tick(&mut |_, _: &[u8]| {});
    assert!(link.events().is_empty());
    link.initiator.set_time(Duration::from_secs(6));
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
fn a_set_of_8_bit_data_as_ascii_is_refused_and_sends_nothing() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 512);
    let device = link.device();
    let mut data = vec![b'a'; 1500];
    data[700] = 0xC3;
    let mut sent = Vec::new();
    let result = link.initiator.set(
        0,
        device,
        &Header::request("X-Thing"),
        &data,
        &mut |group, bytes: &[u8]| sent.push((group, bytes.to_vec())),
    );
    assert_eq!(result, Err(PropertyError::NotSevenBit));
    assert!(sent.is_empty());
    // The same data in Mcoded7 goes out whole.
    let mut set = Header::request("X-Thing");
    set.mutual_encoding = Some(Encoding::Mcoded7);
    let result = link
        .initiator
        .set(0, device, &set, &data, &mut |group, bytes: &[u8]| {
            sent.push((group, bytes.to_vec()))
        });
    assert!(result.is_ok());
    let found = chunks(&sent);
    assert_eq!(found.len(), usize::from(found[0].2.chunks));
}

#[test]
fn the_initiator_caps_data_once_it_is_decoded() {
    for (len, fits) in [(700, true), (701, false)] {
        let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
        link.initiator.set_data_cap(700);
        let device = link.device();
        let mut get = Header::request("DeviceInfo");
        get.mutual_encoding = Some(Encoding::Mcoded7);
        let request = link
            .initiator
            .get(0, device, &get, &mut |_, _: &[u8]| {})
            .expect("room");
        let wire = Encoding::Mcoded7.encode(&vec![0x80; len]);
        let mut header = Header::reply(status::OK);
        header.mutual_encoding = Some(Encoding::Mcoded7);
        let header = line(&header);
        for chunk in Chunks::new(request, &header, &wire, 4096).expect("chunks") {
            link.hear(Body::PropertyGetReply(chunk));
        }
        let events = link.events();
        let outcome = match events.as_slice() {
            [PropertyEvent::Reply(reply)] => reply.data.len() == len,
            [
                PropertyEvent::Failed {
                    failure: PropertyFailure::Data(DataError::TooLarge),
                    ..
                },
            ] => false,
            other => panic!("{other:?}"),
        };
        assert_eq!(outcome, fits, "{len}");
    }
}

#[test]
fn a_request_takes_the_id_after_the_last_one_s_so_a_late_reply_answers_nothing() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let device = link.device();
    let first = link
        .initiator
        .get(
            0,
            device,
            &Header::request("DeviceInfo"),
            &mut |_, _: &[u8]| {},
        )
        .expect("room");
    link.initiator.set_time(Duration::from_secs(4));
    link.initiator.tick(&mut |_, _: &[u8]| {});
    link.events();
    let second = link
        .initiator
        .get(
            0,
            device,
            &Header::request("ChannelList"),
            &mut |_, _: &[u8]| {},
        )
        .expect("room");
    assert_eq!(second, first + 1);
    // The device's late reply to the first Get.
    let ok = line(&Header::reply(status::OK));
    let mut late = one_chunk(first, &ok);
    late.data = br#"{"manufacturerId":[125,0,0]}"#;
    link.hear(Body::PropertyGetReply(late));
    assert!(link.events().is_empty());
}

#[test]
fn the_initiator_keeps_1024_events_and_the_requests_at_once_of_32_devices() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let replied = |requests| {
        Body::PropertyCapabilitiesReply(PropertyCapabilities {
            requests,
            major: 0,
            minor: 0,
        })
    };
    let device = link.device();
    for requests in 1..=100 {
        for _ in 0..11 {
            from(&mut link, device, replied(requests));
        }
    }
    let events = link.events();
    assert_eq!(events.len(), 1024);
    // The oldest were dropped.
    assert!(matches!(
        events[0],
        PropertyEvent::Capabilities { capabilities, .. } if capabilities.requests == 7
    ));
    // The device takes two requests at once, until 32 others announce
    // theirs.
    from(&mut link, device, replied(2));
    for (base, others, expected) in [(0x0700_0000, 31, 2), (0x0800_0000, 1, 1)] {
        for n in 0..others {
            from(&mut link, Muid::from_random(base + n), replied(4));
        }
        let mut sent = 0;
        for resource in ["DeviceInfo", "ChannelList"] {
            let request =
                link.initiator
                    .get(0, device, &Header::request(resource), &mut |_, _: &[u8]| {});
            sent += usize::from(request.is_ok());
        }
        assert_eq!(sent, expected, "after {others} more");
        link.initiator
            .set_time(Duration::from_secs(u64::from(base)));
        link.initiator.tick(&mut |_, _: &[u8]| {});
        link.events();
    }
}

/// Returns a zlib stream that stores `data` in `blocks` blocks of equal
/// size, the last one taking the rest, without compressing it.
fn stored_zlib(data: &[u8], blocks: usize) -> Vec<u8> {
    let mut stream = vec![0x78, 0x01];
    let size = data.len() / blocks;
    for index in 0..blocks {
        let last = index + 1 == blocks;
        let part = if last {
            &data[index * size..]
        } else {
            &data[index * size..(index + 1) * size]
        };
        let len = u16::try_from(part.len()).expect("a stored block's length");
        stream.push(u8::from(last));
        stream.extend(len.to_le_bytes());
        stream.extend((!len).to_le_bytes());
        stream.extend(part);
    }
    let (mut a, mut b) = (1_u32, 0_u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    stream.extend((b << 16 | a).to_be_bytes());
    stream
}

#[test]
fn a_reply_whose_data_fills_the_initiator_s_room_exactly_comes_through() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    link.initiator.set_data_cap(4096);
    let device = link.device();
    let mut get = Header::request("DeviceInfo");
    get.mutual_encoding = Some(Encoding::ZlibMcoded7);
    let request = link
        .initiator
        .get(0, device, &get, &mut |_, _: &[u8]| {})
        .expect("room");
    // 4,092 bytes stored in three blocks take 4,113 bytes of zlib, whose
    // Mcoded7 fills the room that a cap of 4,096 bytes keeps, to the byte.
    let data = vec![b'a'; 4_092];
    let zlib = stored_zlib(&data, 3);
    assert_eq!(zlib.len(), 4_113);
    let mut wire = Vec::new();
    hapto_ci::property::mcoded7::encode(&zlib, &mut wire);
    let mut header = Header::reply(status::OK);
    header.mutual_encoding = Some(Encoding::ZlibMcoded7);
    let header = line(&header);
    for chunk in Chunks::new(request, &header, &wire, 4096).expect("chunks") {
        link.hear(Body::PropertyGetReply(chunk));
    }
    let events = link.events();
    let [PropertyEvent::Reply(reply)] = events.as_slice() else {
        panic!("not one reply: {events:?}");
    };
    assert_eq!(reply.data, data);
}
