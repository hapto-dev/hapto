//! A responder with Property Exchange, an initiator joined to it, and the
//! messages that pass between them.

use core::time::Duration;

use hapto_ci::property::{Command, Header};
use hapto_ci::{
    Acknowledgement, Address, Body, Config, Initiator, Message, Muid, PropertyChunk, PropertyEvent,
    PropertyExchange,
};
use serde_json::Value;

use super::rig::{Rig, Sent, TestDevice, announced, identity, read};

/// Returns a rig whose responder serves Property Exchange for `device`, on
/// function block 0 and group 0, with a product instance id.
pub(crate) fn pe_rig(device: TestDevice) -> Rig {
    Rig::with(pe_config(), device)
}

/// Returns the configuration of [`pe_rig`]'s responder.
pub(crate) fn pe_config() -> Config {
    let mut config = Config::new(identity());
    config.function_block = Some(0);
    config.product_instance_id = Some("UNIT-0001".into());
    config.property_exchange = Some(PropertyExchange::new(
        "Hapto Tests",
        "Test Pianos",
        "Upright",
        "0.1.0",
    ));
    config
}

/// Where an initiator sends its messages in [`Link::run`].
pub(crate) type Out<'a> = &'a mut dyn FnMut(u8, &[u8]);

/// An initiator joined to a rig, which passes each message to the other side
/// until neither sends anything.
#[derive(Debug)]
pub(crate) struct Link {
    pub(crate) initiator: Initiator,
    pub(crate) rig: Rig,
    /// What the responder sent in the last pass, in order.
    pub(crate) from_responder: Sent,
    /// What the initiator sent in the last pass, in order.
    pub(crate) from_initiator: Sent,
}

impl Link {
    /// Returns an initiator that announces `max_sysex`, which has found the
    /// rig's responder with a Discovery and asked its capabilities.
    pub(crate) fn new(rig: Rig, max_sysex: u32) -> Link {
        let mut discovery = announced(max_sysex.max(512), 2);
        discovery.categories = discovery.categories | hapto_ci::Categories::PROPERTY_EXCHANGE;
        let initiator = Initiator::new(discovery, 0xDA3).expect("a valid Discovery");
        let mut link = Link {
            initiator,
            rig,
            from_responder: Vec::new(),
            from_initiator: Vec::new(),
        };
        if max_sysex < 512 {
            link.announce(max_sysex);
        } else {
            link.run(|initiator, out| initiator.discovery(0, out));
        }
        let device = link.device();
        link.run(|initiator, out| initiator.inquire_properties(0, device, out));
        link.events();
        link
    }

    /// Sends the responder a Discovery from the initiator's MUID that
    /// announces `max_sysex`, which may be less than an initiator of
    /// Property Exchange may announce.
    pub(crate) fn announce(&mut self, max_sysex: u32) {
        let mut discovery = announced(max_sysex, 2);
        discovery.categories = hapto_ci::Categories::PROPERTY_EXCHANGE;
        let message = Message::new(
            0,
            Address::FunctionBlock,
            self.initiator.muid(),
            Muid::BROADCAST,
            Body::Discovery(discovery),
        );
        let mut bytes = Vec::new();
        message.write(&mut bytes).expect("a Discovery");
        self.pass(vec![(0, bytes)]);
    }

    /// Returns the responder's MUID.
    pub(crate) fn device(&self) -> Muid {
        self.rig.responder.muid()
    }

