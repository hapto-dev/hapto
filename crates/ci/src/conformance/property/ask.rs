//! How the suite asks a device for Property Exchange: a request cut into
//! chunks, the reply joined from its chunks within the initiator's cap, and
//! the rules that each reply's header and chunks follow, noted as they come.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use serde_json::Value;

use super::super::{Port, Received, Suite, read};
use crate::initiator::{DATA_CAP, wire_cap};
use crate::property::assembly::{Assembly, Step};
use crate::property::{Chunks, DataError, Header, status};
use crate::{Address, Body, Message, Muid, PropertyChunk, PropertyRequest};

/// What the suite saw of Property Exchange across its requests.
#[derive(Debug, Default)]
pub(super) struct Watch {
    /// The next request id.
    next: u8,
    /// The first reply header that broke a rule.
    pub(super) headers: Option<String>,
    /// The first chunk that broke a rule.
    pub(super) chunks: Option<String>,
    /// The first reply that ended early, with a last chunk numbered 0,
    /// which a device may send when its data is bad.
    pub(super) early: Option<String>,
}

/// A request's reply as the suite joined it.
#[derive(Debug, Default)]
pub(super) struct Asked {
    /// The header and the data, once the reply was whole.
    pub(super) reply: Option<(Header, Vec<u8>)>,
    /// The largest chunk, in bytes with its `F0` and `F7`.
    pub(super) largest: usize,
    /// Why the reply came but can't be used: it ended early, or its data is
    /// past the suite's cap.
    problem: Option<&'static str>,
}

impl Asked {
    /// Returns the reply's status, if one came.
    pub(super) fn status(&self) -> Option<u16> {
        self.reply.as_ref().and_then(|(header, _)| header.status)
    }

    /// Returns the data as JSON, from a reply with status 200.
    pub(super) fn json(&self) -> Result<Value, String> {
        match (&self.reply, self.problem) {
            (_, Some(problem)) => Err(problem.into()),
            (None, None) => Err("no reply came back".into()),
            (Some((header, _)), None) if header.status != Some(status::OK) => {
                Err(format!("status {:?}", header.status))
            }
            (Some((_, data)), None) => {
                serde_json::from_slice(data).map_err(|_| String::from("the data isn't JSON"))
            }
        }
    }
}

