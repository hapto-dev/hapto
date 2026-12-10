//! Tests of the orchestral articulations that the MIDI probe offers, which
//! its one parameter picks.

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

#[test]
fn a_switch_of_the_probe_s_set_tells_a_c_interface_host_nothing() {
    let host = cabi::TestHost::<MidiProbe>::new();
    host.idle();
    host.set(0, 1.0);
    host.idle();
    assert_eq!(host.calls(), []);
}
