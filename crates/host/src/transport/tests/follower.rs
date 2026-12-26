//! The plugin that the exporters' tests play to see what each host's song
//! arrives as.

use std::cell::RefCell;

use crate::Transport;
use crate::layout::Stereo;
use crate::{AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};

thread_local! {
    static HEARD: RefCell<Vec<Transport>> = const { RefCell::new(Vec::new()) };
}

/// Returns the song of each block that [`Follower`]s played on this thread
/// since the last call.
pub(crate) fn heard() -> Vec<Transport> {
    HEARD.take()
}

/// An effect that records the host's song at each block.
pub(crate) struct Follower;

impl Plugin for Follower {
    const INFO: PluginInfo = PluginInfo {
        name: "Follower",
        vendor: "Hapto",
        url: "",
        email: "",
        description: "",
        version: "1.0.0",
        id: "dev.hapto.test.follower",
        vst3_class_id: [0; 16],
        au_codes: AuCodes {
            subtype: *b"folw",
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
    type Params = ();
    type Processor = Follower;

    fn new((): (), _parts: Parts) -> Self {
        Follower
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Follower {
        Follower
    }
}

impl Processor for Follower {
    type Layout = Stereo;

    fn process(&mut self, block: Block<'_, Stereo>) -> Status {
        HEARD.with_borrow_mut(|heard| heard.push(block.transport));
        Status::Continue
    }
}
