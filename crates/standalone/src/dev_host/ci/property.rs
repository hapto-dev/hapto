//! The MIDI-CI tab's Property Exchange: the plugin's resources, as
//! `ResourceList` lists them, the last one that the tab got, and the
//! subscriptions that it has started.
//!
//! Each request goes through the tab's queue as any other message, and the
//! tab's initiator joins and decodes each reply, so a reply in chunks that
//! span blocks still comes whole. A notify that a subscription brings gets
//! the resource again, so the tab shows what changed. A second Discover
//! that finds the plugin at the same MUID keeps its subscriptions, which the
//! plugin keeps too, and the `resId`s that they need.
//!
//! A resource such as `ProgramList` takes a `resId`, which a link in another
//! resource's data names. The tab sends a resource's Get and subscription
//! with the `resId` of the latest link to that resource in data that it got,
//! so a Get of `ProgramList` works once the tab has got `ChannelList`.
//! `CtrlMapList` takes the `ctrlMapId` of a controller instead, so the tab
//! keeps the first that a controller list names as its `resId`.

use hapto_host::ci::property::{Command, Header, status};
use hapto_host::ci::{Body, Initiator, Muid, PropertyChunk, PropertyEvent, PropertyReply};
use serde_json::{Value as Json, json};

/// A request that the tab sent, which its reply answers.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asked {
    /// A Get of the resource.
    Get(String),
    /// The start of a subscription to the resource.
    Start(String),
    /// The end of the subscription to the resource.
    End(String),
}

/// A resource that `ResourceList` listed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Resource {
    name: String,
    /// Whether it can be subscribed to.
    subscribable: bool,
}

/// What the tab last got of a resource.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Shown {
    resource: String,
    status: Option<u16>,
    /// The data as JSON laid out on lines, or the header's message.
    text: String,
}

/// The tab's Property Exchange.
#[derive(Debug, Default)]
pub(super) struct Properties {
    /// Whether the plugin's Reply to Discovery announced Property Exchange.
    pub(super) announced: bool,
    /// The plugin's MUID, once found.
    device: Option<Muid>,
    resources: Vec<Resource>,
    shown: Option<Shown>,
    /// Each request under way, by its request id.
    asked: Vec<(u8, Asked)>,
    /// Each subscription under way: its resource and its id.
    subscriptions: Vec<(String, String)>,
    /// The `resId` that a link names for each resource, from the data that
    /// the tab got.
    links: Vec<(String, String)>,
}

