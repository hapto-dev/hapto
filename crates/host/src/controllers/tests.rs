//! Tests of the controllers that a plugin lists: their builders and
//! refusals, the list that the engine builds from them, and the limits that
//! a profile's claim puts on them.

use hapto_ci::{ControllerMessage, Controllers, Offer, ProfileId, TypeHint, step_value};
use hapto_params::Kind;

use crate::RegisteredController;

use super::claims::{ORCHESTRAL, PIANO};
use super::{ListedController, Pointer, add_tied, check_controllers, limit_claimed, rest};

#[test]
fn a_listed_controller_adds_itself_to_a_list_as_the_engine_would() {
    let lid = ListedController::control_change(80, "Lid")
        .with_labels(&["Closed", "Half", "Open"])
        .with_default(0.5)
        .with_priority(2)
        .with_group("Body/Case");
    let mut list = Controllers::new();
    lid.add_to(&mut list);
    let entry = list.get(0).expect("added");
    assert_eq!(entry.title(), "Lid");
    assert_eq!(entry.message(), ControllerMessage::ControlChange(80));
    assert_eq!(entry.priority(), Some(2));
    assert_eq!(entry.steps(), Some(3));
    assert_eq!(entry.hint(), Some(TypeHint::ValueSelect));
    assert_eq!(entry.param_path(), "/Body/Case/Lid");
    // The middle of three labels rests at its own label's value.
    assert_eq!(entry.default_value(), step_value(1, 3));
    let labels: Vec<(u32, &str)> = entry
        .labels()
        .iter()
        .map(|(value, title)| (*value, title.as_str()))
        .collect();
    assert_eq!(
        labels,
        [
            (step_value(0, 3).expect("a step"), "Closed"),
            (step_value(1, 3).expect("a step"), "Half"),
            (step_value(2, 3).expect("a step"), "Open"),
        ]
    );
}

#[test]
fn each_builder_says_its_own_part() {
    let mut list = Controllers::new();
    ListedController::control_change(64, "Sustain")
        .momentary()
        .add_to(&mut list);
    ListedController::control_change(65, "Portamento")
        .toggle()
        .add_to(&mut list);
    ListedController::control_change(1, "Modulation")
        .with_steps(8)
        .add_to(&mut list);
    ListedController::pitch_bend("Bend").add_to(&mut list);
    ListedController::channel_pressure("Pressure").add_to(&mut list);
    ListedController::poly_pressure("Key pressure").add_to(&mut list);
    ListedController::assignable(1, 7, "Cutoff")
        .with_default(0.25)
        .add_to(&mut list);
    let hints: Vec<Option<TypeHint>> = list.iter().map(hapto_ci::ControllerEntry::hint).collect();
    assert_eq!(
        hints,
        [
            Some(TypeHint::Momentary),
            Some(TypeHint::Toggle),
            None,
            None,
            None,
            None,
            None
        ]
    );
    let get = |place: usize| list.get(place).expect("listed");
    assert_eq!(get(2).steps(), Some(8));
    // Pitch bend rests at its centre, and the rest at 0 unless they say.
    assert_eq!(get(3).default_value(), Some(0x8000_0000));
    assert_eq!(get(4).default_value(), Some(0));
    assert_eq!(get(5).message(), ControllerMessage::PolyPressure);
    assert_eq!(get(6).default_value(), Some(1_073_741_824));
    assert_eq!(get(6).priority(), None);
}

#[test]
fn a_stepped_controller_rests_at_the_step_whose_share_holds_its_default() {
    // Four steps share the range in quarters.
    assert_eq!(rest(0.0, Some(4)), step_value(0, 4).expect("a step"));
    assert_eq!(rest(0.3, Some(4)), step_value(1, 4).expect("a step"));
    assert_eq!(rest(0.5, Some(4)), step_value(2, 4).expect("a step"));
    assert_eq!(rest(1.0, Some(4)), step_value(3, 4).expect("a step"));
    // Step k of n rests at k / (n - 1), each landing in its own share.
    for steps in 2..=12_u32 {
        for step in 0..steps {
            let default = step as f32 / (steps - 1) as f32;
            assert_eq!(
                rest(default, Some(steps)),
                step_value(step, steps).expect("a step")
            );
        }
    }
    // Without steps the default is as it is.
    assert_eq!(rest(0.5, None), 0x8000_0000);
    assert_eq!(rest(1.0, None), u32::MAX);
}

