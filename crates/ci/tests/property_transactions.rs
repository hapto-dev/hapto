//! Tests of the transactions that a responder follows at once:
//! - A Reply to Subscription, an ACK and a NAK each name a Set from the
//!   initiator or a Subscription message of the responder's own by its
//!   Sub-ID#2, so the two don't mix when they have the same request id. A
//!   Notify of status 144 or 408 ends a Set.
//! - A notify that the initiator refuses, or doesn't reply to in time, ends
//!   its subscription, and the responder sends an end. Subscribers that
//!   stopped answering don't keep a later initiator out.
//! - The responder keeps 32 subscriptions at once, ends only an initiator's
//!   own, and sends no notify when the offers change but `ChannelList`
//!   doesn't.
//! - The responder follows at most 32 Sets in several chunks at once, from
//!   every initiator. A Set's three seconds start again at each chunk, and a
//!   Set that asks for flow control gets status 406 at once.
//! - Time that goes back moves no deadline. An Invalidate MUID ends the
//!   responder's Subscription messages to the initiator, and forgets its
//!   requests at once. The responder keeps the requests at once of the last
//!   32 initiators that announced them.

#![cfg(feature = "pe")]

mod common;

use core::time::Duration;

use common::pe::{
    Link, chunks, line, one_chunk, pe_rig, set_chunks, start_of, the_header, the_nak,
};
use common::rig::{Rig, Sent, TestDevice, read};
use common::{MPE, daw};
use hapto_ci::property::{Command, Header, status};
use hapto_ci::{
    Acknowledgement, Address, Body, Message, Muid, Offer, PropertyCapabilities, ack, nak,
};

const SET_REPLY: u8 = 0x37;
const SUBSCRIPTION: u8 = 0x38;
const SUBSCRIPTION_REPLY: u8 = 0x39;

/// Returns the responder's Subscription messages in `sent`, each as its
/// command, request id and subscription id.
fn subscription_messages(sent: &Sent) -> Vec<(Command, u8, String)> {
    chunks(sent)
        .iter()
        .filter(|found| found.0 == SUBSCRIPTION)
        .map(|(_, _, chunk, _)| {
            let header = Header::read(chunk.header).expect("a header");
            (
                header.command.expect("a command"),
                chunk.request,
                header.subscribe_id.unwrap_or_default(),
            )
        })
        .collect()
}

/// Returns a message from `from` to the rig's responder.
fn to<'a>(rig: &Rig, from: Muid, body: Body<'a>) -> Message<'a> {
    Message::new(0, Address::FunctionBlock, from, rig.responder.muid(), body)
}

/// Starts a subscription to `ChannelList` from `from` with request id
/// `request`, and returns its id.
fn subscribe(rig: &mut Rig, from: Muid, request: u8) -> String {
    let start = start_of("ChannelList");
    let sent = rig.send(to(
        rig,
        from,
        Body::Subscription(one_chunk(request, &start)),
    ));
    let (_, _, header) = the_header(&sent);
    assert_eq!(header.status, Some(status::OK));
    header.subscribe_id.expect("a subscription id")
}

/// Returns a link whose initiator subscribed to `ChannelList`, with the
/// subscription's id.
fn subscribed_link() -> (Link, String) {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let device = link.device();
    link.run(|initiator, out| {
        initiator
            .subscribe(0, device, &Header::request("ChannelList"), out)
            .expect("room");
    });
    let id = link.reply().header.subscribe_id.expect("a subscription id");
    (link, id)
}

/// Returns the header line of a Set of `DeviceInfo`, and its data, which
/// [`set_chunks`] cuts into three chunks of 10 bytes.
fn a_set() -> (Vec<u8>, [u8; 30]) {
    (line(&Header::request("DeviceInfo")), [b'1'; 30])
}

/// Returns the NAK that ends the transaction `request` of `original`.
fn terminate(original: u8, request: u8) -> Acknowledgement<'static> {
    Acknowledgement {
        original,
        status: nak::TERMINATE,
        status_data: 1,
        details: [request, 0, 0, 0, 0],
        ..Acknowledgement::default()
    }
}

