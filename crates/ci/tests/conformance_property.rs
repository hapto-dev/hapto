//! Tests of the conformance suite's checks of Property Exchange:
//! - The responder passes each of them, and its profiles end as they were.
//! - A device that breaks one rule fails or warns on the check for that rule,
//!   for the reason that it broke it: a missing reply to the capabilities
//!   inquiry, a `ResourceList` that lists itself or no `ChannelList`, breaks
//!   its schema, spells an encoding in another case, says `requireId`, states a
//!   schema for `DeviceInfo` or the default `canGet` or `canSet` of
//!   `ChannelList`, or doesn't come, one whose resource to subscribe to
//!   overrides its default and needs a resId, `DeviceInfo` without a model,
//!   with another family or with status 201, a `ChannelList` entry at channel
//!   0, a `ChannelList` past the suite's cap or that ends early, replies too
//!   large for 512 bytes, a found resource that no device serves or another
//!   error status for it, a Set of `DeviceInfo` that succeeds or gets no reply,
//!   a subscription's start or end refused or without a reply, a subscription
//!   id too long, headers with spaces, the status last, a key that isn't a
//!   name, a value that is an object or a status that isn't defined, another
//!   request id, and a header in a later chunk. A `ResourceList` that also
//!   lists an `X-` resource with a schema and `requireResId`, and `LocalOn`
//!   with another `canSet`, passes.
//! - A device with programs passes the checks of `ProgramList`, and one fails
//!   or warns on the rule that it breaks: a link whose `resId` gets 404, a
//!   `ResourceList` that doesn't list `ProgramList` that a link reaches, no
//!   link at all, an entry without `bankPC`, no `totalCount`, a page without
//!   the entries that it asks for, a page past the end with an entry, a page
//!   with another `totalCount`, a list that isn't an array, a refused page past
//!   the end, and `ResourceList` saying that the list has no pages or needs no
//!   `resId`, or stating the `canPaginate` that `ProgramList`'s specification
//!   sets. A `ResourceList` that lists `ProgramList` first with its defaults
//!   left out passes, because the suite subscribes to a resource that needs no
//!   `resId`. The suite follows at most eight links, and gets the list without
//!   a `resId` when `ResourceList` says it needs none. A device without
//!   programs, and one whose `ChannelList` doesn't come, get them skipped, and
//!   one whose `ChannelList` fails its schema gets them still.
//! - A device with controllers passes the checks of the controller lists,
//!   and one fails or warns on the rule that it breaks: a controller named
//!   twice, `minMax` with `stepCount`, `valueSelect` without a `ctrlMapId`,
//!   an entry of `AllCtrlList` without a channel, a list out of order of
//!   priority, no link to `ChCtrlList`, a link whose `resId` gets 404, a
//!   link to a `ChCtrlList` that `ResourceList` doesn't list, an
//!   `AllCtrlList` or a map that gets 404, a map entry without a title or a
//!   value, and no `CtrlMapList` in `ResourceList`.
//! - An entry of a controller list fails without a `ctrlIndex` that its
//!   `ctrlType` needs, with one that doesn't fit its `ctrlType`, when it
//!   breaks its schema, with a `paramPath` that isn't a JSON Pointer of up
//!   to 256 bytes, a `ctrlMapId` with another character or a `minMax` out
//!   of order. Two entries for one message pass when one only sends it and
//!   the other only reads it.
//! - The suite gets at most eight collections of `ChCtrlList` and eight
//!   maps, and doesn't subscribe to `ChCtrlList` or `CtrlMapList` without a
//!   `resId` when `ResourceList` doesn't say whether they need one. A device
//!   without controllers or `ResourceList` gets the checks of the controller
//!   lists skipped. One without `ChannelList` or `ChCtrlList` gets the
//!   link's check skipped, and the others run on the lists that come.
//! - Data that differs only in its whitespace at 512 bytes, and a link with
//!   the properties of an action or another property, pass.
//! - The suite gets the replies at 512 bytes from another MUID, which it
//!   invalidates afterwards, and replies to a device's Subscription message.
//! - A device that doesn't announce Property Exchange gets none of the
//!   checks. None of these devices announces Process Inquiry, so its checks
//!   are skipped.

#![cfg(feature = "pe")]

mod common;

use std::fmt::Write as _;

use common::pe::{pe_config, pe_rig};
use common::rig::{Rig, TestDevice};
use hapto_ci::conformance::{self, Loopback, Outcome, Port, Results};
use hapto_ci::property::{Chunks, Header};
use hapto_ci::{Address, Body, Message, Muid, PropertyChunk};
use serde_json::{Value, json};

/// A rule that a [`Faulty`] port breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// None, so the port's joining and cutting again is checked alone.
    Nothing,
    NoCapabilities,
    ListsItself,
    NoChannelList,
    NoModel,
    OtherFamily,
    ChannelZero,
    IgnoresSmallSysEx,
    FindsAnything,
    NotFoundAs400,
    NotFoundAs418,
    SetsDeviceInfo,
    NoSetReply,
    LongSubscribeId,
    Spaces,
    StatusLast,
    OtherRequestId,
    HeaderTwice,
    ExtraProperty,
    OtherAtSmall,
    BadResourceList,
    MiscasedEncoding,
    RequiresResId,
    /// `ResourceList`'s entry for `DeviceInfo` states a schema.
    StatesSchema,
    /// `ResourceList`'s entry for `ChannelList` states the default `canGet`.
    StatesCanGet,
    /// `ResourceList`'s entry for `ChannelList` states the default `canSet`.
    StatesCanSet,
    /// None, but `ResourceList` also lists an `X-` resource with a schema and
    /// `requireResId`, and `LocalOn`, whose `canSet` an entry may change, with
    /// another `canSet`.
    ListsOthers,
    NoResourceList,
    Accepted,
    Huge,
    EndsEarly,
    OddKey,
    ObjectValue,
    StartRefused,
    NoStartReply,
    EndRefused,
    NoEndReply,
    SpacedAtSmall,
    LinkWithAction,
    /// None, but the device sends the suite a notify after the start of a
    /// subscription.
    Notifies,
    BrokenLink,
    UnlistedPrograms,
    Unlinked,
    NoBankPc,
    NoTotalCount,
    WrongPage,
    EntryPastTheEnd,
    PageCount,
    ListAsObject,
    RefusesPastTheEnd,
    NoPages,
    NoResIdNeeded,
    /// `ResourceList`'s entry for `ProgramList` states the `canPaginate`
    /// that `ProgramList`'s specification sets.
    RestatedDefault,
    ManyLinks,
    /// None, but `ResourceList` lists `ProgramList` first, with only the
    /// keys that differ from the defaults.
    MinimalProgramList,
    CtrlTwice,
    CtrlBothRanges,
    CtrlNoMapId,
    AllNoChannel,
    CtrlUnordered,
    CtrlUnlinked,
    CtrlLinkBroken,
    MapBroken,
    NoMapList,
    /// A map's entry without its value.
    MapNoValue,
    /// `ResourceList` lists neither `ChCtrlList`, which `ChannelList` links,
    /// nor `AllCtrlList`.
    CtrlUnlisted,
    /// The Get of `ChannelList` gets status 404.
    CtrlNoChannelList,
    /// The same, and `ResourceList` doesn't list `AllCtrlList`.
    CtrlNoChannelListOrAll,
    /// `ResourceList` lists `AllCtrlList` but not `ChCtrlList`, and
    /// `ChannelList` doesn't link it.
    AllAlone,
    /// The Get of `AllCtrlList` gets status 404.
    AllRefused,
    /// The Get of each `CtrlMapList` gets status 404.
    MapRefused,
    /// `ChannelList` links nine collections of `ChCtrlList`, of which only
    /// the ninth gets status 404.
    ManyCtrlLinks,
    /// `ChCtrlList` names nine maps, of which only the ninth gets status
    /// 404.
    ManyMaps,
    /// `ChCtrlList` holds the port's `entries`, and a Get of a map that the
    /// device doesn't have gets one.
    CtrlEntries,
    /// None, but `ResourceList` lists `CtrlMapList` and `ChCtrlList` first,
    /// each of which can be subscribed to, without `requireResId`.
    MinimalCtrlLists,
    /// `ResourceList`'s entry for `ChannelList` says `"requireId": true`.
    RequireId,
}