#[test]
fn a_controller_without_a_default_adds_none_until_with_default_gives_it_one() {
    // One list for every controller, so that each is written into the room
    // of the one before it.
    let mut list = Controllers::new();
    let mut rests_at = |controller: ListedController| {
        list.clear();
        controller.add_to(&mut list);
        list.get(0).expect("added").default_value()
    };
    let damper = ListedController::registered(0x41, 0x0A, "Highest damper");
    assert_eq!(rests_at(damper), Some(0));
    assert_eq!(rests_at(damper.without_default()), None);
    assert_eq!(
        rests_at(damper.with_default(0.5).without_default()),
        None,
        "it removes a default that the plugin gave"
    );
    assert_eq!(
        rests_at(damper.without_default().with_default(0.5)),
        Some(0x8000_0000)
    );
    assert_eq!(
        rests_at(ListedController::pitch_bend("Bend").without_default()),
        None
    );
    assert_eq!(
        rests_at(ListedController::control_change_14(7, 39, "Volume").without_default()),
        None
    );
    // Steps and labels give it none back, in either order.
    let room = ListedController::control_change(80, "Room").with_default(1.0);
    let labels = &["Small", "Hall"];
    assert_eq!(rests_at(room.with_labels(labels).without_default()), None);
    assert_eq!(rests_at(room.without_default().with_steps(4)), None);
    assert_eq!(
        rests_at(room.without_default().with_labels(labels).with_default(1.0)),
        step_value(1, 2)
    );
    assert_eq!(damper.default(), Some(0.0));
    assert_eq!(damper.without_default().default(), None);
}

#[test]
fn removing_a_default_changes_nothing_else_that_a_controller_says() {
    let lid = ListedController::control_change(80, "Lid")
        .with_labels(&["Closed", "Half", "Open"])
        .with_default(0.5)
        .with_priority(2)
        .with_group("Body/Case");
    assert_ne!(lid.without_default(), lid);
    assert_eq!(lid.without_default().with_default(0.5), lid);
}

#[test]
fn a_path_escapes_as_a_json_pointer_and_is_left_out_past_256_bytes() {
    assert_eq!(Pointer::new("", "Sustain").as_str(), "/Sustain");
    assert_eq!(
        Pointer::new("Pedals", "Sustain").as_str(),
        "/Pedals/Sustain"
    );
    // A group's `/` separates its parts, and empty parts go.
    assert_eq!(Pointer::new("/A//B/", "C").as_str(), "/A/B/C");
    // `~` is `~0` everywhere, and the title's own `/` is `~1`.
    assert_eq!(
        Pointer::new("Tilde~Group", "On/Off ~").as_str(),
        "/Tilde~0Group/On~1Off ~0"
    );
    // 2 bytes each: the slash and 127 of them make 255 bytes, and one
    // more passes the 256.
    let fits = "é".repeat(127);
    assert_eq!(Pointer::new("", &fits).as_str().len(), 255);
    let fits = format!("{fits}a");
    assert_eq!(Pointer::new("", &fits).as_str().len(), 256);
    let past = format!("{fits}a");
    assert_eq!(Pointer::new("", &past).as_str(), "");
    // An escape that crosses the end doesn't fit either.
    let tilde = format!("{}~", "a".repeat(254));
    assert_eq!(Pointer::new("", &tilde).as_str(), "");
}

#[test]
fn a_claimed_controller_applies_where_its_profile_is_on_and_others_everywhere() {
    let declared = [
        ListedController::registered(0x41, 1, "Hardness"),
        ListedController::control_change(64, "Sustain"),
        ListedController::registered(0x20, 0x22, "Articulation"),
    ];
    let read = |offers: &[Offer]| {
        let mut list = Controllers::new();
        for controller in &declared {
            controller.add_to(&mut list);
        }
        limit_claimed(&mut list, offers);
        list
    };
    // No offer of the Piano Profile: everywhere.
    let list = read(&[]);
    assert_eq!(list.len(), 3);
    assert!(list.iter().all(|entry| entry.applies_on(5, 9)));
    // On at channel 3 of group 1, and again at channel 1 of group 0.
    let offers = [
        Offer::channel(PIANO, 1, 2, true),
        Offer::channel(PIANO, 0, 0, true),
    ];
    let list = read(&offers);
    let hardness = list.get(0).expect("listed");
    assert!(hardness.applies_on(1, 2) && hardness.applies_on(0, 0));
    assert!(!hardness.applies_on(0, 2) && !hardness.applies_on(1, 0));
    let sustain = list.get(1).expect("listed");
    assert!(sustain.applies_on(0, 2), "unclaimed");
    // The articulation's profile isn't offered, so it applies everywhere.
    assert!(list.get(2).expect("listed").applies_on(3, 3));
    // Offered but off everywhere: gone.
    let list = read(&[Offer::channel(PIANO, 0, 0, false)]);
    let titles: Vec<&str> = list.iter().map(hapto_ci::ControllerEntry::title).collect();
    assert_eq!(titles, ["Sustain", "Articulation"]);
    // A group's offer covers its channels, and one over several channels
    // runs on into the next group.
    let list = read(&[Offer::group(ORCHESTRAL, 4, true)]);
    let articulation = list.get(2).expect("listed");
    assert!(articulation.applies_on(4, 15) && !articulation.applies_on(5, 0));
    let mut wide = Offer::channel(PIANO, 0, 14, true);
    wide.channels = 3;
    let list = read(&[wide]);
    let hardness = list.get(0).expect("listed");
    assert!(hardness.applies_on(0, 14) && hardness.applies_on(0, 15) && hardness.applies_on(1, 0));
    assert!(!hardness.applies_on(1, 1));
}

