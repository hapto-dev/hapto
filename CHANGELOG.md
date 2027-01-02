# Changelog

All notable changes to Hapto are recorded here. The format follows [Keep a
Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic
Versioning](https://semver.org/spec/v2.0.0.html): before 1.0, a minor version
may break the API.

## [Unreleased]

Nothing is released yet. Not built: the CLAP exporter.

### Changed

- The host counts its project as changed when MIDI changes the sound: a learned
  controller's write, a tied registered controller's, an `AudioParams::sync`, or
  a factory preset that MIDI Program Change loads. Before, only a change by the
  plugin or its user counted, so a player could close the project without being
  asked to save the sound that their controller had left. A song that only plays
  back its own learned controllers now counts as changed too. VST3 calls
  `IComponentHandler2::setDirty`, Audio Units notifies the class info's and the
  present preset's listeners, and the C interface passes `HAPTO_RESTART_STATE`.
  While MIDI goes on changing parameters, the host hears it at most once a
  second. A VST3 host that routes Program Change through the plugin's program
  list chooses the preset itself, and isn't told.
- The host shows what MIDI writes to a parameter and records none of it: a
  learned controller's write, a tied registered controller's and an
  `AudioParams::sync`. Before, the host heard nothing of a learned controller,
  and it re-read every value after the other two, which Cubase 16 records as
  automation. A VST3 host now gets the value in the block's output parameter
  changes, and an Audio Units host as a value event with no gesture at the next
  tick. REAPER records those changes, so a VST3 plugin shows it nothing, and
  its track panel reads the value itself. If no block runs for half a second, as
  while the host doesn't process, a VST3 host is asked to re-read every value
  instead, and that is new for a learned controller. A VST3 host may write a
  shown value back a few blocks later, when the parameter has moved on, so the
  exporter ignores a write through the controller that only repeats a value
  shown in the last half second. Cubase sends a tied controller to its parameter
  itself and leaves its own display as it was, so a host that has read the list
  of tied controllers is shown each value that it writes to such a parameter in
  a block. `hapto_params::Origin` gains `Mapped` for that write. Presets, loaded
  states, undo and `ProgramParams::sync` reach the host as before, and so does
  learn while `hapto_learn::Config::tell_host` is on.
- **Breaking.** The C interface's caller shows those values, so
  `HAPTO_ABI_VERSION` is 5. `HaptoHost` gains `show_value`, which the plugin
  calls from `idle` for each value that the host should show and not record. A
  caller that can pass such a value on only from the audio thread leaves it null
  and gives `HaptoProcess` room in `shown`, a list of `HaptoShown`. A caller
  should take the values in one of the two ways. Otherwise the plugin asks it to
  re-read every value, at most about twice a second and now for a learned
  controller too, and a host may record that. `show_value` comes before
  `end_edit`, so a C caller that fills `HaptoHost` by position must change.
  `HaptoPlugin` gains `take_echo`, which says whether a write that the host is
  about to make only sends a shown value back. `HaptoHost::NONE` and
  `HaptoProcess::NONE` fill the new fields for a Rust caller, and the test host
  records the calls as `HostCall::Show`. The JUCE adapter uses the list for
  VST3, where JUCE sends a parameter's change as an output parameter change only
  from the audio thread, and the callback for its other formats. In AAX it tells
  Pro Tools of none of these values, because JUCE would send each one as a
  user's edit.
- `cargo hapto validate` lays out the bundles that it checks in
  `target/hapto/validate/`, so it no longer replaces the ones in
  `target/bundle/`. On an Arm PC it checks the plugin's x64 module, because
  pluginval for Windows is an x64 program, and needs `rustup target add
  x86_64-pc-windows-msvc`.
- **Breaking.** The minimum supported Rust version goes from 1.99 to 1.101,
  because Cargo's `trim-paths` needs it. Run `rustup update` first. An older
  Cargo refuses the setting without saying which version has it.
- A crate that `cargo hapto init` writes sets `trim-paths = "object"` in its
  release profile, which leaves the paths of its author's folders out of the
  plugin. Rust writes them into the messages of panics, and a path in the home
  folder holds the user's name. In a crate made before, add the line to
  `[profile.release]` in the workspace's manifest. A path that the code itself
  asks for, such as `env!("CARGO_MANIFEST_DIR")`, stays in the plugin.
- On macOS, `cargo hapto build` names a bundle's module without the path of the
  folder that it was built in, which the linker writes there. A plain
  `cargo build` still keeps that path.
- **Breaking.** `Value::new` no longer compiles for a value of more than 8 KiB,
  because a build without optimisation copies a plain value through the stack
  at each write and each step of undo. The build error says to keep its longest
  array in a `Vec`.
  `cargo check` reports it at the field for a struct that derives
  `ValueFields`, and doesn't for a value made on its own.
- `History::undo`, `redo` and `jump` return `HistoryError::GestureOpen` while a
  gesture is open on any plain value of the plugin. Before, only a gesture on a
  value enrolled in the history refused them. They work again once the gesture's
  token drops.
- **Breaking.** `LiveValue::new` and `get`, and `LiveWriter::write`, `merge`
  and `write_max`, no longer compile for a value of more than 16 KiB. Such a
  value is made with `LiveValue::from_ref`, read with `LiveValue::with` and
  written with `LiveWriter::write_with`, which the build error names. No call
  merges such a value yet. `cargo check` doesn't report the error. A live value
  is now kept on the heap, and Hapto copies it from one allocation to another
  in place of moving it by value. Making a live value of 42,520 bytes took
  about 900 KB of stack in a debug build and 340 KB in a release build, making
  its writer about 640 KB and 260 KB, and a tick more than 1 MiB in a debug
  build, which overflows the main thread of a Windows program. Making one from
  a reference, making its writer, a tick and the page's read now each take a
  few kilobytes whatever the value's size. `ValueFields::new` makes a live
  value of more than 16 KiB from its type's default, which is on the stack
  about twice in a debug build.
- **Breaking.** A command's result, a channel's message and an event reach
  the page as the JSON text that serde writes for their types, written once,
  as a bound value does, where each went through a `serde_json::Value`. So an
  `f32` reaches the page as the same text whichever path it takes, `-23.4`
  where a command's result was `-23.399999618530273`, and a struct's fields
  and a map's keys come in the order that a bound value's do. The protocol
  keeps its version, because no message changed shape.
  `hapto_bridge::CallResult::Ok`'s `value`, `NativeMessage::Channel`'s
  `message` and `NativeMessage::Event`'s `payload` are
  `Box<serde_json::value::RawValue>`, and `Answer::send` and
  `Channels::message` take that text, which code builds with
  `serde_json::value::to_raw_value`. `Dispatcher::event` takes any
  `Serialize`, so a call that passes `json!` still compiles, and it returns a
  `Result`, whose error, the new `EncodeError`, says why serde can't write
  the payload. An editor's `hapto_host::ipc::Reply` takes the text in
  `result` and `message`, and so does a closure that is a `Reply`.
  `hapto_host::Driver::call` and `Driver::messages` still return a
  `serde_json::Value`, which `serde_json` reads back from the text that the
  page receives, so a test that compared an `f32` result with
  `json!(-23.4_f32)` now compares it with `json!(-23.4)`. They now panic for
  a result or a message that `serde_json` can't read back, such as one 128
  levels deep or more. A command's result or a channel's message that is a
  `u128` or an `i128` past 64 bits now succeeds, and so does a map keyed by
  `Option` when no key is `None`, where the tree refused both. A `Serialize`
  impl that writes invalid JSON now fails the call or the send, where the
  tree repaired it. Two `NativeMessage`s are equal when they are the same
  JSON, with each text that they carry compared on its own, and two
  `CallResult`s when their values are the same JSON.
- **Breaking.** A bound value reaches the page as the JSON text that serde
  writes for its type, written once, where it went through a
  `serde_json::Value` first. So an `f32` reaches the page as its own shortest
  text, `-23.4` where it was `-23.399999618530273`, and a struct's fields come
  in the order that it declares them, where they came sorted by name. A map's
  keys come in the order that it iterates them, so a `HashMap`'s order can
  change whenever the map is rebuilt, even between two ticks, where the keys
  came sorted. A page that shows a map's entries in order needs a `BTreeMap`,
  an `IndexMap` or a sort of its own. Keys that are whole numbers are
  unaffected, because JavaScript lists them first, in numeric order. In a
  release build, a tick that sends a frame of about 61 KB of meters and
  spectrum bands takes about 167 µs in place of 250 µs, and sends 61,033
  bytes in place of 150,415. The protocol keeps its version, because no
  message changed shape. `hapto_bridge::ValueState`'s `value` is a
  `Box<serde_json::value::RawValue>`. So Rust code that makes a `ValueState`
  builds its value with `serde_json::value::to_raw_value`, and code that reads
  one, such as a test that compares a value with `json!`, reads the text with
  `RawValue::get` or parses it. Two states are equal when their keys are equal
  and their values are the same JSON, as before.
- `hapto_host::au::TestHost::view` loads the view factory class from the bundle
  that the `CocoaUI` property names, as a host does, and returns the view before
  its editor opens. The editor opens once a `HiddenWindow` holds the view.
- `hapto-ci`'s responder leaves `requireResId` out of ResourceList's entries for
  ProgramList, ChCtrlList and CtrlMapList, and `canPaginate` out of
  ProgramList's, because each resource's own specification sets them, as the
  common rules for Property Exchange allow and as the MIDI Association's MIDI
  2.0 Workbench expects. The conformance suite warns when an entry for a
  resource that the MIDI Association defines states a schema, states
  `requireResId`, `canPaginate`, `canGet` or `canSet` at the resource's default,
  or overrides one of them. Its subscription check takes JSONSchema and State as
  resources that need a `resId`, as their specifications set.
- A plugin that replies to MIDI-CI sends a Discovery from its MUID to every
  device when it starts, as MIDI-CI section 5.5 asks. It sends it at the
  first tick at which the last block's host passed MIDI-CI, after the
  replies to that block's MIDI-CI, and such a block returns
  `Status::Continue` until the Discovery has gone out. The standalone app
  sends it to every paired output that is open then, and the C interface and
  the Audio Units exporter send it at frame 0 of the next block, as they send
  a reply, so an Audio Units host may record it on the track. VST3 sends
  none. So a plugin's test that reads the replies to its first exchange of
  MIDI-CI finds the Discovery after them, and one that plays blocks with
  `HAPTO_MIDI_CI` but never ticks sees no block sleep.
- A plugin that offers the Default Drum Note Map Profile sends its details
  when they change, such as after a Program Change loads another kit, as the
  profile asks. The engine calls `Plugin::profile_details` for that
  profile's target at each tick, and sends a Reply to Profile Details Inquiry
  to each initiator that announced Profile Configuration at MIDI-CI version
  1.2 or later. The details of an offer that comes count as changed too, as
  when a program with drums follows one without. The plugin needs no other code
  for it, and any other device gets the same from `hapto_ci::Responder::tick`.
  An initiator that is known only from its reply to the plugin's own Discovery
  gets the details too.
- `hapto_ci::Responder` keeps the largest SysEx that a Reply to Discovery
  announces, as it does from a Discovery. So a device that only replied to the
  plugin's Discovery gets replies up to that size, where the responder assumed
  512 bytes.
- `hapto_ci::Responder` sends a Discovery from its new MUID after it resolves
  a collision with an Invalidate MUID of its own. It acts on an Invalidate
  MUID for its MUID from that same MUID, which JUCE 8.0.12's device sends.
  The MUIDs that it takes later depend on what it announces too, so two
  devices that announce differently never take them in step.
- After an Invalidate MUID for its MUID, `hapto_ci::Responder` takes a new
  MUID and, as MIDI-CI section 5.9 asks, sends a Discovery from it to every
  device, on the group that the Invalidate MUID came on. It used to send
  nothing, so an initiator that waits for that Discovery, such as the MIDI
  2.0 Workbench, never found the device again. Every plugin that replies to
  MIDI-CI does the same. The standalone app sends the Discovery to every
  paired output, and the C interface and the Audio Units exporter send it as
  they send a reply. The responder also acts on an Invalidate MUID from the
  broadcast MUID, which the Workbench sends when it resets its MUID or
  quits, so the subscriptions and requests of an initiator that has gone
  end. `hapto-ci`'s conformance suite checks for that Discovery after its
  Invalidate MUID and warns when none comes, so its results hold one check
  more.
- The JUCE adapter ignores a host's write of the value that it last told the
  host, while the plugin's value has moved since, because JUCE's VST3
  wrapper writes its copy of a told value back.
- The VST3 exporter lists an item that a profile claims on each channel that
  a multi-channel offer of the profile spans, not only its first, as MIDI-CI's
  controller lists do.
- `Processor::profile` gets an initiator's Set Profile On or Off at the
  request's frame, between the calls of `process` for the frames before
  and after it, where the engine replies in-band. It used to get it before
  `process` in the first block after the main thread's next tick. So a
  setting sent right after a Set Profile On follows the reset that the
  profile makes, and a plugin whose reset sets parameters no longer undoes
  a host's move made while the request waited for the tick. A Set Profile
  On for a profile that is already on now reaches the processor too. When
  `Plugin::set_profile` refuses a request, the processor gets the offer as
  the plugin left it, before `process` in the first block after the tick.
  A change that the plugin makes itself arrives as before.
- The example gain smooths its gain. A change takes 20 ms to arrive, through
  a `Smoother` that its processor owns, where it stepped at the start of the
  block. The guide no longer says that Hapto has no smoothing.
- On macOS, `hapto_midi_devices::Device::pair_among` pairs a device's source
  with the destination at its index in the same CoreMIDI entity, before the
  rules by port and name, and an entity's extra port with its last port the
  other way. So the standalone app sends MIDI-CI's replies to a device whose
  ports have names of their own, such as "Keys In" and "Keys Out", and to the
  right one of two devices of one name. A port whose partner in its entity is
  offline pairs with nothing. A virtual endpoint still pairs by port and name,
  but no longer takes the port of a device of its name that the device's
  entity pairs.
- `hapto_midi_devices::Device::pair_among` doesn't pair a device that the list
  doesn't hold under its name, such as an input that left or was renamed, by
  its name.
- On macOS, the list reads CoreMIDI's endpoints again until two reads agree,
  so it rarely misses one while an app makes and disposes of endpoints, and a
  device's open rarely fails as gone then. It leaves out an endpoint that has
  gone, and lists a live endpoint whose name it can't read with an empty name.
- **Breaking.** The protocol is at version 9, because the snapshot may carry
  the plugin's presets and the page sends requests about them, so a page must
  be built again with the plugin. `PageMessage` has `LoadPreset`,
  `SavePreset`, `RenamePreset` and `DeletePreset`, `NativeMessage` has
  `Presets`, `NativeMessage::Snapshot` has `presets`, and `CallResult::Err`
  has `reason`. So Rust code that matches one of these without a wildcard,
  or makes a `Snapshot` or a `CallResult::Err`, adds them. In the page,
  `Client` has `bindPresets` and the hooks have `usePresets`, so a type of
  the plugin's own may no longer be named `usePresets`, and a command's
  failure rejects with a `CallError`, which is an `Error`.
- **Breaking.** Every VST3 plugin offers `IUnitInfo`, with one root unit,
  which holds the program list of a plugin with two or more factory presets.
  `vst3::ParamInfo` has `is_program_change`, so a test that builds one names
  it.
- The example synth declares its level, release and octave as parameters,
  whose defaults keep its sound. A VST3 host lists four parameters for it:
  those three and the program list's.
- An exported plugin's presets are checked at compile time, as its
  `PluginInfo` is: an empty name, two presets with one name or one MIDI
  program, and `Presets::with_program_change` without `midi_input` fail the
  build.
- **Breaking.** `HaptoHost` gains `flags`, read once at `create`, so
  `HAPTO_ABI_VERSION` is 4. `HAPTO_HOST_NO_MIDI_REPORT` there turns MIDI
  Message Reports off for a caller that can't show that its MIDI out
  reaches the port that asked: the plugin then acts as one that declares no
  kind to report. The JUCE adapter sets it in its Audio Units and AUv3
  builds. `HaptoHost::NONE` fills it with 0 for a Rust caller, and the test
  host gains `TestHost::with_host_flags`.
- `hapto-ci`'s conformance suite checks Process Inquiry: the capabilities
  reply and its reserved features, and the reply and the end of a MIDI
  Message Report of no data, which asks for every kind but one of each bitmap
  and fails a reply that announces a kind not asked for. It records both
  checks as skipped for a device that doesn't announce Process Inquiry, so
  such a device's results hold two more checks. `Loopback` sends a report of
  no data itself, for a device in the same process.
- A crate that `cargo hapto init` writes turns on Clippy's
  `large_stack_frames` and `large_stack_arrays`, at the limits in its new
  `clippy.toml`, 80 KiB for a function's frame and 16 KiB for an array on the
  stack. A host may give its threads little stack, and a debug build keeps
  each copy of a value in the frame that makes it.
- A crate that `cargo hapto init` writes sets `opt-level = 1` in its dev
  profile, which removes most of the copies that a debug build makes of a
  value on the stack. In a crate made before, add it to the manifest, or a
  page's write of a large plain value can overflow the stack.
- `cargo hapto init` writes a test that makes the plugin's instance through
  the C interface, with `hapto_host::cabi_test_host!`. A `Send` plugin that
  the C interface would refuse then fails its own tests from the start, where
  it had no such test until `cargo hapto juce` wrote one.
- A crate that `cargo hapto init` writes opens its docs with its package's
  `description`, in place of a second copy of that line in `src/lib.rs`.
- A plugin's MIDI-CI reply that doesn't fit a block's room for replies now
  waits for the next blocks rather than being dropped, and the blocks
  continue until it has gone out. Every message that the engine sends to one
  initiator goes to the port that the initiator's last message came in on,
  and one to an initiator not heard from goes to every port.
- A plugin that names no MIDI-CI identity, or takes no MIDI, no longer links
  the engine's MIDI-CI responder, so the gain example's VST3 is 55,808 bytes
  smaller.
- The Reply to Discovery of a plugin that names a MIDI-CI identity announces
  Property Exchange, and the dev host's and the conformance suite's
  Discovery announce it too.
- In the standalone app, the processor of a plugin that names a MIDI-CI
  identity and takes MIDI no longer receives MIDI-CI from the app's devices,
  because the engine replies to it for the plugin. For such a plugin the app
  also opens outputs that the outputs' filter leaves closed, which the entry
  on MIDI-CI in the standalone app describes under Added.
- A default `cargo test` on Windows no longer pops up the system's menu, which
  took the focus from the app in front. The three `hapto-host` tests that pop
  it up are ignored, and CI's full run runs them on Windows. Run them by hand
  with `cargo test -p hapto-host --all-features --lib system_menu -- --ignored`.
- `hapto_params::HostEventDrain` has `tick`, which an exporter calls once per
  main-thread tick, after `drain`, to end the relay's bursts, and `end_bursts`,
  which ends them at once. `drain` may run more often.
- The example EQ's frequencies show in hertz below 1 kHz and in kilohertz from
  there, such as "12.00 kHz", and read either back. Their text has the unit, so
  they declare none, and a host shows none beside them.
- `ParamDecl::format_real` and `parse_real` panic in a debug build on a thread
  that `audio_thread::enter` marks. A typed number may end with its unit in
  any ASCII case, so "-6 DB" reads as -6 dB, but not where a letter comes
  before the unit, so "250 ms" doesn't read as 250 s.
- Audio Units' value from string answers the value clamped to the range and
  snapped to its steps, as a write makes it. The C interface's `text` writes an
  empty, terminated text before anything else, so a call that is refused or
  that panics leaves the caller one. `ParamDecl` and `FloatDecl` compare their
  format and parse by address.
- The VST3 test host holds as many events in a block as the engine takes, and
  4,096 points across its queues, without allocating.
- The engine keeps a plugin's parts for the instance's life, so learn, undo
  and saved values that a plugin sets up in `new` keep working after it drops
  the parts. A plugin keeps its parts only to call them after `new`. The C
  interface binds a `Send` plugin to no thread, so it refuses one whose
  dropped parts hold learn, undo, a saved value or a parameter made at run
  time, and the line it writes says to keep the parts. A test's `Driver`
  keeps the parts too, so a test that checks that they are freed drops its
  driver first. The example gain no longer keeps its parts.
- **Breaking.** The protocol is at version 8, so a page must be built again
  with the plugin. `NativeMessage` has `Remap`, `NativeMessage::Snapshot` has
  `remaps`, and `PageMessage` has `CancelLearn`, `LearnRemap`, `ForgetRemap`,
  `CancelLearnRemap` and `ReverseRemap`. `hapto_bridge::Refusals` has
  `unknown_remaps`, and `hapto_learn::TargetId` has `Remap`. So Rust code that
  matches one of these without a wildcard, or makes a `Snapshot` or a
  `Refusals`, adds them. `hapto_bridge::Learning` has `cancel`, which Rust code
  that implements it adds.
- **Breaking.** The protocol is at version 7, so a page must be built again
  with the plugin. `hapto_bridge::ParamState` has `controller`, the name of
  the controller that drives the parameter, so Rust code that makes a state
  adds it. `Learning::state` is now `Learning::read`, which returns a
  `LearnReading`, the learn state and that name.
- **Breaking.** `hapto_bridge::Refusals` has `read_only_values`, the writes to a
  value that the page only reads, so Rust code that writes every field of one
  out adds it. The comment on `Values` in every page's bindings changes, so
  `cargo hapto check` fails for a page until its bindings are written again.
- **Breaking.** `LearnAudio::process` takes `&mut EventList`, because learn
  can now remove messages from the block (`Config::exclusive`). A test that
  runs learn's audio side passes `&mut events`.
- **Breaking.** The protocol is at version 6, so a page must be built again
  with the plugin. A parameter's state carries its MIDI learn, `learn`, which
  `hapto_bridge::ParamState` holds as a `LearnState`, which is `Off`, `Armed`,
  `Learned` or `Unavailable`. Rust code that makes a state adds `learn`, and a
  page's test that sends a `param` message adds `learn: "off"`, because the
  page refuses a state without it. `PageMessage` has `Learn`, `Forget`, `Menu`,
  `ListMenu` and `Choose`, and `NativeMessage` has `MenuChosen` and
  `MenuItems`, so an exhaustive match of either needs arms for them.
- `page`: the window holds its page's one client, so every set of hooks that
  `webviewHooks` makes in a window shares it.
  `webviewTransport` returns a `WebViewTransport`, whose `close` stops its
  keyboard watcher and removes `window.__hapto`.
- **Breaking.** A page's values are the fields of a struct that derives
  `hapto_host::ValueFields`, each keyed by its field's name, which the plugin
  names with `const VALUES: Values = Values::fields::<MyValues>();` in its
  `impl Plugin`, and the editor binds with `page!(parts).values(&self.values)`.
  `Page::value` is gone, and `hapto_bridge::Values` is now `BoundValues`. The
  standalone app's `--page-bindings` writes the page's bindings, `hapto.ts`,
  in place of `params.ts` and `commands.ts`. They hold the parameter map, the
  commands' and values' types, and `useParam`, `useValue` and `useCommand`,
  which `@hapto/page`'s new `webviewHooks` connects to the WebView when a hook
  first runs. `Commands::typescript` is gone. A value's type derives
  `ts_rs::TS` beside serde's derives, as a command's types do. To move a page
  across, put its values in such a struct, each field named as the key that
  the page reads, so `.value("learn", &self.learn_state)` becomes a field
  `learn`. Then import the hooks from `./generated/hapto` in place of the
  page's `createHooks` call and its hand-written `Values` map, delete
  `src/generated/params.ts` and `commands.ts`, and run `cargo hapto dev` or
  `cargo hapto build` once outside CI.
- **Breaking.** `EditorParts::call` takes an `ipc::Reply`, which takes the
  call's result and the messages of its channels, and a closure that takes the
  result is one only when it is `FnMut`. The protocol is at version 5, with the
  `channel` and `channelEnd` messages, so a page must be built again with the
  plugin. `hapto_bridge::Call` carries the call's `Channels`. A test calls a
  command with `Driver::call` in place of `Commands::call`, so it builds the
  plugin from `Parts::for_plugin`.
- **Breaking.** A page's commands are the plugin's own methods.
  `#[hapto_host::commands]` on an impl block makes each of its functions a
  command, and the plugin names the block with
  `const COMMANDS: Commands<Self> = Commands::methods();` in its `impl Plugin`,
  which the macro checks while compiling. A page's call waits for the plugin's
  next tick, which runs the method with `&mut self` before `idle`. A write that
  the page sends after a call and before that tick takes effect before the
  command runs, so a page awaits the call when the write must come second. A
  command's arguments cross as an object keyed by its parameter names, and
  `Driver::call` calls one as the page does, for a test.
  `hapto_webview::Page::command`, `hapto_bridge::Commands` and
  `Refusals::panicked_commands` are gone. `hapto_bridge::Dispatcher::new` takes
  no commands, `Dispatcher::with_calls` hands the page's calls on, and each
  answer arrives at the dispatcher's next tick. `Plugin` is now `Sized`.
  To move a plugin across, put each command's closure in the block as a
  function, with what the closure captured, such as a shared `Rc`, as the
  plugin's own fields. A command's name is now its function's name, so a page's
  `useCommand("getLabel")` becomes `useCommand("get_label")` when the function
  is `get_label`. A page's call of a command that takes one argument changes
  from `run("Lead")` to `run({ name: "Lead" })`, keyed by the parameter's name,
  and an `Option` parameter may be left out. A type of the plugin's own that a
  command takes or returns derives `ts_rs::TS` too, so the plugin depends on
  `ts-rs = "12"`, and a test that calls `Driver::call` uses `serde_json`. A
  command's panic is now a fault of the instance, and a command that shows a
  modal dialog holds the plugin while it is open.
- **Breaking.** The standalone app's `--param-map <file>` is now
  `--page-bindings <folder>`, which writes the page's bindings with the
  commands' types beside the map, and `cargo hapto` writes and checks them in
  the page's `src/generated/`. A crate that
  `cargo hapto init` wrote before this needs one run of `cargo hapto dev` or
  `cargo hapto build` outside CI before `cargo hapto check` passes.
- **Breaking.** `page`: `createHooks` takes the generated `PARAMS` beside its
  type, `createHooks<Params, Events, Commands, Values>(client, PARAMS)`, and a
  page with no events, commands or values calls `createHooks(client, PARAMS)`.
  The protocol is at version 4, so a page must be built again with the plugin.
  The page that `cargo hapto init` writes draws a knob on its parameter and a
  switch on its bypass, on `useControl`.
- **Breaking for a host's text entry.** `ParamDecl::parse_real` reads a bool's
  text other than on, true, 1, off, false and 0 as nothing, so a host's value
  box and a page's `enter` keep the value, where such text read as off before.
- **Breaking.** `Plugin::editor` takes `&EditorParts`: the plugin's info and
  the handle that the editor writes the parameters through, which the
  exporter keeps for the instance's life. A plugin no longer keeps its `Parts`
  or a `ui()` method for its editor alone. `hapto_webview::Page::new` takes the
  editor's parts and the page's files, and `hapto_webview::page!(parts)` makes
  the page from the files that the crate's build script embeds. In an exporter
  that shows an editor, `ParamSet::take_ui` returns `None` while the instance
  lives, because the editor's parts hold the set's one UI handle.
- **Breaking.** `cargo hapto init --instrument` is now `cargo hapto init --kind
  instrument`, and the instrument has a page, a knob on its level, unless
  `--no-page` leaves it out, as it does for an effect.
- **Breaking.** `hapto_bridge::typescript::param_map` is now
  `hapto_bridge::param_map`, which needs no `typescript` feature and returns
  the map with no header. A crate that `cargo hapto init` wrote before this
  must delete its `tests/page_params.rs`, which no longer compiles, and may
  drop its `hapto-bridge` dev-dependency. Its map's header changes too, so it
  needs one run of `cargo hapto dev` or `cargo hapto build` outside CI before
  `cargo hapto check` passes.
- `hapto-host`: an instance's release closes each editor that a view still
  holds open, in every exporter, because an Audio Units host may close an
  instance while it still shows the view.
- **Breaking for a Windows build.** The VST3 exporter lays out the class id as
  each system's VST3 reads one: in COM's order on Windows, whose first three
  fields are little-endian. A host now shows the manifest's `vst3-class-id` as
  the same UUID on every system, so a session saved on Windows finds the plugin
  on macOS and Linux. Before, a Windows build showed it with those fields
  swapped, and a host treats a Windows build made before this as a different
  plugin.
- `hapto-midi-devices`: a SysEx that an input holds until its end keeps the
  utility and stream messages that come inside it, as the UMP specification
  allows, where one of them used to cut it short.
- `hapto-midi-devices`: a MIDI 2.0 device's note on a group past the first
  now ends on its own group when the device closes or its ring loses packets,
  where it used to end on group 1.
- `hapto-midi-devices`: on Windows, `Devices::new` reads through Windows MIDI
  Services wherever `Devices::with_api` can open it, except in its Hybrid
  mode, and through WinMM otherwise. The first list in a process waits for
  the service to list its devices, at most three seconds, and reads through
  WinMM if it hasn't by then. The MIDI probe's app sends to Windows' synth by
  either API's name for it.
- The project was named Seam until this release, and is now Hapto: every
  crate, Rust path, C interface name, CMake function and variable, environment
  variable, the manifest's `[package.metadata.hapto]` table and the page
  package, now `@hapto/page`. The saved block's frame key is now
  `haptoStateVersion`, so a block saved before the rename is refused as one
  with no version.
- **Breaking.** A processor names its main bus's channels as a type,
  `Processor::Layout`: a `Bus<IN, OUT>` of up to 16 channels each way, with
  `Mono`, `Stereo`, `StereoOut`, `MonoToStereo` and `NoAudio` for the common
  ones, or `AnyLayout` for one that runs at each width its plugin lists,
  none wider than 16 channels, where the C interface took any. Its `Block`
  lends them as `Audio`, walked with `frames_mut` and `channels_mut`, with no
  index and no frame count, so `Block::channels` and `Block::frames` are
  gone. In a `Bus` both are arrays: `let [left, right] =
  block.audio.channels_mut()` reaches each channel by its place. The `Layout`
  struct is `layout::Width`, and `manifest_info!` takes `layouts` only for a
  processor in `AnyLayout`. The audio types are in a new core crate,
  `hapto-audio`, which `hapto-host` re-exports, with `AudioBuf`, audio of its
  own for tests. Every layout's frame takes a mono voice's sample into each
  of its channels with `AddSample::add`, or at a gain per channel with
  `AddSample::add_scaled`, and `Audio::reborrow` lends audio again. `Width`
  names the layouts' widths, `STEREO_OUT` beside `MONO` and `STEREO`, and the
  C interface's test host's `activate` takes its frames as a `usize`, as a
  block counts them.
- **Breaking.** `ProcessSetup` is made with `ProcessSetup::new`, with room for
  no MIDI until a test sets `max_events` or `max_out_events`, so the buses
  beyond the main one can join it later without breaking a caller.
- **Breaking.** `StandaloneAudio::process` takes a `StandaloneBlock`, the
  block's channels, frames and MIDI in, and `sent`, which it hands what the
  plugin sent once the block has played, at the block's frames, for an app to
  send to its devices. `StandaloneBlock::new` makes a block of audio alone, as
  long as its shortest channel, and `with_midi` gives it MIDI and its length,
  so a plugin with no channels plays its MIDI.
- The VST3 exporter sends a plugin's MIDI to its host, for a plugin that
  declares MIDI out: notes as VST3's note events, under the host's `noteId`
  where the host named the note and none where the plugin made it up, a
  note's pressure, the note expressions of a note its host named, and a whole
  SysEx. A controller, channel pressure, the bend and a program change go out
  as MIDI 1.0 controllers, downgraded, and so do the system messages VST3
  numbers, from start and stop to song position. What is on a group past the
  first is dropped, since VST3's one event bus has no groups. `MidiOut::send`
  keeps a host's note id in the packet's origin, and `MidiOut::thru` is MIDI
  thru: it sends the block's packets on as they came. The VST3 test host gains
  `BusEvent::Controller` and `parameters`, which lists those a host shows,
  without the 2,208 hidden proxies for a plugin that takes MIDI.
- The VST3 exporter brings a host's MIDI in, for a plugin that takes MIDI:
  notes, a note's pressure and VST3's note expressions as MIDI 2.0, each note
  named by the host's `noteId`, and SysEx. A MIDI 1.0 controller, channel
  pressure and the pitch bend come through hidden proxy parameters, 16 channels
  by 130, which `IMidiMapping` names; a host lists them after the plugin's own,
  and each shows its MIDI 1.0 value as text. `Origin::Note` carries a format's
  note id beside its packet, and the decoder names the note by it: its note-off
  ends that note alone. A note-on at velocity 0 ends the note on its key, as
  MIDI 1.0 reads one, and so does a note-off whose id names no note that sounds
  there, as a host sends one under the pedal. A legacy MIDI controller event
  comes in as the MIDI 1.0 it carries, a program change among them. An exporter
  may hand the engine a block's MIDI in any order; the block takes it in time
  order, and VST3's controllers at one frame by each point's place in its queue,
  a high byte before its low byte. Past a full block, each queue's last point
  still arrives, and a pedal's release in the room kept for what ends a sound.
  The VST3 test host gains `process_events`, `BusEvent`, `midi_mapping` and
  `ParamInfo::is_hidden`.
- **Breaking.** The C interface carries a block's MIDI as Universal MIDI Packets
  both ways, so `HAPTO_ABI_VERSION` is 3. `HaptoProcess` gains the packets in
  and the room for packets out, each a `HaptoPacket` of a frame and four words,
  with `HAPTO_MIDI_OUT_1` for a caller that takes MIDI 1.0 out alone, which then
  gets MIDI 1.0's packets alone, and `HaptoProcess::NONE` fills what a Rust
  caller leaves out. `midi_in_dropped` counts what the caller's host lost before
  the packets, which the plugin hears as lost messages. A message and a 7-bit
  SysEx go each way whole or not at all: a SysEx gives way to the messages
  inside it, and one that a message or another SysEx on its group cuts short is
  not written. The plugin reads the `HaptoProcess` once, as `process` starts,
  and no MIDI list may share a byte with another, with a channel or with the
  block. The JUCE adapter passes the host's `MidiBuffer` in and the plugin's
  MIDI back, in room it makes before the first block, ranks a VST3 host's
  controllers at one frame, and asks the plugin's reset when a host's bypass
  starts.
- **Breaking.** A processor reads its block's MIDI decoded: `block.midi` is
  a `Midi`, each `Message` at its frame with the packets it came in, and
  `block.midi_out` a `MidiOut`, which sends messages or packets, in place of
  `block.events` and `block.out_events`. `Block::new` takes the two, and
  `Midi::default()` is a block with no MIDI. The engine decodes every block
  once, and a block in pieces hands each piece its share. `hapto_host::midi`
  re-exports `hapto-midi`. `block.spans()` cuts a block into `Span`s at each
  frame a message arrives at, each with its audio, the messages at its first
  frame and the packets at its frames; a plugin that sends too takes the
  block apart and calls `Spans::new`. `Audio::split_at` splits audio at a
  frame. A block of no frames, as a VST3 host's flush, keeps its MIDI for the
  next block's first frame. The last eighth of a block's room is kept for
  what ends a sound: a note-off, a MIDI 1.0 note-on at velocity 0, a pedal's
  release and controllers 120 to 127. What a host's MIDI 1.0 selected, such as
  an RPN or a bank, outlives an activation. A debug build faults a plugin that
  sends MIDI without declaring `midi_output`.
- **Breaking.** MIDI is MIDI 2.0 inside. `ChannelVoice` reads and writes MIDI
  2.0's channel voice messages alone, a `ChannelMessage` for each status MIDI
  2.0 has, and `Voice` with its MIDI 1.0 variants is gone. MIDI 1.0 becomes MIDI
  2.0 through `Upgrade`, by the specification's Default Translation, and
  `Midi1Voice` reads and writes the MIDI 1.0 messages it translates;
  `Downgrade::block` and `Downgrade::translate`, which keep no state, translate
  back for a destination that takes MIDI 1.0 alone, passing only what MIDI 1.0
  carries and returning how many packets they dropped. Each `Event` keeps its
  `Origin`, and `scale` moves values between the widths. An RPN or NRPN's data
  entry high byte goes out at its own frame, and its low byte joins it there or
  refines it later, so where a host cuts its blocks changes nothing. Controllers
  0 and 32 pass on as controllers as well as riding the next program change, so
  a fader on them learns, and MIDI 1.0 sent back through `Downgrade` repeats its
  bank select before the program. Data entry (6 and 38) sent with no number
  selected passes on as controllers too, so a fader box's seventh fader plays,
  and `Downgrade` sends the null number before one. A plugin therefore sends a
  parameter number as `Message::Registered`, `Message::Assignable` or
  `Message::BendRange`, since one spelled as four `Message::Control` sets
  nothing on a MIDI 1.0 output. Learn reads MIDI 2.0 alone:
  a MIDI 1.0 controller learns and plays as before once upgraded, but for four
  rules of NRPN data entry. A low byte refines its number's high byte when the
  address is sent again between them, where learn dropped the entry; an address
  byte sent alone keeps the other one held, as a MIDI 1.0 receiver does, where
  learn forgot the low byte at a lone 99; a binding that is not coarse skips a
  high byte sent alone and moves when its low byte comes, so a pair a block cuts
  never dips; and a coarse binding reads the high byte of a data entry that
  carries its low byte too, where learn wrote nothing. A packet's message type
  is a `MessageType`, whose constants name the UMP table's types and whose
  `words` replaces `packet_words`.
- `hapto-standalone` keeps its session in the `Standalone` folder of the same
  data folder as the WebView's, so it names the folder by the WebView's rule:
  each character of the plugin's id other than an ASCII letter, a digit, `.`,
  `-` and `_` is written as `_`. A session saved for an id with such a
  character is not found again. An id that `cargo hapto init` writes keeps
  every character. An empty `LOCALAPPDATA` now counts as unset, so the app
  fails as it does when the variable is unset.
- The VST3 exporter builds on `hapto-vst3`, Hapto's own VST3 bindings, in
  place of the `vst3` crate, and on VST 3 SDK 3.8.1, so a class's SDK version
  reads "VST 3.8.1". Cargo fetches the bindings from GitHub.
- The VST3 exporter lists its proxies through `IMidiMapping2` too, which
  Cubase asks in place of `IMidiMapping`, and learn takes MIDI 2.0 assignable
  controllers in VST3. A controller that a host reports through `IMidiLearn2`
  while learn is armed gets one of 128 hidden proxies, which the exporter
  lists after the grid, and a mapping of it keeps the proxy, after a load
  too. A mapping on any channel gets a proxy on each channel as the host first
  reports its controller there, so that first movement is lost. A plugin that
  takes MIDI now lists 2,208 hidden proxies. A plugin that reads assignable
  controllers itself, rather than through learn, receives only the ones that
  learn's mappings listen to.
- **Breaking.** `PluginInfo` gains `midi_groups`, how many UMP groups of MIDI
  a plugin takes and sends, from 1 to 16. A `PluginInfo` written out field by
  field adds `midi_groups: 1`, and `manifest_info!` gives 1 unless it is given.
  A plugin fails to build if it declares none or more than 16, or more than
  one without taking or sending MIDI. Every exporter drops a packet on a group
  past the plugin's, in and out, so the C interface and Audio Units no longer
  pass one, and a processor that sends one panics in a debug build. The VST3
  exporter offers an event bus for each group, named Group 1 onward, so a
  plugin's one event bus is now named Group 1 in place of MIDI In and MIDI Out.
  Each group's MIDI goes on its own bus, each group has 2,080 hidden
  controller proxies of its own, and an event bus that the host deactivated
  is neither read nor written.
- In VST3, learn takes MIDI 2.0 assignable controllers on every group that a
  plugin takes, and the exporter lists each proxy on its group's bus. A
  mapping on one channel of any group gets a proxy on each of the plugin's
  groups, out of the same 128. A proxy that a mapping let go carries no other
  controller until the host has read the list again, even when every proxy
  is in use.
- **Breaking.** `PluginInfo` gains `note_controllers`, the MIDI 2.0 per-note
  controllers that a plugin reads, each a `NoteController`: a registered one by
  its number, or an assignable one with the plugin's title. `with_default` sets
  where one rests. A `PluginInfo` written out field by field adds
  `note_controllers: &[]`, and `manifest_info!` leaves it empty unless it is
  given. The VST3 exporter lists each as a note expression after VST3's six, so
  a host can set any of them on a note. A reserved number, an empty title, a
  rest outside 0 to 1, a controller declared twice and a declaration in a plugin
  that takes no MIDI each fail the build.
- The VST3 exporter sends a plugin's declared per-note controllers to the host
  as note expressions, under the types that it lists, for a note that the host
  named. A per-note controller that it doesn't list is still dropped.
- The VST3 exporter carries a note-on's and a note-off's MIDI 2.0 attribute,
  such as an orchestral articulation, in and out as VST 3.8's integer note
  expression. Cubase 16 sends a note-on's in this form, and no check has shown
  yet how it sends a note-off's. A tuned note-on with the host's attribute takes
  the attribute, and its tuning comes as the note's per-note pitch. The VST3
  test host's `BusEvent` gains `IntExpression`.
- A note's registered controller shows its MIDI 2.0 name in its line, so
  controller 12 reads as playing position, not as MIDI 1.0's effect
  control 1.
- The MIDI probe turns the modulation, a note's own or its channel's, into
  vibrato, and declares it as a per-note controller.
- THIRD-PARTY-NOTICES names `tokio`, `ts-rs` and `zmij`, which every plugin
  carries, the objc2 crates that the VST3 and Audio Units exporters and a page
  bring on macOS, and the crates of the page's helper on Linux that it left out.
  It also gives the second copyright line of `javascriptcore-rs`'s licence.
- **Breaking.** `PluginInfo` gains `registered_controllers`, the MIDI 2.0
  registered controllers that a plugin reads through its parameters, each a
  `RegisteredController` of a bank, an index and the key of the parameter
  that it moves. A `PluginInfo` written out field by field adds
  `registered_controllers: &[]`, and `manifest_info!` leaves it empty unless
  it is given, so a plugin that uses the macro or copies another info with
  `..` needs no change. The VST3 exporter lists each declared controller
  through `IMidiMapping2` on every channel of each of the plugin's event
  buses, before learn's proxies, so a host that reads the list can send it
  to its parameter at full resolution. No host has been checked to do so.
  An RPN through the controller proxies reaches the plugin's MIDI at 14
  bits, where the engine moves the parameter from it.
- A plugin's build fails for a registered controller with a bank or an index
  past 127, for the null function (bank 127, index 127), for MPE's bipolar
  pressure and third dimension (bank 0x20, indexes 0x20 and 0x21), for an
  empty key, for one declared twice, for two tied to one parameter, and for a
  declaration in a plugin that takes no MIDI. A key that names no declared
  parameter builds no instance, in any format, and the line that Hapto writes
  names each such controller and its key. The standalone exporter now checks
  a plugin's `midi_groups`, `note_controllers` and `registered_controllers`
  while compiling, as the other exporters' macros do.
- The VST3 test host's audio side, and so the dev host in VST3, sends a
  MIDI 2.0 registered controller that the plugin declares to its parameter,
  as a host that reads `IMidiMapping2` is expected to. It takes the declared
  controllers from the plugin's info, so making an audio side calls nothing
  of the plugin's.

### Added

- `hapto_host::vst3::TestHost::output_changes`, and the same on its audio side,
  take the output parameter changes of the last block, which are the values that
  the plugin asks the host to show and not to record.
- `cargo hapto build --arch x64,arm64ec,arm64` makes one VST3 bundle that also
  holds modules for Windows on Arm, one for each processor that the option
  names. On an Arm PC a host built as Arm64EC loads the `arm64ec` one, and a
  host built as Arm64 the `arm64` one. Without the option an x64 PC builds the
  module that it did before, and an Arm PC now builds an Arm64 and an Arm64X
  module, where it built only Arm64. Building for Arm needs two Rust targets and
  Visual Studio's C++ build tools for ARM64/ARM64EC, which `cargo hapto info`
  now checks. An x64 PC can build the Arm modules but can't run them. The option
  doesn't change the standalone app.
- Hapto flushes denormals to zero in a plugin built as Arm64EC too, around every
  call of the processor, as it does on every other processor that it builds
  plugins for.
- A plain value can keep its data in an `Arc`, as a `Value<Arc<T>>`, bound to a
  page and saved with the project. `Value::get` of one copies a pointer and not
  the data. Hapto turns on serde's `rc` feature for it, so the serde in every
  plugin's build has the feature.
- `hapto_params::LiveWriter::write_with` writes a live value in place. Its
  closure changes the writer's own copy of the last value written, so a closure
  that sets only some fields writes the others as they were. `write` takes its
  value by value, which may put a large value, such as a spectrum or a view of
  every key, on the audio thread's stack, and `write_with` puts none of it
  there.
- `hapto_params::LiveValue::from_ref` makes a live value from a reference to
  its resting value, and `LiveValue::with` calls a closure with the value that
  the last tick took, where it is kept. With `LiveWriter::write_with` they
  make, read and write a live value with none of it on a thread's stack,
  whatever its size.
- `examples/scope`: a scope whose page draws the last 8,192 samples that
  played through it, a live value of 32 KiB, which it makes with
  `LiveValue::from_ref`, writes in place with `LiveWriter::write_with` and
  reads with `LiveValue::with`. Its tests play it through the VST3 exporter
  and the C interface, and `cargo hapto dev -p hapto-example-scope` runs it.
- `cargo xtask frames`, which CI runs on each pull request, reads the stack
  frames of the functions that the guard tests of large live values
  instantiate, and fails when one has room for a copy of a value that it
  shouldn't hold, or when one of Hapto's that holds none of their values has
  a frame larger than 4 KiB. So a new copy of a live value fails CI before a
  plugin meets it.
- `hapto_host::au::HiddenWindow` puts an Audio Units editor's view in a window
  that is never shown, as a host puts the view in its own window, and takes the
  view out of the window when it drops.
- `hapto_ci::Responder::announce` sends a Discovery from the responder's MUID
  to every device, on its first group. A device calls it when it starts.
- `hapto_host::module_file` returns the file that holds the plugin's code,
  which in a host is the plugin's module and not the host's program, and
  `hapto_host::resources_folder` returns the folder for the files that ship
  with the plugin: `Contents/Resources` of its VST3 bundle, Audio Units
  component or macOS app bundle, or else the folder that holds its module.
- `[package.metadata.hapto]` takes `resources`, a list of files and folders,
  and `cargo hapto build` copies each into `Contents/Resources` of the
  plugin's VST3 bundle and of its Audio Units component, and `cargo hapto
  dev` beside the app that it runs, where `hapto_host::resources_folder`
  finds them. A listed path that is not there fails either command before it
  builds anything.
- `[package.metadata.hapto]` takes `standalone = true`, which says that the
  plugin's standalone app ships. `cargo hapto build` then builds the app too
  and lays it out under `target/bundle/` with the plugin's resources: a
  folder that holds the program on Windows and Linux, and a signed app bundle
  on macOS.
- `cargo hapto build --format` narrows a build to the outputs that it names,
  `vst3`, `au` and `standalone`, and refuses `standalone` or `au` for a crate
  that has none.
- MIDI-CI's ProgramList in `hapto-ci`, with the `pe` feature. A `Device` adds
  its programs to a `Programs` with `Device::programs`, and marks the one
  that it plays with `Programs::set_current`. `Programs::push` takes a title
  and a `BankPc`, and returns a `ProgramBuilder` whose `category` and `tag`
  add the program's categories and tags. While a device lists a program, the
  responder serves ProgramList, which an initiator can subscribe to, as one
  collection whose `resId` is `programs`, in pages by `offset` and `limit`
  with `totalCount`. ChannelList's entry at channel 1 then names the current
  program and links to the list. That entry is a device's one entry in Mode
  1 while no profile is on at a channel. Each subscriber hears only of
  changes to its own list, and the responder ends the subscriptions to
  ProgramList when the device stops listing programs. The conformance suite
  checks that ResourceList keeps ProgramList's defaults, that ChannelList's
  link reaches ProgramList, that its entries follow the published schema,
  and that its pages agree with `totalCount`.
- A plugin that names a MIDI-CI identity serves ProgramList from
  `Plugin::programs` where it serves the other resources. By default it
  lists the factory presets when they turn Program Change on, and marks the
  current factory preset as the current program. A plugin overrides it to
  list programs that it finds at run time.
- A registered controller that a plugin ties to a parameter moves that
  parameter in every format, wherever it reaches the plugin's MIDI from the
  host, as MIDI 2.0's registered controller or MIDI 1.0's RPN, and leaves
  the block, so the processor reads it only through the parameter. The
  engine writes the parameter in the block as the plugin's own sync, so the
  host shows the value and records no automation. One that
  follows a Program Change keeps its value when the preset loads. A bool, a
  choice or an evenly stepped range of at most 4,096 steps takes the bins of
  MIDI 2.0's bit scaling, and a controller that a profile claims moves its
  parameter only where the profile is on. MIDI-CI's controller lists name
  each one, titled from its parameter and stepped as the engine steps it.
- `hapto_ump::scale::extend_14_to_32` scales 14 bits up by zero extension.
- MIDI-CI's controller lists in `hapto-ci`: a `Device` adds the controllers
  that it reads and sends to a `Controllers` with `Device::controllers`, each
  a `ControllerMessage` with a title, and a `ControllerBuilder` adds its
  priority, default, steps or range, path, type hint, labels and the
  channels that it applies on. While a device lists a controller, the
  responder serves ChCtrlList, which ChannelList's entry at channel 1 links
  to, AllCtrlList, on every channel that the device uses, and CtrlMapList,
  the labels of a controller's values. An initiator can subscribe to the
  first two. A Get of more data than `PropertyExchange::max_data` gets
  status 413. The conformance suite checks the link, the entries' schemas
  and rules, and each map.
- `Plugin::CONTROLLERS` names the controllers that a plugin reads from its
  MIDI, each a `ListedController` with a title and what a DAW shows for it.
  A plugin with a MIDI-CI identity serves them in the controller lists, with
  each registered controller that it ties to a parameter and each per-note
  controller that it reads, each that a profile claims only where the
  profile is on, and `Plugin::controllers` changes the list at run time. The
  exporters refuse while compiling controllers without MIDI input or a
  MIDI-CI identity, one message named twice, and a registered controller
  both named and tied. The MIDI probe example
  lists the two control changes that its voices read.
- Bank select and Program Change select a listed program in every plugin
  through `Plugin::select_program`, which by default loads the factory
  preset at that place. A plugin that lists its own programs overrides it.
  `MidiProgram` converts into a `BankPc`. The dev host's MIDI-CI tab gets
  ProgramList with the `resId` that ChannelList's link names, and keeps it
  with its subscriptions across a second Discover.
- `hapto_host::play::Play::message` sends a typed message at a frame of the
  play, such as `NoteOn::new(Key::A4, 0.5)` or a controller's `message` on
  any channel, so a plugin's test needs no packet's words. The testing guide
  says how a test that drives a processor itself sends one.
- A quick start, [docs/quick-start.md](docs/quick-start.md): one page from a
  checkout to a plugin of your own that runs, takes one change in Rust and
  on its page, and loads in a host, with a short walk through the
  instrument. The README leads with it and gives the install command, which
  was only near the guide's end. A test makes the page's change to a new
  effect and builds it.
- `cargo hapto dev` opens a keyboard for a plugin that takes MIDI, in a
  window of its own below the plugin's, in the app and in the dev host. The
  mouse plays it, and so do the computer's keys `A` to `K` with the row above
  for the black keys, and `Z` and `X` move it an octave. It lights the keys
  that a MIDI device plays too. An instrument made no sound on a computer
  with no MIDI device. `hapto-standalone` has it behind a `keyboard` feature,
  which the command turns on and `dev-host` includes, so an app run without
  the command has none.
- `hapto_host::KeySet` holds which of MIDI's 128 keys are down. It is `Copy`,
  so a processor writes one to a `LiveValue` from the notes that its tracker
  holds, and the page reads the list of key numbers. A plugin wrote this type
  itself, with serde and ts-rs among its dependencies.
- `hapto_audio::Smoother`, also `hapto_host::Smoother`, moves a value to its
  target over a time, one value per frame. A processor owns it: `activate`
  makes it with `linear` or `exponential`, `set` gives it a target once a
  block, and `step` or `fill` gives the values. Its first target and `snap`
  are jumps. Hapto smooths nothing by itself.
- `hapto_audio::db_to_gain`, also `hapto_host::db_to_gain`, returns the gain
  factor for a value in decibels. The example gain, the templates, the guide
  and `hapto-host`'s docs call it where each wrote `10^(dB / 20)` by hand.
- `Plugin::PRESETS` lists a plugin's factory presets, each a
  `hapto_host::Preset` whose block is a saved block, usually a file in the
  crate's `presets` folder. A preset loads as a host's block does, so the
  plugin's `migrate` upgrades an old one, and the load keeps the bypass, MIDI
  learn and the keys that `Presets::with_kept` names. `PresetLibrary`, from
  `Parts::presets` and `EditorParts::presets`, lists the factory presets and
  the user's own, which it saves, renames and deletes as JSON files in
  `presets` in the plugin's data folder, and records the preset loaded last,
  and whether it changed since, in the saved block. A load or a save reads
  the state as it is at the call. `check_presets::<P>()` loads every factory
  preset in a plugin's test, and names a preset that doesn't load, a
  parameter key that the plugin doesn't declare, a newer plugin state
  version, a section that doesn't apply and a kept key that names nothing.
  A user's preset's name is any that can be a file's on every system, and
  `PresetError` says why a request failed.
- The VST3 exporter offers a plugin's factory presets as a program list, with
  a program parameter that a host's preset menu sets and that shows the
  factory preset in effect, and the Audio Units exporter as
  `kAudioUnitProperty_FactoryPresets`, which a host's present preset loads. A
  preset that the page loads tells the host its project changed. MIDI Program
  Change loads the factory preset of its program in a plugin that calls
  `Presets::with_program_change`, in the bank that its channel selected
  last.
- The page's `usePresets` hook lists the plugin's presets, shows the current
  one and whether it is modified, and loads, saves, renames and deletes them,
  each request rejecting with a `CallError` whose `reason` says why. The
  bindings that `cargo hapto` writes export it for a plugin with presets, and
  `mockWebView({ presets })` keeps presets as the plugin's library does.
- `hapto_bridge` has `PresetAccess`, `PresetFailure`, `PresetsState`,
  `PresetEntry`, `PresetRef`, `PresetKind` and `PresetReason`, and
  `Dispatcher::with_presets`, through which `hapto-webview` gives the page the
  editor's presets.
- `vst3::TestHost::programs`, `program` and `select_program` read and choose
  a plugin's program list as a host's preset menu does.
- The example synth ships three factory presets, Init, Warm pad and Pluck,
  which MIDI Program Change chooses.
- MIDI-CI's MIDI Message Report, for a plugin to reply with its state. A
  plugin declares the kinds that it reports in `Plugin::MIDI_REPORT`, and its
  processor writes its controllers, its program and its notes held through
  `Processor::report` into a `MidiReport`, in any order. `MidiReport` keeps
  what the request covers and drops the rest as it comes, and
  `MidiReport::new` lets a plugin's test read what its processor reports.
  Where the engine replies to MIDI-CI, in the C interface and the standalone
  app, the Reply to Discovery then announces Process Inquiry, and the block
  after the tick that read an inquiry sends the report whole, ahead of the
  plugin's own MIDI and to the port that asked: its beginning, the
  processor's messages in MIDI-CI's order with a note-off after each note-on,
  and its end. A report that never fits the replies' room gets a NAK, and
  one that doesn't fit beside the block's other replies waits for the next
  block. Through the C interface, a block with `HAPTO_MIDI_OUT_1` gets a
  report counted and ended for MIDI 1.0, and a caller can turn reports off
  with `HAPTO_HOST_NO_MIDI_REPORT`, as the JUCE adapter does in its Audio
  Units builds. A plugin that declares no kind refuses Process Inquiry, as
  it did.
- `hapto-ci`'s responder replies to Process Inquiry for a device whose
  `Config::report` names the kinds that it reports, and passes every report
  that it accepts, one of no data too, to `Device::report` as a
  `ReportRequest`, which writes the report's beginning, its end and a NAK
  that ends it, and has `new` for a test. `Config::channels` names the
  channels in use, and a report at another channel gets a NAK. `ReportKinds`
  has a constant for each kind, and `union`, `intersection`, `contains` and
  `is_empty`, and `report::FEATURE` is the capabilities reply's bit.
- The dev host's MIDI-CI tab asks a plugin that announces Process Inquiry
  for a MIDI Message Report, and logs each of its messages, decoded. The dev
  host sends a report's channel messages to the tab and none of them to the
  computer's devices.
- The MIDI probe reports the control changes that it read, of the mode
  messages only the current mode, and the notes that it holds.
- `hapto_host::play::Play::render_through` plays an effect's input through
  the plugin in the play's blocks and returns the output, where `render` plays
  silence in, and `Sound::rms` gives the level of the loudest channel over any
  frames. An effect's test went through a format's test host, such as
  `vst3::TestHost`, which takes a parameter by its host id and hands back raw
  channels.
- `hapto_host::play::Play::with_plugin` runs a closure with the plugin on its
  main thread, and `Play::tick_until` ticks the plugin until its work is done,
  for up to 10 seconds unless `Play::with_patience` sets another limit. A test
  that arms learn, or calls what a command calls, plays through the engine as
  its other tests do, where it built a `Driver` and ran learn's audio side by
  hand.
- `hapto-standalone`'s `App::with_endpoint` offers other apps, such as a DAW,
  a MIDI 2.0 endpoint of the app's own. `Endpoint` describes it, and the
  plugin fills in what the author leaves out: its name, product instance id,
  device identity and function block. A DAW plays the plugin through it,
  reads the plugin's MIDI there and reaches its MIDI-CI replies. It needs
  Windows MIDI Services on Windows 11 25H2 or later, or macOS 15 or later, and
  the app runs without it elsewhere. A second copy of the app offers an
  endpoint of its own, and the copies leave each other's endpoints out. What
  the author gives that the endpoint can't declare panics as the app starts,
  with what to change. The MIDI probe offers one.
- `hapto-midi-devices`' `VirtualEndpoint` makes the app's own UMP endpoint
  from an `EndpointInfo`, with its `FunctionBlock`s, each with a UI hint of
  its own, and returns an `EndpointError` where it can't. Its input and output
  open as a device's do, it replies to UMP Stream messages, it sends MIDI 2.0
  alone, and every list leaves it out. `EndpointInfo::check` checks a
  description against the specifications' limits, and `endpoint_devices`
  finds the devices of another app's endpoint by its product instance id. On
  macOS it is made on the main thread alone, and a call on another thread
  returns an error that says so.
- `hapto_midi::Poly::tracker` lends the `NoteTracker` that follows the voices'
  notes, to read. `Poly::notes` lists a note through its release, so a page's
  keyboard lit from it kept a key lit after it came up. A plugin now reads
  `is_key_down` or `is_held` on the tracker's notes.
- `cargo hapto --version` and `cargo hapto info` name the commit that the
  command was built from, as `0.1.0 (1a2b3c4 2026-12-13)`, when it was built in
  a Hapto checkout. Every build has the same version until Hapto's crates are
  published, so an old install read the same as a new one.
- MIDI 2.0 and MIDI out in Audio Units. While it is initialized, the component
  reports MIDI 2.0 to a host that set MIDI 2.0 as its own protocol, so the
  processor receives that host's MIDI 2.0 event lists as they were sent, with
  their per-note controllers and note attributes. It reports MIDI 1.0, which the
  engine upgrades as before, to any other host. A plugin that sends MIDI offers
  a MIDI output, and its MIDI out reaches the host through
  `kAudioUnitProperty_MIDIOutputEventListCallback`, in the host's protocol, or
  `kAudioUnitProperty_MIDIOutputCallback`, as MIDI 1.0 bytes. For a plugin that
  names a MIDI-CI identity and takes MIDI, the engine replies to MIDI-CI through
  them while the host has set one, from a plugin that sends no MIDI of its own
  too, with at most 96 packets of replies in a render. On macOS 26.3,
  AudioToolbox passes at most about 128 messages of a render from a component
  that it loads out of process and drops the rest, so a plugin that sends more
  in one render loses them there. `hapto_host::au::TestHost` has
  `set_host_protocol`, `midi_protocol`, `midi_list`, `record_midi_out` and
  `midi_out`, with `MidiProtocol`, `MidiOutCallback` and `MidiOut`.
- `hapto_params::AudioParams::edit` writes one of the processor's own parameters
  from the audio thread, as JUCE's `setValueNotifyingHost` does from
  `processBlock`, and the host hears it at the next tick as one gesture for each
  burst, which ends about a second after the last value
  (`hapto_params::RELAY_IDLE_TICKS`). It takes a typed parameter or an id, in
  real units. `AudioParams::sync` writes one that the host shows and doesn't
  record, for a change that follows from MIDI that the host records itself.
- `hapto_learn::Config::tell_host`, off by default, has the host hear what a
  learned controller writes to a parameter as such an edit, and
  `Learn::set_tell_host` changes it later. The host hears none of a burst while
  the user holds the parameter, and nothing of a write that a later one
  replaced. In VST3 these are `beginEdit`, `performEdit` and `endEdit`, and in
  the C interface the host's edit callbacks. While the host hears a burst of a
  parameter, the VST3 exporter and the C interface ignore the host's writes of
  it, because their hosts send each told value back.
- A parameter's own text. `FloatDecl::with_format` and `with_parse`, and the
  derive's `format = ...` and `parse = ...`, give a float a format,
  `fn(f32) -> String`, and a parse, `fn(&str) -> Option<f32>`, as JUCE's
  `stringFromValue` and `valueFromString` do, and `ParamDecl` has the same two
  for a table. `ParamDecl::format_real` and `parse_real` call them, so every
  host's text, the C interface and the page's `text` and `enter` use them. The
  text comes before the unit, which a host shows beside it. A bool and a choice
  keep their labels, so the derive's option on one fails `cargo check`, and a
  table's bool or choice with a format or a parse is refused with
  `DeclError::TextNotContinuous`. A unit that the format's text already ends
  with is refused with `DeclError::UnitInText`. `hapto_params::text` has
  `hertz`, `milliseconds` and `decibels`, each with its parse, and
  `hapto_midi` has `key_name` and `parse_key_name`. The Audio Units test host
  has `text` and `parse`.
- `hapto-ci`: a new core crate that reads and writes every MIDI-CI v1.2
  message, from Discovery to Property Exchange and Process Inquiry. A
  `Message` holds the header's fields and a `Body` with a variant for each
  message, and `Message::check_rules` reports the rules of MIDI-CI that a
  message breaks. Reading allocates nothing, and the crate builds without
  `std`. A `Responder` replies to management and Profile Configuration for
  a `Device`, an `Initiator` finds devices and sends them inquiries and
  requests, and `conformance::run` checks a device's management and Profile
  Configuration against MIDI-CI's rules, all behind an `alloc` feature that
  is on by default.
- MIDI-CI in the C interface. A plugin that names an identity through
  `Plugin::MIDI_CI` and takes MIDI offers its profiles through
  `Plugin::profiles`, `set_profile`, `profile_details` and `profile_data`,
  and its processor receives each change through `Processor::profile` at the
  start of the next block. In a block whose caller sets the new
  `HAPTO_MIDI_CI` flag, the engine replies to MIDI-CI for the plugin, takes
  MIDI-CI out of the block, and makes room for the replies in a plugin that
  sends no MIDI of its own. The JUCE adapter sets the flag as Audio Units.
  `midi_ci!` writes the identity from the `midi-ci` key of
  `[package.metadata.hapto]`, and `hapto_host::ci` re-exports `hapto-ci`. The
  MIDI probe offers the Orchestral Articulation Profile.
- The dev host's MIDI-CI tab, an initiator on `hapto-ci` that sends MIDI-CI
  to the plugin that the dev host plays through the C interface. It discovers
  the plugin, lists its profiles with buttons to turn each on and off and to
  read its channels, runs the conformance suite from a thread of its own, and
  logs its messages and the plugin's replies, decoded. None of the plugin's
  MIDI-CI goes to the computer's devices until the dev host sends each reply
  to the output paired with its input, as the app does. The C header gains
  `HAPTO_MIDI_CI_EVENTS`, the most packets that MIDI-CI's replies take in
  `midi_out` beside `HAPTO_MAX_EVENTS`. The
  dev host and the JUCE adapter now give `midi_out` room for both. A caller
  of the C interface that sets `HAPTO_MIDI_CI` gives `midi_out` room for
  `HAPTO_MIDI_CI_EVENTS` packets beside the room for the plugin's own MIDI.
  The engine holds a processor to its own room beside the replies', so what
  it sends past that room is dropped, and a SysEx from `MidiOut::send` is
  dropped whole.
- `hapto-ci`'s responder reports a profile that stays on with another number
  of channels with a Profile Enabled Report, and `Config::max_reply` limits
  the size of a reply.
- MIDI-CI in the standalone app. For a plugin that names an identity and
  takes MIDI, the app pairs each open input with its output and opens that
  output, even when the plugin sends no MIDI of its own or the outputs'
  filter passes none. On WinMM, which lets one app at a time open a device,
  the app then holds that output from other apps, such as a DAW. The engine
  replies to MIDI-CI for the plugin, and the app sends each reply to the
  output that pairs with the input that the inquiry came on, and each message
  to the broadcast MUID, such as a report that a profile turned on, to every
  paired output. A line says where each input's replies go.
- `hapto_standalone::App::with_midi_ci_outputs` takes a filter of the
  outputs that pair with open inputs, which passes every one by default. The
  app doesn't open an output that the filter refuses as a pair, and sends it
  none of MIDI-CI's replies, even when the outputs' filter opens it for the
  plugin's own MIDI. The input's MIDI-CI still doesn't reach the processor,
  and the line says why its replies go nowhere.
- Property Exchange in `hapto-ci`, behind a new `pe` feature that needs an
  allocator but not `std`. A `Responder` whose `Config::property_exchange` is
  set serves ResourceList, DeviceInfo and ChannelList, chunked to each
  initiator's largest SysEx, and sends a subscriber of ChannelList a notify
  when the list changes. `Initiator::get`, `set`, `subscribe` and
  `end_subscription` send requests, and `Initiator::property_events` hands out
  each reply, decoded, with zlib inflated up to a cap, as a `PropertyEvent`.
  Both take the time through `set_time`. The conformance suite checks a
  device's Property Exchange, and its resources against their published
  schemas. The `property` module has `Chunks`, Mcoded7, the status codes, and
  with `pe` the `Header` and the `Encoding` of a message.
- A plugin that names a MIDI-CI identity serves Property Exchange's
  ResourceList, DeviceInfo from its `PluginInfo`, and ChannelList from its
  profiles, with no code of its own, through the C interface and the
  standalone app. The dev host's MIDI-CI tab lists those resources, gets
  each one and shows its data, and starts and ends a subscription.
- The standalone exporter can reply to MIDI-CI for an app with several MIDI
  ports. `StandaloneBlock::with_midi_ci` names the port of each packet and
  turns the engine's replies on, and `StandaloneAudio::process_routed` passes
  the app a `Sent`. Its `replies` gives each run of replies with a `ReplyTo`,
  which names the port that the run goes to, or every port, and its `own`
  gives the plugin's own MIDI. `StandaloneBlock` has the public fields `ports`
  and `midi_ci`.
- `hapto-midi-devices` names the slot of each packet's input and sends to one
  output. `InputsReader::read_with_slots` passes the `InputSlot` of each run of
  packets that it reads, `OutputsWriter::write_to` hands a block to the
  output in one `OutputSlot`, and `Inputs` and `Outputs` have `slot` and
  `device`. `Device::pair_among` finds the other direction of a device's port:
  the same port in the system's list, then a device of the same name, then
  WinMM's numbered `MIDIIN2` and `MIDIOUT2` names.
- `hapto_ci::profiles`, a module for each published MIDI-CI profile with its
  ID, its details replies and its Profile Specific Data as types that read and
  write: the Piano Profile's details and velocity curve, the Orchestral
  Articulation Profile's two details replies, the Default Drum Note Map's
  details and its tables of names, pans and sounds that mute each other, MPE's
  details and channel response, the Drawbar Organ's details, the Default
  Control Change Mapping's reset values, and the IDs of the Rotary Speaker and
  both General MIDI 2 profiles. `profiles::Channels` is the reply to details
  target 0x00, and `hapto_ci::level` names the levels of the common rules. The
  types read without allocating and need no `alloc` feature. The responder
  sends a NAK in reply to a target 0x00 inquiry whose count is past 14 bits.
- The VST3 exporter lists what a plugin's MIDI-CI profiles bring to VST3's own
  interfaces, because a VST3 host handles MIDI-CI for its plugins and VST3
  lists no profiles. Once a plugin offers the Orchestral Articulation
  Profile, the Piano Profile, the Drawbar Organ Profile or the Rotary Speaker
  Profile, on or off, the exporter lists the items that the profile claims
  among the plugin's articulations, `note_controllers` and
  `registered_controllers` only on the channels where an offer of the
  profile is on. Each is a single-channel profile, offered at a channel.
  Where the Orchestral Articulation Profile is on, the note expressions also
  list the note-on attribute type of each classification that the plugin
  plays, in 65,535 steps, and the component reads a note-on's attribute from
  a note expression's value as well as from an integer one. A change that
  moves an item restarts the component once, with the flags of the lists
  that it moved: `RESTART_NOTE_EXPRESSIONS`, `RESTART_ARTICULATIONS` (which
  adds `kKeyswitchChanged`) or `RESTART_CONTROLLERS`, as the VST3 test host
  names them. Any other profile lists nothing, and a plugin whose offers
  claim no item lists what it did before. So the MIDI probe, which offers
  the Orchestral Articulation Profile on channel 1, lists its articulations
  there alone.
- The VST3 test host has `note_expression_types` and `articulation_table`,
  which read what a host sees of a plugin's note expressions and orchestral
  articulations on a channel of an event bus.
- The dev host plays the computer's MIDI devices into the plugin as the app
  opens them, and sends the plugin's MIDI out to them. In VST3 it sends MIDI
  as a host does, with notes as events, controllers, channel pressure and the
  pitch bend as the parameters that the plugin's MIDI mapping names, and SysEx
  as data events, and it turns the plugin's events back into MIDI. The C
  interface gets the devices' MIDI as the app hands it over. The MIDI tab
  switches each device on or off and rescans the list, and the session keeps
  each switch that differs from the plugin's filter. Activity shows each
  message in and out, and how many the format dropped.
- Each test host's audio side has a `process_midi` that plays a block with
  MIDI in and out. The VST3 test host's translates UMP as a VST3 host does,
  with the exporter's own conversions, and the C interface test host's passes
  UMP as it is.
- `hapto_midi_devices::Devices::rescan` reads the system's list of MIDI
  devices at once.
- `hapto_host::Handoff` hands a plugin's processor a value while the processor
  plays, such as a sample or an impulse response that a worker thread loaded.
  `Parts::handoff` makes one, its `send` hands over a value from any thread but
  audio, and each activation's processor takes the newest from a
  `HandoffReceiver`. The audio thread never frees a value. Hapto frees one that
  was replaced at the plugin's next tick. A value outlives the activation, so a
  change of block size doesn't lose it, and `clear` drops one that was built for
  another sample rate.
- `hapto_host::cabi_test_host!` makes a C interface test host whose instance
  comes from the table that `export_cabi!` answers for the plugin, as the JUCE
  adapter makes it, where `cabi::TestHost::new` binds every plugin to its
  thread. The `juce_settings` test that `cargo hapto juce` writes makes one
  instance with it, so a `Send` plugin that the C interface refuses fails that
  test.
- `cargo hapto info` checks the tools and libraries that building and running
  a plugin need, and says what to install for each one that is missing, too
  old or unusable, as `tauri info` does for a Tauri app. Everywhere it checks
  Rust, the tools that Rust links with, Node and npm. It checks the WebView2
  Runtime on Windows, and the macOS version and Rust's two macOS targets on
  macOS. On Linux it checks pkg-config and the libraries that the app and the
  page's helper build with, and names each one's Debian and Ubuntu package and
  the `apt install` line of them. It fails when something that Hapto needs is
  missing, too old or unusable. The pluginval that `validate` runs and the
  libraries of `hapto-standalone`'s `pipewire` feature are optional.
- A user can teach a plugin which controller is its sustain pedal, because foot
  pedals send different ones. The plugin names each controller that the user may
  replace with another one in `Plugin::REMAPS`, as
  `hapto_learn::Remap::new("sustain", 64)`. Its processor then reads the other
  one as 64, at its frame and at full resolution. The page shows and teaches it
  with `useRemap("sustain")`, whose key the bindings type, and `mockWebView`
  takes `remaps`. A remap is one of learn's targets, so a project saves its
  controller. `Learn::played_by` returns what plays it, `Learn::set_reversed`
  reverses it, and `Learn::reset` gives it its own controller back.
- A plugin can keep some controllers working beside its user's learned
  mappings, as a profile such as the Piano Profile requires. It names them, by
  group and channel, in `Plugin::shared_controllers`, which adds them to a
  `hapto_learn::SharedControllers` and names none by default. The engine reads
  the list at creation and at each tick, so it can follow a profile as it
  turns on and off. A shared controller stays in the block while it moves a
  mapping, even while learn is exclusive, and while learn captures it. A
  remap's own shared controller still plays the remap beside the one that the
  user taught it, and a shared controller that plays a remap on another
  controller is followed by a copy as the remap's own controller, so it plays
  both. `Learn::set_shared` sets the list without the engine, and
  `Driver::read_shared_controllers` reads a plugin's in a test with no host.
- `useParam` and `useRemap` have `cancelLearning`, which stops learn waiting for
  a controller and keeps the present one. Choosing Learn in a parameter's menu
  while it's checked does the same.
- `hapto_ump::EventList::retain_mut` keeps some of a list's events and changes
  them in place, as `Vec::retain_mut` does.
- A page can name the controller that drives a parameter. `useParam`'s result
  has `controller`, such as "CC 20 on channel 2", which is undefined while no
  controller drives the parameter, and a parameter's state in `mockWebView`
  takes one. `hapto_learn`'s `Source` and `Control` implement `Display`, which
  makes the name. Forget in a parameter's menu names the controller too,
  unless the plugin sets the label through `Page::with_learn_texts`. The
  example gain's page shows the controller beside its Learn button.
- `hapto_params::Value::set_if_changed` writes a value only if it differs from
  the one held, so a plugin that refreshes its page's values at each tick sends
  the page only what changed. An equal value moves no change count and records
  no undo step.
- `hapto_host::ValueFields::new` makes a struct of page values whose types all
  implement `Default`, as `PanelValues::new(parts.set())`.
- `hapto_params::LiveValue` shows a page what the plugin's processor is doing,
  such as a level or the keys held down. The plugin holds it in its struct of
  values and gives each activation's processor a `LiveWriter`, whose write never
  waits, locks, allocates or frees. `write` sends the newest value, `merge`
  combines those written between two ticks, and `write_max` sends the largest of
  them, so a level meter loses no peak. The page reads it with `useValue`, whose
  result then has no `set`, because the bindings declare the key `readonly`. It
  goes back to its resting value, such as silence, once the host deactivates the
  plugin or runs no block for half a second. `hapto_bridge` has
  `BoundValues::live_value`, and `@hapto/page` has the type
  `UseLiveValueResult`. The example gain's page has a level meter.
- `@hapto/page` has `useFalling(level, rate)`, which lets a meter rise at once
  and fall gradually.
- `hapto_audio::Audio::peaks` returns each channel's peak, for a level meter.
- `hapto_host::MidiSender`, which a plugin gets from `Parts::midi_sender`,
  sends MIDI to the plugin's own processor, so a keyboard on its page plays
  notes. The processor reads them in `block.midi`, at frame 0 of the next block
  and ahead of the host's own MIDI, in every format. MIDI learn doesn't read
  them, and the host doesn't record them. Each packet's origin is
  `hapto_ump::Origin::Plugin`, which tells it from the host's.
  `Driver::sent_midi` takes what was sent, for a test with no host.
- `hapto_midi::NoteOff::new` makes a note-off from a key and a velocity.
- `hapto_learn::Config::exclusive` keeps a learned controller out of the MIDI
  that the plugin reads. With it on, an expression pedal that a piano's user
  taught to the output level no longer moves the expression too. Learn removes
  from the block each message that drives a target, and each that it captures
  while a target is armed. A note-off still reaches the plugin, and so do a
  footswitch that comes up to 0 (controllers 64 to 69) and a channel mode
  message (120 to 127). It's off by default.
- A plugin declares the orchestral articulations that it plays on each channel
  through `Plugin::articulations`, as a `hapto_midi::Articulations` of
  variations by `Classification` and subclass, and may change them at run
  time. The VST3 exporter reads them at creation and at each tick, and its
  host reads them through VST3's articulation info, with a restart when they
  change. The VST3 test host gains `RESTART_ARTICULATIONS`, and the MIDI probe
  gains a parameter that picks which of two sets it offers.
- `hapto-midi`'s `controller::per_note_name` and `controller::per_note_default`
  give each registered per-note controller that MIDI 2.0 defines its name and
  the value it rests at, the piano profile's key, hammer and damper positions
  included.
- MIDI learn and a menu on every control that a page makes with
  `useControl`, and a plugin's only code for either is `parts.midi_learn` in
  `new`. `useParam`'s result has `learn`, `learnController()`,
  `forgetController()`, `openMenu(x, y, items)` and `listMenu()`, and
  `useControl` opens the parameter's menu at a right-click, with the page's
  own `options.menu`. The menu has Learn and Forget while learn can drive the
  parameter, then the page's items. It is the host's own menu where a VST3
  host offers one through `IComponentHandler3`, with the host's items, and the
  system's menu elsewhere, Win32's on Windows, AppKit's on macOS and GTK's on
  Linux. A page that draws its own menu reads the same items from
  `listMenu()`, and `Page::with_learn_texts` sets the labels of Learn and
  Forget. `hapto_host::ParentWindow` gives the host's menus (`host_menus`) and
  the system's (`system_menu`), each parameter's menu is a `ContextMenu`, and
  `hapto_host::MenuItem` is its item. `EditorParts::with_learn` and
  `Driver::with_learn` reach the plugin's learn, and return `None` while
  learn is borrowed, and `EditorParts::has_learn` says whether learn is on.
  `hapto_bridge` has `Learning`, `MenuCall`, `MenuChoice`, `MenuList` and
  `MenuItem`, with `Dispatcher::with_learning` and `with_menus`, and
  `mockWebView` takes `menu` and `listMenu`. A parameter declared with
  `learnable = false` (`with_learnable(false)`, `ParamDecl::learnable`) is no
  learn target, so its menu has no Learn or Forget, its state's learn is
  `unavailable`, and learn refuses it with `LearnError::NotLearnable`.
  `Learn::is_target` says which parameters learn takes. The example gain
  drops its learn command, its learn value and its idle.
- `@hapto/page/mocks`, a fake of a plugin's window for a test of a page's
  components, as Tauri's `@tauri-apps/api/mocks` fakes its IPC.
  `mockWebView({ params, values, invoke })` sends the page a snapshot of those
  parameters and values in reply to its `ready`, and replies to each command
  with what `invoke` returns, as the callback of Tauri's `mockIPC` does. It
  returns the fake's end, whose `param` and `value` send the page a
  parameter's state and a value, and whose `received` records what the page
  sends. `clearMocks()` closes the window's client,
  leaving its commands in flight unsettled, so the next test starts with a new
  client. The example gain's page has component tests on it.
- Long work as async commands, as Tauri has them. An `async fn` in the
  `#[hapto_host::commands]` block runs on a tokio runtime of two workers that
  Hapto starts once per plugin binary (`hapto_host::async_runtime`, with `spawn`
  and `spawn_blocking`, which runs at most eight pieces of work at once and
  queues the rest). Once the runtime starts, the plugin's file stays in use
  until the host exits, as it does once an editor has opened. An async command
  takes a `PluginHandle<Self>` in place of `self`, whose `with` runs a closure
  with the plugin at its next tick and whose `post` sends one with nothing to
  wait for, and a thread of the plugin's own keeps one from its parts
  (`PluginHandle::of`). A command that takes a
  `hapto_host::ipc::Channel<T>` streams messages to the page, which passes `new
  Channel<T>()` from `@hapto/page`. Once the page is gone, a send succeeds and
  drops the message, as Tauri's does, and `Channel::is_closed` says so for a
  stream. The end of an instance aborts its async commands. `Driver::call` calls
  a command in a test, an async one included, and fails the test with a panic
  that names a command that hasn't ended within ten seconds. `Driver::messages`
  takes what its channels sent, and `Driver::run_posted` runs the closures that
  a test's plugin sent.
- `hapto-params`: parameters declared once and checked by a builder, with one
  atomic store per parameter in real units. Every write snaps to the parameter's
  kind, never stores a non-finite value, and names its origin, which alone
  decides whether the host is told, a gesture opens, undo records and surfaces
  show it. Gestures nest and count, a program write is an edit or a sync, and
  change counters, watches and the host event drain carry changes. A parameter's
  value and origin share one atomic word, and `ParamSet::read` and
  `Value::read` return a `Reading`: the count, the value and the origin taken
  together, as `AudioParams` does on the audio thread. Plain values and lists
  hold state that is not a parameter.
- `hapto-params`: typed parameters. A `Float`, a `Bool` or a `Choice<E>`
  carries its store and reads with `get`, on any thread, as an `f32`, a `bool`
  or the plugin's own enum. `ParamSet::bind` makes one by key and checks it
  against its declaration once, refusing a missing key, another kind or a
  choice whose labels are not the enum's. `UiParams::write`, `begin`,
  `is_open`, `shown`, `would_change` and `Edit::write` take a typed parameter
  with a value of its type, or a `ParamId` with an `f32`; `Gesture::id` is
  `None` for a parameter made at run time. `Changes` asks once per block
  whether any of the parameters it is given moved.
- `hapto-params`: parameters declared where they are held. A struct
  implements `Params`, whose `declare` adds each parameter through a
  `Declarer`; a typed declaration, `FloatDecl`, `BoolDecl` or `ChoiceDecl<E>`,
  hands back its kind of parameter, so a field of another kind does not
  compile. `checked`, a `const fn`, refuses a bad key, group, choice labels,
  range or default while compiling. `ParamSet::declare` builds the set and
  returns the first declaration it refused, such as a key two parameters
  share. A typed declaration refuses a default outside its range, where a
  `ParamDecl` snaps it. `Declarer::extend` declares a plain table.
- `hapto-params`: `#[derive(Params)]`, under the `derive` feature, writes a
  struct's `declare` from a `#[param(...)]` mark on each field: the
  declaration's arguments, then `name = value` options and lone-word flags,
  with the kind taken from the field's type through `Declared`. A field with
  no mark declares a struct of parameters. Each declaration is checked while
  compiling, and so is a key two fields of the struct share: `cargo check`
  reports it on the mark. The example gain derives its parameters.
- `hapto-params`: `#[derive(Choices)]`, under the same feature, writes a
  choice's enum: its labels and both mappings, in the order of the variants.
  A label is the variant's name unless a `#[choice("...")]` mark gives one. A
  written discriminant must be the variant's position, and a label no choice
  could have is refused: `cargo check` reports either on the author's line.
  The example gain's `Mode` derives it.
- `hapto-undo`: an undo history that polls once per tick. One gesture is one
  step, transactions group steps, and host automation, restores and learned
  writes never record. A restore clears the history, and the history is bounded
  by the bytes its steps keep alive. `undo`, `redo` and `jump` return false
  when there is nothing to replay, or when a restore stops the walk, which
  clears the history. Enrolling a value or a list does not tick, unlike
  enrolling a parameter, so another value's writes on either side of it
  coalesce into one step.
- `hapto-session`: saved state beyond parameters, one keyed section per
  participant. A restore stores every section at once and applies on a later
  tick; a participant whose apply fails or panics keeps its saved section, and
  sections no participant claims are saved back. A participant held up by its
  own borrow is captured at the next tick, and one whose apply panicked is
  faulted until an apply succeeds. A capture nested too deep, or too large for
  the saved block to load back, is refused and the previous one kept, whether
  the participant registered before the saved state was made or after.
- `hapto-learn`: MIDI learn over MIDI 2.0 packets, with MIDI 1.0 upgraded to
  them. Arm a target, move a controller, and the mapping drives the target from
  the audio thread through a published snapshot that never waits, locks or
  frees. Notes, NRPNs, 14-bit controller pairs, curves, reservations and a saved
  `midiLearn` section. Half of a 14-bit pair waits at least a UI tick and a
  whole audio block for its other half. `Mapping` and `Config` are
  `non_exhaustive`, built with `Mapping::new`, `with_curve` and `as_coarse`.
  `arm`, `map`, `unmap`, `mapping` and `key` take anything `ToTarget`: a
  `TargetId`, a `ParamId`, a `CustomId` or a typed parameter. A parameter made
  at run time is a target of its own, `TargetId::RunTime`, named by an opaque
  `RunTimeId`.
- `hapto-midi`: MIDI in musicians' terms. `Decoder` reads a block's MIDI 2.0
  packets into `Message`s: notes with a `NoteId` from note-on until the voice
  ends, their own messages naming their `NoteKey`, which names the key alone
  where no host named the note, controllers, bend and its range, pressure,
  programs with their bank, and SysEx joined whole, up to 8,192 bytes. Values
  from 0 to 1 are `f32`, values with a centre `Centred`, and `Key`, `Group`,
  `Channel` and `Program` show as musicians count them. `Key::new` is none
  past 127, `Key::from_wire` masks a packet's byte, and a pitch of NaN goes
  out as the key's own and a velocity of NaN as MIDI 1.0's 64. Decoding
  allocates nothing; `Midi::dropped` counts what a block lost apart: messages,
  whole SysEx, and notes a full table gave up. A `Controller<T>` is read
  typed and sent: `controller::PAN` as `Centred`, `controller::SUSTAIN` as a
  `Pedal`, which keeps half pedal, and a plugin's own with a value type of
  its own by `ControllerValue`; `controller::number` keeps the plain
  numbers. `Controller::read_channel` reads a value with the group and
  channel it came on, for a `PerChannel`, which keeps a value for each of the
  256. `packets_of` turns messages into the packets they go out as, for a
  test or a tool to hand a host. `NoteOn::with_key` moves a note, its own
  pitch with it, and `NoteOn::with_id` with `NoteId::own` names a note a
  plugin sends beside the host's. `NoteOn::off` is the one way to make a
  `NoteOff`, which keeps a note-off's attribute, and `NoteKey::new` makes a
  key's.
- `hapto-midi`: an instrument's voices. `Poly` gives each note one of a
  plugin's `Voice`s, and `self.voices.play(block.audio, block.midi)` plays a
  block's audio and MIDI with them, so the block's `midi_out` stays in hand,
  cut at each message, answering `Status::Sleep` once none sounds; `handle`
  and `render` do the two halves inside a loop over spans. `Spans` and `Span`
  are hapto-midi's now, and `Status` hapto-audio's, both re-exported where
  they were. `reset`, for a processor's reset, frees every voice and lets go
  of the bends, a key's per-note bend among them, the pressures and pedals a
  performance left, and keeps the ranges, tunings, zones and other
  controllers a sender set once, a key's other per-note controllers among
  them. Notes are named by id on their key, a host's id used again names
  its newest note, a key may sound twice, a voice is taken idle first, then
  released, then held by a pedal alone, then the oldest, a key the sostenuto
  pedal holds rings on when struck again, and controllers 120 to 127 act as
  MIDI 1.0 defines them. A voice renders by its note's `Expression`: its
  pitch from its key in equal temperament, or its own, with every bend, range
  and tuning added, its pressure, timbre, pan and damper, which follows half
  pedal, and any controller with `get`, the note's own before its channel's.
  Per-note controllers belong to the key, as MIDI 2.0 keeps them, but for a
  note its host names, and one that names no note reaches every note on its
  key that per-note management hasn't detached. A note's pressure stays with
  it, so the key's next note starts unpressed, and a pitch its note-on
  carries beats its key's. It renders into a `VoiceAudio`, the span's audio
  in the processor's layout, whose frames place a mono voice by its pan at
  constant power, so a centred note is at -3 dB on each side and keeps its
  loudness as it moves. `Voice`, `Poly` and `VoiceAudio` are for `StereoOut`
  unless they name another layout, so a stereo voice is `impl Voice for
  Sine`. A voice resets in `start` everything its sound depends on, since one
  that went quiet still renders to the end of its span.
  `Poly::with_mpe` turns MPE on: a lower zone of 15 member channels, moved by
  an MPE Configuration Message, which releases the notes on the zones it
  changes and returns a channel that joins or leaves a zone to rest, at a
  bend range of 2 once it is in none. A member's note is bent by its
  master's channel and by its own until its note-off or a zone change ends
  it, and held by its master's pedals, and a bend range sent on one member is
  set for its whole zone.
- `hapto-midi`: `NoteTracker`, which follows notes by `Poly`'s rules for a
  plugin that doesn't use its voices, such as a mono synth, an arpeggiator, an
  engine with voices of its own or a piano. `handle` takes each message, and
  reports a `NoteEvent` when a note starts, when its key comes up under a pedal
  that holds it, when it is released, and when it is cut off. `held` lists the
  notes held, oldest first, so a mono synth plays the newest or the lowest. A
  `TrackedNote` gives its `Expression`, and a `TrackedId` names it as a host's
  note id can't, because a host may use one again. A released note stays
  tracked until `retain` drops it or a new note takes its place. `dampers`
  returns the damper of every key, with a note or without, for strings that
  ring in sympathy.
- `hapto-host`: `play::Play`, under `test-host`, plays an instrument in a test
  with no host: MIDI 1.0's bytes through a host's upgrade, MIDI 2.0's
  messages and notes named as VST3 names them, at any block sizes, into a
  `Sound`. `test-host` now turns on `standalone`, which `Play` plays through.
  `Play` keeps the packets at one frame in the order they were sent, where
  the VST3 exporter puts a frame's note-offs before its controllers.
- `examples/synth`: a polyphonic synth on `Poly`, as a VST3 module and an app
  of its own, whose tests hold a phrase to one sound in every form that
  `Play` sends it and at every block size. It, the MIDI probe and the instrument
  template end every note in their processor's reset.
- `hapto-midi-devices`: the computer's MIDI devices as UMP, for an app that runs
  a plugin with no host. A device is named by an id that survives the system's
  renumbering, the list's changes are told at the main thread's tick, and each
  input open is read on the system's thread into a ring that never waits, locks
  or allocates, then into each block at the frames its messages came at. Every
  device is merged on group 1, as a host hands a plugin its MIDI, each upgraded
  to MIDI 2.0 with a translation of its own, and a SysEx from a device that
  sends no faster than the app reads reaches a block whole.
  `Outputs` opens devices to send to, and `OutputsWriter` hands each block's
  MIDI to them from the audio thread, where a thread of each output's own
  downgrades each message to MIDI 1.0 and sends it at its frame's time. A
  device's close, or a loss in its ring, ends the notes and pedals it held,
  in both directions, and an output's close never waits more than about a
  second on a device stuck in its driver. The public types are `Send` and
  `Sync` alike on every system. WinMM is its backend on Windows, ALSA's
  sequencer on Linux, and CoreMIDI on macOS. On Linux and macOS, a MIDI 2.0
  device's packets come in as the device sent them, on its own groups.
- `hapto-midi-devices`: on Windows, a list can read through Windows MIDI
  Services on Windows 11 25H2 and later, where the PC has the service's API.
  `MidiApi` names the APIs, `Devices::api` returns the API that a list reads
  through, and `Devices::with_api` reads through the API that an app asks for,
  or returns an `ApiError` that says why it can't. `hapto-standalone`'s
  `App::with_midi_api` sets it for an app, so an app can stay on WinMM. A list
  through Windows MIDI Services holds a MIDI 1.0 endpoint once for each cable
  in each direction, named as WinMM names its ports, and a MIDI 2.0 endpoint
  once in each direction that it carries. Hapto ships no copy of Microsoft's
  DLL, so until Windows has the API, which Microsoft plans for 2027, an app
  reads through WinMM unless its author puts the DLL beside it.
- `hapto-midi-devices`: on Windows, an input that a list through Windows MIDI
  Services holds opens through it. An endpoint's inputs share one connection
  to it, and each message is placed at the service's timestamp. A MIDI 1.0
  cable's messages arrive on group 1, and a MIDI 2.0 endpoint's as they came.
  The ids of that list's devices start with `wms:`, so none is a WinMM
  device's. A refused open returns `OpenError::Gone` once the device has left,
  `InUse` when another app holds a device that takes one, and the new
  `Refused` otherwise. `set_app_name` names the app's session in the service,
  and the ALSA and CoreMIDI clients, and returns a `SetAppNameError` once the
  name is set or read. `hapto-standalone` sets it to the plugin's name, or to
  the one that `App::with_midi_name` gives.
- `hapto-midi-devices`: on Windows, an output that a list through Windows
  MIDI Services gave opens through it and shares its endpoint's connection. A
  MIDI 2.0 endpoint gets the plugin's MIDI 2.0 as it is, on each message's
  group, unless it negotiated the MIDI 1.0 protocol or its group terminal
  blocks declare it, and a MIDI 1.0 cable gets MIDI 1.0 on its own group. A
  close ends the output's notes on their groups. `ApiError::TimedOut` says
  that the service hadn't listed its devices after three seconds.
- `hapto-ump`: `EventList::retain` keeps only the events that a closure keeps,
  in place.
- `hapto-ump`: `MessageType::has_group` tells whether a packet of a type is on
  a group.
- `hapto-ump`: `Upgrade::reset` forgets what an upgrade holds, in place, for a
  new source.
- `hapto-ump`: Universal MIDI Packets: a fixed-capacity event list per block,
  the channel voice messages and 7-bit SysEx read from it and written back,
  SysEx joined back into messages by the specification's rules,
  the translation between MIDI 1.0 and MIDI 2.0, and MIDI 1.0's byte stream
  read into packets and written back.
- `hapto-host`: the `Plugin` and `Processor` traits and `PluginInfo`, and
  `SavedState`, the saved block as JSON, which names Hapto's frame version and
  the plugin's own schema version apart. A load keeps unknown parameter ids and
  top-level keys, migrates a block of an older plugin version or fails with the
  migration's reason, and refuses what is past fixed limits, a block that would
  save back past the size limit included; a setup past the block size limit is
  built for the limit. A plugin that is `Send` is lent to each main-thread call
  in turn, and a call that meets another thread's loan waits a bounded time
  before it is refused.
- `hapto-host`: Hapto builds each instance's parts. `Plugin::Params` names the
  struct that declares the parameters a host is shown; an exporter declares it,
  builds the set, the session and the saved state over it, and hands
  `Plugin::new` the parameters and the `Parts`, whose `ui` lends the handle an
  editor writes parameters through. A declaration refused fails the
  instance, with the reason in the fault report. `Parts::undo` and
  `Parts::midi_learn` turn undo and learn on, and return no `Result`: a
  mistake in the plugin's source, such as either turned on twice, panics with
  what to change, which refuses the instance. Hapto ticks the parts and the
  session before each `Plugin::idle` for the instance's life, so a plugin
  never ticks them, and `idle` holds only the plugin's own work. It ticks them
  before each
  activation too, so a project a host loads and plays at once, with no tick
  between, plays its saved session from the first block. With learn on, each
  activation takes learn's audio side and each block runs it over the block's
  MIDI before the processor, so a processor holds no part of learn and never
  calls it. A plugin declares its saved-state migration as
  `Plugin::SCHEMA_VERSION` and `Plugin::migrate`. `Parts::for_plugin` builds a
  plugin's parts with no host, for tests, which tick them and take learn's
  audio side through a `Driver`.
- `hapto-host`: a plain value saved with the session in one call.
  `Parts::saved_value` makes a value of any type serde can write and read,
  starting at a default, and keeps it saved under a key, as JSON; a project
  saved without the key loads the same default. A
  change is captured at the next tick, or at once by `Parts::sync`, and a load
  is captured once, by its apply.
- `hapto-host`: parameters made at run time. `Parts::declare` and `Parts::add`,
  and a `Maker` for a session participant, make a `Float`, `Bool` or
  `Choice<E>` while the plugin runs, under a scope, from the same declarations
  as listed ones: listed to no host, written through `Parts::ui`, undone and
  learned as listed ones are, and read by the audio thread in the block after
  a write. The saved block keeps them under `runTime`, by path, each with its
  learned mapping. A load writes none of them on the host's thread: one
  declared under a path it holds is born holding the saved value. Once the
  load's pass has finished, each one still held takes the load's mapping for
  its path, and one made before the load its value too. Two under one path,
  and a save with no room for them, are faults.
- `hapto-host`: `manifest_info!`, under the `manifest` feature, writes a
  plugin's `PluginInfo` from its manifest. `[package.metadata.hapto]` gives who
  the plugin is: its name, vendor, addresses, id, VST3 class id as a UUID, AU
  codes, category and features. The package's version and description are the
  plugin's, and the layouts and MIDI flags are written in Rust, as the macro's
  fields. It checks the table while compiling, each mistake reported on its
  line in the manifest, and refuses a field written in both places. Both
  examples declare theirs this way.
- The VST3 exporter (`export_vst3!`), for Windows, macOS and Linux, with its
  own main-thread timer. On Linux the timer runs on the run loop that the host
  passes the factory or `initialize`, or else on the run loop of an open
  editor's frame, and the view attaches to the host's X11 window.
- The C interface (`export_cabi!`) and its generated header, `include/hapto.h`,
  which asserts every struct's layout as Rust laid it out.
- One exporter core under both. The core catches every panic at the boundary,
  counts and reports faults, and flushes denormals around each block. It stages
  each piece of a block's channels in place, and a model of every way a host may
  hand its buffers checks that. Test hosts drive a plugin through either
  exporter, and answer a refused call with what the host was told.
- `hapto-host`: the host is told when state it does not list changed, so it
  counts the project as changed: a saved value, a session participant's
  section, a learned mapping, or an edit to a parameter made at run time. A
  tick tells it once, after the change is captured, and never for a load. The
  VST3 exporter calls `IComponentHandler2::setDirty`, which its test host
  records as `HostCall::Dirty`. The C interface passes `HAPTO_RESTART_STATE`
  to the restart callback, in a call of its own, and `HAPTO_ABI_VERSION` is
  now 2. The JUCE adapter passes it on as a change to state that is no
  parameter.
- `hapto-host`: a plugin's editor. `Plugin::editor` hands out an `Editor`,
  `None` by default, which the VST3 exporter opens in the host's window on
  Windows, Linux and macOS, as a resizable view that follows the host's scale;
  elsewhere it offers the host no view, and the host shows its own controls. The
  instance's timer ticks an open editor after `Plugin::idle`. An editor that
  fails to open is a fault with its reason, a panic in its `open`, its tick or
  its drop is a fault, an editor whose tick panicked is closed, and the host and
  the audio go on. `vst3::TestView` drives a view in tests, and attaches it to a
  `vst3::HiddenWindow`, which gives a real editor a window that is never shown
  and says what the editor left in it. On macOS the test host's windows are
  AppKit views, which it makes only on the main thread.
- `hapto-host`: on Windows and Linux, once an editor has opened, the plugin's
  module stays loaded until the process ends, so what the editor left with the
  host stays valid when the host unloads the module and loads it again. The
  plugin's file stays in use until the host exits. On Linux the module stays
  loaded from the host's first call, because a destructor that Rust's standard
  library registers on the host's threads would otherwise run after the host
  unloaded it.
- `hapto-bridge`: the page protocol, versioned, with its TypeScript generated
  from the Rust types and a check that the version moves when a message's shape
  does. Decoding refuses a position outside 0 to 1, from either side.
- `hapto-bridge`: the native side of the page protocol, `Dispatcher`, which a
  shell hands each message the page sends and ticks with the plugin. It answers
  every `ready`, `set`, `gestureEnd` and `setValue`, writes the page's drags
  through `UiParams` as a user's, stores the page's writes to the values a
  plugin binds in `BoundValues` as a user's, runs the commands a plugin adds to
  `Commands`, tells the page of every change to a parameter or a value at the
  tick, and drops and counts what it cannot read (`Refusals`). `end_session`
  ends a page session when the page goes away and the dispatcher stays.
- `hapto-bridge`: values a page shows and writes, state that is not a
  parameter. A plugin binds a `Value<T>` under a key with
  `BoundValues::value`; the snapshot carries it, a `value` message brings each
  change whatever made it, and a page's `setValue` that decodes to `T` is
  stored as the user's write, so undo records it.
- `hapto-webview`: a plugin's page in the host's window, on Windows, Linux and
  macOS. `Page` makes the editor from the page's files built into the plugin, a
  size, the values the page shows and writes (`Page::values`) and the commands
  the page may call. It is a WebView2 child window on Windows. On Linux it is a
  WebKitGTK view in a helper program, `hapto-webview-helper`, which the crate's
  `helper` feature builds. One helper shows every open page of a plugin in the
  host's process, each in a GTK plug inside its host window, so the host's
  process loads no GTK. There WebKitGTK draws the page in software unless
  `Page::with_hardware_acceleration` asks for the GPU. On macOS it is a
  WKWebView in the host's view and process, and each plugin's page keeps its
  storage in a WebKit data store of its own, which WebKit keeps per host. All
  three go through wry 0.57.4. The editor serves the files over a scheme of its
  own, keeps its data in the plugin's data folder on Windows and Linux, and
  joins the page to a `Dispatcher`. A debug build loads `HAPTO_PAGE_DEV_URL`
  when it is set, with or without the files built in; with neither,
  `into_editor` gives `None`. The WebView stays on the page. It navigates
  nowhere else, opens no new window, takes no message from another document and
  opens no file dropped on it. One that fails to start leaves nothing shown in
  the host's window. A command may run a dialog: the page's messages keep their
  order around it. Elsewhere `into_editor` gives `None`.
- `hapto-build` and `hapto_webview::include_page!`: a plugin's build script
  calls `hapto_build::embed_page()`, which lists every file of the crate's built
  page in `page/dist`, and `include_page!()` gives them to `Page::new`. The
  page's build names its files as it likes, and the next build embeds what
  `page/dist` holds then, after a file there is added, changed or removed. The
  editor serves a file whose name has a space or a letter outside ASCII, and
  images, fonts and WebAssembly with their content types. A plugin that `cargo
  hapto init` writes embeds its page in this way, so it has no `src/page.rs`,
  and its page keeps Vite's file names.
- `@hapto/page/vite`: the Vite plugin for a page in a plugin's editor. It gives
  the page a relative base, so that the page loads from the editor's scheme, a
  build target that every system's web view runs, and one React for the page
  and `@hapto/page`. A page that `cargo hapto init` writes has a config of this
  one plugin. The old config's target named Chromium alone. `cargo hapto dev`
  no longer lets Vite clear the terminal, which shows Cargo's errors too.
- `page`: `webviewTransport`, the transport of a page in a plugin's window.
- `page` and `hapto-webview`: the keyboard goes back to the host. After a
  click, a drag or a blur on a page in a plugin's window, the host's window
  gets the keyboard again unless a field, editable content, a `select` until
  a pick or a control marked `data-hapto-keys` has the focus, so the space
  bar reaches the host's transport.
- `page`: React hooks (`useParam`, `useValue`, `useEvent`, `useCommand`) over
  a pluggable transport, typed by the page's four maps. A held queue keeps the
  writes made before the native side answers and sends them in the order the
  page made them. A native message of the wrong shape fails the client
  visibly.
- `page`: `useParam`'s result is typed by the parameter's kind, with `on` and
  `setOn` for a bool and `choice`, `choices` and `setChoice` for a choice, and
  has `id`, `step(n)`, `reset()` and `enter(text)`, which the native side
  answers by the parameter's own step, default and units (`Kind::step_by`,
  `ParamDecl::parse_real`). `useControl` turns an element that the page draws
  into a control, with a drag, the keys, the wheel, a double-click to reset, a
  click to turn a switch over, and its ARIA attributes. The steps of a held key
  and of a run of wheel events are one gesture, so one undo step.
