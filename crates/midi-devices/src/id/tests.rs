//! Tests a device's id and its pair: the place that tells apart the devices
//! that share a key, WinMM's numbered names, and the rules that pair an input
//! with its output by CoreMIDI's entity, by port and by name. The entities
//! are made up, as CoreMIDI's backend would read them from a device.

use super::*;
use Direction::{Input, Output};

/// Returns a device keyed by `key` at `place`, named `name`.
fn device(direction: Direction, name: &str, key: &str, place: usize) -> Device {
    Device::new(
        DeviceId::new(direction, key, place),
        name.to_owned(),
        direction,
    )
}

/// Returns a device of CoreMIDI's named `name`, keyed by its endpoint's own
/// `key`, in `entity`.
fn in_entity(direction: Direction, name: &str, key: &str, entity: Entity) -> Device {
    device(direction, name, key, 0).with_entity(Some(entity))
}

/// Returns the entity whose id is `id`, for an endpoint at `index`, with
/// `others` endpoints of the other direction.
fn at(id: i32, index: usize, others: usize) -> Entity {
    Entity { id, index, others }
}

/// Returns the id of each of `devices` with the id of the device that it
/// pairs with among them, if any.
fn pairs(devices: &[Device]) -> Vec<(&str, Option<&str>)> {
    devices
        .iter()
        .map(|device| {
            let pair = device.pair_among(devices);
            (device.id().as_str(), pair.map(|pair| pair.id().as_str()))
        })
        .collect()
}

