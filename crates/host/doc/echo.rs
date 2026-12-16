# use hapto_host::layout::Stereo;
# use hapto_host::{AuCodes, Block, Category, Parts, Plugin, PluginInfo, ProcessSetup, Processor, Status};
#
# /// Sends each block's MIDI back out as it came, and leaves the audio alone.
# struct Thru;
#
# impl Processor for Thru {
#     type Layout = Stereo;
#
#     fn process(&mut self, block: Block<'_, Stereo>) -> Status {
#         let mut midi_out = block.midi_out;
#         midi_out.thru(block.midi);
#         Status::Continue
#     }
# }
#
# /// An effect that takes MIDI and sends it back out.
# struct Echo;
#
# impl Plugin for Echo {
#     const INFO: PluginInfo = PluginInfo {
#         name: "Echo",
#         vendor: "Example",
#         url: "",
#         email: "",
#         description: "",
#         version: "0.1.0",
#         id: "dev.example.echo",
#         vst3_class_id: [0; 16],
#         au_codes: AuCodes { subtype: *b"echo", manufacturer: *b"Exmp" },
#         category: Category::Effect,
#         features: &[],
#         layouts: &[],
#         midi_input: true,
#         midi_output: true,
#         midi_groups: 1,
#         note_controllers: &[],
#         registered_controllers: &[],
#     };
#     type Params = ();
#     type Processor = Thru;
#
#     fn new(_: (), _: Parts) -> Self {
#         Echo
#     }
#
#     fn activate(&mut self, _setup: &ProcessSetup) -> Thru {
#         Thru
#     }
# }