- `adapters/juce`: a generic JUCE adapter that builds any Hapto plugin as a JUCE
  plugin, through `hapto.h` and `hapto_add_juce_plugin`, for the formats JUCE
  builds. Checked as VST3 on Windows; CI builds VST3 and AU on macOS.
- `examples/gain`: a gain in dB with a bypass, a mode of three names, an
  undoable label saved with the plugin, and a gain MIDI learn can drive, as a
  VST3 module. Its page, a Vite and React app, shows a slider on the gain, a
  field for the label, which shows a load or an undo at once and drops an
  edit on Escape, a Learn button that arms MIDI learn on the gain and says
  where learn is, and the version, in the host's window on Windows, when it
  was built in. It runs standalone too, under `cargo hapto dev`.
  [docs/first-plugin.md](docs/first-plugin.md) walks through it.
- `examples/eq`: an EQ of six biquad bands and an output gain, as a VST3 module
  or a static library for the adapter.
- `examples/midi-probe`: a plugin that makes a host's MIDI heard, for checks by
  hand: a sine for each note on `Poly`, which its own pitch, bend, pressure,
  volume and pan move, the channel's bend, volume and sustain pedal, and every
  message sent back out as it came. It builds as a VST3 module, through the
  JUCE adapter, and as an app of its own on the computer's MIDI devices.
