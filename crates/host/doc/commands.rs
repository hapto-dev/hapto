# use hapto_host::layout::Stereo;
# use hapto_host::{AuCodes, Block, Category, Parts, PluginInfo, ProcessSetup, Processor, Status};
#
# /// The example's processor, which passes its audio through.
# struct Through;
#
# impl Processor for Through {
#     type Layout = Stereo;
#
#     fn process(&mut self, _: Block<'_, Stereo>) -> Status {
#         Status::Continue
#     }
# }
#
# /// The items of the example's `impl Plugin` that it doesn't show: all but its
# /// `COMMANDS`, `VALUES` and `REMAPS`, and its `new` too for a plugin that
# /// `$new` makes.
# macro_rules! rest_of_plugin {
#     () => {
#         const INFO: PluginInfo = PluginInfo {
#             name: "Panel",
#             vendor: "Example",
#             url: "",
#             email: "",
#             description: "",
#             version: "1.0.0",
#             id: "dev.example.panel",
#             vst3_class_id: [0; 16],
#             au_codes: AuCodes {
#                 subtype: *b"panl",
#                 manufacturer: *b"Exmp",
#             },
#             category: Category::Effect,
#             features: &[],
#             layouts: &[],
#             midi_input: false,
#             midi_output: false,
#             midi_groups: 1,
#             note_controllers: &[],
#             registered_controllers: &[],
#         };
#         type Params = ();
#         type Processor = Through;
#
#         fn activate(&mut self, _: &ProcessSetup) -> Through {
#             Through
#         }
#     };
#     ($new:expr) => {
#         rest_of_plugin!();
#
#         fn new(_: (), _: Parts) -> Self {
#             $new
#         }
#     };
# }