impl<P: Port + ?Sized> Suite<'_, P> {
    /// Sends a Get with `header`, and returns the reply as it came.
    pub(super) fn ask(&mut self, watch: &mut Watch, header: &Header, max_sysex: usize) -> Asked {
        self.ask_with(watch, PropertyRequest::Get, header, &[], max_sysex)
    }

    /// Sends a request with `header` and `data`, joins the reply's chunks,
    /// and notes in `watch` the first reply header and the first chunk that
    /// break a rule, for an initiator that takes `max_sysex` bytes. Replies
    /// to each of the device's Subscription messages that come meanwhile.
    pub(super) fn ask_with(
        &mut self,
        watch: &mut Watch,
        kind: PropertyRequest,
        header: &Header,
        data: &[u8],
        max_sysex: usize,
    ) -> Asked {
        let request = watch.next;
        watch.next = request.wrapping_add(1) & 0x7F;
        let mut line = Vec::new();
        header.write(&mut line);
        let body = |chunk| match kind {
            PropertyRequest::Get => Body::PropertyGet(chunk),
            PropertyRequest::Set => Body::PropertySet(chunk),
            PropertyRequest::Subscription => Body::Subscription(chunk),
        };
        // Each reply's Sub-ID#2 follows its inquiry's.
        let reply_to = body(PropertyChunk::default()).sub_id().saturating_add(1);
        // A request goes in chunks that fit the device's largest SysEx, as a
        // reply does. A request that can't is cut at 512 bytes, the least
        // that a device of Property Exchange takes.
        let theirs = self
            .results
            .device
            .map_or(512, |device| device.device.max_sysex);
        let chunks = Chunks::new(request, &line, data, theirs)
            .or_else(|_| Chunks::new(request, &line, data, 512))
            .map(Iterator::collect)
            .unwrap_or_else(|_| Vec::new());
        let mut replies = Vec::new();
        for chunk in chunks {
            replies.extend(self.exchange(Address::FunctionBlock, self.them, body(chunk)));
        }
        let asked = self.join(watch, &replies, reply_to, request, max_sysex);
        self.answer_subscriptions(&replies);
        asked
    }

    /// Joins the reply to `request` among `replies`, whose Sub-ID#2 is
    /// `reply_to`, and notes what breaks a rule in `watch`.
    fn join(
        &self,
        watch: &mut Watch,
        replies: &[Received],
        reply_to: u8,
        request: u8,
        max_sysex: usize,
    ) -> Asked {
        let mut asked = Asked::default();
        let mut joining: Option<Assembly> = None;
        for (received, message) in self.chunks_to_me(replies, reply_to) {
            let Some(chunk) = chunk_of(&message) else {
                continue;
            };
            let size = received.1.len().saturating_add(2);
            asked.largest = asked.largest.max(size);
            let problem = if chunk.request != request {
                Some(format!(
                    "request id {} in a reply to {request}",
                    chunk.request
                ))
            } else if size > max_sysex {
                Some(format!(
                    "a chunk of {size} bytes to an initiator that takes {max_sysex}"
                ))
            } else if chunk.chunk > 1 && !chunk.header.is_empty() {
                Some(format!("a header in chunk {}", chunk.chunk))
            } else {
                None
            };
            if let Some(problem) = problem {
                watch.chunks.get_or_insert(problem);
            }
            // The suite keeps no more of a reply than the crate's initiator
            // does.
            let step = match &mut joining {
                Some(assembly) => assembly.push(&chunk),
                None => match Assembly::start(&chunk, wire_cap(DATA_CAP)) {
                    Some((assembly, step)) => {
                        joining = Some(assembly);
                        step
                    }
                    None => Step::OutOfSequence,
                },
            };
            match (step, joining.take_if(|_| step != Step::More)) {
                (Step::More, _) => {}
                (Step::Whole, Some(assembly)) => self.whole(watch, assembly, &mut asked),
                (Step::Incomplete, _) => {
                    watch.early.get_or_insert(format!(
                        "a reply to request {request} ended early, with a last chunk \
                         numbered 0"
                    ));
                    asked.problem = Some("the reply ended early, with a last chunk numbered 0");
                }
                _ => {
                    watch
                        .chunks
                        .get_or_insert(format!("chunk {} came out of order", chunk.chunk));
                }
            }
        }
        asked
    }

    /// Replies with status 200 to each Subscription message from the device
    /// to the suite among `replies`, as a receiver must (the common rules
    /// for Property Exchange, section 11.2).
    fn answer_subscriptions(&mut self, replies: &[Received]) {
        let mut answers = Vec::new();
        for (_, message) in self.chunks_to_me(
            replies,
            Body::Subscription(PropertyChunk::default()).sub_id(),
        ) {
            let Body::Subscription(chunk) = message.body else {
                continue;
            };
            if chunk.chunk == chunk.chunks {
                let mut reply = Header::reply(status::OK);
                reply.subscribe_id = Header::read(chunk.header)
                    .ok()
                    .and_then(|header| header.subscribe_id);
                let mut line = Vec::new();
                reply.write(&mut line);
                answers.push((chunk.request, line));
            }
        }
        for (request, line) in answers {
            let answer = PropertyChunk {
                request,
                header: &line,
                chunks: 1,
                chunk: 1,
                data: &[],
            };
            self.exchange(
                Address::FunctionBlock,
                self.them,
                Body::SubscriptionReply(answer),
            );
        }
    }

    /// Returns the device's messages to the suite among `replies` that are
    /// of the Sub-ID#2 `sub_id`, each with the SysEx that carried it.
    fn chunks_to_me<'r>(
        &self,
        replies: &'r [Received],
        sub_id: u8,
    ) -> Vec<(&'r Received, Message<'r>)> {
        let (me, them) = (self.me, self.them);
        replies
            .iter()
            .filter_map(|received| Some((received, read(received)?)))
            .filter(|(_, message)| {
                message.source == them
                    && message.destination == me
                    && message.body.sub_id() == sub_id
            })
            .collect()
    }

    /// Checks a whole reply's header, and keeps it with the data in
    /// `asked`.
    fn whole(&self, watch: &mut Watch, assembly: Assembly, asked: &mut Asked) {
        if let Err(problem) = header_rules(&assembly.header) {
            watch.headers.get_or_insert(problem);
        }
        let Ok(header) = Header::read(&assembly.header) else {
            return;
        };
        if let Some(code) = header.status.filter(|&code| !status::is_defined(code)) {
            watch.headers.get_or_insert(format!(
                "status {code}, which the common rules don't define"
            ));
        }
        let too_large = "the data is larger than the suite takes, 1 MiB";
        if assembly.too_large {
            asked.problem = Some(too_large);
            return;
        }
        match header
            .mutual_encoding
            .unwrap_or_default()
            .decode(&assembly.data, DATA_CAP)
        {
            Ok(data) => asked.reply = Some((header, data)),
            Err(DataError::TooLarge) => asked.problem = Some(too_large),
            Err(_) => {}
        }
    }

    /// Sends the device a Discovery from `from` that announces `max_sysex`
    /// bytes.
    pub(super) fn announce(&mut self, from: Muid, max_sysex: usize) {
        let mut discovery = self.discovery_body();
        discovery.max_sysex = u32::try_from(max_sysex).unwrap_or(u32::MAX);
        let message = Message::new(
            self.group,
            Address::FunctionBlock,
            from,
            Muid::BROADCAST,
            Body::Discovery(discovery),
        );
        self.exchange_message(message);
    }
}