- `xtask`: `cargo xtask gen` writes every generated file, and CI fails when one
  drifts. `cargo xtask wrap` holds comments and docs to 80 columns.
- `cargo-hapto`: the plugin author's command, for a plugin crate in any
  workspace. `cargo hapto init` writes a new plugin crate, a gain with its page,
  a standalone binary and tests, with fresh ids, its Hapto crates from a
  checkout; `--kind instrument` writes an instrument instead, a sine for each
  note on `Poly` with a level and a bypass, whose tests play it at several
  block sizes. While bypassed its voices go on reading every message and the
  block is cleared, so a note-off or a pedal that comes then is not missed.
  `--no-page` leaves out either kind's page.
  `cargo hapto dev` runs the plugin's standalone binary with its page from
  Vite, and rebuilds and restarts it after each change to Rust with its saved
  block kept;
  `--host` runs it in the dev host. `cargo hapto serve` runs the page's dev
  server alone, for the debug bundle in a real host. `cargo hapto build` writes
  a plugin crate's page map, builds its page and the crate in release, lays out
  its VST3 bundle under `target/bundle/` and installs it, per user or for every
  user, on Windows, Linux and macOS. On Linux the bundle carries the page's
  helper beside the module. On macOS the module is one universal file for Apple
  silicon and Intel Macs, built for macOS 14, and the bundle is signed ad hoc.
  There `build` also lays out the plugin's Audio Units component beside the
  VST3 bundle, from the same module, with the `AudioComponents` entry read from
  a record in the module, and an install has macOS read its components again.
  Off Windows an install renames each new file over the old one, so a host that
  has the module loaded keeps running. An install removes what the new bundle
  lacks, and on Linux and macOS a refused `--install-system` prints the
  commands, run with `sudo`, that install the bundles. `cargo hapto validate`
  runs pluginval on the VST3 bundle as CI's validator lane does, with
  `--pluginval` taking pluginval's app on macOS, where `auval -strict` also
  checks the component, in process and out of process. The examples and the
  crates that `init` writes export Audio Units by default.
  `cargo hapto juce` writes the crate's settings for the JUCE adapter through a
  `juce_settings` test, which it adds the first time, and prints the CMake that
  builds it through JUCE, with the adapter beside the `hapto-host` that the
  crate builds against. `init` writes the crate with a `cabi` feature and no
  JUCE file. Each command's `--help` says its flags.