#[test]
fn a_claimed_per_note_controller_and_an_offer_that_is_off_beside_one_that_is_on() {
    let mut list = Controllers::new();
    list.push("Damper", ControllerMessage::PerNoteRegistered(13));
    list.push("Vibrato", ControllerMessage::PerNoteRegistered(7));
    // On at channel 1, offered but off at channel 3.
    let offers = [
        Offer::channel(PIANO, 0, 0, true),
        Offer::channel(PIANO, 0, 2, false),
    ];
    limit_claimed(&mut list, &offers);
    let damper = list.get(0).expect("listed");
    assert!(damper.applies_on(0, 0) && !damper.applies_on(0, 2));
    // Per-note controller 7 belongs to no profile.
    assert!(list.get(1).expect("listed").applies_on(0, 2));
}

#[test]
fn a_profile_s_claim_follows_its_level_but_not_another_profile() {
    let later = ProfileId::standard(0x20, 0x00, 0x01, 0x02);
    let mut list = Controllers::new();
    ListedController::registered(0x41, 1, "Hardness").add_to(&mut list);
    limit_claimed(&mut list, &[Offer::channel(later, 0, 3, true)]);
    let hardness = list.get(0).expect("listed");
    assert!(hardness.applies_on(0, 3) && !hardness.applies_on(0, 0));
}

#[test]
fn controllers_of_messages_that_share_no_number_pass_the_check() {
    check_controllers(
        true,
        true,
        &[
            ListedController::control_change(8, "Balance"),
            ListedController::control_change_14(7, 39, "Volume"),
            ListedController::control_change_14(10, 42, "Pan"),
            ListedController::registered(0, 1, "Fine tuning"),
            ListedController::assignable(0, 1, "Cutoff"),
            ListedController::pitch_bend("Bend"),
        ],
        &[],
    );
    // A plugin without controllers needs neither MIDI nor MIDI-CI.
    check_controllers(false, false, &[], &[]);
}

// An exporter evaluates `check_info` while compiling, and a plugin's
// `CONTROLLERS` builds each controller there, so these panics fail the
// build, as the doc tests in `refusals.rs` show for the plugin's own.

#[test]
#[should_panic(expected = "from MIDI input")]
fn controllers_without_midi_input_are_refused() {
    check_controllers(false, true, &[ListedController::pitch_bend("Bend")], &[]);
}

#[test]
#[should_panic(expected = "give the plugin a `MIDI_CI` identity")]
fn controllers_without_a_midi_ci_identity_are_refused() {
    check_controllers(true, false, &[ListedController::pitch_bend("Bend")], &[]);
}

#[test]
fn each_overlap_of_two_controllers_is_refused() {
    use std::panic::catch_unwind;
    let pairs = [
        (
            ListedController::control_change(7, "A"),
            ListedController::control_change(7, "B"),
        ),
        (
            ListedController::control_change(39, "A"),
            ListedController::control_change_14(7, 39, "B"),
        ),
        (
            ListedController::control_change_14(7, 39, "A"),
            ListedController::control_change(7, "B"),
        ),
        (
            ListedController::control_change_14(7, 39, "A"),
            ListedController::control_change_14(7, 39, "B"),
        ),
        (
            ListedController::registered(0, 1, "A"),
            ListedController::registered(0, 1, "B"),
        ),
        (
            ListedController::assignable(2, 3, "A"),
            ListedController::assignable(2, 3, "B"),
        ),
        (
            ListedController::channel_pressure("A"),
            ListedController::channel_pressure("B"),
        ),
        (
            ListedController::poly_pressure("A"),
            ListedController::poly_pressure("B"),
        ),
        (
            ListedController::pitch_bend("A"),
            ListedController::pitch_bend("B"),
        ),
    ];
    for (one, two) in pairs {
        let refused = catch_unwind(|| check_controllers(true, true, &[one, two], &[])).is_err();
        assert!(refused, "{one:?} and {two:?}");
    }
    // A registered and an assignable controller of one number are two.
    check_controllers(
        true,
        true,
        &[
            ListedController::registered(0, 1, "A"),
            ListedController::assignable(0, 1, "B"),
        ],
        &[],
    );
}