    /// Runs `send` on the initiator, then passes messages until neither side
    /// sends anything, and returns what the responder sent.
    pub(crate) fn run(&mut self, send: impl FnOnce(&mut Initiator, &mut Out<'_>)) -> Sent {
        let mut sent = Vec::new();
        let mut keep = |group: u8, bytes: &[u8]| sent.push((group, bytes.to_vec()));
        let mut out: Out<'_> = &mut keep;
        send(&mut self.initiator, &mut out);
        self.pass(sent)
    }

    /// Passes `sent` to the responder, and what each side sends back to the
    /// other, until neither sends anything. Returns what the responder sent.
    pub(crate) fn pass(&mut self, sent: Sent) -> Sent {
        self.from_responder.clear();
        self.from_initiator = sent.clone();
        let mut to_responder = sent;
        while !to_responder.is_empty() {
            let mut back = Vec::new();
            for (group, bytes) in &to_responder {
                back.extend(self.rig.send_bytes(*group, bytes));
            }
            self.from_responder.extend(back.iter().cloned());
            to_responder = self.deliver(&back);
        }
        self.from_responder.clone()
    }

    /// Passes what the responder sent to the initiator, and returns what the
    /// initiator sent back.
    pub(crate) fn deliver(&mut self, from_responder: &Sent) -> Sent {
        let mut back = Vec::new();
        for (group, bytes) in from_responder {
            self.initiator
                .receive(*group, bytes, &mut |group, bytes: &[u8]| {
                    back.push((group, bytes.to_vec()));
                });
        }
        self.from_initiator.extend(back.iter().cloned());
        back
    }

    /// Calls the responder's tick, and passes what it sent.
    pub(crate) fn tick(&mut self) -> Sent {
        let sent = self.rig.tick();
        let back = self.deliver(&sent);
        let mut all = sent;
        all.extend(self.pass(back));
        all
    }

    /// Sets the time of both sides.
    pub(crate) fn set_time(&mut self, now: Duration) {
        self.rig.responder.set_time(now);
        self.initiator.set_time(now);
    }

    /// Returns what happened in the initiator's Property Exchange since the
    /// last call.
    pub(crate) fn events(&mut self) -> Vec<PropertyEvent> {
        self.initiator.property_events().collect()
    }

    /// Gets `resource` and returns the reply's header and its data as JSON.
    pub(crate) fn get(&mut self, resource: &str) -> (Header, Value) {
        self.get_with(&Header::request(resource))
    }

    /// Sends a Get with `header` and returns the reply's header and its data
    /// as JSON.
    pub(crate) fn get_with(&mut self, header: &Header) -> (Header, Value) {
        let device = self.device();
        self.run(|initiator, out| {
            initiator
                .get(0, device, header, out)
                .expect("room for a request");
        });
        let reply = self.reply();
        let data = if reply.data.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&reply.data).expect("JSON data")
        };
        (reply.header, data)
    }

    /// Sends `body` from the initiator's MUID to the responder alone, and
    /// returns what the responder sent back.
    pub(crate) fn send(&mut self, body: Body<'_>) -> Sent {
        let message = Message::new(
            0,
            Address::FunctionBlock,
            self.initiator.muid(),
            self.device(),
            body,
        );
        self.rig.send(message)
    }

    /// Passes `body` from the responder's MUID to the initiator alone, and
    /// returns what the initiator sent back.
    pub(crate) fn hear(&mut self, body: Body<'_>) -> Sent {
        let message = Message::new(
            0,
            Address::FunctionBlock,
            self.device(),
            self.initiator.muid(),
            body,
        );
        let mut bytes = Vec::new();
        message.write(&mut bytes).expect("a message");
        let mut back = Vec::new();
        self.initiator
            .receive(0, &bytes, &mut |group, bytes: &[u8]| {
                back.push((group, bytes.to_vec()));
            });
        back
    }

    /// Returns the one reply among the initiator's events.
    pub(crate) fn reply(&mut self) -> hapto_ci::PropertyReply {
        let events = self.events();
        match events.as_slice() {
            [PropertyEvent::Reply(reply)] => reply.clone(),
            other => panic!("not one reply: {other:?}"),
        }
    }
}

/// Returns the Property Exchange chunks among `sent`, each with the
/// message's Sub-ID#2, destination and length with its `F0` and `F7`.
pub(crate) fn chunks(sent: &Sent) -> Vec<(u8, Muid, PropertyChunk<'_>, usize)> {
    sent.iter()
        .filter_map(|(group, bytes)| {
            let message = Message::read(*group, bytes).expect("a message");
            let chunk = match message.body {
                Body::PropertyGetReply(chunk)
                | Body::PropertySetReply(chunk)
                | Body::Subscription(chunk)
                | Body::SubscriptionReply(chunk)
                | Body::PropertyGet(chunk)
                | Body::PropertySet(chunk) => chunk,
                _ => return None,
            };
            Some((
                message.body.sub_id(),
                message.destination,
                chunk,
                bytes.len() + 2,
            ))
        })
        .collect()
}