- `cargo hapto check` and the app's `--param-map <file>`: `cargo hapto` runs a
  plugin's standalone app to write the page's parameter map, so a plugin crate
  carries no test for the map. `cargo hapto dev` has the app write the map after
  each build. `cargo hapto build` builds the app in debug and has it write the
  map before the page's build, creating its folder when the page has none.
  `cargo hapto check` checks the map for a plugin's CI and writes nothing. A
  crate with a page needs a standalone binary, which `cargo hapto init` writes,
  and on Linux the app's build needs alsa-lib's headers.
- `hapto-host`: the standalone exporter, behind the `standalone` feature: a
  plugin driven by an app of its own with no host, through the same engine.
  With the feature, a fault's line goes to stderr on Windows too, the app's
  terminal.
- `hapto-standalone`: a plugin as an app of its own, on Windows, Linux and
  macOS, which a plugin crate's binary runs: its editor in a window, a test
  signal through it to the system's audio output, which it follows to a new
  default output, and its saved block kept between runs. A plugin that takes
  MIDI hears every MIDI input the computer has, merged as a host merges them,
  opened and closed as devices come and go, and a line names each, and one that
  sends MIDI sends it to the outputs its binary chooses, each message at its
  frame. `App` says in code, before the app runs, which devices open, a filter
  for each direction, every input and no output by default. A device that
  another app held is tried again each second, and lines say when a direction's
  filter passes no device and when MIDI was dropped. Its title counts the
  plugin's faults, and it keeps its saved block when its window closes, when its
  stdin closes and, on macOS, when the app menu's Quit ends it. On Linux its
  window is an X11 window, it plays through ALSA's default device, and its page
  runs in the helper beside its executable, which `cargo hapto dev` builds and
  puts there. On macOS its window is an AppKit window, and it plays through
  CoreAudio's default output. With the
  `pipewire` feature, it plays through PipeWire by default when PipeWire is
  running with an audio output, as a node named after the plugin, and the node
  follows the default output. `--audio`, or `App::with_audio` in code, chooses
  the audio system. `cargo hapto dev` passes `--audio` on, and with
  `--audio pipewire` it also builds the app with the feature. Its dev host
  (`cargo hapto dev --host`) runs the plugin through the VST3 exporter or the C
  interface in process, in a window of the plugin's own with a bar that names
  the format, and a settings window of what the host sees, a tab each, which
  switches between the two formats keeping the saved block. It changes the audio
  as a host does: the sample rate, of those the device takes, and the most
  frames a block holds, each by reactivating the plugin, blocks cut as the
  device asks, at the maximum, at random or at awkward lengths, and the test
  signal; it stops and starts processing. It lists the parameters as the host
  does, each with its kind and the MIDI learn mappings that name it, logs what
  the plugin tells the host and what the dev host does to the plugin, and shows
  the saved block and how its first load went. A block the plugin refused is
  kept for the next run rather than saved over.
