//! `Choice<Key>` through the VST3 and C exporters' test hosts: a menu of the
//! 128 keys, each shown by its name and read back from it.

#![cfg(all(feature = "vst3", feature = "cabi", feature = "test-host"))]

use hapto_host::layout::Stereo;
use hapto_host::midi::Key;
use hapto_host::{
    AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status, cabi,
    vst3,
};
use hapto_params::{Choice, ChoiceDecl, Declarer, Params, host_id};

struct Root {
    root: Choice<Key>,
}

impl Params for Root {
    fn declare(p: &mut Declarer) -> Self {
        Root {
            root: p.add(ChoiceDecl::new("root", "Root key", Key::C4)),
        }
    }
}

struct Through;

impl Processor for Through {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

struct Sampler;

impl Plugin for Sampler {
    const INFO: PluginInfo = PluginInfo {
        name: "Sampler",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "1.0.0",
        id: "dev.hapto.tests.key-menu",
        vst3_class_id: [6; 16],
        au_codes: AuCodes {
            subtype: *b"keym",
            manufacturer: *b"Hapt",
        },
        category: Category::Effect,
        features: &[],
        layouts: &[],
        midi_input: false,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    };
    type Params = Root;
    type Processor = Through;

    fn new(params: Root, _parts: Parts) -> Self {
        assert_eq!(params.root.get(), Key::C4);
        Sampler
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }
}

/// Each key's name and its position from 0 to 1.
fn keys() -> impl Iterator<Item = (String, f64)> {
    (0..128_u8).map(|key| (Key::from_wire(key).to_string(), f64::from(key) / 127.0))
}

#[test]
fn a_vst3_host_lists_the_128_keys_and_reads_each_name_back() {
    const ROOT: u32 = host_id("root");
    let host = vst3::TestHost::<Sampler>::new();
    let root = host.parameter(0).expect("listed");
    assert_eq!((root.id, root.step_count, root.is_list), (ROOT, 127, true));
    for (name, position) in keys() {
        assert_eq!(host.text(ROOT, position).as_deref(), Some(name.as_str()));
        assert_eq!(host.parse(ROOT, &name), Some(position), "{name}");
    }
}

#[test]
fn the_c_interface_gives_128_steps_and_reads_each_name_back() {
    let host = cabi::TestHost::<Sampler>::new();
    let root = host.parameter(0).expect("listed");
    assert_eq!((root.kind, root.steps), (cabi::KIND_CHOICE, 128));
    for (name, position) in keys() {
        assert_eq!(host.text(0, position, 64).0, name);
        assert_eq!(host.parse(0, &name), Some(position), "{name}");
    }
}
