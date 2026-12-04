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
    }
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
            "in:four:0#0 Four Port",
            // No port yet, so the block's name.
            "in:four:1#0 Port B",
            "out:four:0#0 Port A",
            // No port and no block name, so the endpoint's.
            "out:four:1#0 Four Port",
        ]
    );
}

#[test]
fn a_midi_1_endpoint_that_describes_no_cable_is_one_device_each_way() {
    let mut found = Found::new();
    found
        .endpoints
        .add(endpoint("bare", "Bare", Kind::Midi1(Vec::new())));
    assert_eq!(listed(&found), ["in:bare:0#0 Bare", "out:bare:0#0 Bare"]);
}

#[test]
fn a_midi_2_endpoint_is_one_device_in_each_direction_that_it_carries() {
    let mut found = Found::new();
    found
        .endpoints
        .add(endpoint("synth", "Synth", Kind::Midi2(Flow::Both)));
    found
        .endpoints
        .add(endpoint("pad", "Pad", Kind::Midi2(Flow::In)));
    found
        .endpoints
        .add(endpoint("lights", "Lights", Kind::Midi2(Flow::Out)));
    assert_eq!(
        listed(&found),
        [
            "in:synth#0 Synth",
            "in:pad#0 Pad",
            "out:synth#0 Synth",
            "out:lights#0 Lights",
        ]
    );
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
    let synth = |name: &str| endpoint("synth", name, Kind::Midi2(Flow::Both));
    assert!(table.add(synth("Synth")));
    assert!(table.add(endpoint("pad", "Pad", Kind::Midi2(Flow::In))));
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
