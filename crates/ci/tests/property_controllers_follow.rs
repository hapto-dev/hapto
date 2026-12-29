//! Tests of what the subscribers of `ChCtrlList` and `AllCtrlList` hear as
//! a device's controllers change:
//! - A change of the controllers, of any one thing that a controller says
//!   among them, notifies the subscribers of both lists of controllers alone.
//!   When the controllers are gone, the responder ends those subscriptions
//!   and notifies `ChannelList`'s.
//! - A device that writes its controllers into the responder's list itself
//!   at each read finds no earlier controller's fields in the room that the
//!   list kept, so a controller that says less than the one before notifies
//!   the subscribers, and one that says the same notifies no one.
//! - A tick reads the controllers only while a list has a subscriber, once
//!   for each tick.

#![cfg(feature = "pe")]

mod common;

use common::pe::{
    Link, end_subscription, notified, pe_rig, programs_header, subscribe, subscription_messages,
};
use common::rig::TestDevice;
use hapto_ci::property::{Command, Header};
use hapto_ci::{ControllerBuilder, ControllerMessage, Controllers, TypeHint, Usage};

/// Returns the header of a request of `ChCtrlList`'s one collection.
fn controllers_header() -> Header {
    let mut header = Header::request("ChCtrlList");
    header.res_id = Some("controllers".into());
    header
}