#[test]
fn a_reply_to_a_notify_leaves_a_set_with_the_same_request_id_under_way() {
    let (mut link, id) = subscribed_link();
    let (header, data) = a_set();
    let parts = set_chunks(0, &header, &data, 10);
    assert!(link.send(Body::PropertySet(parts[0])).is_empty());
    // The notify takes request id 0 too, and the initiator's reply to it
    // carries it back.
    link.rig.device.offers[0].on = false;
    let sent = link.tick();
    assert_eq!(
        subscription_messages(&sent),
        [(Command::Notify, 0, id.clone())]
    );
    assert!(
        chunks(&link.from_initiator)
            .iter()
            .any(|found| found.0 == SUBSCRIPTION_REPLY && found.2.request == 0)
    );
    // The Set goes on to its reply.
    assert!(link.send(Body::PropertySet(parts[1])).is_empty());
    let (sub_id, request, reply) = the_header(&link.send(Body::PropertySet(parts[2])));
    assert_eq!(
        (sub_id, request, reply.status),
        (SET_REPLY, 0, Some(status::NOT_ALLOWED))
    );
}

#[test]
fn a_nak_ends_the_set_or_the_notify_that_its_original_sub_id_names() {
    let (mut link, id) = subscribed_link();
    let (header, data) = a_set();
    let parts = set_chunks(0, &header, &data, 10);
    link.send(Body::PropertySet(parts[0]));
    // A notify with request id 0, which the initiator doesn't hear.
    link.rig.device.offers[0].on = false;
    assert_eq!(
        subscription_messages(&link.rig.tick()),
        [(Command::Notify, 0, id.clone())]
    );
    // A NAK of the notify ends its subscription, which the responder ends
    // with a message of its own.
    let sent = link.send(Body::Nak(terminate(0x38, 0)));
    assert_eq!(subscription_messages(&sent), [(Command::End, 0, id)]);
    // The Set with the same request id goes on.
    assert!(link.send(Body::PropertySet(parts[1])).is_empty());
    assert_eq!(
        the_header(&link.send(Body::PropertySet(parts[2]))).0,
        SET_REPLY
    );
    // A NAK of a Set ends it, so its next chunk belongs to nothing.
    let parts = set_chunks(1, &header, &data, 10);
    link.send(Body::PropertySet(parts[0]));
    assert!(link.send(Body::Nak(terminate(0x36, 1))).is_empty());
    let sent = link.send(Body::PropertySet(parts[1]));
    assert_eq!(the_nak(&sent).status, nak::OUT_OF_SEQUENCE);
}

#[test]
fn an_ack_s_timeout_wait_gives_only_what_its_original_sub_id_names_longer() {
    let (mut link, id) = subscribed_link();
    let (header, data) = a_set();
    let parts = set_chunks(0, &header, &data, 10);
    link.send(Body::PropertySet(parts[0]));
    link.rig.device.offers[0].on = false;
    assert_eq!(
        subscription_messages(&link.rig.tick()),
        [(Command::Notify, 0, id.clone())]
    );
    // A Timeout Wait of 1.5 seconds for the notify, whose request id the
    // Set has too.
    let wait = Acknowledgement {
        original: 0x38,
        status: ack::TIMEOUT_WAIT,
        status_data: 15,
        details: [0, 0, 0, 0, 0],
        text: b"",
    };
    assert!(link.send(Body::Ack(wait)).is_empty());
    link.rig.responder.set_time(Duration::from_secs(3));
    let sent = link.rig.tick();
    let refusal = the_nak(&sent);
    assert_eq!(
        (refusal.original, refusal.status, refusal.details[0]),
        (0x36, nak::TIMEOUT, 0),
        "the Set ends, and the notify waits"
    );
    link.rig.responder.set_time(Duration::from_millis(4_499));
    assert!(link.rig.tick().is_empty());
    link.rig.responder.set_time(Duration::from_millis(4_500));
    assert_eq!(
        subscription_messages(&link.rig.tick()),
        [(Command::End, 0, id)]
    );
}

#[test]
fn a_notify_of_status_144_or_408_ends_a_set() {
    for code in [144, 408] {
        let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
        let (header, data) = a_set();
        let parts = set_chunks(2, &header, &data, 10);
        link.send(Body::PropertySet(parts[0]));
        let notify = line(&Header::reply(code));
        assert!(link.send(Body::Notify(one_chunk(2, &notify))).is_empty());
        let sent = link.send(Body::PropertySet(parts[1]));
        assert_eq!(the_nak(&sent).status, nak::OUT_OF_SEQUENCE, "status {code}");
    }
}

