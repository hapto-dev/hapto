use super::*;

fn cable(name: &str, group: u8, flow: Flow) -> Cable {
    Cable {
        name: name.to_owned(),
        group,
        flow,
    }
}

fn endpoint(id: &str, name: &str, kind: Kind) -> Endpoint {
    Endpoint {
        id: id.to_owned(),
        name: name.to_owned(),
        kind,
        multi_client: true,
        arrival: 0,
    }
}

/// Returns the kind of a UMP endpoint that flows as `flow` and takes
/// MIDI 2.0.
fn ump(flow: Flow) -> Kind {
    Kind::Midi2(flow, Takes::Midi2)
}

fn port(endpoint: &str, group: u8, direction: Direction, name: &str) -> Port {
    Port {
        id: format!("{endpoint}/{group}/{direction:?}"),
        endpoint: endpoint.to_owned(),
        group,
        direction,
        name: name.to_owned(),
    }
}

fn listed(found: &Found) -> Vec<String> {
    found
        .devices()
        .iter()
        .map(|device| format!("{} {}", device.id(), device.name()))
        .collect()
}

#[test]
fn a_midi_1_endpoint_is_a_device_for_each_cable_named_after_its_port() {
    let mut found = Found::new();
    found.endpoints.add(endpoint(
        "four",
        "Four Port",
        Kind::Midi1(vec![
            cable("Port A", 0, Flow::In),
            cable("Port B", 1, Flow::In),
            cable("Port A", 0, Flow::Out),
            cable("", 1, Flow::Out),
        ]),
    ));
    // The service has made one port so far, and its name is the one that the
    // PC's naming setting picked.
    found
        .ports
        .add(port("FOUR", 0, Direction::Input, "Four Port"));
    assert_eq!(
        listed(&found),
        [
            "in:wms:four:0#0 Four Port",
            // No port yet, so the block's name.
            "in:wms:four:1#0 Port B",
            "out:wms:four:0#0 Port A",
            // No port and no block name, so the endpoint's.
            "out:wms:four:1#0 Four Port",
        ]
    );
}

#[test]
fn a_midi_1_endpoint_that_describes_no_cable_is_one_device_each_way() {
    let mut found = Found::new();
    found
        .endpoints
        .add(endpoint("bare", "Bare", Kind::Midi1(Vec::new())));
    assert_eq!(
        listed(&found),
        ["in:wms:bare:0#0 Bare", "out:wms:bare:0#0 Bare"]
    );
}

#[test]
fn a_midi_2_endpoint_is_one_device_in_each_direction_that_it_carries() {
    let mut found = Found::new();
    found
        .endpoints
        .add(endpoint("synth", "Synth", ump(Flow::Both)));
    found.endpoints.add(endpoint("pad", "Pad", ump(Flow::In)));
    found
        .endpoints
        .add(endpoint("lights", "Lights", ump(Flow::Out)));
    assert_eq!(
        listed(&found),
        [
            "in:wms:synth#0 Synth",
            "in:wms:pad#0 Pad",
            "out:wms:synth#0 Synth",
            "out:wms:lights#0 Lights",
        ]
    );
}

#[test]
fn a_place_holds_until_its_device_goes_or_its_endpoint_comes_anew() {
    let mut found = Found::new();
    let four = |cables| endpoint("four", "Four Port", Kind::Midi1(cables));
    let (a, b) = (cable("A", 0, Flow::In), cable("B", 1, Flow::Both));
    found.endpoints.add(four(vec![a, b]));
    let at = |group| Place {
        endpoint: "four".to_owned(),
        route: Route::Cable(group),
        arrival: 0,
    };
    assert!(found.holds(Direction::Input, &at(0)));
    assert!(!found.holds(Direction::Output, &at(0)), "A only sends");
    assert!(found.holds(Direction::Output, &at(1)));
    found.endpoints.update(four(vec![cable("A", 0, Flow::In)]));
    assert!(!found.holds(Direction::Output, &at(1)), "B went");
    let mut anew = four(vec![cable("A", 0, Flow::In)]);
    anew.arrival = 1;
    found.endpoints.remove("four");
    assert!(!found.holds(Direction::Input, &at(0)), "the endpoint went");
    found.endpoints.add(anew);
    assert!(!found.holds(Direction::Input, &at(0)), "and came back");
}

#[test]
fn blocks_that_flow_both_ways_together_carry_both_and_no_blocks_carry_both() {
    assert_eq!(Flow::of([Flow::In, Flow::In]), Flow::In);
    assert_eq!(Flow::of([Flow::In, Flow::Out]), Flow::Both);
    assert_eq!(Flow::of([]), Flow::Both);
}