/// Returns the chunk that a Property Exchange reply carries.
fn chunk_of<'a>(message: &Message<'a>) -> Option<PropertyChunk<'a>> {
    match message.body {
        Body::PropertyGetReply(chunk)
        | Body::PropertySetReply(chunk)
        | Body::SubscriptionReply(chunk) => Some(chunk),
        _ => None,
    }
}

/// Checks a reply's header against the common rules' format: JSON on one
/// line without whitespace between its tokens, an object whose first
/// property is the status, values that are numbers, booleans or strings,
/// and keys of up to 20 letters and digits.
fn header_rules(line: &[u8]) -> Result<(), String> {
    let mut in_string = false;
    let mut escaped = false;
    for &byte in line {
        if !(0x20..0x7F).contains(&byte) {
            return Err(format!("byte {byte:#04X}, which isn't printable ASCII"));
        }
        match (in_string, escaped, byte) {
            (true, true, _) => escaped = false,
            (true, false, b'\\') => escaped = true,
            (_, false, b'"') => in_string = !in_string,
            (false, _, b' ') => return Err("whitespace between its tokens".into()),
            _ => {}
        }
    }
    if !line.starts_with(b"{\"status\"") {
        return Err("a first property that isn't the status".into());
    }
    let value: Value =
        serde_json::from_slice(line).map_err(|_| String::from("JSON that can't be read"))?;
    let fields = value.as_object().ok_or("JSON that isn't an object")?;
    for (key, value) in fields {
        let named = key.len() <= 20
            && (key.bytes().all(|byte| byte.is_ascii_alphanumeric()) || key.starts_with("x-"))
            && !key.bytes().all(|byte| byte.is_ascii_digit());
        if !named {
            return Err(format!("the key {key}"));
        }
        if !(value.is_number() || value.is_boolean() || value.is_string()) {
            return Err(format!(
                "{key}, whose value isn't a number, a boolean or a string"
            ));
        }
    }
    Ok(())
}
