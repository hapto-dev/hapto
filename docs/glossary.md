# Glossary

The words Hapto coins, or uses in a sense of its own. Each entry says what the
word means here and links the item or doc that owns it. An item's own docs are
the contract; this page is the map.

### Activation

The host's call that builds a processor:
[`Plugin::activate`](../crates/host/src/plugin.rs) takes a `ProcessSetup`, the
rate, block size and main bus layout the host chose, and allocates everything
the audio thread will touch. The plugin's [parts](#parts) are ticked first, so
a session the host loaded before it is applied by then. Deactivation hands the
processor back to the main thread, so what it holds is never freed on the audio
thread.

### Applying mark

The mark a thread holds while it applies a restore to a session participant, so
writes made on that thread record no undo step. It belongs to the thread, not
the plugin: another thread's writes meanwhile record as usual
([`RestoreClock`](../crates/params/src/clock.rs)).

### Arm

To make a learn target take the next controller that moves:
[`Learn::arm`](../crates/learn/src/mappings.rs) names the target and what it
takes (`Takes`). A new arm ends the last one.

### Async command

A [command](#command) written as an `async fn`, whose future runs on Hapto's
tokio runtime, as Tauri runs an async command. It reaches the plugin through a
[plugin handle](#plugin-handle), and streams its progress through a
[channel](#channel)
([the decision](decisions.md#d127-long-work-as-async-commands)).

### Audio-thread mark

A debug-build mark an exporter raises around everything a block runs. Under it,
a call to one of Hapto's locking types, a `Value` or a `Session` say, panics
([`hapto_params::audio_thread`](../crates/params/src/audio_thread.rs)).

### Block

Three senses:

- **A block**: one `process` call's audio and MIDI.
  [`Block`](../crates/host/src/audio.rs) holds its
  [`Audio`](../crates/audio/src/audio.rs) in place, in the processor's
  [layout](#layout), its MIDI in, decoded, and its MIDI out.
- **The saved block**: the plugin's saved state, the JSON object a host stores
  and hands back ([`SavedState`](../crates/host/src/state.rs)). It names two
  versions: `haptoStateVersion`, of the frame Hapto gives it, and
  `pluginStateVersion`, of the plugin's own schema, which a migration raises.
- **A reserved block**: a range of NRPN numbers the plugin's own protocol owns
  (see [reservation](#reservation)).

### Bindings

The page's bindings, `src/generated/hapto.ts` in the page's folder, which the
plugin's standalone app writes from the plugin's code for `cargo hapto`, as
tauri-specta writes its `bindings.ts`. They hold the parameter map, the types
of the plugin's commands and values, and the page's hooks. Elsewhere a
crate's bindings are its Rust declarations of a C library's API, such as the
`vst3` crate's.

### Bound value

A plain value that a plugin's page shows and writes under a key, with
`useValue`. It is a field of the struct that the plugin names in
`Plugin::VALUES`, keyed by the field's name, and the bridge holds it in
[`BoundValues`](../crates/bridge/src/dispatcher.rs). The page shows it as the
plugin holds it, whatever changed it, and writes it as the user's. No host
sees it. A [live value](#live-value) is one that the page only reads.

### Burst

Two kinds. A learned target's burst is a run of learned values for one UI-tier
[target](#target), written as one gesture, so a controller sweep is one undo
step. It closes after 15 ticks with no new value, or as soon as the user takes
the control ([`Target`](../crates/learn/src/target.rs)). A [relay](#relay)'s
burst is a run of parameter writes made on the audio thread, which the host
hears as one gesture. It ends about a second after its last value
([`RELAY_IDLE_TICKS`](../crates/params/src/host_events.rs)), and stops telling
the host as soon as the user takes the parameter.

### Capture

Two senses:

- **Session**: a participant's
  [`Participant::capture`](../crates/session/src/lib.rs) returns its
  [section](#section) for the next save.
- **Learn**: while a target is [armed](#arm), the audio thread captures the
  newest legal message, which the next poll commits
  ([capture.rs](../crates/learn/src/capture.rs)).

### Channel

Two senses. A MIDI channel, one of the sixteen that a MIDI 1.0 message names
([`hapto_midi::Channel`](../crates/midi/src/values.rs)). And a page's channel, a
stream of messages from a [command](#command) to the page that called it, as
Tauri's `ipc::Channel` is. The page passes `new Channel<T>()` as an argument,
and the command takes a `hapto_host::ipc::Channel<T>`
([channel.rs](../crates/host/src/commands/channel.rs)).

### Coarse, fine

The two final states of a learn capture. An NRPN whose sender sends no low byte
is coarse: its binding reads the high byte as 7-bit, so the sender still reaches
the top of the range (the `coarse` field of
[`Mapping`](../crates/learn/src/mappings.rs), set by `Mapping::as_coarse`).
Every other final capture is fine, an NRPN whose low byte arrived included
([capture.rs](../crates/learn/src/capture.rs)).

### Command

A method of the plugin's that its page calls by name, one of the functions of
the impl block that [`#[commands]`](../crates/host/src/lib.rs) marks and that
`Plugin::COMMANDS` names. A call waits for the next [tick](#tick), which runs a
plain command with the plugin borrowed mutably, before `Plugin::idle`, and
starts an [async command](#async-command) on Hapto's runtime ([the
decision](decisions.md#d126-commands-are-the-plugins-methods)).

### Dev host

The standalone app run with `--host`: the plugin through a plugin format by
Hapto's own test hosts, in process, with a settings window of what the host
sees ([hapto-standalone](../crates/standalone/src/dev_host/mod.rs)).

### Drain

The one consumer of a queue, which hands each item out once; a second is refused
while the first lives. [`HostEventDrain`](../crates/params/src/host_events.rs)
hands an exporter the begins, values and ends the host must hear;
[`UiParams::take_gesture_records`](../crates/params/src/ui.rs) hands undo the
gestures that closed.

### Driver

The handle that runs a plugin's [parts](#parts), which keeps what their tick
needs alive. An exporter's engine holds one for the instance's life, but the
C interface's engine for a `Send` plugin holds none. The engine ticks it just
before `Plugin::idle` and before each [activation](#activation), and
takes learn's audio side from it as each activation ends. A test with no host
makes one from the parts ([`Driver`](../crates/host/src/parts.rs)).

### Edit

A program write that the host hears as a gesture, as it hears a user's drag, and
that records no undo step. On the UI thread,
[`UiParams::edit`](../crates/params/src/ui.rs) opens the gesture at once. On the
audio thread, [`AudioParams::edit`](../crates/params/src/set.rs) writes one
value, and the [relay](#relay) tells the host at the next tick. In "the plugin's
edits reach the host" the word covers user writes too: every write the host must
be told of.

### Editor parts

What a plugin's editor is made from: the plugin's info, a clone of its
[parts'](#parts) UI handle, whose writes are a user's, and the calls of its
[commands](#command) that wait for the tick. The exporter makes them
before `Plugin::new` takes the parts and keeps them for the instance's life,
so they still work after a plugin drops its parts
([`EditorParts`](../crates/host/src/editor.rs)).

### Enrollment

Putting a parameter, a plain value or a list under an undo history
([`History::enroll_param`, `History::enroll`](../crates/undo/src/enroll.rs)).
Enrolling records nothing; changes after it do.

### Entry, step

A step is one recorded change of one value. An entry is what one undo undoes:
one step, or every step a [transaction](#transaction) recorded
([`History`](../crates/undo/src/history.rs)).

### Exporter

The code that turns one plugin format's calls into calls on a plugin: VST3,
Audio Units version 2 on macOS, the C interface the JUCE adapter drives, and the
standalone one, for a plugin as an app of its own with no host; CLAP's is
planned, not built. The exporters are
thin shells over one core, the engine ([hapto-host](../crates/host/src/lib.rs)).

### Fault

A panic or a refused call an exporter caught at its boundary, or a save that
could not write the [parameters made at
run time](#parameter-made-at-run-time) as the plugin holds them: two under one
[path](#path), or no [room](#room) for them. The last two have no host's call
to blame. It is counted for the instance and the process, and the first of each
kind is reported as one line ([faults.rs](../crates/host/src/faults.rs)).

### Gesture

A user's touch on one control, from pointer down to pointer up.
[`UiParams::begin`](../crates/params/src/ui.rs) opens a `Gesture`; gestures on
one parameter nest and count, so the host hears one begin and one end and undo
records one step. A plain [`Value`](../crates/params/src/value.rs) has gestures
of its own, with no host to tell.

### Hand-back

The page's message that gives the keyboard back to the host's window, sent
whenever nothing in the page needs keys. It is one fixed text below the
protocol, which only the WebView transport sends and only the editor reads
([keys.ts](../page/src/keys.ts), [the
decision](decisions.md#d107-the-keyboard-goes-back-to-the-host)).

### Handoff

What hands a plugin's processor a value while the processor plays, such as a
sample that a worker thread loaded. The processor takes the newest value at the
top of a block, and the next [tick](#tick) frees the one that it replaced
([`Handoff`](../crates/host/src/handoff.rs), [the
decision](decisions.md#d141-values-that-the-plugin-hands-its-processor)).

### Held

Several senses:

- **Held back**: while a gesture is open on a parameter, its surfaces do not
  show host writes, restores, learned writes or syncs. They show at the first
  poll after the close ([the
  rule](decisions.md#p12-an-open-gesture-holds-back-host-shaped-writes-from-surfaces)).
- **Held by the user**: [`Target::held`](../crates/learn/src/target.rs) says the
  user holds the target's control. Learn then closes its burst and leaves the
  newest value waiting until they let go.
- **A held entry**: a learn mapping kept under its target's key while no target
  with that key is registered, after a restore or a
  [`Learn::detach`](../crates/learn/src/mappings.rs). It is saved back unchanged
  and applied when such a target registers
  ([mappings/session.rs](../crates/learn/src/mappings/session.rs)).
- **Held address bytes**: the RPN and NRPN address bytes the upgrade to MIDI
  2.0 keeps, per group and channel, until an address change or a reset forgets
  them ([upgrade.rs](../crates/ump/src/upgrade.rs), [the
  decision](decisions.md#d70-learns-reading-of-midi-10-pairs)).
- **Held by the page**: a page holds its writes and calls until the native
  side's snapshot arrives, then sends them in the order it made them
  ([held.ts](../page/src/held.ts)).
- **Held up**, and a **faulted** participant: a session participant is held up
  when its own code had it borrowed as a capture came, so the next tick captures
  it. One whose apply panicked is faulted: the session ignores its captures
  until an apply succeeds. Both are an entry's `Status`
  ([ui.rs](../crates/session/src/ui.rs)).
- **Held**, a decision's status: the work does not need the decision yet, so its
  section keeps a recommendation ([the decision
  record](decisions.md#overview)).
- **Held by the plugin**: a [parameter made at
  run time](#parameter-made-at-run-time) is held while a typed parameter for it
  lives, in the plugin or in its processor. Learn, undo and the save let it go
  once it is not, whatever else keeps its store alive.
- **A held note**: one whose key is down, or that a pedal holds after its key
  comes up ([`NoteTracker`](../crates/midi/src/voices/tracker.rs)).
- **A load's held entries**: the values and mappings a load read for parameters
  made at run time, kept until the pass that applies the load has finished, for
  the parameters declared under their paths to be born holding
  ([state/run_time.rs](../crates/host/src/state/run_time.rs)).

### Layout

The channels a processor's main bus has, as a type it names as
`Processor::Layout` ([layout.rs](../crates/audio/src/layout.rs)): a `Bus` at
one [width](#width), whose frames and channels are arrays, such as `Stereo`,
or `AnyLayout` at each width its plugin lists.

### Learned write

A write from MIDI learn, with [`Origin::Learn`](../crates/params/src/origin.rs).
It lands on the audio thread in the block its message arrived in, opens no
gesture and records no undo step ([`LearnAudio`](../crates/learn/src/audio.rs)).
The host shows it as a [shown value](#shown-value), or hears it as an edit
through the [relay](#relay) when the plugin turns that on.

### Live value

A value that a plugin's processor writes and its page shows, such as a level or
the keys held down. Each tick takes the newest, and the page gets it if it
changed. It has its resting value, such as silence, while the plugin plays no
blocks ([`LiveValue`](../crates/params/src/live.rs),
[the decision](decisions.md#d140-values-that-the-processor-writes)).

### Loan

How the C interface shares a plugin that is `Send` between threads. Each
main-thread call takes the plugin on loan for its length, on whichever thread it
arrives. A call that meets another's loan waits up to 50 ms, and a tick skips
([`Engine`'s threading rule](../crates/host/src/engine/mod.rs); the state that
is lent, and the `Patience` that sets the wait, are `MainThread` in
[boundary.rs](../crates/host/src/boundary.rs); `HaptoPlugin` in
[hapto.h](../crates/host/include/hapto.h) for C users).

### Main thread

The thread a plugin is built, ticked and dropped on. In VST3 it is the thread
that calls `initialize`. Through the C interface it is the creating thread for a
plugin that is not `Send`, and any thread, on [loan](#loan), for one that is
([Threads](../ARCHITECTURE.md#threads)).

### Offer

A profile that a MIDI-CI device makes available at one channel, group or
function block, on or off. A [`Device`](../crates/ci/src/responder/device.rs)
lists its offers as `Offer`s, and the responder reports them to initiators.

### Origin

Two senses:

- **A write's origin**: who wrote a value: the host, a restore, a learned
  controller, a user, the plugin's own code, or an undo replay. Every write
  names one, and the origin and the call that made the write decide its side
  effects ([`Origin`](../crates/params/src/origin.rs)).
- **A packet's origin**: where a MIDI packet came from before it reached a
  block: sent as MIDI 2.0, or sent as MIDI 1.0 and upgraded on the way in, a
  data entry high byte sent alone marked apart, or sent by the plugin to its own
  processor. A reader narrows a value back to the width it was sent at by it,
  and tells a plugin's own packets from the host's
  ([`hapto_ump::Origin`](../crates/ump/src/lib.rs)).

### Pair

A MIDI input and the output that belongs to the same device or port, such as
a keyboard's MIDI in and MIDI out. MIDI-CI needs the two, because a device
that sends an inquiry on its output reads the reply on its input.
[`Device::pair_among`](../crates/midi-devices/src/id.rs) finds a device's
pair, and the standalone app sends each MIDI-CI reply to the output of the
input that its inquiry came on
([`Routes`](../crates/standalone/src/routes.rs)).

### Parameter made at run time

A [typed parameter](#typed-parameter) a plugin makes while it runs, with
`Parts::declare` or `Parts::add`, from the same declarations as a listed one.
It is in no set, so no host lists it or hears of it; a write, undo and learn
reach it as they reach a listed one, and a save writes it under its
[path](#path) ([`Parts::declare`](../crates/host/src/parts.rs)).

### Participant

An owner of saved state beyond parameters, such as learn's mappings or an
editor's layout. It saves one [section](#section) under a stable key, and a
restore applies to it on a later tick
([`Participant`](../crates/session/src/lib.rs)).

### Parts

One instance's parameter set, the session and the saved state over it, and
its undo history and learn once the plugin turns them on. Hapto builds them from
the plugin's declarations and hands them to `Plugin::new`, and ticks them
through a [driver](#driver) for the instance's life
([`Parts`](../crates/host/src/parts.rs)).

### Pass

A session's apply pass. On a tick,
[`SessionUi::tick`](../crates/session/src/ui.rs) applies the newest stored
restore to every participant in registration order. Restores stored before the
tick collapse into one pass, and passes never nest.

### Path

Where a [parameter made at run time](#parameter-made-at-run-time) is saved:
its owner's [scope](#scope), a `/`, and its key, `group/17/volume`. The
parameter declared last under a path is the one a save writes
([state/run_time.rs](../crates/host/src/state/run_time.rs)).

### Piece

Part of a block. A block longer than the activation's `max_frames` reaches the
processor as several calls of at most that many frames
([`ProcessSetup`](../crates/host/src/audio.rs)). Not a [span](#span), which a
processor cuts its own block into.

### Reading

One look at a value: its change count, the value and the origin of the write
that stored it, taken together so none is newer than another
([`Reading`](../crates/params/src/origin.rs), from `ParamSet::read` and
`Value::read`).

### Relay

How the host hears a parameter write made on the audio thread: the processor's
own [`AudioParams::edit`](../crates/params/src/set.rs), and a
[learned write](#learned-write) when learn's `Config::tell_host` is on. Each
[burst](#burst) of writes reaches the host at the main thread's ticks as one
gesture ([`HostEventDrain`](../crates/params/src/host_events.rs)).

### Remap

A controller that the plugin reads, such as 64 for its sustain pedal, and that
the user may replace with another one. Learn rewrites the other one's messages
into the plugin's own ([`Remap`](../crates/learn/src/remap.rs)). A plugin names
its remaps in `Plugin::REMAPS`.

### Replay

Undo or redo applying a step again, with
[`Origin::Replay`](../crates/params/src/origin.rs). The host hears it as one
complete gesture, and it never records a step of its own.

### Reservation

A range of controllers or NRPN numbers that the plugin's own protocol owns.
Learn never captures a
[`CcReservation`](../crates/learn/src/reservation.rs), and never captures or
dispatches an [`NrpnReservation`](../crates/learn/src/reservation.rs); both go
in learn's `Config`.

### Restore

Loading a saved state, with [`Origin::Restore`](../crates/params/src/origin.rs).
Parameters are written at once and silently. The session stores its sections at
once and applies them on a later tick
([`Session::restore`](../crates/session/src/session.rs)), and undo clears its
history.

### Restore clock

The plugin's count of restores stored and completed, which undo reads to clear
itself, and the one sequence that orders what undo records. The parameter set
makes it, so every part of one plugin shares one
([`RestoreClock`](../crates/params/src/clock.rs)).

### Plugin handle

A `PluginHandle<P>`, which any thread may keep, and which runs closures with the
plugin at its next [tick](#tick), as Tauri's `AppHandle` runs code on an app's
main thread ([handle.rs](../crates/host/src/handle.rs)).

### Room

Three senses:

- **A block's automation room**: the fixed capacity a block's automation has: 8
  points per parameter on average, shared by the block's queues and fixed when
  the engine is built. A parameter's first queue wins and its last point lands;
  a point past the room is counted as dropped
  ([automation.rs](../crates/host/src/engine/automation.rs)).
- **The saved block's room**: what the longest block a load reads leaves for a
  part of it, after the frame, every declared parameter at its longest value
  and the keys the last load kept. The session's sections take it first, then
  the [parameters made at run time](#parameter-made-at-run-time)
  ([state.rs](../crates/host/src/state.rs)).
- **The replies' room**: the packets that MIDI-CI's replies, MIDI Message
  Reports included, may take in a block beside the plugin's own MIDI, 1,024
  (`HAPTO_MIDI_CI_EVENTS`). What doesn't fit waits for the next block
  ([midi_ci.rs](../crates/host/src/engine/midi_ci.rs)).

### Scope

The string that names a [parameter made at
run time](#parameter-made-at-run-time)'s owner, `group/17`, given to
`Parts::declare`. With the parameter's key it makes its [path](#path); the
empty scope puts the key at the top
([`Parts::declare`](../crates/host/src/parts.rs)).

### Section

One participant's part of the saved block's `extra` object, a JSON value under
its key ([`Section`](../crates/session/src/lib.rs)). A section no participant
claims is kept and saved back, and applied to the next participant that
registers its key.

### Shared controller

A control change on a channel of a group that learn shares with the plugin
instead of taking it, so that it reaches the processor whatever the user has
learned, as a profile may require. The target that it's mapped to still
moves, and a [remap](#remap) whose own controller it is still plays
([`SharedControllers`](../crates/learn/src/shared.rs)). A plugin names them in
`Plugin::shared_controllers`.

### Shown value

A parameter's value that the host displays and doesn't record, because it
follows from MIDI that the host records itself: a [learned
write](#learned-write), a tied registered controller's, or an
[`AudioParams::sync`](../crates/params/src/set.rs). A VST3 host gets it in a
block's output parameter changes, and an Audio Units host as a value event at
the tick ([shown.rs](../crates/params/src/shown.rs)). A VST3 host that sends a
tied controller to its parameter itself, as Cubase does, is shown that value
too. Each one is a change to save, so the host also hears that its project
changed, at most once a second.

### Slot (MIDI device)

One of the 16 places that an open MIDI device holds among the app's inputs or
outputs, until it closes. The reader names the slot of each packet that it
reads, and the writer can send to the output in one slot
([`InputSlot`, `OutputSlot`](../crates/midi-devices/src/ports.rs)). Hapto
uses the word in other senses too: an entry of a lock-free ring or queue, the
audio slot that holds the processor (`AudioSlot`), and the editor's slot
(`EditorSlot`).

### Span

Part of a block in which messages arrive only at its first frame. A processor
that asks cuts its block at each frame a MIDI message arrives at, and acts on
each message before it renders on to the next
([`Spans`](../crates/midi/src/spans.rs)). A packet that no message stands for,
such as the timing clock, cuts no span. Not a [piece](#piece), which the
engine cuts a host's long block into.

### Snapshot

Two senses: learn's dispatch snapshot, the table of mappings the audio thread
reads ([snapshot.rs](../crates/learn/src/snapshot.rs)), and the page protocol's
`snapshot` message: the native side's answer to a page's `ready`, with every
parameter's state and every [bound value](#bound-value)
([hapto-bridge](../crates/bridge/src/lib.rs)).

### Staged

Waiting on the audio thread for the UI poll: a message captured while a target
is armed, or the newest learned value for a UI-tier target. The poll commits or
writes it ([capture.rs](../crates/learn/src/capture.rs)); the bit layout of a
staged word is [field.rs](../crates/learn/src/field.rs).

### Store

A parameter's one value cell, in real units. The audio thread, the UI, the host
and the save path all read it, so none sees a value older than another. The
value and its origin share one atomic word. Its set and its [typed
parameter](#typed-parameter) share it
([`ParamSet`](../crates/params/src/set.rs);
[param_cell.rs](../crates/params/src/set/param_cell.rs),
[value_cell.rs](../crates/params/src/set/value_cell.rs)).

### Surface

One presentation of a value: a control on the page, or a native widget. Each
keeps its own place in the parameter's change count, so dropping one never
starves another ([watch](#watch)).

### Sync

A write that opens no gesture and asks the host to re-read values, for a preset
recall or a randomise. [`ProgramParams::sync`](../crates/params/src/program.rs)
runs on any thread but audio. [`AudioParams::sync`](../crates/params/src/set.rs)
runs on the audio thread, and the host shows the value that it wrote and records
nothing (a [shown value](#shown-value)). The engine writes the parameter of a
tied registered controller that way.

### Target

What a learn mapping drives: a parameter, written on the audio thread, a
target the plugin registers, written on the UI thread in [bursts](#burst), or
a [remap](#remap), which the plugin reads in its MIDI
([`Target`, `TargetId`](../crates/learn/src/target.rs)).

### Tick

The main thread's turn, about 60 times a second for the instance's life,
editor open or not. "Once per UI tick" means from that turn: Hapto first takes
the [live values](#live-value), then runs `Learn::poll`, `SessionUi::tick`,
`History::tick` and the capture of the values `Parts::saved_value` made, and
frees the [handoffs](#handoff)' replaced values, through
[`Driver::tick`](../crates/host/src/parts.rs), then runs the calls of the
plugin's [commands](#command) that wait and the closures that its
[handles](#plugin-handle) sent, and then calls
[`Plugin::idle`](../crates/host/src/plugin.rs) and, for a plugin with a MIDI-CI
identity, replies to MIDI-CI and reads the plugin's profiles.

### Tier

Two senses. The crates' tiers are the core, the projections and the shells,
dependencies pointing down only
([ARCHITECTURE.md](../ARCHITECTURE.md#architecture)). A learn target's tier says
which thread writes it: a parameter's learned value lands on the audio thread, a
registered target's on the UI thread.

### Transaction

Several steps undone and redone as one entry: every step recorded while a
transaction is open joins it
([`History::transaction`](../crates/undo/src/history.rs)).

### Typed parameter

A parameter as plugin code holds it: a [`Float`, `Bool` or
`Choice`](../crates/params/src/param.rs) that carries its [store](#store) and
reads, with `get`, as the type its kind stands for: an `f32`, a `bool` or the
plugin's enum. A clone is the same parameter. Declaring one with a
[typed declaration](../crates/params/src/declare.rs) hands it back. Its
[`ParamId`](../crates/params/src/decl.rs) is its place in its set, fixed when
the set is built; one [made at run time](#parameter-made-at-run-time) is in no
set and has none.

### Watch

One surface's view of one parameter, polled on each tick. It shows the store, or
while a gesture is open the gesture's own value
([`Watch`](../crates/params/src/watch.rs)).

### Width

The channels a main bus has in and out, counted at run time:
[`Width`](../crates/audio/src/layout.rs), what a host chooses among those a
plugin offers. A block's audio holds the larger count, processed in place.
