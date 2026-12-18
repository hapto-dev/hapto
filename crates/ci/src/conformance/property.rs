//! The suite's checks of Property Exchange, from the initiator's side.
//!
//! The suite gets `ResourceList`, `DeviceInfo` and `ChannelList`, and checks
//! each against its schema, and then `ProgramList` and the controller lists
//! through `ChannelList`'s links (in `programs.rs` and `controllers.rs`). It
//! gets the first two again from another MUID that takes 512 bytes, the
//! least that an initiator of Property Exchange may announce, and
//! invalidates that MUID afterwards. It gets a resource that no
//! device serves, sets `DeviceInfo`, which no device lets an initiator set,
//! and starts and ends a subscription. Every reply's header and chunks are
//! checked as they come.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use serde_json::Value;

use super::{Outcome, Port, Suite};
use crate::property::{Command, Header, status};
use crate::{Address, Body, Muid, PropertyCapabilities, PropertyRequest};

mod ask;
mod controllers;
mod programs;
mod schema;

use ask::{Asked, Watch};
use schema::Stated;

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
    "MIDI-CI section 8.10, the common rules for Property Exchange, section 14.3, and the \
     Foundational Resources for Property Exchange, section 3.4",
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
        let info = self.device_info(&mut watch, list.as_deref());
        let channels = self.channel_list(&mut watch, list.as_deref());
        self.program_list(&mut watch, list.as_deref(), channels.as_ref());
        self.controller_lists(&mut watch, list.as_deref(), channels.as_ref());
        self.at_the_least(&mut watch, info.as_deref());
        self.unknown_resource(&mut watch);
        let list = list.unwrap_or_default();
        self.read_only(&mut watch, &list, info.as_deref());
        self.subscription(&mut watch, &list);
        let headers = watch.headers.map_or(Outcome::Passed, Outcome::Failed);
        self.record(HEADERS.0, HEADERS.1, headers);
        // A device may end a reply early when its data is bad, which the
        // suite notes but doesn't count against the chunks' rules.
        let chunks = match (watch.chunks, watch.early) {
            (Some(problem), _) => Outcome::Failed(problem),
            (None, Some(early)) => Outcome::Warned(early),
            (None, None) => Outcome::Passed,
        };
        self.record(CHUNKS.0, CHUNKS.1, chunks);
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

    /// Gets `ResourceList` and checks it, and returns its entries, if it
    /// came.
    fn resource_list(&mut self, watch: &mut Watch) -> Option<Vec<Value>> {
        let asked = self.ask(watch, &Header::request("ResourceList"), LARGE);
        let list = asked.json();
        let checked = list.as_ref().map_err(Clone::clone).and_then(|list| {
            schema::resource_list(list)?;
            if named(list.as_array().map_or(&[], Vec::as_slice), "ResourceList").is_some() {
                return Err("it lists ResourceList".into());
            }
            Ok(())
        });
        let data = list.as_ref().ok();
        let outcome = match (
            checked,
            data.and_then(schema::miscased),
            data.and_then(schema::require_id),
            data.and_then(schema::restated),
        ) {
            (Err(problem), ..) => Outcome::Failed(problem),
            (Ok(()), Some(name), ..) => Outcome::Warned(format!(
                "it names the encoding {name}, which the schema spells otherwise"
            )),
            (Ok(()), None, Some(resource), _) => Outcome::Warned(format!(
                "its entry for {resource} says requireId, which the common rules name \
                 requireResId"
            )),
            (Ok(()), None, None, Some(Stated::Default(resource, property))) => {
                Outcome::Warned(format!(
                    "its entry for {resource} states {property} at the resource's default, \
                     which the entry can leave out"
                ))
            }
            (Ok(()), None, None, Some(Stated::Override(resource, property))) => {
                Outcome::Warned(format!(
                    "its entry for {resource} overrides the default of {property}, which the \
                     common rules don't allow for a resource that the MIDI Association defines"
                ))
            }
            (Ok(()), None, None, Some(Stated::Schema(resource))) => Outcome::Warned(format!(
                "its entry for {resource} states a schema, which the resource's own \
                 specification defines"
            )),
            (Ok(()), None, None, None) => Outcome::Passed,
        };
        self.record(RESOURCE_LIST.0, RESOURCE_LIST.1, outcome);
        // The later checks read the list even when it breaks a rule, so
        // that each fault fails one check.
        list.ok().and_then(|list| list.as_array().cloned())
    }

    /// Gets `DeviceInfo` and checks it against its schema, `ResourceList` if
    /// it came, and the Reply to Discovery, and returns its data.
    fn device_info(&mut self, watch: &mut Watch, list: Option<&[Value]>) -> Option<Vec<u8>> {
        let asked = self.ask(watch, &Header::request("DeviceInfo"), LARGE);
        let identity = self.results.device.map(|device| device.device.identity);
        let checked = asked.json().and_then(|info| {
            if list.is_some_and(|list| named(list, "DeviceInfo").is_none()) {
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

    /// Gets `ChannelList`, if `ResourceList` came and lists it, checks it,
    /// and returns its data, if it came.
    fn channel_list(&mut self, watch: &mut Watch, list: Option<&[Value]>) -> Option<Value> {
        let mut data = None;
        let outcome = match list.map(|list| named(list, "ChannelList")) {
            None => Outcome::Skipped("ResourceList didn't come back".into()),
            Some(None) => Outcome::Warned("ResourceList doesn't list it".into()),
            Some(Some(_)) => {
                let asked = self.ask(watch, &Header::request("ChannelList"), LARGE);
                // The data goes on to the checks of `ProgramList` even
                // when it fails its schema, which this check reports.
                let checked = asked.json().and_then(|channels| {
                    let checked = schema::channel_list(&channels);
                    data = Some(channels);
                    checked
                });
                checked.map_or_else(Outcome::Failed, |()| Outcome::Passed)
            }
        };
        self.record(CHANNEL_LIST.0, CHANNEL_LIST.1, outcome);
        data
    }

    /// Gets `ResourceList` and `DeviceInfo` from another MUID that takes 512
    /// bytes, and checks that each reply fits it and that `DeviceInfo` holds
    /// the same JSON as `info`. A device need not hear a second Discovery
    /// from the same MUID, so the suite takes another and invalidates it
    /// afterwards.
    fn at_the_least(&mut self, watch: &mut Watch, info: Option<&[u8]>) {
        let me = self.me;
        self.me = self.another_muid();
        self.announce(self.me, LEAST);
        let list = self.ask(watch, &Header::request("ResourceList"), LEAST);
        let device = self.ask(watch, &Header::request("DeviceInfo"), LEAST);
        let target = self.me;
        self.exchange(
            Address::FunctionBlock,
            Muid::BROADCAST,
            Body::InvalidateMuid { target },
        );
        self.me = me;
        let largest = list.largest.max(device.largest);
        let json = |data: &[u8]| serde_json::from_slice::<Value>(data).ok();
        let outcome = if largest > LEAST {
            Outcome::Failed(format!("a chunk of {largest} bytes"))
        } else if device.reply.as_ref().map(|(_, data)| json(data)) != info.map(json) {
            Outcome::Failed("DeviceInfo's data differs at 512 bytes".into())
        } else if device.reply.is_none() || list.reply.is_none() {
            Outcome::Failed("no reply came back".into())
        } else {
            Outcome::Passed
        };
        self.record(SMALL.0, SMALL.1, outcome);
    }

    /// Returns a MUID that is neither the suite's nor the device's.
    fn another_muid(&self) -> Muid {
        [0x0555_5555, 0x0AAA_AAAA, 0x0333_3333]
            .into_iter()
            .map(|bits| Muid::from_random(self.me.value() ^ bits))
            .find(|muid| *muid != self.me && *muid != self.them)
            .unwrap_or(self.me)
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

    /// Starts and ends a subscription to the first resource that
    /// `ResourceList` says can be subscribed to without a resource id.
    fn subscription(&mut self, watch: &mut Watch, list: &[Value]) {
        let subscribable = list.iter().find_map(|entry| {
            let can = entry.get("canSubscribe").and_then(Value::as_bool) == Some(true);
            entry
                .get("resource")
                .and_then(Value::as_str)
                .filter(|_| can && !requires_res_id(entry))
        });
        let outcome = match subscribable {
            None => Outcome::Skipped(
                "ResourceList lists no resource that can be subscribed to without a resId".into(),
            ),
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
        let asked: Asked = self.ask_with(watch, PropertyRequest::Subscription, &end, &[], LARGE);
        match asked.status() {
            None => Outcome::Failed("no reply to the end came back".into()),
            Some(code) if status::is_success(code) => Outcome::Passed,
            Some(code) => Outcome::Failed(format!("status {code} for the end")),
        }
    }
}

/// Returns the `ResourceList` entry for `resource`.
fn named<'a>(list: &'a [Value], resource: &str) -> Option<&'a Value> {
    list.iter()
        .find(|entry| entry.get("resource").and_then(Value::as_str) == Some(resource))
}

/// Returns whether a request of the resource of `ResourceList`'s `entry`
/// needs a `resId`: as the entry says, in `requireResId` or the Controller
/// Resources' `requireId`, or else by the resource's default. Among others,
/// `ProgramList`, `ChCtrlList` and `CtrlMapList` need one by default (the
/// `ProgramList` specification, section 2.4, and the Controller Resources,
/// sections 3.2 and 4.2), and the common rules for Property Exchange
/// default a resource to none (section 14.3).
fn requires_res_id(entry: &Value) -> bool {
    let said = entry.get("requireResId").or_else(|| entry.get("requireId"));
    said.and_then(Value::as_bool).unwrap_or_else(|| {
        entry
            .get("resource")
            .and_then(Value::as_str)
            .is_some_and(|resource| schema::defaults(resource).require_res_id)
    })
}
