//! The MIDI-CI tab's Property Exchange against a plugin hosted through the C
//! interface:
//! - Discover lists the plugin's resources, which `ResourceList` lists.
//! - A Get shows the resource's data, laid out on lines, and a Get of a
//!   resource that the plugin doesn't serve shows its status and message.
//! - A subscription to `ChannelList` follows the plugin turning its profile
//!   off: the notify gets the list again, which shows the change. A second
//!   press ends the subscription.
//! - An exchange whose reply comes in chunks over several blocks lasts until
//!   the last chunk has come, so the suite passes a plugin whose replies
//!   take three blocks.
//! - The suite's checks of Property Exchange pass the plugin.
//! - A message of Property Exchange is logged in words.

use std::sync::atomic::{AtomicBool, Ordering};

use hapto_host::ci::{Identity, Offer};
use hapto_host::{Parts, Plugin, PluginInfo, ProcessSetup};

use super::{IDENTITY, INFO, NoParams, PIANO, Profiled, Quiet, Rig};
use crate::dev_host::ci::CiRequest;

/// Set to have a [`Changing`] plugin turn its profile off in its next idle.
static TURN_OFF: AtomicBool = AtomicBool::new(false);

/// A plugin with the Piano Profile on at channel 1, which it turns off
/// itself.
struct Changing {
    on: bool,
}

impl Plugin for Changing {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = Some(IDENTITY);
    type Params = NoParams;
    type Processor = Quiet;

    fn new(_: NoParams, _: Parts) -> Self {
        Changing { on: true }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }

    fn idle(&mut self) {
        if TURN_OFF.swap(false, Ordering::Relaxed) {
            self.on = false;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
    }
}

/// 6,000 letters, so that `DeviceInfo`, which gives the name three times,
/// comes in five chunks of 4,096 bytes, which take three blocks.
const LONG: &str = match std::str::from_utf8(&[b'a'; 6_000]) {
    Ok(name) => name,
    Err(_) => panic!("ASCII"),
};

/// A plugin whose name is [`LONG`] and whose vendor is empty.
struct Long;

impl Plugin for Long {
    const INFO: PluginInfo = PluginInfo {
        name: LONG,
        vendor: "",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = Some(IDENTITY);
    type Params = NoParams;
    type Processor = Quiet;

    fn new(_: NoParams, _: Parts) -> Self {
        Long
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }
}

#[test]
fn discover_lists_the_plugin_s_resources() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    let properties = &rig.ci.json()["properties"];
    assert_eq!(properties["announced"], true);
    assert_eq!(
        properties["resources"],
        serde_json::json!([
            {"resource": "DeviceInfo", "canSubscribe": false, "subscribed": false},
            {"resource": "ChannelList", "canSubscribe": true, "subscribed": false},
        ])
    );
    assert!(
        rig.texts()
            .iter()
            .any(|text| text.starts_with("Reply to Get 0: {\"status\":200}")),
        "{:?}",
        rig.texts()
    );
}

#[test]
fn a_get_shows_the_resource_s_data_or_why_it_has_none() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.discovered();
    rig.ci.request(CiRequest::Get {
        resource: "DeviceInfo".into(),
    });
    rig.settle();
    let shown = &rig.ci.json()["properties"]["shown"];
    assert_eq!(
        (&shown["resource"], &shown["status"]),
        (&"DeviceInfo".into(), &200.into())
    );
    let text = shown["text"].as_str().expect("text");
    assert!(text.contains("\n  \"manufacturer\": \"Test\""), "{text}");
    rig.ci.request(CiRequest::Get {
        resource: "X-None".into(),
    });
    rig.settle();
    let shown = &rig.ci.json()["properties"]["shown"];
    assert_eq!(shown["status"], 404);
    assert_eq!(shown["text"], "The device has no such resource.");
}

#[test]
fn a_subscription_follows_the_plugin_s_change_until_a_second_press_ends_it() {
    let mut rig = Rig::new::<Changing>();
    rig.discovered();
    let subscribe = || CiRequest::Subscribe {
        resource: "ChannelList".into(),
    };
    rig.ci.request(subscribe());
    rig.settle();
    assert_eq!(
        rig.ci.json()["properties"]["resources"][1]["subscribed"],
        true
    );
    TURN_OFF.store(true, Ordering::Relaxed);
    rig.settle();
    rig.step();
    rig.settle();
    let shown = &rig.ci.json()["properties"]["shown"];
    assert_eq!(shown["resource"], "ChannelList", "{:?}", rig.texts());
    assert_eq!(shown["text"], "[]");
    assert!(
        rig.texts()
            .iter()
            .any(|text| text.starts_with("Subscription 0: {\"command\":\"notify\"")),
        "{:?}",
        rig.texts()
    );
    // The tab's reply to the notify asks for none, so the log doesn't say
    // that none came.
    assert!(!rig.texts().contains(&"No reply."), "{:?}", rig.texts());
    // The reply to the notify goes out before the Get that it asks for.
    let texts = rig.texts();
    let notify = texts
        .iter()
        .position(|text| text.contains("\"notify\""))
        .expect("a notify");
    assert!(
        texts[notify + 1].starts_with("Reply to Subscription"),
        "{texts:?}"
    );
    rig.ci.request(subscribe());
    rig.settle();
    assert_eq!(
        rig.ci.json()["properties"]["resources"][1]["subscribed"],
        false
    );
}

#[test]
fn an_exchange_lasts_until_the_last_chunk_of_its_reply() {
    let mut rig = Rig::new::<Long>();
    rig.discovered();
    rig.ci.request(CiRequest::Get {
        resource: "DeviceInfo".into(),
    });
    rig.settle();
    let shown = &rig.ci.json()["properties"]["shown"];
    let text = shown["text"].as_str().expect("text");
    assert!(text.contains(LONG), "the whole reply");
    assert!(!rig.texts().contains(&"No reply."), "{:?}", rig.texts());
    let texts = rig.texts();
    let get = texts
        .iter()
        .rposition(|text| text.starts_with("Get "))
        .expect("the Get");
    let chunks = texts[get..]
        .iter()
        .filter(|text| text.starts_with("Reply to Get") && text.contains(" of 5"))
        .count();
    assert_eq!(chunks, 5, "{texts:?}");
    // The suite reads only the replies within its exchanges, so it passes
    // only if each lasts for every chunk.
    rig.ci.request(CiRequest::Suite);
    rig.settle();
    let results = rig.ci.results.as_ref().expect("results");
    assert!(results.passed(), "{results}");
}

#[test]
fn the_suite_s_checks_of_property_exchange_pass_the_plugin() {
    let mut rig = Rig::new::<Profiled<0>>();
    rig.ci.request(CiRequest::Suite);
    rig.settle();
    let results = rig.ci.results.as_ref().expect("results");
    assert!(results.passed(), "{results}");
    assert!(
        results
            .checks
            .iter()
            .any(|check| check.rule.contains("cuts each reply to fit")),
        "{results}"
    );
}