- `hapto-host`: `vst3::TestView::attach` attaches a test host's view to any
  window of the caller's that gives a handle, and `vst3::ChildWindow` is a
  window inside one of the caller's for it, placed where a host wants the view.
  `vst3::HiddenWindow` gives its window handle. Both windows build on every
  system. They are Win32 windows on Windows, X11 windows on Linux and AppKit
  views on macOS. Their `new` returns `None` on a system that the test host
  makes no windows on, and on Linux when there is no X server. A child window's
  position and size are in the screen's pixels on Windows and Linux and in
  points on macOS, and `ChildWindow::units_per_logical_pixel` returns how many
  of those units make one logical pixel.
- `hapto-host`: `vst3::TestHost::fire_run_loop_timers` calls each timer on the
  test host's run loop once, as a host's loop does when a timer is due. On
  Linux the exporter's own timer is there.
- `hapto-host`: the Audio Units exporter, under the `au` feature on macOS.
  `export_au!` exports a plugin as an Audio Unit of version 2, whose type is
  `aufx`, `aumf` or `aumu` by its category and MIDI input, and refuses an
  effect with no layout that has inputs. It lists the parameters with their
  ranges, units, text and display curves, takes MIDI and SysEx, sends MIDI
  out, keeps the saved block in the class info, reads the state that the JUCE
  adapter's component saved, and offers the plugin's editor as a Cocoa view.
  With the `test-host` feature, `au::TestHost` drives a plugin through
  AudioToolbox. Factory presets, the context name, the CPU load and AUv3 are
  to come. On any other
  system `export_au!` exports nothing, so a crate writes it as it writes
  `export_vst3!`.
