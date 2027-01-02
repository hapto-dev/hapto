# Architecture

Hapto is a Rust framework for audio plugins. A plugin declares each parameter
once, and gets automation, undo, MIDI learn, saved state and a typed React page
from that one declaration. Hosts see the plugin through an
[exporter](docs/glossary.md#exporter). VST3 and Audio Units version 2 (on
macOS) are native, and AUv3, AAX and hosting go through an experimental, generic
JUCE adapter that a C interface drives. A UI is one React page in a WebView,
talking to Rust through a transport the page does not choose.

Three [tiers](docs/glossary.md#tier), dependencies pointing down only. The core
is `params`, `undo`, `session`, `learn`, `ump`, `ci`, `midi` and `audio`. The
projections are `bridge` (the page) and `host` (plugin formats). Shells (a
plugin crate, the JUCE adapter) sit on top and may depend on both. Each rule
below links the entry of [the decision record](docs/decisions.md) that says why
it exists, where the record has one, and
[docs/decision-index.md](docs/decision-index.md) leads from each decision to
its code. A word Hapto coins links to [the glossary](docs/glossary.md) where it
first appears. To write a plugin before reading how Hapto works inside, start
with [docs/first-plugin.md](docs/first-plugin.md).

## Codemap

- `crates/params`: parameter declarations, [typed
  parameters](docs/glossary.md#typed-parameter), the value
  [store](docs/glossary.md#store), write [origins](docs/glossary.md#origin),
  [gestures](docs/glossary.md#gesture), change counters, and the declarer that
  makes [parameters at run time](docs/glossary.md#parameter-made-at-run-time),
  in no set. Plain values and lists are here too (`value.rs`, `list.rs`), and
  the [live values](docs/glossary.md#live-value) that the audio thread writes
  for a page (`live.rs`), each kept on the heap (`live/heap.rs`). `meta.rs`
  writes a parameter's text and reads typed text, through the declaration's
  format and parse where it has them, and `text.rs` has common pairs.
- `crates/macros`: `#[derive(Params)]` and `#[derive(Choices)]`, which
  `params` re-exports under its `derive` feature, `#[commands]`, which `host`
  re-exports and which makes an impl block's methods a plugin's commands
  (`commands.rs`), `#[derive(ValueFields)]`, which `host` re-exports and which
  makes the `Value<T>` and `LiveValue<T>` fields of a struct the values of a
  plugin's page (`values.rs`), and
  `manifest_info!`, which
  `host` re-exports under its `manifest` feature and which reads a plugin's
  identity from its manifest: a proc-macro crate below the core, on `syn`, and
  for the manifest on `toml`'s parser.
- `crates/build`: `hapto-build`, for a plugin's build script. `embed_page()`
  lists every file of the crate's built page for `hapto_webview::include_page!`
  and tells Cargo to watch them, whatever the page names them. It depends on no
  Hapto crate.
- `crates/undo`: undo history over parameters, plain values and lists.
- `crates/session`: saved state: who contributes to it,
  [restore](docs/glossary.md#restore), late
  [participants](docs/glossary.md#participant).
- `crates/learn`: MIDI learn and the audio thread's dispatch table. Its
  capture and dispatch words are packed by `field.rs`, the controllers a plugin
  reserves are in `reservation.rs`, those that the user may replace with others
  are in `remap.rs`, those that it shares with the plugin are in `shared.rs`,
  and the section it saves is `mappings/session.rs`.
- `crates/ump`: Universal MIDI Packets, the event list MIDI travels in, and
  MIDI 2.0's channel voice messages, which everything above the exporters
  reads (`voice.rs`). An exporter translates MIDI 1.0's (`midi1.rs`) up on the
  way in (`upgrade.rs`) and down on the way out (`downgrade.rs`), and
  `scale.rs` moves values between the two protocols' widths. A device's MIDI
  1.0 byte stream becomes packets, and packets bytes, in `bytes.rs`.
- `crates/ci`: MIDI-CI's messages, `Message` and its `Body` (`message.rs`),
  every one that MIDI-CI v1.2 defines, read from a SysEx's bytes (`read.rs`)
  and written back (`write.rs`), with the header's types beside them
  (`muid.rs`, `address.rs`). The rules of MIDI-CI that a message's bytes
  don't enforce, such as the address each message allows, are in `rules.rs`.
  Process Inquiry's report kinds and the request that a device sends a
  report for are in `process.rs`. The responder replies for a `Device`
  (`responder.rs`, with the device's types in `responder/device.rs`, Profile
  Configuration in `responder/profiles.rs` and Process Inquiry in
  `responder/process.rs`), the initiator finds devices and sends them
  messages (`initiator.rs`), and the conformance suite checks a device
  through a `Port` (`conformance.rs`, with its checks in `conformance/`), all
  behind the `alloc` feature. Each published profile's ID and the formats of
  its details replies and its Profile Specific Data have a module in
  `profiles/`, beside the reply to details target 0x00 that every profile
  shares (`profiles.rs`). The crate builds without `std` and reads without
  allocating, and without the `pe` feature it depends on nothing. Property
  Exchange's chunks, Mcoded7 and status codes are in `property.rs` and
  `property/`, and behind the `pe` feature so are its header, its encodings
  and the joining of a message's chunks. The responder's part is in
  `responder/property.rs` and `responder/property/`, with the programs that a
  device lists for ProgramList in `responder/property/programs.rs`, the
  controllers for the controller lists in `responder/property/controllers.rs`
  and their data in `responder/property/controller_lists.rs`, and the
  subscriptions, each to one list, in `responder/property/subscriptions.rs`.
  The initiator's part is in `initiator/property.rs` and
  `initiator/property/`, and the suite's in `conformance/property.rs` and
  `conformance/property/`. The feature adds `serde_json` and `miniz_oxide`, and
  needs an allocator but not `std`.
- `crates/midi`: MIDI in musicians' terms: the values a message carries,
  each its own type (`values.rs`), the messages (`message.rs`), the decoder
  that reads packets into them (`decoder.rs`), a block's MIDI in and out,
  `Midi` and `MidiOut` (`midi.rs`), the encoder that writes a message back as
  packets (`encode.rs`), the controllers, typed (`controller.rs`), the
  orchestral articulations that a receiver plays (`articulation.rs`), and a
  block's audio cut at each message, its [spans](docs/glossary.md#span)
  (`spans.rs`), and an instrument's notes and voices (`voices/`): the tracker
  that follows its notes (`tracker.rs`), what a channel's controllers do to
  them (`tracker/channel.rs`), what a note plays at (`expression.rs`,
  `tuning.rs`) from what its channel and its key keep (`state.rs`), MPE's
  zones (`mpe.rs`), `Poly` and the `Voice` trait (`poly.rs`, `mod.rs`), and
  the audio a voice renders into (`audio.rs`).
- `crates/audio`: a block's audio as a processor sees it: the layouts, the
  channels a main bus has as a type (`layout.rs`); `Audio`, the channels a
  block lends, walked by frame or by channel (`audio.rs`, `frame.rs`); and
  `AudioBuf`, audio of its own for tests (`buf.rs`); the `Status` a block
  answers (`status.rs`); `db_to_gain`, the gain factor for a value in
  decibels (`gain.rs`); and a `Smoother`, which moves a value to its target
  over a time (`smoother.rs`). `host` re-exports them.
- `crates/host`: the `Plugin` trait, a block, which makes its spans
  (`audio.rs`, `spans.rs`), the
  [parts](docs/glossary.md#parts) Hapto
  builds for each instance (`parts.rs`, with the parameters a plugin makes at
  run time in `parts/run_time.rs`), the saved block (`SavedState`), which
  keeps those parameters by [path](docs/glossary.md#path)
  (`state/run_time.rs`), and
  the exporters behind features: `vst3`, `au` (Audio Units version 2, on
  macOS, in `au/`), and `cabi` (the C interface and generated
  `include/hapto.h`). The exporters are thin shells over one core,
  `engine`, which holds the plugin's life and builds with no feature. CLAP is
  planned, not built. A plugin's editor is an `Editor` (`editor.rs`), which
  knows no toolkit, made from the `EditorParts` that the engine keeps for the
  instance. The commands that a plugin's page calls are its methods
  (`commands.rs`), whose calls wait in the editor's parts for the engine's tick,
  which runs them (`commands/calls.rs`). An async command's future runs on the
  tokio runtime that `async_runtime.rs` starts, and reaches the plugin through a
  `PluginHandle` (`handle.rs`), whose closures the tick runs after the page's
  calls. Those closures, its result and its channels' messages
  (`commands/channel.rs`, exported from `ipc.rs`) return to the main thread
  through the instance's mailbox (`mailbox.rs`), which its release closes. A
  plugin hands its processor a value while that plays, such as a sample that a
  worker loaded, through a [handoff](docs/glossary.md#handoff) (`handoff.rs`).
  A plugin finds the files that ship with it through `resources_folder`, which
  `bundle.rs` derives from its module's path, which `module_file` gets from
  `engine/module.rs`.
  The MIDI that a plugin sends to its own processor goes through a
  `MidiSender` (`midi_sender.rs`), and waits for the next block. For a plugin
  that names a MIDI-CI identity and takes MIDI, `engine/midi_ci.rs` holds the
  queues between the threads, which carry MIDI-CI's SysEx to the main thread
  and the replies, the profiles' changes and the MIDI Message Reports to
  write back to the audio thread, and the main thread's part, which runs the
  responder at each tick. The responder's device there
  (`engine/midi_ci/device.rs`) passes on the plugin's profiles, its programs
  (`Plugin::programs`), to which it passes the current factory preset's
  place, which the saved block's marks name, and its controllers, from the
  list of what it declares (`controllers.rs`), with each that a profile
  claims limited to where the profile is on (`controllers/claims.rs`, which
  the VST3 exporter's lists read too), which `Plugin::controllers`
  changes. The
  engine's `engine/presets.rs` keeps the last Program Change on the audio
  thread and has `Plugin::select_program` select it at the next tick, and
  `engine/tied.rs` moves the parameter of each registered controller that
  the plugin ties to one, in the block that it arrives in. Replies
  that don't fit a block's room wait on the main thread, and each message
  goes to its destination's port
  (`engine/midi_ci/outbox.rs`). `engine/midi_ci/take.rs` takes MIDI-CI out
  of a block. `engine/midi_ci/told.rs` keeps the offers as the processor
  was told of them and passes a block's Set Profile On and Off at their
  frames, and `engine/midi_ci/changes.rs` holds what each tick sends it.
  `engine/midi_ci/report.rs` writes a report in a block: the
  processor's state from `Processor::report` (`MidiReport`, `report.rs`,
  which keeps what the request covers and says where each message goes), put
  in MIDI-CI's order between the report's beginning and end.
  The values that its page shows are the fields of a struct that the plugin
  names (`values.rs`), and `typescript.rs` writes the page's bindings, the
  types of the commands and values, the remaps' keys and the hooks bound to
  them. A plugin's factory presets and the user's own are in `presets.rs`:
  `PresetLibrary` lists, loads and saves them (`presets/library.rs`), the
  user's are files in the data folder (`presets/files.rs`), and the preset
  loaded last is a section of Hapto's own in the saved block
  (`presets/mark.rs`). A preset loads through the saved state, which keeps the
  bypass, learn and the plugin's kept keys from the instance's own block
  (`state/preset.rs`). `check_presets` checks them in a plugin's test
  (`presets/check.rs`), and `check_info` at compile time
  (`presets/declared.rs`). The VST3 exporter offers the factory presets as a
  program list (`vst3/component/program.rs`), the Audio Units exporter as
  factory presets (`au/presets.rs`), and `engine/presets.rs` loads one that a
  host chose, or that MIDI Program Change asked for on the audio thread.
  `engine/editor.rs` drives an editor for
  each view a host asks for, and the VST3 exporter's view is `vst3/view.rs`,
  with each system's
  window type in a file of its own in `vst3/view/`. A parameter's menu is a
  `ContextMenu` (`menu.rs`), the host's menu where a VST3 host offers one
  (`vst3/menu.rs`), and the system's elsewhere
  (`boundary/system_menu.rs`). The Audio Units
  exporter's view is `au/view.rs`. The `standalone` exporter (`standalone.rs`)
  drives the same engine for an app with no host, and `Play` (`play.rs`, under
  `test-host`) drives it for a plugin's tests.
- `crates/bridge`: the page protocol, its native side (`Dispatcher`, which
  answers a page and tells it of every change to the parameters, to the remaps,
  to the values a plugin binds for it in `Values` and to the presets, which it
  reaches through `PresetAccess` (`dispatcher/presets.rs`), and hands its calls
  on as a `Call`),
  the TypeScript generated from it
  through ts-rs, and a plugin's parameter map (`param_map.rs`), written without
  ts-rs.
- `crates/webview`: the shell that shows a plugin's page in the host's window,
  on Windows, Linux and macOS. `Page` makes the `Editor`, a WebView through wry
  (WebView2 on Windows, WebKitGTK on Linux, WKWebView on macOS), which serves
  the page from bytes built into the plugin, which `include_page!` includes
  and `page!` hands to `Page` with the editor's parts (`assets.rs`), and joins
  it to a `Dispatcher` (`editor.rs`). Every engine
  builds the WebView through `wry_page.rs`. The page's native side is in
  `native.rs`, which answers a parameter's MIDI learn at once and its menu at
  the editor's tick, through `menus.rs`. `platform.rs` defines the `WebEngine`
  trait, and each system's engine implements it in `platform/`. On Linux the
  engine is a helper program, `hapto-webview-helper` (`helper.rs` and
  `src/bin/`), which shows every open page of a plugin in the host's process.
  The first editor to open starts it, and the editors talk to it over a socket
  in `wire.rs`'s frames, which carry a page's menu too, because the helper
  draws it with GTK. The dev host shows its own pages through the same
  engines, as a `Panel` (`panel.rs`).
- `crates/midi-devices`: `hapto-midi-devices`, the computer's MIDI devices as
  UMP, for the app: the system's list and its changes (`devices.rs`), what names
  a device and which output pairs with an input (`id.rs`), the slots that the
  open devices hold (`ports.rs`), the inputs open on the main thread and read
  into each block on the audio thread, with the slot of each packet
  (`inputs.rs`), the outputs each block's MIDI goes to, all of them or the one
  in a slot, sent at its frames by a thread of each output's own (`outputs.rs`,
  `outputs/feed.rs`), the ring between the threads, either way, whose marks
  tell a loss, a new device and a close (`ring.rs`), the table of what a port
  holds down, which a close or a loss ends (`held.rs`), and the backends. On
  Windows they are WinMM (`winmm/`) and Windows MIDI Services
  (`midi_services/`, whose bindings `cargo xtask gen` writes, whose endpoint
  and MIDI 1.0 port watchers keep what its list reads, and whose inputs and
  outputs share one connection to each endpoint, in `connections.rs`), and
  `windows_backend.rs` chooses between them when a list is made, through the
  API that `api.rs` names, and opens each device through the API whose list
  gave it, which its id says. Both of Windows' backends wake an output's
  thread with one event and timer (`windows_backend/signal.rs`). On Linux the
  backend is ALSA's sequencer (`alsa/`), and on macOS it is CoreMIDI
  (`coremidi/`). The ALSA and CoreMIDI backends start and stop a device's
  thread with one worker (`worker.rs`).
  Windows MIDI Services' session and the ALSA and CoreMIDI clients take the
  app's name, which `set_app_name` sets (`app_name.rs`). CoreMIDI and Windows
  MIDI Services hear of a change once for the whole process, so each marks
  every list of its own (`marks.rs`). A packet's group is read and changed in
  one place (`group.rs`), which moves a MIDI 1.0 device's packets to group 1
  and the packets that go out to a cable to the cable's group. The app's own
  UMP endpoint, which other apps open as a device, is described and checked
  in `endpoint.rs`, which hands its input and output to the inputs and
  outputs, and its replies to UMP Stream messages are built once in
  `endpoint/stream.rs`. Windows MIDI Services makes it as a virtual device
  (`midi_services/own.rs`), and CoreMIDI as a UMP endpoint, on the main
  thread alone, whose sides carry its product instance id in a tag that
  another process reads at once (`coremidi/own.rs`). An output on it sends
  MIDI 2.0 alone (`outputs/feed.rs`).
- `crates/standalone`: `hapto-standalone`, the plugin as an app of its own, on
  Windows, Linux and macOS: the standalone exporter's instance, its editor in a
  winit window, and a test signal through it to the system's audio output
  (`app.rs`, `device.rs`, `block.rs`). The output goes through cpal
  (`device/cpal.rs`) or, on Linux with the `pipewire` feature, through Hapto's
  own PipeWire client (`device/pipewire.rs`), which implement one interface. The
  app opens the computer's MIDI inputs and outputs for a plugin that takes or
  sends MIDI (`midi.rs`), as its author's code picks them (`routing.rs`). For
  a plugin that replies to MIDI-CI, it also opens the output that pairs with
  each open input, unless the author's filter of MIDI-CI's outputs refuses
  it. The main thread works out where the plugin's MIDI and each MIDI-CI
  reply go and stores it, and the player sends them there (`routes.rs`).
  When the author asks, the app offers a MIDI 2.0 endpoint of its own, which
  the plugin fills in and the app makes again when the system removes it
  (`endpoint.rs`, `endpoint/offer.rs`), and whose input and output it opens
  as one more device. It leaves its other copies' endpoints out of what it
  follows (`midi.rs`).
  The app keeps its saved block between runs (`session.rs`). With
  `--page-bindings <folder>` it writes the page's bindings, `hapto.ts`, into
  the folder and exits, for `cargo hapto` (`page_bindings.rs`). A plugin
  crate's binary
  calls its `main`, and its allocation gate reaches the audio path through a
  hidden `gate` module (`gate.rs`). Its dev host (`dev_host/`, the `dev-host`
  feature) runs the plugin through the VST3 or C interface test host instead,
  below a bar that names the format, with a settings window of what the host
  sees. The bar and the settings window are pages that `hapto-webview` shows
  (`dev_host/panel.rs`). The dev host plays the computer's MIDI devices into
  the plugin, and the plugin's MIDI out to them, as a host of the format does
  (`dev_host/midi.rs` and `dev_host/midi/logged.rs`, and the VST3 test
  host's `vst3/test_host/midi.rs`).
  Its MIDI-CI tab (`dev_host/ci.rs`) is an initiator that sends SysEx into the
  plugin's next block through a queue, reads the replies from a ring of the
  plugin's SysEx out, and runs `hapto-ci`'s conformance suite from a thread
  of its own. It browses the plugin's Property Exchange resources
  (`dev_host/ci/property.rs`) and asks for a MIDI Message Report, whose
  channel messages reach it through the same ring. It works for a plugin
  hosted through the C interface, and for one hosted as VST3 it says why it
  sends nothing. None of the plugin's MIDI-CI, a report's channel messages
  included, goes to the computer's devices until the dev host sends each
  reply to the output paired with its input, as the app does. Under `cargo
  hapto dev`, the app and the dev host open a keyboard for a plugin that
  takes MIDI (`keyboard.rs`, the `keyboard` feature): a page in a window of
  its own, whose notes the player joins ahead of the devices' MIDI through a
  wait-free ring (`ring.rs`).
- `crates/testkit`: test tools: allocation gate, latches, expected assertions,
  drift check.
- `examples/gain`: the example gain, which wires parameters, undo, a saved
  value, MIDI learn, a level meter, a page in the host's window (`page/`,
  `build.rs`) and the VST3 export in one plugin;
  [docs/first-plugin.md](docs/first-plugin.md) walks through it.
- `examples/eq`: the example EQ, the reference for performance and parity, as a
  VST3 module or a static library for the adapter.
- `examples/synth`: the example synth, an instrument of sine voices on
  `hapto-midi`'s `Poly`, whose tests play it with no host in every form that
  `Play` sends MIDI and at every block size. Its three factory presets are
  files in `presets/`, which MIDI Program Change chooses.
- `examples/midi-probe`: a plugin that makes a host's MIDI heard and sends it
  back out, for checking MIDI through a real host by hand, in each format.
- `examples/scope`: a scope whose page draws the last 8,192 samples that
  played, a live value of 32 KiB that its processor writes in place, so a
  value too large to pass by value runs through the tests of the VST3 exporter
  and the C interface, and through the dev host by hand.
- `page`: React hooks for the page, over a pluggable transport: a memory
  one for tests, and `webviewTransport` for a page in a plugin's window. Its
  client holds writes made before the native side answers in `src/held.ts`,
  and limits a position to 0 to 1, which the bridge's decoding refuses
  outside. `useControl` (`src/control.ts`) turns an element that the page draws
  into a control, whose right-click opens the parameter's menu
  (`src/menu.ts`). `vite/` is the Vite plugin, `@hapto/page/vite`, that a page's
  config holds. `src/window.ts` makes and closes the window's one client, and
  `src/mocks.ts`, `@hapto/page/mocks`, fakes a plugin's window for a test of
  a page's components. `useFalling` (`src/falling.ts`) lets a meter fall
  gradually, and `usePresets` (`src/hooks.ts`) lists, loads and saves the
  plugin's presets.
- `adapters/juce`: the generic JUCE adapter: any Hapto plugin, through
  `hapto.h`, as a JUCE plugin.
- `crates/cli`: `cargo-hapto`, the plugin author's command, for a plugin crate
  in any workspace: `cargo hapto init` writes a new plugin crate from
  `template/`, with the files that every kind shares and those of its kind's
  folder, and a page unless `--no-page`; `dev` runs the plugin's standalone
  binary and restarts it after
  each rebuild, with the page from its dev server (`dev.rs`, `watch.rs`);
  `serve` runs that server alone, for a debug bundle in a real host
  (`serve.rs`); `build` builds a plugin crate's page and module and lays out
  its VST3 bundle, with the files that its manifest lists as resources
  (`bundle/resources.rs`, which `dev` uses too, for the app that it runs) and
  with the page's helper beside an ELF module (`helper.rs`, which `dev` uses
  too), on Windows builds a module for each processor that `--arch` names
  (`bundle/windows.rs`), and on macOS joins the module's builds into one
  universal file and signs the bundle (`bundle/mach_o.rs`), and lays out an
  Audio Units component beside it, with the same resources, from the record that
  the module holds (`bundle/component.rs`), and when the manifest says that the
  standalone app ships, builds that binary and lays the app out with the same
  resources (`bundle/app.rs`), all of them or the ones that `--format` names
  (`bundle/plan.rs`); `validate` runs pluginval on the VST3 bundle, and on macOS
  `auval` on the component. `dev` and `build` write the page's bindings through
  the plugin's standalone app, and `check` checks them for CI and writes nothing
  (`page_bindings.rs`, `check.rs`). `main.rs` declares the command line, which
  clap reads. It links no Hapto crate: it runs Cargo, npm, Node and the plugin's
  app. `info` checks the tools and libraries that building and running a plugin
  need (`info.rs`).
- `xtask`: `cargo xtask gen` writes every generated file; each has a drift gate.
  `cargo xtask frames` reads the stack frames of the functions that the guard
  tests of large live values instantiate (`frames.rs`, which reads the
  objects through `frames/elf.rs`).
- `bench`: the comparison against plain JUCE.

## From a host's call to your block

Read these in order to change what happens to a block.

1. A plugin implements `Plugin` (`crates/host/src/plugin.rs`): its `INFO`, its
   `Params`, `new`, which takes the parameters and the `Parts` Hapto built from
   them (`parts.rs`), and `activate`, which builds the `Processor`.
   `examples/eq/src/lib.rs` is a whole one, `examples/eq/src/params.rs` its
   parameters; `examples/gain/src/lib.rs` adds undo, a saved value, a level
   meter, and learn, which its page arms through the protocol.
2. An exporter (`vst3/component.rs`, `cabi/instance.rs`, `au/selectors.rs`)
   turns the host's calls into calls on `Engine`
   (`crates/host/src/engine/mod.rs`), which holds the instance's life: building
   the plugin,
   [activation](docs/glossary.md#activation), the
   [tick](docs/glossary.md#tick), what the host is told, teardown. The table
   below maps each entry point to its `Engine` method.
3. A [block](docs/glossary.md#block) is `Engine::process` (`engine/process.rs`).
   On the audio thread it hands the exporter a `Points` over the engine's
   `Automation` to fill (step 4), applies it to the parameter set, and flushes
   denormals. Then `run_held` takes the processor out of its `AudioSlot`,
   and the exporter hands over the block's MIDI through a `MidiIn`, which
   upgrades MIDI 1.0 as it arrives with the activation's own `Upgrade`. A
   block of no frames, such as a VST3 host's flush, plays nothing, and its
   MIDI is upgraded and kept in the activation for the next block with frames
   to play at its first frame, ahead of that block's own.
   For a plugin that names a MIDI-CI identity, in a block whose host lets
   the engine reply in-band, the engine first takes each MIDI-CI SysEx on the
   plugin's first group out of the block's MIDI and queues it for the tick
   (`engine/midi_ci/take.rs`), so neither learn nor the processor reads it.
   Each registered controller that the plugin ties to a parameter then moves
   that parameter and leaves the block (`engine/tied.rs`), so learn and the
   processor read the new value and not the message.
   When the plugin's parts have learn on, learn's audio side, which the
   activation took through the parts' `Driver`, runs once over the block's
   MIDI, so learned writes land before the processor reads. A learned write to
   a parameter made at run time goes through the store learn's table holds
   for it. Learn also removes the messages that it used, if the plugin turned
   on its `Config::exclusive`, and rewrites those of a controller that the
   user taught to one of the plugin's [remaps](docs/glossary.md#remap). It
   keeps the plugin's [shared controllers](docs/glossary.md#shared-controller)
   in the block whatever it does with them, and after a shared one that plays
   a remap on another controller, it adds a copy as the remap's own
   controller, so learn can add events to the block as well as remove them.
   What the plugin sent through its `MidiSender`s then goes ahead of the block's
   MIDI, so learn never reads it. The block's MIDI is then decoded once into
   the activation's `MidiList` (`crates/midi`), and `pieces` calls
   `Processor::process` with a `Block` (`crates/host/src/audio.rs`) in
   [pieces](docs/glossary.md#piece) of at most the activation's `max_frames`,
   each with its share of the messages as `block.midi`. The responder's
   replies go out first, at frame 0, up to the shell's budget of reply
   packets for a block, and each change to the plugin's profiles from the
   tick reaches `Processor::profile` before the first piece, where it
   differs from what the processor was told (`engine/midi_ci/told.rs`).
   Then, once no reply waits, each MIDI Message Report that waits goes out
   whole, also at frame 0 and ahead of the processor's own MIDI, from what
   `Processor::report` writes, or waits for the next block when it doesn't
   fit what the replies left. A Set Profile On or Off in the block ends a
   piece at its frame and reaches `Processor::profile` before the next.
   `Channels::run` (`boundary/channels.rs`) builds each piece's channels in
   place, and `pieces` lends them to the processor as `Audio` in its
   layout. Channel `c` is the host's output buffer `c` when that overlaps no
   earlier channel's, and a scratch buffer otherwise. The host's input is
   copied into it unless it is already there. A scratch buffer also stands in
   for a channel the host gave none. The processor changes the audio in place.
4. The host's automation is `engine/automation.rs`. A VST3 host sends queues of
   points, each at a sample offset (`Point`); the exporter hands the engine one
   queue at a time through `Points::queue`. The engine has
   [room](docs/glossary.md#room) for 8 points per parameter on average, fixed
   when it is built. A parameter's first queue wins: a second queue for it is
   passed over unread. The engine reads the winning queue's last point first and
   applies it before the block, so the processor sees one value per parameter
   per block. Earlier points are carried while the room lasts and counted as
   dropped after that. A C-interface host sends no queues (`HostLink::QUEUES` is
   false), so the engine has no room and a write lands at once through
   `Engine::host_write`.
5. A parameter reaches the block through one atomic cell per parameter in
   `ParamSet` (`crates/params/src/set.rs`). A host write is a 0 to 1 position
   that `AudioParams::host_write` turns into a legal value
   (`ParamDecl::host_value`) and stores, with its origin, in one atomic word
   (`crates/params/src/set/value_cell.rs`). The processor reads
   `ParamSet::value` and compares `ParamSet::changes` at the top of its block,
   and recomputes only what moved (`retune` in the example EQ). A reader that
   needs a value, its count and its origin together asks `ParamSet::read`,
   which returns a `Reading`. A parameter made at run time has a cell of its
   own, in no set, and its typed parameter reads it the same way.
6. A write from the page or an editor goes the other way: `UiParams` stores into
   the same cell, and at the next tick the `HostEventDrain` (a
   [drain](docs/glossary.md#drain)) tells the host. A parameter write made on
   the audio thread, the processor's own `AudioParams::edit` or a learned write
   while learn's `Config::tell_host` is on, keeps the change count that it
   published for the drain and puts the parameter in a ring, which the drain
   empties at the tick. The drain tells the host one gesture for each burst of
   them (the [relay](docs/glossary.md#relay)), and the VST3 and C interface
   shells ignore the host's writes of a parameter meanwhile, because their hosts
   send each told value back. A learned write otherwise, a tied registered
   controller's and an `AudioParams::sync` follow from MIDI that the host
   records itself, so the host shows the value and records nothing (a [shown
   value](docs/glossary.md#shown-value)). The write puts the parameter in a
   second ring (`crates/params/src/shown.rs`), and the exporter shows the host
   what the ring holds. VST3 does it after each block (`Engine::show_in_block`),
   as output parameter changes, Audio Units at the tick
   (`HostLink::show_value`), as a value event, and the C interface in either
   way, as its caller chooses. Once no block has taken what waits for half a
   second, as while a VST3 host doesn't process, the tick asks the host to
   re-read every value instead. A VST3 host writes each shown value back through
   the controller a few blocks later, so the engine ignores a write that only
   repeats one (`ParamSet::take_echo`). Cubase sends a tied controller to its
   parameter itself, among the block's parameter changes, so a host that has
   read the list of them is shown what it writes there (`Tied::mapped`,
   `AudioParams::mapped_write`).
7. What the processor shows the page, such as a level, waits for the tick too.
   The processor writes it to a `LiveWriter` (`crates/params/src/live.rs`), and
   the next tick takes the newest for the page. While the plugin isn't active,
   or once no block has played for half a second (`engine/blocks.rs`), the tick
   takes the value's resting value.
8. State the host does not list has no edit to tell: a saved value, a learned
   mapping, a parameter made at run time. When the plugin or its user changed
   any of it, the same tick tells the host only that its project changed
   (`Engine::tell_host`, `HostLink::state_changed`), after the parts captured
   it, so a save made then holds it. A value that MIDI changed is told so too,
   beside being shown, at most once a second (`AudioParams::changed_by_midi`),
   and so is a factory preset that a Program Change loaded. A load is never told
   ([the host is told of state it does not list][unlisted]).

`HostLink` (`engine/mod.rs`) is how a shell tells the engine what its host is
like. `QUEUES` says whether the host sends automation as queues with each
block. VST3 does, and the C interface and Audio Units don't.
`ACTIVATION_TELLS_LATENCY` says whether the host reads the latency as an
activation returns. `READS_ARTICULATIONS` says whether the host reads which
orchestral articulations the plugin plays, which only VST3's does.
`READS_PROFILES` says whether the host reads anything that the plugin's
MIDI-CI profiles bring to its format's own interfaces, which only VST3's does,
because its component lists each profile's items where the profile is on
(`vst3/component/profiles.rs`). `HostLink::profiles_changed` returns the
restart of the lists that a change of the profiles or the articulations
moved. `ANSWERS_MIDI_CI` says whether the engine may reply to MIDI-CI for the
plugin in-band. The C interface's caller allows it for each block with
`HAPTO_MIDI_CI`, the standalone app for each block that it marks with
`StandaloneBlock::midi_ci`, and the Audio Units exporter while its host has
set a MIDI output callback (`au/render.rs`). `MIDI_CI_REPLY_BUDGET` limits the
packets of those replies that one block sends, which only the Audio Units
exporter does, because AudioToolbox drops MIDI past a fixed amount in a render
out of process. `shows_at_tick` says whether the host can be shown a value at
the tick, which an Audio Units host can and a VST3 host can't. A caller of the
C interface says it by passing `show_value`. The engine is generic over the
trait, so one engine serves every shell.

| Host's call | VST3 (`vst3/component.rs`; the controller half in `vst3/component/controller.rs`) | C interface (`cabi/mod.rs`) | Audio Units (`au/selectors.rs`) | Standalone (`standalone.rs`) | `Engine` method |
| --- | --- | --- | --- | --- | --- |
| One block, with its automation | `process` | `process` | `Render`, with no automation | `StandaloneAudio::process`, with no automation | `process` |
| A write outside a block | `setParamNormalized` | `set` | `SetParameter`, `ScheduleParameters` | none | `controller_write` (VST3), `host_write` (C, Audio Units) |
| Stop processing | a stop in `setProcessing` | none | none | none | `stop_processing` |
| Reset the processor | a stop in `setProcessing` | `reset` | `Reset` | `reset` | `request_reset` |
| Activate or deactivate | `setActive`, through `set_active` | `activate`, `deactivate` | `Initialize`, `Uninitialize` | `activate`, `deactivate` | `activate`, `deactivate` |
| A tick | the exporter's timer | `idle` | the exporter's timer | the app's `tick` | `tick`, `idle` |
| The editor's view | `createView`, then the view's `attached`, `onSize`, `setContentScaleFactor`, `removed` (`vst3/view.rs`) | none | the `CocoaUI` property's view factory, then the view's `viewDidMoveToWindow`, `setFrameSize:` and `dealloc` (`au/view.rs`) | `editor`, then `StandaloneEditor`'s `open`, `set_size`, `set_scale`, `close` | `editor`, then the view's `EditorSlot` |

To prove a change, run the tests that reach it. `engine/tests.rs` tests each of
the engine's rules through every exporter with one body.
`examples/eq/tests/matrix.rs` and `overflow.rs` drive the example EQ through
the VST3 exporter and the C interface across block sizes, rates and layouts, and
with automation that overflows the room. The allocation gates (`alloc_gate.rs`
in `crates/host/tests` and `examples/eq/tests`) fail on an allocation in the
block. The loom models check the hand-offs (`scripts/run-loom.py`): the
parameter cell, the host event drain and its relay's ring, the values that the
host is shown and those that it writes back, learn's staged value and its
capture staging, and in `boundary/loom_models.rs` the main-thread state, the
processor slot and the queue that MIDI from other threads waits in.
[docs/testing.md](docs/testing.md) says what each proves and how to run it, and
which audio-path modules deny the lints that refuse indexing, `unwrap` and
unchecked arithmetic.

The engine's items are `pub(crate)`, so `cargo doc` hides them. Read their docs
with `cargo doc -p hapto-host --features vst3,cabi,test-host
--document-private-items --open`.

## Invariants

- The core crates and `bridge` never depend on a window, WebView, UI toolkit or
  plugin format, with any features, on any platform.
  `scripts/check-core-deps.py` checks it in CI ([where the WebView pieces
  live][webview]).
- `undo` and `session` never depend on each other. Both take the same restore
  clock from the parameter set that owns it ([who makes the clock][clock]). A
  load moves the clock with every parameter it writes, under the lock a replay
  step checks it under, so no step for a change finished before a load replays
  over it ([a load and a replay][load]). A user's gesture still open when the
  load lands, a lone write included, keeps its value from before the gesture,
  and undoing it writes that value.
- `unsafe` is denied workspace-wide. Only `host`'s `vst3`, `cabi`, `au` and
  `standalone` modules and the `boundary`, `engine` and `faults` modules they
  share allow it, and `midi-devices`' system backends (`winmm`, `midi_services`,
  `windows_backend`'s `signal`, `alsa`, `coremidi`), with a `// SAFETY:` comment
  on every hand-written block. `params` allows it on the one function that
  copies a live value into a new allocation (`live/heap.rs`), because the
  standard library has no safe call for that ([where a live value is
  kept][heap]). `standalone` allows it for its call into PipeWire and its
  signals' handler, and `webview` for the calls of WebView2 and Win32 that wry
  doesn't make and to read a macOS view.
- A panic never unwinds into a host. An exporter catches it at the entry point,
  counts it as a fault, and a processor that panicked plays silence until the
  next activation. The first fault of each kind in an instance is reported as a
  line of text, never on the audio thread
  ([`faults.rs`](crates/host/src/faults.rs) says when, and on which thread;
  [a panic in a host's call][panic], [making a fault visible][faults]).
- The audio path never allocates, locks or makes a system call, except while a
  panic unwinds (`faults.rs` says why), where the standalone app's MIDI out
  sets each output's signal, an event whose setting never blocks, once a block
  has handed it MIDI (`crates/midi-devices/src/outputs.rs`), and where the
  app's player reads the MIDI clock, the system's performance counter, once a
  device buffer (`crates/standalone/src/block.rs`). The main thread reads the
  clock first, so the audio thread never waits on its start.
  Allocation gates, and in a debug build the exporters' audio-thread mark, check
  what the tests reach;
  [testing.md](docs/testing.md#2-the-audio-path-does-not-allocate) says what
  each sees and what is left to review ([checking the audio-thread rule][mark]).
- A saved block names two versions, each its own: `haptoStateVersion` for the
  frame Hapto gives it, and `pluginStateVersion` for the plugin's schema. A save
  writes the higher of the block's and the build's for each, and keeps the keys
  it does not read, so a block a newer build wrote reaches it again whole
  ([the saved block's two versions][versions], [upgrading an older
  block][migration]).
- A parameter made at run time is in no set: no host lists it or hears of
  it, and a save writes it under its path ([parameters made at
  run time][run-time]).
- A tick's cost is what changed, never how many parameters made at run time
  exist: learn walks the armed and mapped ones, undo the gestures that
  closed, and the save's list of them is swept as new names double it.
- The audio thread never lets a store go. A typed parameter's drop asserts it
  is off the audio thread in a debug build, and a learn table that routes to
  a store drops on the UI thread.
- Where a host cuts its blocks never changes what a plugin hears. A stage that
  carries MIDI from one block to the next sends each message at its own frame
  and keeps nothing back for a block's end, so a stream cut anywhere gives the
  same messages at the same frames as one block does
  ([`streams.rs`](crates/ump/tests/streams.rs) checks it for the upgrade). A
  block of no frames has no frame to play at, so its MIDI plays at the next
  block's first frame, the same moment.
- Generated files (the page's protocol types, its test parameter map, `hapto.h`,
  the example gain's page bindings, the example EQ's JUCE
  settings) are committed and compared byte for byte in CI ([what runs the
  generator][generator], [keeping the header true][header]).
- A page in a plugin's window exists on Windows, Linux and macOS. Elsewhere
  `hapto-webview` offers no editor, and a host shows its own controls ([where
  the WebView pieces live][webview]). The standalone app and its dev host run on
  Windows, Linux and macOS. Elsewhere the app says so and ends ([the standalone
  exporter and app][standalone]).

## Threads

- [Main](docs/glossary.md#main-thread): owns the plugin, builds the `Processor`
  at activation, with learn's audio side when the parts have learn on, and takes
  both back at deactivation. The processor stays in a `Box` in between, so an
  activation moves a pointer, however large the processor is ([where the engine
  keeps a processor][boxed]). The plugin itself is in a box from the moment it
  is made, for the same reason. An activation ticks the parts first, so a load
  the host made just before it is applied when the plugin builds, and plays from
  the first block. A tick, about 60 times a second, takes the plugin's live
  values, ticks the instance's parts, then runs the page's calls and the
  closures that the plugin's handles
  sent, then calls `Plugin::idle`, then, for a plugin that names a MIDI-CI
  identity, replies to MIDI-CI where the block's host allows it and queues
  the profiles' changes for the processor, then, while learn is on, hands
  learn the controllers that `Plugin::shared_controllers` names, then tells
  the host of the plugin's
  [edits](docs/glossary.md#edit) and of state it does not list that changed,
  then ticks each open editor ([a plugin's editor][editor]); no editor runs a
  timer of its own. A page's messages arrive on this thread too, from its
  message loop, outside any tick. A session restore applies to its participants
  in the parts' tick; `Driver::tick` (`parts.rs`) says what it ticks, and in
  what order. The engine ticks the parts through a `Driver`, which keeps what
  the tick needs alive for the instance's life, whether or not the plugin
  keeps the parts. The C interface has no driver for a `Send` plugin, so it
  refuses one whose dropped parts have work. A handoff's replaced values are
  freed there too, by the engine's own tick. The JUCE
  adapter ticks through JUCE on every platform, and the standalone app from its
  window's event loop. The Audio Units exporter runs its own timer on the run
  loop of the thread that opened the instance. The VST3 exporter runs its own
  timer, on the host's run loop on Linux, and refuses to build for a platform
  other than Windows, macOS and Linux. There nothing would tick it: no edit
  would reach the host, and a load would never apply session sections to their
  participants ([what ticks a plugin][tick], [when a restore applies][applies]).
- Audio: owns the processor and learn's audio side, and never waits, except that
  an offline render waits after a block with a Program Change until a tick has
  loaded its preset ([factory presets][presets-record]). A host
  write may arrive here, and so may the C interface's `get`, which the JUCE
  adapter's parameter reads call there ([the C interface][cabi]). The audio
  thread reads parameter values straight from the set's atomic cells, and
  writes a live value with one swap of an atomic ([values that the processor
  writes][live]). It also takes a value that the plugin hands over, and sends
  back the one that it replaced for the next tick to free ([values that the
  plugin hands its processor][handoff]).
- Hapto's runtime: two worker threads and at most eight blocking threads for
  each plugin binary, which run the async commands' futures and the work that
  they start (`async_runtime.rs`). They never touch the plugin, which they reach
  through a handle whose closures run at the tick
  ([long work as async commands][async]). They run until the process ends, so
  on Windows and Linux the runtime's start pins a VST3 module or a build for
  the C interface (`engine/module.rs`), which Windows would otherwise unload
  under them.
- Any but audio: the host's save and load, and its text and query calls. Save
  and load go through `SavedState`. Text and query calls read the declarations,
  the parameter store, and the latency, tail and layout the main thread last
  read. None touches the plugin ([whether a plugin must be Send][send]). A
  declaration's format and parse run on the thread of the host's call, so they
  must not read the plugin's state ([a parameter's own text][text]).
- Which thread is main: VST3 builds the plugin at `initialize`, on the thread
  that calls it, which stays its main thread. A `setActive` from another thread
  is left to the next tick there (`engine/activation.rs`), as MuseScore Studio
  needs. The Audio Units exporter
  builds it at `Open` the same way. When that thread is the process's main
  thread, an Audio Units `Initialize` or `Uninitialize` from another thread
  runs there, as macOS's out-of-process hosting needs. The C interface keeps a
  plugin that is not `Send` on the thread that called `create`, where its caller
  can have an `activate` or `deactivate` from another thread run for the same
  reason, as the JUCE adapter does as Audio Units. It lends one
  that is `Send` to each main-thread call in turn, on any thread (a
  [loan](docs/glossary.md#loan)). The state is `MainThread` (`boundary.rs`),
  bound to one thread or lent call by call. Lent state holds nothing that is
  not `Send`: such a plugin keeps no parts, and the engine keeps no driver and
  no timer for it. The rule in full is on `Engine`
  (`engine/mod.rs`) for Hapto's code, on `Plugin` (`plugin.rs`) for plugin
  authors, and on `HaptoPlugin` in `hapto.h` for C users ([whether a plugin must
  be Send][send], [the VST3 exporter's shape][vst3], [the C interface][cabi]).

## Decided, not built

- The JUCE adapter's own editor, which brings the page to AU hosts.
- MIDI-CI in the other formats. The engine replies in-band through the C
  interface, where the JUCE adapter allows it as Audio Units, in the dev
  host for its MIDI-CI tab alone, in the standalone app, which sends each
  reply to the output that pairs with the input that the inquiry came on,
  and through Hapto's Audio Units exporter. CLAP will once its exporter is
  built. In
  VST3 the host handles MIDI-CI for the plugin, and the plugin states what
  its profiles bring through VST3's interfaces, which the dev host's MIDI-CI
  tab will read, as a DAW does.
- Learn into a plain value: its target writes with `Origin::Learn` and opens
  no gesture, so a learned value is never an undo step and the target's
  `held` is `Value::gesture_open`. Hapto has no ready-made target for one.
- Handing the audio half of an owner of parameters made at run time to the
  processor and back. It keys an owner by its stores, not the plugin's id, and
  follows the plugin's list, so undo, redo and a load reach the audio side. A
  load's change to the tree reaches the processor as one message, the old
  halves out and the new in at the top of a block, and a load never assigns a
  parameter of an owner on its way out. A `Handoff` isn't this, because it
  carries one value, replaces it whole and frees it, where this carries a list
  that changes one owner at a time and gives each half back.
- A page names a parameter made at run time by its path; the generated
  parameter map stays the listed parameters'.
- CLAP: an exporter over the same engine, ticked through the host's
  timer-support extension. Open: a CLAP host may lack timer support. Its
  preset discovery factory will offer the factory presets as presets inside
  the plugin and the user's folder as a location of files.
- Presets through the C interface, which the JUCE adapter would offer as
  JUCE's programs, and a preset menu of the standalone app's own.
- Learn's snapshot fallback: should a later `triple_buffer` break what the
  snapshot rests on, the fallback is a hand-written table with a reader count
  and `SeqCst` fences. Its `unsafe` is under the boundary's rules, with a miri
  job. Live values and handoffs rest on `triple_buffer` too, and would need
  fallbacks of their own.

[applies]: docs/decisions.md#d13-when-a-session-restore-applies
[cabi]: docs/decisions.md#d62-the-c-interface-for-the-juce-adapter
[async]: docs/decisions.md#d127-long-work-as-async-commands
[boxed]: docs/decisions.md#d163-where-the-engine-keeps-a-processor
[clock]: docs/decisions.md#d52-who-makes-the-restoreclock
[editor]: docs/decisions.md#d100-a-plugins-editor-and-its-tick
[faults]: docs/decisions.md#d75-making-a-caught-fault-visible
[generator]: docs/decisions.md#d27-what-runs-the-generator
[handoff]: docs/decisions.md#d141-values-that-the-plugin-hands-its-processor
[header]: docs/decisions.md#d63-keeping-the-c-header-true
[heap]: docs/decisions.md#d164-where-a-live-value-is-kept
[live]: docs/decisions.md#d140-values-that-the-processor-writes
[presets-record]: docs/decisions.md#d160-factory-presets-and-the-hosts-program-list
[load]: docs/decisions.md#d39-a-load-between-a-replays-check-and-its-write
[mark]: docs/decisions.md#d67-checking-the-audio-thread-locking-rule
[migration]: docs/decisions.md#d80-upgrading-an-older-saved-block
[panic]: docs/decisions.md#d60-a-panic-inside-a-hosts-call
[run-time]: docs/decisions.md#d96-parameters-made-at-run-time
[send]: docs/decisions.md#d51-whether-a-plugin-must-be-send
[text]: docs/decisions.md#d145-a-parameters-own-text
[tick]: docs/decisions.md#d53-what-ticks-a-plugin-with-no-editor-open
[unlisted]: docs/decisions.md#d108-the-host-is-told-of-state-it-does-not-list
[versions]: docs/decisions.md#d84-the-saved-blocks-two-versions
[vst3]: docs/decisions.md#d59-the-shape-of-the-vst3-exporter
[webview]: docs/decisions.md#d16-where-the-webview-pieces-live
[standalone]: docs/decisions.md#d110-the-standalone-exporter-and-app