#[test]
fn a_notify_that_is_refused_or_unanswered_ends_its_subscription_with_an_end() {
    for answer in ["refused", "unanswered"] {
        let mut rig = pe_rig(TestDevice::piano());
        let id = subscribe(&mut rig, daw(), 1);
        rig.device.offers[0].on = false;
        assert_eq!(
            subscription_messages(&rig.tick()),
            [(Command::Notify, 0, id.clone())]
        );
        let sent = if answer == "refused" {
            let mut refused = Header::reply(status::NOT_FOUND);
            refused.subscribe_id = Some(id.clone());
            let refused = line(&refused);
            rig.send(to(
                &rig,
                daw(),
                Body::SubscriptionReply(one_chunk(0, &refused)),
            ))
        } else {
            rig.responder.set_time(Duration::from_secs(3));
            rig.tick()
        };
        assert_eq!(
            subscription_messages(&sent),
            [(Command::End, 0, id.clone())],
            "{answer}"
        );
        // The subscription is gone, so the next change sends no notify.
        rig.device.offers[0].on = true;
        assert!(subscription_messages(&rig.tick()).is_empty(), "{answer}");
    }
}

#[test]
fn subscribers_that_stopped_answering_don_t_keep_a_later_initiator_out() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    for n in 0..32 {
        subscribe(&mut link.rig, Muid::from_random(0x0700_0000 + n), 0);
    }
    // The profile changes, and the notifies go unanswered until their time
    // is up.
    link.rig.device.offers[0].on = false;
    assert_eq!(subscription_messages(&link.rig.tick()).len(), 32);
    link.rig.responder.set_time(Duration::from_secs(3));
    assert_eq!(subscription_messages(&link.rig.tick()).len(), 32);
    let device = link.device();
    link.run(|initiator, out| {
        initiator
            .subscribe(0, device, &Header::request("ChannelList"), out)
            .expect("room");
    });
    assert_eq!(link.reply().header.status, Some(status::OK));
}

#[test]
fn the_responder_keeps_32_subscriptions_and_ends_only_an_initiator_s_own() {
    let mut rig = pe_rig(TestDevice::piano());
    let first = subscribe(&mut rig, daw(), 0);
    for n in 1..32 {
        subscribe(&mut rig, Muid::from_random(0x0700_0000 + n), 0);
    }
    let start = start_of("ChannelList");
    let another = Muid::from_random(0x0800_0000);
    let sent = rig.send(to(&rig, another, Body::Subscription(one_chunk(0, &start))));
    assert_eq!(the_header(&sent).2.status, Some(status::TOO_MANY_REQUESTS));
    // Another initiator can't end the first one's subscription.
    let mut end = Header::subscription(Command::End);
    end.subscribe_id = Some(first);
    let end = line(&end);
    let sent = rig.send(to(&rig, another, Body::Subscription(one_chunk(1, &end))));
    assert_eq!(the_header(&sent).2.status, Some(status::NOT_FOUND));
    let sent = rig.send(to(&rig, daw(), Body::Subscription(one_chunk(1, &end))));
    assert_eq!(the_header(&sent).2.status, Some(status::OK));
}

#[test]
fn a_change_of_offers_that_leaves_channel_list_as_it_was_sends_no_notify() {
    let mut rig = pe_rig(TestDevice::piano());
    subscribe(&mut rig, daw(), 0);
    // A profile that is off adds no entry.
    rig.device.offers.push(Offer::channel(MPE, 0, 4, false));
    assert!(subscription_messages(&rig.tick()).is_empty());
    rig.device.offers[0].on = false;
    assert_eq!(subscription_messages(&rig.tick()).len(), 1);
}

#[test]
fn the_responder_follows_at_most_32_sets_at_once_from_every_initiator() {
    let mut rig = pe_rig(TestDevice::piano());
    let (header, data) = a_set();
    let parts = set_chunks(0, &header, &data, 10);
    // Eight initiators start four Sets each, as many as each may.
    for n in 0..8 {
        let from = Muid::from_random(0x0700_0000 + n);
        for request in 0..4 {
            let mut first = parts[0];
            first.request = request;
            assert!(
                rig.send(to(&rig, from, Body::PropertySet(first)))
                    .is_empty()
            );
        }
    }
    // A ninth initiator's first Set is one too many.
    let ninth = Muid::from_random(0x0800_0000);
    let sent = rig.send(to(&rig, ninth, Body::PropertySet(parts[0])));
    let (sub_id, _, reply) = the_header(&sent);
    assert_eq!(
        (sub_id, reply.status),
        (SET_REPLY, Some(status::TOO_MANY_REQUESTS))
    );
}

