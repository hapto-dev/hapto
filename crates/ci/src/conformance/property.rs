//! The suite's checks of Property Exchange, from the initiator's side.
//!
//! The suite gets `ResourceList`, `DeviceInfo` and `ChannelList`, and checks
//! each against its schema. It gets them again as an initiator that takes 512
//! bytes, the least that one of Property Exchange may announce, gets a resource
//! that no device serves, sets `DeviceInfo`, which no device lets an initiator
//! set, and starts and ends a subscription. Every reply's header and chunks are
//! checked as they come.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use serde_json::Value;

use super::{Outcome, Port, Received, Suite, read};
use crate::property::assembly::{Assembly, Step};
use crate::property::{Chunks, Command, Header, status};
use crate::{Address, Body, Message, Muid, PropertyCapabilities, PropertyChunk, PropertyRequest};

mod schema;

/// A rule that the suite checks, and where the specifications state it.
type Rule = (&'static str, &'static str);

const CAPABILITIES: Rule = (
    "A device replies to the Property Exchange capabilities inquiry",
    "MIDI-CI section 8.6",
);
const RESOURCE_LIST: Rule = (
    "A Get of ResourceList gets status 200 and the resources that the device serves, which \
     follow its schema and don't include ResourceList",
    "the common rules for Property Exchange, sections 9.1 and 14",
);
const DEVICE_INFO: Rule = (
    "The device serves DeviceInfo, whose data follows its schema and repeats the ids of the \
     Reply to Discovery",
    "the Foundational Resources for Property Exchange, section 3",
);
const CHANNEL_LIST: Rule = (
    "The device serves ChannelList, whose data follows its schema",
    "the Foundational Resources for Property Exchange, sections 2 and 4",
);
const SMALL: Rule = (
    "A device cuts each reply to fit an initiator that takes 512 bytes",
    "MIDI-CI sections 5.5.3 and 8.3",
);
const UNKNOWN: Rule = (
    "A Get of a resource that the device doesn't serve gets a reply with status 404",
    "MIDI-CI section 8.8, and the common rules for Property Exchange, section 7.4.1",
);
const READ_ONLY: Rule = (
    "A Set of DeviceInfo, which can't be set, gets a reply with an error status",
    "MIDI-CI section 8.10, and the common rules for Property Exchange, section 10",
);
const SUBSCRIPTION: Rule = (
    "A subscription to a resource that can be subscribed to starts with status 200 and an id \
     of up to 8 characters, and ends with a reply",
    "the common rules for Property Exchange, sections 11.1 and 11.2",
);
const HEADERS: Rule = (
    "Each reply's header is one line of JSON without whitespace, with its status first, values \
     that are numbers, booleans or strings, and a status that the common rules define",
    "the common rules for Property Exchange, sections 7.1.1 and 7.4.1",
);
const CHUNKS: Rule = (
    "Each reply carries its request's id, in chunks numbered from 1 with the header in the \
     first alone, each of which fits the initiator's largest SysEx",
    "MIDI-CI sections 8.3 and 8.4",
);

/// The largest SysEx that the suite announces at first, and the least that
/// an initiator of Property Exchange may announce.
const LARGE: usize = 4096;
const LEAST: usize = 512;

/// A resource that no device serves.
const NOBODY_S: &str = "X-NoSuchResource";

/// What the suite saw of Property Exchange across its requests.
#[derive(Debug, Default)]
struct Watch {
    /// The next request id.
    next: u8,
    /// The first reply header that broke a rule.
    headers: Option<String>,
    /// The first chunk that broke a rule.
    chunks: Option<String>,
}

/// A request's reply as the suite joined it.
#[derive(Debug, Default)]
struct Asked {
    /// The header and the data, once the reply was whole.
    reply: Option<(Header, Vec<u8>)>,
    /// The largest chunk, in bytes with its `F0` and `F7`.
    largest: usize,
}

impl Asked {
    /// Returns the reply's status, if one came.
    fn status(&self) -> Option<u16> {
        self.reply.as_ref().and_then(|(header, _)| header.status)
    }

