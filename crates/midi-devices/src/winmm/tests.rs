//! Tests how the list numbers the ports that share a key, as those of one
//! device do. A port keeps its id while its device turns another port off and
//! on or renames it.

use super::placed;
use crate::id::{Direction, Places};

/// Returns the id of each port in `names`, all of one device, in WinMM's order.
fn ids(names: &[&str], places: &mut Places<super::Port>) -> Vec<String> {
    let entries = (0..).zip(names);
    let entries = entries.map(|(index, name)| ((*name).to_owned(), "keys".to_owned(), index));
    placed(Direction::Input, entries.collect(), places)
        .into_iter()
        .map(|(device, _)| device.id().as_str().to_owned())
        .collect()
}

#[test]
fn a_port_keeps_its_id_while_its_device_turns_another_off_and_on() {
    let mut places = Places::new();
    let [pads, keys] = ["in:keys#0", "in:keys#1"];
    assert_eq!(ids(&["Pads", "Keys"], &mut places), [pads, keys]);
    assert_eq!(ids(&["Keys"], &mut places), [keys], "the pads are off");
    // Windows gives a port that comes back a later number.
    assert_eq!(ids(&["Keys", "Pads"], &mut places), [keys, pads]);
    assert_eq!(ids(&["Keys 2", "Pads"], &mut places), [keys, pads]);
}

#[test]
fn ports_of_one_name_are_told_apart_by_their_order() {
    let mut places = Places::new();
    let both = ["in:keys#0", "in:keys#1"];
    assert_eq!(ids(&["Keys", "Keys"], &mut places), both);
    assert_eq!(ids(&["Keys", "Keys"], &mut places), both, "again");
    assert_eq!(ids(&["Keys"], &mut places), both[..1]);
}
