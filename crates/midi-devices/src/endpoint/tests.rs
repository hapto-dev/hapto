//! Tests the app's own endpoint where no system is needed: the UMP Stream
//! replies, packet by packet, which the Windows MIDI Services backend's tests
//! check against Microsoft's for the same endpoint, the limits that the
//! description is checked against, and the key of the endpoint's devices.

use super::stream::{Replies, is_stream};
use super::{BlockDirection, EndpointError, EndpointInfo, FunctionBlock, Identity, own_key};
use crate::id::{Device, DeviceId, Direction};

/// The endpoint that the Windows MIDI Services backend's probe made on the
/// test guest, whose replies from Microsoft's API are below.
fn probe() -> EndpointInfo {
    let identity = Identity {
        manufacturer: [0x7D, 0, 0],
        family: 0x01 << 7 | 0x02,
        model: 0x03 << 7 | 0x04,
        revision: [0, 1, 2, 3],
    };
    EndpointInfo::new("Hapto Probe Endpoint", "hapto12345", identity).with_block(
        FunctionBlock::new("Probe Block", 0, 1, BlockDirection::Bidirectional),
    )
}

/// Returns the replies of `info` to the request `words`.
fn answered(info: &EndpointInfo, words: [u32; 4]) -> Vec<[u32; 4]> {
    let mut sent = Vec::new();
    Replies::new(info).answer(words, |packet| sent.push(packet));
    sent
}

#[test]
fn an_endpoint_discovery_gets_the_packets_that_microsofts_api_sends() {
    let all = answered(&probe(), [0xF000_0101, 0x0000_001F, 0, 0]);
    assert_eq!(
        all,
        [
            // Static blocks, one of them, and the MIDI 2.0 Protocol.
            [0xF001_0101, 0x8100_0200, 0, 0],
            [0xF002_0000, 0x007D_0000, 0x0201_0403, 0x0001_0203],
            // "Hapto Probe Endpoint", in a start and an end.
            [0xF403_4861, 0x7074_6F20, 0x5072_6F62, 0x6520_456E],
            [0xFC03_6470, 0x6F69_6E74, 0, 0],
            [0xF004_6861, 0x7074_6F31, 0x3233_3435, 0],
            [0xF006_0200, 0, 0, 0],
        ]
    );
}

#[test]
fn each_bit_of_an_endpoint_discovery_asks_for_its_own_notification() {
    let info = probe();
    let first_words = |filter: u32| -> Vec<u32> {
        answered(&info, [0xF000_0101, filter, 0, 0])
            .iter()
            .map(|packet| packet[0])
            .collect()
    };
    assert_eq!(first_words(0x01), [0xF001_0101]);
    assert_eq!(first_words(0x02), [0xF002_0000]);
    assert_eq!(first_words(0x04), [0xF403_4861, 0xFC03_6470]);
    assert_eq!(first_words(0x08), [0xF004_6861]);
    assert_eq!(first_words(0x10), [0xF006_0200]);
    assert!(first_words(0x00).is_empty());
}

#[test]
fn a_function_block_discovery_gets_one_block_or_every_block_and_none_for_a_missing_one() {
    let info = probe().with_block(FunctionBlock::new("Keys", 3, 2, BlockDirection::Output));
    let every = answered(&info, [0xF010_FF03, 0, 0, 0]);
    assert_eq!(
        every,
        [
            // Active, block 0, a hint that matches its direction, groups 1.
            [0xF011_8033, 0x0001_0000, 0, 0],
            // "Probe Block" after the block's number.
            [0xF012_0050, 0x726F_6265, 0x2042_6C6F, 0x636B_0000],
            [0xF011_8122, 0x0302_0000, 0, 0],
            [0xF012_014B, 0x6579_7300, 0, 0],
        ]
    );
    assert_eq!(answered(&info, [0xF010_0101, 0, 0, 0]), [every[2]]);
    assert_eq!(answered(&info, [0xF010_0102, 0, 0, 0]), [every[3]]);
    assert!(answered(&info, [0xF010_0503, 0, 0, 0]).is_empty());
}

#[test]
fn a_block_that_replies_to_midi_ci_says_its_version() {
    let mut block = FunctionBlock::new("Synth", 0, 1, BlockDirection::Input);
    block.midi_ci_version = 2;
    let info = EndpointInfo::new("Synth", "synth", Identity::default()).with_block(block);
    let reply = answered(&info, [0xF010_0001, 0, 0, 0]);
    assert_eq!(reply, [[0xF011_8011, 0x0001_0200, 0, 0]]);
}

#[test]
fn a_stream_configuration_request_gets_midi_2_without_timestamps_whatever_it_asks() {
    let info = probe();
    for request in [0xF005_0100, 0xF005_0200, 0xF005_0203] {
        assert_eq!(
            answered(&info, [request, 0, 0, 0]),
            [[0xF006_0200, 0, 0, 0]],
            "{request:08X}"
        );
    }
}