#[test]
fn an_input_pairs_with_its_own_port_first_then_a_name_then_winmms_numbers() {
    let devices = [
        // One USB interface with two ports, whose second WinMM names
        // apart in each direction.
        device(Input, "Keys", "usb-1", 0),
        device(Input, "MIDIIN2 (Keys)", "usb-1", 1),
        device(Output, "MIDIOUT2 (Keys)", "usb-1", 1),
        device(Output, "Keys", "usb-1", 0),
        // Ports whose two directions have keys of their own, as
        // CoreMIDI's sources and destinations do, two of one name.
        device(Input, "Bus", "10", 0),
        device(Input, "Bus", "11", 0),
        device(Output, "Bus", "20", 0),
        device(Output, "Bus", "21", 0),
        // Numbered names alone, with no key that they share.
        device(Input, "MIDIIN3 (Pads)", "MIDIIN3 (Pads)", 0),
        device(Output, "MIDIOUT3 (Pads)", "MIDIOUT3 (Pads)", 0),
        // An input with no output, and an output with no input.
        device(Input, "Lonely", "lonely", 0),
        device(Output, "Synth", "Synth", 0),
    ];
    let pairs: Vec<(&str, Option<&str>)> = devices
        .iter()
        .filter(|device| device.direction() == Input)
        .map(|input| {
            let output = input.pair_among(&devices);
            (
                input.id().as_str(),
                output.map(|output| output.id().as_str()),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        [
            ("in:usb-1#0", Some("out:usb-1#0")),
            ("in:usb-1#1", Some("out:usb-1#1")),
            ("in:10#0", Some("out:20#0")),
            ("in:11#0", Some("out:21#0")),
            ("in:MIDIIN3 (Pads)#0", Some("out:MIDIOUT3 (Pads)#0")),
            ("in:lonely#0", None),
        ]
    );
    let output = &devices[2];
    assert_eq!(output.pair_among(&devices), Some(&devices[1]), "and back");
    assert_eq!(devices[11].pair_among(&devices), None, "the synth");
    // A port whose output has a name of its own pairs by its port, not
    // with another output of the input's name.
    let named_apart = [
        device(Input, "Keys", "usb-2", 0),
        device(Output, "Keys", "other", 0),
        device(Output, "Keys Out", "usb-2", 0),
    ];
    let paired = named_apart[0].pair_among(&named_apart);
    assert_eq!(paired.map(Device::name), Some("Keys Out"));
    let other = &named_apart[1];
    assert_eq!(other.pair_among(&named_apart), None, "its input is taken");
    // Two inputs of one name, of which only the first has its own port
    // among the outputs. The second pairs with the output that is left,
    // and back, in either order of the outputs.
    let mixed = [
        device(Input, "Keys", "usb-3", 0),
        device(Input, "Keys", "apart-in", 0),
        device(Output, "Keys", "apart-out", 0),
        device(Output, "Keys", "usb-3", 0),
    ];
    assert_eq!(mixed[0].pair_among(&mixed), Some(&mixed[3]));
    assert_eq!(mixed[1].pair_among(&mixed), Some(&mixed[2]));
    assert_eq!(mixed[2].pair_among(&mixed), Some(&mixed[1]));
    assert_eq!(mixed[3].pair_among(&mixed), Some(&mixed[0]));
    let [first, second, left, ported] = mixed;
    let turned = [first, second, ported, left];
    assert_eq!(turned[0].pair_among(&turned), Some(&turned[2]));
    assert_eq!(turned[1].pair_among(&turned), Some(&turned[3]));
}

#[test]
fn a_source_and_a_destination_named_by_direction_pair_by_their_entity() {
    let devices = [
        in_entity(Input, "Keys In", "keys-in", at(1, 0, 1)),
        in_entity(Output, "Keys Out", "keys-out", at(1, 0, 1)),
    ];
    assert_eq!(
        pairs(&devices),
        [
            ("in:keys-in#0", Some("out:keys-out#0")),
            ("out:keys-out#0", Some("in:keys-in#0"))
        ]
    );
    // Without their entity, the rules by port and name pair them with
    // nothing.
    let apart = devices.map(|device| device.with_entity(None));
    assert_eq!(apart[0].pair_among(&apart), None);
}

#[test]
fn two_devices_of_one_name_pair_each_with_its_own_ports() {
    // Two keyboards of one name, whose destinations CoreMIDI lists in the
    // other order from their sources.
    let devices = [
        in_entity(Input, "Keys", "a-in", at(1, 0, 1)),
        in_entity(Input, "Keys", "b-in", at(2, 0, 1)),
        in_entity(Output, "Keys", "b-out", at(2, 0, 1)),
        in_entity(Output, "Keys", "a-out", at(1, 0, 1)),
    ];
    assert_eq!(
        pairs(&devices),
        [
            ("in:a-in#0", Some("out:a-out#0")),
            ("in:b-in#0", Some("out:b-out#0")),
            ("out:b-out#0", Some("in:b-in#0")),
            ("out:a-out#0", Some("in:a-in#0")),
        ]
    );
    // By name alone, the first keyboard's source pairs with the second's
    // destination.
    let by_name = devices.map(|device| device.with_entity(None));
    assert_eq!(by_name[0].pair_among(&by_name), Some(&by_name[2]));
}

#[test]
fn an_entity_of_two_sources_and_two_destinations_pairs_them_by_index() {
    // The ports share one name, and the destinations are listed in the other
    // order from the sources, so only the index pairs them.
    let devices = [
        in_entity(Input, "Hub", "hub-in-0", at(7, 0, 2)),
        in_entity(Input, "Hub", "hub-in-1", at(7, 1, 2)),
        in_entity(Output, "Hub", "hub-out-1", at(7, 1, 2)),
        in_entity(Output, "Hub", "hub-out-0", at(7, 0, 2)),
    ];
    assert_eq!(
        pairs(&devices),
        [
            ("in:hub-in-0#0", Some("out:hub-out-0#0")),
            ("in:hub-in-1#0", Some("out:hub-out-1#0")),
            ("out:hub-out-1#0", Some("in:hub-in-1#0")),
            ("out:hub-out-0#0", Some("in:hub-in-0#0")),
        ]
    );
}

#[test]
fn an_uneven_entitys_extra_ports_pair_with_its_last_port_the_other_way() {
    let devices = [
        // Three sources and two destinations.
        in_entity(Input, "Pads", "pads-in-0", at(3, 0, 2)),
        in_entity(Input, "Pads", "pads-in-1", at(3, 1, 2)),
        in_entity(Input, "Pads", "pads-in-2", at(3, 2, 2)),
        in_entity(Output, "Pads", "pads-out-0", at(3, 0, 3)),
        in_entity(Output, "Pads", "pads-out-1", at(3, 1, 3)),
        // One source and two destinations.
        in_entity(Input, "Drums", "drums-in-0", at(4, 0, 2)),
        in_entity(Output, "Drums", "drums-out-0", at(4, 0, 1)),
        in_entity(Output, "Drums", "drums-out-1", at(4, 1, 1)),
    ];
    assert_eq!(
        pairs(&devices),
        [
            ("in:pads-in-0#0", Some("out:pads-out-0#0")),
            ("in:pads-in-1#0", Some("out:pads-out-1#0")),
            ("in:pads-in-2#0", Some("out:pads-out-1#0")),
            ("out:pads-out-0#0", Some("in:pads-in-0#0")),
            ("out:pads-out-1#0", Some("in:pads-in-1#0")),
            ("in:drums-in-0#0", Some("out:drums-out-0#0")),
            ("out:drums-out-0#0", Some("in:drums-in-0#0")),
            ("out:drums-out-1#0", Some("in:drums-in-0#0")),
        ]
    );
}

#[test]
fn a_port_whose_entity_has_no_port_the_other_way_pairs_by_its_name() {
    // A source and a destination, each in an entity of its own.
    let devices = [
        in_entity(Input, "Synth", "synth-in", at(5, 0, 0)),
        in_entity(Output, "Synth", "synth-out", at(6, 0, 0)),
    ];
    assert_eq!(devices[0].pair_among(&devices), Some(&devices[1]));
    assert_eq!(devices[1].pair_among(&devices), Some(&devices[0]));
}

#[test]
fn a_port_whose_partner_is_missing_below_the_others_pairs_with_no_other_device() {
    // An entity whose destination at the source's index isn't listed, such
    // as one offline, beside another device's destination of the source's
    // name.
    let devices = [
        in_entity(Input, "Pads", "pads-in-0", at(8, 0, 2)),
        in_entity(Output, "Pads", "pads-out-1", at(8, 1, 1)),
        in_entity(Output, "Pads", "other-out", at(9, 0, 0)),
    ];
    assert_eq!(devices[0].pair_among(&devices), None);
    assert_eq!(devices[2].pair_among(&devices), None, "and back");
}

#[test]
fn a_port_whose_partner_is_missing_above_the_others_pairs_with_nothing() {
    // An entity of two sources and two destinations, whose second
    // destination isn't listed, so the second source isn't past the last.
    let devices = [
        in_entity(Input, "Hub", "hub-in-0", at(7, 0, 2)),
        in_entity(Input, "Hub", "hub-in-1", at(7, 1, 2)),
        in_entity(Output, "Hub", "hub-out-0", at(7, 0, 2)),
    ];
    assert_eq!(
        pairs(&devices),
        [
            ("in:hub-in-0#0", Some("out:hub-out-0#0")),
            ("in:hub-in-1#0", None),
            ("out:hub-out-0#0", Some("in:hub-in-0#0")),
        ]
    );
}

#[test]
fn a_virtual_endpoint_keeps_the_rules_by_port_and_name() {
    let devices = [
        // An app's virtual source, listed before a device of its name.
        device(Input, "Echo", "virtual:Echo", 0),
        in_entity(Input, "Echo", "echo-in", at(1, 0, 1)),
        in_entity(Output, "Echo", "echo-out", at(1, 0, 1)),
        // An app's virtual source and destination of one name, which share
        // a key.
        device(Input, "Loop", "virtual:Loop", 0),
        device(Output, "Loop", "virtual:Loop", 0),
        // An app's virtual source, and a device's destination of its name,
        // whose entity has no source.
        device(Input, "Solo", "virtual:Solo", 0),
        in_entity(Output, "Solo", "solo-out", at(2, 0, 0)),
    ];
    assert_eq!(
        pairs(&devices),
        [
            ("in:virtual:Echo#0", None),
            ("in:echo-in#0", Some("out:echo-out#0")),
            ("out:echo-out#0", Some("in:echo-in#0")),
            ("in:virtual:Loop#0", Some("out:virtual:Loop#0")),
            ("out:virtual:Loop#0", Some("in:virtual:Loop#0")),
            ("in:virtual:Solo#0", Some("out:solo-out#0")),
            ("out:solo-out#0", Some("in:virtual:Solo#0")),
        ]
    );
}

#[test]
fn an_input_that_the_list_doesnt_hold_pairs_only_by_its_port_or_winmms_number() {
    // Three inputs that left the list: one beside an output of its name, one
    // beside an output that it shares a port with, and one beside the output
    // of WinMM's numbered name.
    let named = device(Input, "Keys", "keys-in", 0);
    let ported = device(Input, "Pads", "usb-1", 0);
    let numbered = device(Input, "MIDIIN2 (Drums)", "MIDIIN2 (Drums)", 0);
    let devices = [
        device(Output, "Keys", "keys-out", 0),
        device(Output, "Pads", "usb-1", 0),
        device(Output, "MIDIOUT2 (Drums)", "MIDIOUT2 (Drums)", 0),
    ];
    assert_eq!(named.pair_among(&devices), None);
    assert_eq!(ported.pair_among(&devices), Some(&devices[1]));
    assert_eq!(numbered.pair_among(&devices), Some(&devices[2]));
}

#[test]
fn only_winmms_pattern_of_a_number_and_a_name_counts_as_numbered() {
    assert_eq!(
        numbered_counterpart("MIDIIN2 (Keys)").as_deref(),
        Some("MIDIOUT2 (Keys)")
    );
    assert_eq!(
        numbered_counterpart("MIDIOUT12 (Pads)").as_deref(),
        Some("MIDIIN12 (Pads)")
    );
    assert_eq!(numbered_counterpart("MIDIIN (Keys)"), None, "no number");
    assert_eq!(numbered_counterpart("MIDIIN2"), None, "no name");
    assert_eq!(numbered_counterpart("Keys"), None);
}

#[test]
fn devices_that_share_a_key_are_told_apart_by_their_place() {
    let entries = [
        ("Keys", "path-a", 1),
        ("Keys", "path-b", 2),
        ("Pads", "path-a", 3),
    ]
    .map(|(name, key, data)| (name.to_owned(), key.to_owned(), data));
    let devices = named(Direction::Input, entries);
    let ids: Vec<(&str, i32)> = devices
        .iter()
        .map(|(device, data)| (device.id().as_str(), *data))
        .collect();
    assert_eq!(
        ids,
        [("in:path-a#0", 1), ("in:path-b#0", 2), ("in:path-a#1", 3)]
    );
    let out = named(
        Direction::Output,
        [("Synth".to_owned(), "Synth".to_owned(), ())],
    );
    assert_eq!(out[0].0.id().as_str(), "out:Synth#0");
}

#[test]
fn a_port_keeps_its_place_when_another_with_its_key_leaves() {
    let mut places = Places::new();
    let mut read = |ports: &[(&str, u32)]| -> Vec<usize> {
        places.keep(|key, address| ports.contains(&(key, *address)));
        let place = |&(key, address): &(&str, u32)| places.place(key, address);
        ports.iter().map(place).collect()
    };
    assert_eq!(read(&[("Keys", 1), ("Pads", 2), ("Keys", 3)]), [0, 0, 1]);
    assert_eq!(read(&[("Pads", 2), ("Keys", 3)]), [0, 1]);
    // The next one takes the place that is free.
    assert_eq!(read(&[("Keys", 4), ("Keys", 3)]), [0, 1]);
}