/// Returns a Set's chunks with request id `request`, as an initiator that
/// cuts `data` into `count` chunks of `size` bytes would send them.
pub(crate) fn set_chunks<'a>(
    request: u8,
    header: &'a [u8],
    data: &'a [u8],
    size: usize,
) -> Vec<PropertyChunk<'a>> {
    let parts: Vec<&[u8]> = data.chunks(size).collect();
    let count = u16::try_from(parts.len()).expect("14 bits");
    parts
        .iter()
        .enumerate()
        .map(|(index, part)| PropertyChunk {
            request,
            header: if index == 0 { header } else { b"" },
            chunks: count,
            chunk: u16::try_from(index + 1).expect("14 bits"),
            data: part,
        })
        .collect()
}

/// Returns the header line of `header`.
pub(crate) fn line(header: &Header) -> Vec<u8> {
    let mut bytes = Vec::new();
    header.write(&mut bytes);
    bytes
}

/// Returns a chunk with request id `request` and `header`, the only one of
/// its message.
pub(crate) fn one_chunk(request: u8, header: &[u8]) -> PropertyChunk<'_> {
    PropertyChunk {
        request,
        header,
        chunks: 1,
        chunk: 1,
        data: b"",
    }
}

/// Returns the header line of a start of a subscription to `resource`.
pub(crate) fn start_of(resource: &str) -> Vec<u8> {
    let mut start = Header::request(resource);
    start.command = Some(Command::Start);
    line(&start)
}

/// Returns the one NAK in `sent`.
pub(crate) fn the_nak(sent: &Sent) -> Acknowledgement<'_> {
    let messages = read(sent);
    let [message] = messages.as_slice() else {
        panic!("not one message: {messages:?}");
    };
    let Body::Nak(refusal) = message.body else {
        panic!("not a NAK: {message:?}");
    };
    refusal
}

/// Returns the header of the one Property Exchange message in `sent`, with
/// its Sub-ID#2 and request id.
pub(crate) fn the_header(sent: &Sent) -> (u8, u8, Header) {
    let found = chunks(sent);
    let [(sub_id, _, chunk, _)] = found.as_slice() else {
        panic!("not one message: {found:?}");
    };
    let header = Header::read(chunk.header).expect("a header");
    (*sub_id, chunk.request, header)
}

/// The Sub-ID#2 of a Subscription message.
pub(crate) const SUBSCRIPTION: u8 = 0x38;

/// Returns the header of a request of `ProgramList`'s one collection.
pub(crate) fn programs_header() -> Header {
    let mut header = Header::request("ProgramList");
    header.res_id = Some("programs".into());
    header
}

/// Starts a subscription with `header` through the link's initiator, and
/// returns its id.
pub(crate) fn subscribe(link: &mut Link, header: &Header) -> String {
    let device = link.device();
    let mut start = header.clone();
    start.command = Some(Command::Start);
    link.run(|initiator, out| {
        initiator
            .subscribe(0, device, &start, out)
            .expect("room for a request");
    });
    let reply = link.reply();
    assert_eq!(
        reply.header.status,
        Some(hapto_ci::property::status::OK),
        "{header:?}"
    );
    reply.header.subscribe_id.expect("a subscription id")
}

/// Ends the subscription `id` through the link's initiator.
pub(crate) fn end_subscription(link: &mut Link, id: &str) {
    let device = link.device();
    link.run(|initiator, out| {
        initiator
            .end_subscription(0, device, id, out)
            .expect("room for a request");
    });
    let reply = link.reply();
    assert_eq!(reply.header.status, Some(hapto_ci::property::status::OK));
}

/// Ticks twice, so a message that waits for the initiator's room goes out
/// too, and returns the command and the subscription id of each
/// Subscription message that the responder sent, in order of id.
pub(crate) fn subscription_messages(link: &mut Link) -> Vec<(Command, String)> {
    let mut sent = link.tick();
    sent.extend(link.tick());
    link.events();
    let mut found: Vec<(Command, String)> = chunks(&sent)
        .into_iter()
        .filter(|(sub_id, ..)| *sub_id == SUBSCRIPTION)
        .map(|(_, _, chunk, _)| {
            let header = Header::read(chunk.header).expect("a header");
            let command = header.command.expect("a command");
            (command, header.subscribe_id.expect("a subscription id"))
        })
        .collect();
    found.sort_by(|a, b| a.1.cmp(&b.1));
    found
}

/// Returns the subscription ids of [`subscription_messages`], each of
/// which must be a notify.
pub(crate) fn notified(link: &mut Link) -> Vec<String> {
    subscription_messages(link)
        .into_iter()
        .map(|(command, id)| {
            assert_eq!(command, Command::Notify, "{id}");
            id
        })
        .collect()
}
