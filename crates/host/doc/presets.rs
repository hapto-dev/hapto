# use hapto_host::layout::StereoOut;
# use hapto_host::{
#     AuCodes, Block, Category, Parts, Plugin, PluginInfo, Preset, Presets, ProcessSetup, Processor,
#     Status,
# };
# use hapto_params::{Declarer, Float, FloatDecl, Params};
#
# /// The synth's one parameter, its filter's cutoff.
# struct SynthParams {
#     cutoff: Float,
# }
#
# impl Params for SynthParams {
#     fn declare(p: &mut Declarer) -> Self {
#         SynthParams {
#             cutoff: p.add(FloatDecl::new("cutoff", "Cutoff", 20.0..=20_000.0, 1_000.0)),
#         }
#     }
# }
#
# /// A processor that plays nothing.
# struct Silent;
#
# impl Processor for Silent {
#     type Layout = StereoOut;
#
#     fn process(&mut self, _: Block<'_, StereoOut>) -> Status {
#         Status::Sleep
#     }
# }
#
# /// A synth with two factory presets.
# struct Synth {
#     params: SynthParams,
# }
#
# impl Plugin for Synth {
#     const INFO: PluginInfo = PluginInfo {
#         name: "Synth",
#         vendor: "Example",
#         url: "",
#         email: "",
#         description: "",
#         version: "0.1.0",
#         id: "dev.example.preset-synth",
#         vst3_class_id: [0; 16],
#         au_codes: AuCodes { subtype: *b"psyn", manufacturer: *b"Exmp" },
#         category: Category::Instrument,
#         features: &[],
#         layouts: &[],
#         midi_input: true,
#         midi_output: false,
#         midi_groups: 1,
#         note_controllers: &[],
#         registered_controllers: &[],
#     };
#     const PRESETS: Presets = Presets::new(&[
#         Preset::new("Init", r#"{"haptoStateVersion":1,"parameters":{"cutoff":1000.0}}"#),
#         Preset::new("Bright", r#"{"haptoStateVersion":1,"parameters":{"cutoff":8000.0}}"#),
#     ]);
#     type Params = SynthParams;
#     type Processor = Silent;
#
#     fn new(params: SynthParams, _: Parts) -> Self {
#         Synth { params }
#     }
#
#     fn activate(&mut self, _: &ProcessSetup) -> Silent {
#         Silent
#     }
# }
