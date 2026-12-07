//! The values that the crate's unit tests share. They are a plugin with one
//! parameter and its editor's parts, a page of one file, and a `dialog`
//! command that runs code while the command is in a call.

use std::cell::RefCell;

use hapto_host::layout::Stereo;
use hapto_host::{
    AuCodes, Block, Category, EditorParts, Parts, Plugin, PluginInfo, ProcessSetup, Processor,
    Status,
};
use hapto_params::{Declarer, Kind, ParamDecl, ParamId, Params};

use crate::Asset;

/// A plugin's info, for the page's editor.
const INFO: PluginInfo = PluginInfo {
    name: "Panel",
    vendor: "Example",
    url: "",
    email: "",
    description: "",
    version: "0.1.0",
    id: "dev.example.panel",
    vst3_class_id: [0; 16],
    au_codes: AuCodes {
        subtype: *b"panl",
        manufacturer: *b"Exmp",
    },
    category: Category::Effect,
    features: &[],
    layouts: &[],
    midi_input: false,
    midi_output: false,
};

/// A page of one file.
pub(crate) const PAGE: &[Asset] = &[Asset {
    path: "index.html",
    bytes: b"<!doctype html>",
}];

/// The page's first message, which asks for a snapshot.
pub(crate) const READY: &str = r#"{"type":"ready","protocol":3}"#;

/// The page's call of the `dialog` command.
pub(crate) const DIALOG: &str = r#"{"type":"invoke","call":1,"command":"dialog","args":null}"#;

/// A plugin with one parameter, `bypass`, whose editor is a page.
pub(crate) struct Panel;

/// The panel's one parameter.
#[derive(Clone)]
pub(crate) struct Bypass;

impl Params for Bypass {
    fn declare(p: &mut Declarer) -> Self {
        p.extend([ParamDecl::new("bypass", "Bypass", Kind::Bool, 0.0)]);
        Bypass
    }
}

/// The panel's processor, which passes its audio through.
pub(crate) struct Through;

impl Processor for Through {
    type Layout = Stereo;

    fn process(&mut self, _block: Block<'_, Stereo>) -> Status {
        Status::Continue
    }
}

impl Plugin for Panel {
    const INFO: PluginInfo = INFO;
    type Params = Bypass;
    type Processor = Through;

    fn new(_params: Bypass, _parts: Parts) -> Self {
        Panel
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }
}

/// Returns a panel's parts, its editor's parts, which a page is made from,
/// and the id of its parameter.
pub(crate) fn panel() -> (Parts, EditorParts, ParamId) {
    let (_, parts) = Parts::for_plugin::<Panel>().expect("valid declarations");
    let editor_parts = EditorParts::of(&parts);
    let bypass = parts.set().id("bypass").expect("declared");
    (parts, editor_parts, bypass)
}

thread_local! {
    /// What arrives while the page's `dialog` command runs, as a file
    /// dialog's message loop would deliver it.
    static DURING_DIALOG: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Makes the page's `dialog` command run `during`, on this thread.
pub(crate) fn during_dialog(during: impl Fn() + 'static) {
    DURING_DIALOG.with(|slot| *slot.borrow_mut() = Some(Box::new(during)));
}

/// The page's `dialog` command, which runs what [`during_dialog`] gave.
pub(crate) fn dialog(_: ()) -> Result<(), String> {
    DURING_DIALOG.with(|during| {
        if let Some(during) = &*during.borrow() {
            during();
        }
    });
    Ok(())
}