impl Properties {
    /// Asks the plugin `to` for its capabilities and its `ResourceList`,
    /// once a Reply to Discovery has announced Property Exchange. It forgets
    /// what it knew of the plugin's resources, and of its subscriptions and
    /// the `resId`s that links named if its MUID is new, since they ended
    /// with the old one. At the same MUID it keeps both, so a notify of a
    /// subscription that needs a `resId` still gets the resource with it.
    pub(super) fn found(
        &mut self,
        initiator: &mut Initiator,
        to: Muid,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let (subscriptions, links) = if self.device == Some(to) {
            (
                core::mem::take(&mut self.subscriptions),
                core::mem::take(&mut self.links),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        *self = Properties {
            announced: true,
            device: Some(to),
            subscriptions,
            links,
            ..Properties::default()
        };
        initiator.inquire_properties(0, to, out);
        self.get(initiator, to, "ResourceList", out);
    }

    /// Gets `resource` from the plugin `to`.
    pub(super) fn get(
        &mut self,
        initiator: &mut Initiator,
        to: Muid,
        resource: &str,
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Option<String> {
        let header = self.header(resource);
        match initiator.get(0, to, &header, out) {
            Ok(request) => {
                self.asked.push((request, Asked::Get(resource.into())));
                None
            }
            Err(error) => Some(format!("The Get of {resource} wasn't sent: {error}.")),
        }
    }

    /// Starts a subscription to `resource` on the plugin `to`, or ends the
    /// one under way.
    pub(super) fn subscribe(
        &mut self,
        initiator: &mut Initiator,
        to: Muid,
        resource: &str,
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Option<String> {
        let under_way = self
            .subscriptions
            .iter()
            .find(|(name, _)| name == resource)
            .map(|(_, id)| id.clone());
        let (sent, asked) = match under_way {
            Some(id) => (
                initiator.end_subscription(0, to, &id, out),
                Asked::End(resource.into()),
            ),
            None => (
                initiator.subscribe(0, to, &self.header(resource), out),
                Asked::Start(resource.into()),
            ),
        };
        match sent {
            Ok(request) => {
                self.asked.push((request, asked));
                None
            }
            Err(error) => Some(format!(
                "The subscription to {resource} wasn't sent: {error}."
            )),
        }
    }

    /// Follows what the initiator handed out, and returns a note for the
    /// log and the resource to get again, if any.
    pub(super) fn follow(&mut self, event: PropertyEvent) -> (Option<String>, Option<String>) {
        match event {
            PropertyEvent::Reply(reply) => (self.replied(reply), None),
            PropertyEvent::Update(update) => self.updated(&update),
            PropertyEvent::Failed {
                request, failure, ..
            } => {
                let asked = self.take(request);
                let what = asked.map_or_else(|| "A request".to_owned(), |asked| describe(&asked));
                (Some(format!("{what} failed: {failure}.")), None)
            }
            _ => (None, None),
        }
    }

    /// Returns a request's header for `resource`, with the `resId` that a
    /// link named for it, if any.
    fn header(&self, resource: &str) -> Header {
        let mut header = Header::request(resource);
        header.res_id = self
            .links
            .iter()
            .find(|(name, _)| name == resource)
            .map(|(_, id)| id.clone());
        header
    }

    /// Keeps the `resId` of each resource that a link in `data` names, the
    /// first link's for each, and the first `ctrlMapId` as `CtrlMapList`'s,
    /// in place of one that earlier data named.
    fn keep_links(&mut self, data: &[u8]) {
        let Ok(json) = serde_json::from_slice::<Json>(data) else {
            return;
        };
        let entries = match &json {
            Json::Array(entries) => entries.as_slice(),
            entry => std::slice::from_ref(entry),
        };
        let mut found: Vec<(String, String)> = Vec::new();
        let links = entries
            .iter()
            .filter_map(|entry| entry.get("links")?.as_array())
            .flatten();
        for link in links {
            let (Some(resource), Some(id)) = (link["resource"].as_str(), link["resId"].as_str())
            else {
                continue;
            };
            if !found.iter().any(|(name, _)| name == resource) {
                found.push((resource.into(), id.into()));
            }
        }
        let map = entries
            .iter()
            .find_map(|entry| entry.get("ctrlMapId")?.as_str());
        if let Some(id) = map {
            found.push(("CtrlMapList".into(), id.into()));
        }
        self.links
            .retain(|(name, _)| !found.iter().any(|(new, _)| new == name));
        self.links.extend(found);
    }

    /// Returns whether a Get of `resource` is under way.
    fn getting(&self, resource: &str) -> bool {
        self.asked
            .iter()
            .any(|(_, asked)| matches!(asked, Asked::Get(name) if name == resource))
    }

    /// Takes the request with id `request` off the list under way.
    fn take(&mut self, request: u8) -> Option<Asked> {
        let index = self.asked.iter().position(|(id, _)| *id == request)?;
        Some(self.asked.remove(index).1)
    }

    /// Follows a reply, and returns a note for a refusal.
    fn replied(&mut self, reply: PropertyReply) -> Option<String> {
        let asked = self.take(reply.request)?;
        let ok = reply.header.status == Some(status::OK);
        match asked {
            Asked::Get(resource) if resource == "ResourceList" && ok => self.list(&reply.data),
            Asked::Get(resource) => {
                let text = if ok {
                    self.keep_links(&reply.data);
                    pretty(&reply.data)
                } else {
                    reply.header.message.clone().unwrap_or_default()
                };
                self.shown = Some(Shown {
                    resource,
                    status: reply.header.status,
                    text,
                });
                None
            }
            Asked::Start(resource) => match reply.header.subscribe_id {
                Some(id) if ok => {
                    self.subscriptions.push((resource, id));
                    None
                }
                _ => Some(refused(&Asked::Start(resource), &reply)),
            },
            Asked::End(resource) => {
                self.subscriptions.retain(|(name, _)| *name != resource);
                (!reply.succeeded()).then(|| refused(&Asked::End(resource), &reply))
            }
        }
    }

    /// Follows a subscription's update, and returns the resource to get
    /// again for a notify, unless a Get of it is under way, which shows the
    /// change too, or a note for another command.
    fn updated(&mut self, update: &PropertyReply) -> (Option<String>, Option<String>) {
        let id = update.header.subscribe_id.as_deref();
        let Some(resource) = self
            .subscriptions
            .iter()
            .find(|(_, known)| Some(known.as_str()) == id)
            .map(|(resource, _)| resource.clone())
        else {
            return (None, None);
        };
        match update.header.command {
            Some(Command::End) => {
                self.subscriptions.retain(|(name, _)| *name != resource);
                (
                    Some(format!("The plugin ended the subscription to {resource}.")),
                    None,
                )
            }
            // A notify asks for a Get, and the tab gets the whole resource
            // for a full or a partial update too.
            _ => (
                None,
                Some(resource).filter(|resource| !self.getting(resource)),
            ),
        }
    }

    /// Keeps the resources that `ResourceList`'s data lists, and returns a
    /// note for data that isn't a list.
    fn list(&mut self, data: &[u8]) -> Option<String> {
        let list: Json = serde_json::from_slice(data).unwrap_or(Json::Null);
        let Some(entries) = list.as_array() else {
            self.resources.clear();
            return Some("ResourceList's data isn't a list of resources.".into());
        };
        self.resources = entries
            .iter()
            .filter_map(|entry| {
                Some(Resource {
                    name: entry["resource"].as_str()?.to_owned(),
                    subscribable: entry["canSubscribe"].as_bool() == Some(true),
                })
            })
            .collect();
        None
    }

    /// Returns what the page shows, as JSON.
    pub(super) fn json(&self) -> Json {
        json!({
            "announced": self.announced,
            "resources": self.resources.iter().map(|resource| json!({
                "resource": resource.name,
                "canSubscribe": resource.subscribable,
                "subscribed": self.subscriptions.iter().any(|(name, _)| *name == resource.name),
            })).collect::<Vec<_>>(),
            "shown": self.shown.as_ref().map(|shown| json!({
                "resource": shown.resource,
                "status": shown.status,
                "text": shown.text,
            })),
        })
    }
}

/// Returns a request in words.
fn describe(asked: &Asked) -> String {
    match asked {
        Asked::Get(resource) => format!("The Get of {resource}"),
        Asked::Start(resource) => format!("The subscription to {resource}"),
        Asked::End(resource) => format!("The end of the subscription to {resource}"),
    }
}

/// Returns a note for a request that `reply` refused.
fn refused(asked: &Asked, reply: &PropertyReply) -> String {
    let status = reply
        .header
        .status
        .map_or_else(|| "no status".to_owned(), |code| format!("status {code}"));
    match &reply.header.message {
        Some(text) => format!("{} got {status}: {text}", describe(asked)),
        None => format!("{} got {status}.", describe(asked)),
    }
}

/// Returns JSON data laid out on lines, or as it came when it isn't JSON.
fn pretty(data: &[u8]) -> String {
    serde_json::from_slice::<Json>(data)
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or_else(|| String::from_utf8_lossy(data).into_owned())
}

/// Returns a message of Property Exchange in words, or `None` for another
/// message.
pub(super) fn describe_message(body: &Body<'_>) -> Option<String> {
    let (what, chunk) = match body {
        Body::PropertyCapabilities(capabilities) => {
            return Some(format!(
                "Property Exchange Capabilities: {} requests at once",
                capabilities.requests
            ));
        }
        Body::PropertyCapabilitiesReply(capabilities) => {
            return Some(format!(
                "Reply to Property Exchange Capabilities: {} requests at once, version {}.{}",
                capabilities.requests, capabilities.major, capabilities.minor
            ));
        }
        Body::PropertyGet(chunk) => ("Get", chunk),
        Body::PropertyGetReply(chunk) => ("Reply to Get", chunk),
        Body::PropertySet(chunk) => ("Set", chunk),
        Body::PropertySetReply(chunk) => ("Reply to Set", chunk),
        Body::Subscription(chunk) => ("Subscription", chunk),
        Body::SubscriptionReply(chunk) => ("Reply to Subscription", chunk),
        Body::Notify(chunk) => ("Notify", chunk),
        _ => return None,
    };
    Some(describe_chunk(what, chunk))
}

/// Returns a chunk in words: its message, request id, header and data's
/// size, and its number when there are several.
fn describe_chunk(what: &str, chunk: &PropertyChunk<'_>) -> String {
    let mut text = format!("{what} {}", chunk.request);
    if !chunk.header.is_empty() {
        text.push_str(&format!(": {}", String::from_utf8_lossy(chunk.header)));
    }
    if chunk.chunks != 1 || chunk.chunk != 1 {
        text.push_str(&format!(", chunk {} of {}", chunk.chunk, chunk.chunks));
    }
    if !chunk.data.is_empty() {
        text.push_str(&format!(", {} bytes of data", chunk.data.len()));
    }
    text
}

/// Returns whether a chunk that `body` carries to the tab is a reply that
/// more chunks follow.
pub(super) fn more_follow(body: &Body<'_>) -> Option<bool> {
    match body {
        Body::PropertyGetReply(chunk)
        | Body::PropertySetReply(chunk)
        | Body::SubscriptionReply(chunk) => Some(chunk.chunk != 0 && chunk.chunk != chunk.chunks),
        _ => None,
    }
}
