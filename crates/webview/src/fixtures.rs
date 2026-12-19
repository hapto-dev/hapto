//! The crate's unit tests share a plugin, its editor's parts and a page of
//! one file. The plugin has one parameter, two values, a `dialog` command, a
//! `meter` command that keeps a channel, and a plain and an async command
//! that each send and return a [`Reading`]. Other plugins have its parameter
//! and no values, one of them with learn on and one with remaps.

use std::cell::RefCell;

use hapto_host::ipc::Channel;
use hapto_host::layout::Stereo;
use hapto_host::standalone::Standalone;
use hapto_host::{
    AuCodes, Block, Category, Commands, Editor, EditorParts, Parts, Plugin, PluginInfo,
    ProcessSetup, Processor, Status, ValueFields, Values,
};
use hapto_learn::Remap;
use hapto_params::{Declarer, Kind, LiveValue, ParamDecl, ParamId, Params, Value};
use serde::Serialize;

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
    midi_groups: 1,
    note_controllers: &[],
    registered_controllers: &[],
};

/// A page of one file.
pub(crate) const PAGE: &[Asset] = &[Asset {
    path: "index.html",
    bytes: b"<!doctype html>",
}];

/// The page's first message, which asks for a snapshot.
pub(crate) const READY: &str = r#"{"type":"ready","protocol":9}"#;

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

/// The panel's values, which a test makes for a page to bind.
#[derive(ValueFields)]
pub(crate) struct PanelValues {
    name: Value<String>,
    level: LiveValue<f32>,
}

impl PanelValues {
    /// Returns the values of the panel whose parts are `parts`.
    pub(crate) fn new(parts: &Parts) -> Self {
        PanelValues {
            name: Value::new(String::new(), parts.set()),
            level: LiveValue::new(0.0, parts.set()),
        }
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

thread_local! {
    /// The editor's parts that the engine of the last panel made, which a
    /// page that its tick answers is made from.
    static ENGINE_PARTS: RefCell<Option<EditorParts>> = const { RefCell::new(None) };
    /// What the `dialog` command runs, as a dialog's message loop would
    /// deliver it.
    static DURING_DIALOG: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    /// The channel that the `meter` command kept, which a test sends through.
    static METER: RefCell<Option<Channel<f32>>> = const { RefCell::new(None) };
}

/// Returns the channel that the `meter` command kept.
pub(crate) fn meter() -> Option<Channel<f32>> {
    METER.with(|meter| meter.borrow().clone())
}

/// What the `level` and `level_later` commands send and return. A
/// `serde_json::Value` would widen its `f32`, round its count to the nearest
/// `f64` and sort its fields, which aren't in alphabetical order.
#[derive(Clone, Copy, Serialize, ts_rs::TS)]
pub(crate) struct Reading {
    /// A level whose `f32` a `serde_json::Value` would widen to
    /// `-23.399999618530273`.
    pub(crate) level: f32,
    /// A count past 64 bits.
    pub(crate) count: u128,
}

/// The reading that the `level` commands send and return.
pub(crate) const READING: Reading = Reading {
    level: -23.4,
    count: 18_446_744_073_709_551_616,
};

/// [`READING`] as the JSON text that serde writes for it.
pub(crate) const READING_TEXT: &str = r#"{"level":-23.4,"count":18446744073709551616}"#;

#[hapto_host::commands]
impl Panel {
    /// Runs what [`during_dialog`] gave, as a command that shows a dialog
    /// does.
    fn dialog(&mut self) {
        DURING_DIALOG.with(|during| {
            if let Some(during) = &*during.borrow() {
                during();
            }
        });
    }

    /// Sends the first level through `levels`, and keeps it for the rest, as
    /// a meter does.
    fn meter(&mut self, levels: Channel<f32>) -> Result<(), String> {
        levels.send(0.25)?;
        METER.with(|meter| *meter.borrow_mut() = Some(levels));
        Ok(())
    }

    /// Sends [`READING`] through `levels`, and returns it.
    fn level(&mut self, levels: Channel<Reading>) -> Result<Reading, String> {
        levels.send(READING)?;
        Ok(READING)
    }

    /// Sends [`READING`] through `levels`, and returns it, from the runtime.
    async fn level_later(levels: Channel<Reading>) -> Result<Reading, String> {
        levels.send(READING)?;
        Ok(READING)
    }
}

impl Plugin for Panel {
    const INFO: PluginInfo = INFO;
    const COMMANDS: Commands<Self> = Commands::methods();
    const VALUES: Values = Values::fields::<PanelValues>();
    type Params = Bypass;
    type Processor = Through;

    fn new(_params: Bypass, _parts: Parts) -> Self {
        Panel
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }

    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        ENGINE_PARTS.with(|kept| *kept.borrow_mut() = Some(parts.clone()));
        None
    }
}

/// A plugin with the panel's parameter and no values or commands.
pub(crate) struct Plain;

impl Plugin for Plain {
    const INFO: PluginInfo = INFO;
    type Params = Bypass;
    type Processor = Through;

