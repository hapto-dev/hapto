//! The example scope's audio thread never allocates, as its processor writes
//! its trace of 32 KiB in place through the VST3 exporter.

hapto_testkit::install_alloc_gate!();

use hapto_example_scope::Scope;
use hapto_host::vst3::TestHost;
use hapto_testkit::alloc::assert_no_allocations;

#[test]
fn a_block_through_the_vst3_exporter_allocates_nothing() {
    let mut host = TestHost::<Scope>::new();
    assert_eq!(host.setup(48_000.0, 256), Ok(()));
    assert_eq!(host.activate(), Ok(()));
    assert_eq!(host.start(), Ok(()));
    let (mut left, mut right) = (vec![0.25_f32; 256], vec![-0.5_f32; 256]);
    for _ in 0..64 {
        assert_no_allocations("a block through VST3, which writes the trace", || {
            assert_eq!(
                host.process_in_place(&mut [&mut left, &mut right], 256, &[]),
                Ok(())
            );
        });
        host.tick();
    }
}