impl Fault {
    /// Returns whether the fault's device lists controllers.
    fn controllers(self) -> bool {
        matches!(
            self,
            Fault::CtrlTwice
                | Fault::CtrlBothRanges
                | Fault::CtrlNoMapId
                | Fault::AllNoChannel
                | Fault::CtrlUnordered
                | Fault::CtrlUnlinked
                | Fault::CtrlLinkBroken
                | Fault::MapBroken
                | Fault::NoMapList
                | Fault::MapNoValue
                | Fault::CtrlUnlisted
                | Fault::CtrlNoChannelList
                | Fault::CtrlNoChannelListOrAll
                | Fault::AllAlone
                | Fault::AllRefused
                | Fault::MapRefused
                | Fault::ManyCtrlLinks
                | Fault::ManyMaps
                | Fault::CtrlEntries
                | Fault::MinimalCtrlLists
        )
    }
}

/// A port to a responder that breaks one rule of Property Exchange.
struct Faulty {
    rig: Rig,
    fault: Fault,
    /// The MUID and the largest SysEx of each Discovery that the suite sent.
    discoveries: Vec<(Muid, u32)>,
    /// The MUIDs that the suite invalidated.
    invalidated: Vec<Muid>,
    /// How many Replies to Subscription the suite sent.
    answered: usize,
    /// The suite's request under way, as its first chunk named it.
    asked: Asked,
    /// The resource and the `resId` of each Get without a page.
    gets: Vec<(String, Option<String>)>,
    /// What `ChCtrlList` holds for [`Fault::CtrlEntries`].
    entries: Value,
}

/// The suite's request that a reply answers.
#[derive(Debug)]
struct Asked {
    resource: String,
    res_id: Option<String>,
    set: bool,
    subscription: bool,
    /// The suite's MUID that sent it, and the largest SysEx that it takes.
    from: Muid,
    max_sysex: u32,
    /// Whether it asks for a page, with an offset or a limit.
    paged: bool,
    /// The page's offset, if any.
    offset: Option<u32>,
}

impl Faulty {
    fn new(fault: Fault) -> Faulty {
        // A long model name makes `DeviceInfo` longer than 512 bytes, so the
        // check at 512 bytes reads it in chunks.
        let mut config = pe_config();
        if let Some(pe) = &mut config.property_exchange {
            pe.model = "Upright ".repeat(60);
        }
        let mut device = TestDevice::with_programs();
        if fault.controllers() {
            device.controllers = TestDevice::with_controllers().controllers;
        }
        Faulty {
            rig: Rig::with(config, device),
            fault,
            discoveries: Vec::new(),
            invalidated: Vec::new(),
            answered: 0,
            gets: Vec::new(),
            entries: Value::Null,
            asked: Asked {
                resource: String::new(),
                res_id: None,
                set: false,
                subscription: false,
                from: Muid::BROADCAST,
                max_sysex: 4096,
                paged: false,
                offset: None,
            },
        }
    }

    /// Returns a port to a device with controllers whose `ChCtrlList` holds
    /// `entries`.
    fn with_entries(entries: Value) -> Faulty {
        Faulty {
            entries,
            ..Faulty::new(Fault::CtrlEntries)
        }
    }

    /// Returns the `resId` of each Get of `resource` without a page.
    fn gets_of(&self, resource: &str) -> Vec<Option<&str>> {
        self.gets
            .iter()
            .filter(|(name, _)| name == resource)
            .map(|(_, id)| id.as_deref())
            .collect()
    }

    /// Changes a reply's header and data as a responder that breaks the
    /// fault's rule would send them.
    fn rewrite(&self, asked: &Asked, header: &mut Header, data: &mut Value) {
        let small = asked.max_sysex == 512;
        let get = !asked.set && !asked.subscription;
        match (self.fault, asked.resource.as_str()) {
            (Fault::ListsItself, "ResourceList") => {
                data.as_array_mut()
                    .expect("a list")
                    .push(json!({"resource": "ResourceList"}));
            }
            (Fault::NoChannelList, "ResourceList") => {
                data.as_array_mut()
                    .expect("a list")
                    .retain(|entry| entry["resource"] != "ChannelList");
            }
            (Fault::NoModel, "DeviceInfo") if !asked.set => {
                data.as_object_mut().expect("an object").remove("model");
            }
            (Fault::OtherFamily, "DeviceInfo") if !asked.set => data["familyId"] = json!([2, 0]),
            (Fault::ChannelZero, "ChannelList") if data.is_array() => data[0]["channel"] = json!(0),
            (Fault::FindsAnything, "X-NoSuchResource") => {
                *header = Header::reply(200);
                *data = json!({});
            }
            (Fault::NotFoundAs400, "X-NoSuchResource") => header.status = Some(400),
            (Fault::NotFoundAs418, "X-NoSuchResource") => header.status = Some(418),
            (Fault::SetsDeviceInfo, "DeviceInfo") if asked.set => *header = Header::reply(200),
            (Fault::ExtraProperty, "DeviceInfo") if !asked.set => data["colour"] = json!(1),
            (Fault::OtherAtSmall, "DeviceInfo") if !asked.set && small => {
                data["model"] = json!("Another");
            }
            (Fault::LongSubscribeId, _) if header.subscribe_id.is_some() => {
                header.subscribe_id = Some("subscription1".into());
            }
            _ => self.rewrite_more(asked, header, data, get),
        }
    }

    /// Changes a reply as [`Faulty::rewrite`] does, for the later faults.
    fn rewrite_more(&self, asked: &Asked, header: &mut Header, data: &mut Value, get: bool) {
        let entries = |data: &mut Value| data.as_array_mut().expect("a list").clone();
        match (self.fault, asked.resource.as_str()) {
            (Fault::BadResourceList, "ResourceList") => data[0]["canGet"] = json!(1),
            (Fault::MiscasedEncoding, "ResourceList") => {
                for entry in entries(data).iter().enumerate() {
                    data[entry.0]["encodings"] = json!(["ASCII", "MCoded7"]);
                }
            }
            (Fault::RequiresResId, "ResourceList") => {
                for (index, entry) in entries(data).iter().enumerate() {
                    if entry["resource"] == "ChannelList" {
                        data[index]["requireResId"] = json!(true);
                    }
                }
            }
            (Fault::StatesSchema, "ResourceList") => {
                state(
                    data,
                    "DeviceInfo",
                    "schema",
                    json!({"title": "Device Info"}),
                );
            }
            (Fault::StatesCanGet, "ResourceList") => {
                state(data, "ChannelList", "canGet", json!(true));
            }
            (Fault::StatesCanSet, "ResourceList") => {
                state(data, "ChannelList", "canSet", json!("none"));
            }
            (Fault::ListsOthers, "ResourceList") => {
                let list = data.as_array_mut().expect("a list");
                list.push(json!({
                    "resource": "X-Patch",
                    "requireResId": true,
                    "schema": {"title": "Patch"},
                }));
                list.push(json!({"resource": "LocalOn", "canSet": "none"}));
            }
            (Fault::NoResourceList, "ResourceList") => {
                *header = Header::reply(404);
                *data = Value::Null;
            }
            (Fault::Accepted, "DeviceInfo") if get => header.status = Some(201),
            (Fault::Huge, "ChannelList") if get => {
                data[0]["x-pad"] = json!("a".repeat((1 << 20) + 1));
            }
            (Fault::SpacedAtSmall | Fault::LinkWithAction, "DeviceInfo") if get => {
                data["links"] = json!([{
                    "resource": "X-AudioOutList",
                    "resId": "ch1",
                    "role": "selectorAction",
                    "title": "Stereo Main",
                    "selectedProperty": "output",
                    "actionResource": "X-Output",
                    "actionResId": "ch1",
                    "colour": "red",
                }]);
            }
            (Fault::StartRefused, "ChannelList") if asked.subscription => {
                *header = Header::reply(400);
            }
            (Fault::EndRefused, "") if asked.subscription => *header = Header::reply(404),
            _ => self.rewrite_programs(asked, header, data, get),
        }
    }

