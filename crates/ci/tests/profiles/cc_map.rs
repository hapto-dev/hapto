//! The Default Control Change Mapping Profile: the reset values of its
//! Appendix A, and the controllers that the appendix gives a function.

use hapto_ci::profiles::cc_map::{RESET, Reset, is_defined};

#[test]
fn the_reset_values_are_appendix_a_s_last_column() {
    // A row from each page of the appendix, as the page prints it.
    for (number, reset) in [
        (0, Reset::DoNotSet),         // bank select
        (1, Reset::Value(0)),         // modulation
        (3, Reset::DeviceSpecific),   // undefined
        (8, Reset::Value(64)),        // balance
        (11, Reset::Value(127)),      // expression
        (31, Reset::DeviceSpecific),  // undefined, page 5
        (40, Reset::Value(64)),       // balance's low byte
        (43, Reset::Value(127)),      // expression's low byte, page 6
        (64, Reset::Value(0)),        // damper, page 7
        (70, Reset::DoNotSet),        // sound controller 1
        (84, Reset::DoNotSet),        // portamento control, page 8
        (88, Reset::DoNotSet),        // high resolution velocity prefix
        (96, Reset::DoNotSet),        // data increment
        (98, Reset::Value(127)),      // NRPN's low byte
        (101, Reset::Value(127)),     // RPN's high byte, page 9
        (119, Reset::DeviceSpecific), // undefined
        (121, Reset::DoNotSet),       // Reset All Controllers, page 10
        (127, Reset::DoNotSet),       // poly mode on
    ] {
        assert_eq!(RESET[number], reset, "control change {number}");
    }
}

#[test]
fn the_appendix_sets_26_values_keeps_35_and_leaves_67_to_the_device() {
    let count = |kind: fn(&Reset) -> bool| RESET.iter().filter(|reset| kind(reset)).count();
    assert_eq!(count(|reset| matches!(reset, Reset::Value(_))), 26);
    assert_eq!(count(|reset| *reset == Reset::DoNotSet), 35);
    assert_eq!(count(|reset| *reset == Reset::DeviceSpecific), 67);
    // The values are 0 for 18 controllers, 64 for the balance's two bytes
    // and 127 for the expression's two bytes and the four parameter number
    // bytes.
    assert_eq!(count(|reset| *reset == Reset::Value(0)), 18);
    let sixty_four: Vec<usize> = (0..128)
        .filter(|&number| RESET[number] == Reset::Value(64))
        .collect();
    assert_eq!(sixty_four, [8, 40]);
    let most: Vec<usize> = (0..128)
        .filter(|&number| RESET[number] == Reset::Value(127))
        .collect();
    assert_eq!(most, [11, 43, 98, 99, 100, 101]);
    // A controller's low byte, 32 to 63, resets as its high byte does.
    for number in 0..32 {
        assert_eq!(RESET[number], RESET[number + 32], "control change {number}");
    }
    // The six switches from the damper to hold 2 reset to off, and the ten
    // sound controllers and the eight channel mode messages keep their values.
    assert!(RESET[64..70].iter().all(|&reset| reset == Reset::Value(0)));
    assert!(RESET[70..80].iter().all(|&reset| reset == Reset::DoNotSet));
    assert!(
        RESET[120..128]
            .iter()
            .all(|&reset| reset == Reset::DoNotSet)
    );
}

#[test]
fn the_appendix_gives_a_function_to_73_controllers() {
    let undefined: Vec<u8> = (0..128).filter(|&number| !is_defined(number)).collect();
    let mut expected = vec![3, 9, 14, 15];
    expected.extend(20..=31);
    // The low bytes of the controllers above.
    let low_bytes: Vec<u8> = expected.iter().map(|number| number + 32).collect();
    expected.extend(low_bytes);
    expected.extend([85, 86, 87, 89, 90]);
    expected.extend(102..=119);
    assert_eq!(undefined, expected);
    assert_eq!(undefined.len(), 128 - 73);
    // The device sets the reset value of each controller that is undefined, and
    // of the general purpose controllers, which the appendix names.
    let general = [16, 17, 18, 19, 48, 49, 50, 51, 80, 81, 82, 83];
    for number in 0..128_u8 {
        let own = RESET[usize::from(number)] == Reset::DeviceSpecific;
        let named = general.contains(&number);
        assert_eq!(own, named || !is_defined(number), "control change {number}");
    }
}

#[test]
fn a_number_past_127_is_no_control_change_so_it_is_not_defined() {
    assert!((128..=u8::MAX).all(|number| !is_defined(number)));
}
