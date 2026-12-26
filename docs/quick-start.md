# Quick start

This page takes you from a checkout of Hapto to a plugin of your own that
runs, that you have changed once, and that loads in a host. It gives the
steps and what you see after each. The reasons are in [the
guide](first-plugin.md), which each step links.

## Before you start

- A checkout of Hapto, in a folder named `hapto` here.
- Rust 1.101 or newer, from [rustup](https://rustup.rs).
- [Node.js](https://nodejs.org) with npm, for the plugin's page.
- On Linux, a C compiler, which Debian and Ubuntu package as
  `build-essential`.
- A host that loads VST3, or on macOS Audio Units, for the last step alone.

## Make a plugin

From the folder that holds the checkout, install the command, check the
machine with it, and let it write the crate:

```sh
cargo install --locked --path hapto/crates/cli
cargo hapto info
cargo hapto init my-plugin --vendor "Your Company"
cd my-plugin
```

`info` names each tool or library that is missing and says what to install.
`init` writes an effect, which is a gain in dB and a bypass, with a page that
has a knob and a switch. The vendor is the name hosts show, and `init` makes
the Audio Unit's manufacturer code and the reverse-DNS id from it, which must
not change once the plugin ships. `--kind instrument` writes an instrument
instead, and `--no-page` leaves out the page of either. The crate takes
Hapto's crates from the checkout by path, so a pull changes them. Install the
command again after a pull, so that it matches them. [Your own
crate](first-plugin.md#your-own-crate) has the flags and what the ids are
for.

## Run it

```sh
cargo hapto dev --signal sine
```

The first build is the long one. Then the plugin opens in a window of its own
and plays a 440 Hz sine through it, so the knob changes what you hear.
Without `--signal` an effect's input is silence. An instrument needs no
signal, and gets [a keyboard](#if-it-is-an-instrument) to play.

On Windows, the firewall may ask once whether Node.js may accept connections,
because the page's dev server tests its port on every network as it starts. The
page works whether you allow it or cancel, because only your own computer loads
it. If you cancel, Windows also keeps other computers from any other server that
you run in Node.js, until you change that in the firewall's settings.

Leave the command running. A change to the Rust builds while the plugin
plays on, and then restarts it with its settings kept. A change to the page
shows at once. Close the window to end it. [Section
11](first-plugin.md#11-run-it-while-you-edit-it) has the rest. It also covers
`--host`, which runs the plugin through the dev host instead, in a plugin
format as a host meets it.

## Change it

Add a pan, first in `src/lib.rs`. The change declares a parameter, keeps its
value in the processor, scales the two channels in the block, and makes the
window taller for a second knob:

```diff
--- src/lib.rs
+++ src/lib.rs
@@
     #[param("bypass", "Bypass", false, bypass)]
     bypass: Bool,
+    #[param("pan", "Pan", -1.0..=1.0, 0.0, step = 0.01)]
+    pan: Float,
 }
@@
-                height: 160,
+                height: 240,
@@
     gain: f32,
+    pan: f32,
     bypassed: bool,
 }
@@
             gain: 1.0,
+            pan: 0.0,
             bypassed: false,
@@
-        let MyPluginParams { gain, bypass } = &self.params;
-        if !self.changes.moved([gain, bypass]) {
+        let MyPluginParams { gain, bypass, pan } = &self.params;
+        if !self.changes.moved([gain, bypass, pan]) {
             return;
         }
         self.gain = db_to_gain(gain.get());
+        self.pan = pan.get();
@@
-        let gain = self.gain;
+        let to_left = self.gain * (1.0 - self.pan).min(1.0);
+        let to_right = self.gain * (1.0 + self.pan).min(1.0);
         for [left, right] in block.audio.frames_mut() {
-            *left *= gain;
-            *right *= gain;
+            *left *= to_left;
+            *right *= to_right;
         }
```

Save it, and the plugin restarts in a taller window. Before the restart, the
command wrote the page's bindings, `page/src/generated/hapto.ts`, again, and
they now list `"pan"`, so the page can name it. In `page/src/main.tsx`, give
the knob its parameter's key and draw a second one:

```diff
--- page/src/main.tsx
+++ page/src/main.tsx
@@
-function Knob() {
-  const param = useParam(KNOB);
+function Knob({ name }: { name: "gain" | "pan" }) {
+  const param = useParam(name);
@@
-      <Knob />
+      <Knob name="gain" />
+      <Knob name="pan" />
```

The second knob appears as you save, and turning it moves the sine from one
speaker to the other. A key that the plugin does not declare is a type error
in your code editor, and `cargo hapto build` stops on it, because the
bindings come from the plugin's code. The page that `cargo hapto dev` serves
is not type-checked. Sections [1](first-plugin.md#1-declare-the-parameters)
and [2](first-plugin.md#2-write-the-processor) say what a declaration takes
and why the processor reads a parameter only when one moved, and [section
9](first-plugin.md#9-a-page-in-the-hosts-window) covers the page.

## Test it

The crate's tests drive the plugin through the VST3 exporter as a host does,
and make an instance through the C interface. One of them counts the
parameters that a host lists, which the pan made three:

```diff
--- tests/plugin.rs
+++ tests/plugin.rs
@@
-    assert_eq!(host.parameter_count(), 2);
+    assert_eq!(host.parameter_count(), 3);
```

```sh
cargo test
```

For a test of your own, [`Play`](../crates/host/src/play.rs) plays notes into
an instrument or audio through an effect and returns the sound. [Section
8](first-plugin.md#8-test-it-through-a-host) plays audio through the gain
with it, and the instrument's own tests play a note.

## Put it in a host

```sh
cargo hapto build --install
```

It builds the page and the plugin in release, lays out the VST3 bundle, and
on macOS the Audio Unit, and copies them to your user's plug-in folders.
Rescan in the host and add My Plugin to a track. [Section
10](first-plugin.md#10-build-and-bundle-the-module) has the folders and the
checks that `cargo hapto validate` runs.

When the host does not list the plugin, check that it scans the folder that
section 10 names, or install with `--install-system`. When it lists the
plugin and the plugin fails to load or stays silent, [section
12](first-plugin.md#12-when-a-host-refuses-the-plugin) says where Hapto wrote
the reason.

## If it is an instrument

Close the effect's window first, so that its dev server frees the page's
port. Then write an instrument beside the effect, and run it:

```sh
cd ..
cargo hapto init my-synth --kind instrument --vendor "Your Company"
cd my-synth
cargo hapto dev
```

A keyboard opens below the plugin's window, so it sounds on a computer with
no MIDI device. The mouse plays it, and so do the computer's keys while it
has the focus. `A` to `K` are the white keys of an octave, the row above has
the black keys, and `Z` and `X` move it an octave down and up.

Its `src/lib.rs` is a sine for each note, built from three things:

- [`Voice`](../crates/midi/src/voices/mod.rs) is one note's sound. The crate's
  `Sine` implements its four methods: `start`, `release`, `render` and
  `is_done`.
- [`Poly`](../crates/midi/src/voices/poly.rs) holds eight of them. Its `play`
  reads the block's MIDI, starts and releases the voices, keeps a note that
  a pedal holds, and renders them into the block. When all eight are busy a
  new note replaces one, by the rule in
  [`NoteTracker`](../crates/midi/src/voices/tracker.rs)'s docs.
- [`Expression`](../crates/midi/src/voices/expression.rs) is what `render`
  gets for its note. Its `pitch` already carries the bend and the tuning, so
  a voice reads one frequency.

## Where next

| You want | Read |
| --- | --- |
| A change that does not click | [The `Smoother`, in section 2](first-plugin.md#2-write-the-processor) |
| A delay's latency, or a reverb's tail | [Section 3](first-plugin.md#3-the-plugin-and-its-parts) |
| Undo and redo | [Section 4](first-plugin.md#4-undo) |
| A setting that a host does not automate | [Section 5](first-plugin.md#5-a-value-that-is-not-a-parameter) |
| MIDI learn | [Section 6](first-plugin.md#6-midi-learn) |
| A meter on the page | [A level meter](first-plugin.md#a-level-meter) |
| The held keys on a page | [`KeySet`](../crates/host/src/key_set.rs), sent as [the gain sends its level](first-plugin.md#a-level-meter) |
| Every command the crate takes | The crate's own `README.md` |
| How a host's call reaches your block | [ARCHITECTURE.md](../ARCHITECTURE.md) |