    fn new(_params: Bypass, _parts: Parts) -> Self {
        Plain
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }
}

/// The listener's parameters: the panel's bypass, and a mode that learn
/// can't drive.
#[derive(Clone)]
pub(crate) struct Listening;

impl Params for Listening {
    fn declare(p: &mut Declarer) -> Self {
        p.extend([
            ParamDecl::new("bypass", "Bypass", Kind::Bool, 0.0),
            ParamDecl::new("mode", "Mode", Kind::Bool, 0.0).with_learnable(false),
        ]);
        Listening
    }
}

/// A plugin that takes MIDI, so learn can be on.
pub(crate) struct Listener;

impl Plugin for Listener {
    const INFO: PluginInfo = PluginInfo {
        midi_input: true,
        ..INFO
    };
    type Params = Listening;
    type Processor = Through;

    fn new(_params: Listening, _parts: Parts) -> Self {
        Listener
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }
}

/// Returns a listener's parts with learn on, its editor's parts, made
/// before learn was turned on as an exporter makes them, and the id of its
/// bypass.
pub(crate) fn listener() -> (Parts, EditorParts, ParamId) {
    let (_, mut parts) = Parts::for_plugin::<Listener>().expect("valid declarations");
    let editor_parts = EditorParts::of(&parts);
    parts.midi_learn(hapto_learn::Config::default());
    let bypass = parts.set().id("bypass").expect("declared");
    (parts, editor_parts, bypass)
}

/// The sustain pedal of a [`Piano`].
pub(crate) const SUSTAIN: Remap = Remap::new("sustain", 64);
/// The soft pedal of a [`Piano`].
pub(crate) const SOFT: Remap = Remap::new("soft", 67);

/// A plugin that takes MIDI and has two pedals as its remaps.
pub(crate) struct Piano;

impl Plugin for Piano {
    const INFO: PluginInfo = Listener::INFO;
    const REMAPS: &'static [Remap] = &[SUSTAIN, SOFT];
    type Params = Bypass;
    type Processor = Through;

    fn new(_params: Bypass, _parts: Parts) -> Self {
        Piano
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }
}

/// Returns a piano's parts with learn off, its editor's parts and the id of
/// its bypass.
pub(crate) fn piano() -> (Parts, EditorParts, ParamId) {
    let (_, parts) = Parts::for_plugin::<Piano>().expect("valid declarations");
    let editor_parts = EditorParts::of(&parts);
    let bypass = parts.set().id("bypass").expect("declared");
    (parts, editor_parts, bypass)
}

/// Returns the editor's parts of a [`Plain`], which a page is made from.
pub(crate) fn plain() -> EditorParts {
    let (_, parts) = Parts::for_plugin::<Plain>().expect("valid declarations");
    EditorParts::of(&parts)
}

/// Returns a panel's parts, its editor's parts, which a page is made from,
/// and the id of its parameter.
pub(crate) fn panel() -> (Parts, EditorParts, ParamId) {
    let (_, parts) = Parts::for_plugin::<Panel>().expect("valid declarations");
    let editor_parts = EditorParts::of(&parts);
    let bypass = parts.set().id("bypass").expect("declared");
    (parts, editor_parts, bypass)
}

/// Returns a panel as an app, whose tick runs the `dialog` command, and the
/// editor's parts that its engine made.
pub(crate) fn engine_panel() -> (Standalone<Panel>, EditorParts) {
    let app = Standalone::<Panel>::new();
    let none = app.editor();
    assert!(
        none.is_none(),
        "the panel's editor keeps its parts and shows nothing"
    );
    let parts = ENGINE_PARTS
        .with(|kept| kept.borrow().clone())
        .expect("the engine's parts");
    (app, parts)
}

/// Makes the panel's `dialog` command run `during`, on this thread.
pub(crate) fn during_dialog(during: impl Fn() + 'static) {
    DURING_DIALOG.with(|slot| *slot.borrow_mut() = Some(Box::new(during)));
}