#[test]
#[should_panic(expected = "needs a title")]
fn a_listed_controller_without_a_title_is_refused() {
    let _ = ListedController::channel_pressure("");
}

#[test]
#[should_panic(expected = "channel mode messages")]
fn a_channel_mode_message_is_refused_as_a_control_change() {
    let _ = ListedController::control_change(120, "All sound off");
}

#[test]
fn control_change_119_is_the_last_that_lists() {
    let _ = ListedController::control_change(119, "Undefined");
}

#[test]
#[should_panic(expected = "number plus 32")]
fn a_14_bit_pair_other_than_midi_1_0_s_is_refused() {
    let _ = ListedController::control_change_14(80, 3, "Odd pair");
}

#[test]
#[should_panic(expected = "number plus 32")]
fn a_14_bit_pair_past_31_is_refused() {
    let _ = ListedController::control_change_14(32, 64, "Past");
}

#[test]
#[should_panic(expected = "null function")]
fn the_null_registered_controller_is_refused() {
    let _ = ListedController::registered(127, 127, "Null");
}

#[test]
#[should_panic(expected = "each from 0 to 127")]
fn a_registered_controller_past_127_is_refused() {
    let _ = ListedController::registered(128, 0, "Past");
}

#[test]
#[should_panic(expected = "each from 0 to 127")]
fn an_assignable_controller_past_127_is_refused() {
    let _ = ListedController::assignable(0, 128, "Past");
}

#[test]
#[should_panic(expected = "from 0 to 1")]
fn a_default_past_1_is_refused() {
    let _ = ListedController::control_change(1, "Modulation").with_default(1.5);
}

#[test]
#[should_panic(expected = "from 0 to 1")]
fn a_default_of_no_number_is_refused() {
    let _ = ListedController::control_change(1, "Modulation").with_default(f32::NAN);
}

#[test]
#[should_panic(expected = "at least 2")]
fn one_step_is_refused() {
    let _ = ListedController::control_change(1, "Modulation").with_steps(1);
}

#[test]
#[should_panic(expected = "at least 2")]
fn one_label_is_refused() {
    let _ = ListedController::control_change(1, "Modulation").with_labels(&["Only"]);
}

#[test]
#[should_panic(expected = "can't be empty")]
fn an_empty_label_is_refused() {
    let _ = ListedController::control_change(1, "Modulation").with_labels(&["A", ""]);
}

#[test]
#[should_panic(expected = "one step for each label")]
fn steps_after_labels_of_another_count_are_refused() {
    let _ = ListedController::control_change(1, "Mode")
        .with_labels(&["A", "B", "C"])
        .with_steps(5);
}

#[test]
#[should_panic(expected = "one step for each label")]
fn labels_after_steps_of_another_count_are_refused() {
    let _ = ListedController::control_change(1, "Mode")
        .with_steps(5)
        .with_labels(&["A", "B", "C"]);
}

#[test]
fn steps_and_labels_of_one_count_agree_in_either_order() {
    let one = ListedController::control_change(1, "Mode")
        .with_steps(2)
        .with_labels(&["A", "B"]);
    let two = ListedController::control_change(1, "Mode")
        .with_labels(&["A", "B"])
        .with_steps(2);
    assert_eq!(one, two);
}

#[test]
#[should_panic(expected = "priority is from 1")]
fn a_priority_of_0_is_refused() {
    let _ = ListedController::control_change(1, "Modulation").with_priority(0);
}