    /// Changes a reply as [`Faulty::rewrite`] does, for the faults of
    /// `ProgramList`.
    fn rewrite_programs(&self, asked: &Asked, header: &mut Header, data: &mut Value, get: bool) {
        match (self.fault, asked.resource.as_str()) {
            (Fault::BrokenLink, "ChannelList") if get => {
                data[0]["links"][0]["resId"] = json!("nothing");
            }
            (Fault::UnlistedPrograms, "ResourceList") => {
                data.as_array_mut()
                    .expect("a list")
                    .retain(|entry| entry["resource"] != "ProgramList");
            }
            (Fault::Unlinked, "ChannelList") if get => {
                data[0].as_object_mut().expect("an entry").remove("links");
            }
            // In every reply, so the pages still agree with the whole list.
            (Fault::NoBankPc, "ProgramList") if get => {
                for entry in data.as_array_mut().expect("a list") {
                    if entry["title"] == "Upright" {
                        entry.as_object_mut().expect("an entry").remove("bankPC");
                    }
                }
            }
            (Fault::NoTotalCount, "ProgramList") if get => header.total_count = None,
            (Fault::WrongPage, "ProgramList") if get && asked.paged => *data = json!([]),
            _ => self.rewrite_more_programs(asked, header, data, get),
        }
    }

    /// Changes a reply as [`Faulty::rewrite_programs`] does, for the later
    /// faults of `ProgramList`.
    fn rewrite_more_programs(
        &self,
        asked: &Asked,
        header: &mut Header,
        data: &mut Value,
        get: bool,
    ) {
        let past_the_end = asked.offset.is_some_and(|offset| offset >= 3);
        let mut program_list = |key: &str, value: Value| {
            for entry in data.as_array_mut().expect("a list") {
                if entry["resource"] == "ProgramList" {
                    entry[key] = value.clone();
                }
            }
        };
        match (self.fault, asked.resource.as_str()) {
            (Fault::EntryPastTheEnd, "ProgramList") if get && past_the_end => {
                *data = json!([{"title": "Felt", "bankPC": [0, 1, 0]}]);
            }
            (Fault::PageCount, "ProgramList") if get && asked.paged => {
                header.total_count = Some(4);
            }
            (Fault::ListAsObject, "ProgramList") if get && !asked.paged => *data = json!({}),
            (Fault::RefusesPastTheEnd, "ProgramList") if get && past_the_end => {
                *header = Header::reply(400);
                header.message = Some("No such page.".into());
                *data = Value::Null;
            }
            (Fault::NoPages, "ResourceList") => program_list("canPaginate", json!(false)),
            (Fault::NoResIdNeeded, "ResourceList") => program_list("requireResId", json!(false)),
            (Fault::RestatedDefault, "ResourceList") => program_list("canPaginate", json!(true)),
            (Fault::MinimalProgramList, "ResourceList") => {
                let list = data.as_array_mut().expect("a list");
                list.retain(|entry| entry["resource"] != "ProgramList");
                list.insert(0, json!({"resource": "ProgramList", "canSubscribe": true}));
            }
            (Fault::NoResIdNeeded, "ChannelList") if get => {
                data[0].as_object_mut().expect("an entry").remove("links");
            }
            (Fault::ManyLinks, "ChannelList") if get => {
                let links: Vec<Value> = (0..10)
                    .map(|index| {
                        let id = if index == 0 {
                            "programs".into()
                        } else {
                            format!("c{index}")
                        };
                        json!({"resource": "ProgramList", "resId": id})
                    })
                    .collect();
                data[0]["links"] = json!(links);
            }
            _ => self.rewrite_controllers(asked, header, data, get),
        }
    }

    /// Changes a reply as [`Faulty::rewrite`] does, for the faults of the
    /// controller lists.
    fn rewrite_controllers(&self, asked: &Asked, header: &mut Header, data: &mut Value, get: bool) {
        let lists = matches!(asked.resource.as_str(), "ChCtrlList" | "AllCtrlList");
        let entries = |data: &mut Value| data.as_array_mut().expect("a list").clone();
        match (self.fault, asked.resource.as_str()) {
            (Fault::CtrlTwice, "ChCtrlList") if get => {
                let first = data[0].clone();
                data.as_array_mut().expect("a list").push(first);
            }
            (Fault::CtrlBothRanges, _) if get && lists => {
                for entry in data.as_array_mut().expect("a list") {
                    if entry.get("stepCount").is_some() {
                        entry["minMax"] = json!([0, 100]);
                    }
                }
            }
            (Fault::CtrlNoMapId, _) if get && lists => {
                for entry in data.as_array_mut().expect("a list") {
                    entry.as_object_mut().expect("an entry").remove("ctrlMapId");
                }
            }
            (Fault::AllNoChannel, "AllCtrlList") if get => {
                for entry in data.as_array_mut().expect("a list") {
                    entry.as_object_mut().expect("an entry").remove("channel");
                }
            }
            (Fault::CtrlUnordered, "ChCtrlList") if get => {
                let mut reversed = entries(data);
                reversed.reverse();
                *data = Value::Array(reversed);
            }
            (Fault::CtrlUnlinked | Fault::AllAlone, "ChannelList") if get => {
                data[0]["links"]
                    .as_array_mut()
                    .expect("links")
                    .retain(|link| link["resource"] != "ChCtrlList");
            }
            (Fault::CtrlLinkBroken, "ChannelList") if get => {
                for link in data[0]["links"].as_array_mut().expect("links") {
                    if link["resource"] == "ChCtrlList" {
                        link["resId"] = json!("nothing");
                    }
                }
            }
            (Fault::MapBroken, "CtrlMapList") if get => {
                data[0].as_object_mut().expect("an entry").remove("title");
            }
            (Fault::MapNoValue, "CtrlMapList") if get => {
                data[0].as_object_mut().expect("an entry").remove("value");
            }
            (Fault::NoMapList, "ResourceList") => unlist(data, "CtrlMapList"),
            (Fault::CtrlUnlisted, "ResourceList") => {
                unlist(data, "ChCtrlList");
                unlist(data, "AllCtrlList");
            }
            (Fault::AllAlone, "ResourceList") => unlist(data, "ChCtrlList"),
            (Fault::CtrlNoChannelListOrAll, "ResourceList") => unlist(data, "AllCtrlList"),
            (Fault::CtrlNoChannelList | Fault::CtrlNoChannelListOrAll, "ChannelList")
            | (Fault::AllRefused, "AllCtrlList")
            | (Fault::MapRefused, "CtrlMapList")
                if get =>
            {
                *header = Header::reply(404);
                *data = Value::Null;
            }
            _ => self.rewrite_more_controllers(asked, header, data, get),
        }
    }