- `bench`: the comparison of the example EQ against the same EQ in plain JUCE,
  with its reports in `bench/reports`.
- Guarantees the tests keep: the audio path never allocates (allocation gates),
  the lock-free hand-offs pass `loom` models, `unsafe` lives only in the
  exporters' boundary modules, the core crates build with no window, WebView or
  plugin-format dependency, and fuzz targets cover the UMP reader, the page
  messages, the saved block and the C interface's state.

### Fixed

- A Windows bundle with a module for `arm64ec` no longer crashes a host on an
  x64 PC. A host built with JUCE loads every module in a bundle, and an x64 PC
  ran the Arm64EC one as x64 code. `cargo hapto build --arch arm64ec` now makes
  an Arm64X module, in `arm64x-win`, which such a PC refuses to load. It needs
  both Rust targets for Windows on Arm. The command also refuses to bundle an
  Arm64EC module when Cargo is set to build one. Build and install again each
  bundle that has an `arm64ec-win` folder.
- Through the VST3 exporter, a part that sets itself up at one moment keeps its
  setup, as at the start of a MIDI file. Of two registered parameters that were
  each set and closed there, such as the bend range and the coarse tuning, the
  second was lost. So was an assignable parameter (NRPN) closed with the null
  number, and Reset All Controllers wiped what the part set after it. VST3
  doesn't say which of two controllers at one frame came first, so a value that
  a reset follows there now stays.