#[test]
fn notifications_parts_of_messages_and_other_midi_get_no_reply() {
    let info = probe();
    for words in [
        // The notification that Windows MIDI Services echoes to the device.
        [0xF006_0200, 0, 0, 0],
        [0xF001_0101, 0x8100_0200, 0, 0],
        // A discovery that claims to start a message of several packets.
        [0xF400_0101, 0x1F, 0, 0],
        // A note, and a MIDI-CI Discovery's first packet.
        [0x4090_3C00, 0xC800_0000, 0, 0],
        [0x3016_7E7F, 0x0D70_0200, 0, 0],
    ] {
        assert!(answered(&info, words).is_empty(), "{words:08X?}");
    }
    assert!(is_stream(0xF006_0200));
    assert!(!is_stream(0x4090_3C00));
}

#[test]
fn a_name_spans_packets_from_a_start_through_continues_to_an_end() {
    let named = |name: &str| {
        let info = EndpointInfo::new(name, "x", Identity::default());
        answered(&info, [0xF000_0101, 0x04, 0, 0])
    };
    // Fourteen bytes fit one packet.
    assert_eq!(
        named("abcdefghijklmn"),
        [[0xF003_6162, 0x6364_6566, 0x6768_696A, 0x6B6C_6D6E]]
    );
    // The longest name takes seven.
    let forms: Vec<u32> = named(&"a".repeat(98))
        .iter()
        .map(|packet| packet[0] >> 26 & 0b11)
        .collect();
    assert_eq!(forms, [1, 2, 2, 2, 2, 2, 3]);
    // A block with no name still gets a notification.
    let unnamed = EndpointInfo::new("x", "x", Identity::default()).with_block(FunctionBlock::new(
        "",
        0,
        1,
        BlockDirection::Input,
    ));
    assert_eq!(
        answered(&unnamed, [0xF010_0002, 0, 0, 0]),
        [[0xF012_0000, 0, 0, 0]]
    );
}

#[test]
fn the_description_is_checked_against_the_specifications_limits() {
    let fine = probe();
    assert_eq!(fine.check(), Ok(()));
    let with = |change: fn(&mut EndpointInfo)| {
        let mut info = probe();
        change(&mut info);
        info.check()
    };
    assert_eq!(with(|info| info.name.clear()), Err(EndpointError::Name));
    assert_eq!(
        with(|info| info.name = "é".repeat(50)),
        Err(EndpointError::Name),
        "100 bytes"
    );
    assert_eq!(with(|info| info.name = "a".repeat(98)), Ok(()));
    let id = |change: fn(&mut EndpointInfo)| with(change) == Ok(());
    assert!(id(|info| info.product_instance_id = "a-b_C9".to_owned()));
    assert!(!id(|info| info.product_instance_id.clear()));
    assert!(!id(|info| info.product_instance_id = "x".repeat(43)));
    assert!(!id(|info| info.product_instance_id = "caf\u{e9}".to_owned()));
    // Windows MIDI Services refuses a dot and a space, which the
    // specification allows.
    assert_eq!(
        id(|info| info.product_instance_id = "com.example".to_owned()),
        !cfg!(windows)
    );
    assert_eq!(
        id(|info| info.product_instance_id = "my synth".to_owned()),
        !cfg!(windows)
    );
    assert_eq!(
        with(|info| info.identity.family = 0x4000),
        Err(EndpointError::Identity)
    );
    assert_eq!(
        with(|info| info.identity.revision[3] = 0x80),
        Err(EndpointError::Identity)
    );
    assert_eq!(
        with(|info| info.blocks[0].first_group = 15),
        Ok(()),
        "group 16 alone"
    );
    let blocks: [fn(&mut EndpointInfo); 4] = [
        |info| info.blocks[0].groups = 0,
        |info| {
            info.blocks[0].first_group = 8;
            info.blocks[0].groups = 9;
        },
        |info| info.blocks[0].name = "a".repeat(92),
        |info| info.blocks = vec![info.blocks[0].clone(); 33],
    ];
    for change in blocks {
        assert_eq!(with(change), Err(EndpointError::Blocks));
    }
}

#[test]
fn an_endpoints_devices_carry_its_key_and_pair_with_each_other() {
    let device = |direction| {
        Device::new(
            DeviceId::new(direction, "app:my-synth", 0),
            "My Synth".to_owned(),
            direction,
        )
    };
    let (input, output) = (device(Direction::Input), device(Direction::Output));
    assert_eq!(own_key(input.id()), Some("my-synth"));
    assert_eq!(own_key(output.id()), Some("my-synth"));
    let keys = Device::for_tests("Keys", Direction::Input);
    assert_eq!(own_key(keys.id()), None);
    let listed = [keys, input.clone(), output.clone()];
    assert_eq!(input.pair_among(&listed), Some(&output));
    assert_eq!(output.pair_among(&listed), Some(&input));
}