    /// Changes a reply as [`Faulty::rewrite_controllers`] does, for the
    /// later faults of the controller lists.
    fn rewrite_more_controllers(
        &self,
        asked: &Asked,
        header: &mut Header,
        data: &mut Value,
        get: bool,
    ) {
        let found = header.status == Some(200);
        let id = asked.res_id.as_deref();
        match (self.fault, asked.resource.as_str()) {
            (Fault::ManyCtrlLinks, "ChannelList") if get => {
                let links = data[0]["links"].as_array_mut().expect("links");
                links.retain(|link| link["resource"] != "ChCtrlList");
                links.push(json!({"resource": "ChCtrlList", "resId": "controllers"}));
                for index in 1..=8 {
                    links.push(json!({"resource": "ChCtrlList", "resId": format!("c{index}")}));
                }
            }
            // The responder has only the first collection, so the port
            // serves the others, all but the ninth, as empty lists.
            (Fault::ManyCtrlLinks, "ChCtrlList") if get && !found && id != Some("c8") => {
                *header = Header::reply(200);
                *data = json!([]);
            }
            (Fault::ManyMaps, "ChCtrlList") if get => {
                let list = data.as_array_mut().expect("a list");
                for index in 81..=88 {
                    list.push(json!({
                        "title": format!("Mode {index}"),
                        "ctrlType": "cc",
                        "ctrlIndex": [index],
                        "ctrlMapId": format!("cc{index}"),
                    }));
                }
            }
            (Fault::CtrlEntries, "ChCtrlList") if get => *data = self.entries.clone(),
            // The responder has only the map cc80, so the port serves the
            // others with one label, all but the ninth of `ManyMaps`.
            (Fault::ManyMaps | Fault::CtrlEntries, "CtrlMapList")
                if get && !found && id != Some("cc88") =>
            {
                *header = Header::reply(200);
                *data = json!([{"value": 0, "title": "Off"}]);
            }
            (Fault::MinimalCtrlLists, "ResourceList") => {
                unlist(data, "ChCtrlList");
                unlist(data, "CtrlMapList");
                let list = data.as_array_mut().expect("a list");
                list.insert(0, json!({"resource": "ChCtrlList", "canSubscribe": true}));
                list.insert(0, json!({"resource": "CtrlMapList", "canSubscribe": true}));
            }
            (Fault::RequireId, "ResourceList") => {
                for entry in data.as_array_mut().expect("a list") {
                    if entry["resource"] == "ChannelList" {
                        entry["requireId"] = json!(true);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Sets `key` to `value` in `resource`'s entry of `ResourceList`'s `data`.
fn state(data: &mut Value, resource: &str, key: &str, value: Value) {
    for entry in data.as_array_mut().expect("a list") {
        if entry["resource"] == resource {
            entry[key] = value.clone();
        }
    }
}

/// Removes `resource`'s entry from `ResourceList`'s `data`.
fn unlist(data: &mut Value, resource: &str) {
    data.as_array_mut()
        .expect("a list")
        .retain(|entry| entry["resource"] != resource);
}

/// Returns `json` as bytes, with each character past ASCII escaped, because
/// SysEx carries 7-bit bytes.
fn ascii_json(json: &Value) -> Vec<u8> {
    let mut text = String::new();
    for char in serde_json::to_string(json).expect("JSON").chars() {
        if char.is_ascii() {
            text.push(char);
        } else {
            for unit in char.encode_utf16(&mut [0; 2]) {
                write!(text, "\\u{unit:04x}").expect("a string");
            }
        }
    }
    text.into_bytes()
}

/// Returns the bytes of `message`, with its group.
fn written(message: &Message<'_>) -> (u8, Vec<u8>) {
    let mut bytes = Vec::new();
    message.write(&mut bytes).expect("a message");
    (message.group, bytes)
}

/// Returns a header line with a space after each colon.
fn spaced(line: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(line)
        .replace("\":", "\": ")
        .into_bytes()
}

/// Returns a header line with `property` added at its end.
fn with_property(line: &[u8], property: &str) -> Vec<u8> {
    let line = String::from_utf8_lossy(line);
    let open = line.strip_suffix('}').expect("an object");
    format!("{open},{property}}}").into_bytes()
}

impl Faulty {
    /// Returns the header line and the data of a reply, broken as the
    /// fault says.
    fn break_reply(&self, asked: &Asked, header: &[u8], data: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let mut header = Header::read(header).expect("the responder's header");
        let mut json: Value = if data.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(data).expect("JSON")
        };
        self.rewrite(asked, &mut header, &mut json);
        let data = match (json.is_null(), self.fault) {
            (true, _) => Vec::new(),
            (false, Fault::SpacedAtSmall) if asked.max_sysex == 512 => {
                serde_json::to_vec_pretty(&json).expect("JSON")
            }
            (false, _) => ascii_json(&json),
        };
        let mut line = Vec::new();
        header.write(&mut line);
        let line = match self.fault {
            Fault::Spaces => spaced(&line),
            Fault::OddKey => with_property(&line, r#""x_y":1"#),
            Fault::ObjectValue => with_property(&line, r#""x-detail":{"a":1}"#),
            Fault::StatusLast => {
                let mut fields: Vec<String> = String::from_utf8_lossy(&line)
                    .trim_matches(|c| c == '{' || c == '}')
                    .split(',')
                    .map(String::from)
                    .collect();
                fields.rotate_left(1);
                format!("{{{}}}", fields.join(",")).into_bytes()
            }
            _ => line,
        };
        (line, data)
    }

    /// Sends a reply to `replies` in chunks again, broken as the fault says.
    fn send_again(
        &self,
        reply: &Joined<'_>,
        line: &[u8],
        data: &[u8],
        replies: &mut Vec<(u8, Vec<u8>)>,
    ) {
        let max_sysex = if self.fault == Fault::IgnoresSmallSysEx {
            4096
        } else {
            self.asked.max_sysex
        };
        let request = if self.fault == Fault::OtherRequestId {
            reply.request + 1
        } else {
            reply.request
        };
        let mut chunks: Vec<_> = Chunks::new(request, line, data, max_sysex)
            .expect("a reply that fits")
            .collect();
        let get = !self.asked.set && !self.asked.subscription;
        if self.fault == Fault::EndsEarly && get && self.asked.resource == "ChannelList" {
            // The data ends after the first chunk, with a chunk numbered 0.
            chunks.truncate(1);
            chunks[0].chunks = 2;
            chunks.push(PropertyChunk {
                header: b"",
                chunk: 0,
                data: b"",
                ..chunks[0]
            });
        }
        for chunk in chunks {
            let chunk = match (self.fault, chunk.chunk) {
                (Fault::HeaderTwice, 2) => PropertyChunk {
                    header: line,
                    ..chunk
                },
                _ => chunk,
            };
            let body = match reply.message.body {
                Body::PropertyGetReply(_) => Body::PropertyGetReply(chunk),
                Body::PropertySetReply(_) => Body::PropertySetReply(chunk),
                _ => Body::SubscriptionReply(chunk),
            };
            replies.push(written(&Message {
                body,
                ..reply.message
            }));
        }
    }
}

/// A reply of the responder's, its chunks joined.
struct Joined<'a> {
    /// Its first chunk's message.
    message: Message<'a>,
    request: u8,
    header: Vec<u8>,
    data: Vec<u8>,
}

impl Faulty {
    /// Follows what the suite sent in `sysex`: notes each Discovery and
    /// Invalidate MUID, keeps what a request's first chunk asks for, and
    /// counts the suite's Replies to Subscription.
    fn follow(&mut self, group: u8, sysex: &[u8]) {
        // Some of the suite's messages break a rule on purpose, so they may
        // not read.
        let Ok(sent) = Message::read(group, sysex) else {
            return;
        };
        match sent.body {
            Body::Discovery(discovery) => {
                self.discoveries.push((sent.source, discovery.max_sysex));
            }
            Body::InvalidateMuid { target } => self.invalidated.push(target),
            Body::SubscriptionReply(_) => self.answered += 1,
            // A request's later chunks carry no header.
            body @ (Body::PropertyGet(chunk)
            | Body::PropertySet(chunk)
            | Body::Subscription(chunk))
                if !chunk.header.is_empty() =>
            {
                let header = Header::read(chunk.header).expect("the suite's header");
                let max_sysex = self
                    .discoveries
                    .iter()
                    .rev()
                    .find(|discovery| discovery.0 == sent.source)
                    .map_or(4096, |discovery| discovery.1);
                let paged = header.offset.is_some() || header.limit.is_some();
                let resource = header.resource.unwrap_or_default();
                if matches!(body, Body::PropertyGet(_)) && !paged {
                    self.gets.push((resource.clone(), header.res_id.clone()));
                }
                self.asked = Asked {
                    paged,
                    offset: header.offset,
                    resource,
                    res_id: header.res_id,
                    set: matches!(body, Body::PropertySet(_)),
                    subscription: matches!(body, Body::Subscription(_)),
                    from: sent.source,
                    max_sysex,
                };
            }
            _ => {}
        }
    }

    /// Returns whether the fault drops the reply `body`.
    fn drops(&self, body: &Body<'_>) -> bool {
        let start = self.asked.subscription && !self.asked.resource.is_empty();
        let end = self.asked.subscription && self.asked.resource.is_empty();
        matches!(
            (self.fault, body),
            (Fault::NoCapabilities, Body::PropertyCapabilitiesReply(_))
                | (Fault::NoSetReply, Body::PropertySetReply(_))
        ) || matches!(body, Body::SubscriptionReply(_))
            && (self.fault == Fault::NoStartReply && start
                || self.fault == Fault::NoEndReply && end)
    }

    /// Returns a notify from the device to the suite.
    fn notify(&self) -> (u8, Vec<u8>) {
        let header = br#"{"command":"notify","subscribeId":"sub1"}"#;
        let chunk = PropertyChunk {
            request: 0x40,
            header,
            chunks: 1,
            chunk: 1,
            data: b"",
        };
        written(&Message::new(
            0,
            Address::FunctionBlock,
            self.rig.responder.muid(),
            self.asked.from,
            Body::Subscription(chunk),
        ))
    }
}

impl Port for Faulty {
    fn exchange(&mut self, group: u8, sysex: &[u8], replies: &mut Vec<(u8, Vec<u8>)>) {
        self.follow(group, sysex);
        let mut out = Vec::new();
        let mut keep = |group: u8, bytes: &[u8]| out.push((group, bytes.to_vec()));
        self.rig
            .responder
            .receive(group, sysex, &mut self.rig.device, &mut keep);
        self.rig.responder.tick(&self.rig.device, &mut keep);
        let mut reply: Option<Joined<'_>> = None;
        for (group, bytes) in &out {
            let message = Message::read(*group, bytes).expect("the responder's message");
            if self.drops(&message.body) {
                continue;
            }
            let chunk = match message.body {
                Body::PropertyGetReply(chunk)
                | Body::PropertySetReply(chunk)
                | Body::SubscriptionReply(chunk) => chunk,
                _ => {
                    replies.push((*group, bytes.clone()));
                    continue;
                }
            };
            match &mut reply {
                Some(joined) => joined.data.extend_from_slice(chunk.data),
                None => {
                    reply = Some(Joined {
                        message,
                        request: chunk.request,
                        header: chunk.header.to_vec(),
                        data: chunk.data.to_vec(),
                    });
                }
            }
        }
        if let Some(reply) = reply {
            let (line, data) = self.break_reply(&self.asked, &reply.header, &reply.data);
            self.send_again(&reply, &line, &data, replies);
            let start = self.asked.subscription && !self.asked.resource.is_empty();
            if self.fault == Fault::Notifies && start {
                replies.push(self.notify());
            }
        }
    }
}

/// Returns whether `check` is one of Process Inquiry's, which the suite
/// skips for these devices, because none of them announces it.
fn process_inquiry(check: &conformance::Check) -> bool {
    check.rule.starts_with("An Inquiry: Process Inquiry")
        || check.rule.starts_with("A MIDI Message Report")
}

/// Returns whether `check` is one of the checks of the controller lists,
/// which the suite skips for a device without them.
fn controller_lists(check: &conformance::Check) -> bool {
    check
        .rule
        .starts_with("A link in ChannelList reaches ChCtrlList")
        || check.rule.starts_with("Each entry of ChCtrlList")
        || check.rule.starts_with("Each ctrlMapId")
}

/// Returns whether `check` is one of the checks of `ProgramList`.
fn program_list(check: &conformance::Check) -> bool {
    check
        .rule
        .starts_with("A link in ChannelList reaches ProgramList")
        || check
            .rule
            .starts_with("ResourceList's entry for ProgramList")
        || check.rule.starts_with("Each ProgramList entry")
        || check.rule.starts_with("A Get of ProgramList")
}

/// Returns the checks that didn't pass, as the start of their rule, their
/// outcome without its reason, and the reason. The skipped checks of Process
/// Inquiry, `ProgramList` and the controller lists are left out.
fn not_passed(results: &Results) -> Vec<(String, &'static str, String)> {
    results
        .checks
        .iter()
        .filter_map(|check| {
            let (kind, reason) = match &check.outcome {
                Outcome::Passed => return None,
                Outcome::Skipped(_)
                    if process_inquiry(check) || program_list(check) || controller_lists(check) =>
                {
                    return None;
                }
                Outcome::Failed(reason) => ("failed", reason),
                Outcome::Warned(reason) => ("warned", reason),
                Outcome::Skipped(reason) => ("skipped", reason),
            };
            let start: String = check.rule.chars().take(30).collect();
            Some((start, kind, reason.clone()))
        })
        .collect()
}

#[test]
fn the_responder_passes_every_check_of_property_exchange() {
    let mut rig = pe_rig(TestDevice::with_programs());
    let before = rig.device.offers.clone();
    let results = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut rig.device),
        0,
        0xC0FFEE,
    );
    assert!(not_passed(&results).is_empty(), "{results}");
    assert!(
        results
            .checks
            .iter()
            .all(|check| !program_list(check) || check.outcome == Outcome::Passed),
        "{results}"
    );
    // Sixteen checks of management and profiles, seventeen of Property
    // Exchange, and two of Process Inquiry, which the device doesn't
    // announce.
    assert_eq!(results.checks.len(), 35, "{results}");
    assert!(
        results
            .checks
            .iter()
            .any(|check| check.rule.starts_with("The device serves ChannelList"))
    );
    assert_eq!(rig.device.offers, before);
}

#[test]
fn a_faulty_port_that_breaks_no_rule_passes() {
    // The port joins every reply and cuts it again, so it must not change
    // one that follows the rules.
    let results = conformance::run(&mut Faulty::new(Fault::Nothing), 0, 0xC0FFEE);
    assert!(not_passed(&results).is_empty(), "{results}");
}

/// The checks that a fault fails or warns on, by the start of their rule,
/// with a word of the reason.
type Expected = &'static [(&'static str, &'static str, &'static str)];

/// Each fault, and the checks that it fails or warns on.
const FAULTS: &[(Fault, Expected)] = &[
    (
        Fault::NoCapabilities,
        &[("A device replies to the Proper", "failed", "no reply")],
    ),
    (
        Fault::ListsItself,
        &[(
            "A Get of ResourceList gets sta",
            "failed",
            "lists ResourceList",
        )],
    ),
    (
        Fault::NoChannelList,
        &[
            (
                "The device serves ChannelList,",
                "warned",
                "doesn't list it",
            ),
            ("A subscription to a resource t", "skipped", "no resource"),
        ],
    ),
    (
        Fault::NoModel,
        &[(
            "The device serves DeviceInfo, ",
            "failed",
            "model is missing",
        )],
    ),
    (
        Fault::OtherFamily,
        &[("The device serves DeviceInfo, ", "failed", "familyId")],
    ),
    (
        Fault::ChannelZero,
        &[("The device serves ChannelList,", "failed", "channel")],
    ),
    (
        Fault::IgnoresSmallSysEx,
        &[
            ("A device cuts each reply to fi", "failed", "a chunk of"),
            (
                "Each reply carries its request",
                "failed",
                "an initiator that takes 512",
            ),
        ],
    ),
    (
        Fault::FindsAnything,
        &[("A Get of a resource that the d", "failed", "status 200")],
    ),
    (
        Fault::NotFoundAs400,
        &[("A Get of a resource that the d", "warned", "status 400")],
    ),
    (
        Fault::NotFoundAs418,
        &[
            ("A Get of a resource that the d", "warned", "status 418"),
            ("Each reply's header is one lin", "failed", "418"),
        ],
    ),
    (
        Fault::SetsDeviceInfo,
        &[("A Set of DeviceInfo, which can", "warned", "status 200")],
    ),
    (
        Fault::NoSetReply,
        &[("A Set of DeviceInfo, which can", "failed", "no reply")],
    ),
    (
        Fault::LongSubscribeId,
        &[("A subscription to a resource t", "failed", "up to 8")],
    ),
    (
        Fault::Spaces,
        &[("Each reply's header is one lin", "failed", "whitespace")],
    ),
    (
        Fault::StatusLast,
        &[("Each reply's header is one lin", "failed", "first property")],
    ),
    (
        Fault::OtherRequestId,
        &[("Each reply carries its request", "failed", "request id")],
    ),
    (
        Fault::ExtraProperty,
        &[(
            "The device serves DeviceInfo, ",
            "failed",
            "colour isn't a property",
        )],
    ),
    (
        Fault::OtherAtSmall,
        &[(
            "A device cuts each reply to fi",
            "failed",
            "differs at 512 bytes",
        )],
    ),
    (
        Fault::HeaderTwice,
        &[(
            "Each reply carries its request",
            "failed",
            "a header in chunk 2",
        )],
    ),
    (
        Fault::BadResourceList,
        &[("A Get of ResourceList gets sta", "failed", "canGet")],
    ),
    (
        Fault::MiscasedEncoding,
        &[("A Get of ResourceList gets sta", "warned", "MCoded7")],
    ),
    (
        Fault::RequiresResId,
        &[
            (
                "A Get of ResourceList gets sta",
                "warned",
                "its entry for ChannelList overrides the default of requireResId",
            ),
            ("A subscription to a resource t", "skipped", "resId"),
        ],
    ),
    (
        Fault::StatesSchema,
        &[(
            "A Get of ResourceList gets sta",
            "warned",
            "its entry for DeviceInfo states a schema",
        )],
    ),
    (
        Fault::StatesCanGet,
        &[(
            "A Get of ResourceList gets sta",
            "warned",
            "its entry for ChannelList states canGet at the resource's default",
        )],
    ),
    (
        Fault::StatesCanSet,
        &[(
            "A Get of ResourceList gets sta",
            "warned",
            "its entry for ChannelList states canSet at the resource's default",
        )],
    ),
    (Fault::ListsOthers, &[]),
    (
        Fault::NoResourceList,
        &[
            (
                "A Get of ResourceList gets sta",
                "failed",
                "status Some(404)",
            ),
            ("The device serves ChannelList,", "skipped", "didn't come"),
            ("A subscription to a resource t", "skipped", "no resource"),
        ],
    ),
    (
        Fault::Accepted,
        &[(
            "The device serves DeviceInfo, ",
            "failed",
            "status Some(201)",
        )],
    ),
    (
        Fault::Huge,
        &[("The device serves ChannelList,", "failed", "1 MiB")],
    ),
    (
        Fault::EndsEarly,
        &[
            ("The device serves ChannelList,", "failed", "ended early"),
            ("Each reply carries its request", "warned", "ended early"),
        ],
    ),
    (
        Fault::OddKey,
        &[("Each reply's header is one lin", "failed", "the key x_y")],
    ),
    (
        Fault::ObjectValue,
        &[("Each reply's header is one lin", "failed", "x-detail")],
    ),
    (
        Fault::StartRefused,
        &[(
            "A subscription to a resource t",
            "failed",
            "Some(400) for the start",
        )],
    ),
    (
        Fault::NoStartReply,
        &[(
            "A subscription to a resource t",
            "failed",
            "no reply to the start",
        )],
    ),
    (
        Fault::EndRefused,
        &[(
            "A subscription to a resource t",
            "failed",
            "404 for the end",
        )],
    ),
    (
        Fault::NoEndReply,
        &[(
            "A subscription to a resource t",
            "failed",
            "no reply to the end",
        )],
    ),
    (Fault::SpacedAtSmall, &[]),
    (Fault::LinkWithAction, &[]),
    (
        Fault::BrokenLink,
        &[(
            "A link in ChannelList reaches ",
            "failed",
            "resId nothing: status Some(404)",
        )],
    ),
    (
        Fault::UnlistedPrograms,
        &[(
            "A link in ChannelList reaches ",
            "failed",
            "which ResourceList doesn't list",
        )],
    ),
    (
        Fault::Unlinked,
        &[(
            "A link in ChannelList reaches ",
            "warned",
            "no ChannelList entry links",
        )],
    ),
    (
        Fault::NoBankPc,
        &[(
            "Each ProgramList entry follows",
            "failed",
            "entry 1: bankPC is missing",
        )],
    ),
    (
        Fault::NoTotalCount,
        &[(
            "A Get of ProgramList carries a",
            "failed",
            "totalCount None",
        )],
    ),
    (
        Fault::WrongPage,
        &[(
            "A Get of ProgramList carries a",
            "failed",
            "didn't get entries 0 to 1",
        )],
    ),
    (
        Fault::EntryPastTheEnd,
        &[(
            "A Get of ProgramList carries a",
            "failed",
            "didn't get entries 3 to 3",
        )],
    ),
    (
        Fault::PageCount,
        &[(
            "A Get of ProgramList carries a",
            "failed",
            "came with totalCount Some(4), not 3",
        )],
    ),
    (
        Fault::ListAsObject,
        &[
            (
                "A link in ChannelList reaches ",
                "failed",
                "the data isn't an array",
            ),
            (
                "Each ProgramList entry follows",
                "failed",
                "the data isn't an array",
            ),
            (
                "A Get of ProgramList carries a",
                "failed",
                "the whole list of 0 entries",
            ),
        ],
    ),
    (
        Fault::RefusesPastTheEnd,
        &[(
            "A Get of ProgramList carries a",
            "warned",
            "offset 3, past the end, and limit 1: status Some(400)",
        )],
    ),
    (
        Fault::NoPages,
        &[(
            "ResourceList's entry for Progr",
            "warned",
            "canPaginate is false",
        )],
    ),
    (
        Fault::RestatedDefault,
        &[(
            "A Get of ResourceList gets sta",
            "warned",
            "its entry for ProgramList states canPaginate at the resource's default",
        )],
    ),
    (
        Fault::NoResIdNeeded,
        &[
            (
                "ResourceList's entry for Progr",
                "warned",
                "requireResId is false",
            ),
            (
                "A link in ChannelList reaches ",
                "warned",
                "no ChannelList entry links",
            ),
        ],
    ),
    (Fault::MinimalProgramList, &[]),
    (
        Fault::CtrlTwice,
        &[(
            "Each entry of ChCtrlList and A",
            "failed",
            "names a controller that an earlier entry names",
        )],
    ),
    (
        Fault::CtrlBothRanges,
        &[(
            "Each entry of ChCtrlList and A",
            "failed",
            "both minMax and stepCount",
        )],
    ),
    (
        Fault::CtrlNoMapId,
        &[(
            "Each entry of ChCtrlList and A",
            "failed",
            "valueSelect names no ctrlMapId",
        )],
    ),
    (
        Fault::AllNoChannel,
        &[(
            "Each entry of ChCtrlList and A",
            "failed",
            "AllCtrlList: entry 0: channel is missing",
        )],
    ),
    (
        Fault::CtrlUnordered,
        &[(
            "Each entry of ChCtrlList and A",
            "warned",
            "ChCtrlList isn't in order of priority",
        )],
    ),
    (
        Fault::CtrlUnlinked,
        &[(
            "A link in ChannelList reaches ",
            "warned",
            "no ChannelList entry links ChCtrlList",
        )],
    ),
    (
        Fault::CtrlLinkBroken,
        &[(
            "A link in ChannelList reaches ",
            "failed",
            "resId nothing: status Some(404)",
        )],
    ),
    (
        Fault::MapBroken,
        &[(
            "Each ctrlMapId that the contro",
            "failed",
            "the map cc80: entry 0: title is missing",
        )],
    ),
    (
        Fault::NoMapList,
        &[(
            "Each ctrlMapId that the contro",
            "failed",
            "ResourceList lists no CtrlMapList",
        )],
    ),
    (
        Fault::ManyLinks,
        &[(
            "A link in ChannelList reaches ",
            "failed",
            "resId c1: status Some(404)",
        )],
    ),
    (
        Fault::CtrlUnlisted,
        &[(
            "A link in ChannelList reaches ",
            "failed",
            "ChannelList links ChCtrlList, which ResourceList doesn't list",
        )],
    ),
    (
        Fault::AllRefused,
        &[(
            "Each entry of ChCtrlList and A",
            "failed",
            "AllCtrlList didn't come: status Some(404)",
        )],
    ),
    (
        Fault::MapRefused,
        &[(
            "Each ctrlMapId that the contro",
            "failed",
            "the map cc80: status Some(404)",
        )],
    ),
    (
        Fault::MapNoValue,
        &[(
            "Each ctrlMapId that the contro",
            "failed",
            "the map cc80: entry 0: value is missing",
        )],
    ),
    (
        Fault::RequireId,
        &[
            (
                "A Get of ResourceList gets sta",
                "warned",
                "its entry for ChannelList says requireId",
            ),
            // The suite reads requireId as requireResId, so it finds nothing
            // to subscribe to without a resId.
            (
                "A subscription to a resource t",
                "skipped",
                "without a resId",
            ),
        ],
    ),
];

/// Checks that `results` fail or warn on the checks of `expected` alone, in
/// order, and names `case` in each message.
fn assert_found(case: &dyn core::fmt::Debug, results: &Results, expected: Expected) {
    let found = not_passed(results);
    assert_eq!(found.len(), expected.len(), "{case:?}:\n{results}");
    for ((rule, kind, reason), (start, outcome, because)) in found.iter().zip(expected) {
        assert_eq!(
            (rule.as_str(), *kind),
            (*start, *outcome),
            "{case:?}:\n{results}"
        );
        assert!(reason.contains(because), "{case:?}: {reason}");
    }
}

#[test]
fn a_device_that_breaks_one_rule_of_property_exchange_fails_or_warns_on_that_rule() {
    for (fault, expected) in FAULTS {
        let results = conformance::run(&mut Faulty::new(*fault), 0, 0xC0FFEE);
        assert_found(fault, &results, expected);
    }
}

#[test]
fn a_device_without_programs_or_whose_channel_list_doesn_t_come_skips_program_list_s_checks() {
    let mut rig = pe_rig(TestDevice::piano());
    let results = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut rig.device),
        0,
        0xC0FFEE,
    );
    assert!(not_passed(&results).is_empty(), "{results}");
    let reasons = |results: &Results| -> Vec<String> {
        results
            .checks
            .iter()
            .filter(|check| program_list(check))
            .map(|check| match &check.outcome {
                Outcome::Skipped(reason) => reason.clone(),
                Outcome::Passed => "passed".into(),
                other => panic!("neither skipped nor passed: {other:?}"),
            })
            .collect()
    };
    assert_eq!(
        reasons(&results),
        ["the device doesn't serve ProgramList"; 4]
    );
    // ChannelList ends early, so the suite has no link to follow.
    let results = conformance::run(&mut Faulty::new(Fault::EndsEarly), 0, 0xC0FFEE);
    assert_eq!(
        reasons(&results),
        [
            "passed",
            "ChannelList didn't come back",
            "the suite had no resId to get ProgramList with",
            "the suite had no resId to get ProgramList with",
        ]
    );
    // ChannelList fails its schema, but its link still leads to the list.
    let results = conformance::run(&mut Faulty::new(Fault::ChannelZero), 0, 0xC0FFEE);
    assert_eq!(reasons(&results), ["passed"; 4]);
}

