//! The IDs of the profiles that define no details and no Profile Specific
//! Data, and of every profile together.

use hapto_ci::profiles::{
    cc_map, drawbar_organ, drum_map, gm2, gm2_channel, mpe, orchestral, piano, rotary_speaker,
};
use hapto_ci::{Address, Body, Message, ProfileId, ProfileIds, level};

#[test]
fn each_id_is_its_profile_s_table_of_five_bytes() {
    // The Default Control Change Mapping Profile's section 2.2.
    assert_eq!(cc_map::ID.0, [0x7E, 0x21, 0x00, 0x01, 0x01]);
    // The Rotary Speaker Profile's Table 4.
    assert_eq!(rotary_speaker::ID.0, [0x7E, 0x22, 0x00, 0x01, 0x01]);
    // The General MIDI 2 Profile's Table 4.
    assert_eq!(gm2::ID.0, [0x7E, 0x00, 0x00, 0x01, 0x01]);
    // The General MIDI 2 Single Channel Profile's Table 4.
    assert_eq!(gm2_channel::ID.0, [0x7E, 0x20, 0x02, 0x01, 0x01]);
}

#[test]
fn the_nine_ids_name_nine_profiles_each_at_level_1() {
    let all = [
        piano::ID,
        orchestral::ID,
        cc_map::ID,
        drum_map::ID,
        mpe::ID,
        drawbar_organ::ID,
        rotary_speaker::ID,
        gm2::ID,
        gm2_channel::ID,
    ];
    for (index, id) in all.iter().enumerate() {
        assert!(id.is_standard(), "{id:?}");
        assert_eq!(id.level(), level::MINIMUM, "{id:?}");
        for other in &all[index + 1..] {
            assert!(!id.same_profile(*other), "{id:?} and {other:?}");
        }
    }
}

#[test]
fn general_midi_2_is_listed_at_the_function_block_with_device_id_0x7f() {
    // A Reply to Profile Inquiry at the function block lists the General MIDI
    // 2 Profile there, as its section 3.3 requires.
    let enabled = [gm2::ID];
    let reply = Message::new(
        0,
        Address::FunctionBlock,
        crate::common::piano(),
        crate::common::daw(),
        Body::ProfileReply {
            enabled: ProfileIds::new(&enabled),
            disabled: ProfileIds::NONE,
        },
    );
    let mut bytes = Vec::new();
    reply.write(&mut bytes).unwrap();
    // The device ID is 0x7F, the function block's.
    assert_eq!(&bytes[..3], &[0x7E, 0x7F, 0x0D]);
    assert_eq!(&bytes[13..20], &[0x01, 0x00, 0x7E, 0x00, 0x00, 0x01, 0x01]);
    let listed: Vec<ProfileId> = match Message::read(0, &bytes).unwrap().body {
        Body::ProfileReply { enabled, .. } => enabled.iter().collect(),
        _ => panic!("not a Reply to Profile Inquiry"),
    };
    assert_eq!(listed, [gm2::ID]);
}
