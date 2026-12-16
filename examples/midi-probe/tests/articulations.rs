//! Tests of the orchestral articulations that the MIDI probe plays, which
//! its one parameter picks, and which a VST3 host reads on channel 1 alone,
//! where the probe offers the Orchestral Articulation Profile.

use hapto_example_midi_probe::MidiProbe;
use hapto_host::cabi;

#[cfg(feature = "vst3")]
#[test]
fn each_switch_of_the_probe_s_set_is_told_to_a_vst3_host() {
    use hapto_host::vst3::{HostCall, RESTART_ARTICULATIONS, TestHost};

    let host = TestHost::<MidiProbe>::new();
    host.tick();
    assert_eq!(host.calls(), []);
    let set = host.parameter(0).expect("the probe's one parameter").id;
    for normalized in [1.0, 0.0] {
        assert_eq!(host.set_normalized(set, normalized), Ok(()));
        host.tick();
        assert_eq!(
            host.calls(),
            [HostCall::Restart(RESTART_ARTICULATIONS)],
            "set to {normalized}"
        );
    }
}

#[cfg(feature = "vst3")]
#[test]
fn a_vst3_host_reads_the_probe_s_articulations_on_channel_1_alone() {
    use hapto_host::vst3::TestHost;

    let host = TestHost::<MidiProbe>::new();
    let table = host.articulation_table(0, 0).expect("channel 1's table");
    // Sustains in two variations (classification 0x10, subclass 0x0) and a
    // spiccato (0x11, 0x5).
    assert_eq!((table[0][0x0], table[1][0x5]), (2, 1), "{table:?}");
    assert_eq!(host.articulation_table(0, 1), Some([[0; 16]; 17]));
    // The note-on attribute types of the core sounds and of the staccatos
    // and shorts follow VST3's six and the modulation, on channel 1 alone.
    let attributes = |channel: i16| -> Vec<u32> {
        host.note_expression_types(0, channel)
            .into_iter()
            .filter(|kind| (203_000..204_000).contains(kind))
            .collect()
    };
    assert_eq!(attributes(0), [203_016, 203_017]);
    assert!(attributes(1).is_empty());
}

#[test]
fn a_switch_of_the_probe_s_set_tells_a_c_interface_host_nothing() {
    let host = cabi::TestHost::<MidiProbe>::new();
    host.idle();
    host.set(0, 1.0);
    host.idle();
    assert_eq!(host.calls(), []);
}
