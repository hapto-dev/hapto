//! The data of the controller lists that a responder serves from the
//! device's controllers (the Property Exchange Controller Resources):
//! `ChCtrlList`, which `ChannelList`'s entry at channel 1 links to,
//! `AllCtrlList`, and `CtrlMapList`, the labels of a controller's values.

use alloc::vec::Vec;

use serde_json::{Map, Value, json};

use super::Refusal;
use super::controllers::{ControllerEntry, Controllers, Usage};
use super::resources::{ENCODINGS, to_bytes};
use crate::Config;
use crate::property::{Header, status};

/// The `resId` of the one collection that `ChCtrlList` lists, which
/// `ChannelList`'s link names.
pub(super) const CONTROLLERS: &str = "controllers";

/// The title of `ChannelList`'s link to the collection.
const CONTROLLERS_TITLE: &str = "Controllers";

/// The most channels of one UMP group.
const CHANNELS: u16 = 16;

/// Returns `ResourceList`'s entries for the controller lists, which are none
/// while the device lists no controller, and no `CtrlMapList` while none of
/// its controllers has labels.
///
/// `ChCtrlList` and `CtrlMapList` state `requireResId`, which the common
/// rules ask of a resource that needs a `resId` (section 8.5). The
/// Controller Resources name it `requireId`, which the published schema of
/// `ResourceList` doesn't allow, so the entries leave that out. Both lists of
/// controllers can be subscribed to.
pub(super) fn resource_entries(controllers: &Controllers) -> Vec<Value> {
    if controllers.is_empty() {
        return Vec::new();
    }
    let mut entries = alloc::vec![
        json!({ "resource": "AllCtrlList", "canSubscribe": true, "encodings": ENCODINGS }),
        json!({
            "resource": "ChCtrlList",
            "canSubscribe": true,
            "requireResId": true,
            "encodings": ENCODINGS,
        }),
    ];
    if controllers
        .iter()
        .any(|controller| !controller.labels().is_empty())
    {
        entries.push(json!({
            "resource": "CtrlMapList",
            "requireResId": true,
            "encodings": ENCODINGS,
        }));
    }
    entries
}

/// Returns `ChannelList`'s link to the collection of `ChCtrlList`.
pub(super) fn link() -> Value {
    json!({ "resource": "ChCtrlList", "resId": CONTROLLERS, "title": CONTROLLERS_TITLE })
}

/// Checks that the device lists a controller, without which it serves no
/// controller list, or returns why not.
pub(super) fn listed(controllers: &Controllers) -> Result<(), Refusal> {
    if controllers.is_empty() {
        Err((status::NOT_FOUND, "The device has no such resource."))
    } else {
        Ok(())
    }
}

/// Checks that a request of `ChCtrlList` with `header` names the one
/// collection that the device's `controllers` make, or returns why not.
pub(super) fn collection(header: &Header, controllers: &Controllers) -> Result<(), Refusal> {
    listed(controllers)?;
    match header.res_id.as_deref() {
        None => Err((
            status::BAD_REQUEST,
            "ChCtrlList needs a resId, which ChannelList's link names.",
        )),
        Some(CONTROLLERS) => Ok(()),
        Some(_) => Err((
            status::NOT_FOUND,
            "The device has no such controller collection.",
        )),
    }
}

/// Returns `ChCtrlList`'s data: an object for each controller, by priority.
pub(super) fn channel_controllers(controllers: &Controllers) -> Vec<u8> {
    let list: Vec<Value> = by_priority(controllers)
        .into_iter()
        .map(|controller| entry(controller, None))
        .collect();
    to_bytes(&Value::Array(list))
}

/// Returns `AllCtrlList`'s data: each controller, by priority, on each
/// channel of the responder's groups, which count from 1 at the first group
/// and on across the groups, since a device reads its controllers on every
/// channel that it plays.
pub(super) fn all_controllers(config: &Config, controllers: &Controllers) -> Vec<u8> {
    let channels = CHANNELS.saturating_mul(u16::from(config.groups.max(1)));
    let mut list = Vec::new();
    for controller in by_priority(controllers) {
        for channel in 1..=channels {
            list.push(entry(controller, Some(channel)));
        }
    }
    to_bytes(&Value::Array(list))
}

/// Returns `CtrlMapList`'s data for the controller whose labels `header`'s
/// `resId` names, the `ctrlMapId` of its entry, or why there is none.
pub(super) fn ctrl_map(header: &Header, controllers: &Controllers) -> Result<Vec<u8>, Refusal> {
    let id = header.res_id.as_deref().ok_or((
        status::BAD_REQUEST,
        "CtrlMapList needs a resId, which a controller's ctrlMapId names.",
    ))?;
    let controller = controllers
        .iter()
        .find(|controller| !controller.labels().is_empty() && controller.message().map_id() == id)
        .ok_or((status::NOT_FOUND, "The device has no such controller map."))?;
    let list: Vec<Value> = controller
        .labels()
        .iter()
        .map(|(value, title)| json!({ "value": value, "title": title }))
        .collect();
    Ok(to_bytes(&Value::Array(list)))
}

/// Returns `controllers` in order of priority, from 1, and the ones without
/// a priority last, each in the order that the device listed it, as the
/// Controller Resources ask a list to be ordered (section 2.1.1).
fn by_priority(controllers: &Controllers) -> Vec<&ControllerEntry> {
    let mut sorted: Vec<&ControllerEntry> = controllers.iter().collect();
    sorted.sort_by_key(|controller| controller.priority().unwrap_or(u8::MAX));
    sorted
}

/// Returns the object that a controller list holds for `controller`, on
/// `channel` for `AllCtrlList`. It leaves out what the lists take by
/// default, a recognize of absolute values among it.
fn entry(controller: &ControllerEntry, channel: Option<u16>) -> Value {
    let mut fields = Map::new();
    fields.insert("title".into(), Value::from(controller.title()));
    let message = controller.message();
    fields.insert("ctrlType".into(), Value::from(message.ctrl_type()));
    let index = message.ctrl_index();
    if !index.is_empty() {
        fields.insert("ctrlIndex".into(), Value::from(index));
    }
    if let Some(channel) = channel {
        fields.insert("channel".into(), Value::from(channel));
    }
    let numbers = [
        ("priority", controller.priority().map(u32::from)),
        ("default", controller.default_value()),
        ("stepCount", controller.steps()),
    ];
    for (key, number) in numbers {
        if let Some(number) = number {
            fields.insert(key.into(), Value::from(number));
        }
    }
    if let Some((min, max)) = controller.min_max() {
        fields.insert("minMax".into(), json!([min, max]));
    }
    for (key, usage) in [
        ("transmit", controller.transmit()),
        ("recognize", controller.recognize()),
    ] {
        if usage != Usage::Absolute {
            fields.insert(key.into(), Value::from(usage.name()));
        }
    }
    if !controller.param_path().is_empty() {
        fields.insert("paramPath".into(), Value::from(controller.param_path()));
    }
    if let Some(hint) = controller.hint() {
        fields.insert("typeHint".into(), Value::from(hint.name()));
    }
    if !controller.labels().is_empty() {
        fields.insert("ctrlMapId".into(), Value::from(message.map_id()));
    }
    Value::Object(fields)
}
