//! The MIDI-CI tab's Property Exchange against a plugin hosted through the C
//! interface:
//! - Discover lists the plugin's resources, which `ResourceList` lists.
//! - A Get shows the resource's data, laid out on lines, and a Get of a
//!   resource that the plugin doesn't serve shows its status and message.
//! - A plugin whose factory presets take Program Change lists `ProgramList`.
//!   Before the tab has got `ChannelList`, a Get of it shows status 400 and
//!   the reason, and after, it carries the `resId` that `ChannelList`'s link
//!   names. The suite's checks of `ProgramList` pass it.
//! - A subscription to `ProgramList` carries the `resId` too, and after a
//!   second Discover, the Get that its notify asks for still does.
//! - A plugin's controllers show through `ChCtrlList`, once the tab has got
//!   `ChannelList`, and a Get of `CtrlMapList` takes the `ctrlMapId` that
//!   the list names.
//! - A subscription to `ChannelList` follows the plugin turning its profile
//!   off: the notify gets the list again, which shows the change. A second
//!   press ends the subscription. A second Discover keeps the subscription,
//!   which the plugin keeps too.
//! - An exchange whose reply comes in chunks over several blocks lasts until
//!   the last chunk has come, so the suite passes a plugin whose replies
//!   take five ticks, at one block a tick and at 48, and the tab reads a
//!   reply of more chunks than the ticks that it waits for each.
//! - The suite's checks of Property Exchange pass the plugin.
//! - A notify asks for no second Get while one is under way, and a
//!   `ResourceList` that isn't a list is noted.
//! - A message of Property Exchange is logged in words.

use std::cell::Cell;

use hapto_host::ci::{
    Address, Body, Categories, Discovery, Identity, Initiator, Message, Muid, Offer, PropertyChunk,
};
use hapto_host::{Parts, Plugin, PluginInfo, Preset, Presets, ProcessSetup};

use super::{FRAMES, IDENTITY, INFO, NoParams, PIANO, Profiled, Quiet, Rig};
use crate::dev_host::ci::CiRequest;
use crate::dev_host::ci::property::Properties;

thread_local! {
    /// Set to have a [`Changing`] plugin turn its profile off in its next
    /// idle, on the test's own thread, which ticks the plugin.
    static TURN_OFF: Cell<bool> = const { Cell::new(false) };
}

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
        if TURN_OFF.replace(false) {
            self.on = false;
        }
    }

    fn profiles(&self, offers: &mut Vec<Offer>) {
        offers.push(Offer::channel(PIANO, 0, 0, self.on));
    }
}

/// 6,000 letters, so that `DeviceInfo`, which gives the name three times,
/// comes in five chunks of 4,096 bytes, one at each of the plugin's ticks.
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

/// 15,000 letters, so that `DeviceInfo` comes in more chunks than the ticks
/// that an exchange waits for each next one.
const LONGEST: &str = match std::str::from_utf8(&[b'a'; 15_000]) {
    Ok(name) => name,
    Err(_) => panic!("ASCII"),
};

/// A plugin whose name is [`LONGEST`] and whose vendor is empty.
struct Longest;

impl Plugin for Longest {
    const INFO: PluginInfo = PluginInfo {
        name: LONGEST,
        vendor: "",
        ..INFO
    };
    const MIDI_CI: Option<Identity> = Some(IDENTITY);
    type Params = NoParams;
    type Processor = Quiet;

    fn new(_: NoParams, _: Parts) -> Self {
        Longest
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }
}

/// A plugin whose two factory presets MIDI Program Change loads.
struct Programmed;