#[test]
fn a_table_keeps_each_place_and_says_whether_it_changed() {
    let mut table = Table::new();
    let synth = |name: &str| endpoint("synth", name, ump(Flow::Both));
    assert!(table.add(synth("Synth")));
    assert!(table.add(endpoint("pad", "Pad", ump(Flow::In))));
    // The same again changes nothing, and a new name keeps its place.
    assert!(!table.update(synth("Synth")));
    assert!(table.update(synth("Renamed")));
    let names: Vec<&str> = table.iter().map(|kept| kept.name.as_str()).collect();
    assert_eq!(names, ["Renamed", "Pad"]);
    // An update after the endpoint was removed doesn't bring it back.
    assert!(table.remove("synth"));
    assert!(!table.update(synth("Late")));
    assert!(!table.remove("synth"));
    assert!(table.get("synth").is_none());
}

#[test]
fn a_cable_takes_its_groups_messages_on_group_1_and_a_midi_2_device_takes_every_message() {
    // A MIDI 1.0 note-on on group 4.
    let note = [0x2391_3C64, 0, 0, 0];
    assert_eq!(Route::Cable(3).pass(note), Some([0x2091_3C64, 0, 0, 0]));
    assert_eq!(Route::Cable(2).pass(note), None);
    assert_eq!(Route::All.pass(note), Some(note));
    // An endpoint discovery message has no group, so it reaches a MIDI 2.0
    // device as it came, and no cable.
    let discovery = [0xF000_0101, 0x0000_001F, 0, 0];
    assert_eq!(Route::All.pass(discovery), Some(discovery));
    assert_eq!(Route::Cable(0).pass(discovery), None);
    // The app's own endpoint replies to it, so its input never reads it, but
    // reads every other message as it came.
    assert_eq!(Route::Own.pass(discovery), None);
    assert_eq!(Route::Own.pass(note), Some(note));
}

#[test]
fn a_packet_goes_out_to_a_cable_on_its_group_and_to_a_midi_2_device_as_it_is() {
    // A MIDI 1.0 note-on on group 1, which goes out on a cable's group 4.
    let note = [0x2090_3C64, 0, 0, 0];
    assert_eq!(Route::Cable(3).onto(note), [0x2390_3C64, 0, 0, 0]);
    // A MIDI 2.0 note-on on group 5.
    let note = [0x4490_3C00, 0xFFFF_0000, 0, 0];
    assert_eq!(Route::All.onto(note), note);
    assert_eq!(Route::Own.onto(note), note);
}

#[test]
fn a_midi_1_endpoint_takes_bytes_and_a_ump_endpoint_takes_its_protocol() {
    let bytes = endpoint("four", "Four Port", Kind::Midi1(Vec::new()));
    assert_eq!(bytes.takes(), Takes::Midi1);
    let ump = endpoint("pad", "Pad", Kind::Midi2(Flow::In, Takes::Midi1Packets));
    assert_eq!(ump.takes(), Takes::Midi1Packets);
}

#[test]
fn a_device_is_found_at_its_endpoint_on_its_route() {
    let mut found = Found::new();
    let cables = vec![cable("A", 0, Flow::In), cable("B", 1, Flow::Both)];
    found
        .endpoints
        .add(endpoint("four", "Four Port", Kind::Midi1(cables)));
    found.endpoints.add(Endpoint {
        arrival: 7,
        ..endpoint("synth", "Synth", ump(Flow::Both))
    });
    let place = |direction, key| found.place(&DeviceId::new(direction, key, 0));
    let at = |endpoint: &str, route, arrival| Place {
        endpoint: endpoint.to_owned(),
        route,
        arrival,
    };
    assert_eq!(
        place(Direction::Input, "wms:four:1"),
        Some(at("four", Route::Cable(1), 0))
    );
    assert_eq!(
        place(Direction::Output, "wms:four:1"),
        Some(at("four", Route::Cable(1), 0))
    );
    assert_eq!(
        place(Direction::Input, "wms:synth"),
        Some(at("synth", Route::All, 7))
    );
    // Cable A takes no MIDI, and the bare endpoint's id isn't a key.
    assert_eq!(place(Direction::Output, "wms:four:0"), None);
    assert_eq!(place(Direction::Input, "synth"), None);
}

#[test]
fn only_this_backends_keys_are_its_own() {
    let id = |direction, key: &str| DeviceId::new(direction, key, 0);
    assert!(is_key_of(&id(Direction::Input, "wms:synth")));
    assert!(is_key_of(&id(Direction::Output, "wms:four:1")));
    // WinMM's keys for the same synth and for a device without a path.
    let path = r"\\?\swd#midisrv#midiu_gmsynth_gm1#{e7cce071-3c03-423f-88d3-f1045d02552b}";
    assert!(!is_key_of(&id(Direction::Output, path)));
    assert!(!is_key_of(&id(
        Direction::Output,
        "Microsoft GS Wavetable Synth"
    )));
}