#[test]
fn the_suite_follows_eight_links_and_gets_a_list_that_needs_no_res_id_without_one() {
    let mut port = Faulty::new(Fault::ManyLinks);
    conformance::run(&mut port, 0, 0xC0FFEE);
    let ids: Vec<&str> = port.gets_of("ProgramList").into_iter().flatten().collect();
    assert_eq!(ids, ["programs", "c1", "c2", "c3", "c4", "c5", "c6", "c7"]);
    let mut port = Faulty::new(Fault::NoResIdNeeded);
    conformance::run(&mut port, 0, 0xC0FFEE);
    assert_eq!(port.gets_of("ProgramList"), [None]);
}

#[test]
fn a_device_without_property_exchange_gets_none_of_its_checks() {
    let mut rig = Rig::new(TestDevice::piano());
    let results = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut rig.device),
        0,
        7,
    );
    // And two of Process Inquiry, which it doesn't announce either.
    assert_eq!(results.checks.len(), 18, "{results}");
    assert!(results.passed());
}

#[test]
fn the_check_at_512_bytes_asks_from_another_muid_and_invalidates_it() {
    let mut port = Faulty::new(Fault::Nothing);
    let results = conformance::run(&mut port, 0, 0xC0FFEE);
    assert!(not_passed(&results).is_empty(), "{results}");
    let suite = port.discoveries[0].0;
    let (other, _) = *port
        .discoveries
        .iter()
        .find(|discovery| discovery.1 == 512)
        .expect("a Discovery at 512 bytes");
    assert_ne!(other, suite);
    assert!(port.invalidated.contains(&other));
}

