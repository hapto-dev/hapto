//! The file that `/proc/self/maps` names for an address.

use super::mapped_file;

/// A process's mappings as the kernel lists them: a program, memory that
/// maps no file, a module whose path holds spaces and brackets, and a
/// module whose file was replaced after it was loaded.
const MAPS: &[u8] = b"\
55d0c8a00000-55d0c8a28000 r--p 00000000 08:20 1234                       /usr/bin/host
55d0c8a28000-55d0c8b10000 r-xp 00028000 08:20 1234                       /usr/bin/host
55d0ca4f1000-55d0ca512000 rw-p 00000000 00:00 0                          [heap]
7f1c2c000000-7f1c2c021000 rw-p 00000000 00:00 0 
7f1c30400000-7f1c30a00000 r-xp 00012000 08:20 5678                       /home/a b/Gain (x64).vst3/Contents/x86_64-linux/Gain.so
7f1c31000000-7f1c31600000 r-xp 00012000 08:20 9012                       /opt/Old.vst3/Contents/x86_64-linux/Old.so (deleted)
7ffc1b3f2000-7ffc1b3f4000 r-xp 00000000 00:00 0                          [vdso]
";

fn file_at(address: usize) -> Option<&'static str> {
    mapped_file(MAPS, address).map(|path| str::from_utf8(path).expect("the paths are UTF-8"))
}

#[test]
fn an_address_in_a_mapping_has_the_whole_path_of_its_file() {
    assert_eq!(file_at(0x55d0_c8a2_8000), Some("/usr/bin/host"));
    assert_eq!(
        file_at(0x7f1c_3040_0000),
        Some("/home/a b/Gain (x64).vst3/Contents/x86_64-linux/Gain.so")
    );
    assert_eq!(
        file_at(0x7f1c_309f_ffff),
        Some("/home/a b/Gain (x64).vst3/Contents/x86_64-linux/Gain.so")
    );
}

#[test]
fn a_mapping_ends_before_its_end_address() {
    assert_eq!(file_at(0x7f1c_30a0_0000), None);
    assert_eq!(file_at(0x55d0_c8b1_0000), None);
}

#[test]
fn a_file_replaced_since_it_was_mapped_keeps_the_path_it_was_loaded_from() {
    assert_eq!(
        file_at(0x7f1c_3100_0000),
        Some("/opt/Old.vst3/Contents/x86_64-linux/Old.so")
    );
}

#[test]
fn memory_that_maps_no_file_has_no_path() {
    assert_eq!(file_at(0x55d0_ca4f_1000), None);
    assert_eq!(file_at(0x7f1c_2c00_0000), None);
    assert_eq!(file_at(0x7ffc_1b3f_2000), None);
    assert_eq!(file_at(0x1000), None);
}