impl Plugin for Programmed {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = Some(IDENTITY);
    const PRESETS: Presets = Presets::new(&[
        Preset::new("Grand", r#"{"haptoStateVersion":1,"parameters":{}}"#),
        Preset::new("Upright", r#"{"haptoStateVersion":1,"parameters":{}}"#),
    ])
    .with_program_change();
    type Params = NoParams;
    type Processor = Quiet;

    fn new(_: NoParams, _: Parts) -> Self {
        Programmed
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }
}

#[test]
fn program_list_takes_the_res_id_that_channel_list_s_link_names() {
    let mut rig = Rig::new::<Programmed>();
    rig.discovered();
    assert_eq!(
        rig.ci.json()["properties"]["resources"][2],
        serde_json::json!({"resource": "ProgramList", "canSubscribe": true, "subscribed": false})
    );
    let get = |resource: &str| CiRequest::Get {
        resource: resource.into(),
    };
    rig.ci.request(get("ProgramList"));
    rig.settle();
    let shown = &rig.ci.json()["properties"]["shown"];
    assert_eq!(
        (&shown["status"], &shown["text"]),
        (
            &400.into(),
            &"ProgramList needs a resId, which ChannelList's link names.".into()
        )
    );
    rig.ci.request(get("ChannelList"));
    rig.settle();
    rig.ci.request(get("ProgramList"));
    rig.settle();
    let shown = &rig.ci.json()["properties"]["shown"];
    assert_eq!(shown["status"], 200, "{:?}", rig.texts());
    let text = shown["text"].as_str().expect("text");
    assert!(text.contains("\"title\": \"Upright\""), "{text}");
    assert!(
        rig.texts()
            .iter()
            .any(|text| text.contains(r#"{"resource":"ProgramList","resId":"programs"}"#)),
        "{:?}",
        rig.texts()
    );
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
    TURN_OFF.set(true);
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

#[test]
fn the_suite_s_checks_of_program_list_pass_a_plugin_with_programs() {
    let mut rig = Rig::new::<Programmed>();
    rig.ci.request(CiRequest::Suite);
    rig.settle();
    let results = rig.ci.results.as_ref().expect("results");
    assert!(results.passed(), "{results}");
    let passed = results
        .checks
        .iter()
        .filter(|check| check.rule.contains("ProgramList"))
        .filter(|check| check.outcome == hapto_host::ci::conformance::Outcome::Passed)
        .count();
    // ResourceList's entry, the link, the entries and the pages.
    assert_eq!(passed, 4, "{results}");
}

/// Plays `count` blocks with no tick between them, as a dev host does when
/// its audio runs faster than its 60 ticks a second.
fn blocks(rig: &mut Rig, count: usize) {
    use crate::block::Render as _;
    for _ in 0..count {
        let input = [0.0_f32; FRAMES];
        let (mut left, mut right) = ([0.0_f32; FRAMES], [0.0_f32; FRAMES]);
        let outputs = &mut [&mut left[..], &mut right[..]];
        rig.render.render(
            hapto_host::standalone::StandaloneBlock::new(&[&input, &input], outputs),
            &mut |_| {},
        );
    }
}

/// At 48 kHz and 64 frames, 750 blocks a second play against 60 ticks, so
/// about 12 blocks for each tick, and 48 at a buffer of 16 frames.
#[test]
fn the_suite_reads_every_chunk_when_many_blocks_play_between_ticks() {
    let mut rig = Rig::new::<Long>();
    rig.discovered();
    rig.ci.request(CiRequest::Suite);
    for _ in 0..5000 {
        blocks(&mut rig, 48);
        rig.tick();
        if !rig.ci.busy() && rig.ci.suite.is_none() {
            break;
        }
    }
    let results = rig.ci.results.as_ref().expect("results");
    assert!(results.passed(), "{results}");
}

/// Gets `DeviceInfo` from plugin `P` with 48 blocks a tick, and returns the
/// count of chunks that its reply announced and how many had come when the
/// exchange ended.
fn chunks_at_the_end<P: Plugin>() -> (usize, Option<usize>) {
    let mut rig = Rig::new::<P>();
    rig.discovered();
    rig.ci.request(CiRequest::Get {
        resource: "DeviceInfo".into(),
    });
    let chunks = |rig: &Rig| {
        rig.texts()
            .iter()
            .filter(|text| text.starts_with("Reply to Get") && text.contains(", chunk "))
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    let mut ended_at = None;
    for tick in 0..50 {
        blocks(&mut rig, 48);
        rig.tick();
        if ended_at.is_none() && rig.ci.current.is_none() && tick > 0 {
            ended_at = Some(chunks(&rig).len());
        }
    }
    assert!(!rig.texts().contains(&"No reply."), "{:?}", rig.texts());
    let last = chunks(&rig).last().cloned().unwrap_or_default();
    let count = last
        .split(" of ")
        .nth(1)
        .and_then(|rest| rest.split(',').next())
        .and_then(|count| count.parse().ok())
        .unwrap_or(0);
    (count, ended_at)
}

#[test]
fn the_tab_s_exchange_ends_after_the_last_chunk_when_many_blocks_play_between_ticks() {
    assert_eq!(chunks_at_the_end::<Long>(), (5, Some(5)));
    // More chunks than the ticks that the exchange waits for each next one.
    let (count, ended_at) = chunks_at_the_end::<Longest>();
    assert!(count > 10, "{count} chunks");
    assert_eq!(ended_at, Some(count));
}

#[test]
fn a_second_discover_keeps_the_subscription_that_the_plugin_keeps() {
    let mut rig = Rig::new::<Changing>();
    rig.discovered();
    rig.ci.request(CiRequest::Subscribe {
        resource: "ChannelList".into(),
    });
    rig.settle();
    rig.discovered();
    assert_eq!(
        rig.ci.json()["properties"]["resources"][1]["subscribed"],
        true
    );
    TURN_OFF.set(true);
    rig.settle();
    rig.step();
    rig.settle();
    let shown = &rig.ci.json()["properties"]["shown"];
    assert_eq!(shown["text"], "[]", "{:?}", rig.texts());
    let notifies = rig
        .texts()
        .iter()
        .filter(|text| text.starts_with("Subscription") && text.contains("\"notify\""))
        .count();
    assert_eq!(notifies, 1, "{:?}", rig.texts());
}

/// Passes `body` from `device` to `initiator`, and follows what it handed
/// out in `properties`, and returns the notes and the resources to get
/// again.
fn hand(
    initiator: &mut Initiator,
    properties: &mut Properties,
    device: Muid,
    body: Body<'_>,
) -> Vec<(Option<String>, Option<String>)> {
    let mut bytes = Vec::new();
    Message::new(0, Address::FunctionBlock, device, initiator.muid(), body)
        .write(&mut bytes)
        .expect("a message");
    initiator.receive(0, &bytes, &mut |_, _: &[u8]| {});
    let events: Vec<_> = initiator.property_events().collect();
    events
        .into_iter()
        .map(|event| properties.follow(event))
        .collect()
}

/// Returns a message of one chunk with request id `request`.
fn one<'a>(request: u8, header: &'a [u8], data: &'a [u8]) -> PropertyChunk<'a> {
    PropertyChunk {
        request,
        header,
        chunks: 1,
        chunk: 1,
        data,
    }
}

#[test]
fn a_notify_asks_for_no_second_get_while_one_is_under_way_and_a_bad_list_is_noted() {
    let me = Discovery {
        identity: Identity::default(),
        categories: Categories::PROPERTY_EXCHANGE,
        max_sysex: 4096,
        output_path: 0,
    };
    let mut initiator = Initiator::new(me, 1).expect("an initiator");
    let device = Muid::from_random(2);
    let mut properties = Properties::default();
    let mut ignore = |_: u8, _: &[u8]| {};
    // `ResourceList`, request 0, whose data isn't a list.
    properties.found(&mut initiator, device, &mut ignore);
    let ok = br#"{"status":200}"#;
    let followed = hand(
        &mut initiator,
        &mut properties,
        device,
        Body::PropertyGetReply(one(0, ok, b"{}")),
    );
    assert_eq!(
        followed,
        [(
            Some("ResourceList's data isn't a list of resources.".into()),
            None
        )]
    );
    // A subscription, request 1.
    let sent = properties.subscribe(&mut initiator, device, "ChannelList", &mut ignore);
    assert_eq!(sent, None);
    let started = br#"{"status":200,"subscribeId":"sub1"}"#;
    hand(
        &mut initiator,
        &mut properties,
        device,
        Body::SubscriptionReply(one(1, started, b"")),
    );
    // Two notifies, the second while the first one's Get is under way.
    let notify = br#"{"command":"notify","subscribeId":"sub1"}"#;
    let followed = hand(
        &mut initiator,
        &mut properties,
        device,
        Body::Subscription(one(9, notify, b"")),
    );
    assert_eq!(followed, [(None, Some("ChannelList".into()))]);
    properties.get(&mut initiator, device, "ChannelList", &mut ignore);
    let followed = hand(
        &mut initiator,
        &mut properties,
        device,
        Body::Subscription(one(10, notify, b"")),
    );
    assert_eq!(followed, [(None, None)]);
}

thread_local! {
    /// Set to have a [`Growing`] plugin list a second program in its next
    /// idle.
    static MORE: Cell<bool> = const { Cell::new(false) };
}

/// A plugin that lists one program, and a second once [`MORE`] is set.
struct Growing {
    two: bool,
}

impl Plugin for Growing {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = Some(IDENTITY);
    type Params = NoParams;
    type Processor = Quiet;

    fn new(_: NoParams, _: Parts) -> Self {
        Growing { two: false }
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }

    fn idle(&mut self) {
        if MORE.replace(false) {
            self.two = true;
        }
    }

    fn programs(&self, programs: &mut hapto_host::ci::Programs, _factory: Option<usize>) {
        use hapto_host::ci::BankPc;
        programs.push("Grand", BankPc::default());
        if self.two {
            programs.push("Upright", BankPc::new(0, 1).expect("7 bits"));
        }
    }
}

#[test]
fn a_program_list_subscription_carries_its_res_id_after_a_second_discover() {
    let mut rig = Rig::new::<Growing>();
    rig.discovered();
    rig.ci.request(CiRequest::Get {
        resource: "ChannelList".into(),
    });
    rig.settle();
    rig.ci.request(CiRequest::Subscribe {
        resource: "ProgramList".into(),
    });
    rig.settle();
    let subscribed = |rig: &Rig| rig.ci.json()["properties"]["resources"][2]["subscribed"].clone();
    assert_eq!(subscribed(&rig), true, "{:?}", rig.texts());
    rig.discovered();
    assert_eq!(subscribed(&rig), true);
    MORE.set(true);
    rig.settle();
    rig.step();
    rig.settle();
    let shown = &rig.ci.json()["properties"]["shown"];
    assert_eq!(
        (&shown["resource"], &shown["status"]),
        (&"ProgramList".into(), &200.into()),
        "{:?}",
        rig.texts()
    );
    assert!(
        shown["text"]
            .as_str()
            .is_some_and(|text| text.contains("Upright")),
        "{shown}"
    );
}

/// A plugin that names a sustain pedal and a room of two labels.
struct Pedalled;

impl Plugin for Pedalled {
    const INFO: PluginInfo = INFO;
    const MIDI_CI: Option<Identity> = Some(IDENTITY);
    const CONTROLLERS: &'static [hapto_host::ListedController] = &[
        hapto_host::ListedController::control_change(64, "Sustain").momentary(),
        hapto_host::ListedController::control_change(80, "Room").with_labels(&["Small", "Hall"]),
    ];
    type Params = NoParams;
    type Processor = Quiet;

    fn new(_: NoParams, _: Parts) -> Self {
        Pedalled
    }

    fn activate(&mut self, _: &ProcessSetup) -> Quiet {
        Quiet
    }
}

#[test]
fn the_controller_lists_take_the_res_ids_that_channel_list_and_a_controller_name() {
    let mut rig = Rig::new::<Pedalled>();
    rig.discovered();
    for resource in ["ChannelList", "ChCtrlList", "CtrlMapList"] {
        rig.ci.request(CiRequest::Get {
            resource: resource.into(),
        });
        rig.settle();
        let shown = &rig.ci.json()["properties"]["shown"];
        assert_eq!(
            (&shown["resource"], &shown["status"]),
            (&resource.into(), &200.into()),
            "{:?}",
            rig.texts()
        );
    }
    let shown = &rig.ci.json()["properties"]["shown"];
    let text = shown["text"].as_str().expect("text");
    assert!(text.contains("\"title\": \"Hall\""), "{text}");
}