#[test]
fn a_set_s_three_seconds_start_again_at_each_chunk() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    link.set_time(Duration::from_secs(10));
    let (header, data) = a_set();
    let parts = set_chunks(2, &header, &data, 10);
    link.send(Body::PropertySet(parts[0]));
    link.rig.responder.set_time(Duration::from_millis(12_500));
    assert!(link.send(Body::PropertySet(parts[1])).is_empty());
    link.rig.responder.set_time(Duration::from_millis(15_499));
    assert!(link.rig.tick().is_empty());
    link.rig.responder.set_time(Duration::from_millis(15_500));
    let sent = link.rig.tick();
    let refusal = the_nak(&sent);
    assert_eq!((refusal.status, refusal.details[1]), (nak::TIMEOUT, 2));
}

#[test]
fn a_set_that_asks_for_flow_control_gets_status_406_at_once() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    let mut set = Header::request("DeviceInfo");
    set.flow_control = true;
    let header = line(&set);
    let data = [b'1'; 30];
    let parts = set_chunks(3, &header, &data, 10);
    let (sub_id, request, reply) = the_header(&link.send(Body::PropertySet(parts[0])));
    assert_eq!(
        (sub_id, request, reply.status),
        (SET_REPLY, 3, Some(status::FLOW_CONTROL_NOT_SUPPORTED))
    );
    let sent = link.send(Body::PropertySet(parts[1]));
    assert_eq!(the_nak(&sent).status, nak::OUT_OF_SEQUENCE);
}

#[test]
fn time_that_goes_back_moves_no_deadline() {
    let mut link = Link::new(pe_rig(TestDevice::piano()), 4096);
    link.set_time(Duration::from_secs(10));
    let (header, data) = a_set();
    let first = set_chunks(1, &header, &data, 10);
    link.send(Body::PropertySet(first[0]));
    link.rig.responder.set_time(Duration::from_secs(5));
    let second = set_chunks(2, &header, &data, 10);
    link.send(Body::PropertySet(second[0]));
    // The clock stayed at 10 seconds, so neither Set is near its end at 9.
    link.rig.responder.set_time(Duration::from_secs(9));
    assert!(link.rig.tick().is_empty());
    link.rig.responder.set_time(Duration::from_secs(13));
    assert_eq!(read(&link.rig.tick()).len(), 2);
}

#[test]
fn an_invalidate_muid_ends_the_notifies_to_an_initiator_and_forgets_its_requests_at_once() {
    let mut rig = pe_rig(TestDevice::piano());
    let initiator = Muid::from_random(0x0700_0001);
    // It takes four requests at once, subscribes twice, and leaves both
    // notifies unanswered.
    let four = PropertyCapabilities {
        requests: 4,
        major: 0,
        minor: 0,
    };
    rig.send(to(&rig, initiator, Body::PropertyCapabilities(four)));
    subscribe(&mut rig, initiator, 0);
    subscribe(&mut rig, initiator, 1);
    rig.device.offers[0].on = false;
    assert_eq!(subscription_messages(&rig.tick()).len(), 2);
    let invalidate = Message::new(
        0,
        Address::FunctionBlock,
        daw(),
        Muid::BROADCAST,
        Body::InvalidateMuid { target: initiator },
    );
    rig.send(invalidate);
    // It comes back with the same MUID and no capabilities inquiry, so it
    // takes one request at a time, and none is under way.
    subscribe(&mut rig, initiator, 0);
    subscribe(&mut rig, initiator, 1);
    rig.device.offers[0].on = true;
    assert_eq!(subscription_messages(&rig.tick()).len(), 1);
}

#[test]
fn the_responder_keeps_the_requests_at_once_of_the_last_32_initiators() {
    for (others, at_once) in [(31, 2), (32, 1)] {
        let mut rig = pe_rig(TestDevice::piano());
        let four = PropertyCapabilities {
            requests: 4,
            major: 0,
            minor: 0,
        };
        let first = Muid::from_random(0x0700_0000);
        rig.send(to(&rig, first, Body::PropertyCapabilities(four)));
        for n in 1..=others {
            let other = Muid::from_random(0x0700_0000 + n);
            rig.send(to(&rig, other, Body::PropertyCapabilities(four)));
        }
        subscribe(&mut rig, first, 0);
        subscribe(&mut rig, first, 1);
        rig.device.offers[0].on = false;
        assert_eq!(
            subscription_messages(&rig.tick()).len(),
            at_once,
            "after {others} others"
        );
    }
}
