# Your first plugin

This guide walks through [`examples/gain`](../examples/gain/src/lib.rs), a
stereo gain that uses the parts of Hapto most plugins need: parameters, saved
state, undo, a value that is not a parameter, MIDI learn, a level meter, and the
VST3 export. Its editor, a page in the host's window, comes last. Read it
beside the source,
which fits one sitting. The guide follows the order in which you would write
the plugin, and links the item that owns each rule rather than repeating it.
Every block of Rust and TOML below is quoted from the example or its tests,
and its `guide` test fails when the two drift apart.

To have a plugin of your own running first, follow the [quick
start](quick-start.md), which is one page.

The plugin has four things to set:

- a gain in dB, which MIDI learn can drive;
- a bypass;
- a mode with three names: Clean, Warm and Hot;
- a label, saved with the project and undoable.

The example EQ (`examples/eq`) is the other example: parameters and saved
state only, the reference for performance and for parity with plain JUCE.

## The crate

A plugin is one library crate built two ways: a `cdylib`, the module a host
loads, and an `rlib`, which its tests drive in-process. The parts of the
example's [manifest](../examples/gain/Cargo.toml) that a plugin needs:

```toml
[lib]
# The cdylib is the VST3 module, and on macOS the Audio Unit's module as
# well. The rlib lets tests drive it in-process.
crate-type = ["cdylib", "rlib"]

[features]
default = ["vst3", "au"]
# The VST3 module's entry points, through Hapto's exporter.
vst3 = ["hapto-host/vst3"]
# The Audio Unit's entry point, through Hapto's exporter, on macOS. Elsewhere
# it builds nothing.
au = ["hapto-host/au"]
# The gain as an app of its own, which `cargo hapto dev` runs and which
# writes the page's bindings. The module never links it.
standalone = ["dep:hapto-standalone"]

[dependencies]
hapto-host = { workspace = true, features = ["manifest"] }
hapto-learn.workspace = true
hapto-params = { workspace = true, features = ["derive"] }
hapto-standalone = { workspace = true, optional = true }
hapto-undo.workspace = true
hapto-webview.workspace = true

# Embeds the page (`build.rs`).
[build-dependencies]
hapto-build.workspace = true

[dev-dependencies]
hapto-host = { workspace = true, features = ["vst3", "test-host"] }
hapto-ump.workspace = true
```