#[test]
fn a_tied_controller_is_listed_as_its_parameter_is_and_stepped_as_the_engine_steps_it() {
    let mut list = Controllers::new();
    let tied = |index| RegisteredController::new(0x41, index, "key");
    // The Piano Profile's lid, resting at Full Stick, rests at the profile's
    // default for it.
    const POSITIONS: &[&str] = &[
        "Closed",
        "Short Stick",
        "Half Stick",
        "Full Stick",
        "Lid Off",
    ];
    add_tied(
        &mut list,
        &tied(7),
        "Lid",
        "Case",
        &Kind::Choice(POSITIONS),
        3.0,
    );
    add_tied(&mut list, &tied(0x20), "Sordino", "", &Kind::Bool, 1.0);
    add_tied(
        &mut list,
        &tied(8),
        "Count",
        "",
        &Kind::continuous(0.0, 10.0, 1.0, None),
        5.0,
    );
    let skewed = Kind::continuous(20.0, 20_000.0, 1.0, Some(1_000.0));
    add_tied(&mut list, &tied(9), "Cutoff", "", &skewed, 1_000.0);
    let get = |place: usize| list.get(place).expect("listed");
    let lid = get(0);
    assert_eq!(
        lid.message(),
        ControllerMessage::Registered {
            bank: 0x41,
            index: 7
        }
    );
    assert_eq!((lid.title(), lid.param_path()), ("Lid", "/Case/Lid"));
    assert_eq!(
        (lid.steps(), lid.hint()),
        (Some(5), Some(TypeHint::ValueSelect))
    );
    assert_eq!(lid.default_value(), Some(0xB333_3333));
    assert_eq!(lid.labels().len(), 5);
    let sordino = get(1);
    assert_eq!(
        (sordino.steps(), sordino.hint()),
        (Some(2), Some(TypeHint::Momentary))
    );
    assert_eq!(sordino.default_value(), Some(u32::MAX));
    let count = get(2);
    assert_eq!(
        (count.steps(), count.hint()),
        (Some(11), Some(TypeHint::Continuous))
    );
    assert_eq!(count.default_value(), step_value(5, 11));
    // A skewed range's steps would land elsewhere, so it has none, and it
    // rests at its default's 0 to 1, the skew centre at the middle. That goes
    // through `powf`, whose last bit Rust leaves open and Miri varies.
    let cutoff = get(3);
    assert_eq!(
        (cutoff.steps(), cutoff.hint()),
        (None, Some(TypeHint::Continuous))
    );
    let rests = cutoff.default_value().expect("a default");
    assert!(rests.abs_diff(0x8000_0000) <= 1, "{rests:#X}");
}

#[test]
fn a_tied_parameter_with_many_steps_rests_at_its_default_s_own_step() {
    // Defaults near the end of ranges of thousands of steps, where a step's
    // share of the range is smallest. The last two land a step low when the
    // step is taken from an f32 and floored.
    for (kind, default, step, steps) in [
        (
            Kind::continuous(0.0, 4_095.0, 1.0, None),
            4_094.0,
            4_094,
            4_096,
        ),
        (Kind::continuous(0.0, 409.5, 0.1, None), 409.3, 4_093, 4_096),
        (
            Kind::continuous(-4_095.0, 0.0, 1.0, None),
            -1.0,
            4_094,
            4_096,
        ),
        (Kind::continuous(0.0, 4_095.0, 1.0, None), 1.0, 1, 4_096),
        (
            Kind::continuous(-100.0, -59.06, 0.01, None),
            -59.07,
            4_093,
            4_095,
        ),
        (
            Kind::continuous(-100.0, -70.01, 0.01, None),
            -70.02,
            2_998,
            3_000,
        ),
    ] {
        let mut list = Controllers::new();
        let tied = RegisteredController::new(0, 0x40, "key");
        add_tied(&mut list, &tied, "Many", "", &kind, default);
        let listed = list.get(0).expect("listed");
        assert_eq!(listed.steps(), Some(steps), "{default}");
        assert_eq!(listed.default_value(), step_value(step, steps), "{default}");
    }
}

#[test]
#[should_panic(expected = "tied to a parameter")]
fn a_registered_controller_both_listed_and_tied_is_refused() {
    check_controllers(
        true,
        true,
        &[ListedController::registered(0x41, 7, "Lid")],
        &[RegisteredController::new(0x41, 7, "lid")],
    );
}

#[test]
fn a_listed_controller_and_a_tied_one_of_another_bank_or_index_pass_the_check() {
    let listed = [ListedController::registered(0x41, 7, "Lid")];
    for (bank, index) in [(0x40, 7), (0x41, 8)] {
        check_controllers(
            true,
            true,
            &listed,
            &[RegisteredController::new(bank, index, "lid")],
        );
    }
}