/// A change that a test makes to one controller of a device's list.
type Change = fn(&mut ControllerBuilder<'_>);

/// Subscribes to both lists of controllers through `link`, and returns the
/// two subscription ids in order.
fn subscribe_to_both(link: &mut Link) -> Vec<String> {
    let mut both = vec![
        subscribe(link, &controllers_header()),
        subscribe(link, &Header::request("AllCtrlList")),
    ];
    both.sort();
    both
}

#[test]
fn a_change_of_the_controllers_notifies_their_lists_subscribers_alone() {
    let mut device = TestDevice::with_programs();
    device.controllers = TestDevice::with_controllers().controllers;
    let mut link = Link::new(pe_rig(device), 4096);
    let channel = subscribe(&mut link, &controllers_header());
    let all = subscribe(&mut link, &Header::request("AllCtrlList"));
    let _programs = subscribe(&mut link, &programs_header());
    let channels = subscribe(&mut link, &Header::request("ChannelList"));
    assert_eq!(subscription_messages(&mut link), []);
    if let Some(mut volume) = link.rig.device.controllers.edit(2) {
        volume.title("Main volume");
    }
    let mut both = vec![
        (Command::Notify, channel.clone()),
        (Command::Notify, all.clone()),
    ];
    both.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(subscription_messages(&mut link), both);
    // A label alone, which CtrlMapList lists, changes the lists too.
    if let Some(mut mode) = link.rig.device.controllers.edit(0) {
        mode.label(4_000_000_000, "Notch");
    }
    assert_eq!(subscription_messages(&mut link), both);
    // The controllers gone, their lists' subscriptions end, and ChannelList
    // loses its link.
    link.rig.device.controllers.clear();
    let mut expected = vec![
        (Command::End, channel),
        (Command::End, all),
        (Command::Notify, channels),
    ];
    expected.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(subscription_messages(&mut link), expected);
}

#[test]
fn a_change_of_any_one_thing_that_a_controller_says_notifies_both_lists() {
    let mut link = Link::new(pe_rig(TestDevice::with_controllers()), 4096);
    let both = subscribe_to_both(&mut link);
    assert_eq!(notified(&mut link), Vec::<String>::new());
    // The device lists the filter mode at 0, the sustain at 1, the volume
    // at 2 and the pressure at 3.
    let changes: [(&str, usize, Change); 10] = [
        ("priority", 2, |volume| {
            volume.priority(3);
        }),
        ("default", 2, |volume| {
            volume.default_value(1);
        }),
        // The sustain rests at 0, which isn't the same as no default.
        ("no default", 1, |sustain| {
            sustain.without_default();
        }),
        ("steps", 0, |mode| {
            mode.steps(4);
        }),
        ("range", 3, |pressure| {
            pressure.min_max(0, 100);
        }),
        ("path", 2, |volume| {
            volume.param_path("/Mix/Main");
        }),
        ("hint", 1, |sustain| {
            sustain.hint(TypeHint::Toggle);
        }),
        ("transmit", 2, |volume| {
            volume.transmit(Usage::Relative);
        }),
        ("recognize", 2, |volume| {
            volume.recognize(Usage::Both);
        }),
        ("channels", 1, |sustain| {
            sustain.only_on(0, 0b1);
        }),
    ];
    for (what, place, change) in changes {
        let mut controller = link.rig.device.controllers.edit(place).expect("listed");
        change(&mut controller);
        assert_eq!(notified(&mut link), both, "{what}");
    }
    // The pressure as it was, but as poly pressure, so only its message
    // changes.
    let controllers = &mut link.rig.device.controllers;
    controllers.retain(|controller| controller.message() != ControllerMessage::ChannelPressure);
    controllers
        .push("Pressure", ControllerMessage::PolyPressure)
        .transmit(Usage::Absolute)
        .min_max(0, 100);
    assert_eq!(notified(&mut link), both, "message");
}

/// Returns a knob and a slider that say everything that a controller can
/// say, but what `left_out` names. When it names "label value", the second
/// label of the knob has another value instead.
fn saying_all_but(left_out: &str) -> Controllers {
    let says = |what: &str| what != left_out;
    let mut controllers = Controllers::new();
    let mut knob = controllers.push("Knob", ControllerMessage::ControlChange(1));
    if says("transmit") {
        knob.transmit(Usage::Both);
    }
    if says("recognize") {
        knob.recognize(Usage::Relative);
    }
    if says("priority") {
        knob.priority(2);
    }
    if says("default") {
        knob.default_value(5);
    }
    if says("steps") {
        knob.steps(4);
    }
    if says("path") {
        knob.param_path("/Knob");
    }
    if says("hint") {
        knob.hint(TypeHint::Toggle);
    }
    if says("labels") {
        let second = if left_out == "label value" { 3 } else { 2 };
        knob.label(1, "One").label(second, "Two");
    }
    if says("channels") {
        knob.only_on(0, 0b11);
    }
    let mut slider = controllers.push("Slider", ControllerMessage::ControlChange(2));
    if says("range") {
        slider.min_max(1, 9);
    }
    controllers
}

#[test]
fn a_controller_written_into_kept_room_says_nothing_of_the_one_before() {
    let mut device = TestDevice::piano();
    device.pushes_controllers = true;
    device.controllers = saying_all_but("");
    let mut link = Link::new(pe_rig(device), 4096);
    let both = subscribe_to_both(&mut link);
    assert_eq!(notified(&mut link), Vec::<String>::new());
    // Each tick writes the device's controllers into the room of the tick
    // before, so a field that the room kept would hide each change.
    for left_out in [
        "transmit",
        "recognize",
        "priority",
        "default",
        "steps",
        "range",
        "path",
        "hint",
        "labels",
        "label value",
        "channels",
    ] {
        link.rig.device.controllers = saying_all_but(left_out);
        assert_eq!(notified(&mut link), both, "without {left_out}");
        link.rig.device.controllers = saying_all_but("");
        assert_eq!(notified(&mut link), both, "with {left_out} again");
    }
    // Ticks that find the controllers as they were notify no one.
    assert_eq!(notified(&mut link), Vec::<String>::new());
}

#[test]
fn a_tick_reads_the_controllers_only_while_a_list_has_a_subscriber() {
    let mut link = Link::new(pe_rig(TestDevice::with_controllers()), 4096);
    for _ in 0..3 {
        link.tick();
    }
    assert_eq!(link.rig.device.controller_reads.get(), 0);
    let id = subscribe(&mut link, &controllers_header());
    link.rig.device.controller_reads.set(0);
    for _ in 0..3 {
        link.tick();
    }
    assert_eq!(link.rig.device.controller_reads.get(), 3);
    end_subscription(&mut link, &id);
    link.rig.device.controller_reads.set(0);
    link.tick();
    assert_eq!(link.rig.device.controller_reads.get(), 0);
}