    /// Returns the data as JSON, from a reply with status 200.
    fn json(&self) -> Result<Value, String> {
        match &self.reply {
            None => Err("no reply came back".into()),
            Some((header, _)) if header.status != Some(status::OK) => {
                Err(format!("status {:?}", header.status))
            }
            Some((_, data)) => {
                serde_json::from_slice(data).map_err(|_| String::from("the data isn't JSON"))
            }
        }
    }
}

impl<P: Port + ?Sized> Suite<'_, P> {
    /// Runs the checks of Property Exchange for a device that announces it.
    ///
    /// For a device that doesn't, the suite records none of them, so its
    /// results are the same as those of a suite built without Property
    /// Exchange.
    pub(super) fn properties(&mut self, announced: bool) {
        if !announced {
            return;
        }
        let mut watch = Watch::default();
        self.property_capabilities();
        let list = self.resource_list(&mut watch);
        let info = self.device_info(&mut watch, &list);
        self.channel_list(&mut watch, &list);
        self.at_the_least(&mut watch, &info);
        self.unknown_resource(&mut watch);
        self.read_only(&mut watch, &list, info.as_deref());
        self.subscription(&mut watch, &list);
        for (rule, problem) in [(HEADERS, watch.headers), (CHUNKS, watch.chunks)] {
            let outcome = problem.map_or(Outcome::Passed, Outcome::Failed);
            self.record(rule.0, rule.1, outcome);
        }
    }

    /// Sends the capabilities inquiry.
    fn property_capabilities(&mut self) {
        let ours = PropertyCapabilities {
            requests: 1,
            major: 0,
            minor: 0,
        };
        let replies = self.exchange(
            Address::FunctionBlock,
            self.them,
            Body::PropertyCapabilities(ours),
        );
        let replied = self
            .to_me(&replies)
            .any(|message| matches!(message.body, Body::PropertyCapabilitiesReply(_)));
        let outcome = if replied {
            Outcome::Passed
        } else {
            Outcome::Failed("no reply came back".into())
        };
        self.record(CAPABILITIES.0, CAPABILITIES.1, outcome);
    }

    /// Gets `ResourceList` and checks it, and returns its entries.
    fn resource_list(&mut self, watch: &mut Watch) -> Vec<Value> {
        let asked = self.ask(watch, &Header::request("ResourceList"), LARGE);
        let list = asked.json();
        let checked = list.as_ref().map_err(String::clone).and_then(|list| {
            schema::resource_list(list)?;
            if named(list.as_array().map_or(&[], Vec::as_slice), "ResourceList").is_some() {
                return Err("it lists ResourceList".into());
            }
            Ok(())
        });
        let outcome = checked.map_or_else(Outcome::Failed, |()| Outcome::Passed);
        self.record(RESOURCE_LIST.0, RESOURCE_LIST.1, outcome);
        // The later checks read the list even when it breaks a rule, so
        // that each fault fails one check.
        list.ok()
            .and_then(|list| list.as_array().cloned())
            .unwrap_or_default()
    }

    /// Gets `DeviceInfo` and checks it against its schema and the Reply to
    /// Discovery, and returns its data.
    fn device_info(&mut self, watch: &mut Watch, list: &[Value]) -> Option<Vec<u8>> {
        let asked = self.ask(watch, &Header::request("DeviceInfo"), LARGE);
        let identity = self.results.device.map(|device| device.device.identity);
        let checked = asked.json().and_then(|info| {
            if named(list, "DeviceInfo").is_none() {
                return Err("ResourceList doesn't list it".into());
            }
            schema::device_info(&info)?;
            let Some(identity) = identity else {
                return Ok(());
            };
            let bits14 = |value: u16| Value::from([value & 0x7F, value >> 7 & 0x7F].as_slice());
            for (key, expected) in [
                (
                    "manufacturerId",
                    Value::from(identity.manufacturer.as_slice()),
                ),
                ("familyId", bits14(identity.family)),
                ("modelId", bits14(identity.model)),
                ("versionId", Value::from(identity.revision.as_slice())),
            ] {
                if info.get(key) != Some(&expected) {
                    return Err(format!("{key} isn't the Reply to Discovery's {expected}"));
                }
            }
            Ok(())
        });
        let outcome = checked.map_or_else(Outcome::Failed, |()| Outcome::Passed);
        self.record(DEVICE_INFO.0, DEVICE_INFO.1, outcome);
        asked.reply.map(|(_, data)| data)
    }

    /// Gets `ChannelList`, if `ResourceList` lists it, and checks it.
    fn channel_list(&mut self, watch: &mut Watch, list: &[Value]) {
        let outcome = if named(list, "ChannelList").is_some() {
            let asked = self.ask(watch, &Header::request("ChannelList"), LARGE);
            let checked = asked
                .json()
                .and_then(|channels| schema::channel_list(&channels));
            checked.map_or_else(Outcome::Failed, |()| Outcome::Passed)
        } else {
            Outcome::Warned("ResourceList doesn't list it".into())
        };
        self.record(CHANNEL_LIST.0, CHANNEL_LIST.1, outcome);
    }

    /// Gets `ResourceList` and `DeviceInfo` as an initiator that takes 512
    /// bytes, and checks that each reply fits it and holds the same data.
    fn at_the_least(&mut self, watch: &mut Watch, info: &Option<Vec<u8>>) {
        self.announce(LEAST);
        let list = self.ask(watch, &Header::request("ResourceList"), LEAST);
        let device = self.ask(watch, &Header::request("DeviceInfo"), LEAST);
        self.announce(LARGE);
        let largest = list.largest.max(device.largest);
        let outcome = if largest > LEAST {
            Outcome::Failed(format!("a chunk of {largest} bytes"))
        } else if device.reply.as_ref().map(|(_, data)| data) != info.as_ref() {
            Outcome::Failed("DeviceInfo's data differs at 512 bytes".into())
        } else if device.reply.is_none() || list.reply.is_none() {
            Outcome::Failed("no reply came back".into())
        } else {
            Outcome::Passed
        };
        self.record(SMALL.0, SMALL.1, outcome);
    }

    /// Gets a resource that no device serves.
    fn unknown_resource(&mut self, watch: &mut Watch) {
        let asked = self.ask(watch, &Header::request(NOBODY_S), LARGE);
        let outcome = match asked.status() {
            None => Outcome::Failed("no reply came back".into()),
            Some(status::NOT_FOUND) => Outcome::Passed,
            Some(code) if status::is_success(code) => Outcome::Failed(format!("status {code}")),
            Some(code) => Outcome::Warned(format!("status {code} instead")),
        };
        self.record(UNKNOWN.0, UNKNOWN.1, outcome);
    }

    /// Sets `DeviceInfo` to the data that the device gave, unless
    /// `ResourceList` says that it can be set.
    fn read_only(&mut self, watch: &mut Watch, list: &[Value], info: Option<&[u8]>) {
        let can_set = named(list, "DeviceInfo")
            .and_then(|entry| entry.get("canSet"))
            .and_then(Value::as_str)
            .is_some_and(|can_set| can_set != "none");
        let outcome = match info {
            _ if can_set => Outcome::Skipped("ResourceList says that DeviceInfo can be set".into()),
            None => Outcome::Skipped("DeviceInfo didn't come back".into()),
            Some(data) => {
                let set = Header::request("DeviceInfo");
                let asked = self.ask_with(watch, PropertyRequest::Set, &set, data, LARGE);
                match asked.status() {
                    None => Outcome::Failed("no reply came back".into()),
                    Some(code) if status::is_success(code) => {
                        Outcome::Warned(format!("status {code}"))
                    }
                    Some(_) => Outcome::Passed,
                }
            }
        };
        self.record(READ_ONLY.0, READ_ONLY.1, outcome);
    }

    /// Starts and ends a subscription to the first resource that `ResourceList`
    /// says can be subscribed to.
    fn subscription(&mut self, watch: &mut Watch, list: &[Value]) {
        let subscribable = list.iter().find_map(|entry| {
            let can = entry.get("canSubscribe").and_then(Value::as_bool) == Some(true);
            entry
                .get("resource")
                .and_then(Value::as_str)
                .filter(|_| can)
        });
        let outcome = match subscribable {
            None => {
                Outcome::Skipped("ResourceList lists no resource that can be subscribed to".into())
            }
            Some(resource) => {
                let mut start = Header::request(resource);
                start.command = Some(Command::Start);
                let asked = self.ask_with(watch, PropertyRequest::Subscription, &start, &[], LARGE);
                match asked.reply {
                    None => Outcome::Failed("no reply to the start came back".into()),
                    Some((header, _)) if header.status != Some(status::OK) => {
                        Outcome::Failed(format!("status {:?} for the start", header.status))
                    }
                    Some((header, _)) => self.end(watch, header.subscribe_id),
                }
            }
        };
        self.record(SUBSCRIPTION.0, SUBSCRIPTION.1, outcome);
    }

    /// Ends the subscription `id` that a start's reply gave.
    fn end(&mut self, watch: &mut Watch, id: Option<String>) -> Outcome {
        let fits = |id: &str| {
            (1..=8).contains(&id.len())
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        };
        let Some(id) = id.filter(|id| fits(id)) else {
            return Outcome::Failed("the start's reply has no id of up to 8 characters".into());
        };
        let mut end = Header::subscription(Command::End);
        end.subscribe_id = Some(id);
        let asked = self.ask_with(watch, PropertyRequest::Subscription, &end, &[], LARGE);
        match asked.status() {
            None => Outcome::Failed("no reply to the end came back".into()),
            Some(code) if status::is_success(code) => Outcome::Passed,
            Some(code) => Outcome::Failed(format!("status {code} for the end")),
        }
    }

    /// Sends the device a Discovery that announces `max_sysex` bytes.
    fn announce(&mut self, max_sysex: usize) {
        let mut discovery = self.discovery_body();
        discovery.max_sysex = u32::try_from(max_sysex).unwrap_or(u32::MAX);
        self.exchange(
            Address::FunctionBlock,
            Muid::BROADCAST,
            Body::Discovery(discovery),
        );
    }

    /// Sends a Get with `header`, and returns the reply as it came.
    fn ask(&mut self, watch: &mut Watch, header: &Header, max_sysex: usize) -> Asked {
        self.ask_with(watch, PropertyRequest::Get, header, &[], max_sysex)
    }

    /// Sends a request of one chunk with `header` and `data`, joins the
    /// reply's chunks, and notes in `watch` the first reply header and the
    /// first chunk that break a rule, for an initiator that takes
    /// `max_sysex` bytes.
    fn ask_with(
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
        let mut asked = Asked::default();
        let mut joining: Option<Assembly> = None;
        for (received, message) in self.chunks_to_me(&replies, reply_to) {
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
            let step = match &mut joining {
                Some(assembly) => assembly.push(&chunk),
                None => match Assembly::start(&chunk, usize::MAX) {
                    Some((assembly, step)) => {
                        joining = Some(assembly);
                        step
                    }
                    None => Step::OutOfSequence,
                },
            };
            match step {
                Step::More => {}
                Step::Whole => {
                    if let Some(assembly) = joining.take() {
                        asked.reply = self.whole(watch, assembly);
                    }
                }
                Step::Incomplete | Step::OutOfSequence => {
                    watch
                        .chunks
                        .get_or_insert(format!("chunk {} came out of order", chunk.chunk));
                    joining = None;
                }
            }
        }
        asked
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

    /// Checks a whole reply's header, and returns it with the data.
    fn whole(&self, watch: &mut Watch, assembly: Assembly) -> Option<(Header, Vec<u8>)> {
        if let Err(problem) = header_rules(&assembly.header) {
            watch.headers.get_or_insert(problem);
        }
        let header = Header::read(&assembly.header).ok()?;
        if let Some(code) = header.status.filter(|&code| !status::is_defined(code)) {
            watch.headers.get_or_insert(format!(
                "status {code}, which the common rules don't define"
            ));
        }
        let data = header
            .mutual_encoding
            .unwrap_or_default()
            .decode(&assembly.data, usize::MAX)
            .ok()?;
        Some((header, data))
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

/// Returns the `ResourceList` entry for `resource`.
fn named<'a>(list: &'a [Value], resource: &str) -> Option<&'a Value> {
    list.iter()
        .find(|entry| entry.get("resource").and_then(Value::as_str) == Some(resource))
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