#[test]
fn the_suite_replies_to_a_device_s_subscription_message() {
    let mut port = Faulty::new(Fault::Notifies);
    let results = conformance::run(&mut port, 0, 0xC0FFEE);
    assert!(not_passed(&results).is_empty(), "{results}");
    assert_eq!(port.answered, 1);
}

#[test]
fn a_device_with_controllers_passes_the_checks_of_the_controller_lists() {
    let mut device = TestDevice::with_programs();
    device.controllers = TestDevice::with_controllers().controllers;
    let mut rig = pe_rig(device);
    let results = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut rig.device),
        0,
        0xC0FFEE,
    );
    assert!(not_passed(&results).is_empty(), "{results}");
    let passed = results
        .checks
        .iter()
        .filter(|check| controller_lists(check) && check.outcome == Outcome::Passed)
        .count();
    assert_eq!(passed, 3, "{results}");
}

/// Returns the outcome of each check of the controller lists, in order, as
/// "passed" or as its kind and reason.
fn controller_outcomes(results: &Results) -> Vec<String> {
    results
        .checks
        .iter()
        .filter(|check| controller_lists(check))
        .map(|check| match &check.outcome {
            Outcome::Passed => "passed".into(),
            Outcome::Failed(reason) => format!("failed: {reason}"),
            Outcome::Warned(reason) => format!("warned: {reason}"),
            Outcome::Skipped(reason) => format!("skipped: {reason}"),
        })
        .collect()
}