`hapto-host` builds no exporter by default, so the crate's own `vst3` feature
turns the VST3 one on, its `au` feature the Audio Units one, which builds only
on macOS, and the tests add the test host. Its `manifest` feature
gives `manifest_info!`, which [section 3](#3-the-plugin-and-its-parts) uses.
`hapto-params`'s `derive` feature gives `#[derive(Params)]` and
`#[derive(Choices)]`. `hapto-webview` shows the plugin's page in the host's
window, and `hapto-build`, in the build script, embeds the page (section
9). `hapto-standalone`, behind the crate's own `standalone`
feature, runs the plugin as an app of its own while you work on it ([section
11](#11-run-it-while-you-edit-it)). Each `workspace = true` takes its value
from the repository's root manifest; [your own crate](#your-own-crate) says
what replaces it outside this repository.

## 1. Declare the parameters

A parameter is declared once, where the plugin holds it. The gain's sit in a
struct of their own, which derives [`Params`](../crates/params/src/lib.rs):
the mark on each field declares that parameter, and the derive writes the
function that declares them all and keeps what each is handed:

```rust
#[derive(Debug, Clone, Params)]
pub struct GainParams {
    #[param(
        "gain", "Gain", -60.0..=12.0, 0.0,
        step = 0.1, unit = "dB",
    )]
    gain: Float,
    #[param("mode", "Mode", Mode::Clean)]
    mode: Choice<Mode>,
    #[param("bypass", "Bypass", false, bypass)]
    bypass: Bool,
}
```

Each mark is a key, a display name, a range for a float, and a default in
real units, then its options. Everything else follows from it: the host's id
(a hash of the key), its range and text, the save, and the page's typed hook.

- The field's type is the parameter's kind, and says which declaration the
  mark writes: a [`FloatDecl`](../crates/params/src/declare.rs) for a `Float`,
  a `BoolDecl` for a `Bool` and a `ChoiceDecl` for a `Choice<Mode>`. The
  mark's leading items are that declaration's `new`, `step = 0.1` is its
  `with_step(0.1)`, and the lone word `bypass` its `as_bypass()`. So a
  float's arguments on a `Bool` field do not compile.
- A float's range reads as JUCE's `NormalisableRange (start, end, interval)`:
  ends included, and `step`, where 0, the default, means no steps.
  `skew_centre` puts a value at the middle of the control's travel, as
  `setSkewForCentre` does. So the gain runs from -60 dB to 12 dB in steps of
  0.1 dB, linearly. A default outside the range is refused, not moved into it.
- Each declaration is checked while compiling: a key or a range no parameter
  could have, a default outside its range, and a key another field has fail
  `cargo check`, on the mark. rustfmt leaves a mark as it is typed, so a long
  one is wrapped by hand, as the gain's is: the arguments, then the options.
- The store keeps real units (dB, not 0 to 1). A host speaks in 0 to 1
  positions, and Hapto converts both ways at its boundary.
- A choice's names are its labels, and the host sees them as the parameter's
  text. The mode's come from the enum that names its values, so the two cannot
  drift apart.
- `bypass` tells the exporter this parameter is the host's bypass. The
  processor still implements it: the host only learns which parameter it is.
- Hosts list the parameters in the order of the fields.
- The key is the parameter's identity for good. The saved block stores the
  value under it and the host's id is its hash, so a key never changes once
  the plugin ships, though the display name may. Adding a parameter later is
  safe: a block saved before it loads with the new parameter at its default
  ([`SavedState::load`](../crates/host/src/state.rs)).

A float shows as a number with its step's decimals, then its unit, so the
gain shows "-6.1 dB". The options `format` and `parse` give a float text of its
own, as JUCE's `stringFromValue` and `valueFromString` do. A filter's cutoff
marked with `format = text::hertz, parse = text::parse_hertz` shows "440 Hz"
and "12.00 kHz", and reads either back.

- The format writes the text that comes before the unit, which a host shows
  beside it. [`text::hertz`](../crates/params/src/text.rs) writes its own unit,
  because the unit changes with the value, so the cutoff declares no `unit`.
- A format that writes its unit at any value, or a word such as "Off",
  declares no unit, or a host shows "440 Hz Hz" or "Off %". Building the set
  refuses a unit that the format's text already ends with, but it can't see
  the word.
- A format that writes only the number goes with a unit, as
  `|db| text::decibels(db, FLOOR)` does with `unit = "dB"`, which shows a gain
  whose bottom mutes as "-inf dB". `FLOOR` is a constant that the range starts
  at too, as in `FLOOR..=12.0`.
- The parse reads what a user types into a host's box or the page's,
  trimmed, and without the unit when the unit ends it. Without a parse, Hapto
  reads a number in the parameter's own units, which refuses "12.00 kHz"
  rather than read it as 12 Hz.
- Each is a plain function, or a closure that captures nothing, so the
  declaration stays a constant. A host asks for text on any thread but audio,
  so neither reads the plugin's state.
- A bool and a choice take neither, because their text is On and Off, or the
  labels, and `cargo check` refuses the option on one.

`hapto_params::text` has the pairs for hertz, milliseconds and decibels, and
`hapto_midi::key_name` and `parse_key_name` show and read a key's name.

The derive writes what you would write by hand: a `declare` that adds each
field's declaration, `p.add(FloatDecl::new(...).with_step(0.1))`, and returns
the struct. Write it yourself when the parameters are not one per field. The
example EQ's [`EqParams`](../examples/eq/src/params.rs) does: its six bands
come from a table, a band's shape is not a parameter, and a high-pass has no
gain.

`Mode` names the choice's values, and derives
[`Choices`](../crates/params/src/lib.rs):

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Choices)]
enum Mode {
```

The derive writes the labels, each a variant's name unless a
`#[choice("...")]` mark on the variant gives another, and the mappings between
a mode and its index, in the order of the variants. `Hot` takes every index
past the last, since the audio thread may read any.

That order is the save format: a mode is saved as its index. A variant added
at the end keeps saved projects right, but moves every position the host
sees, so automation recorded against the shorter list plays other values. A
variant moved, or inserted before the last, needs a higher `SCHEMA_VERSION`
and a `migrate` that maps the old index to the new (section 3), or an older
project loads the wrong mode.

Each field is a [typed parameter](../crates/params/src/param.rs) that carries
its store: `get` returns the gain in dB as an `f32`, the mode as a `Mode` and
the bypass as a `bool`, on any thread, with no lookup or threshold. A clone is
the same parameter, sharing the store. Hapto calls `declare` when it builds an
instance, and a declaration it refuses, such as a key two parameters share,
fails that build with the reason, in any test.

## 2. Write the processor

[`Processor`](../crates/host/src/plugin.rs) is the audio thread's half, your
`processBlock`. The host calls `process` with a
[`Block`](../crates/host/src/audio.rs): its
[`Audio`](../crates/audio/src/audio.rs), edited in place, and the block's MIDI
events. The processor names its channels as a type, its
[layout](../crates/audio/src/layout.rs). The gain is `Stereo`, a `Bus` of two
channels in and two out, so its audio always holds two, and its loop walks
the frames with `audio.frames_mut()`, with no index or frame count. In a `Bus`
each frame is an array of its channels' samples, so `for [left, right] in
audio.frames_mut()` would name each, and `audio.channels_mut()` gives each
channel whole. A plugin that runs at several widths takes `AnyLayout` and
lists them in its `INFO`:

```rust
impl Processor for GainProcessor {
    type Layout = Stereo;

    fn process(&mut self, mut block: Block<'_, Stereo>) -> Status {
```

The block is `mut` because the processor writes its audio.

`GainProcessor` keeps the parameters' values in plain fields and reads them
again only when one moved. It holds a clone of the parameters and a
[`Changes`](../crates/params/src/changes.rs), which keeps a stamp of the
parameters it was last given and their change counts, and answers whether any
of them took a write since it last asked:

```rust
fn retune(&mut self) {
    let GainParams { gain, mode, bypass } = &self.params;
    if !self.changes.moved([gain, mode, bypass]) {
        return;
    }
    self.gain.set(db_to_gain(gain.get()));
    self.mode = mode.get();
    self.bypassed = bypass.get();
}
```

The parameters carry their stores, so the processor needs no handle to the set
to read them. Reading takes atomics only, and the audio thread never
allocates, locks or waits ([the invariants](../ARCHITECTURE.md#invariants)).
The loop itself is plain DSP. Hapto flushes denormals to zero around every
`process` call, so a filter or a delay line needs no flush of its own.

A gain that jumped to its new value at a block's start would click. So the
processor keeps the gain's factor in a
[`Smoother`](../crates/audio/src/smoother.rs), which `activate` makes with the
host's sample rate. `retune` sets its target, and the loop takes one step for
each frame, so a change arrives 20 ms later:

```rust
fn apply(&mut self, audio: &mut Audio<'_, Stereo>) {
    let mode = self.mode;
    for frame in audio.frames_mut() {
        let gain = self.gain.step();
```

The first target is jumped to, so the gain does not fade in when the host
activates the plugin. A host that stops and starts processing has the
processor `reset`, which ends a move with `snap`. A smoother takes the value
that the DSP uses, so the gain gives it the factor and not the decibels.
`Smoother::exponential` moves by equal ratios, which suits a factor or a
frequency, and `Smoother::linear` moves in a straight line.

A processor that changes one of its own parameters, as JUCE's
`setValueNotifyingHost` does from `processBlock`, writes it with
[`AudioParams::edit`](../crates/params/src/set.rs). The plugin takes the handle
in `new` with `parts.set().audio()` and gives each processor a clone. The host
hears the change at the next tick as one gesture, so it can record it as
automation. A change that follows from MIDI that the host records itself, such
as a message that changes an instrument's setting, is an `AudioParams::sync`
instead: the host re-reads the value and records nothing.

## 3. The plugin and its parts

[`Plugin`](../crates/host/src/plugin.rs) is the main thread's half. Its
constants name the plugin (`INFO`), and its `Params` is the struct above.
Hapto declares it, builds the parameter set, the session and the saved state
over it, and hands the parameters and those
[`Parts`](../crates/host/src/parts.rs) to `new`. `new` keeps what the plugin
uses; `activate` builds a fresh processor each time the host activates it, so
nothing the audio thread touches is allocated in a block:

```rust
fn activate(&mut self, setup: &ProcessSetup) -> GainProcessor {
    GainProcessor::new(
        self.params.clone(),
        self.values.level.writer(),
        setup.sample_rate,
    )
}
```

The processor gets a clone of the parameters, the writer of [the level
meter](#a-level-meter), and the sample rate that times its smoother.

A plugin that delays its signal returns the delay from `Plugin::latency`, for
the host to compensate. One that sounds on after its input goes silent, as a
delay or a reverb does, returns how long from `Plugin::tail`, so that a host
that stops processing a quiet plugin waits for it. The gain does neither, so
it leaves both as the trait gives them.

The host saves and loads through the saved state in the parts, on threads of
its own, without touching the plugin. The saved block is JSON: Hapto's version
and the plugin's own, the parameters' values, and one keyed section per
session participant. A later version of the plugin that renames or rescales a
parameter raises its `SCHEMA_VERSION` and upgrades an older block in its
`migrate`, as it loads.

The parts hold the main thread's handles, so a plugin that keeps them is not
`Send`, and runs on the thread that created it. The example EQ keeps only its
parameters and drops its parts, so it stays `Send`.

The C interface, which the JUCE adapter drives, binds a `Send` plugin to no
thread, so nothing there ticks parts that the plugin dropped. It refuses one
whose dropped parts hold learn, undo, a saved value or a parameter made at run
time, and the line it writes says to keep the `Parts` in a field. The
compiler makes a plugin `Send` when everything that it keeps is, and no build
prints which it is, so a test makes the instance.
`hapto_host::cabi_test_host!` makes it as the adapter does, and the plugin
test that `cargo hapto init` writes calls it, so a refused plugin fails that
test.

`INFO` is what a host reads before it creates an instance: the name it lists,
the ids it knows the plugin by, the category its browser files it under. Who
the plugin is sits in the manifest, with the package's version and
description, which are the plugin's:

```toml
[package.metadata.hapto]
name = "Hapto Example Gain"
vendor = "Hapto"
id = "dev.hapto.example-gain"
vst3-class-id = "5b0ad271-3e96-4c18-a37f-e0248db56a19"
au-codes = { subtype = "SmGn", manufacturer = "Hapt" }
category = "effect"
```

[`manifest_info!`](../crates/host/src/lib.rs) reads it into `INFO` and checks
it while compiling, since Cargo reads no `[package.metadata]` table itself.
What the code relies on, the MIDI it takes, is written beside the code. The
processor's `Stereo` already says the width it runs at:

```rust
const INFO: PluginInfo = hapto_host::manifest_info! {
    midi_input: true,
    midi_output: false,
};
```

A host knows the plugin by its ids for good:
[`vst3_class_id`](../crates/host/src/info.rs) says how to make one, and why it
never changes.

## 4. Undo

Undo is one call in `new`, which turns it on with every parameter enrolled:

```rust
let history = parts.undo(Bound::default());
```

It returns no `Result`. Its one failure, a history the plugin made of its
own, is a mistake in the plugin's source, so it panics with what to change,
and an exporter then refuses to build the instance. The style guide's
[rule](style.md#haptos-own-rules) says which calls panic and which return a
`Result`.

The `History` it returns records changes to what is enrolled in it. Only
writes through the parts' [`UiParams`](../crates/params/src/ui.rs) handle,
which an editor gets from its `EditorParts`, record, as a user's: a host's
automation, a load and a learned controller never do, so undo never fights
the host. A drag is one [gesture](glossary.md#gesture) and so one undo step,
and so is each lone `write`, a click say, which is a gesture of one value. The
history records once per tick, but an undo first records what changed since
the last one, so it needs no tick before it. From the example's tests:

```rust
let ui = EditorParts::of(&parts).ui().clone();
let plugin = Gain::new(params, parts);
let gain = ui.set().id(GAIN).expect("declared");

// Each lone write is a gesture of its own, so each is a step. Undo
// records what changed since the last tick before it undoes.
assert!(ui.write(gain, -6.0));
assert!(ui.write(gain, -12.0));
assert_eq!(plugin.history().undo(), Ok(true));
assert_eq!(ui.value(gain), -6.0);
```

## 5. A value that is not a parameter

The label is state the host knows nothing about. A
[`Value<String>`](../crates/params/src/value.rs) holds it, and two statements
in `new` give it a life:

```rust
let label = parts
    .saved_value(LABEL_KEY, DEFAULT_LABEL.to_owned())
    .expect("a free key");
history.enroll(&label, "Rename").expect("a new value");
```

Enrolling it makes its changes undo steps: the sets between two ticks are one
step, the latest winning, where two lone writes of a parameter are two. A
[`List`](../crates/params/src/list.rs)'s verbs are one step each instead. The
same test goes on with the label:

```rust
// The label's sets between two ticks are one step, the latest winning.
plugin.set_label("Vocals");
plugin.set_label("Lead vocals");
assert_eq!(plugin.history().undo(), Ok(true));
assert_eq!(plugin.label(), "Untitled");
```

[`Parts::saved_value`](../crates/host/src/parts.rs) makes it and saves it with
the project under a stable key, `"label"`, as JSON through serde, so any value
serde can write and read is saved the same way. The default is written once:
a new instance starts with it, and a project saved before the label existed
loads it. Undo is a separate call, since a value such as a view setting is
saved and not undone. A change, an undo's included, reaches the saved block
at the next tick; that method says why and what it costs. A load writes the
parameters at once, before it returns, but the label at the next tick.

The host lists no label, so no edit tells it of a rename. Hapto tells it at
that tick that the project changed, so the host asks to save a project in
which only the label moved. A load is not such a change.

### Which kind of value

| The state | Its type |
| --- | --- |
| A number that the DSP reads, such as a gain | A parameter: `Float`, `Bool` or `Choice` |
| What the processor shows on the page, such as a level | [`LiveValue<T>`](../crates/params/src/live.rs) |
| Items that the user adds, removes and moves | [`List<T>`](../crates/params/src/list.rs) |
| Anything else, such as a name, a selected tab or a step grid | A plain value, `Value<T>` |

The processor can't read a plain value. What it plays from, such as the notes of
that grid, goes to it through a [`Handoff`](../crates/host/src/handoff.rs).

A plain value's own data is at most 8 KiB, because a debug build copies it
through the stack at each write and each step of undo. What a `String`, a `Vec`
or an `Arc` points to is on the heap and doesn't count:

| The data | Its value | Example |
| --- | --- | --- |
| Up to 8 KiB | `Value<T>` | `Value<[[f32; 32]; 32]>` |
| More than that, or a length that changes | `Value<Vec<T>>` | `Value<Vec<f32>>` |
| Read often and seldom edited, of any length | `Value<Arc<[T]>>` | `Value<Arc<[f32]>>` |

A large struct keeps its longest list in a `Vec`, as in `tracks: Vec<Track>` in
place of `tracks: [Track; 32]`. An array of more than 32 elements is a `Vec` in
any case, because serde has no support for one. serde builds each element of a
`Vec` on the stack, so keep one under 8 KiB too. It builds all that goes in a
`Box` there, so a large `Box` compiles, but a page's write of it can overflow
the stack. In a crate that `cargo hapto init` writes, Clippy warns of a struct
of more than about 8 KiB that derives `Deserialize`.

Each level of struct adds copies in a debug build. `opt-level = 1` in the dev
profile removes most of them, and a crate that `cargo hapto init` writes sets
it. Set it in any other crate or workspace too: without it, 8 KiB of data inside
more than about five structs can overflow the main thread on Windows.

Undo keeps the value from before an edit and the one after it, so one step of an
8 KiB value books about 16 KiB. Two such steps fill the default bound, and undo
then keeps its last 30 steps. A plugin that enrolls a value of a few KiB raises
the bound with [`Bound::with_max_units`](../crates/undo/src/lib.rs).

An `Arc` changes neither the saved JSON nor the page's TypeScript type. The type
of a `Vec` or an `Arc<[T]>` says nothing about its length, so the plugin checks
the length of what a page or a saved project gives it.

`get` returns a copy of the data to edit. Of an `Arc` it returns the value's own
data, read-only, and `Arc::make_mut` copies that before an edit, as the docs of
[`Value`](../crates/params/src/value.rs) show.

### Presets

The gain ships no presets, but a synth usually does. A preset is a saved block,
the same JSON that a host's save writes, so the label above would be part of
one. The example synth lists three in
[`Plugin::PRESETS`](../crates/host/src/plugin.rs), each a file in its `presets`
folder:

```rust
const PRESETS: Presets = Presets::new(&[
    Preset::new("Init", include_str!("../presets/init.json")),
    Preset::new("Warm pad", include_str!("../presets/warm-pad.json")).with_category("Pad"),
    Preset::new("Pluck", include_str!("../presets/pluck.json")).with_category("Pluck"),
])
.with_program_change();
```

Hapto offers them to the host, a VST3 host as its program list and an Audio
Units host as factory presets, and the page's `usePresets` hook lists them with
the user's own, which it saves as files in the plugin's data folder. A preset
loads as a host's block does, so `migrate` upgrades one that an older version
of the plugin saved. The load leaves three things as they are: the bypass, MIDI
learn's mappings, and the keys that the plugin names with `Presets::with_kept`,
such as a window's size. `with_program_change` lets MIDI Program Change load a
preset by its program, which by default is its place in the list. The program
of the preset in effect loads nothing, so what the player changed stays when a
DAW sends the track's Program Change again. Leave `with_program_change` out and
Program Change reaches only the processor. A page's preset browser is a few
lines on `usePresets`, which the [page's README](../page/README.md#presets)
shows.

To make a factory preset, set the sound in the standalone app, save it as a
user preset from a page that calls `usePresets`'s `saveAs`, or from a test
that calls [`PresetLibrary::save`](../crates/host/src/presets/library.rs), and
copy its file into the crate's `presets` folder. The user's presets are in
`presets` in the plugin's data folder: below `%LOCALAPPDATA%` on Windows,
`~/Library/Application Support` on macOS and `~/.local/share` on Linux, in a
folder named after the plugin's id. The example synth has no page, so its
three files were written by hand in the same form, which its tests check. A
test then loads each preset, so one that no longer loads, or that names a
parameter the plugin doesn't declare, fails the plugin's tests, not a user's
host:

```rust
#[test]
fn every_factory_preset_loads() {
    check_presets::<Synth>().expect("each preset loads");
}
```

## 6. MIDI learn

Learn is one more call in `new`:

```rust
parts.midi_learn(Config::default());
```

It registers learn's own participant, so its mappings save under their own
key. Like `undo`, it panics on a mistake in the plugin's source: learn turned
on twice, or a plugin that declares no MIDI input. Hapto runs the rest: each
activation takes learn's audio side, a
[`LearnAudio`](../crates/learn/src/audio.rs), and each block runs it over the
block's MIDI before the processor. Learned writes then land before the
parameters are read, in the block the controller arrived in, and the
processor holds nothing of learn.

The host doesn't hear what a controller writes, because most hosts map MIDI to
parameters themselves, and the plugin's edits would compete with theirs. A
plugin whose host should show the value, and record it as automation, sets
`tell_host` in learn's [`Config`](../crates/learn/src/mappings.rs). Each
movement then reaches the host as one gesture, as a user's drag does. Leave it
off when the controller's MIDI is recorded too, because on playback the recorded
MIDI and the automation lane would both drive the parameter. The gain leaves it
off.

To learn, the page asks the native side to arm learn on the gain, and the
native side calls `Learn::arm` on the gain's id with `Takes::CONTROLLER`, as
the plugin's own code can through `parts.learn()`. The next controller a
block brings is captured on the audio thread, and the next tick commits it.

To keep controllers off a parameter, write `learnable = false` in its
`#[param]` mark, and learn then refuses it.

A processor that plays MIDI reads a learned controller too. So if a piano's
user teaches the expression pedal to the output level, the pedal moves both
the level and the piano's expression. A plugin that shouldn't do both sets
[`Config::exclusive`](../crates/learn/src/mappings.rs), and learn then removes
the messages that it uses before the processor reads the block. The gain plays
no MIDI, so it leaves this off.

An instrument reads 64 as its sustain pedal, but a foot pedal may send another
controller. To let the user teach the instrument that one, name the pedal in
[`Plugin::REMAPS`](../crates/host/src/plugin.rs), as
`Remap::new("sustain", 64)`. Learn then rewrites the other controller into 64
before the processor reads the block, so the processor needs no code for it.

The plugin declares `midi_input: true` in its `INFO`; learn refuses a plugin
that does not. The gain writes nothing more for learn, because the page
protocol carries it (section 9). The page's Learn button arms learn on the
gain, and so does Learn in a control's menu. A controller
then moved in the host, or on one of the app's MIDI inputs,
drives the gain from then on, and the gain's state tells the page so.

## 7. The idle tick

About 60 times a second on the main thread, Hapto ticks the instance's parts.
[`Driver::tick`](../crates/host/src/parts.rs) runs learn, the session,
the history and the saved values in the one order that works, and owns the
reasons for it. The plugin writes nothing for it. `Plugin::idle` is for a
plugin's own main-thread work, and runs right after Hapto's tick and the page's
commands, so it sees a restore applied, a learned mapping committed and what the
commands did. The gain has no work of its own there, so it leaves `idle` as
the trait gives it.

The gain keeps only the handles that it reads, its history and its label, and
drops the parts at the end of `new`. Hapto keeps the parts and ticks them for
the instance's life.

## 8. Test it through a host

`hapto_host::vst3::TestHost` drives the plugin through the VST3 exporter's own
interfaces, as a host would.
[`examples/gain/tests/gain.rs`](../examples/gain/tests/gain.rs) uses it for
what a host can reach: it sets up, activates and starts the host, each call
answering `Ok(())` or the plugin's refusal, then calls `process_in_place` with
changes given by host id, in the host's 0 to 1 (`normalize` converts dB first),
reads the modes' names through `parameter` and `text`, and carries the saved
block through `save` and `load`. A test passes a change with a block, as a host
sends its automation. `set_normalized` is the write of a host's controller, as
its own panel makes one. It lands at once, because the test host's song never
plays: while a song does, Hapto ignores such a write, since the host sends the
value with a block too.

Learn and undo are driven on the plugin itself, since a host cannot reach
them. The test builds the plugin as an exporter does,
keeping a [`Driver`](../crates/host/src/parts.rs) to do what the exporter's
engine would: tick the parts, and run learn's audio side before each block,
on MIDI 1.0 upgraded to MIDI 2.0 through
[`Upgrade`](../crates/ump/src/upgrade.rs) first, since learn reads MIDI 2.0
alone. It keeps the saved state a host would save and load through too:

```rust
fn built() -> (Gain, Driver, Arc<SavedState>) {
    let (params, parts) = Parts::for_plugin::<Gain>().expect("valid declarations");
    let driver = Driver::of(&parts);
    let saved = Arc::clone(parts.saved());
    (Gain::new(params, parts), driver, saved)
}
```

Then it activates the plugin and takes learn's audio side from the driver,
as an activation does, and arms the gain through the driver, as the page's
Learn does:

```rust
/// Arms learn on the gain, as the page's Learn does.
fn learn_gain(driver: &Driver) {
    let armed = driver.with_learn(|learn| learn.arm(gain_id(), Takes::CONTROLLER));
    assert_eq!(armed, Some(Ok(())));
}
```

It runs a controller through learn's audio
side and then the processor, ticks the driver, and saves and reloads to check
the mapping survives.

A plugin that keeps its `Parts` needs no driver in its tests.
`hapto_host::play::Play` runs it on the engine that every exporter drives.
`with_plugin` runs a closure with the plugin on its main thread, which calls
what the plugin makes public: a method that arms learn on those `Parts`, or
the method that a command calls. `midi1` and `render` then play a block, in
which the engine runs learn's audio side where a host's block has it, and
`tick_until` ticks the plugin until its work is done. The gain drops its
`Parts` in `new`, so its learn test keeps the driver.

An effect plays audio through the same `Play`. `render_through` takes a slice
for each input channel and returns the output as a `Sound`, whose `peak` and
`rms` give its level over any frames:

```rust
#[test]
fn the_gain_applies_to_audio_played_through_it() {
    let mut play = Play::<Gain>::new(48_000.0);
    let params = play.app().params();
    let gain = params.id(GAIN).expect("declared");
    // +6 dB, as a host's automation writes it, in the host's 0 to 1.
    let plus_six = params.decl(gain).kind.normalize(6.0);
    params.audio().host_write(gain, plus_six);
    let (left, right) = ([0.5_f32; 2048], [-0.25_f32; 2048]);
    let sound = play.render_through(&[&left, &right]);
    // The gain takes 20 ms to arrive, which is 960 frames at 48 kHz.
    let factor = db_to_gain(6.0);
    assert!(sound.rms(0..960) < 0.5 * factor);
    assert!((sound.rms(960..2048) - 0.5 * factor).abs() < 1e-6);
}
```

Run the example's tests, this guide's check among them, with:

```sh
cargo test -p hapto-example-gain
```

[docs/testing.md](testing.md) says what each CI lane proves.

## 9. A page in the host's window

The gain's editor is a page: a slider on the gain, which the page draws on
`useControl`, a meter of the output's level, a field for the label, a Learn
button and the plugin's version, a small Vite and React app in
[`examples/gain/page`](../examples/gain/page/src/Gain.tsx) on the `@hapto/page`
hooks. The page imports them from bindings that the gain's standalone app
writes from the gain's code, for `cargo hapto` (section 11), so they are typed
by the gain's parameters, commands and values. Its
`vite.config.ts` holds one Vite plugin, from
`@hapto/page/vite`, which gives the page a relative base, a build target for
every web view and one React. `npm run build` there writes the page to
`page/dist`, and the gain's [build script](../examples/gain/build.rs) embeds
every file there in the plugin, whatever its name:

```rust
fn main() -> Result<(), hapto_build::Error> {
    hapto_build::embed_page()
}
```

Cargo watches `page/dist`, so the next Cargo build after `npm run build` embeds
the page, and Cargo never runs Node. Until the page is built, the plugin offers
no editor but a dev server's (below). The plugin's `editor` takes its editor's
parts, which hold the plugin's info and the handle that the page writes the
parameters through, and `hapto_webview::page!` makes a
[`Page`](../crates/webview/src/lib.rs) of them and the files that
`include_page!()` includes. The plugin adds a size and its values:

```rust
fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
    hapto_webview::page!(parts)
        .with_size(Size {
            width: 420,
            height: 300,
        })
        .values(&self.values)
        .into_editor()
}
```

The values are the fields of a struct that derives `ValueFields`, each keyed
by its field's name:

```rust
/// The values that the page shows, each keyed by its field's name.
#[derive(Debug, ValueFields)]
struct GainValues {
    /// The instance's name, which the page renames. It is saved, and a rename
    /// is one undo step.
    label: Value<String>,
    /// The output's peak level, left and right, where 1 is full scale.
    level: LiveValue<[f32; 2]>,
}
```

The plugin names the struct in its `impl Plugin`:

```rust
const VALUES: Values = Values::fields::<GainValues>();
```

`values` binds each field for the page. The label is the same value that
the plugin saves and undo records, which the page reads with
`useValue("label")`. The page shows
it as the plugin holds it, whatever changed it, a load or an undo included,
and a rename from the page is the user's write, which undo records as it does
the plugin's own sets and the plugin saves. A value crosses as the JSON
serde writes for its type, and the generated bindings give each key that type,
so the label reaches the page as a `string`. The field keeps the text being
typed only until
Enter or the field loses the focus, and stores it only when it differs from
the label, so a load while the field is idle shows at once and a click into
the field and out stores nothing. Escape drops the text typed and shows the
label again.

A value that the plugin works out, such as a file's name, can be written from
`idle` at each tick with [`set_if_changed`](../crates/params/src/value.rs),
which sends the page only what changed. If each value of a struct starts at its
type's default, `MyValues::new(parts.set())` makes the struct.

A command is for what is not state, such as the version that the page asks for
once and shows beside its title, or a write that the plugin must check or
refuse. The page's commands are the plugin's own methods, in an impl
block marked `#[hapto_host::commands]`:

```rust
#[hapto_host::commands]
impl Gain {
    /// The plugin's version, which the page shows in its header.
    pub fn version(&self) -> &'static str {
        Self::INFO.version
    }
}
```

Each function of the block is a command under its own name, so the gain's other
methods sit in another impl block. The plugin names the block in its
`impl Plugin`, which the macro checks:

```rust
const COMMANDS: Commands<Self> = Commands::methods();
```

The page calls one with the `run` that `useCommand("version")` returns. It
sends its arguments as an object keyed by the parameter names, and returns a
promise of the result. [The page package's README](../page/README.md) lists
what else the hook returns. The call waits for the plugin's next
tick, which runs the method with the plugin borrowed mutably, before `idle`, so
`idle` sees what the command did. A parameter or a value that the
page writes doesn't wait, so a write that the page sends after a call and before
that tick takes effect before the command runs, and a page that needs the write
to come second awaits the call. An `Err` rejects the page's call with its text.
The app writes the commands' types into the same bindings, so a renamed method
fails the page's type check, and `Driver::call` calls a command as the page
does, for a test, as the gain's own tests do. A type of the plugin's own that a
command takes or returns derives `ts_rs::TS` beside serde's derives, so the
plugin depends on `ts-rs = "12"`, the version that Hapto uses.

A plain command returns at once. Long work, such as loading a file, goes in an
`async fn` command, which runs on Hapto's tokio runtime as Tauri's async
commands run on Tauri's, so the code between its awaits never runs on the host's
threads. It takes a `PluginHandle<Self>` in place of `self`, whose `with` runs a
closure with the plugin at its next tick, and a `hapto_host::ipc::Channel<T>`
streams its progress to the page, which passes `new Channel<T>()` from
`@hapto/page`. The [`commands` macro's docs](../crates/host/src/lib.rs) show
one. A plain command, or a `with` closure, that shows a modal dialog holds the
plugin while the dialog is open, so the host's calls that need the plugin are
refused meanwhile, as they are during `idle`.

What a command loads for the processor, such as a sample or an impulse response,
goes through a `Handoff`. The plugin makes one with `parts.handoff()` in `new`,
gives each activation's processor its `receiver()`, and calls `send` with what
was loaded. The processor calls `take_newest` at the top of each block and plays
the value through `get_mut`. Hapto frees a value that was replaced, so the audio
thread never does. A value outlives the activation, so a plugin clears one that
suits one sample rate alone. [The handoff's
docs](../crates/host/src/handoff.rs) show a small player.

An instrument's keyboard on the page plays its keys through commands too. The
plugin keeps a `MidiSender` from `parts.midi_sender()`, and a command sends a
note-on or a note-off with it, which the processor reads in its next block's
MIDI. The [sender's docs](../crates/host/src/midi_sender.rs) show one.

MIDI learn needs no command. A parameter's state carries its learn, which
`useParam` gives as `learn`: `"armed"` while learn waits for a controller,
`"learned"` while one drives the parameter, `"unavailable"` where learn can't
drive it, and `"off"` otherwise. Its `controller` names the controller that
drives the parameter, such as `"CC 20 on channel 2"`, which the gain's page
shows beside its Learn button. Its `learnController` arms learn on the
parameter, as that button does, `cancelLearning` stops learn waiting, and
`forgetController` forgets the controller. A right-click on a
control made with `useControl` opens the parameter's menu. It is the host's
own menu where the host offers one through VST3, as Cubase does, with the
host's items first, and the system's elsewhere. Learn and Forget come next,
then the page's own items, such as the gain slider's Reset:

```tsx
const control = useControl(gain, {
  drag: "horizontal",
  travel: TRACK,
  menu: [{ text: "Reset", action: gain.reset }],
});
```

A page that draws its own menu reads the same items from `listMenu`, as
[the page's README](../page/README.md#menus-and-midi-learn) shows. An instrument
that names its pedals in `Plugin::REMAPS` shows and teaches each one with
`useRemap`, as [the README](../page/README.md#remaps) shows too.

A command has the same signature on every system, because the page's types must
match on each, so the macro refuses a `#[cfg]` on a command. Code that differs
between systems goes in a function that has a version for each system, which the
command calls, as the second example in [the macro's
docs](../crates/host/src/lib.rs) shows.

The page writes the gain through a clone of the parts' handle, as a user would:
one host gesture and one undo step per drag. The VST3 exporter opens the editor
in the host's window on Windows, Linux and macOS, follows its size and scale,
and ticks it after each idle. Elsewhere `into_editor` gives `None`, and the host
shows its own controls. On Linux the page runs in a helper program,
`hapto-webview-helper`, which the editor looks for beside the module, so that
the host's process loads no GTK. A debug build loads the page from Vite's dev
server, with hot reload, when `HAPTO_PAGE_DEV_URL` holds the address `npm run
dev` prints, whether or not the page was built in; with no files and no dev
server, `into_editor` gives `None`.

The page takes the keyboard when it is clicked, and gives it back to the host
once nothing on it needs keys: after a click on the background or a drag of
the slider, the space bar starts the host's transport again, and while the
label field has the focus, every key is the field's. A field, a `select` and
editable content keep the keys with no code of the gain's, and so does the
slider while it has the focus from the keyboard. Any other control of a page's
own that takes keys, such as a canvas, says so with an attribute, on itself or
on any element around it:

```tsx
<canvas tabIndex={0} data-hapto-keys />
```

In Ardour, the host's single-key shortcuts, such as the space bar and Return,
reach Ardour before a field on the page, until the user turns on the keyboard
button in the plugin's window. Ardour treats every plugin editor that isn't
built with GTK this way, so the page needs nothing of its own for it.

The page's components have tests of their own, which need no plugin, in
[`Gain.test.tsx`](../examples/gain/page/src/Gain.test.tsx). `mockWebView`
from `@hapto/page/mocks` fakes the plugin's window, as Tauri's `mockIPC` fakes
a Tauri app's Rust side. It replies to the page with the parameters and
values that the test gives, replies to each command with what the test's
`invoke` returns, and records what the page sends. `clearMocks` after each
test closes the page's client, so the next test starts with a new one:

```tsx
afterEach(() => {
  cleanup();
  clearMocks();
});

test("shows the gain and the version", async () => {
  mockWebView({
    params: { gain: { normalized: 0.5, text: "-24.0 dB" } },
    invoke: (command) => (command === "version" ? "1.2.0" : null),
  });
  render(<Gain />);
  await screen.findByText("v1.2.0");
  expect(screen.getByText("-24.0 dB")).toBeTruthy();
});
```

`npm test` in the page's folder runs them in jsdom, which the page's
`vite.config.ts` names. A crate that `cargo hapto init` writes has no page
tests. Its author adds them as the gain's page does: vitest, jsdom and Testing
Library in the page's `devDependencies`, a `test` script that runs
`vitest run`, `test: { environment: "jsdom" }` in `vite.config.ts`, and the
components in a module of their own, which `main.tsx` mounts.
[Testing a page](../page/README.md#testing-a-page) has the details.

### A level meter

The level is a [`LiveValue`](../crates/params/src/live.rs), which the processor
writes and the page only reads. `new` makes it at silence:

```rust
let level = LiveValue::new([0.0, 0.0], parts.set());
```

Each activation's processor takes a writer of its own, as `activate` in
[section 3](#3-the-plugin-and-its-parts) shows, and writes each channel's peak
at the end of each block:

```rust
self.level.write_max(block.audio.peaks());
```

The page gets the level at each tick, about 60 times a second, and several
blocks may run between two ticks. So `write_max` keeps the largest level of
each channel until a tick has taken it, and a short peak always shows. The
processor writes it in every block, even one that the bypass plays, because the
page goes on showing the last value written. The write never waits or
allocates, whether or not a page is open. The meter falls to silence once the
host deactivates the plugin or stops running its blocks.

The page reads it with `useValue`, whose result has no `set` here, because the
bindings declare the level `readonly`. A component of its own draws it, so that
no other part of the page renders again at each tick. `useFalling` lets each bar
rise at once and fall gradually, as a meter does:

```tsx
/** One channel of the meter, in dB, which falls by 24 dB a second. */
function Bar({ name, peak }: { name: string; peak: number }) {
  const decibels = useFalling(Math.max(-60, 20 * Math.log10(peak)), 24);
  return <meter aria-label={name} min={-60} max={0} value={decibels} />;
}

/** The output's peak level, with a bar for each channel. */
function LevelMeter() {
  const level = useValue("level");
  const [left, right] = level.value ?? [0, 0];
  return (
    <div className="row">
      <span className="name">Level</span>
      <div className="meter">
        <Bar name="Left" peak={left} />
        <Bar name="Right" peak={right} />
      </div>
    </div>
  );
}
```

A level that hasn't changed sends no message. So code that lowers the meter a
little as each value arrives, as a JUCE editor's timer does, would stop partway
down. `useFalling` draws the fall itself.

Other values go the same way. `write` sends the newest, such as the keys that a
synth holds down, and `merge` combines what several blocks wrote, as
[`LiveWriter`](../crates/params/src/live.rs)'s docs show. `write_with` sends the
newest too, but changes the last value written in place, so the writer puts
none of a large value on the audio thread's stack. A value of more than 16
KiB, such as a view of every key, is made, written and read by reference, as
[`LiveValue`](../crates/params/src/live.rs)'s docs show. `ValueFields::new`
makes one from its type's default. A live value's type is `Copy`. For the keys
Hapto has
[`KeySet`](../crates/host/src/key_set.rs), a bit each, which the page gets as a
list of key numbers. A processor collects one from the notes that its tracker
holds.
[`ValueFields`](../crates/host/src/values.rs)'s docs show a type of the plugin's
own that goes the same way, a spectrum.

To keep a reading, such as a clip light that stays lit until it is clicked, read
the level in `idle` and store what it shows in a value of its own. The gain
could hold a `clipped: Value<bool>` beside the level. Its `idle` would call
`self.values.clipped.set_if_changed(true)` when `self.values.level.get()` has a
peak above 1, and the page would call `clipped.set(false)` when the light is
clicked. Each tick takes the level before it runs `idle`, and the level is the
largest since the tick before, so no clip is missed.

## 10. Build and bundle the module

`export_vst3!(Gain)` at the top of the crate's `lib.rs` turns the `cdylib` into
a VST3 module, under the crate's own `vst3` feature from the manifest above.
One command, in any shell, builds the page, then the module in release, lays
out its bundle and installs it:

```sh
cargo hapto build -p hapto-example-gain --install
```

`cargo hapto` is the plugin author's command, the `cargo-hapto` crate in
`crates/cli`; this repository runs it through an alias, and [your own
crate](#your-own-crate) installs it. Run from inside a plugin crate's folder,
or in a workspace with one plugin, it needs no `-p`. It runs `npm ci` in
`page/` when `node_modules` is missing or older than the lockfile, or `npm
install` when the page has no lockfile yet, then `npm run typecheck`, when the
page has that script, and `npm run build` every time. Vite's build strips the
page's types without checking them, so the check is what stops a page whose
keys or commands disagree with its generated types, so neither that page nor a
stale one reaches the bundle.
`--no-page` skips the page for a Rust-only rebuild.

Before the page, `build` builds the crate's standalone binary from section 11
in debug, which writes the page's bindings, `src/generated/hapto.ts`, so a
crate with a page needs
that binary. On Linux the binary's build needs alsa-lib's headers, as section
11 says. In CI, `build` checks the bindings instead of writing them, as
`cargo hapto check` does, and fails when they are out of date.

`--debug` bundles the debug build instead, for working on the page in the host:
run `cargo hapto serve`, and start the host with `HAPTO_PAGE_DEV_URL` set to the
address it prints, and the page reloads as you edit it. From PowerShell,
`$env:HAPTO_PAGE_DEV_URL = "http://127.0.0.1:5173"`, then the host's executable
from that shell. The DSP runs unoptimised in that build, so listen to a release
bundle. The bundle goes to `target/bundle/Hapto Example Gain.vst3`, named from
`[package.metadata.hapto]`. `--install` copies it to the per-user VST3 folder,
`%LOCALAPPDATA%\Programs\Common\VST3`, which needs no administrator;
`--install-system` copies it to `C:\Program Files\Common Files\VST3` instead,
from an administrator's shell. On Linux the folders are `~/.vst3` and
`/usr/local/lib/vst3`, and on macOS `~/Library/Audio/Plug-Ins/VST3` and
`/Library/Audio/Plug-Ins/VST3`. The second needs root on both, so run the
command without `sudo`, and when the copy is refused, run the commands that its
error prints. Either warns when the other folder holds a bundle of the same
name, since the host then picks one. Rescan in the host, and it opens the page
as the plugin's editor.

A plugin that ships files with it, such as samples or an impulse response, lists
them under `resources` in `[package.metadata.hapto]`, each a path from the
crate's folder, as in `resources = ["room.wav", "presets/"]`. `build` copies
each into the bundle's `Contents/Resources` under its own last name, a folder
with all that it holds, and the plugin finds them with
`hapto_host::resources_folder()?.join("room.wav")`. A listed path that is not
there fails the command before it builds anything. `cargo hapto dev` copies the
same files beside the app that it runs, once as it starts, so the same call
finds them there. A test finds none, and reads the file from the crate, as
`concat!(env!("CARGO_MANIFEST_DIR"), "/room.wav")` names it.

A plugin that ships its standalone app as well says so with `standalone = true`
in `[package.metadata.hapto]`. `build` then builds the binary from section 11
once more, in release and without the features that `dev` adds, and lays the
app out beside the bundle. On Windows and Linux the app is the folder
`target/bundle/Hapto Example Gain`, which holds the program with the listed
resources beside it, and on Linux the page's helper too. On macOS it is
`target/bundle/Hapto Example Gain.app`, signed as the bundle is, with the
resources in its `Contents/Resources`. The same `resources_folder` call finds
the files from the app. `--install` copies the bundles and leaves the app where
it is.

The app is a second build, so `--format` narrows a run to the outputs that it
names: `--format vst3` while you work in a host, `--format standalone` for the
app alone, and a list such as `--format vst3,standalone` for more than one. It
refuses `standalone` for a crate whose manifest doesn't ship the app, and `au`
where no component is built.

What the command lays out: a VST3 bundle is a folder, and on Windows the
library goes in as the module itself, under the architecture's folder, as CI
lays out the EQ's bundle:

```sh
cd examples/gain/page && npm ci && npm run typecheck && npm run build && cd ../../..
cargo build -p hapto-example-gain --release
bundle="target/bundle/Hapto Example Gain.vst3"
mkdir -p "$bundle/Contents/x86_64-win"
cp target/release/hapto_example_gain.dll \
  "$bundle/Contents/x86_64-win/Hapto Example Gain.vst3"
```

On Linux the library keeps its `.so` suffix, under `Contents/x86_64-linux/`,
with the page's helper, `hapto-webview-helper`, beside it. Building the helper
needs WebKitGTK's and GTK's headers, as section 11 says.

On macOS the module goes in `Contents/MacOS` with no suffix, as one universal
file for Apple silicon and Intel Macs. An `Info.plist` and a `PkgInfo` go in
`Contents`, and the command signs the bundle ad hoc. The `Info.plist` names the
plugin's `id` from `[package.metadata.hapto]`. The two builds need Rust's
standard library for both processors, which `rustup target add
aarch64-apple-darwin x86_64-apple-darwin` installs once.

`export_au!(Gain)`, under the crate's `au` feature, makes the same module an
Audio Unit as well, on macOS. There the command lays out `target/bundle/Hapto
Example Gain.component` beside the VST3 bundle, with the same universal module
in it. Its `Info.plist` describes the component from a record that `export_au!`
puts in the module: its type, `aufx` for an effect, `aumf` for an effect that
takes MIDI or `aumu` for an instrument, the plugin's `au-codes`, its vendor and
name, and tags from its category and features. `--install` copies it to
`~/Library/Audio/Plug-Ins/Components`, and `--install-system` to
`/Library/Audio/Plug-Ins/Components`, and then has macOS read its components
again, so a host started after the install finds the new build. A host that
already has the component loaded keeps the old code until you quit it. On
Windows and Linux `export_au!` exports nothing.

Logic, GarageBand and MainStage keep their own validation results, which the
command's rescan doesn't reset. While a component's version stays the same, one
that failed their validation stays disabled there until you select it in
Logic's Plug-in Manager and choose Reset & Rescan Selection.

The editor needs the WebView2 runtime, which Windows 11 ships; where it is
missing, the editor does not open, the fault report says why, and the audio
goes on. The page keeps its browser data in
`%LOCALAPPDATA%\dev.hapto.example-gain\WebView2`.
[pluginval](https://github.com/Tracktion/pluginval) checks a bundle without a
host. CI runs version 1.0.4 on the EQ's bundle with these options; for the
gain's:

```sh
pluginval --strictness-level 5 --validate-in-process --skip-gui-tests \
  "target/bundle/Hapto Example Gain.vst3"
```

`cargo hapto validate -p hapto-example-gain` builds the release bundle and runs
that, with the pluginval on the `PATH`, or the one `PLUGINVAL` or `--pluginval`
names. On macOS it also installs the component for you and runs `auval -strict`
on it twice, in `auval`'s own process and out of process, because macOS loads
some components for a host in a process of their own. `auval` finds only the
components that the desktop session lists, so run it in a Terminal on the Mac,
not over SSH.

On Windows, once a plugin's editor has opened, a host keeps the module's file in
use until the host exits, so quit the host before you install the bundle again.
Until then the command's copy fails and says so. On Linux and macOS the install
replaces the bundle's files while a host runs, and the host loads the new build
when it starts again.

Open: CI validates the EQ's and the MIDI probe's bundles on Windows, Linux and
macOS but not the gain's, so no CI run checks a bundle that carries the page's
helper.

### Sign a release

What `build` lays out has no signature that other people's computers trust.
macOS refuses a downloaded plugin that Apple hasn't notarized, and Smart App
Control on Windows 11 can block a module that has no signature. `cargo hapto
build --sign` signs the bundles, and the app when it ships, as the manifest
says:

```toml
[package.metadata.hapto.sign.macos]
identity = "env:MACOS_IDENTITY"
notary-profile = "example-notary"

[package.metadata.hapto.sign.windows.artifact-signing]
endpoint = "https://eus.codesigning.azure.net"
account = "example"
certificate-profile = "release"
```

A value that starts with `env:` names an environment variable that holds the
setting. Use one for a password and for anything else that shouldn't be in the
repository. The command fails before it builds anything when a setting, a tool
or a Mac's certificate is missing. It can't check an Artifact Signing account
that early, so a wrong sign-in there shows after the build.

A run with `--sign` that fails never puts an unsigned build in place of a signed
one. A `cargo hapto validate` or a `build` without `--sign` does, because each
lays its bundles out in the same folder. So validate first, and sign last.

On macOS you need a membership of the Apple Developer Program and a certificate
of the kind "Developer ID Application" in the Mac's keychain, which only the
holder of the developer account can create. `identity` is the certificate's
name, a part of the name, or its SHA-1 hash, as `security find-identity -v -p
codesigning` lists them. `notary-profile` is a name of your choice, under which
`xcrun notarytool store-credentials` keeps your account in the keychain. That
command asks for an app-specific password, which you make at account.apple.com,
and not for the account's own. The table takes one way to sign in. If CI signs
as well, use an API key from App Store Connect everywhere:

```toml
[package.metadata.hapto.sign.macos.notary-key]
file = "env:NOTARY_KEY_FILE"
id = "env:NOTARY_KEY_ID"
issuer = "env:NOTARY_ISSUER"
```

`file` is a path from the crate's folder. Use a team's key. A key of your own
has no `issuer`, and Apple's pages disagree on whether the notary service takes
one. The CI machine needs the certificate in its keychain too.

The command signs each bundle with the hardened runtime and a timestamp, sends
all of them to Apple's notary service together, and waits for the answer, which
usually takes a few minutes. When Apple accepts them, they move into
`target/bundle/`, and the command staples Apple's ticket to each. When Apple
refuses them, the command prints what Apple found wrong.

On Windows, `artifact-signing` signs through Microsoft's Artifact Signing.
[Microsoft's
quickstart](https://learn.microsoft.com/azure/artifact-signing/quickstart) shows
how to create the account and the certificate profile. `endpoint` is the address
of the account's region. The person or the program that signs needs the role
"Artifact Signing Certificate Profile Signer", which the owner of the account
doesn't have by default. `winget install -e --id
Microsoft.Azure.ArtifactSigningClientTools` installs the tools. Sign in with `az
login` from the Azure CLI, which is a separate install, or in CI with the
variables `AZURE_TENANT_ID`, `AZURE_CLIENT_ID` and `AZURE_CLIENT_SECRET`.

For any other certificate, such as one on a hardware token, give the command
that signs one file, in which `{file}` stands for the file:

```toml
[package.metadata.hapto.sign.windows]
command = [
    "signtool", "sign", "/a", "/fd", "SHA256",
    "/tr", "http://timestamp.example.com", "/td", "SHA256",
    "{file}",
]
```

The command runs from the crate's folder, once for each program and library that
has no signature yet. A library from another company that is already signed
keeps its signature. The program is one on the PATH or a path from the crate's
folder, and a script needs its extension, such as `sign.cmd`. `signtool` is on
the PATH in a developer prompt of Visual Studio, and elsewhere it needs its
whole path.

With `--install`, the signed bundles are the ones installed. A debug build can't
be signed, and on Linux `--sign` is refused, because no host there checks a
plugin's signature. The command makes no installer and no disk image.

Open: no run has signed with a real Developer ID or a real Artifact Signing
account yet.

## 11. Run it while you edit it

A host keeps a plugin's module loaded until it exits, so a change to Rust
means quitting it and installing again. The gain also builds as an app of its
own, with no host: a binary behind its `standalone` feature, at the end of its
manifest,

```toml
[[bin]]
name = "hapto-example-gain-standalone"
path = "src/bin/standalone.rs"
required-features = ["standalone"]
```

whose `main` is one call:

```rust
fn main() -> std::process::ExitCode {
    hapto_standalone::main::<hapto_example_gain::Gain>()
}
```

[`hapto_standalone::main`](../crates/standalone/src/lib.rs) runs the plugin
through Hapto's standalone exporter, the same engine the VST3 exporter
drives: it opens the plugin's editor in a window, plays a test signal through
the plugin to the system's audio output, and ticks it as a host's timer
would. A plugin that takes MIDI hears every MIDI input the computer has; to
choose them, or the outputs a plugin that sends MIDI sends to, the binary
builds a `hapto_standalone::App` instead. One command runs it:

```sh
cargo hapto dev -p hapto-example-gain
```

It starts the page's dev server, builds the binary in debug, has it write the
page's bindings from the plugin's code, and
runs it with the page from the server, so an edit to the page shows at once.
`cargo hapto check` checks the bindings for CI and writes nothing.
An edit to any member's Rust rebuilds it while the app plays on, then asks
the app to quit and starts the new build. The app keeps the plugin's saved
block in `target/hapto/dev/hapto-example-gain/` as it quits and each second
it changed, and loads it as it starts, so the gain, the mode and the label
come back after each rebuild. Close the window to end it. The plugin's
inputs hear silence unless you ask for a test signal: `--signal sine`, a 440
Hz sine at -24 dBFS, or `--signal noise`, white noise at the same level.
`--release` runs the optimised build, to listen to the DSP.

A plugin that takes MIDI also gets a keyboard, in a window below its own, so
an instrument sounds on a computer with no MIDI device. The mouse plays it.
So do the computer's keys while its window has the focus: `A` to `K` are the
white keys of one octave, the row above has the black keys, and `Z` and `X`
move it an octave down and up. It lights the keys that a MIDI device plays
too. Closing it ends its notes, and it stays closed until the command runs
again. The gain gets one because it takes MIDI for learn, though it does
nothing with a note.

`--host` alone runs the same binary through the dev host instead: the gain
goes through a plugin format, as a host meets it, in process. In VST3 it is
the exporter's own COM interfaces, ticked by the exporter's timer, with its
editor as the exporter's view; in the C interface, the table the JUCE adapter
drives, with no editor. The window is the gain's, as in a host, with a bar
across the top that names the format and the audio. Its Settings button
opens the settings window, a tab for each thing the host sees. Its header
switches the format: the app quits keeping the saved block and the format,
and the command starts it again in the other, so a block one format saved
loads in the other. The Audio tab changes what a host changes: the sample
rate, of those the device takes, and the most frames a block holds, each by
reactivating the plugin as a host does, and how blocks are cut, as the
device asks, at the maximum, at random, or at awkward lengths such as 1
frame, none, and one past the maximum, which a graph of the last blocks
shows. The sound is the same whatever the cut, so a click or a change in it
is the plugin's. It also stops and starts processing, and picks the test
signal. Parameters lists them as the host does, with a control for each.
MIDI lists the computer's MIDI devices with a switch for each, and the dev
host passes their MIDI as a host of the format does.
Activity logs what the plugin told the host, the gestures, the restarts and
a change to state the host does not list, what the dev host did to the
plugin, and each MIDI message. State shows the saved block and whether
the plugin took it; a block it refused is kept for the next run rather than
saved over. The binary needs nothing more for it: the command builds it with
`hapto-standalone`'s `dev-host` feature.

In a real host, the debug bundle loads its page from the dev server too.
`cargo hapto build --debug --install` installs the bundle, `cargo hapto
serve` runs the server until Ctrl+C, and the host, started with
`HAPTO_PAGE_DEV_URL` set to the address `serve` prints, reloads the page as
it changes. A change to Rust needs the bundle built and the host started
again; the server goes on. The dev host stands in for none of these: a real
host's quirks are what it cannot show.

The app and its dev host (`--host`) run on Windows, Linux and macOS. On macOS
the window is an AppKit window, and the app plays through the system's default
output. On Linux the windows are X11 windows,
which XWayland shows on a Wayland desktop, and the app plays through ALSA's
default device, which PipeWire or PulseAudio serves on a desktop. With
`hapto-standalone`'s `pipewire` feature, the app plays through PipeWire by
default when PipeWire is running with an audio output, as a node named after the
plugin. A plugin crate turns the feature on in its own `standalone` feature, as
`standalone = ["dep:hapto-standalone", "hapto-standalone/pipewire"]`. The build
then also needs libclang and the headers of PipeWire 0.3.49 or newer, which
Debian and Ubuntu package as `libclang-dev` and `libpipewire-0.3-dev`, and the
app needs PipeWire 0.3.49 or newer to run. `--audio alsa` or `--audio pipewire`
chooses the audio system for one run, and `cargo hapto dev --audio pipewire`
builds the app with the feature. `App::with_audio` chooses it in the app's code.
`cargo hapto dev` builds the page's helper too and puts it beside the app.
Building the app and the helper there needs the headers of alsa-lib, WebKitGTK
4.1 and GTK 3, which Debian and Ubuntu package as `libasound2-dev`,
`libwebkit2gtk-4.1-dev` and `libgtk-3-dev`, and the window needs
`libxkbcommon-x11-0`. `cargo hapto build` and `cargo hapto check` build the app
too, to write the page's bindings, so they need alsa-lib's headers, and
PipeWire's and libclang when the crate turns on the `pipewire` feature. The
computer's MIDI inputs reach the plugin, as the app's
`App` says, but no automation does: the app is the host, and an edit the
page makes lands in the parameters with no one else to tell.

## 12. When a host refuses the plugin

Hapto catches a panic where a host calls in and answers the call as refused,
so the host never crashes on it. To a user the plugin goes quiet, or does not
load, and the host says little about why. Hapto counts each such fault and
writes one line for the first of each kind
([`faults.rs`](../crates/host/src/faults.rs) has the rule in full). The line
starts with `hapto:` and says what happened. Where it goes depends on where
the plugin runs:

- **In `cargo hapto dev`**, the terminal that ran the command. The window's
  title counts the faults.
- **In the dev host**, `cargo hapto dev --host`, the same terminal. The bar
  shows the count, and so does the settings window's Faults tab. Start here:
  the plugin runs through the format as it does in a host, and nothing is
  hidden.
- **In a host on Windows**, an attached debugger alone, because a plugin in a
  host has no terminal. A debugger attached to the host shows the line, and so
  does Sysinternals' DebugView with no debugger.
- **In a host on macOS or Linux**, the host's standard error. Start the host
  from a terminal to read it. On macOS that is the program under
  `Contents/MacOS` in the host's bundle.

Three lines come up first for a new plugin:

- **"no instance was built, since a declaration was refused"**, with the
  plugin's name and the reason, such as a key that two parameters share
  (section 1). The host lists the plugin and can't create it.
- **"no instance was built, because the plugin is `Send` and dropped
  parts"**, in the C interface alone (section 3). The test of the C interface
  that `cargo hapto init` writes fails for the same reason before any host
  loads the plugin.
- **"a call from the host panicked and was answered as refused"**. The panic's
  own message goes to standard error from Rust's panic hook, which a host on
  Windows shows nowhere, so run the same steps in the dev host to read it.

A test meets a fault sooner than a host does: `Play` fails a render or a
tick that had one, and `hapto_host::boundary_faults()` counts them for the
process ([testing.md](testing.md)).

Open: Hapto writes no log file. A fault in a host with no terminal and no
debugger attached leaves nothing to read afterwards.

## Your own crate

Install the command from a checkout of Hapto, check the machine with it, then
let it write the crate. On Linux, `cargo install` needs a C compiler first,
which Debian and Ubuntu package as `build-essential`.

```sh
cargo install --locked --path hapto/crates/cli
cargo hapto info
cargo hapto init my-plugin --vendor "My Company"
cd my-plugin
cargo hapto dev
```

`info` says what to install for each tool or library that is missing, too old
or unusable. On Linux it names the packages on Debian and Ubuntu, and gives the
`apt install` line of them. Its first line names the commit that the command
was built from, as `cargo hapto --version` does. When the checkout has moved
past that commit, install the command again.

`init` writes a smaller plugin than the gain, in a folder of its own: a gain
in dB and a bypass, its page with a knob and a switch, the standalone binary of
section 11, which writes the page's bindings, and tests through the VST3
exporter (section 8) and the C interface. `--kind instrument` writes an
instrument instead, a sine at a level in dB for each note that a MIDI keyboard
plays, and `--no-page` leaves out the page of either kind, so a host shows its
own controls. The crate is a
workspace of its own; delete its `[workspace]` table to make it a member of
another. Its identity comes from the folder's name and the flags: the
package, the type (`MyPlugin`), the name hosts show (`--name`, `My Plugin`
by default), the vendor, a reverse-DNS id (`--id`, `com.mycompany.my-plugin`
by default), a fresh UUID for `vst3-class-id`, a fresh AU subtype and a
manufacturer code from the vendor. A host knows a plugin by its ids for good:
a crate copied from another plugin, the gain among them, keeps that plugin's,
and every host takes one for the other.

Hapto's crates are not published yet, so the crate takes them, and its page
takes `@hapto/page`, from a checkout by path: the one `--hapto` names, or the
one the command was built from. Every Hapto crate comes from the same place,
since before 1.0 a minor version may break the API, and the command warns
when the crate's lockfile pins another `hapto-host` than its own version.

## Where to read on

- [ARCHITECTURE.md](../ARCHITECTURE.md) follows a host's call to your block.
- Each crate's overview has its invariants and one worked example:
  [params](../crates/params/src/lib.rs), [undo](../crates/undo/src/lib.rs),
  [session](../crates/session/src/lib.rs), [learn](../crates/learn/src/lib.rs)
  and [host](../crates/host/src/lib.rs).
- The [glossary](glossary.md) defines the words Hapto uses in a sense of
  its own.
- The example EQ shows a larger processor, with the allocation gates and the
  parity tests that prove it.
- [docs/style.md](style.md) is how code and docs are written here.
