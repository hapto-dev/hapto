//! A responder with Property Exchange, an initiator joined to it, and the
//! messages that pass between them.

use core::time::Duration;

use hapto_ci::property::Header;
use hapto_ci::{
    Address, Body, Config, Initiator, Message, Muid, PropertyChunk, PropertyEvent, PropertyExchange,
};
use serde_json::Value;

use super::rig::{Rig, Sent, TestDevice, announced, identity};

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
        let device = self.device();
        self.run(|initiator, out| {
            initiator
                .get(0, device, &Header::request(resource), out)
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