#[test]
fn a_device_without_controllers_or_resource_list_gets_the_controller_checks_skipped() {
    let mut rig = pe_rig(TestDevice::with_programs());
    let results = conformance::run(
        &mut Loopback::new(&mut rig.responder, &mut rig.device),
        0,
        0xC0FFEE,
    );
    assert!(not_passed(&results).is_empty(), "{results}");
    assert_eq!(
        controller_outcomes(&results),
        ["skipped: the device doesn't serve the controller lists"; 3]
    );
    let results = conformance::run(&mut Faulty::new(Fault::NoResourceList), 0, 0xC0FFEE);
    assert_eq!(
        controller_outcomes(&results),
        ["skipped: ResourceList didn't come back"; 3]
    );
}

#[test]
fn the_controller_checks_go_on_with_the_lists_that_come() {
    let cases = [
        // The link alone still leads to a list to check, and a map.
        (
            Fault::CtrlUnlisted,
            [
                "failed: ChannelList links ChCtrlList, which ResourceList doesn't list",
                "passed",
                "passed",
            ],
        ),
        // AllCtrlList still has entries to check, and a map.
        (
            Fault::CtrlNoChannelList,
            ["skipped: ChannelList didn't come back", "passed", "passed"],
        ),
        (
            Fault::CtrlNoChannelListOrAll,
            [
                "skipped: ChannelList didn't come back",
                "skipped: no controller list came back",
                "skipped: no controller names a ctrlMapId",
            ],
        ),
        (
            Fault::AllAlone,
            [
                "skipped: ResourceList lists no ChCtrlList",
                "passed",
                "passed",
            ],
        ),
        // The map that ChCtrlList names is still checked.
        (
            Fault::AllRefused,
            [
                "passed",
                "failed: AllCtrlList didn't come: status Some(404)",
                "passed",
            ],
        ),
    ];
    for (fault, expected) in cases {
        let results = conformance::run(&mut Faulty::new(fault), 0, 0xC0FFEE);
        assert_eq!(
            controller_outcomes(&results),
            expected,
            "{fault:?}:\n{results}"
        );
    }
}

#[test]
fn the_suite_gets_eight_collections_of_ch_ctrl_list_and_eight_maps_at_most() {
    // The ninth of each gets status 404, which the suite doesn't see.
    let mut port = Faulty::new(Fault::ManyCtrlLinks);
    let results = conformance::run(&mut port, 0, 0xC0FFEE);
    assert!(not_passed(&results).is_empty(), "{results}");
    assert_eq!(controller_outcomes(&results), ["passed"; 3]);
    let ids = ["controllers", "c1", "c2", "c3", "c4", "c5", "c6", "c7"];
    assert_eq!(port.gets_of("ChCtrlList"), ids.map(Some));
    let mut port = Faulty::new(Fault::ManyMaps);
    let results = conformance::run(&mut port, 0, 0xC0FFEE);
    assert!(not_passed(&results).is_empty(), "{results}");
    assert_eq!(controller_outcomes(&results), ["passed"; 3]);
    let ids = [
        "cc80", "cc81", "cc82", "cc83", "cc84", "cc85", "cc86", "cc87",
    ];
    assert_eq!(port.gets_of("CtrlMapList"), ids.map(Some));
}

#[test]
fn ch_ctrl_list_and_ctrl_map_list_need_a_res_id_when_resource_list_doesn_t_say() {
    // ResourceList lists both first, as resources that can be subscribed
    // to. The device refuses a subscription to ChCtrlList without a resId
    // and any to CtrlMapList, so the subscription's check passes only if
    // the suite passes over both to ChannelList.
    let mut port = Faulty::new(Fault::MinimalCtrlLists);
    let results = conformance::run(&mut port, 0, 0xC0FFEE);
    assert!(not_passed(&results).is_empty(), "{results}");
    assert_eq!(controller_outcomes(&results), ["passed"; 3]);
    assert_eq!(port.gets_of("ChCtrlList"), [Some("controllers")]);
    assert_eq!(port.gets_of("CtrlMapList"), [Some("cc80")]);
}