- Through the VST3 exporter, a note that ends exactly where the sustain pedal
  goes down is released, as at a chord change with the pedal on the beat. The
  pedal went first, so it held the old chord under the new one. A voice that
  damps by `Expression::damper` still rings on there, because the pedal lifts
  its damper again. An MPE note's release also keeps its own pitch when the next
  note on its channel starts at that frame with another bend. VST3 doesn't say
  which of the two came first, so a pedal pressed exactly where a note ends no
  longer holds that note.
- A plugin that isn't `Send`, such as one with an undo history, plays in Logic
  Pro through the JUCE adapter. macOS runs such an Audio Unit in a process of
  its own and prepares it off the main thread, where the plugin refused to
  activate, so it played silence. The C interface has a new `HaptoHost` flag,
  `HAPTO_HOST_WAITS_FOR_MAIN`, which has `activate` and `deactivate` run on the
  process's main thread while the calling thread waits. The adapter sets it for
  Audio Units. `HAPTO_ABI_VERSION` is 6. Hapto's own Audio Units exporter
  already runs these calls there.
- On Windows, a plugin's page draws at the scale that the host gives. It drew at
  the screen's scale and at the text size that the user set in Windows. So part
  of the page was cut off, and its menus opened away from the pointer, in every
  host when that text size was raised, and on a scaled screen in a host that
  gives another scale or none. The page no longer follows the text size, and in
  a host that gives no scale it is now whole on a scaled screen, but small.
- On Windows, a player who closes a plugin's editor while its page starts no
  longer freezes the host, which could wait for good for a page whose window was
  gone. A host that quits at that time ends. Before, the page's start took the
  message that ends the host's loop, and the host ran on without a window.
- On Linux, a page keeps a width or a height of less than 200 pixels. GTK made
  the shorter side 200 pixels a few milliseconds after the page opened or
  changed its size, though not every time. That could happen to a small editor
  and to the dev host's bar, which is 36 pixels high.
- An Audio Units plugin gets the 16-bit velocities of a MIDI 2.0 host such as
  Logic Pro, where AudioToolbox could round them to 7 bits, above all in a host
  that loads the plugin out of process.
  AudioToolbox reads the component's protocol before the host can set its own,
  and converts the host's MIDI to it first, and the component reported MIDI 1.0
  at that point. The component now reports MIDI 2.0 until it is initialized,
  unless the host has set MIDI 1.0. The MIDI of a MIDI 1.0 host still arrives as
  MIDI 1.0, but AudioToolbox may convert it to MIDI 2.0 and back on the way, so
  a parameter number's data entry can arrive twice, first with its high byte
  alone. Before `initialize`,
  `hapto_host::au::TestHost::midi_protocol` now returns `Midi2` unless the test
  set `Midi1`.
- A note-off that a plugin sends to its own processor through a `MidiSender`, as
  a keyboard on its page does, is no longer lost when the host's MIDI fills the
  block. What finds no room in a block now waits for the next one. The last
  eighth of the room in which it waits is kept for what ends a sound, so a page
  whose fader moves while the host runs no block can still end its notes. Every
  other message has the first 1,792 of the 2,048 places.
- A MIDI Program Change of the current program no longer loads its factory
  preset again while that preset is in effect. A DAW sends a track's Program
  Change at each start of playback, which undid what the player had changed in
  the preset and cleared undo.
- A project that a host loads right after a block with a Program Change keeps
  its state, and so does a factory preset that the user picks in the host then.
  The next tick loaded the Program Change's preset over it.
- A VST3 instrument that declares no orchestral articulations, or only one in
  one variation, no longer crashes Cubase 16.0.10 as it is added to an
  instrument track or loaded with a project. Cubase asks the plugin for its
  table of articulations and crashes when the table holds fewer than two
  variations, which VST3 allows. Such a channel now returns `kResultFalse` and
  no table, so `TestHost::articulation_table` returns `None` for it.
- A host that releases an instance while a closure sent through a `PluginHandle`
  runs, as when it removes a plugin whose dialog is open, no longer aborts when
  two of the closures behind it panic as they drop. Each now drops in a guard of
  its own, and its panic is a fault of the instance. So is a panic in the drop
  of a `with`'s result that nothing awaits, which ended the tick before.
- `page`: a drag of a slider or knob made with `useControl` no longer selects
  the page's text on macOS and Linux. The page's CSS needs no `user-select` for
  it on any system.
- On macOS, the keyboard that `cargo hapto dev` opens no longer covers the
  bottom of the plugin's window, and the dev host's settings window opens level
  with it.
- An Audio Units plugin's editor opens in Logic Pro and every other host of
  Audio Units. The view opened the editor as the factory made it, before the
  host had put the view in a window, and the page's WebView refuses a view in no
  window, so a host got no view. Logic Pro, which runs the component out of
  process, showed an empty window with a spinner. `Editor::open` now gets a view
  that is in a window, when the view first moves into one, and a view that a
  host never puts in a window opens no editor. The view is freed when the host
  lets it go, though the page's WebView holds the view that it opens in.
- A VST3 plugin receives the declared per-note controllers that Cubase 16
  records or passes on from a MIDI 2.0 device. Cubase sends them as VST 3.8's
  integer note expressions, which the exporter read only for a note's attribute,
  so it dropped them.
- A VST3 plugin plays at the right sample rate in a host that sets it up again
  while it is active and then activates it with no deactivation between.
  Pedalboard does so for a file of another rate with `reset=False`, and a host
  built with JUCE up to 7.0.2 when it prepares a plugin twice. The plugin
  refused that setup, and the activation then built the processor for the old
  rate and said that all was well. The setup now counts at that activation.
- Undoing a change to a plain value that follows a gesture goes back to the
  value that the change replaced. When `Value::set_from` wrote a host's or
  learned value during the gesture, after the gesture's own last write, undo
  went back to that last write, which the value no longer held, and a change
  back to it recorded no step.
