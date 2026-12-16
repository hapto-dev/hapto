//! The responder's subscriptions: their start and end, the notify that each
//! subscriber gets when its resource changes, and the end that the responder
//! sends when a notify fails.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use super::{Kind, Refusal, Resource, TIMEOUT, resources, unreadable};
use crate::property::{Command, Header, status};
use crate::responder::{Device, Responder, request_of};
use crate::{Message, Muid, PropertyChunk, nak};

/// The most subscriptions that a responder keeps at once, from every
/// initiator.
pub(super) const SUBSCRIPTIONS: usize = 32;

/// A subscription that an initiator started.
#[derive(Debug)]
pub(super) struct Subscription {
    pub(super) to: Muid,
    pub(super) group: u8,
    pub(super) id: String,
    /// Whether its resource changed since the initiator last heard.
    pub(super) changed: bool,
}

/// A Subscription message of the responder's own that waits for its reply.
#[derive(Debug)]
pub(super) struct Sent {
    pub(super) to: Muid,
    pub(super) request: u8,
    pub(super) deadline: Duration,
    /// The id of the subscription that a notify is for, which ends if the
    /// notify fails, or `None` for an end.
    pub(super) subscription: Option<String>,
}

impl Responder {
    /// Replies to a Subscription message from an initiator, which may start
    /// or end a subscription.
    pub(super) fn subscription<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        chunk: &PropertyChunk<'_>,
        device: &D,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        // Starting and ending carry no data, so a later chunk belongs to no
        // message that the responder follows.
        if chunk.chunk > 1 {
            return self.refuse(message, nak::OUT_OF_SEQUENCE, request_of(chunk), out);
        }
        let outcome =
            Header::read(chunk.header)
                .map_err(unreadable)
                .and_then(|header| match header.command {
                    Some(Command::Start) => self.start_subscription(message, &header, device, out),
                    Some(Command::End) => self.end_subscription(message.source, &header),
                    Some(_) => Err((
                        status::BAD_REQUEST,
                        "An initiator only starts and ends a subscription.",
                    )),
                    None => Err((status::BAD_REQUEST, "The header names no command.")),
                });
        match outcome {
            Ok(header) => {
                let to = (message.group, message.source);
                self.send_property(
                    to,
                    Kind::SubscriptionReply,
                    chunk.request,
                    &header,
                    &[],
                    out,
                );
            }
            Err(refusal) => self.refuse_property(
                message,
                Kind::SubscriptionReply,
                chunk.request,
                refusal,
                out,
            ),
        }
    }

    /// Starts a subscription, and returns the header of the reply.
    pub(super) fn start_subscription<D: Device + ?Sized>(
        &mut self,
        message: &Message<'_>,
        header: &Header,
        device: &D,
        out: &mut impl FnMut(u8, &[u8]),
    ) -> Result<Header, Refusal> {
        let name = header
            .resource
            .as_deref()
            .ok_or((status::BAD_REQUEST, "The header names no resource."))?;
        match (name, Resource::from_name(name)) {
            (_, Some(Resource::ChannelList)) => {}
            ("ResourceList", _) | (_, Some(Resource::DeviceInfo)) => {
                return Err((status::NOT_ALLOWED, "The resource can't be subscribed to."));
            }
            (_, None) => return Err((status::NOT_FOUND, "The device has no such resource.")),
        }
        if self.property.subscriptions.len() >= SUBSCRIPTIONS {
            return Err((
                status::TOO_MANY_REQUESTS,
                "The device takes no more subscriptions now.",
            ));
        }
        if self.property.subscriptions.is_empty() {
            // The list as it is now is what the new subscriber starts from.
            self.tick(device, out);
            self.property.channel_list = resources::channel_list(&self.config, &self.offers);
            self.property.channel_offers.clone_from(&self.offers);
        }
        let id = self.next_subscription_id();
        self.property.subscriptions.push(Subscription {
            to: message.source,
            group: message.group,
            id: id.clone(),
            changed: false,
        });
        let mut reply = Header::reply(status::OK);
        reply.subscribe_id = Some(id);
        Ok(reply)
    }

    /// Returns an id for a new subscription, up to 8 characters of `a` to
    /// `z` and `0` to `9`, which no subscription under way has.
    pub(super) fn next_subscription_id(&mut self) -> String {
        loop {
            self.property.started = self.property.started.wrapping_add(1) % 100_000;
            let id = format!("sub{}", self.property.started);
            if !self
                .property
                .subscriptions
                .iter()
                .any(|subscription| subscription.id == id)
            {
                return id;
            }
        }
    }

    /// Ends an initiator's subscription, and returns the header of the
    /// reply.
    pub(super) fn end_subscription(
        &mut self,
        from: Muid,
        header: &Header,
    ) -> Result<Header, Refusal> {
        let id = header
            .subscribe_id
            .as_deref()
            .ok_or((status::BAD_REQUEST, "The header names no subscription."))?;
        let subscriptions = &mut self.property.subscriptions;
        let index = subscriptions
            .iter()
            .position(|subscription| subscription.to == from && subscription.id == id)
            .ok_or((status::NOT_FOUND, "The device has no such subscription."))?;
        subscriptions.remove(index);
        Ok(Header::reply(status::OK))
    }

    /// Builds the `ChannelList` again when the offers changed while it has
    /// subscribers, and marks them when it differs.
    pub(super) fn follow_channel_list(&mut self) {
        let property = &mut self.property;
        if property.subscriptions.is_empty() || property.channel_offers == self.offers {
            return;
        }
        property.channel_offers.clone_from(&self.offers);
        let now = resources::channel_list(&self.config, &self.offers);
        if now != property.channel_list {
            property.channel_list = now;
            for subscription in &mut property.subscriptions {
                subscription.changed = true;
            }
        }
    }

    /// Sends a notify to each subscriber whose resource changed, as far as
    /// each initiator takes requests at once.
    ///
    /// A notify asks the initiator to get the resource again, which fits
    /// any size of data, where a full or partial update should fit one
    /// chunk (the common rules for Property Exchange, section 11.1.1).
    pub(super) fn notify_subscribers(&mut self, out: &mut impl FnMut(u8, &[u8])) {
        for index in 0..self.property.subscriptions.len() {
            let Some(subscription) = self.property.subscriptions.get(index) else {
                continue;
            };
            if !subscription.changed {
                continue;
            }
            let (to, group, id) = (subscription.to, subscription.group, subscription.id.clone());
            let Some(request) = self.free_request(to) else {
                continue;
            };
            if let Some(subscription) = self.property.subscriptions.get_mut(index) {
                subscription.changed = false;
            }
            let mut header = Header::subscription(Command::Notify);
            header.subscribe_id = Some(id.clone());
            self.send_subscription((group, to), request, &header, Some(id), out);
        }
    }

    /// Returns a request id for a Subscription message to `to` that no
    /// message under way to it has, if it takes another at once.
    fn free_request(&self, to: Muid) -> Option<u8> {
        let property = &self.property;
        let theirs = property
            .theirs
            .iter()
            .find(|&&(muid, _)| muid == to)
            .map_or(1, |&(_, requests)| requests.max(1));
        let used: Vec<u8> = property
            .sent
            .iter()
            .filter(|sent| sent.to == to)
            .map(|sent| sent.request)
            .collect();
        if used.len() >= usize::from(theirs) {
            return None;
        }
        (0..=0x7F).find(|request| !used.contains(request))
    }

    /// Sends a Subscription message with `header` to `to` on `group`, and
    /// keeps it until its reply comes. `subscription` is the id of the
    /// subscription that a notify is for.
    fn send_subscription(
        &mut self,
        (group, to): (u8, Muid),
        request: u8,
        header: &Header,
        subscription: Option<String>,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let deadline = self.property.after(TIMEOUT);
        self.property.sent.push(Sent {
            to,
            request,
            deadline,
            subscription,
        });
        self.send_property((group, to), Kind::Subscription, request, header, &[], out);
    }

    /// Ends the responder's Subscription message `request` to `to`, whose
    /// reply came, and the subscription of a notify that `failed`.
    pub(super) fn end_sent(
        &mut self,
        to: Muid,
        request: u8,
        failed: bool,
        out: &mut impl FnMut(u8, &[u8]),
    ) {
        let sent = &mut self.property.sent;
        let Some(index) = sent
            .iter()
            .position(|sent| sent.to == to && sent.request == request)
        else {
            return;
        };
        let ended = sent.remove(index);
        if let (true, Some(id)) = (failed, ended.subscription) {
            self.drop_subscription(to, &id, out);
        }
    }

    /// Ends each of the responder's Subscription messages whose reply
    /// hasn't come in time, and the subscription of each such notify.
    pub(super) fn expire_sent(&mut self, out: &mut impl FnMut(u8, &[u8])) {
        let now = self.property.now;
        let mut lapsed = Vec::new();
        self.property.sent.retain_mut(|sent| {
            let alive = sent.deadline > now;
            if let Some(id) = sent.subscription.take_if(|_| !alive) {
                lapsed.push((sent.to, id));
            }
            alive
        });
        for (to, id) in lapsed {
            self.drop_subscription(to, &id, out);
        }
    }

    /// Ends the subscription `id` of `to`, and tells it with an end of the
    /// responder's own, which the common rules for Property Exchange allow
    /// when a Subscription message fails (sections 11.2 and 11.5).
    fn drop_subscription(&mut self, to: Muid, id: &str, out: &mut impl FnMut(u8, &[u8])) {
        let subscriptions = &mut self.property.subscriptions;
        let Some(index) = subscriptions
            .iter()
            .position(|subscription| subscription.to == to && subscription.id == id)
        else {
            return;
        };
        let ended = subscriptions.remove(index);
        let Some(request) = self.free_request(to) else {
            return;
        };
        let mut header = Header::subscription(Command::End);
        header.subscribe_id = Some(ended.id);
        self.send_subscription((ended.group, to), request, &header, None, out);
    }
}