/// The start of the rule of the check of the controller lists' entries.
const ENTRIES: &str = "Each entry of ChCtrlList and A";

/// Runs the suite on a device whose `ChCtrlList` holds each case's entries,
/// and checks that it fails or warns on that case's checks alone.
fn assert_entries(cases: &[(Value, Expected)]) {
    for (entries, expected) in cases {
        let results = conformance::run(&mut Faulty::with_entries(entries.clone()), 0, 0xC0FFEE);
        assert_found(entries, &results, expected);
    }
}

/// Returns a list of one entry for control change 1, with the properties
/// of `fields` added or replaced.
fn one_entry(fields: Value) -> Value {
    let mut entry = json!({"title": "Modulation", "ctrlType": "cc", "ctrlIndex": [1]});
    for (key, value) in fields.as_object().expect("an object") {
        entry[key] = value.clone();
    }
    json!([entry])
}

#[test]
fn an_entry_without_ctrl_index_fails_unless_its_ctrl_type_takes_none() {
    assert_entries(&[
        (
            json!([{"title": "Modulation", "ctrlType": "cc"}]),
            &[(
                ENTRIES,
                "failed",
                "ChCtrlList: entry 0: ctrlIndex is missing",
            )],
        ),
        (
            json!([{"title": "Cutoff", "ctrlType": "pnac"}]),
            &[(ENTRIES, "failed", "entry 0: ctrlIndex is missing")],
        ),
        (
            json!([
                {"title": "Pressure", "ctrlType": "chPress"},
                {"title": "Note pressure", "ctrlType": "pPress"},
                {"title": "Note bend", "ctrlType": "pBend"},
                {"title": "Note pitch", "ctrlType": "pnp"},
            ]),
            &[],
        ),
    ]);
}

#[test]
fn a_ctrl_index_fails_when_its_count_or_a_number_doesn_t_fit_its_ctrl_type() {
    let past: Expected = &[(ENTRIES, "failed", "ctrlIndex holds a number past the most")];
    let count: Expected = &[(ENTRIES, "failed", "ctrlIndex holds another count")];
    assert_entries(&[
        (
            one_entry(json!({"ctrlType": "cc", "ctrlIndex": [200]})),
            past,
        ),
        (
            one_entry(json!({"ctrlType": "cc", "ctrlIndex": [1, 2, 3]})),
            &[(ENTRIES, "failed", "ctrlIndex has a value that the schema")],
        ),
        (
            one_entry(json!({"ctrlType": "rpn", "ctrlIndex": [1]})),
            count,
        ),
        (
            one_entry(json!({"ctrlType": "nrpn", "ctrlIndex": [1, 200]})),
            past,
        ),
        (
            one_entry(json!({"ctrlType": "pnac", "ctrlIndex": [1, 2]})),
            count,
        ),
        (
            json!([
                {"title": "Volume", "ctrlType": "cc", "ctrlIndex": [7, 39]},
                {"title": "Sound off", "ctrlType": "cc", "ctrlIndex": [127]},
                {"title": "Bend range", "ctrlType": "rpn", "ctrlIndex": [0, 0]},
                {"title": "Last", "ctrlType": "nrpn", "ctrlIndex": [127, 127]},
                {"title": "Note cutoff", "ctrlType": "pnrc", "ctrlIndex": [200]},
                {"title": "Note pan", "ctrlType": "pnac", "ctrlIndex": [255]},
            ]),
            &[],
        ),
    ]);
}

#[test]
fn an_entry_that_breaks_its_schema_fails_the_check_of_the_entries() {
    let index: Expected = &[(ENTRIES, "failed", "entry 0: ctrlIndex has a value")];
    assert_entries(&[
        (
            json!([{"ctrlType": "cc", "ctrlIndex": [1]}]),
            &[(ENTRIES, "failed", "entry 0: title is missing")],
        ),
        (
            json!([
                {"title": "Modulation", "ctrlType": "cc", "ctrlIndex": [1]},
                {"title": "Breath", "ctrlType": "cc", "ctrlIndex": [2], "colour": 1},
            ]),
            &[(ENTRIES, "failed", "entry 1: colour isn't a property")],
        ),
        (
            json!([{"title": "Cutoff", "ctrlType": "pnrc", "ctrlIndex": [256]}]),
            index,
        ),
        (one_entry(json!({"ctrlIndex": []})), index),
        (one_entry(json!({"ctrlIndex": ["7"]})), index),
        (
            one_entry(json!({"minMax": [0, 1, 2]})),
            &[(ENTRIES, "failed", "entry 0: minMax has a value")],
        ),
        (
            one_entry(json!({"channel": 257})),
            &[(ENTRIES, "failed", "entry 0: channel has a value")],
        ),
        (
            json!({}),
            &[
                ("A link in ChannelList reaches ", "failed", "isn't an array"),
                (ENTRIES, "failed", "ChCtrlList: the data isn't an array"),
            ],
        ),
        (
            json!([{
                "title": "Cutoff",
                "ctrlType": "pnrc",
                "ctrlIndex": [255],
                "channel": 256,
                "x-colour": 1,
            }]),
            &[],
        ),
    ]);
}

#[test]
fn param_path_is_a_json_pointer_of_256_bytes_at_most() {
    // Each é takes two bytes, so the two paths have as many characters.
    let longest = format!("/{}a", "é".repeat(127));
    let too_long = format!("/{}", "é".repeat(128));
    assert_eq!((longest.len(), too_long.len()), (256, 257));
    let tilde: Expected = &[(ENTRIES, "failed", "paramPath has a ~ that isn't ~0 or ~1")];
    assert_entries(&[
        (one_entry(json!({"paramPath": ""})), &[]),
        (one_entry(json!({"paramPath": "/a~0b~1c"})), &[]),
        (one_entry(json!({"paramPath": longest})), &[]),
        (
            one_entry(json!({"paramPath": "Pedals/Sustain"})),
            &[(ENTRIES, "failed", "paramPath isn't a JSON Pointer")],
        ),
        (one_entry(json!({"paramPath": "/a~2b"})), tilde),
        (one_entry(json!({"paramPath": "/a~"})), tilde),
        (
            one_entry(json!({"paramPath": too_long})),
            &[(ENTRIES, "failed", "paramPath is longer than 256 bytes")],
        ),
    ]);
}

#[test]
fn a_ctrl_map_id_with_another_character_or_a_min_max_out_of_order_fails() {
    let map_id: Expected = &[(
        ENTRIES,
        "failed",
        "ctrlMapId has a character other than a to z, 0 to 9 and _",
    )];
    assert_entries(&[
        (one_entry(json!({"ctrlMapId": "mode_2"})), &[]),
        (one_entry(json!({"ctrlMapId": "Mode_2"})), map_id),
        (one_entry(json!({"ctrlMapId": "mode-2"})), map_id),
        (one_entry(json!({"minMax": [5, 5]})), &[]),
        (
            one_entry(json!({"minMax": [10, 5]})),
            &[(ENTRIES, "failed", "minMax gives a minimum past its maximum")],
        ),
    ]);
}

#[test]
fn two_entries_for_one_message_pass_when_one_only_sends_it_and_the_other_only_reads_it() {
    let sends = json!({"title": "Breath", "ctrlType": "cc", "ctrlIndex": [2], "recognize": "none"});
    let reads = json!({"title": "Breath", "ctrlType": "cc", "ctrlIndex": [2], "transmit": "none"});
    let twice: Expected = &[(
        ENTRIES,
        "failed",
        "entry 1: it names a controller that an earlier entry names",
    )];
    assert_entries(&[
        (json!([sends, reads]), &[]),
        (json!([reads, sends]), &[]),
        (json!([sends, sends]), twice),
        (json!([reads, reads]), twice),
        // Another channel, number or type is another controller.
        (
            json!([
                {"title": "A", "ctrlType": "cc", "ctrlIndex": [1], "channel": 1},
                {"title": "B", "ctrlType": "cc", "ctrlIndex": [1], "channel": 2},
                {"title": "C", "ctrlType": "cc", "ctrlIndex": [2], "channel": 2},
                {"title": "D", "ctrlType": "pnrc", "ctrlIndex": [2], "channel": 2},
            ]),
            &[],
        ),
    ]);
}