- A plugin that a host activates again while it is active gets its processor
  back before it builds the next one, as after a deactivation. JUCE's Audio
  Units wrapper activates so at the start and the end of a bounce. A plugin that
  moves its recording or its voices into the processor built the next one
  without them, or panicked. Blocks are silent until the new processor is in.
- A host that ends an instance at the wrong moment no longer makes Hapto use a
  freed engine, or free it twice. An instance that is ended inside a call of the
  plugin's own, such as its activation, leaks its engine. A VST3 component
  released for the last time without `terminate` tells the host's handler
  nothing more, not even that an open gesture ended. One released inside its own
  `terminate` or `setActive` is let go only as that call ends.
- In Ardour and Mixbus, an instrument keeps its volume and its other controllers
  when the player picks a preset or opens the session again. Those hosts send
  back the value of each parameter that a VST3 plugin lists, and the hidden ones
  that carry a track's controllers keep none, so each controller went to 0. The
  hidden parameters now have titles such as "MIDI CC 7, channel 1", which those
  hosts leave out.
- A drag of a control made with `useControl` goes on when it starts on a
  picture or on selected text inside the control. The browser started a drag of
  its own there, which took the pointer after the first pixels, and on macOS and
  Linux the host's gesture stayed open. Text in a control can no longer be
  selected.
- A `select` marked `data-hapto-keys` keeps the keyboard after a pick, as its
  mark asks, so the arrow keys step through it. It gave the keyboard back to the
  host after the first step.
- `Play::render` plays a note that the plugin sent itself, however long
  `Play::tick_until` waited before it. A wait of more than 30 ticks, about 50
  ms, dropped the note, so a test could pass on a fast machine and fail on a
  slow one.
- A plugin whose processor is large no longer overflows the stack when a host
  activates it. The engine held several copies of the processor on the stack, so
  a processor of about 90 KB could overflow the main thread of a Windows
  program, which usually has a 1 MB stack. The engine now keeps the processor in
  a `Box` while the plugin is active. `Plugin::activate` still returns the
  processor by value, so a processor with a large array should keep it in a
  `Box` or a `Vec`.
- A plugin whose own struct is large and a `List` with large elements need no
  more stack in an optimised build than the same data in plain Rust. Hapto's own
  code held up to three more copies of it on the stack, so a plugin's struct or
  a list's element of 256 KB could overflow the main thread of a Windows
  program. In a build without optimisation, a `Handoff` holds two copies of a
  value that it sends, where it held five.
- An insert's undo step no longer takes an element's worth of memory while the
  element is in the list, nor counts as one towards the undo limit. With
  elements of 1 KiB, the default limit keeps 750 adds, where it kept 30.
- `hapto_ump::Upgrade` scales an RPN of index 0 to 31, such as the pitch bend
  range or the fine tuning, up to 32 bits by zero extension, as MIDI 2.0's bit
  scaling requires, where it used Min-Center-Max, which put noise in the low
  bits of a value above the centre. `hapto-midi` sends the pitch bend range
  the same way. A value read back at 14 bits is unchanged.
- `hapto-midi` sends a coarse tuning at the semitone that the plugin set. It
  scaled the number of semitones so that every tuning from 1 to 63 semitones up
  reached another instrument a semitone flat, and an octave up arrived as 11
  semitones. MIDI tuning programs and banks above 64 arrived one lower the same
  way. `Poly` and `NoteTracker` now read a coarse tuning as the whole semitones
  in its top 7 bits, where a MIDI 1.0 sender's data entry low byte could round
  it up to the next one.
- `Expression::damper` rests on the string of a note whose key is struck again
  under the sustain or the sostenuto pedal. It stayed off the string while the
  pedal was down, so in an instrument whose voices damp by it, each repeat of a
  key left one more voice ringing.
- A new crate's page, the example gain's and `@hapto/page` use Vite 8.3.7,
  past the advisory GHSA-p4f5-76q4-ffq7, under which a development server
  that listens on the network lets anyone who reaches it run code. Vite 8.3.0
  to 8.3.6 have the flaw, and `cargo hapto init` wrote 8.3.5, so a crate made
  before this change moves its `vite` to 8.3.7 or later.
- `hapto_host::play::Sound::sent` gives each packet at its frame of its own
  render, as its docs say. A render after a play's first gave the frame of the
  whole play, so a packet's frame didn't index the render's samples.
- A VST3 host hears of a latency that an activation changed inside that
  activation, where it was told at the next tick. A host that reads the latency
  before it activates and then renders with no tick, as Pedalboard does, played
  the audio out of time by the difference. In every format, the latency that a
  host reads stays the activation's once the plugin is deactivated, until the
  next tick. A host that reads it before it activates the plugin again then has
  the right one from a plugin that reports none while inactive.
- A VST3 host that asks for the bus layout that the plugin already has is
  answered with success while the plugin is active too. WaveLab asks for it
  when it is told of a latency.
- The standalone app hands its plugin a SysEx of up to 8 KiB from a MIDI
  device whole, the longest that a plugin reads. An input held half a block, so
  a synth's dump of more than about 5 KB arrived in parts when it came fast or
  another keyboard played meanwhile, and the plugin got none of it.
- On Linux, the page's helper no longer makes a lock file in another
  helper's temporary data folder as it checks whether that folder was left
  behind. A helper that was removing its own folder at that moment failed
  with "Directory not empty", though the checking helper still removed the
  folder, so only one of the helper's tests saw the error.
- A parameter that the user moves in a VST3 host's own panel keeps its value
  while the host sends no blocks, and the host's next save has it. Hapto ignored
  each such write from the host's `setProcessing(true)` to its
  `setProcessing(false)`, as the next block brings the same value, but a plugin
  that is switched off in its host, or a script that sets a value after its
  render, gets no next block. Hapto now ignores the write only while blocks play
  the host's song.
- A VST3 plugin plays in MuseScore Studio 4, which sets up and activates it on
  its audio engine's thread. Hapto refused both calls there, so an instrument
  was silent and an effect did nothing. The activation still runs on the
  plugin's main thread, at the next tick, and the host's call waits for it. On
  Linux, MuseScore gives a plugin a timer only while its editor is open, so
  there an instrument stays silent, and an effect does nothing, until the
  editor opens.
- An offline render in VST3 and Audio Units plays the preset of a Program Change
  from the next block on, as playback does. The preset loads at the plugin's
  next tick, about 60 of which run in a second, and a render faster than real
  time was many notes further by then, or finished.
- A VST3 host's program list shows the preset that plays after a pick that
  Hapto took for the program stored with the project. It kept showing the pick.
- In a VST3 host, the first preset that the user picks in the host's program
  list after a project opens loads if audio has played for about a second. It
  loaded nothing, however late it came, unless the host had sent back the
  program that it stored with the project. A pick before that second still
  loads nothing, and so does any first pick in a host where the plugin has no
  timer, as in some on Linux while the plugin's window is closed.
- On Linux, with `$XDG_RUNTIME_DIR` unset, a helper that keeps its pages'
  data in a temporary folder, as when two hosts show the same plugin's page,
  no longer waits on a FIFO that another user made as the lock file of a
  folder in `/tmp` with a temporary folder's name, which kept the pages from
  opening. It no longer follows a symlink there either.
- On Linux, with the user's data folder unknown, a helper no longer removes
  the data folder of a plugin whose id only starts like a temporary folder's
  name, such as `hapto-webview-demo`, which it did even while that plugin's
  page was open.
- A key that is struck again keeps its new note in the standalone app. A
  note-off and the next note-on of its key, sent in one moment, could change
  places through Windows MIDI Services and on macOS, because each message's time
  was worked out from two clocks read one after the other. The note was then cut
  off as it began, one time in 130 where it was measured. `InputsReader::read`
  now gives no message an earlier frame than the one before it on its input,
  which also holds for a device that stamps its messages out of order.
- Two copies of a standalone app that save at the same moment no longer mix
  their saved states into a file that the plugin refuses at the next start. Each
  write goes to a file of its own first.
- The standalone app keeps what the player changed when Windows shuts down,
  restarts or signs out, or when the app is ended in any other way that doesn't
  close its window. It saved the plugin's state only as its window closed, and
  now also once a second when the state has changed.
- An output that is switched off in the dev host's MIDI tab while a chord
  sounds no longer keeps the chord, for a plugin that replies to MIDI-CI. The
  output stays open for the replies, so nothing ended its notes. It now closes
  and opens again, and a close ends them.
- A MIDI device that is plugged in shows up within half a second in
  `hapto-midi-devices`' list while others keep coming and going. Each notice of
  the system put the next read of the list off by half a second, so a program
  that kept making and dropping ports kept the list from ever being read.
- On Windows, an input that WinMM reads closes at once when its device was
  unplugged. Each such close held the app's window up for 0.3 seconds, one after
  the other, so a hub with 16 inputs froze it for about 5 seconds.
- On Windows 10, unplugging a MIDI device while a long SysEx goes out to it no
  longer freezes the app for good. The driver never finishes that send, and
  every later read of WinMM's list of devices waited behind it on the main
  thread. Such a read now runs on a thread of its own with a time limit, so the
  window goes on, but devices that come or go after that aren't seen until the
  app starts again. On Windows 11 the same unplug froze the window for up to 4
  seconds.
- A damper or sostenuto pedal that is down less than half way goes up when its
  MIDI device closes or leaves, in `hapto-midi-devices` and in the standalone
  app. Only a pedal from half way down did, so a plugin that follows a
  continuous damper kept its last position.
- A plugin no longer gets a SysEx from a MIDI device whole with packets missing,
  or the front of one joined to the back of another. A loss in a dump did that
  when a message came on another group before the dump's end, when the input
  closed and opened again meanwhile, when a second loss took the next dump's
  start, or when a block had no room for the dump's end.
- A note no longer hangs on a synth whose driver refused its note-off, as a busy
  port does. `hapto-midi-devices` sent such a note-off again only when the
  output closed, and not at all if the port was still busy then, or if it was a
  close or a loss that ended the note. It now sends it again until the port
  takes it, and a close goes on trying for a fifth of a second.
- `Inputs::open` and `Outputs::open` open a device again that left and came back
  before the next `tick` has closed it. They answered `Ok` and opened nothing,
  and that tick then closed the device.
- Closing a MIDI output on Linux no longer hangs the app after the output lost
  events. A stop that came while the lost events' notes were being ended was
  missed, and so was a note, which then waited for the next block with MIDI.
- An event that another Linux app sends with a pointer to its own memory
  (`snd_seq_ev_set_varusr`) no longer crashes an app with an open MIDI input,
  nor hands it that memory as MIDI.
- A MIDI 2.0 device on Linux is heard. It opened with `Ok` and stayed silent,
  because what it plays comes from the port of its group, not from the
  endpoint's.
- A note that a JUCE 8 app sends to a Hapto app on Linux ends where it ends with
  a note-on at velocity 0, and a bend range arrives. The kernel upgraded the
  app's MIDI 1.0 to MIDI 2.0 by rules of its own before Hapto read it.
- On Linux, a synth in another app or on USB hears a dense stream, such as MPE
  from ten fingers, on time and whole. Each port was held to a MIDI cable's
  speed, so the stream came seconds late and lost messages. A burst of more than
  200 messages no longer loses note-offs or SysEx at a synth in another app that
  reads its MIDI ten times a second or more, and a SysEx of up to 4,000 bytes
  goes out as one event, which FluidSynth needs.
- On Linux, when one of two keyboards with the same serial number is unplugged,
  or one of two copies of a synth quits, the other one stays open. It took the
  first one's id, so an app that follows `Devices::tick` closed it.
- On Linux, a note whose end was lost while the computer was busy ends, and
  `InputsReader::dropped` counts the loss. A SysEx cut short by it no longer
  reaches the plugin as if it were whole.
- On Linux, the notes and pedals of a keyboard that is unplugged end at once,
  and no longer wait for `Inputs::tick`.
- On Linux, a device that was unplugged and came back while the computer was
  busy is closed at the next tick, so the app can open it again. It stayed open
  and silent.
- On Linux, opening a synth that restarts at that very moment returns
  `OpenError::Gone`. It answered `Ok` and stayed silent, or opened another app's
  port that had taken its place.
- On Linux, closing a MIDI output or quitting beside a synth that takes no MIDI
  any more holds the app for at most 1.7 seconds. It held it for ten.
- Quitting an app whose MIDI outputs all hang takes as long as one of them, and
  no longer a second or two for each.
- The example of `OpenDevices` no longer opens every output. On Linux that
  included "Midi Through", which sent a plugin its own MIDI back, so one key
  played a hundred notes a second.
- Through WinMM, a keyboard whose cable or hub loses contact for a moment plays
  again, and its held notes end. It stayed open and silent until the app started
  again.
- The examples of `Inputs` and `Outputs` open a device again once it is back.
  One that left and came back between two looks at the list never opened again.
- A synth behind a MIDI interface that is unplugged while a note plays ends the
  note once the interface is back. It played on until it was switched off, even
  after the app had quit.
- Through WinMM, opening a device just as another one comes or goes no longer
  opens a different device in its place.
- Through WinMM, opening a device that leaves at that very moment returns
  `OpenError::Gone`. It returned `OpenError::System(6)`.
- Through WinMM, an output that sends only SysEx, as an editor for a synth does,
  closes once its device has left. It stayed open and dropped every message.
- Through WinMM, devices of both directions are found when Windows refuses the
  notices of one. Those of the refused direction came and went unseen.
- On Windows, an app beside a MIDI service that hangs waits three seconds for it
  once. It froze that long at every new list of devices.
- On Linux and macOS, the standalone app ends its notes at a synth and saves
  when Ctrl+C, a closed terminal or SIGTERM ends it, as when its window closes.
- On macOS, when one of two programs whose MIDI ports share a name quits, the
  other one's port stays open. It took the first one's id, so an app that
  follows `Devices::tick` closed it.
- On macOS, a MIDI 2.0 keyboard is listed once. It was listed for each of its
  groups too, so an app that opened every input played each note twice. An
  output to a MIDI 2.0 device now sends each message on its own group.
- On macOS, the app's own MIDI 2.0 port ends the notes that it sent as it goes.
  A DAW held them for good.
- On macOS, devices and the app's own MIDI 2.0 port work again after the
  system's MIDI server restarts. Both stayed open and silent until the app
  started again.
- On macOS, the list of devices follows what is plugged in and out when another
  library in the app uses CoreMIDI too.
- On macOS, an app beside a MIDI server that hangs waits three seconds for it
  once. It never showed its window.
- On macOS, a note that another app sends ahead of time plays at its time, up to
  a second ahead. It played at once, and lost its length.
- On macOS, opening a device of another copy of the app that has just quit
  returns `OpenError::Gone`. It opened the app's own port, so the app heard
  itself.
- On macOS 15, an app can make its `VirtualEndpoint` again after it dropped it.
  `new` returned `EndpointError::Taken` until the app quit.
- The example on `hapto-midi-devices`'s front page calls `Inputs::tick`. Without
  it, the note of a keyboard that is unplugged sounds on.
- On WinMM, a port of a MIDI 2.0 device keeps its id when the device turns off
  another of its ports. The app closed the one that stayed.
- On Windows, the standalone app ends when a MIDI device leaves as it quits. Its
  window went and its process stayed for good. `App::run` and `main` now end the
  process themselves there, so nothing after them in a binary's `main` runs.
- On Linux, FluidSynth keeps its device id when it starts again, and a USB
  device when the system numbers its buses anew. A saved choice was lost.
- On Windows, quitting one copy of the standalone app leaves the other copies'
  MIDI 2.0 endpoints. The service removes each one whose id begins with the id
  that goes, so every copy's id now ends in `_1` to `_9`, the first one's too.
- Two plugins whose ids begin with the same 30 characters no longer offer their
  MIDI 2.0 endpoints under one id.
- The fixes above change ids. A choice of device or a DAW's project that an
  earlier build saved doesn't find a software port on Linux, a USB device there
  that has no serial number, a WinMM device with no interface path or the app's
  own endpoint, until it is chosen again.
- Through Windows MIDI Services, two copies of an app can start or quit at the
  same moment. One of them could ask the service for the other's MIDI 2.0
  endpoint again, which ended the service, and every app on the computer lost
  its MIDI devices.
- On Windows, `VirtualEndpoint::new` returns an error when the service doesn't
  show the endpoint to other apps. The app offered one that nobody could open.
- Through Windows MIDI Services, an output that closes ends its notes on a synth
  that is behind. The service dropped the note-offs, and the notes stayed on.
- Through Windows MIDI Services, a long SysEx to a synth on a DIN cable goes
  out whole while another app plays the synth. The service refused the rest.
- Through Windows MIDI Services, closing one port of an interface that stays
  open no longer waits for another device that takes a second to close.
- Through Windows MIDI Services, two ports of one interface can send at the same
  moment. One of them could stand still for up to four seconds, with a note-off
  waiting behind it.
- On Windows, an app keeps to Windows MIDI Services when its first look at the
  service fails. It read through WinMM until it ended.
- On Windows, an app that opens a MIDI input or output stays in its priority
  class. Windows' MIDI code raised the whole app to the high class, so a busy
  window could keep other programs off its core.
