# The decision record

Every decision Hapto has taken and every rule its code keeps, each with its
reason. It began as the transfer from the C++/JUCE Seam (`nicvlav/seam-cpp`,
v0.7.0, commit `149005a`): what that library guaranteed, stated as invariants
with the reason each exists, in the order the Rust crates need them. No code
carries over; these rules do. They were read from the code and its tests, not
its docs, which had drifted in at least 25 places.

## Overview

**Verdict.** The C++ Seam's value comes down to about seventy rules. All of them
hold in Rust. Roughly a third of the C++ machinery existed only to survive
synchronous listeners, JUCE's threading model and C++ lifetimes, and the
poll-based Rust design drops it (listed in section 8). Every write carrying its
origin is the one structural change. In C++ the origin was implied by which
entry point a write used and observed through listeners. In Rust nothing
listens, so each write states its origin and the side effects follow from it.

**How to read it.** The decisions are numbered D1 onward. The table below gives
each one in a line: the question, what the Rust Hapto does, and a status. Under
the table, one section per decision gives its full text: the question, what the
C++ Seam did, what Rust does, and what else was considered. How a decision was
reached and changed, up to the first commit on `main`, is in
[decision-history.md](decision-history.md), which its section links to; a later
change is in the commits that touched the section. A status of "decided" means
the owner decided or confirmed the choice. "To confirm" means the owner has not
confirmed it yet, and its history says when a later change moved its behaviour.
"Held" means the work does not need the decision yet, and its section keeps the
recommendation. A decision that names CLAP governs an exporter not built yet
(D68). The rules (P, U, S, L, H, B) state each invariant the code keeps and the
reason for it. To find the code behind a decision or a rule, read
`docs/decision-index.md`, which maps each id to the files, items and tests that
implement it, and which `scripts/check-decision-index.py` keeps true. Code and
comments never cite an id: they state the reason in words, and
`scripts/check-comment-tags.py` enforces that.

| Id | Question | Decision | Status |
| --- | --- | --- | --- |
| D1 | [Does a write by the plugin's own code tell the host? (P6)](#d1-a-plugins-own-write-and-the-host) | The write states one of two intents, and neither records undo. An edit reaches the host as one gesture; a sync changes values with no gesture and asks the host to re-read them. | decided |
| D2 | [Where does undo's before-state come from when enrollment happens mid-gesture? (U3)](#d2-undos-before-state-on-mid-gesture-enrollment) | The value when the gesture opened, which the Rust gesture record carries, so undo returns to the pre-drag value. A change from C++. | decided |
| D3 | [Undo or redo requested while a replay is applying? (U12)](#d3-undo-during-a-replay) | Refuse with `HistoryError::Replaying`. | decided |
| D4 | [Unknown parameter ids in a loaded block? (H2)](#d4-unknown-parameter-ids-in-a-loaded-block) | Keep them and save them back after the declared ones, like session sections. A load replaces the kept set, so the same block always gives the same state. | decided |
| D5 | [Must Rust read blocks saved by the C++ Seam? (H1)](#d5-reading-blocks-saved-by-the-c-seam) | No. The C++ Seam shipped in no product, and Rust reads only its own blocks. | decided |
| D6 | [A participant that registers after a restore that had no section for it. (S10)](#d6-a-participant-that-registers-after-a-restore) | Reset it to its defaults, once per key per restore, so a restore is a complete assignment for every key it lacked. A second participant that registers the same key keeps its state. A change from C++. | decided |
| D7 | [Restore neutrality for undo: a time window, or an origin on each write? (S12, U16)](#d7-restore-neutrality-for-undo) | Parameters restore with `Origin::Restore`, and undo reads the `RestoreClock`'s counts on every operation and clears when either has moved. Every history is neutral to restores; there is no opt-in. | decided |
| D8 | [History bound default. (U19)](#d8-the-history-bound) | Same unit, defined: the bytes a step's stored values keep alive plus a fixed overhead of 32 units, booked once, when it is recorded. 30,000 units and a floor of 30 entries. | decided |
| D9 | [How the learn dispatch table gets sequential consistency. (L4)](#d9-sequential-consistency-of-the-learn-dispatch-table) | A `triple_buffer` holds the published table: the audio thread takes the newest without waiting, locking or freeing, so Hapto writes no `unsafe` there. | decided |
| D10 | [Learn over MIDI 2.0. (L2, L6)](#d10-learn-over-midi-20) | The UMP group and channel join the source. MIDI 1.0 values normalise centre-anchored and MIDI 2.0 values linear; native MIDI 2.0 assignable controllers are learnable, and MIDI 1.0 arrives upgraded, read at the width it was sent at (D114). | decided |
| D11 | [At a gesture's close, does the drag's value overwrite a restore or host write that landed during the drag? (U1, U11, U15, U16, H3)](#d11-a-drags-close-and-a-restore-that-landed-during-it) | The restored or host value stands. The close records its step and writes nothing, so enrollment never changes how a value behaves. | decided |
| D12 | [Host step metadata for a stepped continuous range. (P17)](#d12-host-step-metadata-for-a-stepped-range) | Continuous to every host: VST3's step count and CLAP's stepped flag are set for bool and choice only. The JUCE adapter reports the range as not discrete with its real count. Not built yet: the C interface passes no step count for a continuous range, so through the adapter a stepped range has JUCE's default count. | decided |
| D13 | [When does a session restore apply to participants? (S5)](#d13-when-a-session-restore-applies) | Always on a later UI tick, whatever thread the restore came from. A change from C++. | decided |
| D14 | [What does a participant whose apply fails keep? (S7)](#d14-a-participant-whose-apply-fails) | Any failed apply keeps the participant's state and saves its raw section back unchanged. A change from C++. | decided |
| D15 | [Does the page get a parameter's state back after its own write? (B2)](#d15-the-pages-state-after-its-own-write) | Yes. The native side answers every `set`, `gestureEnd`, `step`, `reset` and `enter` with a `Param`, changed or not, so the page always ends on the store. | decided |
| D16 | [Where do wry's IPC handler, the custom-scheme asset server and "open the page in this window" live?](#d16-where-the-webview-pieces-live) | In `hapto-webview`, a shell-tier crate. `hapto-bridge` has no window or WebView dependency under any features. | decided |
| D17 | [Does learn take notes? (L2)](#d17-learning-notes) | Keep `Source::Note` for instruments that learn keys to parameters. A note-on writes its velocity, scaled as D10 scales a controller; a note-off writes nothing. | decided |
| D18 | [May earlier in-house code come into this repository, and in what form?](#d18-earlier-in-house-code) | An EQ and a VST3 shell from earlier in-house Rust work may seed the example plugin and the VST3 exporter, as generic Hapto code under Hapto's own names. Nothing else comes over. | decided |
| D19 | [Where do the restore counter and the applying-a-restore mark live? (U16, S6, S12)](#d19-the-restore-counter-and-the-applying-mark) | In a `RestoreClock` in `hapto-params`: a count of restores stored and a count completed. The applying mark is the applying thread's own, so only that thread's writes record nothing. | decided |
| D20 | [What closes the window D13 opens between a restore's store and its apply? (U16, S5)](#d20-the-window-between-a-restores-store-and-its-apply) | Undo clears its history when either count has moved: at its first operation after a restore is stored, and again when that restore's apply completes. | decided |
| D21 | [What does a learn binding record of where its MIDI came from? (L2, L9)](#d21-what-a-learn-binding-records-of-its-midi-source) | The UMP group and the channel, each with −1 meaning any, in the source and in every saved `midiLearn` entry from schema 1. | decided |
| D22 | [How do controllers reach learn in VST3, which delivers them only as parameter changes? (L2, L3)](#d22-controllers-reaching-learn-in-vst3) | The VST3 exporter owns hidden proxy parameters in a reserved id range: a 16 × 130 grid listed through both `IMidiMapping` and `IMidiMapping2`, and a fixed pool for MIDI 2.0 assignable controllers. The route was checked in Cubase with MIDI 1.0 controllers, and all of it is built. The pool holds 128 proxies, bound for learn's mappings and for what `IMidiLearn2` reports while learn is armed, and brought in line with learn at each tick, so the saved state gains nothing. Open: the pool hasn't been checked with a MIDI 2.0 source. | decided |
| D23 | [How does the processor send MIDI?](#d23-how-the-processor-sends-midi) | `Processor::process` takes one `Block`: its audio in place, `midi`, the block's MIDI decoded once into messages with the packets they came in, and `midi_out`, which sends messages or packets into a list whose capacity `ProcessSetup::max_out_events` fixes at activation. | decided |
| D24 | [Who replies to MIDI-CI when a plugin must reply for itself?](#d24-answering-midi-ci) | `hapto-ci` replies in-band wherever a host passes SysEx to the plugin and sends the replies to the port that the SysEx came from, which is the standalone app and, where the host does both, the C interface, CLAP and Audio Units. The app sends each reply to the output that pairs with the input that the inquiry came on, and each message to the broadcast MUID to every paired output, but none to an output that the author's filter of MIDI-CI's outputs refuses. A VST3 host handles MIDI-CI for the plugin, so the VST3 exporter projects the plugin's declarations onto VST3's interfaces (D154) and replies to nothing in-band. | to confirm |
| D25 | [Who owns the SysEx manufacturer ID that a MIDI-CI identity needs? (D24)](#d25-the-sysex-manufacturer-id) | Each plugin, in its `[package.metadata.hapto]` table, beside its family and model, and `midi_ci!` writes all three into `Plugin::MIDI_CI`. Hapto takes none, and a plugin without one takes no part in MIDI-CI. MIDI-CI keeps `0x7D` off any released product, and allows `0x7C` in a released product that earns nothing, directly or indirectly, and uses only what MIDI-CI standardizes, so any other plugin that answers MIDI-CI itself needs its maker's own ID. | to confirm |
| D26 | [How does a debug build load the page from a dev server? (B5)](#d26-loading-the-page-from-a-dev-server) | `HAPTO_PAGE_DEV_URL`, read in debug builds only: set, `hapto-webview` loads that URL, so Vite's hot reload works; unset, it serves the bundled page. | decided |
| D27 | [What runs the generator? (B3)](#d27-what-runs-the-generator) | An xtask: `cargo xtask gen` writes the files that the repository generates from its own code. `cargo hapto` has a plugin's standalone app write the plugin's page map (D109). | decided |
| D28 | [Which threads may make a program write? (P6, P11)](#d28-threads-that-may-make-a-program-write) | An edit through `UiParams` runs on the UI thread only and joins the parameter's gesture count. The processor's own `AudioParams::edit` and `sync` run on the audio thread and join no count (D144). A sync through `ProgramParams` runs on any thread but audio. | decided |
| D29 | [Do plain values have gestures? (U3, U4, U5, U16, L7)](#d29-gestures-on-plain-values) | Yes. A plain value has its own gesture count and token, so one drag on any control is one undo step. | decided |
| D30 | [An NRPN data entry sent with only its high byte. (L2)](#d30-an-nrpn-data-entry-with-only-its-high-byte) | A binding whose capture saw a low byte reads 14 bits, moves only with a low byte, and skips a high byte sent alone; one whose capture saw none scales the high byte as 7-bit. | decided |
| D31 | [What identifies a parameter to VST3, CLAP and AU hosts: its declaration index or a hash of its key? (P10, H5)](#d31-what-identifies-a-parameter-to-hosts) | A hash of the key, so a later version of a plugin can insert, reorder, regroup or remove parameters without orphaning automation. The hash function is fixed forever. | decided |
| D32 | [When does the host hear that a user's gesture began? (P6, P11)](#d32-when-the-host-hears-a-gesture-begin) | When it opens, so a touch held still reaches the host and Touch and Latch modes hold the value. A program edit and a replay open only on a changing write. | decided |
| D33 | [Undo or redo requested while a user gesture is open? (U8, U11, U12)](#d33-undo-during-a-user-gesture) | Refused with `HistoryError::GestureOpen` until the gesture closes. | decided |
| D34 | [Does a sync reach surfaces while a gesture is open? (P6, P12)](#d34-a-sync-while-a-gesture-is-open) | No: it waits with the host-shaped writes and shows at the first poll after the close. | decided |
| D35 | [How does a reserved NRPN block dispatch? (L2, L9)](#d35-a-reserved-nrpn-block) | A mapping whose group and channel could hear a reserved number is refused. A saved entry that a later reservation blocks drops at restore like any bad entry. | decided |
| D36 | [In what order does one undo tick record the changes it sees? (U5, U14)](#d36-the-order-one-undo-tick-records) | In the order they happened: every gesture record, plain value commit and list verb takes a number from one sequence on the `RestoreClock`, and the tick records by it. | decided |
| D37 | [Does the history keep enrolled values and lists alive? (U13)](#d37-whether-the-history-keeps-enrolled-values-alive) | No. A tracker holds its value or list by a `Weak` handle, so dropping the last handle frees it, and the history forgets the enrollment at its next tick. | decided |
| D38 | [Do parameters and lists carry the origin of their newest write? (U10)](#d38-the-origin-of-a-newest-write) | Yes, beside the change counter, as a plain value does. A value derived from a parameter or list passes the origin on, and a derived change records nothing. | decided |
| D39 | [What stops a load on another thread landing between a replay's check of the restore clock and its write? (U16, H3)](#d39-a-load-between-a-replays-check-and-its-write) | A lock in the `RestoreClock`. A `Load` takes it for each parameter write and moves the stored count under it, and each replay step that writes parameters holds it across its check of the stored count and its write, so no undo step for a change finished before a load replays over it. A drag open across the load, a lone write included, keeps its pre-drag before, and undoing it writes that value (D11). | decided |
| D40 | [How many undo histories may one `UiParams` have? (U1)](#d40-one-undo-history-per-uiparams) | One. A second history over the same handle is refused with `HistoryError::HistoryExists`. | decided |
| D41 | [A list step replays while a verb from another thread waits for the tick: what then? (U17)](#d41-a-list-step-replaying-against-a-waiting-verb) | The step drops the waiting verb, which then records nothing, and moves the list's generation, so every step recorded before replays as nothing. | decided |
| D42 | [Does a change another thread makes while a tick runs keep its order? (D36, U14)](#d42-order-across-ticks) | Yes. The tick takes a number from the sequence as it starts and records only changes numbered before it; later ones wait for the next tick, in order. | decided |
| D43 | [Does a change derived from a recorded change record a step of its own? (U10, D38)](#d43-a-derived-change-records-nothing) | No. `Value::set_from` and `List::derived` never record, whatever origin they pass on, so one user action stays one step. | decided |
| D44 | [A participant tells the session it changed from its own method, while its owner holds it mutably: what then? (S4)](#d44-a-participant-that-changes-while-its-owner-holds-it) | `Registration::changed` marks the registration held up, and the next `SessionUi::tick` captures it before its apply pass, a tick made inside a held-up capture included; a save shows the change one tick later. | decided |
| D45 | [What happens to registrations when the `SessionUi` they were made through drops? (S2)](#d45-registrations-when-a-sessionui-drops) | They end, as if each `Registration` had dropped: their sections stay in every save, their keys are free for a later handle, and `connected` turns false. | decided |
| D46 | [What does a derived write do to a plain value's open gesture? (D43, U15, U16)](#d46-a-derived-write-and-a-plain-values-open-gesture) | By its origin. A restore or a replay rebases the gesture; a write derived from a user's or the plugin's own change joins it; one derived from a host or learned change leaves it alone. | decided |
| D47 | [When does a lone NRPN high byte settle as coarse? (L3, D30)](#d47-when-a-lone-nrpn-high-byte-settles-as-coarse) | When a learn poll finds the same unsettled capture an earlier poll found, and a whole audio block after the one that staged it has ended. A second high byte with no low byte between still settles it at once on the audio thread. | decided |
| D48 | [How does a plain `Value` serve as a learn `Target`? (L7, D29, D33)](#d48-a-plain-value-as-a-learn-target) | As a parameter does: learn writes it with `Origin::Learn` and opens no gesture, so a learned value is never an undo step, any gesture open on the value is the user's, and `Target::held` is `Value::gesture_open`. Hapto has no ready-made target for one, since no plugin learns into one yet. | decided |
| D49 | [May a session participant write a parameter through the UI handle while it applies? (U16, P6)](#d49-a-participant-writing-a-parameter-during-apply) | No: it writes through `ProgramParams::sync`, which records nothing and tells the host no gesture. A user or edit write through `UiParams` while the applying mark is up fails a debug assertion. | decided |
| D50 | [How does each activation get learn's audio side? (L5)](#d50-learns-audio-side-per-activation) | `Learn::replace_audio()` makes a fresh one that reads the current mappings; the one handed out before keeps its last table and sees no later edit. Under an exporter the engine takes it (D91). | decided |
| D51 | [Must a plugin be `Send`? (U5, S6, L7, H1)](#d51-whether-a-plugin-must-be-send) | No. The exporter calls the plugin and drops it on its main thread only. Only a plugin that is `Send` may leave that thread: the C interface binds it to no thread. | decided |
| D52 | [Who makes the `RestoreClock`? (D19, D20, D39)](#d52-who-makes-the-restoreclock) | The `ParamSet`: `ParamSetBuilder::build` makes one, and nothing else can, so every history, value, list, session and load of one plugin shares one clock by construction. | decided |
| D53 | [What ticks a plugin with no editor open? (U5, S6, L7, D47)](#d53-what-ticks-a-plugin-with-no-editor-open) | One main-thread timer per instance, at 60 Hz for the instance's life, editor open or not, ticks the plugin's parts and then calls `Plugin::idle`; the editor never ticks. The VST3 exporter and the JUCE adapter supply the timer; CLAP's exporter is to use the host's timer-support extension, and a CLAP host may lack timer support (still to settle). On Linux the VST3 exporter ticks from the run loop that the host passes to the factory, or else in `initialize`'s context. Where the host passes neither, it ticks only while an editor is open, from the frame's run loop, and logs a warning. | decided |
| D54 | [What does detaching a learn target do to its mapping? (L8, L9)](#d54-detaching-a-learn-target) | Holds it. `Learn::detach` ends an arm on the target, closes its open burst once and drops the target, and its mapping becomes a held entry under its key. `unmap` is what removes a mapping. | decided |
| D55 | [What happens to a participant whose apply panics? (S7, D14)](#d55-a-participant-whose-apply-panics) | Catch and hold: the session contains the panic as it does a failed apply, and ignores the participant's captures until a later apply succeeds, so a half-built state is never saved. | decided |
| D56 | [Which hash names a parameter to hosts, and which ids does D22 reserve? (D31, P10)](#d56-the-hash-that-names-a-parameter) | 32-bit FNV-1a over the key's UTF-8 bytes with the top bit cleared. The builder refuses a key whose id another key already has, or that falls in `0x7FFF_0000` to `0x7FFF_FFFF`, the ids D22's proxies take. | decided |
| D57 | [From what does a stepped range lay out its lattice? (P2, P4)](#d57-the-lattice-of-a-stepped-range) | From the decimals the range was written with, in whole numbers of its finest place, so every point of a decimal range, 0 dB included, lands on the nearest `f32` to its decimal. | decided |
| D58 | [What does the plugin trait tell every host, beyond its parameters and state? (H5)](#d58-what-the-plugin-trait-tells-every-host) | `PluginInfo` gains the vendor's addresses, a description, `Feature`s and the main bus widths (D112); `Plugin` gains `latency`, `tail` and `deactivate`; `Processor::process` returns a `Status`. Deferred: whether the host is rendering offline or in real time, which `ProcessSetup` has no field for. | decided |
| D59 | [What shape does the VST3 exporter give a plugin? (D51, D53, P7, C2)](#d59-the-shape-of-the-vst3-exporter) | One object that is both the audio processor and its own edit controller, a thin shell over an exporter core it shares with the C interface. The plugin is built at `initialize`, on the thread that calls it. The host's notes, note expressions and SysEx come in as MIDI 2.0, each note named by its `noteId`, and the plugin's go back out as VST3's own events, its controllers as MIDI 1.0. | decided |
| D60 | [What happens when plugin code panics inside a host's call? (P9)](#d60-a-panic-inside-a-hosts-call) | It is caught at every entry point that can panic and never unwinds into the host. A panic in the processor silences the instance's output until the next activation. | decided |
| D61 | [Who flushes denormals to zero? (the comparison's fairness row)](#d61-who-flushes-denormals) | Every exporter, around every `process` call: FTZ and DAZ on x86, FZ on AArch64, restoring the host's setting after, so no plugin has to. | decided |
| D62 | [What shape is the C interface the JUCE adapter is driven by? (H5, D51, D60)](#d62-the-c-interface-for-the-juce-adapter) | One exported symbol, `hapto_plugin`, answering a table of function pointers, as CLAP's entry point does: the plugin's layouts and every call into an instance, each with the thread it may run on. A block's MIDI passes as UMP both ways: MIDI 1.0 or 2.0 in, and out downgraded for a caller that takes MIDI 1.0 alone. | decided |
| D63 | [How is the C header kept true to the Rust side? (D27)](#d63-keeping-the-c-header-true) | Hapto's own generator writes `crates/host/include/hapto.h` from the Rust declarations, and the header asserts every struct's size and every field's offset as Rust laid them out. | decided |
| D64 | [How does the JUCE adapter build a plugin? (H5, D18)](#d64-how-the-juce-adapter-builds-a-plugin) | It links the plugin crate as a static library built with only its `cabi` feature. A plugin's `hapto-juce.cmake` is its own `juce_settings` test's to write, which `cargo hapto juce` writes the first time and runs, and `hapto_add_juce_plugin` runs cargo and adds the adapter's one processor class. | decided |
| D65 | [What does a host see of a plugin through JUCE? (D31, D53, D58, C4)](#d65-what-a-host-sees-through-juce) | What JUCE 9 makes of it, as of the JUCE EQ; checked with VST3 on Windows. Parameter ids are JUCE's hash of the key, not D31's, and the one program has the plugin's name. | decided |
| D66 | [What does a load do with bytes after the block, and is the host told that a load failed? (H2)](#d66-bytes-after-the-block-and-a-failed-load) | Trailing NUL bytes are trimmed and the block loads, and JSON whitespace around the object loads too; any other byte after the object makes the block unrecognised. A load that fails is answered as failed, except through JUCE, whose `setStateInformation` answers nothing, so the adapter cannot tell its host. | decided |
| D67 | [How are the rules checked that keep locking types off the audio thread? (P6, D39)](#d67-checking-the-audio-thread-locking-rule) | By a debug-build mark, `hapto_params::audio_thread`: a per-thread depth an exporter raises around everything its `process` call runs, and every call that locks asserts the mark is absent. | decided |
| D68 | [Which of the 2026-11-05 audits' items wait until their code exists?](#d68-audit-items-that-wait-for-their-code) | Those whose code has not started: the CLAP exporter, splitting a block at its automation points, and semver checks. Smoothing is built as a helper that a processor owns. | decided |
| D69 | [Where is a continuous range checked, and how does a declaration that is a constant build one? (P2, P10, D57)](#d69-where-a-continuous-range-is-checked) | When it is made. `Range::new`, a `const fn`, returns a `RangeError` for an invalid range, and `Kind::continuous`, a public `const fn`, panics on what it refuses. A typed declaration's range is checked by `Range::new` too: by `FloatDecl::checked` while compiling, and when it is added. | decided |
| D70 | [How does learn read MIDI 1.0's paired controllers and parameter numbers where MIDI 1.0 leaves room? (L2, L3, D30)](#d70-learns-reading-of-midi-10-pairs) | Per group and channel, each NRPN address byte replaces its own and keeps the other, so the two come in either order or one at a time, 127 with 127 selects nothing, and data increment and decrement are never learned. A controller 32 to 63 right after the controller 32 below it learns that one as a 7-bit controller. A learned pair plays at 7 bits: 14-bit controller playback is open, to be built when an exporter delivers MIDI. | decided |
| D71 | [What does learn route after a restore whose `midiLearn` section it cannot read? (L9, D14, H2)](#d71-learn-after-an-unreadable-midilearn-section) | Nothing from before it. Learn ends the arm, clears every mapping and held entry and publishes the empty table, then closes open bursts (D82) and fails the apply, so the session keeps the section. | decided |
| D72 | [How much may a host ask of an instance? (H2, D59, D62)](#d72-how-much-a-host-may-ask) | Fixed limits: a processor is built for at most 65,536 frames a block, a setup that promises more being built for that many, a saved block is at most 64 MiB, and a block's automation has room for 8 points per parameter on average, shared by its queues. | decided |
| D73 | [What does an activation make of what the host's setup leaves open? (D58, D59, D62)](#d73-what-an-activation-makes-of-an-open-setup) | An activation while active hands the processor back to the plugin and then builds a fresh one, in every exporter. A setup whose block size is 0, or negative in VST3, takes 1,024 frames. A VST3 setup that comes while the plugin is active counts at the next activation. | decided |
| D74 | [Which plugins and platforms does `export_vst3!` refuse to build? (D53, D58, D119, D120)](#d74-what-export_vst3-refuses-to-build) | A main bus wider than stereo, any platform but Windows, macOS and Linux, a plugin that declares no layout, and a crate built with `panic = "abort"`. | decided |
| D75 | [How does a fault the exporters catch become visible outside a test? (D60)](#d75-making-a-caught-fault-visible) | It is counted, and its kind reported once. Each instance counts its faults from every thread, wait-free, and the first fault of each kind in an instance is written as one line. | decided |
| D76 | [What does a panic leave queued while the exporter tells the host of edits? (P9, P11)](#d76-a-panic-while-edits-are-told-to-the-host) | Everything not yet told: the parameter keeps the flags whose events it had not handed out and the queue is marked to be scanned again, so the host still hears a balanced bracket. | decided |
| D77 | [How deep may a session section nest? (S1, S4, H2)](#d77-how-deep-a-session-section-may-nest) | 125 levels (`hapto_session::MAX_SECTION_DEPTH`). A deeper capture is refused as it is taken, so a save never writes a block the same build cannot load. A capture that would grow the block past `MAX_STATE_BYTES` is refused too, against a budget the saved state sets whenever it is made, and a load whose block would save back past it is refused whole. | decided |
| D78 | [How do a page and a native side of different protocol versions find out? (B1, B4)](#d78-protocol-versions) | The native side answers every `ready`: with a snapshot when it speaks the page's version, and otherwise with a `reject` carrying its own version and a reason, which fails the page. | decided |
| D79 | [What does the page client do while the native side has not answered, and when a hook's command changes? (B1, B5)](#d79-the-page-client-before-the-native-side-answers) | The client sends `ready` again every second until a snapshot or a reject arrives, it fails, or it is disposed. `useCommand` keys its pending count and its last result and error by the command's name. The page holds its writes until it is answered, so each `ready` may start a new page session. | decided |
| D80 | [How does a plugin upgrade a block an older version of it saved? (H1, H2)](#d80-upgrading-an-older-saved-block) | It declares `Plugin::SCHEMA_VERSION` and `Plugin::migrate`, which Hapto attaches to the saved state it builds: a block of an older plugin version (D84) is handed to `migrate` whole, as a JSON object, to rewrite in place before it loads, or to refuse with its reason (D85). A save keeps the unknown parameter and top-level keys the older build does not read. | decided |
| D81 | [Does a late apply made while a panic unwinds leave the session owing a pass? (S6, S10, D55)](#d81-a-registration-made-while-a-panic-unwinds) | No. Only a panic that began inside a pass or a late apply leaves the pass owed, for the next tick to run again; a registration made from a destructor during another panic owes none, so it clears no undo history. | decided |
| D82 | [When do a restore and an unmap run a learn target's own code? (L8, L9, D54, D71)](#d82-when-learn-runs-a-targets-own-code) | Last: after learn has settled its table, published it and told the session, so a target whose `end` panics leaves no earlier mapping routing, in learn or on the audio side, and learn usable. | decided |
| D83 | [Do a page control's `onDrag` and `setValue` differ? (B2)](#d83-a-controls-drag-and-one-shot-set) | Only in the gesture `onDragStart` and `onDragEnd` put around a drag: they are one function, so a `setValue` during a drag joins it. | decided |
| D84 | [Whose version does the saved block carry? (H1, H2, D80)](#d84-the-saved-blocks-two-versions) | Two, each its own: `haptoStateVersion` is Hapto's frame, at 1, and `pluginStateVersion` the plugin's schema, 0 with no migration and when absent. A save writes both, each the higher of the block's and the build's. | decided |
| D85 | [How does a migration say it cannot upgrade a block? (D80)](#d85-a-migration-that-cannot-upgrade-a-block) | It returns a `Result` whose error is a boxed `Error`, so it can use `?`, and `LoadError::MigrationFailed` carries the reason. | decided |
| D86 | [How does `PluginInfo` hold the AU codes? (D64)](#d86-the-au-codes) | As one `AuCodes` with named `subtype` and `manufacturer` fields, so the two cannot be swapped unseen. | decided |
| D87 | [How does `ProcessSetup` give the main bus? (D58)](#d87-the-main-bus-in-processsetup) | As one `layout: Width`, the width the host chose among those the processor's layout runs at. | decided |
| D88 | [What does a test host answer for a call the plugin refused? (D60)](#d88-a-call-a-test-host-was-refused) | `Err(Refused)`: the VST3 host's carries the `tresult` it was answered, the C interface's stands for its `false`. | decided |
| D89 | [How does plugin code name a parameter and read its value? (P1, P10)](#d89-how-plugin-code-names-a-parameter) | As a typed parameter, `Float`, `Bool` or `Choice<E>`, that carries its store and is read with `get`, as an `f32`, a `bool` or the plugin's enum, on any thread. `ParamSet::bind` makes one by key, once, and checks the declaration. `Changes` holds a stamp and asks once per block whether any of the parameters it is given moved. | decided |
| D90 | [How does a plugin declare its parameters? (P1, P10, D89)](#d90-how-a-plugin-declares-its-parameters) | In one function that returns them: `Params::declare` adds each through a `Declarer`, and a typed declaration, `FloatDecl`, `BoolDecl` or `ChoiceDecl<E>`, hands back its kind of parameter. A mistake is a compile error where it can be, through `checked`, and otherwise one `DeclError` when `ParamSet::declare` builds the set. | decided |
| D91 | [Who builds a plugin's parameter set, session and saved state? (D51, D52, D53, D90)](#d91-who-builds-a-plugins-parts) | Hapto, once per instance: `Parts::for_plugin` declares the plugin's `Params` and builds the set, the session and the saved state over it, and `Plugin::new` takes the parameters and the `Parts`. Hapto ticks the parts before each `idle` and each activation through a `Driver`, which keeps what the tick needs for the instance's life, and runs learn's audio side before each block, which it takes through the driver at each activation. A plugin never ticks them or runs learn, and a test with no host does both through a `Driver`. The C interface refuses a `Send` plugin whose dropped parts have work for a tick. | decided |
| D92 | [When does a plain value saved through `Parts::saved_value` reach the session? (D44, D91)](#d92-when-a-saved-plain-value-is-captured) | At the tick: `Driver::tick` ends with `Parts::sync`, which captures each saved value whose change count moved, and skips one whose newest write was its own apply's, which the session's apply pass captured already. A save between a change and the next tick holds the value from before the change. | decided |
| D93 | [How does a plugin declare a struct of parameters without writing `declare`? (D90)](#d93-a-derive-that-writes-declare) | `#[derive(Params)]`, under `hapto-params`'s `derive` feature: a `#[param(...)]` mark on each field holds the declaration's arguments, then `name = value` options and lone-word flags, and the field's type names the kind through `Declared`. Each declaration is a named constant ending in `checked`, so `cargo check` refuses a mistake on the mark, two fields with one key included. | decided |
| D94 | [How does a plugin name a choice's values without writing `Choices`? (D89, D93)](#d94-a-derive-that-writes-choices) | `#[derive(Choices)]`, under the same `derive` feature: the labels and both mappings in the order of the variants, a label being the variant's name unless a `#[choice("...")]` mark gives one. A written discriminant must be the variant's position, and a bad label is refused on itself: `cargo check` evaluates both checks. | decided |
| D95 | [When does a call at the plugin boundary panic, and when does it return a `Result`? (D90, D91)](#d95-mistakes-panic-failures-return-a-result) | A mistake fixed in the plugin's source, such as a call made twice or a switch turned on without what it needs, panics with what to change; a failure that can depend on data at run time returns a `Result`. So `Parts::undo` and `Parts::midi_learn` return no `Result`, and `Parts::saved_value` keeps one. | decided |
| D96 | [How does a plugin make parameters while it runs, and how are they saved, undone and learned? (D89, D90, D91)](#d96-parameters-made-at-run-time) | `Parts::declare` and `Parts::add` make the same typed parameters from the same declarations, in no set and listed to no host. Writes, undo and learn reach them as they reach listed ones. A save writes each under its path with its learned mapping; a load writes none on the host's thread, and holds its entries for the declares its pass makes. | to confirm |
| D97 | [Where does a plugin write who it is? (D58, D86)](#d97-a-plugins-identity-in-its-manifest) | In its manifest: `manifest_info!`, under `hapto-host`'s `manifest` feature, writes `PluginInfo` from `[package.metadata.hapto]` and the package's own version and description, checked while compiling. The MIDI flags and, for a processor in `AnyLayout`, the layouts stay in Rust, as the macro's fields. A `PluginInfo` written by hand still works. | to confirm |
| D98 | [What does the native side do with a page's write that names a key the plugin does not list? (B2)](#d98-a-page-write-naming-an-unknown-key) | It drops it unanswered and counts it in `Refusals`: no parameter has a state to answer with. | to confirm |
| D99 | [What becomes of a page's call still running when a new page session starts? (B5)](#d99-a-call-across-page-sessions) | Its answer is dropped, because each answer carries the session that made the call, and the dispatcher posts it only while that session is live (D126). | to confirm |
| D100 | [How does a plugin hand out an editor, and what ticks it? (D53)](#d100-a-plugins-editor-and-its-tick) | `Plugin::editor` takes the `EditorParts` that the exporter keeps and returns an `Editor`, `None` by default; the trait knows no toolkit. The exporter drives it, and the plugin's one main-thread timer ticks an open editor after `Plugin::idle`. | to confirm |
| D101 | [What does the VST3 exporter's view of the editor keep to? (D59, D60)](#d101-the-vst3-editor-view) | A view holds its component. It is made and attaches on Windows, Linux and macOS (D120). Its sizes are the screen's pixels at the scale the host gave, or points on macOS. It puts off what a host asks while the editor is in a call, and a failed open is a fault with its reason. | to confirm |
| D102 | [Where do a page's files come from, and what does a build without them do? (D26)](#d102-a-pages-files-and-a-build-without-them) | From the page's built files, which the plugin's build script lists with `hapto_build::embed_page()` and `include_page!` includes. The editor serves them over its own scheme, and a debug build may load a dev server instead. A plugin built without its page offers no editor, and a release build warns. It never shows a placeholder, and Cargo never runs Node. | to confirm |
| D103 | [Where does the WebView keep its data? (D16)](#d103-the-webviews-data-folder) | In the plugin's data folder, named by its id below the user's data folder, which every instance of the plugin and the standalone app's session share. On macOS that folder's path names a WebKit data store of the plugin's own, which WebKit keeps per host (D120). | to confirm |
| D104 | [How do the page's messages cross the WebView, and what does the WebView take from the host? (D16, B1)](#d104-the-webviews-messages-and-what-it-takes) | The page posts through the WebView's IPC and the native side answers with a script, in order; a panic in a WebView callback is caught. The WebView takes no focus as it opens, and a release build shows no browser menu or shortcut. | to confirm |
| D105 | [What keeps valid what an editor leaves with the host, when the host unloads the module? (D59, D101)](#d105-the-module-stays-loaded-once-an-editor-has-opened) | Once any editor has opened, the module stays loaded until the process ends: one call at every open, before the editor is told its size or opened, for every editor of every plugin. The plugin's file then stays in use until the host exits. On Linux it stays loaded from the host's first call, because a destructor that Rust's standard library registers on the host's threads would otherwise run after the host unloads it. On macOS no module is unloaded, because each has thread-local variables (D120). | to confirm |
| D106 | [How does a page show and write plugin state that is not a parameter? (B1, B2, D99)](#d106-page-bound-values) | As a value bound by key (`BoundValues::value`), which a plugin's page binds as the fields of the struct that `Plugin::VALUES` names (`Page::values`, D128): the snapshot carries it, a `value` message brings each change at the tick whatever made it, and a `setValue` is the user's write through `Value::set`, stored when it decodes to the value's type and answered either way. | to confirm |
| D107 | [How do keys reach the host while a page is in its window? (D104)](#d107-the-keyboard-goes-back-to-the-host) | The page gives the keyboard back whenever nothing in it needs keys: after a click, a drag or a blur, decided in the next task, the WebView transport posts one fixed text below the protocol, and the editor focuses the host's window. A field, a `select` until a pick, editable content and a control marked `data-hapto-keys` keep it. | to confirm |
| D108 | [Is the host told when state it does not list changed? (D1, D53, D92, D96)](#d108-the-host-is-told-of-state-it-does-not-list) | Yes, once at the tick that follows, after the parts' tick and the plugin's idle: a saved section a participant reported changed, an edit to a parameter made at run time, a learned mapping of one. Never for a load, a learned controller's write or a listed parameter. VST3 calls `IComponentHandler2::setDirty`; the C interface passes `HAPTO_RESTART_STATE`. | to confirm |
| D109 | [What builds, bundles, checks and runs a plugin crate outside this repository? (D27)](#d109-the-plugin-authors-command) | `cargo hapto`, a binary that runs Cargo, npm, Node and the plugin's standalone app and links no Hapto crate, so it serves any workspace: it writes a new plugin crate with fresh ids, finds the plugin crate, runs it while its author edits it, has its app write its page's bindings and checks them for CI, builds its page and module, lays out and installs its bundle, validates it, and checks a machine's tools and libraries. It warns when the workspace locks another Hapto version than its own. | to confirm |
| D110 | [How does a plugin run with no host, while its author works on it and as an app of its own? (D16, D100, D109)](#d110-the-standalone-exporter-and-app) | Through a standalone exporter over the same engine, which the app is the host of, and `hapto-standalone`, an app any plugin crate's binary runs: the editor in a window, a test signal to the audio output, the saved block kept between runs, on Windows, Linux and macOS (D120). | to confirm |
| D111 | [How does a plugin's author see it through a plugin format while working on it, with no real host? (D109, D110)](#d111-the-dev-host) | The standalone app's dev host: the plugin through Hapto's own VST3 and C interface test hosts, in process, its editor as the exporter's view below a bar that names the format, with a settings window of what the host sees, a tab each. It changes the sample rate, of those the device takes, and the most frames a block holds by reactivating the plugin as a host does, cuts blocks by a plan, and logs what the plugin tells the host. A switch of format starts the app again with the saved block, and a block the plugin refused is kept for the next run. It stands in for no real host. | to confirm |
| D112 | [How does a processor see its block's audio, and the widths it runs at? (D23, D97)](#d112-the-blocks-audio-and-the-layout-as-a-type) | As a type: `Processor::Layout` names the main bus's channels, a `Bus<IN, OUT>` at one width, with `Mono`, `Stereo` and the like for the common ones, or `AnyLayout` at each width `PluginInfo::layouts` lists. `Block::audio` lends the channels as `Audio`, walked by frame or by channel with no index or frame count, and in a `Bus` both are arrays that destructure. `Width` counts channels at run time, and `AudioBuf` owns audio for tests. | decided |
| D113 | [Where do the audio types live? (D112)](#d113-the-audio-types-crate) | In `hapto-audio`, a core crate of layer 1 beside `hapto-params` and `hapto-ump`, which `hapto-host` re-exports, so code that only writes audio, such as a voice, needs no host. | decided |
| D114 | [Which MIDI does Hapto pass inside, and how does MIDI 1.0 reach it? (D10, D23, D70)](#d114-midi-20-inside) | MIDI 2.0: `ChannelVoice` reads and writes MIDI 2.0's channel voice messages alone. The engine upgrades MIDI 1.0 on the way in with `Upgrade`, for every exporter, and an exporter downgrades with `Downgrade` only for a destination that takes MIDI 1.0 alone, both by the specification's Default Translation. Each packet keeps its `Origin`, so learn reads a value upgraded from MIDI 1.0 at the width it was sent at. | to confirm |
| D115 | [How does the standalone app reach the computer's MIDI devices? (D110, D114)](#d115-the-computers-midi-devices) | Through `hapto-midi-devices`, Hapto's own device layer, which only the app links: UMP alone, a device named by an id that survives the system's renumbering, the list's changes told at the tick, and each input read on the system's thread into a ring that never blocks, its packets placed at frames on the audio thread. Every MIDI 1.0 input is merged on group 1, as a host hands a plugin its MIDI, each upgraded with a translation of its own, and a SysEx from a device that sends no faster than the reader reads reaches a block whole. Each output's own thread sends each message at its frame's time. A device's close, or a loss in its ring, ends the notes and pedals it held. The reader names the slot that each packet came from, the writer can send to one output, and a device's input and output pair for MIDI-CI. WinMM, Windows MIDI Services (D124), ALSA's sequencer (D118) and CoreMIDI (D121) are its backends so far. | to confirm |
| D116 | [What does a plugin read of MIDI, and in what terms? (D10, D114)](#d116-midi-in-musicians-terms) | `hapto-midi`'s `Message`s, decoded from MIDI 2.0 in its meanings: values from 0 to 1 as `f32`, values with a centre as `Centred`, and keys, channels, groups and programs as types shown as musicians count them. Each note has a `NoteId` from its note-on until its voice ends, the host's where it names one, a note's own message names its key and only the note its host named, and a SysEx comes whole. The `Decoder` keeps its tables fixed, so decoding allocates nothing; what overflows them is counted. | to confirm |
| D117 | [How does an instrument give its notes voices? (D112, D116)](#d117-an-instruments-voices) | `hapto-midi`'s `Poly`, which gives each note one of the plugin's `Voice`s and plays a block with them: it cuts the block at each message, acts on it and renders the voices between. A voice renders by the note's `Expression`, its pitch, pressure, timbre, damper and pan from every source combined, into a `VoiceAudio`: the span's audio in the processor's own layout, whose frames place a mono voice by its pan at constant power. Notes are named by id, a key may sound twice, per-note controllers belong to the key as MIDI 2.0 keeps them, the pedals are continuous, and controllers 120 to 127 act as MIDI 1.0 defines them. | to confirm |
| D118 | [How does the app reach a Linux computer's MIDI devices? (D114, D115)](#d118-the-computers-midi-devices-on-linux) | Through ALSA's sequencer, with a client of the app's own for each open device. An input's client speaks the device's own MIDI version, so the kernel translates nothing: a MIDI 1.0 device goes through D114's `Upgrade` as on Windows, and a MIDI 2.0 device's packets arrive as they came. An output's speaks MIDI 1.0, which the kernel upgrades for a MIDI 2.0 device. The UMP calls are looked up at run time, a USB card is keyed by its serial number where it has one and any other card by where it sits on its bus, an output paces what it sends so no device's buffer overflows, and a close ends only the notes and pedals that the output left on. | to confirm |
| D119 | [How do the standalone app, the dev host and a plugin's VST3 editor run on Linux? (D53, D74, D101, D110, D111)](#d119-the-app-the-dev-host-and-the-vst3-editor-on-linux) | In X11 windows, through XWayland on a Wayland desktop, with the page in WebKitGTK in a helper process, one for each plugin in a host, so the host's process loads no GTK. The app plays through cpal's ALSA host at normal priority, or, with the `pipewire` feature, as a node of its own in PipeWire's graph, with JACK to add later. | decided |
| D120 | [How do the standalone app, the dev host and a plugin's VST3 editor run on macOS? (D53, D74, D101, D103, D105, D110, D111)](#d120-the-app-the-dev-host-and-the-vst3-editor-on-macos) | On macOS 14 and later, in AppKit windows, with the page in WKWebView in the host's process and a WebKit data store of its own for each plugin, which WebKit keeps per host. The app plays through cpal's CoreAudio host, and a VST3 bundle holds a universal binary and is signed ad hoc. | to confirm |
| D121 | [How does the app reach a Mac's MIDI devices? (D114, D115, D118)](#d121-the-computers-midi-devices-on-macos) | Through CoreMIDI. The app has one client, made on a thread of its own that runs its run loop, with an input port for each open source and an output port and a thread for each open destination. An input port receives the source's own MIDI version, so a MIDI 1.0 device goes through D114's `Upgrade` as on Windows and Linux, and a MIDI 2.0 device's packets arrive as they came. Every packet keeps the time that CoreMIDI stamped it with. An output's thread hands CoreMIDI each message once it is due, and an output's close ends only the notes and pedals that it left on. A device's endpoint is keyed by CoreMIDI's unique id and a virtual endpoint by its name, and the list keeps each device endpoint's entity, by which `Device::pair_among` pairs a device's source and destination (D115). | to confirm |
| D122 | [How does a plugin reach Logic, GarageBand and the other Audio Units hosts without JUCE? (D53, D59, D62, D86, D100, D101, D114, D120)](#d122-the-audio-units-exporter) | Through `au`, a native exporter of Audio Units version 2 on macOS. A plugin's component is an `aufx`, `aumf` or `aumu` by its category and MIDI, and its engine is bound to the thread that opens it, where `Initialize` from another thread runs when that is the main thread. It reports MIDI 2.0 to a host that sets MIDI 2.0 as its own protocol, and MIDI 1.0, which the engine upgrades, to any other. It sends the plugin's MIDI and MIDI-CI's replies through the output callback that the host set, the event list's when it set both, keeps Hapto's saved block in the class info, announces state through the present preset for Logic, offers the editor as a Cocoa view, and lists the plugin's factory presets (D160). The context name, the CPU load and AUv3 are to come. | to confirm |
| D123 | [How does `cargo hapto` lay out, install and validate a plugin's Audio Unit? (D120, D122)](#d123-the-audio-units-bundle) | On macOS, as a `.component` beside the VST3 bundle, holding the same universal module, with an `AudioComponents` entry read from a record that `export_au!` puts in the module. An install has macOS read its components again, and `cargo hapto validate` runs `auval -strict` in and out of process. Off macOS `export_au!` exports nothing. | to confirm |
| D124 | [How does the app reach MIDI 2.0 devices on Windows? (D115, D118)](#d124-the-computers-midi-devices-through-windows-midi-services) | Through a Windows MIDI Services backend beside WinMM. A list reads through Windows MIDI Services where the PC can use it outside Hybrid mode, and through WinMM otherwise, and an app can ask for either. The first list waits for the service to list its devices. The bindings are generated from Microsoft's metadata. One backend thread for the process owns the watchers, and the session and each endpoint's connection open on the thread that opens a device. A MIDI 1.0 endpoint is listed once for each cable and a MIDI 2.0 one whole. A MIDI 2.0 endpoint gets the block's MIDI 2.0 as it is, unless it takes MIDI 1.0. Hapto ships no copy of Microsoft's DLL, so an app uses Windows' own copy, which Microsoft plans for 2027, or one that its author puts beside it. | decided |
| D125 | [How does a page step a parameter, reset it or set it from typed text, and give a control of its own drawing the pointer and the keys? (B2, B3, D83, D107)](#d125-typed-parameters-and-the-control-hook) | Through `useParam`'s result, typed by the parameter's kind from the generated map that `createHooks` now takes, whose `step`, `reset` and `enter` the native side answers by the parameter's own step, default and units, and through `useControl`, which turns a drag, the keys, the wheel and a double-click into those calls for an element that the page draws. The template's page and the example gain's draw their controls on it, and no package of widgets ships. | decided |
| D126 | [How does a page call the plugin, so that the call reaches the plugin's state and the page's types follow its code? (B3, D99, D100)](#d126-commands-are-the-plugins-methods) | Through the plugin's own methods. `#[hapto_host::commands]` marks their impl block, and `Plugin::COMMANDS` names it. A page's call waits for the plugin's next tick, which runs it with `&mut self` before idle. The standalone app writes the commands' TypeScript, which `cargo hapto` checks, and a block that the plugin doesn't name fails to build. | to confirm |
| D127 | [How does a command do long work, such as loading a file, without blocking the page or the host, and bring its result back? (D99, D105, D126)](#d127-long-work-as-async-commands) | As Tauri does it. An `async fn` command runs on a tokio runtime of two workers that Hapto starts once per plugin binary, reaches the plugin through `PluginHandle::with`, which runs a closure at the plugin's next tick, and streams progress through an `ipc::Channel<T>` that the page passes, whose sends drop once the page is gone, as Tauri's do. The instance's end aborts its commands, and tests call through `Driver::call`. | to confirm |
| D128 | [How does a page show the plugin's values and call its commands with types that follow the plugin's code, with nothing typed by hand? (D106, D126, D127)](#d128-generated-values-and-one-bindings-file) | As tauri-specta does it, through one generated file of bindings. A struct of the plugin's `Value<T>` fields derives `ValueFields`, each keyed by its field's name, and the plugin names it in `Plugin::VALUES`. The editor binds the struct with `Page::values`, which checks that it is the one named. The standalone app writes `hapto.ts`, which holds the parameter map, the `Commands` and `Values` types, the types they name and the page's hooks, whose client on the WebView is made when a hook first runs. | to confirm |
| D129 | [How does a test render a page's component that imports its hooks from the page's bindings? (D128)](#d129-a-fake-webview-for-a-pages-tests) | As Tauri's mocks do it. The window holds its page's one client, which `clearMocks` closes, and `mockWebView` from `@hapto/page/mocks` fakes the window's `ipc`. The fake sends a snapshot of the test's parameters and values in reply to `ready`, and replies to each command through one handler, as Tauri's `mockIPC` does. | to confirm |
| D130 | [Which MIDI 2.0 per-note controllers can a host send a plugin's notes? (D59, D116)](#d130-the-per-note-controllers-a-plugin-reads) | Those that the plugin declares in `PluginInfo::note_controllers`, beside VST3's six note expressions. A registered controller takes its name in MIDI 2.0, and an assignable one the plugin's title. The VST3 exporter lists each as a note expression after the six, under VST3's type for it, on every channel unless a profile that the plugin offers claims it (D154), and doesn't list again a registered controller that one of the six stands for. A declared controller that the plugin sends goes out under the same type. Open: `Poly` keeps no assignable per-note controller, nor playing position or the piano profile's positions. | decided |
| D131 | [How does a note's MIDI 2.0 attribute pass between a VST3 host and a plugin? (D59, D130)](#d131-a-notes-attribute-through-vst3) | As VST 3.8's integer note expression for the note's id, both ways, of type 203000 plus the attribute type for a note-on and 204000 plus it for a note-off, with the attribute's 16 bits in the value's low bits. The component reads it as a VST3 plugin that isn't public reads what Cubase 16 sends. A note-on has one attribute, so the host's takes it, and a tuning beside it comes as the note's own pitch. | decided |
| D132 | [How does a plugin tell a host which orchestral articulations it plays, when those change with the sound it loads? (D24, D58, D131)](#d132-the-articulations-a-plugin-plays) | Through `Plugin::articulations(&self, group, channel)`, which returns a `hapto_midi::Articulations`, the Orchestral Articulation Profile's table of variations by classification and subclass. For a shell whose host reads them, the engine reads them at creation and at each tick, as it reads the latency, and tells the host when they changed. VST3's `NoteOnOrchestralArticulation::IInfo` returns them on every channel unless a profile that the plugin offers claims them (D154), and a change that a host can see sets `kNoteExpressionChanged` and `kKeyswitchChanged`, because VST3 names no flag of its own. | decided |
| D133 | [How many UMP groups of MIDI does a plugin take and send, and how does VST3 carry them? (D22, D59, D116)](#d133-a-plugins-groups-as-vst3-event-buses) | As many as `PluginInfo::midi_groups` declares, 1 to 16, which `manifest_info!` makes 1 unless it is given. Every format drops a packet on a group past them. The VST3 exporter offers an event bus for each group, in and out as the plugin takes and sends MIDI, named Group 1 onward, carries each bus's MIDI on its group, and gives each group 2,080 hidden controller proxies of its own, the first group's at the ids that a host saved. Learn's MIDI 2.0 assignable controllers take the pool's proxies on each group, and a mapping on one channel of any group takes one on each of the plugin's groups. | decided |
| D134 | [How does a page arm and forget MIDI learn on a parameter, and what menu does a right-click on a control open? (M1 to M3, L10, D125)](#d134-a-parameters-menu-and-midi-learn) | Through the page protocol. A parameter's state carries its learn, and the page arms and forgets it with a message, so a plugin's only learn code is `midi_learn`. A right-click opens the parameter's menu, with Learn, Forget and the page's own items. It is the host's own menu where a VST3 host offers one, as JUCE's is, and the system's menu elsewhere, drawn by hand on each system. A page that draws its own menu gets the same items. | to confirm |
| D135 | [How does the dev host play the computer's MIDI devices into the plugin in each format, and show each message? (D111, D114, D115, D116)](#d135-midi-in-the-dev-host) | As the app opens them, with a host's translation in each format. In VST3 the test host turns MIDI into note events, points on the plugin's MIDI mapping and data events with the exporter's own conversions, and turns the plugin's events back into UMP. The C interface gets UMP as the app hands it over. The MIDI tab switches each device, the session keeps the switches, and Activity shows each message in and out. | to confirm |
| D136 | [How does a plugin send MIDI to its own processor, as a keyboard on its page does? (D23, D114, D116, D126, D133)](#d136-midi-from-a-plugin-to-its-own-processor) | Through a `MidiSender`, which the plugin gets from its parts and whose `send` takes any `Message`. The engine plays what was sent at frame 0 of the next block, ahead of the host's MIDI, so the processor reads it in `block.midi` in every format. Learn doesn't read it, the host doesn't record it, and an activation drops what was sent before it ends. | to confirm |
| D137 | [How does a plugin that doesn't play its notes on `Poly`'s voices follow them? (D116, D117)](#d137-notes-tracked-apart-from-voices) | With `hapto-midi`'s `NoteTracker`, which `Poly` is built on. It reports when a note starts, when its key comes up under a pedal that holds it, when it is released and when it is cut off. It lists the notes held, oldest first, and gives each note's `Expression` and the damper of every key. A released note stays tracked until the plugin drops it or a new note takes its place. | to confirm |
| D138 | [How does a page name the controller that drives a parameter? (D134)](#d138-the-controller-that-drives-a-parameter) | By a name that Rust makes, such as "CC 20 on channel 2", which is the `Display` of learn's `Source`. A parameter's state carries it beside its learn, and `useParam` returns it as `controller`. Forget in the parameter's menu names the controller too, unless the plugin sets the menu's labels. | to confirm |
| D139 | [How does a plugin refresh its page's values at each tick, and make them, without a line of its own for each? (U7, D106, D128)](#d139-values-that-skip-equal-writes) | With `Value::set_if_changed`, which writes a value only if it differs from the one held, under one lock. An equal value is no write, so it moves no change count, keeps the origin, records nothing for undo and posts nothing. And with `ValueFields::new`, which the derive writes and which makes a struct whose values all have defaults. | to confirm |
| D140 | [How does a page show what the audio thread is doing, such as a level or the keys held down? (D9, D106, D128, D139)](#d140-values-that-the-processor-writes) | With a `LiveValue<T>` among the values of the page. Each activation's processor has a `LiveWriter<T>`, whose write copies the value and swaps one atomic, and whose `write_with` changes the last value written in place. Hapto keeps the value on the heap (D164), so a large one that is made, written and read by reference needs no room on any thread's stack. Each tick takes the newest, or with `write_max` the largest since the tick before, so a level meter loses no peak, and the page is sent it if it changed. It has its resting value while the plugin isn't active and once the host runs no blocks. The page can't set it. | to confirm |
| D141 | [How does a plugin give its processor something large that a worker thread loaded, such as a sample, while the processor plays? (D9, D127)](#d141-values-that-the-plugin-hands-its-processor) | Through a `Handoff<T>`, which `Parts::handoff` returns. Its `send` hands over a value from any thread but audio, and each activation's processor takes the newest from a `HandoffReceiver<T>` of its own, which it plays through `&mut T`. The audio thread never drops a value, and Hapto frees one that was replaced at the next tick. A value outlives the activation, unless the plugin clears it. | to confirm |
| D142 | [Can a plugin keep a learned controller out of the MIDI that it reads? (L5)](#d142-a-learned-controller-and-the-plugins-midi) | Yes, with `Config::exclusive`, which is off by default. Before the processor reads a block, learn then removes each message that a mapping matches, and each that it captures while a target is armed. A note-off still reaches the processor, and so do a footswitch that comes up to 0, a channel mode message and a controller that the plugin shares (D155). | to confirm |
| D143 | [How does a user teach an instrument which controller is its sustain pedal? (L1, L5, L9, D134, D142)](#d143-a-remap) | Through a remap, a controller that the plugin reads and that the user may replace with another one, which `Plugin::REMAPS` names with a key. It's one of learn's targets. Learn rewrites the other controller's messages into the plugin's own, so the processor needs no code, and the page shows and teaches it with `useRemap`. A controller that the user taught to a remap does nothing else, unless the plugin shares it, and the newer mapping wins. The plugin's shared controllers stay in the block (D155). | to confirm |
| D144 | [Does the host hear a parameter write made on the audio thread? (H4, D1, D28, P6)](#d144-the-audio-threads-writes-and-the-host) | Yes, through H4's relay at the main thread's tick, which tells the host each burst of writes as one gesture that ends about a second after the last value. The processor's own `AudioParams::edit` is always relayed, and a learned write is relayed when the plugin sets learn's `Config::tell_host`, which is off by default. | to confirm |
| D145 | [How does a plugin show a parameter's value as text of its own, such as "12.00 kHz" or a key's name, and read typed text back? (P17, D90, D93, D125)](#d145-a-parameters-own-text) | A float's declaration takes a format, `fn(f32) -> String`, and a parse, `fn(&str) -> Option<f32>`, as JUCE's `stringFromValue` and `valueFromString`, and `format_real` and `parse_real` call them, so every host, the C interface and the page use them. The text comes before the unit, a bool and a choice keep their labels, and `hapto_params::text` has pairs for hertz, milliseconds and decibels. | to confirm |
| D146 | [What does `hapto-ci` hold, and what does it depend on? (D24, D25)](#d146-the-midi-ci-crate) | Every MIDI-CI v1.2 message read and written, a responder and an initiator, a conformance suite, and each published profile's IDs, details replies and profile data as types. It doesn't depend on `hapto-host`, and its message layer reads without allocating and builds without `std`. Property Exchange sits behind a `pe` feature, on `serde_json` and `miniz_oxide`. What a profile's messages mean to a receiver stays in the plugin. The messages, the rules, the profile modules, and the responder, the initiator and the conformance suite for management, Profile Configuration, Property Exchange and Process Inquiry are built. | to confirm |
| D147 | [How does a plugin offer MIDI-CI profiles, answer their details and hear them turn on and off? (D24, D132, D146)](#d147-the-profiles-a-plugin-offers) | Through `Plugin::profiles`, which the engine reads at creation and at each tick, as it reads the articulations, and `set_profile`, `profile_details` and `profile_data` on the main thread. `set_profile` returns nothing, and the profiles that the plugin lists next show what it did. A processor receives an initiator's Set Profile On or Off through `Processor::profile` at the request's frame where the engine replies in-band, and any other change before `process` in the block after the tick that read it, and writes a MIDI Message Report through `Processor::report` (D156). Built through the C interface, and VST3's own signal to its host through the VST3 exporter (D154), apart from the details that a profile sends as notifications and another format's signal, such as a CLAP host's extension. | to confirm |
| D148 | [How does a plugin's author test MIDI-CI without a device or a DAW? (D24, D135, D146)](#d148-the-dev-host-as-a-midi-ci-initiator) | Through the dev host's MIDI-CI tab, an initiator built on `hapto-ci`. It discovers the plugin, turns its profiles on and off, decodes each details reply, browses its Property Exchange resources, asks for a MIDI Message Report, runs the conformance suite and logs each transaction. In VST3 it plays the DAW from the plugin's declarations, and only there can a switch turn on the plugin's in-band answering, for experiments. Built through the C interface, apart from details decoded by the profile modules' types, Property Exchange, VST3 and replies on a device's paired output. | to confirm |
| D150 | [Which MIDI 2.0 registered controllers does a host send to a plugin's parameters? (D22, D130, D133)](#d150-the-registered-controllers-a-plugin-ties-to-its-parameters) | Those that the plugin declares in `PluginInfo::registered_controllers`, each a `RegisteredController` of a bank, an index and a parameter's key. The VST3 exporter lists each through `IMidiMapping2` on every channel of each of the plugin's event buses unless a profile that the plugin offers claims it (D154), before the pool's proxies, so a host that reads the list can send it to the parameter at full resolution. An RPN through the grid reaches the plugin's MIDI at 14 bits. Wherever the controller reaches the plugin's MIDI from the host, in every format, the engine moves the parameter in its block as the plugin's own sync, which the host re-reads at most about six times a second, with M2-115's bins for a stepped parameter, and takes the message out of the block. A bank or an index past 127, the null function, MPE's bipolar pressure and third dimension, an empty key, a plugin without MIDI input, a controller declared twice and two controllers on one parameter fail the build, and a key that names no parameter builds no instance. Open: no host has been checked to send a registered controller to a listed parameter. | to confirm |
| D154 | [What does a plugin's MIDI-CI profile bring to VST3, which lists no profiles? (D24, D130, D132, D147, D150)](#d154-what-a-plugins-profiles-bring-to-vst3) | The items that the profile's specification defines and the plugin declares, listed through VST3's own interfaces only where an offer of the profile that is on reaches: the Orchestral Articulation Profile's articulations, their note-on attribute types, playing position and the mute's controllers, the Piano Profile's positions and bank 0x41, the Drawbar Organ's bank 0x40 and the Rotary Speaker's bank 0x60. An item that no offer claims lists as before, a profile with no counterpart lists nothing, and a change restarts the component once, with the flags of the lists that it moved. | to confirm |
| D155 | [Which controllers can a plugin keep working beside the user's learned mappings, as a profile requires? (D142, D143, D147)](#d155-controllers-that-learn-shares) | Those that `Plugin::shared_controllers` names, by group and channel, which the engine reads at creation and at each tick, so the list follows a profile as it turns on and off. A shared message moves its target and stays in the block, a remap whose own controller is shared plays from both controllers, and a shared message that plays a remap on another controller is followed by a copy as that remap, so a shared controller taught to a pedal plays both. Learn captures and maps a shared message as it does any other, and the list is empty by default. | to confirm |
| D156 | [How does a plugin reply to MIDI-CI's MIDI Message Report with its state? (D24, D146, D147)](#d156-the-midi-message-report) | A plugin declares the kinds that it reports in `Plugin::MIDI_REPORT`, and its processor writes its state through `Processor::report` into a `MidiReport`, in any order. The responder replies at the tick, and the next block calls `report` before `process` and sends the report whole, at frame 0 after the replies and ahead of the plugin's own MIDI, to the port that asked: the beginning, the messages that the request covers in MIDI-CI's order with a note-off after each note-on, and the end. A report that never fits the replies' room gets a NAK, and one that doesn't fit beside the block's other replies waits for the next block. Built through the C interface, the standalone app and the dev host. | to confirm |
| D157 | [How does a plugin take part in MIDI-CI's Property Exchange, and what does it serve from what Hapto knows, from its programs and from the controllers that it declares? (D24, D146, D147, D148, D160)](#d157-property-exchange) | Through `hapto-ci`'s `pe` feature, which hapto-host turns on. Wherever the engine replies in-band, a plugin with a MIDI-CI identity serves ResourceList, DeviceInfo from its `PluginInfo`, ChannelList from its profiles, and ProgramList from `Plugin::programs`, which by default lists the factory presets that Program Change loads. ChannelList's entry at channel 1 names the current program and links to ProgramList, which pages by offset and limit, and to ChCtrlList, which lists the controllers that the plugin declares, as AllCtrlList does on every channel, with their labels in CtrlMapList. Program Change selects a listed program through `Plugin::select_program`. The responder chunks each reply to the initiator's largest SysEx, refuses a Set of each resource with status 405, and sends a subscriber of ChannelList, ProgramList or a controller list a notify when that list changes. Time reaches it through `set_time`, and chunks that don't fit a block wait on the main thread. The initiator gets, sets and subscribes, and the suite checks a device from the initiator's side. A plugin's own `X-` resources come later. | to confirm |
| D158 | [How does the standalone app offer itself to a DAW as a MIDI 2.0 device? (D24, D115, D121, D124)](#d158-the-app-as-a-midi-20-endpoint) | Through `App::with_endpoint`, which makes the app's own UMP endpoint with `hapto-midi-devices`' `VirtualEndpoint`: a virtual device of Windows MIDI Services, or a UMP endpoint of CoreMIDI's on macOS 15 and later. It declares a name, a product instance id, a device identity and function blocks, which the plugin fills in, and replies to UMP Stream messages. Its input and output pair with each other, so a DAW plays the plugin and reaches its MIDI-CI responder through it. The app's own lists leave it out, no filter decides it, and the app makes it again after the MIDI service restarts. Not on Linux or in the dev host. | to confirm |
| D159 | [How does CI build its tests, so that a full run ends well inside its time limit and still tests what a host runs?](#d159-cis-test-builds) | The `rust`, `linux` and `loom` jobs build the tests on optimised code with the release profile's optimisation and no debug assertions, but without its fat LTO and single codegen unit. Every debug build in `ci.yml` keeps only line tables. A job that builds a shipped bundle or counts instructions keeps the release profile, which `Cargo.toml` leaves as it was. The nightly workflow runs the same tests with the release profile on Windows, macOS and Linux, so the build that ships is still tested before a release. | to confirm |
| D160 | [How does a plugin ship factory presets, offer them in a host's preset menu, and let its page list, load and save the user's own? (D58, D80, D84, D103, D122, D128)](#d160-factory-presets-and-the-hosts-program-list) | `Plugin::PRESETS` lists factory presets, each a saved block that loads through the saved state and its migration, keeping the bypass, MIDI learn and the keys the plugin names, checked at compile time and by `check_presets`. VST3 offers them as a program list whose parameter shows the factory preset in effect by its name, Audio Units as factory presets, and the page's `usePresets` hook lists, loads and saves the user's own as JSON files in the data folder, each refusal with a reason. A load or a save reads the state as it is at the call. MIDI Program Change loads one only in a plugin that turns it on. | to confirm |
| D161 | [How does a plugin find the files that ship with it? (D105, D109, D123)](#d161-a-plugins-own-files) | Through two functions of `hapto-host`. `module_file` returns the file that holds the plugin's code, which in a host is the plugin's module and not the host's program. `resources_folder` returns the bundle's `Contents/Resources` when the module is two folders below a `Contents` folder, as in a VST3 bundle, an Audio Units component and a macOS app, and the module's own folder otherwise. Neither checks that a file is there. `cargo hapto build` copies into the bundle the files and folders that the manifest lists under `resources`. | to confirm |
| D162 | [What does one `cargo hapto build` make, and how does a plugin's standalone app ship? (D109, D123, D161)](#d162-the-app-that-ships) | The manifest declares what the crate ships, and the command line narrows one run. The crate's default features declare its plugin formats, as before, and `standalone = true` in `[package.metadata.hapto]` declares that its app ships. A plain build lays out all of it under `target/bundle/`: the app as a folder that holds the program with the plugin's resources beside it on Windows and Linux, and as a signed app bundle on macOS. `--format` narrows a run to `vst3`, `au` or `standalone`, and refuses `standalone` or `au` for a crate that has none. | to confirm |
| D163 | [Where does the engine keep a plugin's processor while the plugin is active, so that a large one doesn't overflow the stack? (D58, D59, D73)](#d163-where-the-engine-keeps-a-processor) | In a `Box`, from the plugin's `activate` until its `deactivate`, so an activation moves a pointer and its frames don't grow with the processor's size. The trait is unchanged, so the processor is on the stack once where it goes into its box and once where it goes back to `deactivate`, each in a function of its own marked `#[inline(never)]`. | to confirm |
| D164 | [Where does Hapto keep a live value, so that a large one doesn't overflow the stack? (D139, D140, D163)](#d164-where-a-live-value-is-kept) | On the heap, from the call that takes it. The rule is that Hapto's own code never holds a live value inline in a struct that it moves, and takes or returns it by value only at the calls that a limit bounds. A live value is made, written and read by reference with `from_ref`, `write_with` and `with`, and the calls that take or return one by value don't compile for more than 16 KiB. Guard tests run each path with a large value on a small stack, and CI checks the stack frames of the functions that those tests instantiate. Where a plain value is kept is [a separate decision](#d165-where-a-plain-value-is-kept). | to confirm |
| D165 | [Where does Hapto keep a plain value, so that a large one doesn't overflow the stack? (D139, D164)](#d165-where-a-plain-value-is-kept) | Inline, and `Value::new` doesn't compile for a value of more than 8 KiB, with a build error that says to keep its longest array in a `Vec`. Undo's commits keep the values that the writes replace, so no write clones the value. serde's `rc` feature is on. | to confirm |

The rest default without asking: host and learn writes become visible to every
poller even with no editor open (P13); the non-finite table stays per origin
(P3), since hosts can observe it; a menu prefix collision is an error (M2); a
JSON `null` section means absent (S7); collections undo as owned lists only,
with no passive snapshot retrofit (U17); every learn defect still open in v0.7.0
is fixed rather than reproduced (L2, L3, L6, L7, L8, L9, L10, H4).

**What blocks what.** P1 (store) and P2 (snapping) come first; nearly every rule
is phrased in terms of them. P6 (origins) gates undo's recorder API, since undo
can only learn of writes from the write itself. P11 (gestures) gates P12, undo's
one-step rule and the learn relay. Session S5 to S10 gate undo's restore
neutrality (U16). The learn dispatch table (L4) depends only on P1 and P8 and
can be built in parallel with undo; everything else in learn sits on it.

**Bugs in the C++ Seam this design must not repeat** (section 9 has all of
them): a shared parameter loses host updates when one of its two views is
destroyed (no per-target registration count); when a range's end sits less than
half a step past the last lattice point, writing the end, a host 1.0 or a reload
lands on that point instead; views keep the announced value instead of the
stored one; the learn dispatch table's publish and lease can reorder and free a
snapshot the audio thread is reading; nested undo during a replay corrupts the
history; and the learn host relay can overwrite a newer value.

## The decisions in full

One section per decision, in order. Each gives the question, what the C++ Seam
did, what Rust does and what else was considered, and links its history when it
has one.

### D1. A plugin's own write and the host

**Question and C++ Seam.** Does a write by the plugin's own code tell the host?
(P6) Only when it happened to run on the UI thread, and then a value with no
begin or end.

**Rust.** The write states one of two intents, and neither records undo. An edit
reaches the host as one gesture; several values changed together share it. A
sync (preset recall, randomise) changes values with no gesture and asks the host
to re-read them (VST3's values-changed restart, CLAP's value rescan), so no
automation lane is touched. An edit that the processor makes on the audio thread
reaches the host at the next tick, one gesture for each burst (D144).

### D2. Undo's before-state on mid-gesture enrollment

**Question and C++ Seam.** Where does undo's before-state come from when
enrollment happens mid-gesture? (U3) The value at enrollment; tests pin it.

**Rust.** The value when the gesture opened (U2 allows it). The Rust gesture
record carries it, and undo returns to the pre-drag value. A change from C++.

### D3. Undo during a replay

**Question and C++ Seam.** Undo or redo requested while a replay is applying?
(U12) Unguarded. A nested undo moves the cursor twice and marks a step undone
without replaying it; a nested redo moves it +1 then −1, so the undone entry
lists as applied and the redone one as undone (`juce_UndoManager.cpp:254-271`).

**Rust.** Refuse with `HistoryError::Replaying` (U12).

### D4. Unknown parameter ids in a loaded block

**Question and C++ Seam.** Unknown parameter ids in a loaded block? (H2)
Dropped, and gone at the next save, while unknown session sections are kept.

**Rust.** Keep them and save them back after the declared ones, like session
sections. A load replaces the kept set, so the same block always gives the same
state (H2).

### D5. Reading blocks saved by the C++ Seam

**Question and C++ Seam.** Must Rust read blocks saved by the C++ Seam? (H1) Not
applicable.

**Rust.** No. The C++ Seam shipped in no product: its only users were internal
validation plugins, which saved their own state format. Rust reads only its own
blocks, so JUCE's VST3 and AU parameter-id derivation and state containers need
no matching.

### D6. A participant that registers after a restore

**Question and C++ Seam.** A participant that registers after a restore that had
no section for it. (S10) Keeps whatever it holds.

**Rust.** Reset it to its defaults, once per key per restore (the restore
records which keys it lacked, and the first participant to register such a key
takes its reset), so a restore is a complete assignment for every key it lacked.
A second participant that registers the same key after that keeps its state. A
change from C++.

[History](decision-history.md#d6-a-participant-that-registers-after-a-restore)

### D7. Restore neutrality for undo

**Question and C++ Seam.** Restore neutrality for undo: a time window, or an
origin on each write? (S12, U16) An opt-in window that recorders watch, with
documented side effects (an unrelated open drag on a plain value is rebased; a
recorder connected, in signal order, after an open listener that registers a
participant records that participant's apply).

**Rust.** Parameters restore with `Origin::Restore`; the session sets the
`RestoreClock`'s applying mark around each participant's apply (D19); undo reads
the clock's counts on every operation and clears when either has moved (D20).
Every history is neutral to restores; there is no opt-in, and no option keeps
history across a restore (C++ had one, `keepHistory`,
`seam_UndoRecorder.h:1626-1636`).

### D8. The history bound

**Question and C++ Seam.** History bound default. (U19) A 30,000-unit cap with a
floor of 30 transactions; the comment claims unbounded and that 0 means no
limit, but JUCE raises 0 to 1. A step's units were its action's size plus its
two payloads, which the action's size already holds, so payloads counted twice;
heap was excluded.

**Rust.** Same unit, defined: the bytes a step's stored values keep alive plus a
fixed overhead of 32 units, booked once, when it is recorded. What a value keeps
alive is its `UndoSize`, a trait of `hapto-undo` apart from `UndoEq` that every
enrolled value and list element implements: `size_of_val` by default, and for
the standard strings, vectors, boxes, shared pointers and collections their heap
too, a vector by its capacity, so a 64 KiB `Vec<u8>` books its 64 KiB.

A list's insert books only the element's handle, since the element stays in the
list until an undo moves it into the step; a remove or a clear books the
elements it holds. 30,000 units and a floor of 30 entries, documented as what
they are. A parameter step books 40 units, so about 750 fit, close to what C++
held for float steps; pruning drops whole entries, and the floor keeps 30
however large they are, so 30 steps of a 64 KiB value keep about 4 MiB.

**Alternatives.** The alternatives were a size function passed at enrollment,
with a byte cap that overrides the floor, or sizing folded into `UndoEq`.

[History](decision-history.md#d8-the-history-bound)

### D9. Sequential consistency of the learn dispatch table

**Question and C++ Seam.** How the learn dispatch table gets sequential
consistency. (L4) Acquire/release, which is not enough.

**Rust.** A `triple_buffer` holds the published table: the audio thread takes
the newest without waiting, locking or freeing, and a replaced table drops on
the UI thread at a later publish, so Hapto writes no `unsafe` there.

**Alternatives.** Had that failed, the hand-written form: SeqCst fences on both
sides, the form `loom` can check (L4), with the loom models in the table's first
commit.

[History](decision-history.md#d9-sequential-consistency-of-the-learn-dispatch-table)

### D10. Learn over MIDI 2.0

**Question and C++ Seam.** Learn over MIDI 2.0. (L2, L6) MIDI 1.0 only: CC 64
maps to 0.50394; NRPN assembled from four controllers.

**Rust.** The UMP group and channel join the source (D21). MIDI 1.0 values
normalise centre-anchored, as the MIDI 2.0 specification translates them: `v ≤
c` gives `v / (2c)`, otherwise `0.5 + (v − c) / (2(max − c))` (7-bit: c = 64,
max = 127; 14-bit: c = 8192, max = 16383), so 0, the centre and the maximum land
exactly on 0, 0.5 and 1, and a controller reads the same, within 1.3e-5, whether
it arrives as MIDI 1.0 or in a host's MIDI 2.0 translation.

MIDI 2.0 values are linear, `v / max`, within 1e-5 of centre-anchoring at 16
bits and 1.2e-10 at 32. A VST3 host hands a note's velocity as a float, which
reads linearly too: a keyboard's 64, handed as 64/127, reads 0.50394 through
VST3 and 0.5 through the C interface or the app. Read as MIDI 1.0's instead, it
would go back out of a thru plugin as 63.5/127, which a host that truncates
reads as 63. Native MIDI 2.0 assignable controllers are learnable.
MIDI 1.0 reaches learn upgraded to MIDI 2.0, an NRPN as an assignable
controller, and learn narrows each value back to the 7 or 14 bits it was sent
at (D114). Pitch bend is not learnable; if it becomes learnable, it is
centre-anchored at every width, since its centre is its rest position.

[History](decision-history.md#d10-learn-over-midi-20)

### D11. A drag's close and a restore that landed during it

**Question and C++ Seam.** At a gesture's close, does the drag's value overwrite
a restore or host write that landed during the drag? (U1, U11, U15, U16, H3) Yes
on an undo-enrolled parameter: recording the step applied it, which wrote the
drag's last value over the store inside one extra host begin and end
(`seam_UndoRecorder.h:146-149`, `:172`, `:834`). Not enrolled, the restored or
host value stood.

**Rust.** The restored or host value stands. The close records its step and
writes nothing, so enrollment never changes how a value behaves.

### D12. Host step metadata for a stepped range

**Question and C++ Seam.** Host step metadata for a stepped continuous range.
(P17) Continuous to VST3 and AU: the range was not discrete, and JUCE sends
VST3's step count and AU's integer range only for a discrete parameter. AAX got
the count.

**Rust.** Continuous to every host. VST3's step count and CLAP's stepped flag
are set for bool and choice only. The JUCE adapter reports the range as not
discrete with its real count, so AAX gets what it got before. Not built yet: the
C interface passes no step count for a continuous range, so through the adapter
a stepped range has JUCE's default count.

[History](decision-history.md#d12-host-step-metadata-for-a-stepped-range)

### D13. When a session restore applies

**Question and C++ Seam.** When does a session restore apply to participants?
(S5) Inline, before `restore` returned, when called on the UI thread with no
pass running (`seam_SessionRegistry.h:755-756`); from a posted hop otherwise.

**Rust.** Always on a later UI tick, whatever thread the restore came from. A
change from C++.

### D14. A participant whose apply fails

**Question and C++ Seam.** What does a participant whose apply fails keep? (S7)
The raw section only when the apply, or the capture after it, threw. The
contract and the shipped participant reset to defaults on data that did not
decode, and the next save wrote the defaults over it.

**Rust.** Any failed apply keeps the participant's state and saves its raw
section back unchanged. A change from C++.

### D15. The page's state after its own write

**Question and C++ Seam.** Does the page get a parameter's state back after its
own write? (B2) No. A write that changed nothing returned early, and the echo of
one that did was suppressed, so the page never learned the snapped value of its
own write.

**Rust.** Yes. The native side answers every `set`, `gestureEnd`, `step`,
`reset` and `enter` (D125) with a
`Param`, changed or not, so the page always ends on the store.

### D16. Where the WebView pieces live

**Question and C++ Seam.** Where do wry's IPC handler, the custom-scheme asset
server and "open the page in this window" live? Not applicable.

**Rust.** In `hapto-webview`, a shell-tier crate on `hapto-bridge`, `hapto-host`
and wry, built for Windows, Linux and macOS. `hapto-bridge` has no window or
WebView dependency under any features.

[History](decision-history.md#d16-where-the-webview-pieces-live)

### D17. Learning notes

**Question and C++ Seam.** Does learn take notes? (L2) No: control changes and
NRPNs only (`seam_MidiSource.h:13-14`).

**Rust.** Keep `Source::Note` for instruments that learn keys to parameters. A
note-on writes its velocity, scaled as D10 scales a controller: centre-anchored
for MIDI 1.0, linear for MIDI 2.0's 16-bit velocity (the attribute beside it is
not velocity). A note-off writes nothing, so the value holds as a controller's
does. A MIDI 1.0 note-on at velocity 0 is a note-off; a MIDI 2.0 one is a
note-on. An arm states whether it takes a note, so a key played while learning a
controller does not take the arm.

A glide to the new value is the plugin's, not Hapto's.

### D18. Earlier in-house code

**Question and C++ Seam.** May earlier in-house code come into this repository,
and in what form? Not applicable.

**Rust.** An EQ and a VST3 shell from earlier in-house Rust work may seed the
example plugin and the VST3 exporter. What lands is generic Hapto code under
Hapto's own names: no product names, branding, presets or product-specific
controls, and no references back to the projects it came from. Nothing else
comes over. The example plugin is a generic EQ.

[History](decision-history.md#d18-earlier-in-house-code)

### D19. The restore counter and the applying mark

**Question and C++ Seam.** Where do the restore counter and the
applying-a-restore mark live? (U16, S6, S12) A window signal the session emitted
and recorders watched.

**Rust.** In a `RestoreClock` in `hapto-params`: a count of restores stored and
a count of restores completed. The applying mark is the applying thread's own: a
thread-local list of the clocks that thread is applying a restore for, each with
its guards' depth. Only the thread that took the mark records nothing, so a
worker thread's write while the UI thread applies records as the worker's.

The session writes the counts and takes the mark (and the saved block's load
bumps the stored count, H3), undo reads both, and both take the clock from the
`ParamSet` that owns it (D52), so undo and session never depend on each other.

**Alternatives.** The alternative was the applying thread's id stored in the
clock.

[History](decision-history.md#d19-the-restore-counter-and-the-applying-mark)

### D20. The window between a restore's store and its apply

**Question and C++ Seam.** What closes the window D13 opens between a restore's
store and its apply? (U16, S5) A restore on the UI thread applied inline, so
only an off-thread restore had the window.

**Rust.** Undo clears its history when either count has moved: at its first
operation after a restore is stored, and again when that restore's apply
completes, which drops any step recorded in between; a pending restore outranks
live edits (S8).

### D21. What a learn binding records of its MIDI source

**Question and C++ Seam.** What does a learn binding record of where its MIDI
came from? (L2, L9) The channel alone, −1 meaning any; MIDI 1.0 has no group.

**Rust.** The UMP group and the channel, each with −1 meaning any, in the source
and in every saved `midiLearn` entry from schema 1, so two controllers on
different groups stay apart and no migration follows. In VST3 the group is the
event bus index, as the MIDI 2.0 working group's helper reads it.

### D22. Controllers reaching learn in VST3

**Question and C++ Seam.** How do controllers reach learn in VST3, which
delivers them only as parameter changes? (L2, L3) JUCE's wrapper added a hidden
parameter per channel and controller (16 × 130: the 128 control changes, channel
pressure, pitch bend) whenever the plugin took MIDI input
(`JUCE_VST3_EMULATE_MIDI_CC_WITH_PARAMETERS`,
`juce_audio_plugin_client_VST3.cpp:104-108`). No `IMidiMapping2`, so no MIDI 2.0
assignable controllers.

**Rust.** The VST3 exporter owns hidden proxy parameters in a reserved id range
that no key's hash may land in (D31): the same 16 × 130 grid, and a fixed pool
for MIDI 2.0 assignable controllers. The grid is listed twice, through
`IMidiMapping` and through `IMidiMapping2`'s list of MIDI 1.0 controllers,
since a host that finds the second may never ask the first. While a
target is armed, `IMidiLearn2` binds the controller it reports to a free proxy,
published through `IMidiMapping2` and
`restartComponent(kMidiCCAssignmentChanged)`; capture still happens on the audio
thread, from that proxy's next change.

The exporter turns each proxy change into a UMP at its offset, so learn has one
input path, and a proxy is never a target, so a learned write never reaches the
host as an edit of a proxy. It reaches the host as an edit of its target only
through the relay, while learn's `Config::tell_host` is on (D144). A product's
own controller block (a fixed NRPN range, say) is pre-mapped by that plugin, not
built into Hapto.

The grid is built. For a plugin that takes MIDI, the exporter lists 2080 hidden
proxies per group (D133), not automatable, after the plugin's own, and names
them through `IMidiMapping`. A proxy's value is its MIDI 1.0 controller's, which
the host divided by 127, or by 16383 for the bend, and it shows as that number,
so the exporter rounds it back to those bits and the engine upgrades it as it
does any MIDI 1.0 (D114): learn then narrows it exactly. Its title starts with
"MIDI CC ", as JUCE's do. Ardour leaves such a parameter out, where it would
send back every listed value after a preset, and a proxy keeps none, so the
preset would set the volume to 0. The proxies and the
host's notes come in lists of their own, so the engine puts a block's MIDI in
time order, those at one frame in the order the exporter handed them over: the
controllers first, as JUCE's wrapper hands them. Each controller comes in a
queue of its own, which orders its points but not the queues among themselves.
So at one frame a queue's first point goes before any queue's second, and among
points of one place a parameter's address, controllers 98 to 101, goes first
and a 14-bit controller's high byte, controllers 0 to 31 with data entry's 6
among them, next. A data entry finds its address and a low byte (32 to 63) its
high byte whatever order the host lists the queues in, and a parameter number
set and then closed with the null number at one frame keeps that order. Other
controllers at one frame come in the queues' order. Open: a host that keeps one
point a frame in each queue, the last, sends the null number alone there, so
the data entry beside it finds no number, and no order can mend that.

`IMidiMapping2` and the pool are built. `IMidiMapping2` lists the grid as its
MIDI 1.0 controllers. Its MIDI 2.0 ones are the registered controllers that
the plugin ties to its parameters (D150) and then the pool's bound proxies. The
pool holds 128 proxies, listed hidden after the grid, each carrying one
MIDI 2.0 assignable controller on one channel of one group. A slot is bound:

- For each mapping of an assignable controller on one channel, on its group.
  A mapping on any group binds a slot on each of the plugin's groups (D133).
- For a controller that `IMidiLearn2` reports while a target that takes
  controllers is armed, until learn captures it or is disarmed.
- For a mapping on any channel, on each channel where the host reports its
  controller, on its group or any of the plugin's, even with learn disarmed. Its
  first movement on a new channel is lost.

Each tick brings the pool in line with learn's mappings and its arm, so a
load needs no state of its own, and the host reads the lists again whenever a
slot changed. Only VST3 routes controllers one by one, so only its host is
told. A slot let go isn't bound again until the host has read the list,
because until then the host may still send its old controller there. A
controller that waits for such a slot is bound at the tick after the read and
isn't counted as a fault. When no slot is free and none waits for the read, a
reported controller takes one that no mapping keeps, and then
one held for armed learn. With none it isn't bound, which counts as one fault
until the pool has room again. Learn binds no registered controller, so the
pool takes none, and it binds MIDI 1.0's NRPNs as assignable controllers, so
a mapping of one takes a slot too. A pool proxy's change reaches the engine as
its controller's MIDI 2.0 packet at full width. Open: a plugin that reads
assignable controllers itself, rather than through learn, receives only the
ones in the pool. Open: whether Cubase also sends a MIDI 1.0 NRPN to the pool's
proxy for its number, so learn would read it twice.

A probe plugin checked the route in Cubase 16 on 2026-11-06. Cubase read both
of `IMidiMapping2`'s lists at load and again inside every
`restartComponent(kMidiCCAssignmentChanged)`, 12 times of 12, on the main
thread. A controller moved to another proxy reached the new one 4 times of 4,
with no stale routing. A controller heard through `IMidiLearn2` reached the
proxy just bound to it 14 to 21 ms after the restart, 4 times of 4, and hidden
proxies received their controllers as visible parameters do. Cubase never
called `IMidiMapping` or `IMidiLearn` while the plugin had the second versions,
which is why the grid is listed through both. Not seen: a MIDI 2.0
controller, since no MIDI 2.0 source was connected.

**Alternatives.** The alternatives were the grid alone, as JUCE built it, with
the pool after the Cubase check, or no learn in VST3 until a later stage.

[History](decision-history.md#d22-controllers-reaching-learn-in-vst3)

### D23. How the processor sends MIDI

**Question and C++ Seam.** How does the processor send MIDI? JUCE's
`processBlock` takes one `MidiBuffer`, read as input and replaced as output.

**Rust.** `Processor::process` takes one `Block`: its audio in place (D112),
`midi` and `midi_out`. `midi` is the block's MIDI, decoded once by the engine
into messages, each at its frame, with the packets they came in beside them
(D116). The engine decodes every block, read or not, with a decoder that lives
with the processor, so a note or a SysEx that spans blocks stays right; a block
in pieces hands each piece its share, at frames from its own start. `midi_out`
sends a message encoded anew, a note its host named keeping the host's id, or
packets as they are, and `MidiOut::thru` sends a block's packets on as they
came, as MIDI thru, which is never implicit. A message that arrived and is sent
anew goes out as its decoded values say, so thru by messages would lose the
clock, the transport and what else the decoder doesn't read, and a key struck
twice would come back with two note-offs. All of it goes into one list in the
order the plugin sends it, whose capacity
`ProcessSetup::max_out_events` fixes at activation (past it, dropped and
counted), a SysEx whole or not at all. One sent past its piece's end goes at the
piece's last frame, as MIDI in does, so nothing lands in a later piece or past
the block. A block of no frames, such as a VST3 host's flush, plays nothing, but
its MIDI is kept, put in order and upgraded at once, so the next block's
parameter-number controllers never overtake a kept data entry, then played at
frame 0 of the next block with frames, before that block's own MIDI, in its
room and with its drops. A reset asked meanwhile runs before it, and an
activation or a deactivation drops it. It lives with the processor, in the
audio slot, so a flush on the UI thread hands it over safely. A pedal's release
or a note-off in a flush then still ends its sound, where JUCE's VST3 wrapper,
nih-plug and Steinberg's own sample synths lose it. Open: a note-on kept from a
flush that a stop follows plays after the stop's reset.
`Block::spans` cuts a block at each frame a message arrives at, so a plugin acts
on each message and renders on to the next. Open: a cap on a span's length waits
for an effect that needs its modulation to move at least that often. A note's or
a channel's message, a SysEx, and a transport message once Hapto decodes one cut
a span. A packet that no message
stands for, such as the timing clock, cuts none, since it changes nothing that
sounds and would cut up to 120 times a second, and it is in the packets of the
span whose frames hold it. Writing this down now keeps a message decoded later
from adding cuts to a plugin that shipped. A span's packets are at frames from
the span's start, as its messages are, so MIDI thru sends the block's MIDI
once, before its spans. Open: no call sends a span's packets on at the block's
frames, which would make thru from inside a span right by itself. A plugin
that never asks keeps its
block whole, so a convolver or an FFT is never cut short; one that sends while
it spans makes its
spans with `Spans::new` from the block's audio and MIDI and keeps the block's
`midi_out`. A sidechain or transport joins `Block` later without changing the
trait. `PluginInfo::midi_output` declares the output to the host. Without it
the list has no room, so a processor that sends loses everything, and a debug
build's block panics for it, which a test host reports as a fault. Parameter
changes still reach the host through the exporter, never this list. The C
interface, the VST3 exporter and the Audio Units exporter carry the list to
their host and MIDI in from it, and the standalone app brings MIDI in from the
computer's inputs (D59, D62, D115, D122).

### D24. Answering MIDI-CI

**Question and C++ Seam.** Who answers MIDI-CI when a plugin must answer for
itself? Not applicable.

**Rust.** `hapto-ci` (D146) replies in-band in every format whose host passes
SysEx to the plugin and sends the replies to the port that the SysEx came
from. A VST3 host handles MIDI-CI for the plugin, so the VST3 exporter
projects the plugin's declarations (D147) onto VST3's interfaces.

- **The standalone app.** For a plugin that names an identity and takes
  MIDI, the engine replies to each device's MIDI-CI, over MIDI 1.0 or UMP, and
  the app sends each reply to the output that pairs with the input that the
  inquiry came on (D115). The app opens that output even when the outputs'
  filter opens none for the plugin's own MIDI, unless the author's filter of
  MIDI-CI's outputs (`App::with_midi_ci_outputs`) refuses it. That filter
  passes every output by default. On WinMM, which lets one app at a time open
  a device, the app then holds each open paired output from other apps, such
  as a DAW.
  - Each block names the port of each packet, which is the slot of the input
    that it came from, and turns the replies on
    (`StandaloneBlock::with_midi_ci`).
  - A message keeps the port of its first packet through the engine's take
    and inbox. Each reply carries its destination's port through the replies'
    queue, and `StandaloneAudio::process_routed` hands it to the app with
    that port.
  - A message to the broadcast MUID goes to every output that pairs with an
    open input and that the filter passes, because MIDI-CI means it for
    several devices. That covers a
    report of a change that the plugin made itself, whether the responder
    sends it at the tick or ahead of a reply, the Profile Enabled and
    Disabled Reports that follow a Set Profile, an Invalidate MUID, and each
    Discovery that the plugin sends from its own MUID, when it starts and
    after it takes a new MUID.
  - Every message that the responder sends to one MUID goes to the port that
    the MUID's last message came in on, or to every port when none has come.
    For a reply that is the port of the message that it replies to. A
    message that isn't a reply, such as a Property Exchange notify (D157),
    goes to its own destination's port too, whether the responder sends it at
    a tick or while it replies to another initiator.
  - A reply to an input that pairs with no open output goes nowhere.
  - An input whose paired output the filter refuses is treated as one with
    no open paired output. Its replies go nowhere, even while the outputs'
    filter opens that output for the plugin's own MIDI, because the outputs'
    filter decides only where that MIDI goes. The line on the terminal for
    the input names the filter as the reason.
  - Before the app closes an output, it stores routes that leave the output
    out, so a device that opens in its slot gets nothing meant for the old
    one.
  - The app's own endpoint (D158) is one more input and output, which pair
    with each other, so MIDI-CI that a DAW sends to the endpoint gets the
    plugin's replies there. The filter of MIDI-CI's outputs isn't called
    with it.
- **The C interface, CLAP and Audio Units.** The engine replies for the
  plugin with UMP in and out, SysEx7 included, beside the block's own MIDI,
  and makes room for the replies even in a plugin that sends no MIDI of its
  own. The C interface's caller says for each block, with `HAPTO_MIDI_CI`,
  whether its host passes the plugin SysEx and sends the replies to the port
  that the MIDI came from. The JUCE adapter sets it as Audio Units alone,
  because it also builds VST3, whose host handles MIDI-CI, and a standalone
  app that pairs no output with its input. Hapto's Audio Units exporter
  replies in a render while its host has set a MIDI output callback, which the
  replies go out through, and a plugin that sends no MIDI of its own names a
  MIDI output for them (D122). Without a callback, MIDI-CI stays in the block,
  as in a block of the C interface without `HAPTO_MIDI_CI`. As Audio Units,
  AUv3 included, the JUCE adapter also creates the instance with
  `HAPTO_HOST_NO_MIDI_REPORT`, and Hapto's exporter turns reports off too, so
  the plugin sends no MIDI Message Report there (D156). A CLAP host that
  offers an extension for MIDI-CI profiles, such as MultitrackStudio's
  preview, reads the declarations through it too, and so does an AUv3 host
  through `AUAudioUnit`'s profile methods.
- **VST3.** The exporter answers nothing in-band, because a host that speaks
  for the plugin would then meet a second responder with another MUID on the
  same port. It projects the declarations onto `IInfo` (D132), note
  expressions (D130) and `IMidiMapping2` (D150), and lists each profile's
  items there only where the profile is on (D154). Only the dev host can turn
  in-band answering on in VST3, for experiments (D148).
- **MUIDs.** Each instance takes a random MUID, and a new one when an Invalidate
  MUID names it. Each new MUID comes from a generator that is seeded with the
  random bits, the product instance id and what the plugin's Discovery
  announces, so two devices that announce differently never take new MUIDs in
  step. An Invalidate MUID for an initiator's MUID ends every
  transaction and subscription with that initiator. The responder acts on an
  Invalidate MUID whatever its source, because MIDI-CI's section 5.9 ends every
  transaction with its target. The MIDI 2.0 Workbench sends one from the
  broadcast MUID when it resets its MUID and when it quits, though MIDI-CI
  defines the broadcast MUID for a destination, not a source. The responder
  ignores every other message from the broadcast MUID. The helper's fixed MUIDs
  64 and 65 are unused constants, because two instances in one host would
  collide on them. An instance drops a message that carries its own MUID as the
  source, which a loopback port echoes back, with two exceptions.
  - It acts on an Invalidate MUID for its own MUID, which JUCE 8.0.12's device
    sends from that MUID when a message comes from it. The responder sends an
    Invalidate MUID only from a new MUID for an old one, so this can't be its
    echo.
  - It reads a Discovery as a collision with an initiator and resolves it as
    MIDI-CI's section 5.9.1 says, unless it is the echo of the plugin's own
    Discovery, which the next item covers. A collision found in the first
    block that carries MIDI-CI is resolved with option A, a reply from a new
    MUID, because the MUID is still unused then. Any later one is resolved with
    option B, an Invalidate MUID, because the Discovery at start used the MUID.
- **A new MUID's Discovery.** After an Invalidate MUID for its own MUID, the
  responder sends a Discovery from the new MUID to every device, on the group
  that the Invalidate MUID came on, because MIDI-CI's section 5.9 asks a
  device to, with "should", so that each initiator that knew the old MUID
  finds the plugin again. It also sends one from its new MUID after it
  resolves a collision by sending an Invalidate MUID of its own, on the
  colliding Discovery's group, because that Invalidate MUID names its old
  MUID. JUCE 8.0.12's device also sends a Discovery then, though on its
  function block's first group, and one for each output with that output's
  own path.
  - It announces what the plugin's Reply to Discovery does, with output path
    0, and the engine sends it wherever a message to the broadcast MUID goes.
    The app sends it to every paired output that the filter passes, and the
    C interface and Audio Units send it in-band, as they send a reply. VST3
    sends none, because its exporter replies to nothing in-band.
  - The Discovery uses the new MUID, so a later collision with it is resolved
    with an Invalidate MUID, MIDI-CI's option B.
  - The responder ignores a Discovery from its own MUID, or from one of the
    last four MUIDs that it sent a Discovery from, each kept once, only when
    it announces
    what the responder's own Discovery did, because that is its echo. A port
    may bring an echo back after a second Invalidate MUID has given the
    plugin a newer MUID.
  - The responder ignores the Replies to Discovery that come back, with no
    NAK and no fault.
- **The Discovery at start.** When the plugin starts, the responder sends a
  Discovery from its MUID to every device, on the plugin's first group,
  because MIDI-CI's section 5.5 says that a device "should send a Discovery
  message after its power on and boot up procedure is complete". The MIDI
  2.0 Workbench's checklist item ci2.1, which it marks as required, asks for
  it. The engine sends it as it sends a new MUID's Discovery, and the
  responder drops its echo and ignores the Replies to Discovery that come
  back.
  - The plugin starts, for MIDI-CI, at the first tick at which the last
    block's host passed MIDI-CI and sends the replies on, because each
    block's host says whether it carries MIDI-CI, so no earlier tick has
    anywhere to send the Discovery. In the app that block is the first,
    which plays after the app has opened the devices that are there at
    launch. In the C interface it is the first block whose caller sets
    `HAPTO_MIDI_CI`, and in Audio Units the first render after the host sets
    a MIDI output callback.
  - Until that tick has made the Discovery, a block whose host passes
    MIDI-CI returns `Status::Continue`, so a host that stops calling a plugin
    that sleeps still sends it.
  - It goes out after the replies to the first block's MIDI-CI. A JUCE
    8.0.12 initiator that learns the plugin's MUID from its Discovery takes a
    Reply to Discovery from that MUID that comes later as a second device's,
    and invalidates the MUID.
  - Each instance sends it once. A later activation, or a host that stops
    passing MIDI-CI and starts again, brings none, because the plugin keeps
    its MUID.
  - The engine sends it with `Responder::announce`, which sends a Discovery
    each time that it is called. The engine calls it once.
- **The report.** A MIDI Message Report goes out as a reply does, to the
  port that asked, in the next block, its channel messages included, and
  ahead of the plugin's own MIDI, except where the C interface's caller
  turns reports off (D156).
- **The block.** The engine takes every MIDI-CI message on the plugin's
  first group out of the block, before learn and the processor read it,
  including one whose first packet holds fewer than three bytes. So a
  processor that sends on the MIDI that it receives, as the MIDI probe's
  does, sends no initiator's message back out, and the plugin can't act as
  an initiator itself.
- **Threads.** The audio thread copies MIDI-CI's SysEx7 to the main thread
  over a fixed queue, and reads no more of a message than the three bytes
  that mark it as MIDI-CI. A message that loses a packet to a full queue is
  dropped whole. The replies leave in the next block, at frame 0, ahead of
  the plugin's own MIDI, in room of their own, and a block returns
  `Status::Continue` until they have, so a host that stops a plugin that
  sleeps still sends them. A reply of Property Exchange whose chunks don't
  fit one block's room waits on the main thread and leaves over the blocks
  after it (D157). An activation keeps the replies and drops the
  changes that waited for the old processor.
- **The budget.** A shell may limit the packets of replies that one block
  sends, and the Audio Units exporter sends at most 96 (D122). The C
  interface and the standalone app set no limit.
  - A reply that doesn't fit what is left of a block's budget waits whole
    for the next block. So no reply that fits the budget spans blocks, and
    the plugin's own MIDI on the first group never lands inside one, which
    would end it at a receiver.
  - A reply longer than the budget starts a block and goes out over several,
    as a SysEx7 message may.
  - The block's MIDI out keeps room for the budget alone.
  - A reply that doesn't fit behind the replies that wait in their queue is
    lost, and the initiator can send its message again.
- **Configuration.** The responder replies on the plugin's first group and
  declares no function block, because a plugin is no UMP endpoint. It takes
  SysEx of up to 4,096 bytes and sends no reply larger, so a reply fits its
  queue.
- **The parser.** It's Hapto's own, because `midi2` 0.11's `ci` module is
  marked work in progress and holds a Discovery query only.

Built so far: the projection onto VST3's interfaces (D154), and in-band replies
through the C interface, in a block whose caller sets `HAPTO_MIDI_CI`, which the
JUCE adapter does as Audio Units, and through the standalone app, which pairs
each input with its output, both with MIDI Message Reports (D156), and through
Hapto's Audio Units exporter, while its host has set a MIDI output callback,
without them. The dev host sets the flag too, for its MIDI-CI tab (D148), and
sends none of the plugin's MIDI-CI to the computer's devices. So the tab reads
every reply, and a device that asks the plugin gets none, though the plugin
acts on what the device sent. Not built yet:

- the dev host's replies to a device, which wait until the dev host routes
  them as the app does. It opens no paired output, so it doesn't call the
  filter of MIDI-CI's outputs
- CLAP, which has no exporter yet

Open: no Audio Units host has been checked to send a plugin's MIDI to the port
that its MIDI came from. Until one is, a reply from the JUCE adapter or from
Hapto's Audio Units exporter may reach the track's MIDI output or nothing at
all. The adapter and the exporter keep MIDI Message Reports off there until
one is (D156), because a report's notes and controllers would otherwise reach
the track, where a host may record them or play them into a MIDI effect or an
instrument after the plugin. The Discovery that the plugin sends when it
starts goes out there too, with no initiator asking, so such a host may
record it or pass it on, once for each instance. It goes out where reports
don't, because it is one SysEx message for each instance, which an instrument
after the plugin ignores. A Discovery that a host recorded and plays back in a
later session comes from a MUID that the plugin doesn't know, so the plugin
replies to it, out through the same output, each time that it plays. In the
session that recorded it, the plugin drops it as its echo. The app's paired
outputs can include a virtual port that a DAW records from, such as
loopMIDI's on WinMM, where the app already sends its reports to every device.
An Audio Units host where a person routes the plugin's MIDI output after the
plugin has started, such as AUM, gets no Discovery, as a device that the app
pairs later doesn't.

Open: no initiator on a hardware port or a DAW's virtual port has read the
app's replies yet. The tests run the app's routing with the MIDI devices' test
hooks in place of devices.

Open: a reply goes to the output that pairs with its inquiry's input when the
reply goes out, a tick later. If that input's device closes meanwhile and
another device opens in its slot, the reply goes to the new device's pair,
whose initiator drops it, because it names another MUID.

Open: a reply at frame 0 can end a SysEx of the plugin's own that spans two
blocks, on an output that gets both. The output's feed then drops the
plugin's SysEx and counts it with the outputs' drops, as a SysEx that a
device couldn't take whole.

Open: on the app's own endpoint (D158), the Reply to Discovery names no
function block, though the endpoint declares one, because the responder is
configured from the plugin before the app makes its endpoint.

Open: on the app's own endpoint (D158), an Inquiry: Endpoint Information
gets a NAK, because the engine never sets the responder's product instance
id. MIDI-CI asks a device to reply with it, and the id must go into the
replies on the endpoint's route alone.

Open: `Responder::invalidate` sends no Discovery, because a device also calls
it when it shuts down, and a responder can't move to other groups. MIDI-CI's
section 3.3.2 says that after a function block moves "the Device shall
generate a new MUID and establish a new MIDI-CI connection". A device can
build a responder for its new groups and call its `announce`, but nothing
joins the two steps. No Hapto plugin moves its group.

Open: a device that the app pairs after the plugin started gets no Discovery,
and nor does an initiator that connects to the app's own endpoint (D158)
later. MIDI-CI's section 5.5 gives power on, a MIDI-CI Start button and a new
MUID as examples of when to send one, and doesn't name a new connection. A
device that appears
sends its own Discovery when it powers on, and an initiator that connects
sends one, so each still finds the plugin. A Discovery to a new pair alone
would need the app to tell the engine of each pair that it opens, and the
outbox to send a message to the broadcast MUID to one port.

Open: a JUCE 8.0.12 initiator whose own Discovery crosses the plugin's
Discovery at start still invalidates the plugin's MUID. It learns the MUID
from the plugin's Discovery, and then takes the plugin's Reply to its own
Discovery as a second device with that MUID. No order of the plugin's
messages avoids that. The plugin then takes a new MUID and announces it, and
the initiator lists it again.

To confirm, each chosen by one owner:

- the standalone app replying to each device, and opening the paired output
  that the outputs' filter would leave closed
- in the app, a filter of the paired outputs, apart from the outputs'
  filter, which lets the author refuse a paired output and passes every one
  by default. A paired output that the filter passes opens as its input
  opens, whatever the outputs' filter says, and on WinMM the app then holds
  it from other apps and sends it the reports of the plugin's own changes.
  An input whose paired output the filter refuses is treated as one with no
  open paired output. The alternatives were opening every pair with no way
  to refuse one, refusing a pair through the outputs' filter, and opening a
  pair only once its input sends MIDI-CI
- a message to the broadcast MUID sent to every output that pairs with an
  open input, whichever port the message it replies to came on, because
  MIDI-CI means it for several devices and requires the broadcast MUID on a
  Profile Enabled Report. The alternatives were the port that the message
  came on, which hides a report from every other initiator, and only the
  outputs whose inputs sent MIDI-CI
- MIDI-CI from an input that pairs with no open output, or whose paired
  output the filter refuses, taken out of the block, its replies dropped,
  rather than passed to the processor as SysEx. The
  responder still acts on a message that changes state, such as a Set Profile
  On, though the initiator reads no reply. MIDI-CI requires each input that
  takes part in MIDI-CI to be paired with an output (its section 2.1)
- a message's port taken from its first packet, and each reply carried with
  its destination through the engine's queues
- each message of the responder's to one MUID sent to the port that the
  MUID's last message came in on, a reply's included, and to every port for
  a MUID not heard from (chosen in the implementation)
- the API: `StandaloneAudio::process_routed` and `Sent` beside an unchanged
  `process`, and `StandaloneBlock`'s public fields `ports` and `midi_ci`
- a line on the terminal that says where each input's replies go, or why
  they go nowhere, once for each change
- the routes stored one atomic at a time, so a block may read some old routes
  and some new ones
- Audio Units answering in-band, as the C interface and CLAP do
- Hapto's Audio Units exporter replying while its host has set a MIDI output
  callback, with no switch to turn the replies off
- Hapto's Audio Units exporter leaving MIDI-CI in the block while its host
  has set no MIDI output callback
- the replies at frame 0, ahead of the plugin's own MIDI, in room of their
  own
- every MIDI-CI message on the first group taken out of the block, before
  learn and the processor read it
- the C interface replying in-band only in a block whose caller sets
  `HAPTO_MIDI_CI`, and the JUCE adapter setting it as Audio Units alone
- the JUCE adapter's Audio Units and AUv3 builds keeping MIDI Message
  Reports off until an Audio Units host is shown to send a plugin's MIDI to
  the port that asked (D156), chosen on 2026-12-14
- the responder on one group with no function block
- a Discovery from the new MUID after an Invalidate MUID for the plugin's own,
  sent wherever a message to the broadcast MUID goes, chosen on 2026-12-17
- a Discovery from the plugin's MUID when it starts
- the replies kept and the changes dropped at an activation
- a shell's budget of reply packets for each block, under which a reply that
  doesn't fit what is left waits whole for the next block and one longer than
  the budget goes out over several, chosen in the implementation
- a block's MIDI out keeping room for its budget of replies alone, chosen in
  the implementation

To confirm, the choices made beyond the owner's:

- the filter's name, `App::with_midi_ci_outputs`, beside `with_midi_inputs`
  and `with_midi_outputs`, and its taking the output alone, as the other
  filters take one device. The alternatives were names such as
  `with_midi_pairs` and `with_paired_outputs`, and a filter that takes the
  input and its output
- an output that the filter refuses getting none of MIDI-CI's replies and
  none of the messages to the broadcast MUID, even while the outputs' filter
  opens it for the plugin's own MIDI, so each filter decides where one kind
  of MIDI goes, and an author can keep MIDI-CI off an output that gets the
  plugin's notes. The alternative was sending replies to every open output
  that pairs with an open input, so that the filter would decide only which
  outputs open for the replies

To confirm, chosen in the implementation:

- the Discovery after an Invalidate MUID sent on the group that the
  Invalidate MUID came on. The alternative was the first group, where
  `Responder::invalidate` and JUCE 8.0.12's device send theirs.
- output path 0 in every Discovery that the plugin sends, at start, after an
  Invalidate MUID and after option B, the same bytes on every port, though
  MIDI-CI's section 5.5.4 says that "Initiators that have multiple MIDI Out
  connections should use a unique Output Path Id for each connection". The
  alternative was a path for each output, as JUCE numbers its outputs, which
  needs the engine to write the message again for each port. So a device
  that the app reaches through two outputs replies twice with one MUID, and
  the check of MIDI-CI's section 5.9.2 can't be made without a path for each
  port.
- the Discovery counting as a use of the new MUID, so a collision with it
  afterwards is resolved with an Invalidate MUID rather than a reply from
  another MUID
- a Discovery that announces what the responder's own did, from one of the
  last four MUIDs that it sent a Discovery from, dropped as its echo, rather
  than read as a collision. Another device that took one of those MUIDs and
  announced the same identity, categories and largest SysEx would get no
  reply. So two units of one model that took one MUID never notice it,
  because each announces itself at start and takes the other's Discovery for
  its echo. A product instance id, where one is configured, could tell them
  apart, as MIDI-CI's Appendix A.1.1 suggests.
- the last four MUIDs that the responder sent a Discovery from kept once
  each, so that calling `Responder::announce` again and again pushes out no
  older MUID whose echo may still come, chosen in the audit
- the Replies to Discovery that come back ignored, without keeping the
  largest SysEx that each announces, as the responder keeps an initiator's
  from its Discovery. MIDI-CI's section 5.9.2 says that an initiator that
  gets several replies with one MUID "shall send an Invalidate MUID
  message". The responder is the initiator of every Discovery that it sends,
  at each start too, but it keeps nothing from the replies, so it doesn't
  check them.
- an Invalidate MUID acted on whatever its source, the broadcast MUID
  included. The alternative was ignoring it, as the responder ignores every
  other message from the broadcast MUID, which keeps the subscriptions of an
  initiator that has quit.
- an Invalidate MUID for the plugin's MUID from that same MUID acted on,
  because MIDI-CI's section 5.9 says that a device that receives one for its
  own MUID "shall terminate any active Transactions and generate a new MUID",
  chosen in the audit. The alternative was dropping it as the echo of the
  plugin's own message, which it can't be.
- the seed of the MUIDs that the responder takes later mixed with what its
  Discovery announces, so two devices that announce differently but took the
  same random bits don't send Discoveries that collide without end, chosen in
  the audit
- the plugin's start, for MIDI-CI, at the first tick at which the last
  block's host passed MIDI-CI and sends the replies on. The alternatives were
  the instance's creation and its first activation, which come before any
  block has said whether its host passes MIDI-CI. A Discovery queued then
  could wait for good, and a block returns `Status::Continue` while a reply
  waits, so a plugin under a host that never passes MIDI-CI would never
  sleep. The other alternative was every activation, which a host makes
  whenever it changes the sample rate, though the plugin keeps its MUID.
- the Discovery at start sent once for each instance, so an Audio Units host
  that sets a new MIDI output callback, or a C interface's caller that sets
  `HAPTO_MIDI_CI` again, gets none. The alternative was one each time that a
  host starts passing MIDI-CI again, which a caller that sets the flag on
  some blocks alone would repeat.
- a block whose host passes MIDI-CI returning `Status::Continue` until the
  tick has made the Discovery at start, chosen in the audit. The alternative
  was a note in the docs that the first such block may sleep, so a host that
  stops calling a plugin that sleeps would hold the Discovery back until its
  next MIDI.
- the Discovery at start on the plugin's first group, where
  `Responder::invalidate` sends its Invalidate MUID. The alternative was the
  group of the first MIDI-CI that a block brought.
- the Discovery at start after the replies to the first block's MIDI-CI, so
  a JUCE 8.0.12 initiator whose Discovery the first block brought doesn't
  invalidate the plugin's MUID, and a collision found in that block is
  resolved with option A, chosen in the audit. The alternative was ahead of
  the replies, so that the Discovery would be the first message that the
  plugin sends.
- a Discovery after the responder resolves a collision with an Invalidate
  MUID of its own, from the new MUID, on the colliding Discovery's group.
  MIDI-CI's option B says only that any device "may" start a new Discovery,
  but its section 5.9 asks a device whose MUID was invalidated to send one.
- `Responder::announce`, public, which sends a Discovery each time that it is
  called, while the engine calls it once. A device can call it again when a
  person presses a MIDI-CI Start button. The alternative was a responder that
  sends one at its first
  tick, which every user of the crate would then send, the conformance
  suite's `Loopback` included.

**Alternatives.** Projection alone would leave the standalone app, the C
interface and CLAP without MIDI-CI, because no host answers for the plugin
there. In-band answering in VST3 too, behind a switch that is off by default,
would leave each plugin's author to guess whether a host handles MIDI-CI for the
plugin, which no host says. A switch for the Audio Units exporter's in-band
replies, off by default, would leave each author to guess whether an Audio Units
host sends the replies to the port that their MIDI came from, which no host has
been checked to do. A budget that cuts the replies wherever it falls would be
simpler, but a reply that it cuts spans blocks, so the plugin's own MIDI on the
first group could land inside it. The app could route each reply by its
destination MUID, which it would read from each inquiry's source, with no change
to the engine. That sends a reply to the wrong port when one initiator sends
inquiries on two ports, as a test tool that sends to several outputs does, so
the engine carries each message's port instead, as CLAP's several note ports
will need too. A port in `hapto_ump::Origin` would have taken the place of the
MIDI 1.0 or 2.0 origin that a reader needs.

[History](decision-history.md#d24-answering-midi-ci)

### D25. The SysEx manufacturer ID

**Question and C++ Seam.** Who owns the SysEx manufacturer ID that a MIDI-CI
identity needs? (D24) Not applicable.

**Rust.** Each plugin owns its own. A plugin names its manufacturer ID, family
and model under the `midi-ci` key of its `[package.metadata.hapto]` table, and
`midi_ci!` writes them into the plugin's `Plugin::MIDI_CI`, with the software
revision from the crate's version. A pre-release puts the number at its end,
such as 3 for `1.0.0-beta.3`, in the revision's fourth byte, so each numbered
pre-release reports a revision of its own. A plugin without the key takes no
part in MIDI-CI, so the engine replies to MIDI-CI only for a plugin whose
author named an identity. The identity is a constant of its own, not a field
of the `PluginInfo` that `manifest_info!` writes, because a new field would
break every plugin and test that writes that struct out in full. Hapto takes
no identity, because a MIDI-CI peer reads the identity as the product's. A
one-byte ID is `0x01` to `0x7D` and goes on the wire as the ID and two zero
bytes, and a three-byte ID starts with `0x00`.

MIDI-CI's Appendix D gives a maker without an ID two special ones. `0x7D` is
for non-commercial use, such as research, and must not be on a product
released to the public. `0x7C` may be on a released product that earns
nothing, directly or indirectly, and only for Discovery and what it enables:
the standard profiles, the standard Property Exchange resources, Process
Inquiry and UMP Endpoint Discovery. It is never for a profile or a SysEx of
the maker's own, nor for SysEx 8 or a Mixed Data Set. So a plugin that earns
anything, directly or indirectly, or that uses a profile, a resource or a
SysEx of its own, needs its maker's ID.

Open: how `cargo hapto` warns about a release build that still reports
`0x7D`.

To confirm:

- each plugin owning its identity, with none for Hapto
- the `midi-ci` key of `[package.metadata.hapto]`, with the revision taken
  from the crate's version
- a plugin without the key taking no part in MIDI-CI
- the identity as `Plugin::MIDI_CI`, a constant apart from `PluginInfo`
- a pre-release's number in the revision's fourth byte

**Alternatives.** Hapto could report one identity for every plugin, but a peer
would then take every Hapto plugin for the same product. A plugin behind a
DAW's MIDI-CI helper needs no ID of its own, as the MIDI Association describes
the helpers, so the key can't be required of every plugin.

### D26. Loading the page from a dev server

**Question and C++ Seam.** How does a debug build load the page from a dev
server? (B5) Dev builds read the built page from disk
(`SEAM_WEB_EMBED_PAGES=OFF`, `cmake/seam_web_page.cmake:57-66`), so a page
rebuild needed no C++ recompile but a manual reload; the plugin had no hot
reload (README, "Dev loop").

**Rust.** `HAPTO_PAGE_DEV_URL`, read in debug builds only and compiled out of
release builds: set, `hapto-webview` loads that URL, so Vite's hot reload works
in the plugin window; unset, it serves the bundled page.

### D27. What runs the generator

**Question and C++ Seam.** What runs the generator? (B3) One shared regeneration
tool for every example, run by a CMake target, an advisory pre-commit staleness
check that never fails a commit, and before every embedded build
(`examples/CMakeLists.txt:66-74`, `.githooks/pre-commit:11-12`,
`cmake/seam_web_example.cmake:156-165`).

**Rust.** An xtask: `cargo xtask gen` writes the files that the repository
generates from its own code, and each output keeps its drift test for CI. A
plugin's page map is the plugin's own, and xtask doesn't write the example
gain's. `cargo hapto`, the plugin author's command (D109), has the plugin's
standalone app write it, and `cargo hapto check` checks it in CI, so the gain's
map has the same writer as any other plugin's.

### D28. Threads that may make a program write

**Question and C++ Seam.** Which threads may make a program write? (P6, P11) Any
but audio; only a UI-thread write told the host (D1).

**Rust.** An edit through `UiParams` runs on the UI thread only and joins the
parameter's gesture count (P11), so an edit during a user's drag shares the
drag's bracket. The processor's own `AudioParams::edit` runs on the audio
thread, joins no count, and reaches the host through the relay at the next tick
(D144). A sync through `ProgramParams` runs on any thread but audio, and the
processor's `AudioParams::sync` on the audio thread. Its request that the host
re-read values is a flag each exporter reads on its own main thread, not a
queued event, since CLAP allows its rescan only there.

### D29. Gestures on plain values

**Question and C++ Seam.** Do plain values have gestures? (U3, U4, U5, U16, L7)
Yes: a plain value opened gestures as a parameter does, and the recorder tracked
them (`tests/state/undo_recorder_test.cpp:127`).

**Rust.** Yes. A plain value has its own gesture count and token, with no host
to tell, and its record carries the value at the open (D2), so one drag on any
control is one undo step.

### D30. An NRPN data entry with only its high byte

**Question and C++ Seam.** An NRPN data entry sent with only its high byte. (L2)
`msb << 7`, as MIDI 1.0 specifies (a new high byte sets the low byte to 0), so a
sender that never sends the low byte tops out at 0.99225.

**Rust.** A binding whose capture saw a low byte reads the 14-bit value when
the low byte comes: with its high byte when the two share a frame, and as a
refinement of it at a later frame (D114). It skips a high byte sent alone,
which the upgrade sends at once with its low byte at 0, so a pair that a block
cuts never dips to `msb << 7` between its halves; a sender that sends high
bytes alone never moves it. A low byte sent before its number's high byte
waits until the next address byte, and that high byte then dispatches with it
(D70). Once a number has had a pair, the upgrade keeps its high byte until a
data entry other than the number's own comes on that channel, so a sender that
sends each move's low byte before its high byte moves the binding one high byte
behind: each low byte refines the high byte before it, and the high byte that
follows comes alone. A binding whose capture saw no low byte scales the high
byte as 7-bit instead, so such a sender reaches 1.0. The binding records which,
and the `midiLearn` section saves it from schema 1.

[History](decision-history.md#d30-an-nrpn-data-entry-with-only-its-high-byte)

### D31. What identifies a parameter to hosts

**Question and C++ Seam.** What identifies a parameter to VST3, CLAP and AU
hosts: its declaration index or a hash of its key? (P10, H5) A hash of the key.
JUCE 9.0.0 derives VST3 and AU parameter ids from the parameter id's hash unless
`JUCE_FORCE_USE_LEGACY_PARAM_IDS` is set, and seam-cpp does not set it
(`juce_audio_plugin_client_VST3.cpp:518-527`,
`juce_audio_plugin_client_AU_1.mm:2443-2446`). So P10's "permanent automation
index" held only for formats keyed by index.

**Rust.** A hash of the key, so a later version of a plugin can insert, reorder,
regroup or remove parameters without orphaning automation in VST3, CLAP or AU.
The hash function is fixed forever and pinned by a test of known keys and ids;
VST3 ids stay within 31 bits. The builder refuses, in every build, a key whose
hash collides with another's or falls in the range reserved for the VST3
exporter's own proxy parameters (D22). The declaration index stays the order
hosts list parameters in, and nothing else.

The key was already permanent, since saved state stores values by key. AAX keys
by the key itself. No per-parameter id override for now; one can be added for a
plugin that must match a product already shipped with other ids. The hash and
its refusals live in `hapto-params` (D56); each exporter hands the id to its
host.

### D32. When the host hears a gesture begin

**Question and C++ Seam.** When does the host hear that a user's gesture began?
(P6, P11) When it opened: the outermost open forwarded `beginChangeGesture`
(`seam_HostParameter.h:81-87`).

**Rust.** When it opens, so a touch held still reaches the host and Touch and
Latch modes hold the value while P12 holds surfaces. P6's "empty gesture" is a
click that changes nothing, which P5's check before opening rules out. A program
edit and a replay open only on a changing write, so they tell the host then.

### D33. Undo during a user gesture

**Question and C++ Seam.** Undo or redo requested while a user gesture is open?
(U8, U11, U12) Not checked against C++.

**Rust.** Refused with `HistoryError::GestureOpen` until the gesture closes, so
a replay is always one complete host gesture (U11) and the next step starts from
what the replay left (U8). A gesture on any plain value of the plugin refuses
one, whether or not undo tracks the value, as a gesture on any parameter does.
So one count answers for every value, and a gesture token that never drops
refuses every later undo.

To confirm, chosen by one owner: that a gesture on a plain value that undo
doesn't track refuses a replay too.

[History](decision-history.md#d33-undo-during-a-user-gesture)

### D34. A sync while a gesture is open

**Question and C++ Seam.** Does a sync reach surfaces while a gesture is open?
(P6, P12) Not applicable: C++ had no sync intent.

**Rust.** No: it waits with the host-shaped writes and shows at the first poll
after the close. A sync comes from a thread other than the UI's, so it cannot
move what the gesture shows, and showing it mid-drag would yank the drag, which
P12 exists to prevent. After the close it stands unless the drag moved again
(D11).

[History](decision-history.md#d34-a-sync-while-a-gesture-is-open)

### D35. A reserved NRPN block

**Question and C++ Seam.** How does a reserved NRPN block dispatch? (L2, L9)
"Any channel" expanded into 16 dispatch keys, and only the reserved channel's
was dropped (`seam_MidiDispatchTable.h:208-209`).

**Rust.** A mapping whose group and channel could hear a reserved number is
refused, so an any-channel mapping of a number reserved on one channel cannot
exist. Reservations name a product's own protocol numbers, where such a mapping
is a mistake. A saved entry that a later reservation blocks drops at restore
like any bad entry (L9).

[History](decision-history.md#d35-a-reserved-nrpn-block)

### D36. The order one undo tick records

**Question and C++ Seam.** In what order does one undo tick record the changes
it sees? (U5, U14) Synchronous listeners recorded each UI-thread write as it
happened.

**Rust.** In the order they happened. Every parameter gesture record, plain
value commit and list verb takes a number from one sequence on the
`RestoreClock`, under its own lock, and the tick records by it: a gesture at its
close, a plain value's coalesced writes at the newest, a list verb when made.

One undo between two dependent changes, such as an index into a list and the
list, lands on a state that existed, when each value changes on one side of the
other change only: a value written on both sides of it takes the place of its
newest write.

D42 keeps the order across ticks.

[History](decision-history.md#d36-the-order-one-undo-tick-records)

### D37. Whether the history keeps enrolled values alive

**Question and C++ Seam.** Does the history keep enrolled values and lists
alive? (U13) A list forgot itself when destroyed (`seam_UndoList.h:80-90`); a
parameter or scalar had to outlive the recorder or be forgotten
(`seam_UndoRecorder.h:1213`, `:1236`, `:1311`).

**Rust.** No. A tracker holds its value or list by a `Weak` handle, so dropping
the last handle frees it and its queued commits at once, and the history forgets
the enrollment at its next tick. Its steps stay listed and replay as nothing;
elements they hold drop with them.

[History](decision-history.md#d37-whether-the-history-keeps-enrolled-values-alive)

### D38. The origin of a newest write

**Question and C++ Seam.** Do parameters and lists carry the origin of their
newest write? (U10) Not applicable: C++ stopped a write derived from a replay
only while the replay ran synchronously, and never in the deferred case (U10).

**Rust.** Yes, beside the change counter. `ParamSet::read`, `Value::read` and
`List::read` return the count, the value and its origin together, from one load
or one lock, so a deriver never pairs one write's value with another's origin. A
parameter keeps it in one atomic word with its value, so two writers racing on
two threads never leave one's value beside the other's origin. A value derived
from either, recomputed on a later poll, passes the origin on, and a list's
verbs take one through `List::derived`.

A value derived from a parameter takes the value and the origin from one
`ParamSet::read`, which reads both from the one word, so they name the same
write even while another writer races it. A derived change records nothing
(D43). A list verb that records nothing makes the list's earlier steps replay as
nothing, since they index into contents it changed. Before any write the origin
is `Restore`.

[History](decision-history.md#d38-the-origin-of-a-newest-write)

### D39. A load between a replay's check and its write

**Question and C++ Seam.** What stops a load on another thread landing between a
replay's check of the restore clock and its write? (U16, H3) Not checked against
C++.

**Rust.** A lock in the `RestoreClock`. A `Load` takes it for each parameter
write and moves the clock's stored count under it, and each replay step that
writes parameters holds it across its check of the stored count and its write.
So either the replay's write lands before the load's, or the replay sees the
load's write and stops, and the walk clears the history. That holds for a step
recorded after the load began, too. Without it, an undo could store one
pre-load value over a loaded one, and nothing re-applies parameters after a
load (S13). A drag still open when the load lands, a lone write included, is
outside this: its step keeps its pre-drag before, and undoing it writes that
value (U16, D11).

Only parameter steps hold it: a load writes only parameters, and a parameter
write takes no other lock, so it is a leaf lock.

[History](decision-history.md#d39-a-load-between-a-replays-check-and-its-write)

### D40. One undo history per UiParams

**Question and C++ Seam.** How many undo histories may one `UiParams` have? (U1)
Not checked against C++.

**Rust.** One. `UiParams::take_gesture_records` hands out the one drain of
gesture records, `None` while it lives, and `History::new` takes it, so a second
history over the same handle is refused with `HistoryError::HistoryExists`,
which says why. Two would take each other's records, and each could enroll the
same parameter. Records queue only while the drain lives, so none pile up with
no history.

[History](decision-history.md#d40-one-undo-history-per-uiparams)

### D41. A list step replaying against a waiting verb

**Question and C++ Seam.** A list step replays while a verb from another thread
waits for the tick: what then? (U17) Not checked against C++.

**Rust.** The step drops the waiting verb, which then records nothing, and moves
the list's generation, so every step recorded before replays as nothing, as
after a reset. Neither the step's index nor the verb's accounts for the other.

**Alternatives.** The alternatives were a per-step skipped state, or enrolled
lists written only on the UI thread.

[History](decision-history.md#d41-a-list-step-replaying-against-a-waiting-verb)

### D42. Order across ticks

**Question and C++ Seam.** Does a change another thread makes while a tick runs
keep its order? (D36, U14) Not applicable.

**Rust.** Yes. The tick takes a number from the sequence as it starts and
records only changes numbered before it; later ones wait for the next tick, in
order. Each queue is in number order, so the tick takes a prefix of it. A tick
that finds the sequence where the last one left it looks at nothing, because
every change that undo records takes a number. The drop of the last handle to a
value or a list takes one too, so that the next tick looks and forgets it (D37).

**Alternatives.** The alternative was to say D36 holds only for writes on the UI
thread.

[History](decision-history.md#d42-order-across-ticks)

### D43. A derived change records nothing

**Question and C++ Seam.** Does a change derived from a recorded change record a
step of its own? (U10, D38) Not checked against C++.

**Rust.** No. `Value::set_from` and `List::derived` never record, whatever
origin they pass on: the source's step covers the change, and undoing the source
derives it again, so one user action stays one step. A change that must undo
with its source as one step, a selection clamped after a remove say, is an
ordinary write made in the same handler as its source, inside the source's
transaction; a derivation on a later poll cannot join it.

[History](decision-history.md#d43-a-derived-change-records-nothing)

### D44. A participant that changes while its owner holds it

**Question and C++ Seam.** A participant tells the session it changed from its
own method, while its owner holds it mutably: what then? (S4) The registry
re-captured at once, on the message thread (`ZoomPanel::setZoom` calls
`markDirty`, `session_registry_test.cpp:830-835`).

**Rust.** `Registration::changed` cannot borrow the participant then, so it
marks the registration held up and the next `SessionUi::tick` captures it; a
save shows the change one tick later. A tick captures every participant held up
before it runs an apply pass, and so does a tick made from inside one of their
captures, so a pass that ends a held-up registration keeps its change under its
key.

**Alternatives.** The alternative was to return whether it captured and require
callers to call it after the borrow ends.

[History](decision-history.md#d44-a-participant-that-changes-while-its-owner-holds-it)

### D45. Registrations when a SessionUi drops

**Question and C++ Seam.** What happens to registrations when the `SessionUi`
they were made through drops? (S2) Not applicable: C++ registered with the
registry itself.

**Rust.** They end, as if each `Registration` had dropped: their sections stay
in every save, their keys are free for a later handle, and `connected` turns
false.

**Alternatives.** The alternative was to require the handle to outlive every
registration.

[History](decision-history.md#d45-registrations-when-a-sessionui-drops)

### D46. A derived write and a plain value's open gesture

**Question and C++ Seam.** What does a derived write do to a plain value's open
gesture? (D43, U15, U16) Not checked against C++.

**Rust.** By its origin. A restore or a replay rebases the gesture, which
records from the value it wrote (U16). A write derived from a user's or the
plugin's own change joins the gesture as its newest after-value, so a linked
value echoing the user's drag back keeps the drag. A write derived from a host
or learned change leaves the gesture's before and after alone (U15), and if it
comes last, the next step starts from the value that it wrote.

[History](decision-history.md#d46-a-derived-write-and-a-plain-values-open-gesture)

### D47. When a lone NRPN high byte settles as coarse

**Question and C++ Seam.** When does a lone NRPN high byte settle as coarse?
(L3, D30) Not applicable: C++ learned `msb << 7` at once.

**Rust.** When a learn poll finds the same unsettled capture an earlier poll
found, and a whole audio block after the one that staged it has ended: the low
byte had a UI tick and a block to arrive and did not, and no newer message came.
The audio thread counts its blocks as they begin and end, so a poll can tell
whether a block ran since an earlier one; while the host runs no blocks, the
capture waits. A second high byte with no low byte between still settles it at
once on the audio thread.

[History](decision-history.md#d47-when-a-lone-nrpn-high-byte-settles-as-coarse)

### D48. A plain Value as a learn Target

**Question and C++ Seam.** How does a plain `Value` serve as a learn `Target`?
(L7, D29, D33) Not applicable: C++ had no "the user owns it" rule (L7).

**Rust.** As a parameter does. A target over a plain `Value` writes each learned
value with `Value::set_from` and `Origin::Learn`, and opens no gesture in
`begin`. Undo records no learned write, and the next step starts from the value
that it wrote, as after a host's write. So a learned value is never an undo
step, and a gesture open on the value is always the user's: the target's
`Target::held` is `Value::gesture_open`, and learn holds its values back while
the user drags. A user's gesture open while learn writes keeps its own before
and after, and an undo refused under D33 waits only for the user. Hapto has no
ready-made target for a plain value, since no plugin learns into one yet.

**Alternatives.** Learn's burst was a gesture on the value, as `Target`'s
example once suggested. `Value` reports only whether some gesture is open, so
`held` could not leave learn's burst out: counting every gesture split one
sweep into many bursts, leaving learn's out let MIDI write through the user's
drag, and a grab inside an open burst merged the sweep into the user's undo
step. D33 also refused while a steady MIDI stream kept the burst open. Tagging
each gesture as the user's or learn's, with its own before and after, would
have fixed all three, and a gesture count would have fixed `held` alone.
Opening no gesture removes the need for either.

[History](decision-history.md#d48-a-plain-value-as-a-learn-target)

### D49. A participant writing a parameter during apply

**Question and C++ Seam.** May a session participant write a parameter through
the UI handle while it applies? (U16, P6) Not checked against C++.

**Rust.** No: it writes through `ProgramParams::sync`, which records nothing and
tells the host no gesture. A user or edit write through `UiParams` while the
applying mark is up fails a debug assertion.

**Alternatives.** The alternative was to make such writes act as a sync under
the mark.

[History](decision-history.md#d49-a-participant-writing-a-parameter-during-apply)

### D50. Learn's audio side per activation

**Question and C++ Seam.** How does each activation get learn's audio side?
(L5) Not applicable: C++ ran learn inside the processor.

**Rust.** `Learn::replace_audio()` makes a fresh one that reads the current
mappings; the one handed out before keeps its last table and sees no later edit.
A VST3 host reactivates at every sample-rate or block-size change, and
`Learn::new` made the only one. Under an exporter the engine takes it at each
activation, through the parts' `Driver` (D91). A plugin that builds learn by
hand calls `replace_audio` itself.

**Alternatives.** The alternative was a `Plugin::deactivate` that hands the old
processor back.

[History](decision-history.md#d50-learns-audio-side-per-activation)

### D51. Whether a plugin must be Send

**Question and C++ Seam.** Must a plugin be `Send`? (U5, S6, L7, H1) Not
applicable: the C++ Seam had no plugin trait.

**Rust.** No. The exporter calls the plugin and drops it on its main thread
only, so a plugin owns its `Parts`, its undo `History` and its watches, none of
which is `Send` (D91). It creates it there too.

Only a plugin that is `Send` leaves the main thread, through the C interface,
which binds it to no thread (D62). For the instance's whole life, the interface
lends the plugin to one main-thread call at a time, on whichever thread the call
arrives. A call that meets another waits its turn, up to a bound, and a tick
that meets one skips. The plugin drops on the thread that destroys it.

Hapto builds the plugin's `Arc<SavedState>`, which is `Send + Sync`, with its
parts, and the exporter keeps it (D91). The host's save and load calls, on
whatever thread they arrive, go through it and never touch the plugin, and the
set the host is shown is the one it saves (`SavedState::set`, D52). A plugin
that is `Send` keeps its parameters and drops its parts, and the C interface
refuses one whose dropped parts have work for a tick (D91). Both exporters
assert this to their hosts with
`unsafe` in the boundary module they share (`MainThread`).

**Alternatives.** The alternatives were a `Send` plugin beside a separate
main-thread type that holds those handles, or a wrapper that checks the thread
at run time.

[History](decision-history.md#d51-whether-a-plugin-must-be-send)

### D52. Who makes the RestoreClock

**Question and C++ Seam.** Who makes the `RestoreClock`? (D19, D20, D39) Not
applicable.

**Rust.** The `ParamSet`: `ParamSetBuilder::build` makes one, and nothing else
can. `ParamSet::take_ui`, `ProgramParams::load`, `Value::new`, `List::new` and
`Session::new` take it from the set, undo's `History::new` from the `UiParams`,
and `SavedState::new` and `Learn::attach` panic when the session was made from
another set, so every history, value, list, session and load of one plugin
shares one clock by construction. Hapto builds a plugin's set, session and
saved state together (D91). Two sessions on one set are not caught: the saved
block saves only the one it was given.

**Alternatives.** The alternatives were a check the plugin calls, or a builder
in `hapto-host` that wires the pieces.

[History](decision-history.md#d52-who-makes-the-restoreclock)

### D53. What ticks a plugin with no editor open

**Question and C++ Seam.** What ticks a plugin with no editor open? (U5, S6, L7,
D47) Learn ran its own 60 Hz JUCE timer on the message thread, editor open or
not, while armed, writing targets or holding retired tables
(`seam_MidiLearnEngine.h:125`, `:916-922`). The reconcile pump lived with the
editor and ran only while one was open, at 30 Hz idle and 90 Hz in a burst
(`seam_ReconcilePump.h:20-35`).

**Rust.** One main-thread timer per instance, at 60 Hz for the instance's life,
editor open or not, ticks the plugin's parts and then calls `Plugin::idle`
(D91); the editor never ticks. VST3 gives a
component no idle call without an editor, so its exporter runs its own, from
`initialize` to release, on the thread `initialize` binds (D59): a message-only
window's timer on Windows, about 64 Hz, and a Core Foundation run loop timer in
the run loop's common modes on macOS, at 60 Hz, so a host's modal loop still
ticks it.

Linux has no standard event loop for a plugin to tick from, as Windows and macOS
have, so a VST3 host there provides one, `IRunLoop`, and the exporter registers
its timer on it, every 16 ms. The SDK says that a host passes the run loop in
two places, the editor's frame and the context it gives
`IPlugFactory3::setHostContext`, so a plugin has one even with no editor open.
The factory keeps the context's run loop, and each instance it makes after
ticks from it for the instance's life. An instance that the factory has no run
loop for, because the host set no context or set it later, takes the one that
the context of its `initialize` offers. When neither context has one, the
instance writes a line saying that the plugin ticks only while its editor is
open. It then ticks from the run loop of the first editor's frame that offers
one, and when that frame goes, the timer moves to the next frame's. A host
that provides none of these never ticks the instance. JUCE's VST3 wrapper also
takes the run loop from the context and from the frame, but it runs a message
thread of its own when it has neither.

The JUCE adapter ticks from a `juce::Timer` on JUCE's message thread; CLAP's
exporter is to use the host's timer-support extension. 60 Hz keeps learn's burst
of 15 idle ticks at 250 ms, as in C++, and D47's wait for a low byte at one
tick, about 17 ms, or a whole block when blocks run longer than a tick. Still to
settle: a CLAP host may lack timer support.

A release on another thread invalidates the macOS timer from that thread, which
rests on Core Foundation's source, where invalidation takes the run loop's lock.

Without a tick, a host load's mappings never reach the audio thread and undo's
commits pile up.

**Alternatives.** The alternatives were 30 Hz, or the editor's frame loop while
it is open and a timer only while it is closed. On Linux, an instance whose host
provides no run loop could refuse to load, but that would turn away a host in
which the plugin's audio and parameters still work. It could also tick from a
thread of the exporter's own, but main-thread state is reached only on the
thread `initialize` binds (D59), so every tick from that thread would be
refused.

[History](decision-history.md#d53-what-ticks-a-plugin-with-no-editor-open)

### D54. Detaching a learn target

**Question and C++ Seam.** What does detaching a learn target do to its mapping?
(L8, L9) Erased it (`seam_MidiLearnEngine.h:289`).

**Rust.** Holds it. `Learn::detach` ends an arm on the target, closes its open
burst once and drops the target, and its mapping becomes a held entry under its
key, as a restore holds one for a target not registered yet (L9): saved back
unchanged, and applied when that key registers again, under the checks a restore
makes: a table full by then drops it, as it drops a restored entry. `unmap` is
what removes a mapping, so a target dropped for good is unmapped first.

An editor that registers its own targets when it opens and detaches them when it
closes would otherwise lose their mappings at the next save.

**Alternatives.** The alternatives were to erase, as C++ did, or a second verb
that erases.

[History](decision-history.md#d54-detaching-a-learn-target)

### D55. A participant whose apply panics

**Question and C++ Seam.** What happens to a participant whose apply panics?
(S7, D14) A throwing apply hit a debug assertion and kept the raw section
(`seam_SessionRegistry.h:449-459`); the participant stayed registered, and the
pass marked nothing that would stop a later capture.

**Rust.** Catch and hold. The session contains the panic as it does a failed
apply: the pass continues, nothing reaches the host, and the raw section stays
the saved one. The participant stays registered, but its captures are ignored,
`Registration::changed` included, until a later apply succeeds, at the next
restore or one without its section (D6), so a state the panic left half-built is
never saved. A failed apply, which leaves the participant as it was (D14), does
not hold it.

Needs `panic = "unwind"`; with `abort` a panic ends the process.

**Alternatives.** The alternatives were to keep capturing after a panic, which
can save a half-built state over the raw section, or to end the registration,
which drops the participant from saves and restores until it registers again.

[History](decision-history.md#d55-a-participant-whose-apply-panics)

### D56. The hash that names a parameter

**Question and C++ Seam.** Which hash names a parameter to hosts, and which ids
does D22 reserve? (D31, P10) JUCE 9.0.0 hashed the parameter id (D31).

**Rust.** Rust does not match it (D5). 32-bit FNV-1a over the key's UTF-8 bytes
with the top bit cleared, so an id fits VST3's 31 bits and is the same number in
VST3 and CLAP; through the JUCE adapter, AU and AAX derive theirs from the key
as JUCE does. The builder refuses a key whose id another key already has, or
that falls in `0x7FFF_0000` to `0x7FFF_FFFF`, the 65,536 ids D22's proxies take:
16 grids of 2,080 and the MIDI 2.0 pool, with room. A test pins the ids of known
keys.

**Alternatives.** The alternatives were another fixed hash, or a 64-bit hash
folded to 31 bits, which collides no less often at 31 bits.

[History](decision-history.md#d56-the-hash-that-names-a-parameter)

### D57. The lattice of a stepped range

**Question and C++ Seam.** From what does a stepped range lay out its lattice?
(P2, P4) In `float`: `start + interval * floor((v - start) / interval + 0.5)`
(`juce_NormalisableRange.h:194`), which puts 0 off zero in about 29% of decimal
ranges.

**Rust.** From the decimals the range was written with, in whole numbers of its
finest place. The start and the interval are each read as the shortest decimal,
up to nine places, that reads back as the same `f32`, and scaled to whole
numbers of the finer one's last place; point k is `(s + k * t) / 10^p`, then
rounded to `f32`. So every point of a decimal range, 0 dB included, lands on the
nearest `f32` to its decimal, which a property test checks.

A range whose start or step needs more than nine places, or whose ends are too
large to count exactly in `f64`, steps by its `f32`s. The step count a host is
told reads the same lattice. `Range::new` lays the lattice out once, when the
range is made, so a write snaps with no decimal work on the audio thread.

The JUCE build in the comparison snaps its ranges the same way, through
`NormalisableRange`'s snap function.

**Alternatives.** The alternative was JUCE's float formula, which a plain JUCE
build matches with no custom code.

[History](decision-history.md#d57-the-lattice-of-a-stepped-range)

### D58. What the plugin trait tells every host

**Question and C++ Seam.** What does the plugin trait tell every host, beyond
its parameters and state? (H5) Not applicable: JUCE's `AudioProcessor` answered
each format.

**Rust.** `PluginInfo` gains the vendor's web and contact addresses and a
one-line description (any may be empty), `Feature`s finer than the category
(each exporter names them in its format's words: VST3's `Fx\|EQ`), and the main
bus widths the plugin runs at, the first by default, which the processor's
layout gives unless it is `AnyLayout` (D112).

`Plugin` gains `latency` and `tail`, read on the main thread (the exporter reads
both at creation and at each activation and tick, and the tail at each
deactivation too, answers the host from that on any thread, and tells the host
when the latency moves, an activation's included), and `deactivate`, which takes
the processor back on the main thread so what it holds is never freed on the
audio thread; only a host that releases an instance on another thread gets it
dropped there instead (D59).

`Processor::process` returns a `Status`, the process status a CLAP exporter
is to read once one is built (D68); no built exporter acts on it, and VST3
ignores it. What every exporter does without being asked: a declared bypass
parameter is the host's bypass and no exporter adds a hidden one (JUCE's VST3
wrapper did); one program, none offered to choose; 32-bit float only. Deferred:
telling the plugin whether the host is rendering offline or in real time.
`ProcessSetup` has no field for it, and only a Program Change's preset follows
VST3's `processMode` (D160); it is settled with CLAP and the C interface.

**Alternatives.** The alternatives were format-specific category strings in
`PluginInfo`, or a hidden bypass parameter as JUCE adds.

[History](decision-history.md#d58-what-the-plugin-trait-tells-every-host)

### D59. The shape of the VST3 exporter

**Question and C++ Seam.** What shape does the VST3 exporter give a plugin?
(D51, D53, P7, C2) JUCE's wrapper made a separate component and controller that
kept their own parameter copies in step.

**Rust.** One object that is both the audio processor and its own edit
controller, so the host, the processor and the plugin share one parameter set.
JUCE's hosting finds the controller on the component
(`juce_VST3PluginFormatImpl.h`); the SDK's own `PlugProvider` is not in the
local tree, so that half is unchecked.

The component is a thin shell over an exporter core it shares with the C
interface (`hapto_host`'s engine), so each rule of the plugin's life below is
written once. The exporter builds on `hapto-vst3`, Hapto's own continuation of
the `vst3` crate's bindings, so a new SDK reaches it without waiting on another
project.

The plugin is built at `initialize`, on the thread that calls it, which becomes
the instance's main thread, since the SDK does not say where a host creates a
component; until then a call answers `kNotInitialized`, or what it answers with
no plugin (no parameters, no latency, the first declared layout). Main-thread
state is reached only on that thread, and a call that must run there and arrives
elsewhere is refused and counted.

`setupProcessing` and `setActive` are the exception (the owner's choice,
2026-12-25). The SDK puts both on the main thread, but MuseScore Studio 4 makes
them on its audio engine's thread at each start and stop of playback, and
without them an instrument is silent there and an effect does nothing. A setup
is only stored, so any thread stores it. An activation or a deactivation runs
the plugin's own code, so the next tick does it on the main thread, and the last
such call wins. An activation's call waits for that tick, for 100 ms at most, so
that the host's first block plays. Past that no later call waits until a tick
comes, because the main thread may be waiting for the caller. An instance that
nothing ticks (D53) stays inactive in such a host. On Linux, MuseScore Studio
offers a run loop only through the editor's frame, so an instance there stays
inactive until its editor opens.

This refines D51: the plugin still need not be `Send`, and the exporter checks
the thread at run time rather than ask it to be. The bus layout, latency and
tail are answered on any thread, from what the main thread last read. An
activation while active builds a fresh processor (D73). A release on another
thread leaks the plugin and everything a tick can reach rather than drop them
off their thread, and its processor drops there, inside the panic guard, so a
panic in its drop is caught there.

That release also stops the leaked timer from ticking: on Windows it pins the
module and detaches the timer's window from its tick, and the window then stops
the timer at its next message. The pin stays, since the host's message loop
could otherwise call into a module it has unloaded. On macOS the release
invalidates the run loop timer.

A release from a host callback inside a tick deactivates, makes no further call
to the host and leaks, and a tick that a nested message loop delivers from
inside a host callback does nothing, so a release later in the outer tick still
leaks. A release inside a call of the plugin's, such as its activation, leaks
the engine too, because that call goes on using it. In VST3, each of the
component's own calls that may reach the host holds a reference to it for its
length: `terminate`, `setActive` and `setComponentHandler`. A host that drops
its last one inside, which COM forbids, has the engine freed as the call ends,
and the component's own few bytes stay. The component's last release lets the
host's handler go first and tells it nothing: its reference count is 0 there, so
a handler that held the component inside a call would free it twice. So a host
that skips `terminate` isn't told that an open gesture ended. The processor sits
in a box of its own (D163), in a slot that the audio thread takes with one
compare-and-swap that never waits.

The host's automation reaches the core as queues of points, each at its sample
offset: the core carries every point it has room for (D72), in the host's order,
and applies each queue's last point before the block, as JUCE's wrapper does, so
the processor still sees one value per parameter per block. `process` and
`setProcessing` run under the audio-thread mark (D67).

A host write through the controller lands at once, except while the host's song
plays (the owner's choice, 2026-12-25). While it does, automation may already
have moved the parameter past the value, and the host sends the same value
through `process`, in order with that automation, so the write is ignored. With
the song stopped the write is the user's own, made in the host's panel. A host
that sends no block then would never bring the value another way, and its save
would miss it. JUCE's hosting is such a host between `prepareToPlay` and
`releaseResources`, whenever no block runs. The song plays when the last block's
process context said so, and no longer once no block has played for half a
second, or at `setProcessing(false)` or a deactivation, since a host may stop
its blocks and never say that the song stopped. The exporter asks for the
transport's state through `IProcessContextRequirements`, for a host that fills
in only what a plugin asks for. A block with no context counts as the song
stopped.

A block longer than the setup promised plays in pieces.

**MIDI.** For a plugin that takes MIDI, the host's events become MIDI 2.0
packets (C5): a note-on and a note-off, each with its attribute (D131), a note's
pressure, and a whole SysEx as 7-bit SysEx packets. A note-on at velocity 0
becomes a note-off at the centre velocity, as the upgrade makes of MIDI 1.0's,
because a host may turn MIDI 1.0's release into VST3 that way, and MIDI 2.0's
reading, a note at velocity 0, would sound a note that nobody played. JUCE-built
plugins read it so too. Each bus's events reach the plugin on its group (D133).
A SysEx longer than the
engine's limit, or one whose packets would leave no room for a packet of each
event after it, is dropped whole and counted once, before a packet is built, so
it never starves a note-off behind it and costs what a short one does. Each note
carries VST3's `noteId` in its packet's `Origin::Note`, so a plugin knows it by
the host's id (D116). The component lists the six note expressions VST3 defines
through `INoteExpressionController`, and each becomes a registered per-note
controller: the tuning as the note's absolute pitch, from its key and its
note-on's tuning;
the volume as controller 7 on its own curve, whose gain is its value squared, so
VST3's 0 dB reads as 1 and its boost past it is held there; the pan, expression
and brightness as the controllers of those numbers; and the vibrato as
controller 77, vibrato depth. After the six come the per-note controllers that
the plugin declares (D130). A note expression names its note alone, so the
component keeps the channel and key of each note its host named, from block to
block and through the note's release, and forgets them at an activation. Its
table holds as many notes as the decoder's. A note-on under an id it holds
takes that note's place, and a full table gives up the ended note whose
note-off is oldest, then the oldest note that sounds. A note-off whose id names
no note that sounds on its key, a stale id as Cubase 12 and 13 send under the
sustain pedal or none, ends in the table every note that sounds there, as the
decoder ends them, so such a note gives its place up as an ended note does.
An expression for a note
it never saw is dropped, uncounted, because a late expression for a voice that
has ended is normal. Controllers come through hidden proxies (D22). A legacy
controller event on the input list comes in as the MIDI 1.0 it carries, read as
the component writes one out, since VST3 has no event of its own for a program
change and a host built on JUCE sends one so. Open: a host that sends a program
change through a program parameter of the plugin's, which the component does not
list, reaches no plugin. A
`process` call of 0 samples is the SDK's flush, with buses or without. Its
parameter changes land, and its MIDI waits for the next call with samples, as
the engine keeps it (D23).

For a plugin that declares MIDI out, what it sent goes to the host's output
events in the order it sent it, at or before the block's last frame. A note goes
out as VST3's note events, under the host's `noteId` where the host named it and
under none, -1, where the plugin made it up. Open: VST3 sets ids -10000 to -1000
aside for a plugin's own notes, so a note the plugin made up could go out under
one, with its note expressions, once hosts are seen to keep them. A note's
pressure goes out as a poly pressure event, and a note's per-note controllers
that the component lists (D130) go out as note expressions, for a note its host
named, with its absolute pitch as the tuning, from its note-on's pitch,
which the component keeps for each such note. A note-on's attribute goes out
right after it and a note-off's right before it, but a note-on's pitch goes out
as its tuning (D131). VST3 carries everything else only as MIDI 1.0
controllers, so it is downgraded by the specification's Default
Translation (D114): a controller, channel pressure, the bend, its low 7 bits
first, and a program change, each a legacy controller event, as are the system
messages VST3 numbers: quarter frame, song position, its low 7 bits first, song
select, tune request, start, continue, stop and active sensing. A note-on's
velocity goes out at 1/127 at least, so a host that turns it into MIDI 1.0 never
reads a note-off, as the Default Translation lifts one. A SysEx goes out whole,
joined from its packets in room the component makes when it is built, and kept
until the next block, as the host reads its bytes until `process` returns. What
VST3 has no event for is dropped, and counted inside the component for its
tests, since no plugin or host reads the count: a note's pitch bend and its
management, a note's own message or attribute for a note no host named, the
timing clock and
a reset, and unlisted per-note controllers. So is a packet on a bus that the
host deactivated, with a SysEx counted once. Each packet goes out on its group's
bus (D133), and the engine drops one on a group past the plugin's.

Edits reach the host right after each tick (C2), and so does a latency that
moved, as `kLatencyChanged`. One that an activation changed reaches it inside
`setActive`, as from a plugin built with JUCE. A host may read the latency
before it activates, as JUCE's hosting does, and one that renders offline may
never run a tick, so Pedalboard's renders came out of time by the difference.
The component compares with the latency that it last told, not with what the
host read. So a host that first reads it after activating hears of it once for
nothing, and one that never read it still hears of each change. The latency
stays the activation's until the first tick after a deactivation. A host told of
a latency may deactivate, read it and activate, the order that Steinberg gives,
and from a plugin that has none while inactive it would otherwise plan for none.
Asking for the layout that it already has succeeds while active too, because
WaveLab does so from inside that call and is reported to turn off a plugin that
refuses it. D53's timer is a message-only window per instance on Windows. It
asks for 15 ms, which the system clock's 15.6 ms tick gives: about 64 Hz, so
learn's burst of 15 ticks lasts about 234 ms, not D53's 250. On macOS it is a
run loop timer at 60 Hz, and for any other platform the exporter does not build
(D74).

**Alternatives.** The alternative was a separate controller class, as JUCE built
it, which needs a second copy of every value kept in step through the host; for
the main thread, the thread that creates the instance. For an activation on
another thread: refusing it, as Hapto did; activating on the calling thread,
which only a plugin that is `Send` allows; and a queue of every such call, which
the last one makes needless. For a controller write while the host processes:
ignoring every one, as Hapto did, which lost what the user set while no block
ran; landing every one, which lets an old value replace newer automation; and
keeping each until a block or a save, which would land an old value over a
project loaded in between.

[History](decision-history.md#d59-the-shape-of-the-vst3-exporter)

### D60. A panic inside a host's call

**Question and C++ Seam.** What happens when plugin code panics inside a host's
call? (P9) Not applicable: C++ had no panics, and an exception into the host was
undefined.

**Rust.** It is caught at every entry point that can panic and never unwinds
into the host; the others only copy constants or touch atomics. A panic in the
processor silences the instance's output until the next activation, which builds
a fresh processor: it is caught while the block still holds the processor's
slot, and the mark stays with that processor, so an activation racing the block
installs one that starts clean. A panic elsewhere in the block, in the
automation walk say, silences that block alone. One in the exporter's own
hand-off of what the plugin sent comes after the block played, so it is
counted and the block stands.

Any other call answers the host with an error, or a neutral value where the call
returns one, except a panic that an activation counts itself and goes on after,
as D91 and D163 say. Each is counted for its instance, on whatever thread it
happens, and for the process (`hapto_host::boundary_faults`), with a call
refused for its thread, and reported as D75 says; each test host checks its
instance's count unchanged when it is dropped, less the faults a test provokes
and declares. Needs `panic = "unwind"`, which `export_vst3!` and `export_cabi!`
check at build time.

**Alternatives.** The alternatives were to keep running a processor that
panicked, or to answer the host's `process` with an error, which some hosts meet
by disabling the plugin.

[History](decision-history.md#d60-a-panic-inside-a-hosts-call)

### D61. Who flushes denormals

**Question and C++ Seam.** Who flushes denormals to zero? (the comparison's
fairness row) Each JUCE plugin's own `processBlock`, through
`ScopedNoDenormals`, which JUCE's project template puts there; JUCE's VST3
wrapper sets nothing.

**Rust.** Every exporter, around every `process` call: FTZ and DAZ on x86, FZ on
AArch64, restoring the host's setting after, so no plugin has to. The flush
starts after the host's parameter changes are read, as JUCE's wrapper reads them
outside the plugin's `processBlock`. The JUCE build in the comparison starts its
`processBlock` with `ScopedNoDenormals`, as JUCE's template does, so both sides
flush; the bench's parity check still matches bit for bit with it.

**Alternatives.** The alternative was to leave it to each plugin, as JUCE does,
which in Rust would put inline assembly in every plugin.

[History](decision-history.md#d61-who-flushes-denormals)

### D62. The C interface for the JUCE adapter

**Question and C++ Seam.** What shape is the C interface the JUCE adapter is
driven by? (H5, D51, D60) Not applicable: the C++ Seam was a JUCE module.

**Rust.** One exported symbol, `hapto_plugin`, answering a table of function
pointers, as CLAP's entry point does: the plugin's layouts and every call into
an instance, each with the thread it may run on. Text is UTF-8 with a length,
lent from the declarations; a text call with no room for the text answers its
length, so a caller can size a buffer.

**Parameters and callbacks.** Parameters are reached by their index in the order
hosts list them (P10); a host write (P7) may come from any thread, the audio
thread included, as JUCE's wrappers deliver automation through it, and it always
lands, since the C interface has no processing state to hold it off by. The
host's callbacks (begin, perform and end an edit, restart) run only inside
`idle` and `destroy`, on the thread that made that call, and may not unwind. The
instance is a thin shell over the exporter core the VST3 exporter shares (D59).

**Threads.** Which thread is main follows the plugin's type, chosen where
`export_cabi!` names it. A plugin that is `Send` is bound to no thread, ever:
every main-thread call, `idle` and `destroy` included, takes the plugin on loan
for its length, on whichever thread it arrives, for the instance's whole life.
An `idle` that arrives on another thread while a call has it skips, counting and
reporting nothing, and the next tick runs as usual.

**Waiting.** Any other main-thread call but `destroy` waits for the loan, up to
50 ms (`LOAN_WAIT`) from its first refusal, then takes it; past the bound it is
refused and counted as a fault. The bound is what keeps a host that holds a lock
of its own across both threads from deadlocking. The wait spins briefly, yields,
then sleeps a millisecond at a time, and each try is the loan's own
compare-and-swap. A call made from inside one on the same thread, as a host
callback inside `idle` makes, shares its loan.

**Overlap.** The instance keeps the calls apart itself, since its caller does
not: JUCE's VST3 wrapper calls `prepareToPlay` from `setActive` on the host's
thread holding no lock, while the adapter's timer ticks on the message thread,
so the two meet only when they overlap: an activation that meets a tick waits
for it, and a tick that meets an activation skips.

**Plugins that are not `Send`.** A plugin that is not `Send` keeps the thread
that creates it, and a main-thread call from elsewhere is refused and counted;
JUCE's VST3 wrapper creates the plugin on the thread the host creates it on.

**Teardown.** A `destroy` takes the plugin without waiting. A `destroy` that
cannot is counted as a fault and leaks the instance. Such a `destroy` comes on
another thread for a plugin that is not `Send`, or while another thread's call
holds a plugin that is. In the second case the other call goes on using the
instance until it returns, even after it lets the plugin go. The leaking
`destroy` drops only the processor, on its own thread, inside the panic guard.
The leaked instance's tick does nothing more, but a tick already running
finishes, and may make a callback after `destroy` returned, which only a host
that breaks the rule meets.

**Teardown from a callback.** A destroy from a host callback inside `idle` leaks
it deactivated, and the tick makes no further callback, since the host may be
gone. A destroy inside a call of the plugin's, such as its activation, which
the header forbids, leaks it too. An `idle` called from inside one of those
callbacks, as a nested message loop delivers JUCE's timer, does nothing.

**AAX.** JUCE's AAX wrapper calls `prepareToPlay` on the render thread when a
longer block arrives: a plugin that is `Send` takes it there, waiting there for
a tick it meets, and one that is not refuses it while the processor already
built plays the block in pieces. Open: that wait lands on the audio thread,
though no main-thread call is the audio thread's by contract.

**Linux.** On Linux a VST3 host with no run loop of its own leaves JUCE's
message thread apart from the creating one: a plugin that is `Send` is ticked
there, and one that is not has every tick refused and reported.

**Other rules.** `set` and `reset` run under the audio-thread mark (D67). The
header and the library are built from one commit, so the table carries a version
the adapter checks and no other compatibility promise. Panics are caught at
every entry point (D60), and the processor flushes denormals inside `process`
(D61).

**MIDI.** A block's MIDI passes as Universal MIDI Packets both ways (C5), each a
`HaptoPacket` of a frame and four words. The caller lends the packets in, MIDI
1.0 or MIDI 2.0 as its host sends them, which the engine upgrades (D114), and
room for the packets out, into which the plugin writes what it sent and answers
how many, every block, each in the order it sent them at a frame of the block. A
caller that takes MIDI 1.0 alone sets `HAPTO_MIDI_OUT_1`, and the plugin
downgrades what it sends and writes MIDI 1.0's packets alone: channel and system
messages, and 7-bit SysEx. The JUCE adapter does both, since a `MidiBuffer`
holds MIDI 1.0: it reads the host's messages into packets on the first group,
and writes the plugin's back, joining a SysEx again, all in room it makes in
`prepareToPlay`. That room includes two `MidiBuffer`s for the plugin's MIDI
out, each known by its storage, and a host's buffer that holds neither takes one
in a swap, so writing into it never allocates. JUCE's AU v2 wrapper hands each
block one of two buffers of its own in turn, and both hold a room after two
blocks, while its other wrappers keep one. Through JUCE's VST3 wrapper the
host's controllers come in the order the wrapper read VST3's queues, one queue
after another, and the C interface keeps the order it is given, so the adapter
puts a frame's controllers in the order the VST3 exporter gives VST3's queues
(D22).
A SysEx out is at most 65,529 bytes, since a `MidiBuffer` walks its messages by
a 16-bit size that counts its 6-byte header too; a longer one is dropped. What a
downgrade drops is what MIDI 1.0 has no message for, as the specification's
Default Translation says, so the caller gets no count of it: its host could not
take what was dropped.

A SysEx is whole or absent both ways, by one rule written in Rust. The caller
may lend more packets in than a block takes, and the plugin scans each 7-bit
SysEx before its first packet goes in. It drops one longer than the engine's
limit, 8,192 bytes, or one whose packets would leave no room for a packet of
each message after it, and counts it once, as the VST3 exporter does with a
host's SysEx event. So a long SysEx never takes the room of a note-off behind
it, and the JUCE adapter's C++ only copies. Its room in is four times
`HAPTO_MAX_EVENTS`, and so is its room out, since a message downgraded to MIDI
1.0 can take four packets. The caller passes `midi_in_dropped`, the messages
its side lost before `midi_in`, which the plugin adds to its block's lost
messages, since a note-off may be among them. The JUCE adapter copies each
message whole or not at all, and counts there the messages its room could not
take. Out, the plugin writes each message whole or not at all, so a caller
never gets a parameter number's address without its value, or a bank select
without its program. A 7-bit SysEx goes out only when the room has space for
it and for every message that arrives between its packets. So a SysEx never
takes the room of a message that arrives between its packets. One that a
message or another SysEx on its group cuts short does not go out at all, since
a receiver drops a SysEx with no end, so it takes no room from what cut it. Its
packets after the cut belong to no SysEx going out and go out one by one.

A block of 0 frames plays nothing, and its MIDI waits for the next block with
frames, as the engine keeps it (D23). JUCE's VST3 wrapper calls `processBlock`
for a block of 0 samples only when the host passes buses, so a host's flush
with none never reaches the adapter, and JUCE drops its MIDI.

**Alternatives.** The alternatives were one exported function per call, or a
table filled in by the adapter. For the main thread, they were:

- the creating thread, for every plugin;
- the first main-thread call of any kind, under which a `prepareToPlay` off the
  message thread before the first tick took that thread, and every later tick
  was refused;
- the thread of the first `idle`;
- an adapter that binds the thread before it activates;
- an adapter that keeps its activations, deactivations, ticks and destroy apart
  with one mutex, which leaves the soundness of the Rust side to C++.

[History](decision-history.md#d62-the-c-interface-for-the-juce-adapter)

### D63. Keeping the C header true

**Question and C++ Seam.** How is the C header kept true to the Rust side? (D27)
Not applicable.

**Rust.** Hapto's own generator writes `crates/host/include/hapto.h` from the
Rust declarations. Each type spells itself in C, so every field's C declaration
follows its Rust type and a change of type changes the header, which the drift
gate catches; only parameter names are written by hand, and their count is
checked against each function's. The header then asserts every struct's size and
every field's offset as Rust laid them out, so a C++ build against a header
whose layout no longer matches fails to compile.

It needs C11 or C++11, and refuses a target of another pointer width; CI
compiles it as both, for x86_64 and AArch64, so the assertions are checked on
every change. C's `char` crosses as `CChar`, a transparent newtype over
`c_char`, which the header spells `char`, so the interface builds where `char`
is unsigned, as on AArch64 Linux and Android. The header also states the pointer
contract the plugin relies on and does not check beyond null. `cargo xtask gen`
commits it.

**Alternatives.** The alternative was cbindgen: a new dependency, which reads
the source rather than the types and cannot see an entry point a macro makes.

[History](decision-history.md#d63-keeping-the-c-header-true)

### D64. How the JUCE adapter builds a plugin

**Question and C++ Seam.** How does the JUCE adapter build a plugin? (H5, D18)
Not applicable.

**Rust.** It links the plugin crate as a static library built with only its
`cabi` feature, since JUCE's VST3 wrapper defines `GetPluginFactory` itself: a
plugin crate exports with `export_vst3!` behind a default `vst3` feature and
`export_cabi!` behind `cabi`.

JUCE's build-time facts come from a `hapto-juce.cmake` written per plugin from
`PluginInfo`: names, the AU codes (D86; from which JUCE also derives its VST3
class id, so the adapter's build is a different plugin from Hapto's native one),
the VST3 categories, MIDI. Writing it refuses keys whose JUCE ids collide, with
each other or with JUCE's own bypass and program parameters. A plugin's settings
are its own `juce_settings` test's to write, since a tool that linked two
plugins would carry
two sets of entry points into one binary: `cargo hapto juce` runs the test and
prints the CMake that builds the plugin through the adapter. A new crate from
`cargo hapto init` carries neither the test nor the settings, so one that never
builds through JUCE has nothing to keep up to date, and a version or a
description it changes fails none of its tests. `cargo hapto juce` writes the
test the first time it runs, for the plugin that the library exports through
the C interface, and the test writes the settings. `cargo xtask gen` writes the
example EQ's.
Open: the plugin's standalone app could write the settings, as it writes the
page's bindings (D109), with no test in the crate, but a crate built only
through JUCE may have no app.

`hapto_add_juce_plugin` in `adapters/juce/HaptoJuce.cmake` reads them, runs
cargo on the plugin's manifest (Hapto's workspace by default, or a product's
own) and adds the adapter's one processor class, which holds no product code.
The plugin builds against the hapto-host the adapter comes with, whose committed
`hapto.h` it uses. The Rust side is built with cargo's release profile and takes
the C runtime the JUCE target links, so Debug and Release builds both work.

On macOS and iOS it is built once per architecture in `CMAKE_OSX_ARCHITECTURES`
(the host's own when that is empty), each with `cargo --target` and the
deployment target when one is set, and the archives are joined with `lipo`, so a
universal plugin links a universal library; each architecture's Rust target must
be installed, and the iOS simulator's targets are not handled.

**Alternatives.** The alternative was loading the plugin's `cdylib` at run time,
which makes every format two binaries.

[History](decision-history.md#d64-how-the-juce-adapter-builds-a-plugin)

### D65. What a host sees through JUCE

**Question and C++ Seam.** What does a host see of a plugin through JUCE? (D31,
D53, D58, C4) What JUCE makes of any plugin.

**Rust.** What JUCE 9 makes of it, as of the JUCE EQ; checked with VST3 on
Windows. Parameter ids are JUCE's hash of the key (its Studio One-compatible
form, `hapto_host::cabi::juce_param_id`), the ids the JUCE EQ has, not D31's:
JUCE offers no way to set them, and its legacy ids are indices. JUCE's VST3
wrapper adds its own bypass parameter when the plugin declares none, so the EQ
lists 26 there, as A does. For a plugin that takes MIDI input it also adds an
id for each MIDI controller, so `juce_settings` refuses a key whose id lands
there.

A host's bypass through it reaches the adapter's `processBlockBypassed`, which
delays the input by the latency the last `prepareToPlay` reported, from a delay
line cleared as each bypass starts, where JUCE's own passes it through undelayed
and a host that compensates for the latency plays it early; a latency that grows
later is delayed by at most the reported one until the next `prepareToPlay`. As
a bypass starts it asks the plugin's reset, which the first block after the
bypass runs, because the plugin's `process` does not run while bypassed and so
misses the note-offs the host sends meanwhile.

JUCE hands the host's 0..1 values over as `float`, so a host write reaches Hapto
rounded to `f32` where Hapto's own exporters pass the host's `double`, and its
wrapper drops one equal to the current value before it reaches Hapto. A
controller write lands as JUCE's wrapper applies it: at once, unless the
transport plays (D59).

An edit the plugin makes reaches JUCE as a notification, not a write; JUCE's
wrapper sets its own copy and, while the transport is stopped, writes it back,
which stores what the store already holds unless a host write landed since. JUCE
has no "re-read every value" for a plugin with one program, so a sync (D1)
reaches the host as a value notification for each parameter that moved, which
JUCE sends on as an edit outside any gesture; a host in latch mode may record
those, to check with AU in Logic and Pro Tools (C4). A change to state no
parameter holds (D108) reaches JUCE's VST3 wrapper, which tells the host; its
AU wrapper tells an AU host nothing.

The host's state is Hapto's block followed by JUCE's own trailer, so a state
saved through JUCE does not load into Hapto's native build (H2). A text that
means no value answers the current one, since JUCE has no way to say none. A
host's text reaches the plugin's parser as the UTF-8 JUCE holds, read in place
up to its first NUL. The one program a plugin declares (H5) has the plugin's
name, as the Steinberg validator requires of a program list. The adapter
clears each block's MIDI buffer before it processes, since JUCE's wrappers send
on what the buffer holds when a plugin produces MIDI. The adapter ticks
the plugin from a `juce::Timer` at 60 Hz, editor open or not (D53), on JUCE's
message thread, where a plugin that is `Send` is lent to each tick as on any
other thread (D62); its constructor does not assert that it runs there.

Through JUCE's VST3 hosting (`bench/scripts/hosted.py`), the adapter's EQ plays
the parity script bit for bit against the Rust EQ driven directly, at 44.1, 48
and 96 kHz. CI builds the EQ through the adapter as VST3 and AU on macOS, for
arm64 and x86_64, without loading it.

[History](decision-history.md#d65-what-a-host-sees-through-juce)

### D66. Bytes after the block, and a failed load

**Question and C++ Seam.** What does a load do with bytes after the block, and
is the host told that a load failed? (H2) Read a block with bytes after the
closing brace (H2); JUCE's `setStateInformation` answers a host nothing.

**Rust.** Trailing NUL bytes, which a host that stores blocks in fixed-size
chunks pads them with, are trimmed and the block loads. Any other byte after the
object, a following chunk say, makes the block unrecognised, so it changes
nothing. JSON whitespace around the object is part of the JSON text and loads. A
load that fails, for that or any other reason H2 lists, is answered as failed:
VST3's `setState` answers `kResultFalse` and the C interface's `load` false.
Through JUCE, whose `setStateInformation` answers nothing, the adapter cannot
tell its host. Where the answer is only a refusal, the first refused load of an
instance also writes one line with the reason (the error's message, then each
source's) where faults go; later ones write nothing, and a refused load is not a
fault, so no count moves.

**Alternatives.** The alternatives were to ignore trailing bytes and load the
first value, or to refuse any, NUL padding included.

[History](decision-history.md#d66-bytes-after-the-block-and-a-failed-load)

### D67. Checking the audio-thread locking rule

**Question and C++ Seam.** How are the rules checked that keep locking types off
the audio thread? (P6, D39) Not checked against C++.

**Rust.** By a debug-build mark, `hapto_params::audio_thread`: a per-thread
depth an exporter raises around everything its `process` call runs, and around
the other calls a host may make on the audio thread (the C interface's `set` and
`reset`, VST3's `setProcessing`). Every call that locks asserts the mark is
absent: `Value` and `List` calls, `Session` calls, `Load::restore` and the load
hold an undo replay takes; so do the drops of `AudioParams`, `LearnAudio`,
`HostEventDrain` and the typed parameters `Float`, `Bool` and `Choice`, which
must not free on the audio thread. A typed parameter's clone is allowed there.

A thread already unwinding is not checked, so a drop during a panic cannot turn
it into an abort. A release build has neither the mark nor the checks. VST3's
`setParamNormalized` is not marked, since the SDK puts it on the UI thread. The
types stay `Send` and `Sync`, so the compiler cannot keep them off the audio
thread, and the mark catches only what a test or a debug build runs.

**Alternatives.** The alternative was a typed audio-side handle that makes the
rules compile-time.

[History](decision-history.md#d67-checking-the-audio-thread-locking-rule)

### D68. Audit items that wait for their code

**Question and C++ Seam.** Which of the 2026-11-05 audits' items wait until
their code exists? Not applicable.

**Rust.** Those whose code has not started: the CLAP exporter, splitting a
block at its automation points, and semver checks. `hapto-webview` (D16) and the
native side of the page protocol (B1) were on this list until they were
built. Findings that
rest on them stay open until then. The core already keeps each automation
point's sample position (D59), so smoothing or splitting can build on it. The
derive that declares each parameter once was on this list until it was built
(D93).

Smoothing is built as a helper that a processor opts into, which the second
audit recommended over the first audit's smoothing by default.
`hapto_audio::Smoother` is a plain struct that the processor owns. `activate`
makes it with a time and the sample rate, the processor gives it a target once
a block with `set`, and it gives one value per frame with `step`, or a slice
of them with `fill`. Its first target is a jump, and so is `snap`, which a
processor calls from `reset`. `Smoother::linear` moves in a straight line and
`Smoother::exponential` by equal ratios, and `db_to_gain` gives the factor
that a gain in decibels is smoothed as. Hapto smooths nothing by itself, so a
parameter's value is what was written, for the host, the page and the
processor alike, and a plugin that wants a step still gets one.

For splitting, the first audit's plan made it opt-in with a 32-sample floor,
and the second recommended it only once a bench scenario sends several points
per queue. Which holds is decided with the code.

**Alternatives.** The alternative was to build them on the audit branch.

- A smoother that the parameter's declaration carries, read as a smoothed
  value. The processor then can't say when a move ends, and a value that is
  no parameter, such as an LFO's depth, has no smoother.

[History](decision-history.md#d68-audit-items-that-wait-for-their-code)

### D69. Where a continuous range is checked

**Question and C++ Seam.** Where is a continuous range checked, and how does a
declaration that is a constant build one? (P2, P10, D57) JUCE's
`NormalisableRange` asserted its invariants in debug builds only.

**Rust.** When it is made. `Range` keeps its fields private, and `Range::new`, a
`const fn`, returns a `RangeError` when an end is not finite, the start is not
below the end, the interval is negative or not finite, or the skew centre is not
strictly inside; the builder does not check ranges. `Kind::continuous`, a public
`const fn`, panics on what `Range::new` refuses, so a wrong range in a
declaration that is a constant fails the build.

A typed declaration writes its range as one, `FloatDecl::new(key, name,
-60.0..=12.0, default)` with `with_step` and `with_skew_centre`, so it holds
no `Range` until it is checked, and `Range::new` checks it in two places.
`FloatDecl::checked`, a `const fn`, panics on a refused range, which in a
declaration that is a constant fails the build. `Declarer::add` refuses it
with `DeclError::RangeRefused`, naming the key. Both also refuse a default
outside the range (D90).

**Alternatives.** The alternatives were public fields checked by the builder in
every build, or `Range::new` alone, each constant declaration matching its
result by hand.

[History](decision-history.md#d69-where-a-continuous-range-is-checked)

### D70. Learn's reading of MIDI 1.0 pairs

**Question and C++ Seam.** How does learn read MIDI 1.0's paired controllers and
parameter numbers where MIDI 1.0 leaves room? (L2, L3, D30) Assembled NRPNs from
controllers 99, 98, 6 and 38 and treated every other controller as plain (L2);
the rest was not checked against C++.

**Rust.** The upgrade to MIDI 2.0 reads the address (D114), per group and
channel, and learn reads the assignable controller it sends. Each address byte
replaces the one it names and keeps the other, as the specification's Default
Translation holds the latest of 98 to 101 and a MIDI 1.0 receiver does: the two
bytes come in either order, as MIDI 1.0 allows and JUCE's `MidiRPNGenerator`
sends them (98 first), and a sender that sends only the byte that changed, a
lone 99 or 98, selects the number a receiver of it selects.

127 with 127 is the null number and selects nothing, so data entry after it
drives no number's mapping. It passes on as controllers 6 and 38 instead, as
data entry does whenever no number is selected (D114), and a binding on those
controllers reads it. An RPN address (101, 100) selects RPN and leaves the NRPN
bytes held, so a later 98 alone selects that NRPN again.

Reset All Controllers (121) forgets both address bytes and the selection, where
its recommended response (RP-015) sets the number to null, and still passes on
as controller 121. Data entry belongs to the number it was sent under. A high
byte stays held when its address is sent again, so a low byte after it refines
it, as the specification's Default Translation holds the latest high byte. The
upgrade departs from that translation twice, so that one parameter's high byte
never lands on another: a low byte never takes another number's high byte, and
one sent before its own number's high byte waits for it, until the next address
byte drops it, so it never pairs with a high byte a later address sends.

A controller 32 to 63 that comes right after the controller 32 below it on the
same group and channel, with no other capture between, learns that one, the
pair's high byte, as a 7-bit controller, since the low byte alone binds half a
value that wraps as the knob turns. The first poll after the high byte commits
it, so the pairing window ends there rather than after a number of blocks,
which a DIN pair straddles at small buffers.

A controller 32 to 63 with no high byte just before it waits as a lone NRPN
high byte does (D47), so the high byte that the knob's next move sends first
wins; otherwise it learns itself, which leaves a sender that sends only low
bytes open. `Learn::poll` (`crates/learn/src/mappings.rs`) states the rule and
the open question in full.

A mapping then reads only the high byte: there is no 14-bit controller source,
and a learned pair plays at 7 bits. Data increment and decrement (96, 97) are
never learned or bound, and leave the address bytes held.

**Alternatives.** The alternatives were a 14-bit controller source that reads
both bytes, as an NRPN's data entry does; RPN selection that clears the NRPN
bytes; and a Reset All Controllers that only deselects, keeping the bytes.

[History](decision-history.md#d70-learns-reading-of-midi-10-pairs)

### D71. Learn after an unreadable midiLearn section

**Question and C++ Seam.** What does learn route after a restore whose
`midiLearn` section it cannot read? (L9, D14, H2) Cleared the table (L9).

**Rust.** Nothing from before it. Learn ends the arm, clears every mapping and
held entry and publishes the empty table, then closes open bursts (D82) and
fails the apply, so the session keeps the section for a build that reads it
(D14), and the same block always gives the same routing (H2). Learn is the one
participant that changes its state before failing an apply.

**Alternatives.** The alternative was to keep the routing, as D14 reads for any
other participant.

[History](decision-history.md#d71-learn-after-an-unreadable-midilearn-section)

### D72. How much a host may ask

**Question and C++ Seam.** How much may a host ask of an instance? (H2, D59,
D62) Not checked against C++.

**Rust.** Fixed limits, so no claim of a host's can exhaust memory or hold the
audio thread. A processor is built for at most 65,536 frames a block
(`MAX_FRAMES`, `HAPTO_MAX_FRAMES` in the header; about 1.4 seconds at 48 kHz),
since its buffers are allocated up front. A setup that promises more is built
for that many in both exporters, and a longer block plays in pieces. A saved
block is at most 64 MiB (`MAX_STATE_BYTES`): a longer one is refused as
unrecognised, and a VST3 stream is read no further once past it.

A block's automation has room for 8 points per parameter on average, shared by
its queues: each queue's last point is read first and lands. A queue whose last
point cannot be read still counts as taken, and none of its other points is read
or counted. Earlier points are read while the room lasts, a read that fails
using it up too, and every point neither carried nor a failed read is counted as
dropped.

The walk takes at most as many queues as the plugin has parameters, and passes
over at most 4,096 others: a missing or empty queue, an id the plugin does not
declare, such as a hidden proxy, or a second queue for a parameter already
taken. Each count has its own bound, so a host that lists unknown ids first
cannot use up the room the plugin's own queues need. The VST3 exporter adds one
to the bound for each hidden proxy that it lists, D22's grids and pool (D133),
so a block that moves every proxy still reaches the plugin's own queues.

A second queue for a parameter is passed over unread, so the first queue wins
wherever the repeat comes, even one whose last point cannot be read. A block
that runs while another holds the room, as when a host calls `process` from two
threads at once, cannot tell a repeat apart. There each queue writes its last
point at once and counts toward the parameters, so a repeat's value stands and
the walk ends a queue sooner for each.

MIDI keeps 2,048 events each way per block, as before. VST3's controllers
come through their proxies' queues, read while the room lasts, a read that
fails using it up too, so a host that claims more points than it can give is
read no further than the room. They leave room for every event the event list
claims, up to its 65,536, so dense controllers drop no note-off. Each queue
keeps a read for its last point, so when the room runs short a controller's
last value still arrives, the points before it read while the rest lasts, and
a pedal's or a channel mode message's last point is read past that room into
the part kept for what ends a sound.

The last eighth of a block's room in, 256 of its 2,048 packets, is kept for
what ends a sound, whichever exporter fills it: a note-off of either protocol,
a MIDI 1.0 note-on at velocity 0, a pedal's release (64, 66 or 67 below the
middle of its range) and the channel mode messages (120 to 127). A MIDI 2.0
note-on at velocity 0 is a note, so it is not one of them. Dense MIDI then
costs a note-on or a step of a sweep, never a sound left on, as the recovery
of RTP-MIDI, MIDI over a network, does for a receiver that lost packets. The
part kept is room for a note-off of every note the decoder holds, or for All
Notes Off and each pedal's release on all 16 channels. A SysEx, and VST3's
count of the controllers it may still read, take the rest of the room alone,
and the MIDI kept from blocks of no frames fills the room from its front, so
nothing but what ends a sound takes the part kept. JUCE, nih-plug and iPlug2
grow their lists instead, so a plugin built on them never drops MIDI for lack
of room. Hapto's rooms are fixed, so it keeps this part for what ends a sound.

**Alternatives.** The alternatives were other sizes, 256 MiB for the state say,
room per queue rather than shared, or a setup past the frame limit refused
rather than built for the limit.

[History](decision-history.md#d72-how-much-a-host-may-ask)

### D73. What an activation makes of an open setup

**Question and C++ Seam.** What does an activation make of what the host's setup
leaves open? (D58, D59, D62) Not checked against C++.

**Rust.** An activation while active hands the processor back to the plugin and
then builds a fresh one, in every exporter, so a processor that panicked
recovers at any activation; a reset asked of the processor it replaces is
dropped, since the new one has nothing to clear. The processor goes back first,
because a plugin may have moved something into it, such as a recording, that
`activate` moves into the next. Blocks are silent in between, and an
activation that panics as the plugin builds leaves the instance inactive. A
deactivation ends processing, though a host may not have said so.

A setup whose block size is 0, or negative in VST3, keeps its sample rate and
takes 1,024 frames, and one past D72's limit takes that limit, a longer block
playing in pieces either way; one whose rate is not positive and finite is
refused. A VST3 activation never given a setup builds for 44.1 kHz and 1,024
frames.

A VST3 setup that comes while the plugin is active counts at the next
activation, and the running processor plays on as it was built. The SDK allows
the call only while the plugin is inactive, but Pedalboard, and JUCE's host up
to 7.0.2, set a plugin up again and activate it with no deactivation between.
Refusing the setup made that activation build for the old sample rate and
answer that all is well.

**Alternatives.** The alternatives were an activation while active that does
nothing, one that builds the new processor before the old one goes back, which
plays on meanwhile but leaves the plugin without what it moved in there, a
setup with no block size refused, and a setup while active refused.

[History](decision-history.md#d73-what-an-activation-makes-of-an-open-setup)

### D74. What export_vst3! refuses to build

**Question and C++ Seam.** Which plugins and platforms does `export_vst3!`
refuse to build? (D53, D58, D119, D120) JUCE's VST3 wrapper offers any bus
layout the processor accepts, and builds on Linux, where it ticks from the
host's run loop, or from a message thread of its own when the host provides
none (D53).

**Rust.** A main bus wider than stereo, naming the layout: the exporter arranges
a bus of one channel as mono and of two as stereo and nothing else, so it never
offers an arrangement it then refuses, and a wider plugin exports the C
interface for the JUCE adapter. The exporter refuses any platform but Windows,
macOS and Linux, because elsewhere it has no main-thread timer. On Linux it
ticks from the host's run loop (D53) and attaches its view to an X11 window
(D101, D119). On macOS it ticks from its own run loop timer (D53), and its
view attaches to an `NSView` (D101, D120). The exporter also refuses a
plugin that declares no layout, or a crate built with `panic = "abort"` (D60).
The library itself builds everywhere, so its tests and models run on Linux.

**Alternatives.** The alternatives were VST3's wider speaker arrangements built
properly, and refusing Linux for good, which the run loop in the factory's
context makes needless (D53).

[History](decision-history.md#d74-what-export_vst3-refuses-to-build)

### D75. Making a caught fault visible

**Question and C++ Seam.** How does a fault the exporters catch become visible
outside a test? (D60) Not applicable: C++ caught nothing at the boundary (D60).

**Rust.** It is counted, and its kind reported once. Each instance counts its
faults from every thread, wait-free, the audio thread included, and
`hapto_host::boundary_faults` counts the process's. The first fault of each kind
in an instance is written as one line naming the plugin and the instance, to an
attached debugger on Windows and to stderr elsewhere, and with the `standalone`
feature to stderr on Windows too, an app's terminal, at the times and on the
threads `crates/host/src/faults.rs` states, never on the audio thread; later
faults of that kind are counted, not written.

A fault outside any instance is written the first time its kind happens in the
process. The kinds: a panic answered as refused, a processor that panicked, a
call on the wrong thread or a release there, a call to an instance bound to no
thread that waited too long for another thread's call or a release that met one
(D62), a call refused while the plugin was inside one of its own calls to the
host, and a timer that did not start.

A panic's own message comes from std's panic hook, on the thread that panicked,
the audio thread included: the hook is the process's, so Hapto leaves it to the
host.

**Alternatives.** The alternatives were a throttled line per instance and kind,
a line for every fault, or a callback the plugin installs.

[History](decision-history.md#d75-making-a-caught-fault-visible)

### D76. A panic while edits are told to the host

**Question and C++ Seam.** What does a panic leave queued while the exporter
tells the host of edits? (P9, P11) Not applicable: C++ had no panics, and its
gesture close swallowed exceptions (section 8).

**Rust.** Everything not yet told. If the call that hands an event to the host
panics during a drain, the parameter it was on keeps the flags whose events it
had not handed out and the queue is marked to be scanned again, so the next
drain hands them out and the host still hears a balanced bracket. `finish`,
which ends every bracket still open as the host stops listening, emits each end
before it marks the bracket closed, so an end that panics leaves the bracket for
the next `finish`.

**Alternatives.** The alternatives were to drop what a panic interrupts, or to
require the call not to panic, by documentation alone.

[History](decision-history.md#d76-a-panic-while-edits-are-told-to-the-host)

### D77. How deep a session section may nest

**Question and C++ Seam.** How deep may a session section nest? (S1, S4, H2) Not
checked against C++.

**Rust.** 125 levels (`hapto_session::MAX_SECTION_DEPTH`; a scalar is level 0,
each array or object adds one), since `serde_json` reads 127 and the saved block
wraps 2 around a section. A deeper capture is refused as it is taken, so a save
never writes a block the same build cannot load: the participant's previous
section stays the saved one, the participant sees no error, and
`Registration::refused`, which is public, says so until a capture is accepted
again. A restored section whose re-capture is too deep stays as restored.

A capture that would grow the saved block past `hapto_host::MAX_STATE_BYTES`
(64 MiB), the longest a load reads, is refused the same way, so a save never
writes a block longer than the same build loads. The saved state gives the
session a budget for its `extra` object: the limit, less the block's frame at
the longest version, each declared parameter at its longest value (24 bytes),
and the unknown keys the last load kept. Each section is measured once, as it is
captured or restored, by counting the bytes of its JSON text without building
the text. A capture that takes no more room than the section it replaces is
always taken. The session crate sits below the host, so the limit's value lives
in the session, hidden, and the host publishes it. The host sets the budget
through a hidden `Session::set_budget` at creation, and with the restored
sections at every load, through a hidden `Session::restore_within` that stores
both under one lock, so no capture is judged against the budget before the
load's.

A session's budget starts at the whole limit. Setting a lower one judges the
sections held already: the registered ones in registration order, then those no
participant holds in key order, and each that no longer has room is dropped, its
registration refused as at registration. A restored section still waiting for
its apply is dropped with its restore, so the participant keeps its state and
the apply saves nothing back. A participant registered before the saved state is
made, as the `Plugin` example attaches learn, is held to the same room as one
registered after.

A load refuses a block whole, with `TooLarge` and before it changes anything,
when the block it would write back would pass the limit: the declared
parameters at their longest, the unknown keys it keeps, and its `extra` as the
session measures it. A block from elsewhere can grow as it is written again
(`1e15` saves as `1000000000000000.0`, and a parameter it lacks is written in
full). A block this build saved loads again, since the load counts what the
capture budget counted.

Hapto writes no log of its own.

**Alternatives.** The alternatives were to refuse the whole save, to raise
`serde_json`'s limit, or to tell the participant through an error from its
capture. For size, they were also to give each section a fixed share of the
block, to refuse a restore's sections one by one rather than the whole load, or
to require the saved state before any registration.

[History](decision-history.md#d77-how-deep-a-session-section-may-nest)

### D78. Protocol versions

**Question and C++ Seam.** How do a page and a native side of different protocol
versions find out? (B1, B4) No message carried a protocol version (B1).

**Rust.** The native side answers every `ready`: with a snapshot when it speaks
the page's version, and otherwise with a `reject` carrying its own version and a
reason, which fails the page. A `ready` decodes whatever fields a newer page
adds to it, so the reject always reaches that page; every other message still
refuses unknown fields (B4). A snapshot of another version, from a native side
that predates `reject`, fails the page too.

The version is `PROTOCOL_VERSION`, and a test fails when the generated message
declarations change and the version does not: `crates/bridge/protocol-shape.txt`
holds one line per version, each with the hash of its declarations, and only
grows. One fixture of messages is read by the Rust tests and the page's, so both
ends agree on the text. `Dispatcher` in `hapto-bridge` is the native side.

**Alternatives.** The alternatives were an empty snapshot behind a tolerant
`ready`, or `ready`'s shape frozen for good.

[History](decision-history.md#d78-protocol-versions)

### D79. The page client before the native side answers

**Question and C++ Seam.** What does the page client do while the native side
has not answered, and when a hook's command changes? (B1, B5) Not checked
against C++, which had no `ready` (B1).

**Rust.** The client sends `ready` again every second until a snapshot or a
reject arrives, it fails, or it is disposed, since the native side may not be
listening yet; the native side answers a repeat as it answers the first.
`useCommand` keys its pending count and its last result and error by the
command's name, so a change of name starts clean and a late reply to the old
name never shows as the new one's. The client is answered once it is ready or
has failed, so the repeats start only when neither came during the first
`ready`'s send.

The page holds every write and call until it is answered, so no write comes
before a repeated `ready`. The native side therefore treats each `ready` as a
new page session (B5) without telling a repeat from a reload. That reading is
the implementer's, confirmed by the owner on 2026-11-07.

**Alternatives.** The alternatives were one `ready` with a timeout that fails
the page, and a result kept across a change of name.

[History](decision-history.md#d79-the-page-client-before-the-native-side-answers)

### D80. Upgrading an older saved block

**Question and C++ Seam.** How does a plugin upgrade a block an older version of
it saved? (H1, H2) Not checked against C++.

**Rust.** A plugin declares its migration on its trait: `Plugin::SCHEMA_VERSION`
and `Plugin::migrate`, which Hapto attaches to the saved state it builds (D91)
through `SavedState::with_migration(version, migrate)`. `version` is the
plugin's own schema version, `pluginStateVersion`, apart from Hapto's frame
(D84), and a plugin with no migration is at 0. A save writes it, or the version
of the block it last loaded when that is higher, so a newer build's block that
an older build loads and saves back keeps its version, and the newer build does
not migrate it as an older one. The block keeps what the older build does not
read, too: the parameters it does not declare (D4), and the top-level keys other
than the versions, `parameters` and `extra`, saved after `extra` in key order.
The newer build then finds everything it wrote, under the version that promises
it. What it keeps counts against the load limit: a block whose kept keys would
write it back past `MAX_STATE_BYTES` is refused whole (D77).

A block of an older plugin version is handed to `migrate` whole, with that
version, as a JSON object, to rewrite in place before it loads; a migration adds
what the block lacks and never overwrites a key the block holds, which may be
newer than anything it derives. A migration that cannot upgrade the block
returns its reason, and the load fails with it and changes nothing (D85); a
block of the plugin's version or a newer one loads as it is (H2). It runs inside
the load, on the loading thread, so it touches only the block, and
`Plugin::migrate` has no `self`. A preset, a factory one or the user's, loads
through the same migration (D160).

One hook keyed by the block's version, not one per section; learn's section
carries its own schema (L9).

**Alternatives.** The alternatives were a version and a hook per session
section, or none until a plugin needs one.

[History](decision-history.md#d80-upgrading-an-older-saved-block)

### D81. A registration made while a panic unwinds

**Question and C++ Seam.** Does a late apply made while a panic unwinds leave
the session owing a pass? (S6, S10, D55) Not applicable: C++ had no panics.

**Rust.** No. A pass or a late apply that a panic unwinds did not finish, so the
session owes the pass again and the next tick runs it, which keeps a later
restore from being stuck. Only a panic that began inside it counts. A
registration made from a destructor while another panic unwinds runs its late
apply there and owes nothing, since a pass owed for nothing would mark a
restore completed that never came and clear every undo history (S10). A panic
inside that late apply aborts, as any panic does while another unwinds.

**Alternatives.** The alternative was to owe a pass whenever one ended during a
panic, which clears every history after such a registration.

[History](decision-history.md#d81-a-registration-made-while-a-panic-unwinds)

### D82. When learn runs a target's own code

**Question and C++ Seam.** When do a restore and an unmap run a learn target's
own code? (L8, L9, D54, D71) Not checked against C++.

**Rust.** Last. A restore ends the arm, clears every mapping and held entry,
empties each target's staging without calling it, then decodes and inserts the
section's mappings, publishes the table and tells the session. Only then does
it close each open burst, which runs the target's `end`. An unmap removes the
mapping, empties its staging, publishes and tells the session before it closes
the burst, and closing a burst does not depend on the staging. So a target
whose `end` panics leaves no earlier mapping routing, in learn or on the audio
side, and learn stays usable.

**Alternatives.** The alternatives were to close the bursts first, which a
panicking `end` stops with the previous project's mappings in place, or to
clear first and close before publishing, which leaves the audio side routing a
table learn no longer lists.

[History](decision-history.md#d82-when-learn-runs-a-targets-own-code)

### D83. A control's drag and one-shot set

**Question and C++ Seam.** Do a page control's `onDrag` and `setValue` differ?
(B2) Not checked against C++.

**Rust.** Only in the gesture around them. `useParam` returns one function as
both: it limits the position to 0 to 1, shows it and sends a `set`.
`onDragStart` and `onDragEnd` put a drag's gesture around the sets made between
them, so a `setValue` during a drag joins the drag, and one outside a drag is a
one-shot set, whose gesture the native side opens (B2).

**Alternatives.** The alternative was two functions, which their names would let
drift apart.

[History](decision-history.md#d83-a-controls-drag-and-one-shot-set)

### D84. The saved block's two versions

**Question and C++ Seam.** Whose version does the saved block carry? (H1, H2,
D80) The C++ Seam wrote one, `seamStateVersion` (H1).

**Rust.** Two, each its own. `haptoStateVersion` is the version of Hapto's
frame, the shape Hapto gives `parameters`, `extra` and the keys a load keeps:
`STATE_VERSION`, at 1. `pluginStateVersion` is the plugin's own schema, the
version `with_migration` names (D80). A plugin with no migration is at 0, and a
block without the key reads as 0. A save always writes both, the plugin's at 0
too, so every block says what it holds, in this order: `haptoStateVersion`,
`pluginStateVersion`, `parameters`, `extra`, then the kept keys in key order
(H1).

A block from a newer build loads what this build reads. Each version saves back
as the higher of the block's and this build's, on its own, so neither lifts the
other, and the keys a load keeps are kept as before (D80). A frame version that
is missing, not a whole number or below 1 makes the block unrecognised, and so
does a plugin version that is there but not a whole number from 0 (H2). Hapto
would migrate its own frame first, and the plugin's migration after it; the
frame has had one shape, so only the plugin's runs, when the block's plugin
version is below the plugin's.

**Alternatives.** The alternatives were one number for both, which Hapto could
never raise for its own frame, and a plugin version left out at 0, which a
reader would have to know means 0.

[History](decision-history.md#d84-the-saved-blocks-two-versions)

### D85. A migration that cannot upgrade a block

**Question and C++ Seam.** How does a migration say it cannot upgrade a block?
(D80) Not checked against C++.

**Rust.** `migrate` returns `Result<(), Box<dyn Error + Send + Sync>>`, so it
can use `?` on any error, and give text with `.into()`. The load then fails with
`LoadError::MigrationFailed`, which holds the reason and returns it as its
`source`, and changes nothing. So `LoadError` is neither `Copy` nor `PartialEq`,
and a test matches on its variant. Each exporter answers the host as it did for
any failed load, and writes the reason on a line, once per instance (D66).

**Alternatives.** The alternatives were a closure generic over its error type,
which neither `Ok(())` nor `?` lets the compiler infer, so every migration would
name its error type, and the `bool` it returned before, which dropped the
reason.

[History](decision-history.md#d85-a-migration-that-cannot-upgrade-a-block)

### D86. The AU codes

**Question and C++ Seam.** How does `PluginInfo` hold the AU codes? (D64) Not
applicable: the C++ Seam's plugins were JUCE's, whose build names them
`PLUGIN_CODE` and `PLUGIN_MANUFACTURER_CODE`.

**Rust.** `PluginInfo::au_codes` is one `AuCodes`, whose `subtype` and
`manufacturer` fields are four bytes each, so a plugin that swapped them says so
where it writes them. The JUCE adapter's settings take the subtype as JUCE's
plugin code and the manufacturer as its manufacturer code (D64).

**Alternatives.** The alternatives were two fields on `PluginInfo`, which split
one identity across the struct, and the pair `([u8; 4], [u8; 4])` it was, whose
order nothing checked.

[History](decision-history.md#d86-the-au-codes)

### D87. The main bus in `ProcessSetup`

**Question and C++ Seam.** How does `ProcessSetup` give the main bus? (D58)
JUCE's `prepareToPlay` took the rate and the block size; the channel counts came
from the processor's buses.

**Rust.** As one `layout: Width`, the width the host chose among those the
processor's layout runs at (D112), which every exporter checks before it
activates. The C interface's
`HaptoLayout` and `hapto.h` are unchanged: only the Rust type is.
`ProcessSetup` is made with `new`, which leaves no room for MIDI until a
processor sets it, and is non-exhaustive, so the buses beyond the main one
can join it without breaking a caller.

**Alternatives.** The alternative was the two counts, `inputs` and `outputs`, it
had, which a processor put back together by hand.

[History](decision-history.md#d87-the-main-bus-in-processsetup)

### D88. A call a test host was refused

**Question and C++ Seam.** What does a test host answer for a call the plugin
refused? (D60) Not applicable.

**Rust.** `Result<(), Refused>`, for every call the plugin can refuse.
`hapto_host::vst3::Refused` carries the `tresult` the plugin answered and names
it when shown; `hapto_host::cabi::Refused` stands for the C interface's `false`,
which carries nothing more. `hapto_host::au::Refused` carries the status that
the component or AudioToolbox returned, and names it when shown. A test then
pins the exact answer, or uses `?`.
`save` answers `Result<Vec<u8>, Refused>` too, so the VST3 host's carries the
`tresult` `getState` answered. A lookup (`parameter`, `text`, `parse`) answers
`Option`.

**Alternatives.** The alternatives were the `bool` each returned, which mirrored
the `tresult` as a C++ host would, and one `Refused` for both hosts, whose
variants each host would only half use.

[History](decision-history.md#d88-a-call-a-test-host-was-refused)

### D89. How plugin code names a parameter

**Question and C++ Seam.** How does plugin code name a parameter and read its
value? (P1, P10) Not applicable: the C++ Seam's plugins were JUCE's, and read
their parameters through JUCE.

**Rust.** Plugin code holds a parameter as a typed parameter: `Float` for a
continuous one, `Bool`, or `Choice<E>` for an enum `E` that implements
`Choices`, whose `LABELS` the declaration takes as `Kind::Choice(E::LABELS)`.
Each carries its store: the parameter's one cell, which its set shares, with
the value word and the change count first and the id and declaration behind
them. `get` is one atomic load and a decode. It names no set and has no path
that panics; for a choice it calls `Choices::from_index` on a saturated index,
and that must be total too.

A parameter is `Clone`, and a clone is the same parameter: equality is the
store's identity, not the value. It is not `Copy`, since the last drop frees
the store, so its drop is checked against the audio-thread mark (D67).

`ParamSet::bind` makes one from a key, once, when the plugin is built. It
refuses with a `BindError` that names the key when nothing is declared under
it, when the declaration is another kind, and when a choice's labels are not
`E::LABELS`. Nothing is checked after that. A parameter's `id()` is its place
in the set, by which every call that takes a `ParamId` names it, and `value`
on the set and its handles takes a `ParamId` and returns the stored `f32`.
`UiParams::write` takes a typed parameter, by reference, with a value of its
type, or a `ParamId` with an `f32`, through one sealed trait. It refuses a
parameter of another set: `false`, and a debug assertion. Declaring a
parameter with a typed declaration hands it back (D90); `bind` serves a plain
table of `ParamDecl`s.

A processor asks once per block whether any of a group of parameters moved
with `Changes`, which holds a stamp and no parameter. The members come with
each call, as `moved([&gain, &mode])`, and may be of different kinds. The
stamp is the sum of their change counts and a mix of their stores' serials,
numbers no two stores share in a process. So a call about other parameters
than the last answers true, short of a collision in the mix, which is chance,
about once in 2^64. The check is a load per member and a compare.

**Alternatives.** The alternatives were the id it was, looked up by string
behind `expect` and decoded with a threshold per kind in every plugin; a handle
that is an index into its set, which is read against that set, reads another
parameter or panics when paired with another set, and cannot exist before its
set does; typed reads under names of their own beside the untyped ones, which
doubled the API; a `Changes` that holds its members, which ties it to one
group's size; and a group check over a boxed list of ids, which puts a pointer
to follow on the audio thread.

[History](decision-history.md#d89-how-plugin-code-names-a-parameter)

### D90. How a plugin declares its parameters

**Question and C++ Seam.** How does a plugin declare its parameters and come
to hold them as typed parameters? (P1, P10, D89) Not applicable: the C++
Seam's plugins declared JUCE's parameters.

**Rust.** In one function that returns them. A struct of parameters
implements `Params`, whose `declare(p: &mut Declarer) -> Self` adds each
parameter and keeps what it is handed: `p.add(FloatDecl::new("gain", "Gain",
-60.0..=12.0, 0.0).with_step(0.1))` is a `Float`. A declaration is typed, and
its type is the kind: `FloatDecl` makes a `Float`, `BoolDecl` a `Bool`, and
`ChoiceDecl<E>` a `Choice<E>` whose labels are `E::LABELS` and whose default
is an `E`. A field of another kind does not compile, and only a `BoolDecl`
can be the bypass. A struct may hold another and call its `declare`; `()` is
the struct of a plugin with none. `ParamSet::declare::<P>()` runs `declare`
and freezes the set.

`add` makes the parameter's store there and then. Its id, its place in the
order hosts list parameters, is fixed when the set is frozen, as a table's
is (P10), since the set orders parameters by group. Asking for it inside
`declare` is a contract panic.

A mistake is a compile error on the author's own line where it can be. Each
typed declaration has a `const fn checked` that panics on the rules one
declaration can break alone: the key's, the group's, the labels', the
range's, and a float's default inside its range. In a named `const` that
fails `cargo check`; an inline `const { }` block fails only when code is
generated. Those rules are written once, as `const fn`s, and
`ParamSetBuilder::add` and `Declarer::add` call the same ones. What only the
whole set shows (a key, group name or host id another parameter has, a
second bypass) is one `DeclError` when the set is built. `declare` returns
no `Result`: the declarer keeps the first refusal and goes on, handing back
parameters with stores of their own and in no set, and `ParamSet::declare`
returns the refusal and drops what `declare` returned.

A typed declaration refuses a default outside its range, and a choice's
default past its labels, with `DeclError::DefaultOutsideRange`; a
`ParamDecl` still snaps its default.

The table path stays: `ParamDecl`, `Kind`, `ParamSetBuilder` and
`ParamSet::from_decls` keep their signatures and the rules they apply, and
`Declarer::extend` declares a table, for a test plugin or one whose
parameters come from data. A plugin names its struct as `Plugin::Params`,
and Hapto declares it when it builds an instance (D91). Since
the builder shares the typed declarations' rules, it applies the ones a row
breaks on its own before the ones only the rows before it show, so a row
that breaks two rules is refused for the one of its own: a repeated key
whose choice has one label is `TooFewChoices`, not `DuplicateKey`.

**Alternatives.** The alternatives were a table of `ParamDecl`s beside typed
fields bound by key, which writes each parameter four times (a key, a row, a
field and a bind) and says its kind twice; typed constants gathered in a list
and bound, which cannot be gathered without naming each one again, since a
`const` must state its type and a `const fn` cannot call a trait method; a
`Result` from `declare`, which every plugin would pass on; an id fixed when a
parameter is added, which a parameter that carries its store does not need;
and a typed declaration that snaps its default as a table row does, which
hides a typo.

[History](decision-history.md#d90-how-a-plugin-declares-its-parameters)

### D91. Who builds a plugin's parts

**Question and C++ Seam.** Who builds a plugin's parameter set, session and
saved state, and how does the plugin get them? (D51, D52, D53, D90) Not
applicable: the C++ Seam's plugins built them in their own constructors, as a
JUCE `AudioProcessor` does.

**Rust.** Hapto does, once per instance, and moves them into the plugin.
`Plugin::Params` names the struct that declares the parameters a host is shown
(D90). An exporter calls `Parts::for_plugin::<P>()`, which declares the set
with `ParamSet::declare`, makes the session and the saved state over it,
attaching the plugin's migration (D80), and hands `Plugin::new` the parameters
and the `Parts`. The exporter keeps the set and the saved state, which are
`Send + Sync` (D51). A declaration refused fails the build: the exporter writes
a line with the plugin's name and the reason, then panics inside its guard, so
the host is refused the instance as for a panic in `new` (D60, D75).
`juce_settings` reads the keys from a set declared the same way.

The plugin owns its `Parts`. They hold the main thread's handles: the set's
and the session's UI handles, and undo's history and learn once the plugin
turns them on with `undo` and `midi_learn`. So a plugin that keeps them is not
`Send`, and one that must be drops them and keeps its parameters, as the
example EQ does. Learn sits in a shared cell inside the parts, since the
session holds it as a participant; `Parts::learn` lends it, and plugin code
never names `Rc` or `RefCell`. `midi_learn` panics for a plugin that declares
no MIDI input, since no controller would reach learn, and for learn turned on
twice; `undo` panics while a history the plugin made itself is alive. Neither
returns a `Result` (D95).

Hapto ticks the parts, just before each `Plugin::idle`, so a plugin never
does, and `idle` holds only the plugin's own work. Before `Plugin::new` takes
the parts, the engine makes a `Driver` from them, and the driver keeps what the
tick needs for the instance's life. So a plugin keeps its parts only if it
calls them after `new`, and Hapto ticks the parts of a plugin that drops them.
`Driver::tick` runs in
the one order that works: learn's poll, so a mapping it commits reaches the
same tick's save; the session's tick, which applies a restore (D13); the
history's (D20); then the capture of the saved plain values (D92). It holds
nothing of the parts while the session's tick runs, so a participant may reach
back into them from its apply; learn is held while it polls, as before. When
nothing changed it allocates nothing
and does no work that grows with the number of parameters. `idle` then sees a
restore applied and a learned mapping committed. Both run inside the plugin's
borrow, so a tick that meets the plugin busy in one of its calls runs neither.
The driver is not `Send`, and nor are the editor's parts (D100), so the
engine keeps them, beside the timer, only for a plugin bound to its thread, and
a plugin that is `Send` holds no parts. A test
with no host makes a `Driver` from the parts and ticks through it.

A `Send` plugin that the C interface binds to no thread has no driver, so
nothing would tick parts that it dropped. When those parts have work for a
tick, which is learn or undo turned on, a saved value, or a parameter made at
run time, the C interface refuses the instance as it is created. The exporter
writes a line with the plugin's name that tells the author to keep the `Parts`
in a field, then panics inside its guard, as for a refused declaration.
Keeping them makes the plugin not `Send`, so the interface binds it to its
creating thread, where its parts are ticked.

`cabi::TestHost::new` binds every plugin to its thread, so a test made with it
never meets the refusal. `cabi_test_host!` makes the test host from the table
that `export_cabi!` answers for the plugin's type. The plugin test that
`cargo hapto init` writes makes one instance with it, and so does the
`juce_settings` test that `cargo hapto juce` writes, so a refused plugin fails
a test of its own before it fails to load in a host.

An activation ticks the parts too, before `Plugin::activate` and inside the same
borrow of the plugin. A host may load a project and activate with no tick
between, and render at once; the standalone app does so at every start. A load
writes the listed parameters itself and only stores the rest (D13, D96), so
without this tick the processor would be built from the session before the load.
What it reads each block, a parameter made at run time or learn's mappings,
would catch up at the first tick; what the plugin read as it activated, a
participant's section or a saved value, only at the next activation. It is the
parts' tick alone, in `Driver::tick`'s one order. `Plugin::idle` does not run,
and the host, which is inside its own call, is told nothing: what the tick
captured is told at the next one, and a load is no change to tell there either
(D108). It runs at every activation, a rebuild while active included, and costs
what any tick costs when nothing changed. A panic in it, from plugin code it
runs such as a saved value's serialisation, counts as a fault and the activation
goes on from what the tick reached, so a bug there costs the rest of one tick,
as at an idle, and not the activation. Learn borrowed then is the one exception,
below. A panic in the plugin's `deactivate`, as an activation while active hands
back the processor that it replaces, counts as a fault in the same way, and the
activation goes on and builds the new one (D163). A
participant that is busy then, held by an editor's code that reached the host,
keeps its section owed as at any tick: the processor is built from what it held,
the load's parameters made at run time wait with it, and the next tick applies
the load. An engine bound to no thread holds no driver, so nothing is ticked
there.

Open: a load made while the plugin is active reaches a running processor only
through what it reads each block: the listed parameters at once, a parameter
made at run time and learn's mappings at the next tick. What the plugin read as
it activated keeps the session from before the load until the next activation,
since nothing yet crosses to a processor that is running (D96).

To confirm, the choices made beyond the owner's for the tick at an activation:
that it is the parts' tick alone, that it runs at every activation and not
only when a load is owed, and that a load while active is left as it is.

To confirm, the choices made beyond the owner's for the parts that the driver
keeps:

- the run-time `Maker` and the editor's parts linked to the parts weakly,
  because learn, which the parts own, may own a target that keeps either one,
  and a strong link would then keep the parts alive for good
- what counts as work for the C interface's refusal: learn or undo turned on,
  a saved value, or a parameter made at run time

Hapto runs learn's audio side too, so a plugin's processor never does. At each
activation, after `Plugin::activate` returns and inside the plugin's borrow,
the engine takes a fresh one through `Driver::learn_audio` (D50) and keeps it
beside the processor: it goes to the audio thread with the processor and
comes back with it, so it is never dropped there. Each block runs it once,
over the whole block's MIDI, after the host's automation lands and before the
first piece. The processor then reads learned writes in the block their
controller arrived in, and learn counts a host's blocks, which times its wait
for the second half of a 14-bit pair. In a block that plays in pieces, a
controller in a later piece applies from the block's start, as the host's
automation does. A plugin with learn off has none. Learn
borrowed at an activation panics twice: at the
tick's poll, which is contained and counted, and at the take, inside the
exporter's guard, so the activation fails, with two faults, rather than going
on without learn. `Parts` hands out no audio side. `Parts::learn` still lends
`Learn`, whose `replace_audio` would retire the engine's; its doc says so. A
test with no host takes one through its `Driver` and runs it before each
block it hands the processor.

**Alternatives.** The alternatives were each plugin building its parts and
handing the saved state back through a getter, `Plugin::saved`, which wrote
the same construction in every plugin and tied nothing to the table the trait
named; and the engine owning the parts and ticking them, lending them to each
call. Through the C interface a `Send` plugin's calls may arrive on different
threads, and a clone of a handle the plugin kept on the first would then be
used on another, so that is unsound. So the plugin keeps the parts' handles,
and the engine keeps what the tick needs. It keeps that for a plugin bound to
its thread alone, and reaches it on that thread.

A driver that held what the tick needs weakly was built first and left. A
plugin that dropped its parts, or kept them in no field, lost learn, undo and
its saved values with no error, so every plugin that turned them on kept a
field that it never read. For a `Send` plugin through the C interface whose
dropped parts have work, the alternatives to the refusal were binding its
engine to the creating thread, which changes the threads a host may call on
with no error, leaving its state unticked with no error, and leaving it
unticked with a fault of the instance, which loads a plugin whose learn, undo
and saved values don't work.

For a load made before an activation, the alternatives were the whole tick at
the activation, which would call the host from inside its own `setActive` or
`activate` and run plugin code that may call it there too; applying at the
load while no processor is built, which a load cannot do, since it arrives on
any thread but audio and the participants live on the main thread; and a call
that runs the owed pass alone, which would leave the load's parameters made at
run time and learn's mappings to a later step, in a second order beside the
one `Driver::tick` keeps.

The plugin calling `Parts::tick` from `idle`, with the engine reporting, once,
a plugin that kept its parts and let an idle pass without the call, was built
first and left. A forgotten call lost a project's session on load with no sign
but a line in a host's log, a plugin's own tests never saw it, and every
plugin repeated a call into the framework's share of the work. The tick
returning what learn committed was left with it: nothing read it, and a plugin
asks learn for the mapping. A signal that learn committed a mapping comes back
with the page, whose context menu learns and clears a mapping; it decides
between a hook on `Plugin` and a change count on learn that the page polls.

The processor holding learn's audio side and running it at the top of its
`process`, from `Parts::learn_audio` in `activate`, was built first and left
for the same reason as the plugin's tick: a forgotten call learned nothing,
and a call made after the parameters were read heard learned writes a block
late, and neither gave any sign. Running it once per piece, where the
processor's call had sat, was left too: the host's automation lands once per
block, and learn would have counted pieces as blocks.

[History](decision-history.md#d91-who-builds-a-plugins-parts)

### D92. When a saved plain value is captured

**Question and C++ Seam.** When does a plain value saved through
`Parts::saved_value` reach the session, and how does Hapto know it moved? (D44,
D91)
The C++ Seam had no such call: each owner of saved state was a participant
that told the registry of each change itself, as a participant a plugin writes
by hand still does (D44).

**Rust.** At the tick. `Parts::saved_value` makes the value, starting at the
default it is given, and registers a participant Hapto owns for it: it captures
the value as JSON through serde, and applies a restored section, or the same
default for a project without the key, so a new instance and an older project
start alike.
`Driver::tick` ends with `Parts::sync`, which compares each saved value's change
count with the count it last saw, one atomic load, and captures the value when
it moved. When the newest write was the value's own apply, the session's apply
pass captured it as it applied, so `sync` notes the count and captures nothing:
a load is captured once. A write another participant's apply makes after it is
a restore's too, and is captured as any other write. So a save between a
change and the next tick, about 16 ms, holds the value from before the change,
and `sync` captures at once for a caller that cannot wait; a parameter is
never stale this way. The
whole value is captured whenever it moved, so large state saves under several
keys. A section serde cannot read as the value's type fails its apply, as any
participant's does (D14). A value serde cannot write as JSON fails a debug
assertion where it is captured; a release build saves nothing under its key.

**Alternatives.** The alternatives were capturing at each write, which needs
the value to know what saves it, so a type of its own for the author to hold;
and a participant written by hand, as the example gain had, which calls
`Registration::changed` after every write, undo and redo included, and holds
the old value for good where one call is forgotten. The call was first
`Parts::save(key, &value, default)`, over a value the plugin made: the default
was written twice, as the value's start and as what a project without the key
loads, and nothing made the two agree. Keeping it beside `saved_value` would
have left that trap for whoever used it, and nothing needs it: a value is a
shared handle, cloned to another owner; a default that differs on purpose, so
an older project keeps its behaviour, is what `Plugin::migrate` is for; and
anything else is a participant written by hand. `save` without its default was
the other form left: two calls still, and a value written before the call
would load that write for a project without the key.

[History](decision-history.md#d92-when-a-saved-plain-value-is-captured)

### D93. A derive that writes `declare`

**Question and C++ Seam.** How does a plugin declare a struct of parameters
without writing `declare`, and where is a mistake in it reported? (D90) Not
applicable: the C++ Seam's plugins declared JUCE's parameters.

**Rust.** `#[derive(Params)]` writes the `Params` impl a person would write:
one `declare` that adds each marked field's declaration, in field order, and
returns the struct. Nothing else is generated, so a derived struct may hold one
written by hand and the other way round. Inside a field's `#[param(...)]` mark,
the leading items are the arguments of the declaration's `new`, as written;
`name = value` is its `with_name(value)`; a lone lowercase word is its
`as_word()`. `true` and `false` are values, and a constant is written in
capitals. An argument after an option is the derive's own error, and so is an
option or a flag no declaration has, which it names with the ones there are; an
option or a flag the field's kind lacks is the compiler's "no method" error.

The kind is the field's type: the sealed `Declared` trait gives `Float` its
`FloatDecl`, `Bool` its `BoolDecl` and `Choice<E>` its `ChoiceDecl<E>`, and the
derive names the declaration through it, never through the type's name, so a
type alias works. A field with no mark is a struct of parameters and declares
itself through its own `Params`.

Each declaration is a named constant, in a block of its own, that ends in
`checked`, so a key, a range or a label no parameter could have fails a plain
`cargo check` (D90), and one more constant per field refuses a key an earlier
field of the struct has. Each generated token carries the span of what it came
from, so every error lands on the author's mark or field. A key two structs
share is refused when the set is built, as by hand.

An enum, a union, a tuple or unit struct and a generic struct are refused.
Arrays, optional parameters and pools are written by hand: the example gain
derives its parameters, and the example EQ writes `declare` itself, since its
bands come from a table. The derive lives in `hapto-macros`, a proc-macro crate,
and `hapto-params` re-exports it under its `derive` feature, off by default, so
the core still builds without a proc-macro.

**Alternatives.** The alternatives were a `params!` table macro, whose body
rustfmt leaves alone and which reports an unknown kind badly; an inline `const
{ }` block per declaration, which `cargo check` does not evaluate; matching on
the field's type name, which a type alias defeats; splitting the mark at its
commas, which breaks an argument with a comma inside generic brackets; and
leaving a misspelt option to the compiler, whose hint names the method,
`with_step`, where the mark wants `step`.

[History](decision-history.md#d93-a-derive-that-writes-declare)

### D94. A derive that writes `Choices`

**Question and C++ Seam.** How does a plugin name a choice's values without
writing `Choices` by hand, and what does the derive refuse? (D89, D93) Not
applicable: the C++ Seam's choices were JUCE's string arrays.

**Rust.** `#[derive(Choices)]` writes the `Choices` impl a person would
write, from the enum alone: `LABELS`, and `from_index` and `index` as matches,
all three in the order of the variants, so the three cannot drift apart as
they can by hand. A variant's label is its name, unless a `#[choice("...")]`
mark on it gives one. A label is shown and never saved, so renaming a variant
changes only what a host shows. `from_index` gives the last variant for an
index past the end.

A discriminant the author writes must equal the variant's position: a choice
is saved as its index, every hand-written impl used `self as usize`, and the
derive must never disagree with the cast silently. One constant per written
discriminant, spanned on it, compares the two, so moving or inserting a
numbered variant fails `cargo check` there. An enum whose discriminants mean
something else writes `Choices` by hand. Each label is checked once, by a
constant spanned on its mark, or on the variant's name when that is the
label, that applies the rules a choice's declaration applies to one label
among the earlier ones (D90). So a bad label is refused on itself, where the
enum is declared, and not on each declaration over it. A struct, a union, a
generic enum, an enum of fewer than two variants, a variant with fields, a
second mark on a variant, a mark that is not one string and a mark on the enum
itself are the derive's own errors.

The derive cannot keep a saved project right when the order changes: the
order of the variants is the save format. Its doc and the guide say so. A
variant added at the end keeps saved projects right but moves every host
position; a variant moved or inserted needs a higher `SCHEMA_VERSION` and a
`migrate`. It lives in `hapto-macros` beside `Params`' derive and is
re-exported under the same feature. The `Choices` trait's own example stays
hand-written, where the contract is shown, and builds without the feature.

**Alternatives.** The alternatives were a mark required on every variant,
which writes each label twice for the common case where the name is the
label; a written discriminant ignored, which lets the derive's index and the
enum's cast disagree unseen; and the labels checked only at each declaration
of a choice over the enum, which reports one mistake on every `#[param]` mark
that uses it, and never for an enum no declaration uses yet.

[History](decision-history.md#d94-a-derive-that-writes-choices)

### D95. Mistakes panic, failures return a `Result`

**Question and C++ Seam.** When does a call at the plugin boundary panic, and
when does it return a `Result`? (D90, D91) Not applicable: the C++ Seam's
plugins set up JUCE's parts in their own constructors.

**Rust.** A mistake fixed in the caller's source, such as a call made twice or
a switch turned on without what it needs, panics, with what to change in the
message. It shows the first time the code runs and never depends on a user's
data. A failure that can depend on data at run time, such as a key built from
a name or a block a host hands back, returns a `Result`. It is D90's rule for
declarations applied to setup: a mistake there is one error when the instance
is built, and plugin code has nothing to handle. A panic in `Plugin::new`
refuses the instance and writes its line, as a refused declaration does (D60,
D75).

Applied where the plugin's parts are set up: `Parts::undo` returns the
`History`, and panics while a history the plugin made over `Parts::ui` is
alive; a second call still returns the same history. `Parts::midi_learn`
returns nothing, and panics when learn's section key is taken, by learn turned
on twice or a participant the plugin registered, and for a plugin that
declares no MIDI input. `Parts::saved_value` keeps its `Result`, since its key
is a string a plugin may build at run time. The core crates keep their
signatures, `History::enroll` and `Learn::arm` among them: the rule is written
in `docs/style.md` for what comes next, and applied where the plugin boundary
already changed, not swept through the workspace.

**Alternatives.** The alternatives were a `Result` from every call, so each
call in `new` took an `expect` with a message the author had to invent for a
mistake in their own source, and the calls disagreed: `midi_learn` panicked
for a plugin with no MIDI input and returned an error for a taken key, `learn`
panicked while learn was off, and `undo` returned an error; and `Plugin::new`
returning a `Result`, so that each `expect` became a `?`. Every plugin would
then pay `Result` and `Ok`, most for calls that cannot fail, every `impl
Plugin` would break again, and refusing to build an instance on a run-time
failure, a missing file say, would become the easy path, with a host then
opening the user's project without the plugin.

[History](decision-history.md#d95-mistakes-panic-failures-return-a-result)

### D96. Parameters made at run time

**Question and C++ Seam.** How does a plugin make parameters while it runs,
and how are they saved, undone and learned? (D89, D90, D91) Not applicable:
the C++ Seam's parameters were JUCE's, all made with the processor.

**Rust.** From the same declarations as the listed ones:
`Parts::declare::<P>(scope)` hands back a `Params` struct's parameters, and
`Parts::add(scope, decl)` one. They are the same `Float`, `Bool` and
`Choice<E>`, hosted or not (D89), owned by whatever holds them. A tree of
instruments, articulations or groups has parameters at every node; a number
the DSP reads that no host should see is one made once in `Plugin::new`. There
is no private flag and no pool, and the list a host is shown stays frozen when
the instance is built. Declaring returns no `Result` (D95): a refused
declaration, a bypass, a key a struct declares twice and `Declarer::extend`
panic with what to change, and a struct the derive wrote was checked while
compiling.

Each is a cell of its own, in no set, holding its declaration. It carries the
number of the instance that made it, so another instance's `UiParams` and
learn refuse it as another set's listed parameter is refused, and a count of
the typed parameters that hold it, so learn, undo and the save can tell when
the plugin has let it go. Its `id()` panics in a debug build, saying to pass
the parameter itself: `UiParams::write`, `begin`, `is_open`, `shown`,
`would_change` and `Edit::write`, and learn's `arm`, `map`, `unmap`, `mapping`
and `key`, take a typed parameter, with a value of its type where they take
one. `Gesture::id` returns an `Option`. `watch`, `sync` and the set's reads
take only a `ParamId`, so none can be handed one.

A write through `UiParams` takes the path a listed parameter's takes, and
tells the host no gesture and no value: it leaves a mark, and the host is told
only that state it does not list changed (D108). Its gesture state lives only
while a gesture is open on it. A closed user gesture queues a record that
carries its store, numbered from the clock listed ones are, so a history
merges the two in order. Its
steps need no enrolment and are recorded whenever undo is on. An edit step
holds its parameter weakly, and replays as nothing once the plugin holds it no
longer. Learn takes one as `TargetId::RunTime`, an opaque `RunTimeId`, keeps
it while it is armed or mapped, and lets it go at the first poll after the
plugin did. The audio thread writes it through the store its table's route
holds, and a replaced table drops on the UI thread (D9). Nothing a tick does
grows with how many exist: learn's poll looks only at each one armed or
mapped.

A save writes them under `runTime`, after `parameters`, sorted by path: the
owner's scope and the key, `group/17/volume`. Each is `{"value": ...,
"learned": {...}}`, its value read at the save and written as `parameters`
writes one, its mapping in learn's saved form as the last tick captured it
(D92). Learn's own section leaves them out. The owner saves its structure only,
in a participant whose apply declares each owner again through a `Maker`. The
parameter declared last under a path is the one saved. A path taken from a
parameter the plugin still holds is a fault, unless a restore's apply takes it
from one not declared in an apply of the same pass, as a tree coming back does,
while the plugin still holds the tree it replaces. A save never
writes a block a load would refuse: the entries take the room the rest of the
block leaves, in path order, and one with no room is left out and a fault.

A load writes none of them on the host's thread, where the live ones are the
tree the load replaces, still playing. It holds the entries, counted against
the room it leaves `extra` with each value at its longest, and a declare under
a held path is born holding the value. Learn's restore clears every mapping,
those of parameters made at run time included. Once a pass of the session that
began after the load stored its sections has finished, the parts' tick, at an
idle or at an activation (D91), assigns the load in one step. Each one declared
before the load and still held takes the value held for its path, or its
default, as a restore: a parameter made once in `new`, or an owner a participant
kept. Every one still held takes the mapping held for its path, and one declared
before the load with none held is left unmapped. So the result does not depend
on whether the plugin's tree or learn applied first, or on where in a tick the
load landed, and no mapping is refused as full for one of the tree the load
replaced. Then the entries go; a save meanwhile writes them as loaded, and a
parameter declared since the load with the mapping held for its path. The
restore clock's stored count orders the pass against the load: the entries
record it after the load's parameter writes, and the session's store moves it
under the session's lock, where a pass reads it. Which parameters were declared
before the load is decided by a count of loads the saved state keeps under its
own lock, which each declare reads before the plugin's code runs, so a declare a
load lands inside counts as declared before it.

Handing an owner's audio half to the processor and back, and a page naming one
by its path, are not built.

To confirm, the choices made beyond the owner's: `TargetId` gains its variant
with no `non_exhaustive`, so the change breaks; `RunTimeId` is opaque; the
calls take a typed value; a declare is born holding through a lookup the
declarer owns, not a lifetime on `Declarer`; the last declare under a path
takes it over, with the fault and its exception; held entries are copied when
claimed and go after the pass, and a save writes them while they wait; the
room; the two fault kinds; the instance's number in the cell; values written
as `parameters` writes them; a mapping written in learn's saved form, whose
`target` repeats the entry's path; no test bound by wall time. Made while
building it: `begin` on another instance's parameter hands back, in a release
build, a gesture that writes nothing; and every call that names another
instance's parameter asserts in a debug build, not the write alone. Made when
the load's rule was fixed after review: "the same pass" in the fault's
exception is the same count of finished passes and the same count of loads, so
a pass a busy participant held open, followed by a second load, is two passes.

**Alternatives.** Saving each owner's parameters in its own section was built
first and failed: a section is captured only when its participant says it
changed, and an owner cannot see a learned write, an undo replay or a page's
write. A pool the plugin grows from, and a flag that keeps a listed parameter
from the host, were the first design; they made a set the author manages. A
declaration shared between cells needs either a `&'static`, which a choice's
default cannot be, or an interned `Arc` that every learned write would reach
through. A lifetime on `Declarer` would draw `rust_2018_idioms`' warning on
every `&mut Declarer` a `Params` impl names. A panic or a `Result` for a
shared path was left since the plugin's ids make the path, and ids from a
saved block are data: a panic would refuse a project, and no caller could act
on a `Result`. A load that writes the live ones on the host's thread was left
since it writes the tree that still plays: an old owner the block lacks would
go to its defaults, and one whose path the block names would take another
owner's values, both heard. A load's mappings were first made in three steps:
learn dropped the old tree's at the first tick that saw the load, each declare
mapped its parameter, and the pass's end mapped the rest. Against learn's
ceiling the result depended on whether the tree or learn registered first, and
a load stored in the tick after the first step kept the old tree's, so the new
ones, a listed one included, were refused as full. Whether a parameter was
declared before a load was read off the restore clock's stored count, which
the tick's own assignments move, so a declare a load landed inside counted as
declared after it.

[History](decision-history.md#d96-parameters-made-at-run-time)

### D97. A plugin's identity in its manifest

**Question and C++ Seam.** Where does a plugin write who it is? (D58, D86)
Not applicable: a JUCE plugin gives these facts to JUCE's build, as
`juce_add_plugin`'s arguments.

**Rust.** In the plugin crate's manifest. `hapto_host::manifest_info!`, under
the `manifest` feature, writes `PluginInfo` from the manifest of the crate it
is used in. `[package.metadata.hapto]` gives the facts a host's list, browser
and saved sessions know the plugin by: the `name`, the `vendor`, the vendor's
`url` and `email`, the `id`, the `vst3-class-id` written as a UUID, the
`au-codes` as a table of `subtype` and `manufacturer`, the `category` and the
`features`, the last two in kebab case. The package's own `version` and
`description` are the plugin's, so neither is written twice. The version must
be `major.minor.patch`, so one with a pre-release part is refused. What the
code relies on stays in Rust, beside it: the MIDI flags and, for a processor
in `AnyLayout`, the layouts (D112) are the macro's fields, written as a struct
literal's, so a field written in neither place is the compiler's error, and
one written in both is refused. Left out, `layouts` is empty, as a processor
in a typed layout needs it.

Cargo reads no `[package.metadata]` table, so the macro checks it while
compiling. It refuses a key the table does not take, a value of the wrong type
or form (a UUID, four printable ASCII characters, a known category or
feature) and a feature listed twice, every mistake at once and each with its
line in the manifest. The macro includes the manifest's text, so a change to
it builds the crate again. A `PluginInfo` written by hand still works, as the
rest of `hapto-host`'s doc examples write theirs.

The `vst3-class-id` is written as a UUID, and `PluginInfo::vst3_class_id`
holds its bytes in the order the UUID is written. The VST3 exporter lays them
out as each system's VST3 reads a class id, which on Windows is COM's order,
with the first three fields little-endian. So a host shows the same UUID on
every system, and a session saved on one finds the plugin on another.

Open: the JUCE adapter's settings are still written by compiling the plugin, in
its `juce_settings` test. With the identity in the manifest, a tool can read
most of them through `cargo metadata`, though not the MIDI flags or the
parameter keys the settings are checked against.

**Alternatives.** The alternatives were `PluginInfo` written in Rust alone,
where the version and description repeat the manifest's and drift from it,
and only a compiled plugin can say who it is; the whole of `PluginInfo` in the
manifest, which takes the layouts and the MIDI flags away from the code that
relies on them; and a build script in each plugin, which every plugin would
have to carry.

[History](decision-history.md#d97-a-plugins-identity-in-its-manifest)

### D98. A page write naming an unknown key

**Question and C++ Seam.** What does the native side do with a page's
`gestureBegin`, `set` or `gestureEnd` that names a key the plugin does not
list? (B2) Not checked against C++.

**Rust.** It drops the message unanswered and counts it in the dispatcher's
`Refusals` (`unknown_params`). No parameter has a state to answer with, and a
page built from the plugin's own generated parameter map never sends one, so
the count moving is a page out of step with its plugin. A message that does
not decode is dropped and counted the same way (`malformed`); neither panics.

**Alternatives.** The alternatives were a `reject`, which fails the whole page
for one stale control, and an answer of an empty state, which no type allows.

[History](decision-history.md#d98-a-page-write-naming-an-unknown-key)

### D99. A call across page sessions

**Question and C++ Seam.** What becomes of a page's call still running when a
new page session starts, since the new page counts its call ids from the start
and may wait on the same id? (B5) Not checked against C++.

**Rust.** Its answer is dropped. A call waits for the plugin's tick (D126), so
it can outlive the session that made it, and the command still runs. Each answer
carries the page session that made the call, and the dispatcher's tick posts it
only while that session is live, so a page never sees the answer to an earlier
page's call. A call whose answer the plugin's side never sends is answered with
an error, and so are an unknown name and arguments that do not fit. A command
that panics answers an error and is a fault of the instance.

**Alternatives.** The alternative, before D126, was a command that runs to its
end inside the call that made it, so that no call outlives its session. A
command then couldn't borrow the plugin.

[History](decision-history.md#d99-a-call-across-page-sessions)

### D100. A plugin's editor and its tick

**Question and C++ Seam.** How does a plugin hand out an editor for the
window a host makes, and what ticks it? (D53) The C++ Seam's editor was a
JUCE `AudioProcessorEditor` with its own timer.

**Rust.** `Plugin::editor` takes `parts: &EditorParts` and returns
`Option<Box<dyn Editor>>`, `None` by default, so a plugin with no editor writes
nothing and the host shows its own controls. `EditorParts` holds the plugin's
info and the handle that the editor writes the parameters through, whose writes
are a user's. The exporter makes them from the instance's `Parts` before it
hands the parts to `Plugin::new`, and keeps them for the instance's life, so
they still work after a plugin drops its parts. So a plugin keeps no `Parts` or
`ui()` method for its editor alone, and a plugin that is `Send` can have an
editor. The parts hold the parameter set's one UI handle, so
`ParamSet::take_ui` returns `None` while the instance lives in an exporter that
shows an editor. A plugin's own values for its editor stay on the plugin, which
`editor` borrows, and its commands are its own methods, which the editor calls
through its parts (D126). The editor's parts are made before `Plugin::new`
turns learn on, so they reach learn through a weak link. The engine's driver
keeps learn for the instance's life (D91), so the link holds while an editor
uses it (D134).
Hapto calls `Plugin::editor` each time a host asks for a view where one
can attach: on Windows, Linux and macOS (D101). `Editor` knows no
toolkit: `size`, read once; `open` with the host's window as a
`ParentWindow`, which implements `raw-window-handle`'s `HasWindowHandle` and
is lent to that call alone; `close`; `set_size` in logical pixels;
`set_scale`; and `tick`. It is not `Send`: every call and its drop are on the
plugin's main thread. The exporter tells it the size and scale the host gave
that it was not told yet: before an `open`, and while it is open.

No editor runs a timer of its own (D53): the instance's one main-thread tick
runs the parts, then `Plugin::idle`, then tells the host of the edits, then
ticks each open editor, so the editor shows what that tick changed. A tick
that finds the plugin busy runs none of them. A panic in an editor's tick is
a fault: that editor is closed, as a removal closes it, until the host
attaches its view again, and the editors after it still tick. The C
interface shows no editor.

**Alternatives.** The alternatives were an editor ticked by its own timer,
which D53 refused; a hook that names a toolkit, which would make a WebView
part of `hapto-host`; and an `Editor` that is `Send`, which no toolkit's
window is.
For the editor's handles, the alternative was a plugin that kept its `Parts`,
or a clone of their UI handle, and a `ui()` method for its editor, which every
plugin with an editor wrote, so that no such plugin was `Send`.

[History](decision-history.md#d100-a-plugins-editor-and-its-tick)

### D101. The VST3 editor view

**Question and C++ Seam.** What does the VST3 exporter's `IPlugView` keep
to? (D59, D60) JUCE's VST3 wrapper wrote the C++ Seam's.

**Rust.** `createView("editor")` asks the plugin for an editor on Windows,
Linux and macOS, and answers null for none and on any other platform. The
view (`vst3/view.rs`) keeps to these:

- **It holds its component.** A view keeps a reference to the component, as
  the SDK's own views do, so a host that releases the component first, or
  never removes the view, leaves nothing dangling: the instance lives until
  the view goes, and a view released while attached closes its editor first.
- **Main thread, guarded.** Every call runs inside the instance's panic guard
  and the main-thread rule: on another thread it is refused and counted. So
  does the view's release, which closes the editor, catches a panic in its
  `close` there, and then drops it inside the guard, so that a panic in the
  editor's `close`, in its drop or in both is a fault and never reaches the
  host.
- **`HWND`, X11 or `NSView`.** It attaches to a Windows window, on Linux to an
  X11 window and on macOS to an AppKit view, and declines every other
  platform type, so a host that offers a Wayland surface as well gives it an
  X11 window. On any other platform `createView` answers null without asking
  the plugin, so a host shows its own controls.
- **Sizes.** VST3 gives a view's size in the screen's pixels on Windows, and
  the editor's is logical, so the view converts with the scale from
  `IPlugViewContentScaleSupport`, 1 until the host gives one. The view is
  resizable and takes any size the host offers. A new scale while open asks
  the host's frame for the editor's size at that scale.
- **Calls inside calls.** A toolkit may run the message loop inside `open`, so
  the host's calls arrive inside it. The editor is never called while in a call:
  a tick passes it over, a size or scale is told when the call returns, and a
  removal closes it then. A call that may reach the host holds a reference to
  the view, so a host that releases the view from inside one cannot free it
  under the call. Freeing it as the call ends would free it under the call
  too, which Rust's aliasing rules forbid, so the view lets its editor, its
  frame and its component go then, and its own few bytes leak.
- **A failed open** answers `attached` with `kResultFalse` and is a fault of
  the instance; the first writes a line with the editor's reason. It leaves
  nothing shown in the host's window: what an editor made there and cannot
  remove, it hides, and that goes with the window. A panic in
  `open` is a fault too. The host and the audio go on, and the view may be
  attached again. An `attached` that follows a `removed` while the editor is
  still in a call, its `open`, its tick or its `close` among them, cannot
  open in the new window: it is a failed open too, with a line that says
  why, and the new window stays empty until the host attaches the view
  again. Open: keeping that window and opening the editor in it once the
  call returns, if a host is seen to do this.
- **Keys** are not handled through `onKeyDown`: an editor's own window takes
  its keys from the system.

On Linux the view attaches to the host's X11 window (D119). The host names its
platform type `X11EmbedWindowID`, and passes the window's id as the pointer's
value. X11 measures a window in pixels, as Windows does, so the sizes need no
other conversion. Using the id of a window that the host has destroyed raises
an X error, which can end the process, but Hapto sends no X request in the
host's process. Only the page's helper process sends them, and it traps the
error (D119).

On macOS the view attaches to the host's `NSView` (D120). The host names its
platform type `NSView` and passes the view as the pointer. The exporter
retains the view until the editor's `open` returns, so an editor that runs a
nested loop in its `open` never meets a freed view. VST3 measures a view in
points there, as AppKit does, and AppKit draws a point with as many pixels as
the display needs. So the view takes the host's sizes as the editor's logical
size, and refuses a scale from `IPlugViewContentScaleSupport`, as JUCE's does.

**Alternatives.** The alternatives were a view that does not hold its
component, with the engine closing views at its release, which leaves the
view's calls a dangling engine for a host that releases out of order; and a
second view refused while one lives, which a host that releases late would
meet as an editor that will not open.

[History](decision-history.md#d101-the-vst3-editor-view)

### D102. A page's files and a build without them

**Question and C++ Seam.** Where do a page's files come from in a plugin, and
what does a build without them do? (D26) The C++ Seam embedded the built page
through CMake (`SEAM_WEB_EMBED_PAGES`).

**Rust.** A plugin builds its page's files in, as `Asset`s, its path and its
`include_bytes!` each, and `hapto-webview` serves them over a scheme of the
editor's own (`hapto://localhost/`, which WebView2 reaches as
`http://hapto.localhost/`) with their content types, and 404 for any other
path. A debug build loads `HAPTO_PAGE_DEV_URL` instead when it is set (D26),
with or without the files built in, so a page is worked on before its first
build. A page with no files and no dev server makes no editor.

A plugin's build script calls `hapto_build::embed_page()`, which lists every
file in the crate's `page/dist` in a file in `OUT_DIR` and gives that file's
path to the compiler in a variable. `hapto_webview::include_page!()` includes
the list as the `Asset`s. So the page's build names its files as it likes, such
as Vite's names, which carry a hash of each file's content.
`hapto_webview::page!(parts)` makes the plugin's `Page` from the editor's parts
and those files. The editor's scheme
decodes a request's escapes before it looks a file up, so a name with a space or
a letter outside ASCII is served too. Files and folders whose names start with a
dot, such as `.DS_Store`, are left out, and so is a built page with no
`index.html`, which every build then warns of.

The script tells Cargo to watch `page/dist` and each folder below it, or the
`page` folder while `page/dist` is missing. Cargo looks through a watched folder
for any file newer than the last run, a new one included, so a file that the
page adds or changes is embedded with no clean, and so is a page built later. On
Windows, Cargo can miss a file deleted in a folder below the watched one, which
is why each folder is watched by its own path. A watched path that doesn't exist
would rerun the script and rebuild the crate on every command, which is why the
script watches `page` until the page is built. Without the page, and with no dev
server, the plugin offers no editor, so a host shows its own controls, and a
release build warns. It never shows a placeholder page, and Cargo never runs
Node. CI builds the gain's page in the page lane, so it can't rot unseen, and
`hapto-webview`'s own build script lists a page of two files, which
`include_page!`'s doc example embeds on every pull request. Open: no lane
compiles the gain with its own page embedded.

**Alternatives.** The alternatives were a placeholder page when the build
lacks one, which a user could ship by mistake, and a build script that runs
Node, which every Rust build would then need.

[History](decision-history.md#d102-a-pages-files-and-a-build-without-them)

### D103. The WebView's data folder

**Question and C++ Seam.** Where does the WebView keep its data? (D16) Not
applicable: the C++ Seam's WebView was JUCE's, which chose for it.

**Rust.** In the plugin's data folder, which `hapto_host::data_folder` returns
and the app's session folder (D110) shares. It is the plugin's own folder below
the user's data folder, named after the plugin's `PluginInfo::id`, with each
character other than an ASCII letter, a digit, `.`, `-` and `_` written as `_`.
The user's data folder is:

- Windows: `%LOCALAPPDATA%`.
- macOS: `~/Library/Application Support`.
- Linux and every other system: `$XDG_DATA_HOME`, or `~/.local/share` when
  that is unset or not absolute.

The WebView keeps its data in its engine's own folder there, `WebView2` on
Windows and `WebKitGTK` on Linux. On macOS the engine's folder is `WebKit`,
which only names the page's store. A reverse-DNS id, as `cargo hapto init`
writes, keeps every character. The editor makes the folder before the engine
starts. The user's presets are files in a `presets` folder beside the
engine's, in the plugin's data folder (D160).

On macOS WebKit writes nothing to the `WebKit` folder. Its path names a
WebKit data store, through a UUID made from the path, and WebKit keeps the
store inside the app that shows the page, so a page's storage is per host
(D120).

When the variable that names the user's data folder is unset or empty, the
WebView keeps its data below a fallback folder that the engine names, so the
editor still opens. On Windows and macOS that is the temporary folder, which
is the user's own. On Linux it is `$XDG_RUNTIME_DIR`, because every user
shares `/tmp`, and with no such folder the editor doesn't open. The app fails
then, so it never keeps a session where the system may delete it.

WebView2's default is beside the host's executable, which a host below
`Program Files` cannot write. Every instance of the plugin shares the folder,
and so one browser process. WebView2 needs instances that share a folder to
share its options, and the editor gives each the same.
On Linux the instances in one host's process share one WebKitGTK too, in one
helper process (D119).
Two processes that show the same plugin's page at once, such as two hosts or
the app beside a host, would each start a helper on the one folder, which
WebKitGTK doesn't support, and a page's storage could be lost. So a helper
locks the folder, and WebKitGTK's own processes keep the lock until the last
of them exits. A helper that can't lock it keeps its pages' data in a
temporary folder of its own, below `$XDG_RUNTIME_DIR`, or below the temporary
folder when that is unset, and those pages' storage lasts until they close.

A helper removes its temporary folder as it exits, but WebKitGTK's network
process may still write to the folder then, and a helper that is killed
leaves its folder behind. So each helper that makes a temporary folder first
removes those that no running helper uses, and ignores errors. It removes a
folder whose lock no process holds, and a folder without a lock file. A helper
makes its folder's lock file and locks it before the folder gets its name, and
deletes the file only as it removes the folder. So no running helper's folder
lacks the file, and a folder without one is a folder that its owner is
removing, or one whose removal stopped partway. The check opens a folder's
lock file without making it, because a file made in a folder that its owner is
removing would make that removal fail. Two removals of one folder can run at
once, because std's `remove_dir_all` skips an entry that the other removal
deleted first.

A temporary folder's name is `hapto-webview-` followed by the helper's
process id, the time in nanoseconds and a count. Only an entry with that whole
name counts, because when the user's data folder is unknown, a plugin's own
data folder is in the runtime folder too, named after the plugin's id. Below
the shared temporary folder, another user can make an entry with that name,
so only a folder that this user owns counts, and a symlink never does. The
check opens the lock file for writing, as its helper does, because on NFS,
Linux locks a file for one process alone only when that process has it open
for writing. The open doesn't follow a symlink or wait for a FIFO's reader,
and only a regular file counts as a lock.

To confirm, the choices made beyond the owners':

- a temporary folder without a lock file removed, rather than skipped. A
  skipped folder whose removal stopped partway would stay until the system
  clears the folder that holds it, as at logout or a restart
- an entry counted only when it has a temporary folder's whole name. The
  alternative was refusing a plugin id that starts with `hapto-webview-`.
  With the name match, a plugin whose id is a whole temporary name, such as
  `hapto-webview-1-2-3`, would still lose its data folder below the runtime
  folder
- only a folder that this user owns, and not a symlink, counted, and its lock
  file opened without following a symlink or waiting, and taken as a lock
  only when it is a regular file. The alternative was to lock the folder
  itself, opened as a folder without following a symlink, which would leave
  no folder without a lock

**Alternatives.** The alternatives were a folder per instance, which starts a
browser per instance, and one folder for every Hapto plugin, which ties their
browser options together.

[History](decision-history.md#d103-the-webviews-data-folder)

### D104. The WebView's messages and what it takes

**Question and C++ Seam.** How do the page's messages cross the WebView, and
what does the WebView take from the host? (D16, B1) The C++ Seam used JUCE's
WebView bridge.

**Rust.** The page posts each message as JSON text through
`window.ipc.postMessage`, which wry provides, and the editor hands it to the
dispatcher as it arrives. No message runs the plugin's code, because a call
waits for the plugin's tick (D126), so none arrives while the dispatcher handles
another. A command that runs a message loop of its own at the tick, such as a
file dialog's, gets the page's messages inside it, and they are handled then.
The dispatcher's messages reach the page,
in order, as a script that calls `window.__hapto.receive`, which the page's
`webviewTransport` installs. A panic inside a WebView callback, the IPC
handler's or the scheme's, is caught, since it would unwind into WebView2:
the message is dropped, and the file answered 500.
The WebView stays on the page:

- It cancels a navigation to any address but the page's, which is the
  embedded one or a debug build's dev server.
- It refuses a new window, which a link or a script may ask for. wry refuses
  one by default too.
- It drops a message from any other document.
- It takes a file dropped on it from outside to nothing, because WebView2
  would open the file in the page's place, such as a file that a user drags
  from a DAW's browser. Taking drops also turns off HTML drag and drop inside
  the page, because wry's handler replaces WebView2's.

The WebView takes no keyboard focus as it opens, so the host keeps it until
the page is clicked, and the page gives it back whenever nothing in it needs
keys (D107). It is made hidden and shown once it started: wry leaves
its window in the host's when the WebView fails to start, and hidden, that
window shows nothing until the host's goes. A release build turns off the
browser's context menu and its shortcuts, such as a reload; a debug build
keeps both, and its developer tools.

**Alternatives.** The alternative for the way back was WebView2's own message
channel, which needs a call `hapto-webview` could make only with `unsafe`.

[History](decision-history.md#d104-the-webviews-messages-and-what-it-takes)

### D105. The module stays loaded once an editor has opened

**Question and C++ Seam.** What keeps valid what an editor leaves with the
host, when the host unloads the module? (D59, D101) A toolkit may leave the
host something that points into the plugin's module: a window class, a
subclass, a hook, an object the system releases late. A host may unload the
module once its last instance is gone and load it again at another address,
and the system would then call code that is no longer mapped. The C++ Seam
left this to JUCE's VST3 wrapper.

**Rust.** Once any editor has opened, the plugin's module stays loaded until the
process ends. On Windows and Linux every `EditorSlot::open` makes the call that
pins it, after the checks that find the editor open already and before the
editor is told its size and scale or opened, so an open that fails or panics is
covered too: a toolkit may leave its window behind when its start-up fails. The
plugin makes the editor, and its size is read, earlier, at `createView`, with
the module not pinned, so `Editor` asks an editor to register nothing with the
system before then. The first call pins the module and every later one changes
nothing, so no flag records it. It is one call for every editor of every plugin,
and names no toolkit. The leaked timer's pin (D59) is the same call. On macOS
the call does nothing, because dyld never unloads an image that has
thread-local variables, and Rust's standard library gives every module some
(D120).

On Linux the call is a `dlopen` of the module's own file with `RTLD_NOLOAD` and
`RTLD_NODELETE`, which marks the loaded module never to unload. A run loop timer
that is detached rather than unregistered needs it too, since the host may still
hold the timer's handler. The page leaves nothing of its own, because GTK runs
in the page's helper process, and the close of a plugin's last page joins the
thread that reads from the helper.

On Linux the module also pins itself at the host's first call into it, through
`ModuleEntry` or `GetPluginFactory`, so there it never unloads. The first time a
thread asks Rust's standard library for its own handle (`std::thread::current`),
the library registers a destructor for it with the C library, which calls it
when the thread ends. Hapto asks on the host's threads, to check which thread a
call runs on, and the library does too when one of its channels blocks. A host
may unload the module before such a thread ends, as JUCE's hosts do after a
scan, and the destructor then runs code that is no longer mapped. pluginval
1.0.4 crashes that way as it exits, after it validates a module that isn't
pinned. The destructors of thread-local values are safe, because the C library
keeps a module loaded until they have run. Windows runs a module's thread
destructors through the module itself, and stops when the module is unloaded, so
there the module keeps its clean unload until an editor opens.

After `ExitDll` (`ModuleExit` on Linux) the host's next load gets the same
mapping, and `InitDll` (`ModuleEntry`) runs again with every static as it was
left. No static in Hapto assumes a fresh mapping: its counters only need to keep
counting, the fault counts are per process, the thread-locals are valid while
the module is mapped, and the timer's class is unregistered at `ExitDll` and
registered again by the next timer.

The cost is accepted: once an editor has opened, the plugin's file stays in use
until the host exits, so installing a new build means restarting the host. On
Linux the module stays loaded from the host's first call, and on macOS from its
load, so a host loads a new build only when it starts again. An install still
works while the host runs, because it renames the new file over the old one
(D109). A plugin whose editor never opens leaves nothing with the host and keeps
a clean unload. The pin does not cover another plugin in the same process that
registered a class of the same name and was then unloaded; only that plugin's
toolkit can. It cannot be tested in-process, since a test binary is never
unloaded.

**Alternatives.** The alternatives were pinning at load on Windows too, which
keeps the file in use even for a host that only scans the plugin, and gives up
the clean unload of a plugin whose editor never opens, which is safe there;
asking for no thread handle on the host's threads, which would keep a clean
unload on Linux but fails again as soon as any code asks for one there, the
standard library's own channels among them; pinning only for one toolkit's
editor, which needs an entry point into `hapto-host` for a crate that denies
`unsafe`, and leaves every other editor uncovered; and cleaning up what a
toolkit registered, which Hapto cannot know.

[History](decision-history.md#d105-the-module-stays-loaded-once-an-editor-has-opened)

### D106. Page-bound values

**Question and C++ Seam.** How does a page show and write plugin state that
is not a parameter, such as a name or a path, and hear when something else
changes it? (B1, B2, D99) Not checked against C++.

**Rust.** A value is a `Value<T>` bound for the page under a key, with
`BoundValues::value` in `hapto-bridge`, for any `T` serde writes and reads. A
plugin's editor binds the fields of the struct that `Plugin::VALUES` names
with `Page::values` in `hapto-webview`, each keyed by its name, and each `T`
implements `ts_rs::TS` too (D128).
The page reads it with `useValue(key)`, typed by the generated `Values` map
(D128), and the value crosses whole, as the JSON serde
writes for `T`. A value's key is its own: it never names a parameter.

- **The snapshot** carries every bound value, in the order the plugin bound
  them, beside the parameters.
- **Changes.** The dispatcher keeps, per value, the change count of the state
  it last posted. Each tick compares it with the value's count, one atomic
  load, and posts a `value` message for each that moved, whatever moved it:
  a load, undo, the plugin's own write or another surface. A tick with
  nothing moved allocates nothing.
- **Writes.** A `setValue` that decodes to `T` is stored through
  `Value::set`, the user's write, so undo records it where the plugin
  enrolled the value, with no gesture, as it does any plain value's: the
  writes between two ticks are one step, the latest winning. It is answered
  with the value's state, stored or not, as a `set` is, so a page whose write
  was not stored goes back to what the plugin holds. One that does not decode
  stores nothing; one that names a key nothing was bound under is dropped
  unanswered. Both are counted in `Refusals`.
- **Order.** A value is replaced whole and the transport keeps the order of
  messages, so the newest message is the value and none carries a revision
  number. Before the snapshot, the page's held queue keeps one write per key
  between two barriers, the latest, where the key's first write there was.
- **Text.** The dispatcher writes a value's JSON once, as text, straight
  from `T`, and the message that the page receives carries that text as it
  is. So an `f32` reaches the page as its own shortest text, such as
  `-23.4`, and an `f64` keeps its full precision. A struct's fields come in
  the order that it declares them, and a map's keys come in the order that
  it iterates them. A `HashMap`'s order can change whenever the map is
  rebuilt, even between two ticks, so a page that shows a map's entries in
  order needs a `BTreeMap`, an `IndexMap` or a sort of its own. Keys that are
  whole numbers are unaffected, because JavaScript lists them first, in
  numeric order. A `setValue` decodes through a `serde_json::Value`.
- **Other paths.** A command's result, a channel's message and an event
  cross as text too, so an `f32` reaches the page as the same text whichever
  path it takes, and `===` between two of them holds in the page.
  `hapto-host` writes a command's result where the command returns, and a
  channel's message where `Channel::send` sends it, each once, with
  `to_raw_value`. The text travels as a `Box<RawValue>` through the
  instance's mailbox and the editor's `Reply` to the bridge's `Answer::send`
  and `Channels::message`, which take text. `Dispatcher::event` takes any
  `Serialize` and writes it once itself. A command's result that serde can't
  write still fails its call with serde's reason, such a channel message
  still fails its send with `SendError::Encode`, and such an event's payload
  makes `Dispatcher::event` return an `EncodeError` and post nothing. These
  return an error because each has a caller that can handle it, and because
  whether serde can write a value can depend on the data, as a map keyed by
  pairs of numbers writes when it is empty and fails once it holds an entry.
  A bound value is written at the tick, which has no caller to return an
  error to, so one that serde can't write panics in a debug build and is
  `null` in a release build. `Driver::call` and `Driver::messages` read the
  text that the page receives back into a `serde_json::Value` with
  `serde_json`, so a test compares a result with `json!`. A whole number past
  2^53 stays exact there, though the page reads it as the nearest double.
- **Edge cases on the other paths.** Writing a command's result and a
  channel's message once, where they went through the tree, changes these:
  - A `u128` or an `i128` past 64 bits succeeds, and the page reads it as a
    double, where the tree failed with "number out of range".
  - A map keyed by `Option` encodes when no key is `None`, because
    `serde_json`'s writer takes `Some(key)` as the key, where the tree
    refused every `Option` key.
  - A `Serialize` impl that writes invalid JSON, such as two keys before a
    value, fails the call or the send with serde's reason, where the tree
    sent an object that it had repaired.
  - `Driver::call` and `Driver::messages` panic for text that `serde_json`
    can't read back, which is a value 128 levels deep or more, or a number
    outside an `f64`'s range.
  - Text that a plugin builds by hand, such as a `RawValue` that it read from
    a file, passes to the page as it is. So a number outside an `f64`'s
    range, such as `1e400`, reaches the page as `Infinity`. `to_raw_value`
    never writes one, because it writes a non-finite float as `null`.
- **`serde_json`'s features.** The docs of the text, its order and its
  equality assume that no crate in the build turns on `serde_json`'s
  `preserve_order` or `arbitrary_precision` feature, which Cargo would turn
  on for Hapto too. With `preserve_order`, a decoded message keeps an
  object's keys in the order of its text, where they come back sorted. With
  `arbitrary_precision`, two numbers are equal only when their texts are, so
  `-234e-1` no longer equals `-23.4`, and a page's `set` no longer decodes.
  No test runs under either feature. Open: whether Hapto refuses to build
  with them, or works with both.
- **Types.** `T` must be one serde can write as JSON: a map keyed by tuples
  is not, and a debug build panics with the reason when it reads the value,
  so the page gets no snapshot, where a release build sends null. A page's
  numbers are doubles, so a whole number past 2^53 changes when the page
  writes the value back; such a number crosses as a string.

A plugin that must check, refuse or change what the page writes keeps a
command for it: a bound value stores every write that decodes. A value that the
plugin's processor writes, such as a level, is bound too, and stores no write
from the page (D140). Open: a value dragged by a control, such as a slider on a
plain value, would record a step per tick the drag spans; gestures on a value
wait for a page control that needs one.

To confirm, the choices made beyond the owners' when a value's text came to
be written once:

- `serde_json`'s `RawValue` as the type of `ValueState::value`, rather than a
  type of Hapto's own. The bridge's API already shows `serde_json::Value`, and
  `RawValue` already holds only valid JSON. But `ValueState` needs an equality
  and a decode of its own, which each field that carries text would need
  again. A `JsonText` newtype would keep them in one place, could give authors
  a constructor without `serde_json`'s `raw_value` feature, and could change
  its representation without breaking the API again. Commands, channels and
  events now carry text too, so `NativeMessage` and `CallResult` need an
  equality of their own as well, and three more fields need the decode. The
  recommendation is to keep `RawValue` until the clean-up before the first
  tag, and to weigh `JsonText` then.
- an equality of two states that compares their values as JSON, and a decode
  that parses the value and writes its text again
- keeping `serde_json`'s check of the text that it has written
- a map's keys in the order that it iterates them, which for a `HashMap` can
  change
- a `u128` or `i128` past 64 bits, which the tree refused, written whole
- a command's result and a channel's message written as text in
  `hapto-host`, where their types are known, and carried as a
  `Box<RawValue>` through `Reply`, `Answer::send` and `Channels::message`,
  whose types change
- `Dispatcher::event` taking any `Serialize`, so a caller that passes
  `json!` still compiles, where `Answer::send` and `Channels::message` take
  text
- a command's result, a channel's message or an event's payload that serde
  can't write failing with an error, where a bound value, which has no caller
  at the tick, panics in a debug build and is `null` in a release build
- `Dispatcher::event` returning a new `EncodeError`, rather than
  `serde_json::Error`, and writing its payload even when no page listens, so
  that whether it fails doesn't depend on a page
- `Driver::call` and `Driver::messages` returning a `serde_json::Value` read
  back from the text, so an `f32` result equals the number of its shortest
  text, and a result 128 levels deep or more, or one that holds a number
  outside an `f64`'s range, panics
- two `NativeMessage`s equal when they are the same JSON, with each text that
  they carry compared on its own and the rest compared as the encoded
  message, and two `CallResult`s when their values are the same JSON, written
  by hand
- a whole number past 64 bits comparing as the nearest `f64` in those
  equalities, as the page reads it
- text built by hand passing to the page as it is, so a number outside an
  `f64`'s range reaches it as `Infinity`

**Alternatives.** The alternatives were a read command and a write command
per value, which tell the page of no change made elsewhere, so a load left
the page showing the old value; an event the plugin posts by hand after each
change, which every plugin would have to remember on every path that
writes; and a revisioned update, which a container changed in part needs and
a value replaced whole does not.

A value could cross as a `serde_json::Value`, which the message then writes
as text. That builds a tree of every value that changes at every tick, widens
every `f32` to an `f64`, so `-23.4` reaches the page as
`-23.399999618530273`, and sorts an object's keys. In a release build, a tick
that sends a frame of about 61 KB of meters and spectrum bands took about
250 µs and sent 150,415 bytes that way. As text it takes about 167 µs and
sends 61,033 bytes.

The text could skip `serde_json`'s check of what it has written, about 38 µs
of that tick, with `RawValue::from_string_unchecked`. But the check refuses
invalid JSON from a `Serialize` impl that breaks serde's contract, such as one
that writes two keys before a value, and unchecked text would carry it to the
page. Such an impl now gets a debug panic or a release `null`, where the tree
sent an object that it had repaired. The call is also `unsafe`, which the
workspace denies outside the boundary code.

A command's result, a channel's message and an event could have stayed on
the tree. The same `f32` then reached the page as `-23.4` from a bound value
and as `-23.399999618530273` from a command, so `===` between the two was
false. `Answer::send` and `Channels::message` could take any `Serialize` and
write the text in the bridge. But a result and a message reach them through
the instance's mailbox and the editor's `Reply`, which carry no type, so
`hapto-host` would write the text and the bridge would copy and check it
again, and a `send(Err(..))` would have to name a type for its value. A
`serde_json::Value` form could stay beside the text, such as a `Reply` method
for each. But the messages' fields change type anyway, so the change breaks
the API either way, and two forms would double it.

The equality of two messages could compare a whole number past 64 bits
exactly, by its text. But only tests compare messages, the page reads two
such numbers as the same double, and `Driver` reads them back as that double
too.

[History](decision-history.md#d106-page-bound-values)

### D107. The keyboard goes back to the host

**Question and C++ Seam.** How do keys reach the host while a page is in its
window? (D104) Once the page is clicked, WebView2 has the keyboard focus, in a
window of its own process, and the host's message loop sees no key until the
user clicks the host: in Cubase the space bar no longer starts the transport.
A native editor keeps the keys only where a control takes them, and passes
the rest to the host. The C++ Seam's WebView did nothing about it.

**Rust.** The page gives the keyboard back whenever nothing in it needs keys.

- **What needs keys** is the focused element: an `input` that takes typing
  and is not read-only, which is every type but range, checkbox, radio,
  button, submit, reset, color, file and image, a type the browser does not
  know reading as text; a `textarea` that is not read-only; editable
  content; a `select`, until a pick; and anything inside an element marked
  `data-hapto-keys`, a control of the author's own. A slider's arrow keys are
  the host's: a slider is dragged, and the host's arrow keys are worth more.
  So a control on `useControl` (D125) needs keys only while it has the focus
  from the keyboard, and not after a pointer presses it.
  In a field every key is the page's, a modifier shortcut included, so
  Ctrl+Z is the field's undo and Ctrl+S does not reach the host.
- **When.** The `@hapto/page` WebView transport installs a watcher that
  hears a pointer's release, a focus that left, and a key pressed while
  nothing holds the keyboard, in the capture phase. Each is decided in the
  next task, since a click on a field's label, or a control that makes and
  focuses a field on a click, moves the focus after the release: while the
  page has the keyboard (`document.hasFocus()`), no pointer is down and the
  focused element needs no keys, it sends one hand-back. A drag keeps the
  keyboard until its release. The key in the third case is dropped, its
  default prevented, so it presses no button and scrolls nothing; the keys
  after it are the host's.
- **The message** is one fixed text, `{"shell":"releaseKeys"}`, below the
  protocol: no protocol message has a `shell` tag, the protocol keeps its
  version, and the dispatcher never sees it. The transport posts it through
  `ipc` directly, never through the client, so it is not held for the
  snapshot. The editor gives the keyboard to the window the host gave it, but
  while one of the plugin's commands runs (`EditorParts::in_command`, D126) it
  drops the hand-back, since a dialog's message loop
  may have the keyboard then. A shared fixture pins the text on both sides.
  A transport with no host window sends nothing.
- **The next click** on the page takes the keyboard again, as WebView2 does.
  Escape is the control's: the package does nothing with it.

Where it differs from a native editor, in Cubase 16: a click on the host's
own windows while a field has the focus leaves the keyboard in the field, as
a native editor's field does; a drag of the plug-in window by its title
leaves it there too, where a native editor's field gives it up. The browser
tells the page of neither, and the native side would need the host's window
messages, which `hapto-webview` cannot read without `unsafe`. An open
`select` list is the same: a click on the host's windows leaves it open, with
the keyboard.

On Linux the keyboard follows the pointer, as D119 says.

A `select`'s pick is its `change`, so three ways out of one keep the keys
until the next click: Escape, a click away, and a pick of the option already
chosen. An arrow key on a closed `select` is a pick, so the keyboard goes back
after one step, except at the end of the list, where nothing changes. A page
that steps a `select` with the arrow keys marks it `data-hapto-keys`, and the
keyboard then goes back at the next click elsewhere on the page.

Open: a hand-back sent as the user clicks into a field may land after the
click and send the typing to the host, which needs the host's main thread
held up across two quick clicks. A field inside a shadow root or an
`iframe` reads as needing no keys; a page built of web components marks
them `data-hapto-keys`. On macOS the shell gives the keyboard back by making
the host's view the window's first responder again (D120).

**Alternatives.** The alternatives were keeping the focus with the page and
forwarding the keys it does not use, rebuilt as window messages to the host,
which needs `unsafe` in `hapto-webview` and gives a host keys it may not take
as real; WebView2's option for host keys, which wry cannot reach and which
works only where the host asks the view about a key before it acts; a
protocol message, which the dispatcher, knowing no window, could not act on,
and which the client would hold until the snapshot; and a command Hapto
registers, which waits in the same queue and answers a reply nobody reads.

[History](decision-history.md#d107-the-keyboard-goes-back-to-the-host)

### D108. The host is told of state it does not list

**Question and C++ Seam.** Is the host told when state it does not list
changed? (D1, D53, D92, D96) A host counts its project as changed from the
edits a plugin tells it, and those name listed parameters. A user who only
renames a label, learns a controller or moves a parameter made at run time
has changed what a save writes, and may close the project without being asked
to save. Not checked against C++.

**Rust.** Yes: a tick tells the host that such state changed, once, whatever
changed and however often since the last tick.

- **What counts** is a change the plugin or its user made to what a save
  writes, with no edit told for it:
  - A saved section: a capture a participant asked for with
    `Registration::changed`, or one a tick took for it, that the session kept
    and that differs from the section it replaced. A saved plain value (D92),
    learn's mappings of listed parameters and of its own targets, and a
    plugin's own participants are all sections.
  - An edit to a parameter made at run time (D96): a user's gesture, the
    plugin's own `Edit`, or an undo's replay, each of which tells the host of
    a listed parameter.
  - A learned mapping of a parameter made at run time, which is saved beside
    its value: the mappings a tick captured differ from the ones before.
- **What does not.** A load: neither the restore, nor the capture after an
  apply, nor the values and mappings a load assigns to parameters made at run
  time. A registration's first capture. A capture that saves what was saved
  already, or that is refused. A learned controller's write, which a host hears
  of a listed parameter only as an edit, while learn's relay is on (D144).
  Anything written to a listed parameter, since its edit or its sync (D1)
  reaches the host already.
- **A load drops what was not told before it.** It replaces the state, so a
  change that no tick had told yet is not told after it. Otherwise a plugin
  that changes anything as it is made would open every project as changed.
- **When.** At the end of a tick: after the parts' tick, which captures, and
  after `Plugin::idle`, and after the tick's edits and its restart. So a host
  that saves from inside the call saves the new state. It is taken only for a
  host to tell: with none linked, it waits for the tick after one is.
- **How.** VST3 asks the host's handler for `IComponentHandler2` and calls
  `setDirty(true)`; a host whose handler lacks it is told nothing, and that
  is no fault. The C interface calls the restart callback with
  `HAPTO_RESTART_STATE` alone, in a call of its own, after the call that
  carries the other flags, and the header promises so. The JUCE adapter
  passes it on as `updateHostDisplay` with `withNonParameterStateChanged`.
  The mark is taken as it is told, after the restart call, and each call to
  the host reads the link again: a host that released the instance inside
  the restart is not told, a load it made there drops the mark, and a
  handler it unlinked there leaves the change for the next one.
- **Not told either**, since none is a change the plugin reported: a
  parameter made at run time being declared, a registration's first
  capture, and a section a lowered budget drops. A tree of parameters made
  at run time reports a change to its structure through its own
  participant's `changed()`.

`HAPTO_ABI_VERSION` moved to 2 with the flag: the header gave an adapter no
rule for a flag it does not know, so an adapter built before it refuses a
plugin built after.

Through the JUCE adapter, JUCE 9's VST3 wrapper passes the change on as
`setDirty`, then a restart with no flags. Its AU wrapper does nothing with
it, so an AU host is told nothing through the adapter.

Open: no host has been seen to act on it; the run in Cubase renames the
gain's label and closes the project. Open: a plugin that writes unlisted
state as it is made tells a new instance changed once, before the project's
load in VST3, whose timer ticks from `initialize`; the gain writes nothing
then. Open: an edit to a parameter made at run time between a load and the
tick that assigns the load is told, though the load's value replaces it; a
saved value in that place is not. Open: a participant's apply that writes
another participant's saved value leaves that value differing from the
loaded block, and it is told as a change. Open: the JUCE adapter's line is
checked against JUCE's source, not in a host.

**Alternatives.** The alternatives were telling the host as each change is
made, before the tick captures it, where a host that saves at once saves the
state from before the change; counting every kept capture as a change, with
no comparison, which told the host one tick after every load that assigns a
learned mapping to a parameter made at run time, since learn reports that to
the session although its section does not hold it; and one flag on the
restart request, which in VST3 is a second call to the host made after a
call the host may have released the instance in.

[History](decision-history.md#d108-the-host-is-told-of-state-it-does-not-list)

### D109. The plugin author's command

**Question and C++ Seam.** What builds, bundles, checks and runs a plugin
crate outside this repository? (D27) Not checked against C++.

**Rust.** `cargo hapto`: `cargo-hapto`, a binary crate a plugin author
installs as a Cargo subcommand. It runs Cargo, npm, Node and the plugin's
standalone app as processes and
links no Hapto crate, so it serves any workspace, and the plugin's own
lockfile pins the crates it builds.

- **The plugin** is the crate `-p` names, else the plugin crate the command
  starts inside, else the workspace's only one. A plugin crate is a member
  that builds a `cdylib` and names the plugin in `[package.metadata.hapto]`;
  any other `-p` is refused with what it lacks.
- **The command line** is clap's, from one declaration per command, so each
  command's flags, its `--help` and its errors come from one place. A flag it
  does not know, one given twice or a value out of range is refused with the
  command's usage and exit code 2, as Cargo refuses its own.
- **The page's bindings**, `hapto.ts` in `src/generated/` in the page's
  folder, type the page by the plugin's code. They hold the parameter map,
  which follows its parameter declarations, its commands' and values' types,
  and the page's hooks (D126, D128). The
  command links no
  plugin, so it runs the plugin's standalone app with
  `--page-bindings <folder>`,
  alone, and the app writes the file from the plugin's own code into the
  folder and exits. So a crate with a page needs a standalone binary, and the
  command refuses one without it, with how to add one. The command builds the
  app in debug, runs it, puts the file's header above it, and writes the
  page's file only when it differs, creating its folder when the page has
  none. The header names the commands that write the file again, so the
  command writes it, not the app, which each plugin's lockfile pins at its own
  version. The app writes into a folder in Hapto's folder of the target folder,
  not the system's shared temporary folder, and the command removes it. In
  CI, where `CI` is set and not empty, the command checks the file instead,
  since a pipeline that rewrote it would pass whatever the plugin
  declares. The command keeps a copy of the argument's name, which a test
  checks against the app's source. Open: the app writes no bindings on a system
  where it doesn't run, so a crate with a page can't be built there.
- **`init`** writes a new plugin crate from a template in `crates/cli/template`,
  into a new or empty folder, one holding only `.git` among them: a gain and a
  bypass, its page, a standalone binary, the page's bindings
  and a test through the VST3 exporter, as a workspace of its own. The identity
  comes from the folder's name, the one `.` names too, and the flags, checked so
  every file takes it as written: a fresh version 4 UUID for the VST3 class id,
  an AU subtype drawn at random, since a host tells a vendor's plugins apart by
  it and two names can begin alike, and a manufacturer code from the vendor,
  each with a capital, since Apple keeps lower-case codes for its own; a crate
  name that is no Rust keyword and no crate it builds with, and a type name that
  neither it nor the parameters' and processor's types made from it share with
  the template's imports, which a test reads, or the prelude's names it uses. A
  vendor with no letter or digit asks for `--id`, since the default id is made
  from it. Its Hapto crates and `@hapto/page` come by path from a checkout,
  `--hapto` or the one the command was built from, until they are published.
  The page's Vite config holds one Vite plugin, from `@hapto/page/vite`. It
  gives the page a relative base for the editor's scheme, and a build target of
  Chromium 111 and Safari 16.4, the oldest engines of the web views that show a
  page. It also dedupes React, because the linked package has a React of its
  own for its tests. Its type names none of Vite's, so a page on another Vite
  than the checkout's still passes its type check. `--kind` picks the
  plugin's kind, an effect by default. `--kind instrument` writes an
  instrument instead: no audio in, MIDI in, a sine for each note at a level in
  dB, with a test through the VST3 exporter that plays a note. `--no-page`
  leaves out either kind's page. Each kind is a folder of its own in the
  template, with its code and its tests, and Rust
  data beside them: the names its code uses, which a plugin's type may not
  take, and the values of the shared files' `{{kind.<field>}}` placeholders,
  which the page's bindings hold too (D128). A
  kind's file replaces a shared file at the same path, and a template file's
  `{{#page}}` lines are written only with the page and its `{{^page}}` lines
  only without it. The kinds share the JUCE settings' test. The crate's release
  profile sets Cargo's `trim-paths` to `"object"`, because Rust otherwise writes
  the paths of the author's folders into the plugin, for the messages of panics,
  and a path in the home folder holds the user's name. The setting needs Rust
  1.101, so that is Hapto's minimum. On macOS the linker also names a library by
  the path that it writes it to, which the setting leaves in, so `cargo hapto
  build` names the module anew. A plain `cargo build` keeps that path. A path
  that the code itself asks for, such as `env!("CARGO_MANIFEST_DIR")`, stays on
  each system. Open: on Linux, the page's helper is built by the release profile
  of the workspace that `hapto-webview` comes from, which for one from a
  registry is Cargo's own, without the setting. And on macOS, a release build
  with debug information still holds paths. A test, in the full CI run on
  Windows, Linux and macOS, writes each kind with its page and without it, with
  this checkout's crates, builds it with warnings denied, checks it against
  rustfmt and runs its tests, and checks a page's parameter map against its
  declarations. Another checks that no file of a new effect's release bundle
  holds a path in the crate, the checkout or the home folder.
- **`dev`** runs the plugin while its author edits it (D110): its standalone
  binary, a `bin` target that needs the crate's `standalone` feature, in debug
  by default. It refuses at once, before any build, on a system where the app
  and its dev host don't run yet. It serves the page from Vite on the loopback
  address, on a port nothing else listens on there, with Vite told not to clear
  the terminal, which shows Cargo's errors too, and builds the app, with Cargo's
  progress shown, since a new crate's first run compiles hundreds of crates.
  After each build it copies the binary into the session's folder and starts the
  app from that copy, since another command's build, such as `build`'s with
  other features, may replace Cargo's binary meanwhile. The command then runs
  the copy to write the page's bindings. A file that it fails to write is
  reported, and the app still starts. With
  `--release`, which reads no dev server, it builds the page into the app
  instead. On Linux, when the app links `hapto-webview`, it then builds the
  page's helper (D119) from the manifest of the `hapto-webview` that the app's
  build linked, in a separate Cargo build, because Cargo refuses `--features`
  for a package outside the workspace, and turning on the helper's feature in
  the app's build would link GTK into the app. It hard-links the helper beside
  the app's copies, where the app's editor looks for it, and does so again after
  each build that rebuilt the helper. A helper that fails to build leaves the
  app's build standing, but not the dev host's, because the dev host's bar and
  settings window open in the helper. Open: the helper resolves its dependencies
  against `hapto-webview`'s own lockfile, not the plugin's, and for a
  `hapto-webview` from a registry Cargo would write that lockfile into its copy
  of the source. It runs a numbered copy of the build, since on Windows a
  running executable cannot be replaced, clearing at start the copies a session
  ended by Ctrl+C left, and watches each member's `src`, manifest and build
  script, and the workspace's own manifest and Cargo configuration, not its
  lockfile, which a build writes, each file by its path and time, but for an
  editor's own swap, backup, autosave and safe-write files. A change rebuilds
  while the app plays on; a build that writes a new binary, as Cargo's messages
  say, closes the app's stdin, which asks it to quit keeping its saved block,
  and starts the new copy. The app's exit code 75 asks to be started again at
  once, and a close, exit code 0, ends the command and the dev server with it,
  during a build too. Any other exit is a crash: the command says so, goes on
  watching, and starts the app again after the next build that succeeds.
  `--host` builds the binary with `hapto-standalone`'s `dev-host` feature and
  runs it in the dev host (D111).
- **`serve`** runs the page's dev server alone, as `dev` starts it, until
  Ctrl+C, for the debug bundle in a real host, which loads its page from the
  address `HAPTO_PAGE_DEV_URL` gives (D26). A host keeps the module loaded, so
  a change to Rust needs the bundle built and the host started again; the
  server goes on through both, and a host started through a launcher, which
  exits at once, does not take the server with it.
- **`build`** writes the page's bindings, or in CI checks them. It installs
  the page's packages when they are
  missing or stale (`npm ci`, or `npm install` for a page with no lockfile yet),
  and those of a package it links by `file:` when that has none, since
  TypeScript checks a linked package's source with them. It type-checks the page
  and builds it, then builds the crate, and lays out its VST3 bundle under
  `target/bundle/`, and on macOS its Audio Units component beside it (D123),
  installing them per user or for every user when asked. It takes the module
  from where Cargo's messages say it wrote it, whatever target folder and target
  Cargo was given. It takes the bundle's layout and install
  folders from a table with a row for each system's module format: PE, ELF and
  Mach-O. On Windows and Linux it reads the module's processor from its header,
  and on macOS it joins a build for each processor into one universal module and
  signs the bundle (D120). Linux's folder for every user is
  `/usr/local/lib/vst3`, because the system's packages own `/usr/lib/vst3`. When
  an ELF module links `hapto-webview`, the page's helper goes beside it, built
  as `dev` builds it. An install makes the installed bundle hold what the built
  one holds, so a file that an earlier build left goes, such as a
  `moduleinfo.json` that a host would read in place of the module. Off Windows
  it copies each file to a new name beside the old one and renames it over the
  old one, because writing into a module that a host has loaded crashes the
  host. Windows refuses to replace a loaded module either way, so there the
  install copies in place, and its error says to quit the host. On Linux and
  macOS the folder for every user needs root, and Cargo and npm shouldn't run as
  root in the user's checkout, so a refused `--install-system` prints the
  commands, run with `sudo`, that make the folder, remove the installed bundle
  and copy the one that it built in its place, each path in single quotes. The
  bundle takes the plugin's name with each character a Windows file name cannot
  hold written as `-`, so a name with `/` or `:` names one file in the bundle's
  folder and never a path out of it. A name Windows keeps for a device, whatever
  follows it after a dot, is refused before the build, and `init` refuses it
  too, with a crate whose module's name would be one.
- **`validate`** builds the release bundle and runs pluginval on it, at
  strictness level 5, in pluginval's own process and without its GUI tests,
  keeping its logs in a folder when asked. `--pluginval` takes pluginval's
  program or its macOS app. On macOS it also runs `auval` on the Audio Units
  component, in process and out of process (D123). CI's validator lane runs it
  on Windows, Linux and macOS, so the options are written once, in the command.
- **`check`** checks the page's bindings against the plugin's code and writes
  nothing, for a plugin's CI, and its error names the commands that write them
  again. A crate with no page is refused, since a
  check of nothing would pass. CI's Linux lane runs it on the example gain.
- **`juce`** writes the plugin's settings for the JUCE adapter (D64) through its
  `juce_settings` test, or in CI
  checks them, and prints the CMake that builds the plugin through the adapter:
  the adapter's file in the checkout the command was built from, the package,
  the settings and the workspace's manifest. A crate with no such test is
  refused with how to add one.
- **`info`** checks the tools and libraries that building and running a plugin
  need on the machine that it runs on, as `tauri info` does for a Tauri app,
  and says what to install for each one that is missing, too old or unusable.
  On Linux it names each one's package on Debian and Ubuntu, and ends with the
  `apt install` line of them. It checks Rust against Hapto's `rust-version`,
  the tools that Rust links with, Node against the oldest that Vite 8 runs on,
  and npm. On Windows it checks the WebView2 Runtime against the Chromium that
  a page is built for. On macOS it checks the macOS version and Rust's two
  targets of a universal module, and on Linux pkg-config, the libraries that
  the app, the page's helper and the dev host build with, and libxkbcommon-x11,
  which the app's windows load. The command links no library that it checks,
  so it builds on a machine that lacks them. It runs each tool, and finds a
  library through pkg-config or `ldconfig`, Visual Studio through vswhere, and
  the WebView2 Runtime and the Windows SDK through the registry. It reads all
  of this through a trait, so a test answers for each system. CI's Linux lane
  runs the command itself, after the lane installs the libraries that it
  checks, beside the runner's own libclang. It fails when something that Hapto
  needs is missing, too old or unusable. The pluginval that `validate` runs and
  the libraries of `hapto-standalone`'s `pipewire` feature are optional. It
  lists no MIDI devices. Listing them would link the device layer, which links
  ALSA on Linux, so the command would need to build with the headers that it
  checks for. The app and the dev host list the devices that they open.
- **Versions.** The command warns when the workspace's lockfile pins a
  `hapto-host` of another version than its own, and goes on: before 1.0, a
  bundle's layout may change between versions.

This repository runs it through an alias, `cargo hapto`, and `cargo xtask` keeps
the repository's own tasks: its generated files and its checks of source. Open:
a real host needs the bundle built and the host started again after a change to
Rust.

**Alternatives.** The alternatives were a library a plugin's own xtask calls,
which its lockfile would pin with the crates; xtask's `bundle`, as it was,
which served this repository's crates only; and copying the example gain,
which carries its ids into every copy. A binary that links no Hapto
crate needs no xtask in the plugin's workspace, and the version warning covers
what pinning would. A parser of the command's own, as it first had, kept each
command's help apart from its flags, written by hand. For the page's Vite
settings, the alternatives were a package of their own, `@hapto/vite`, which
every page would add and link beside `@hapto/page`, and Vite's default build
target, which rises with each major release of Vite, past the engines that
Hapto's oldest web views run.
For the page's parameter map, the alternatives were a `page_params` test in each
plugin crate, as it first had, and a helper crate under `target/` that linked
the plugin. The test was a file in every crate, and it built the plugin's
library with other features than the app's, so `dev` restarted the app after a
save to a member that the app doesn't build. The helper crate would find the
plugin's type by parsing its source, and would need the plugin's paths and
lockfile copied into it. An environment variable in place of the argument would
be missing from the app's usage. A folder in place of the file, which the app
would fill with every file that it generates for the page, waits for a second
such file. `cargo hapto build` alone as the CI check would build the whole
release bundle. For `init`'s choices, the alternatives were a flag for each
kind, such as `--instrument`, which a new kind would add to, and questions
asked in a terminal when `init` has no arguments, a second way to give the
same answers. A kind's values in a `kind.toml`, read when `init` runs, would
turn a mistake in Hapto's own source into an error at run time, where Rust
data fails to compile. For the paths in a release build, the alternative was
`cargo hapto build` passing `--remap-path-prefix` to rustc, which works on an
older Rust. A plain `cargo build` or the JUCE adapter's build would then keep
the paths, and the `rustflags` in the author's own Cargo configuration would be
lost, because Cargo takes flags from one place alone. For `info`, the
alternative was `tauri info`'s form, which always succeeds, so a setup script
couldn't stop at what is missing.

[History](decision-history.md#d109-the-plugin-authors-command)

### D110. The standalone exporter and app

**Question and C++ Seam.** How does a plugin run with no host, while its
author works on it and as an app of its own? (D16, D100, D109) Not checked
against C++.

**Rust.** Through two pieces.

- **The standalone exporter**, `hapto_host::standalone`, behind the `standalone`
  feature: `Standalone` drives the engine every exporter drives, so activation,
  the block, the tick, the saved block, faults and teardown keep their rules.
  The app is the host: an edit lands in the parameter store with no one to tell,
  and no automation reaches the plugin; the computer's MIDI inputs reach one
  that takes MIDI, and what one that sends MIDI sent comes back to the app once
  its block has played, at its frames, for the devices the app sends to (D115).
  An app that sends each of MIDI-CI's replies back to the port that its
  inquiry came on says the port of each packet, and `process_routed` hands it
  each reply with where it goes (D24).
  `Standalone` is made on the app's main thread and is not `Send`. Its
  `StandaloneAudio` side is `Send` for the device's callback and allocates
  nothing: its channel lists live on the stack, up to 32 each way. A block is as
  long as the app says, as through the C interface, so a plugin with no channels
  plays its MIDI, and a channel shorter than that shortens it. The app says it
  through the constructor of `StandaloneBlock` it picks: `new` takes the
  shortest channel's length, and `with_midi` the length it gives with the MIDI.
  Inputs that share part of a buffer are refused, as the engine takes channels
  that are one buffer or share nothing. A teardown with an audio side still
  alive leaks the instance rather than free the plugin where that side could
  reach it, and the leak is a fault; an editor may outlive it, and the last to
  drop frees the plugin on the main thread. A refused load says why, with the
  state's own reason, and a panic in a load or an activation is refused as a
  panic, not taken for a busy plugin. `StandaloneEditor` drives the editor's
  slot as the VST3 view does, in a window the app keeps until it closes the
  editor.
- **The app**, `hapto-standalone`: `hapto_standalone::main::<P>()`, which a
  plugin crate's binary calls, behind a `standalone` feature of the crate's so
  the module never links it, or an `App` the binary builds, which says the MIDI
  devices the app opens (D115) and the audio system that it plays through. It
  opens the plugin's editor in a winit window, activates for the system's
  default output, through cpal in the device's own configuration or through
  PipeWire on Linux (D119), at 32-bit floats and blocks of up to 1024 frames,
  and plays into every input what `--signal` asks for: silence by default, so
  nothing sounds until its author asks, or a 440 Hz sine at -24 dBFS, or white
  noise at -24 dBFS. `--audio` names the audio system for one run. A plugin with
  one output plays it on every channel, and a plugin with inputs says at start
  that they hear silence, when they do. It opens the device that is the system's
  default output by its id, not cpal's own default device: with cpal 0.18.2 that
  one cannot be opened again once any audio device has left during the run. A
  stream on a device taken by its id stays on it, so the app looks once a second
  at which device is the default, the second counted from the last look's end,
  so the window still gets a second between two tries at a default that is slow
  to fail. A new default is followed: the stream is dropped first, so no block
  runs, the plugin is deactivated and activated at the new device's rate, and a
  line says where the app plays now. An error the device reports is judged by
  its kind. A glitch, a refused rise in the audio thread's priority, or a change
  of route the device followed itself plays on, and is said in a line. Any other
  drops the stream and deactivates the plugin at once, and so does a look that
  finds no default output; the next look that finds one opens it. A stop is said
  in a line, a device that went away in plain words, and in the window's title
  until the audio plays again. A default that does not open is tried at every
  look and said once for each reason, so no device error stops the audio for the
  run. On Windows the audio thread runs at real-time priority, through cpal's
  `realtime` feature, so a build on every core does not break up the tone. On
  Linux it runs at normal priority through ALSA and at real-time priority
  through PipeWire (D119). On macOS CoreAudio runs it at real-time priority on a
  thread of its own (D120). A fault's line goes to the terminal as well as to a
  debugger, and the window's title counts the faults. It ticks the plugin every
  16 ms from the window's event loop, woken by a thread of its own, since the
  loop's deadline is not served while a title bar is held or a window menu is
  open. The saved block is kept in a session folder, the `Standalone` folder in
  the plugin's data folder (D103), or under `cargo hapto dev` the one `--dev`
  names, where it is also kept each second it changed and the app quits, keeping
  it, when its stdin closes. The block is kept as the window's event loop ends,
  however it ends, which on macOS includes the app menu's Quit, after which
  AppKit ends the process before `run_app` returns (D120). A block the plugin
  refuses, or one that cannot be read, is held: the session writes nothing over
  it, so the plugin's defaults never replace the author's state, and the next
  run tries it again. Its line says where the block is, and that deleting it
  starts from the plugin's defaults.

The app runs only on the systems that its build script lists, which are Windows,
Linux (D119) and macOS (D120). Elsewhere `main` says that the app doesn't run on
that system and ends. Open: the app takes no audio input from a device, and the
shipped app has no settings for its device. Past a block, which is as long as
its shortest channel, an output keeps what it held, so an app that hands a
shorter input than output plays its own stale samples there: whether that part
should be silence, or the outputs set the block's length, is still to discuss. A
shipped app carries cpal and winit, under the Apache License 2.0 alone, and
tracing, under MIT. On Windows and Linux it also carries audio_thread_priority,
under MPL-2.0. On Linux it carries the bindings through which it reaches X11,
ALSA and, with the `pipewire` feature, PipeWire, and on macOS the objc2 crates
and `dispatch`, under MIT, which winit and cpal use to call AppKit and
CoreAudio. A plugin's module links none of these except the objc2 crates that
its exporters and its page also use on macOS. THIRD-PARTY-NOTICES holds, apart
from a plugin's, the notices of those under one licence, and nothing ships that
file with an app or a bundle yet. Open: on Windows cpal's output stream reports
none of the three kinds the app plays on after: a glitch only on an input, no
change of route, and a refused priority as a backend error, which stops the
audio until the next look. Open: the app can go back to cpal's own default
device once a cpal release opens it again after a device has left; its stream
tells of a new default at once, where a look finds one up to a second later.
Open: with cpal 0.18.2 each look leaks the default's id, about 140 bytes, since
cpal does not free the string the system hands it; cpal has fixed that and not
yet released it, and the release that has it ends the leak.

**The keyboard.** Under `cargo hapto dev`, a plugin that takes MIDI gets a
keyboard in a window of its own, in the app and in the dev host, so an
instrument sounds on a computer with no MIDI device. It is a page that
`hapto-webview` shows, behind the `keyboard` feature, which `cargo hapto dev`
turns on and the `dev-host` feature includes, so a shipped app links no WebView
for it. The command turns it on for every plugin, because it can't tell which
take MIDI before it builds one, so the dev build of a plugin with no page links
the WebView too. The page posts each key that goes down or up, under the mouse
or a key of the computer's. The main thread makes it a MIDI 2.0 note on the
first group's first channel, at a fixed velocity, and puts it in a wait-free
ring, and the next block takes it first, at frame 0, ahead of the devices' MIDI.
A note-off that finds the ring full is sent again at each tick until it fits,
ahead of any new press of its key, so no note is left sounding. In the dev host
the note then passes through the format under test, as a device's does. A note
waits while a device's SysEx on the first group is under way, which it would
cut, and a new stream starts with none waiting. The audio thread tells the main
thread of each note that a device plays, through a second ring, so the keyboard
lights a device's keys with its own. It lights the keys that are down, from
note-ons and note-offs alone, so a key that a pedal holds goes dark at its
note-off. A close hides the window and ends its notes. Under `cargo hapto dev`
it then stays closed until the command runs again, so a restart after a rebuild
doesn't open it again. Open: a device's SysEx that starts and never ends, as
after an unplug, keeps the keyboard's notes waiting until a message on the first
group that isn't real-time, or a new stream.

**Alternatives.** The alternatives were the JUCE adapter's standalone app,
which needs CMake and JUCE in a `cargo` loop; and a plugin hosted in a real
host, which keeps the module loaded until it exits, so a change to Rust means
quitting it. For the keyboard:

- A strip of keys docked under the plugin's page, in the one window. It changes
  the layout of both windows, and a narrow editor leaves it under two octaves.
- The computer's keys alone, with nothing drawn. Nobody finds them without a
  line in the terminal, and the plugin's page takes the keyboard when it is
  clicked.

[History](decision-history.md#d110-the-standalone-exporter-and-app)

### D111. The dev host

**Question and C++ Seam.** How does a plugin's author see it through a
plugin format while working on it, with no real host? (D109, D110) Not
checked against C++.

**Rust.** The standalone app's dev host, behind `hapto-standalone`'s
`dev-host` feature, run with `--host`: the plugin through Hapto's own test
hosts, in process, linked into the app.

- **VST3.** `vst3::TestHost`, made with its timer, so the exporter ticks the
  instance as in a host. On Windows the timer runs on the window's message loop.
  On Linux it runs on the test host's run loop, which the dev host runs at each
  of its ticks, and on macOS on the main run loop, which the app's event loop
  runs. Its editor is the exporter's view, attached with `TestView::attach` to a
  `ChildWindow` below the bar, since an editor opens at the top left of the
  window it is given. The dev host lays the view out in the child window's
  units, which are the screen's pixels on Windows and Linux and points on macOS.
  A VST3 view gives its size in the same units. A resize the view asks of its
  frame resizes the window. The settings window's controls reach the processor
  as one-point queues with the next block, as a host's own controls do while it
  processes: a slot per parameter, the latest write winning, taken with no lock
  or allocation, up to 64 a block. With processing stopped, no block runs to
  carry one, so a control writes through the controller's `setParamNormalized`,
  as a host writes one then.
- **The C interface.** `cabi::TestHost`, ticked by the dev host every 16 ms
  as the JUCE adapter ticks it, with no editor. A control writes through
  `set`, which lands at once.
- **The window** is the plugin's, as in a host, with a bar across the top:
  the format the plugin runs through, the sample rate, the most frames a
  block holds, the faults, and a button for the settings window. A view that
  cannot resize fixes the window's size; one that can fills it below the
  bar. With no view, the bar fills the window and says the parameters are in
  the settings window, which opens with it.
- **The settings window** is a page that `hapto-webview` shows as it shows
  a plugin's page. It keeps its browser data in the session's folder, it is
  updated ten times a second, and it has a tab each: the audio; MIDI, with
  the computer's devices (D135); the
  parameters as the host lists them, each with its kind, a control, the text
  the plugin gives its value and the MIDI learn mappings in the saved block
  that name it, matched by
  the host id a mapping's key hashes to; the Activity log; the saved block; the
  faults; and MIDI-CI, an initiator that sends MIDI-CI to the plugin and
  shows its replies (D148). Its
  header switches the format and shows whether the
  plugin processes, its latency and its faults; AU, AUv3 and CLAP show there
  too, out of reach. It opens beside the main window, and a close hides it, so
  it opens again as it was. Its page says when it has loaded, and is told
  everything then, because the web engine keeps no script run before then.
  Like a plugin's page (D104), the bar's page and the settings window's
  navigate nowhere else and refuse a dropped file and a new window, because
  each posts to the dev host.
- **The Activity log** is laid out as Windows MIDI Services' `midi endpoint
  monitor`: what the plugin told the host, each call by its name in the
  format with what it carried, and what the dev host did to the plugin, such
  as a reactivation, a new cut or processing stopped, each stamped with the
  time since the run began, up to the last 1,000. While it follows, it snaps
  to the newest entry; scrolled up, it stays where it is. It shows each MIDI
  message in and out too (D135).
- **The saved block** shows as the plugin last saved it, with how the run's
  first load went: loaded, upgraded from an older `pluginStateVersion`,
  refused, unreadable, or none to load. The plugin saves at most once a
  second, for the session and the settings window together, and afresh as
  the window opens, so a save it faults on counts once a second, not at every
  show. A refused or unreadable block is held as the app holds one (D110).
- **The audio** is changed as a host changes it. The settings window offers the
  standard rates, 44.1 to 192 kHz, that the system's default output takes
  through cpal, and the device's own, which it marks: on Windows the system
  converts a stream at any of them to the device's own rate, and the dev host
  resamples nothing itself. Through PipeWire it offers every standard rate,
  because PipeWire resamples the app's node from any rate, and marks the rate
  that PipeWire's settings name for the graph as the device's own. It offers
  maxima of 32 to 4,096 frames. A new rate or maximum drops the device's stream,
  so no block runs, stops processing, deactivates the plugin, sets it up again
  and activates it, then starts the stream at the new rate. A plugin's refusal
  brings the settings before back and shows its reason. Reactivate does the same
  with the settings the plugin has. Stop processing deactivates the plugin, with
  no block running, until Start, and a new rate or maximum then waits for the
  start. A start the plugin refuses brings back the settings it last ran with,
  and at a run's first start, kept settings it refuses give way to the device's
  own; one it refuses even then leaves processing stopped with its reason, so no
  refusal keeps the dev host from starting. A start the device refuses stops the
  plugin again. It follows the system's default output as the app does (D110),
  looking once a second, as a host follows a change of device. Processing, a new
  default stops processing and the plugin, which starts again there, with the
  settings it had where the new device offers their rate, and else at the
  device's own; the Activity log and the Audio tab name the device. An error
  the device reports is judged by its kind, as the app judges it: one it
  plays on after goes in the Activity log, and any other stops processing
  and the plugin at once. Such an error, a look that finds no default
  output, or a start that fails after a move leaves the plugin waiting: each
  look takes the default and tries the start again, whatever refused it,
  until the plugin processes, or Stop, Start or Reactivate ends the wait. The
  Audio tab says why processing is stopped until the plugin processes again,
  and the log says it once for each reason. Stopped otherwise, a look takes a
  new default, so the Audio tab and its rates are true, and starts nothing;
  Start then plays on it. The test signal changes at the next block, with no
  reactivation. The settings are kept in the session once the plugin runs
  with them, a look's change of them included.
- **Blocks** are cut from the device's buffers by a plan the audio thread
  reads at each block, changed with no reactivation: as the device asks, cut
  at the maximum; always the maximum; random lengths from 1 to the maximum;
  or a cycle of awkward lengths, 1 frame, none, the maximum, one past it,
  which the engine plays in pieces, and odd ones. Each block is rendered
  ahead into a queue the device takes its frames from, so the sound is the
  same whatever the cut, at most a block late. The standalone app cuts as
  the device asks, at 1,024 frames.
- **A switch of format** keeps the saved block and the format in the
  session, then ends the app with exit code 75, which `cargo hapto dev` takes
  to start it again; run on its own, the app starts itself again. A test
  host's audio side borrows the host and the device's callback owns that
  side, so each run makes its test host once and keeps it for the run.
- **On Linux** the windows are X11 windows, as the app's window is, and the
  bar's and the settings window's pages each run in a helper of their own,
  as a plugin's page does (D119). `cargo hapto dev` puts the helper beside
  the app (D109). If a page's helper exits, the run ends with the reason,
  because without its bar the dev host can't switch format or open its
  settings.
- **On macOS** the windows are AppKit windows, and the bar's and the settings
  window's pages are WKWebViews in the app's process. The test host runs no run
  loop there, because the exporter ticks from its own timer (D120). A run's
  teardown is done as winit's event loop ends, because the app menu's Quit ends
  the process before `run_app` returns (D110).

Open: the plugin is linked in, so the module's loading and its factory are
not the ones a host meets, and the instance is stopped and deactivated at the
end of a run, as a host does before it releases one, but never released. A
call of the host is stamped when the dev host takes it from its test host, at
the next tick, so the time between two calls is good to 16 ms. Neither format
passes on why a load was refused, so the settings window shows the format's
answer, and the plugin's reason goes to the terminal and to an attached
debugger. A real host's quirks, such as Cubase asking `IMidiMapping2` alone,
are what the dev host cannot show, so a real host still comes before a
release.

**Alternatives.** The alternatives were a host app that loads a built bundle
from disk, which meets the module's loading but is a host of its own to
build for each format; and switching format in the running app, which would
need a test host's audio side that outlives the host.

[History](decision-history.md#d111-the-dev-host)

### D112. The block's audio and the layout as a type

**Question and C++ Seam.** How does a processor see its block's audio, and
the widths it runs at? (D23, D97) JUCE's `processBlock` takes an
`AudioBuffer`, read by channel and sample index, and a plugin checks its
buses at run time. Not checked against C++.

**Rust.** A processor names its main bus's channels as a type,
`Processor::Layout`, and its block lends them as `Audio`.

- **The layouts.** A `Bus<IN, OUT>` runs at one width, up to 16 channels
  each way, and its frames and its channels are arrays, so they destructure:
  `for [left, right] in block.audio.frames_mut()` walks frames, and
  `let [_, _, third, _] = block.audio.channels_mut()` reaches a channel by
  its place, with no index and nothing to unwrap. A pattern that names a
  channel the bus does not have fails to compile. The common widths have
  names: `Mono`, `Stereo`, `StereoOut`, `MonoToStereo` and `NoAudio`.
  `AnyLayout` runs at each width its plugin lists in `PluginInfo::layouts`,
  which only it takes; a frame is a `Frame` of every channel, the channels
  come as an iterator, and `channel_mut` reaches one by its number. The
  trait is sealed. A plugin that lists widths beside a `Bus`, or none for
  `AnyLayout`, fails to build. A `Bus` wider than stereo builds for the C
  interface; the VST3 exporter arranges mono and stereo buses only.
- **The audio.** `Block::audio` holds the channels in place, over the block's
  frames: `frames_mut` walks a moment at a time across every channel, and
  `channels_mut` a channel at a time, so audio code needs no index, frame
  count or bounds check. A `Bus` splits its frames off its own channels and
  no others, so a stereo gain walked by frame costs about what one walked by
  channel does. `Audio` holds up to 16 channel slices inline, under one
  lifetime and in safe Rust, and a plugin that offers a wider width fails to
  build. A processor that writes its block's audio takes `mut block`, and
  one in a typed layout lends it to code written for any layout, such as a
  voice, through `as_any_layout`.
- **Widths.** `Width`, the old `Layout` struct, counts channels at run time:
  the width the host chose in `ProcessSetup::layout`, the C interface's
  layout table and VST3's bus arrangements. The C ABI is unchanged.
- **Audio of its own.** `AudioBuf` owns channels and lends them as `Audio`,
  for tests and a plugin's scratch, as a `PathBuf` owns what a `Path`
  borrows.

Every processor names its layout: Rust has no default for an associated
type. Stable Rust cannot work out an array's length from a generic count,
so `hapto-audio` writes the `Layout` of each `Bus` up to 16 channels each
way with a macro.

**Open.** A plugin that offers several typed widths, as a set it matches on,
takes `AnyLayout` until that set is designed. A `Frame` in `AnyLayout` is
built and walked a slot at a time: the instruction-count benchmarks put a
mono source added through 512 stereo frames at about 80 times a gain walked
by channel. Voices are built on typed layouts instead (D117), so it stays as
slow until a plugin needs it faster. A loop that does the same to every
sample of a wide bus falls behind by frame: to
vectorise it, LLVM checks at run time that no two channels overlap, and at
16 channels it needs more checks than it makes, so the loop runs a sample at
a time, about 6 times a walk by channel. Walked inside a function that takes
each channel as its own `&mut`, the loop needs no checks; that is the way out
if a plugin on a wide bus needs it. A typed set of widths is also to take a
rule, such as any width whose inputs equal its outputs, and is to be designed
with the extra buses: a sidechain, or a sampler's outputs the host turns on.
Those arrive as layout types, not as a second associated type on
`Processor`, which every processor would have to name, since Rust has no
default for one. `PluginInfo::layouts` is then deprecated, not removed.

### D113. The audio types' crate

**Question and C++ Seam.** Where do the audio types live? (D112) JUCE keeps
`AudioBuffer` in `juce_audio_basics`, below the module its processors are in.

**Rust.** In `hapto-audio`, a core-tier crate of layer 1 that depends on
nothing, beside `hapto-params` and `hapto-ump`. `hapto-host` re-exports its
`layout` module, `Audio`, `AudioBuf` and `Frame`, so a plugin names none of it.
Code that only writes audio, such as a voice MIDI is to drive, depends on it
with no host below it.

### D114. MIDI 2.0 inside

**Question and C++ Seam.** Which MIDI does Hapto pass inside, and how does MIDI
1.0 reach it? (D10, D23, D70) JUCE hands a processor MIDI 1.0 bytes in a
`MidiBuffer`, and the C++ Seam read MIDI 1.0 alone.

**Rust.** MIDI 2.0. Everything above the exporters reads MIDI 2.0's channel
voice messages, a `ChannelMessage` per status at MIDI 2.0's widths, so a
processor and learn read one protocol, and nothing above the exporters
interprets MIDI 1.0. MIDI 1.0 is upgraded on the way in with `Upgrade`, by the
Default Translation in appendix D of the UMP and MIDI 2.0 Protocol
specification. Values scale Min-Center-Max, a note-on at velocity 0 becomes a
note-off at the centre velocity, controllers 0 and 32 wait for the program
change that carries their bank, and an RPN or NRPN becomes one registered or
assignable controller.

A plugin's MIDI thru passes the upgraded packets on, so a destination that
takes MIDI 1.0 gets them back downgraded, changed in the places that
`Midi::packets` lists, such as a note-on at velocity 0 that returns as a
note-off, or an increment that loses the number it steps. A caller of the C
interface that takes MIDI 2.0 accepts any packet type. Open: exact thru in a
MIDI 1.0 host, which sends the host's packets from before the upgrade.

An exporter hands the engine its host's packets for each block as they come,
and the engine upgrades them as they arrive, with one `Upgrade` that each
activation's processor takes from the one before. So every exporter shares the
one edge, a low byte in a later block refines the high byte that an earlier
block sent, and a data entry or a program change after an activation still
finds the parameter number or the bank that the host's MIDI 1.0 selected
before it. What the upgrade holds is the sender's state, while the processor's
own MIDI state, its notes, pedals and controller values, starts again at each
activation.

Controllers 0 and 32 also pass on as controllers when they come. That departs
from appendix D.3.4, which carries them in the program change alone, and from
section 7.4.6, which tells a MIDI 2.0 receiver to ignore them: common
controllers send a fader or a button on them, which a plugin learns as any
other. The downgrade still sends every program change on a bank after its bank
select, so MIDI 1.0 sent through both repeats its bank select before the
program: a receiver ends on the same bank, and a processor that drops
controllers 0 and 32 still sends the bank.

Data entry (6 and 38) sent with no number selected passes on too, as
controllers, where the Default Translation drops it: a fader box whose controls
start at 0 sends its seventh fader on 6, which a plugin learns as any other.
The downgrade sends the null number (101 and 100 at 127) before a controller 6
or 38, so MIDI 1.0 sent through both keeps its meaning: a receiver reads it
with no number selected, as its sender meant, whatever number an earlier value
went out under. Open: a bank is held for ever, and sent again with every later
program change, so one can pull a synth off a bank the player chose since.

The upgrade sends a data entry high byte (6) at once, at its own frame, with
its low byte at 0, so no later message overtakes it and a MIDI 1.0 receiver of
the downgrade steps the value it set. A low byte (38) at the same frame joins
it into one message, as the upgrade rewrites the packet it just sent, and one
at a later frame refines it as a second. Nothing waits for a later message, so
where a host cuts its blocks changes nothing: any stream, cut anywhere,
upgrades to the same packets at the same frames. The null number (127, 127)
translates to nothing, though the downgrade sends it before a controller 6 or
38, increment and decrement pass on as controllers, which
name no number, so a MIDI 1.0 destination of the downgrade steps the number it
last saw, and the address and the departures from the Default Translation read
as D70 states. A bank byte sent alone selects a bank with its partner at 0,
since a program change carries the bank select values current.

An exporter downgrades with `Downgrade` only for a destination that takes MIDI
1.0 alone, by the same appendix. Values cut their low bits, a note-on that
would cut to velocity 0 goes out at 1, a registered or assignable controller
becomes its four controllers, a program change with a bank goes out after bank
select, and a controller 6 or 38 goes out after the null number. What MIDI 1.0
cannot carry is dropped and counted: relative and per-note controllers,
per-note pitch bend and management, a note's attribute, whose note still goes
out, and any packet MIDI 1.0 has no bytes for: a utility, flex data or stream
message, 8-bit SysEx, or a status left undefined. What passes is exactly what
`Bytes::of` writes.

A device or port that carries MIDI 1.0's byte stream meets UMP at the same
edge. `ByteStream` reads its bytes into MIDI 1.0 packets as MIDI 1.0 says:
running status, real-time bytes that go out at once wherever they fall, and a
SysEx sent as 7-bit SysEx packets six bytes at a time, across as many reads as
the device's buffers cut it into. `Bytes` writes a MIDI 1.0 packet back as
bytes, each message in full.

Each `Event` keeps its `Origin`. The translation gives back what MIDI 1.0 sent,
so learn narrows a value upgraded from MIDI 1.0 to the 7 or 14 bits it was sent
at and scales it as D10 says, and a MIDI 1.0 controller learns and plays as it
did when learn read MIDI 1.0 itself, but for four rules of NRPN data entry that
D30 and D70 state: a low byte refines its number's high byte across a re-sent
address, an address byte sent alone keeps the other one held, a binding that is
not coarse skips a high byte sent alone, and a coarse one reads the high byte of
a data entry that carries its low byte. The upgrade sends a high byte with no
low byte as if its low byte were 0, and marks it `Origin::Midi1HighByte`, so
learn tells a low byte that never came from one of 0 (D47). A coarse binding
reads the high byte of every data entry, so its target lands where it did when
a pair's high byte arrived as a message of its own; one that is not coarse
skips a high byte sent alone and waits for its low byte (D30).

**Alternatives.** The alternatives were both protocols inside, each in messages
of its own, which leaves every reader two protocols to handle; MIDI 1.0 inside,
which loses MIDI 2.0's widths and per-note messages; an upgrade that holds a
high byte until its low byte, another parameter-number message or the end of
the block, the short timeout the specification allows, which lets the
channel's later notes and bends overtake the parameter its sender set first
and makes what a plugin hears depend on the host's block size; and a hold
counted in frames across blocks, flushed before the group's next channel voice
message, which keeps a pair spread over frames one message at about three
times the code. Sending the high byte at once costs two messages for such a
pair, as a MIDI 1.0 receiver of the sender sees it too.

### D115. The computer's MIDI devices

**Question and C++ Seam.** How does the standalone app reach the computer's
MIDI devices? (D110, D114) The C++ Seam had no app. JUCE's standalone wrapper
opens MIDI inputs through its own device layer and hands their messages to the
audio thread through `MidiMessageCollector`, which takes a lock on both threads
and may allocate. RtMidi names a port by its place in the system's list, which
moves when a device comes or goes. midir keeps a WinMM port by its interface
id since 0.10.1, but it hands MIDI 1.0 bytes alone, says nothing when a device
comes or goes, and its WinMM callback calls WinMM, which WinMM's documentation
forbids.

**Rust.** Through `hapto-midi-devices`, Hapto's own device layer: a crate of
layer 4 that only the app links, so a plugin in a host never sees a device. It
speaks UMP alone, whatever the system's API carries, and builds a backend for
each system it serves:

- WinMM on Windows, which carries MIDI 1.0;
- Windows MIDI Services beside WinMM, on Windows 11 25H2 and later (D124);
- ALSA's sequencer on Linux (D118);
- CoreMIDI on macOS (D121).

Any other platform has no backend and lists no devices. Its calls into the
system are a boundary of their own: `unsafe` is allowed in the backend's module
alone, under the exporters' rules.

A device is named by a `DeviceId` that survives the system's renumbering. On
WinMM it is the device's interface path, or its name for one that has none,
such as the system's software synth, with its place among the devices that
share that string, and its direction. Its name is kept apart, for showing.
`Devices` holds the list on the main thread, and its `tick` reads it again
when it may have changed and tells what came and went. On WinMM a system
notification marks the list from any thread, and the tick reads it half a
second, one, two and four seconds after, since WinMM's list lags the
notification.

`Inputs` opens a device on the main thread and closes it there, up to 16 at
once. Every MIDI 1.0 device's messages arrive on group 1, merged, as a host
hands a plugin its MIDI: so a plugin hears in the app what it hears in a host,
and a mapping learned in one plays in the other, whichever device opened first.
On Linux, on macOS and through Windows MIDI Services, a MIDI 2.0 device's
messages arrive on the groups the device sends them on (D118, D121, D124).
Each open device holds one of its direction's 16 slots until it closes.
`InputsReader::read_with_slots` names the slot of each run of packets that it
reads, and `Inputs::device` names the device in a slot, so an app can find the
device that each packet came from. Open: learn reads the packets alone, so a
mapping can't name the device that its controller came from.

The system's thread reads each message as it arrives with `ByteStream`, stamps
it on one clock, and pushes its packets into a ring made when `Inputs` was. The
ring has one producer and one consumer and its slots are atomics, so it never
blocks, locks or allocates and needs no `unsafe`. Past its room a packet is
dropped and counted. A SysEx goes out six bytes at a time as it arrives,
whatever its length. A stamp ahead of the app's clock is read as the clock's
time in the callback, because the reader would otherwise hold that message and
every one behind it until the clock caught up. On the audio thread
`InputsReader` drains every input once a block, in time order across them. A
packet lands at the frame its time takes in the block, as the time since the
last block maps onto this one, so input plays a block late and keeps its own
timing within one.

Each entry in a ring carries a mark: the device that pushed it, how many
entries the producer had dropped by then, and whether it is its device's close,
which holds no packet. So the consumer reads, at its place in the stream, that
entries were lost before an entry, that a new device took the producer, or that
a device closed. A loss that no entry came after shows once the ring is empty.

Merging keeps each device whole. The reader upgrades each input with an
`Upgrade` of its own, as D114 upgrades an exporter's MIDI, so two devices'
parameter numbers never mix, and a device that takes an input over starts its
translation afresh at its first packet. The engine then has MIDI 2.0 to pass
on. From a device that sends no faster than the reader reads, a SysEx waits in
its input's ring until its end has come, and then reaches the block whole, at
the frame its end came. The real-time, utility and stream messages that fell
inside it come with it, because the UMP specification lets them come inside a
SysEx.
Another device's message never cuts it, and goes on meanwhile. One that leaves
its input's ring less room than a device hands over at once, 172 packets for
WinMM's buffer of 1,024 bytes, and fills at least half of it, goes out as it
comes instead, even while its newest packets are newer than the block, so the
device's next buffer of it still fits. A loss, a new device or a close before
its end breaks a SysEx, and what came goes out as it is. So does a loss after
the ring's newest packet, once every packet in the ring is older than the
block, and that loss's offs then land at the block's end. A SysEx that begins
right after a loss goes out as it comes, so the loss's offs land before it at
its frame and not when its end comes. After a loss the
reader drops the rest of a SysEx that the plugin has a part of, so the plugin
never joins it whole around the hole. The reader finds each input's next
message once a block and again only once it read that input.

A device's close and a loss leave no note on.
The reader keeps a table of the
notes, the damper and the sostenuto that each input's device holds down, 16
groups of 16 channels by 128 keys, which allocates nothing. Each group counts
apart, as a MIDI 2.0 device's are, and a MIDI 1.0 device's packets are all on
group 1. When the device closes, when
the ring lost packets, which may have been its note-offs, or when the next
device takes the input before the last one's close found room, the reader
sends a note-off for each note held and then lifts the sostenuto and the
damper. They land at the frame of the close, of the packet after the loss, or
of the block's end for a loss that nothing came after. A packet that the
block's list has no room for is lost in the same way, and the table reads
only what reached the block, so a note-off the plugin never got leaves its
note held there. The messages that end what is held go out only as far as the
block has room, and the rest land at the next block's first frame, before
anything else of that input. Each output's thread
keeps the same table of what it sent and its device took, and sends the same
messages, each on its group and in the MIDI that the device takes, when the
output closes or its queue lost events. A device that takes MIDI 1.0 bytes
has no groups, so its output counts every group on group 1. A message that ends
a channel's notes, such as All Notes Off, leaves a table as it is, because a
plugin or a device may ignore it.

The app's own UMP endpoint, which other apps open as a MIDI 2.0 device, is
D158's. Its input and output open as a device's do, and every list leaves it
out.

Open: two cases still leave a note on. An output's thread that a close leaves
behind, stuck in its driver, sends no note-offs. A note-off that a device
refuses twice leaves its note on at the device until the output next ends what
the device holds, at its close or at its queue's next loss.

On WinMM the callback only reads and pushes. A thread of the input's own hands
SysEx buffers back to the system, since the callback may not call WinMM. A
close stops the device, resets it, takes its buffers back and closes it, and
waits out a callback already running. The close's mark then follows every
packet that the device pushed, so the reader ends a SysEx that the close cut
short, as it ends one that a driver's error cut short, and holds neither one's
start for an end that will not come. A device that stays open and never ends a
SysEx that it started is held, with every real-time message that it sends
behind it, until its ring fills as the rule above says. With only MIDI clock
behind it, that takes many seconds, and a plugin that follows the clock gets no
tick until then.
A message the reset sends does nothing. If the close fails, the buffers and the
callback's state are left to the driver rather than freed under it, but the
ring comes back, so the reader still ends what the device held and its input is
free for the next device. A USB keyboard unplugged while open on Windows 11 was
seen to get this. WinMM never told the input that the device left, and every
call on the device failed, so the app closed it when the list dropped it, half
a second after the unplug, and left 16 KB of buffers to the driver. If WinMM
does tell the input that its device left, the device is closed at the next
tick, and its buffers and ring are freed whatever the close answers. A driver
that answers that a buffer is still in use holds the close for at most ten
waits of 20 ms, across all its buffers, and five more for the close itself,
which that keyboard took in full.

`Outputs` opens a device on the main thread and closes it there, up to 16 at
once, and `OutputsWriter` hands each block's MIDI to every open one on the
audio thread. Each output queues the plugin's events in a ring of its own, the
inputs' ring the other way, an event a slot. The app gives it room for two
blocks of the most MIDI a block can send, because a block's events wait there
for their frames while the next block's arrive. Each event is due when the
block's first frame is, plus its frame at the block's rate. The writer asks
once a block which outputs a device reads, so an output that opens during a
block takes the next one whole, and a ring counts as read from the moment its
output opens, so MIDI written then is sent. `OutputsWriter::write` hands a
block to every open output, and `OutputsWriter::write_to` to the output in one
slot alone. A device takes every message that it is handed, whatever its
group. A MIDI 1.0 device has no groups, and a MIDI 2.0 device through Windows
MIDI Services takes each message on its own group (D124).

A thread of each output's own takes each event once its time comes, at once if
that has passed, so none goes early or is dropped for being late. The feed
that it sends through hands the backend packets, in the MIDI that the device
takes. For a device that takes MIDI 1.0, which on Linux and macOS is every
device (D118, D121), it downgrades the event by the Default Translation
(D114), and a backend that sends bytes reads them from the packets. Through
Windows MIDI Services a MIDI 2.0 device takes the event as it is (D124).
Either way, a device's first message always begins one that the plugin sent.
What MIDI 1.0 has no message for is counted, and so are what finds no room, a
message a device refuses, and a SysEx it can't take whole. A message that a
device refuses as busy is sent once more. Once a block has handed an output
MIDI, the writer sets the output's signal, an event whose setting never blocks,
and it is the one call the audio thread makes. The thread waits on that signal
while nothing waits to be sent, and for an event due later on a high-resolution
timer of its own as well, which ends about a millisecond late, the same for
every event, so a block's spacing holds. A wait's own timeout follows the
system's tick, about 15.6 ms. The thread runs at the top of the normal
priorities, so it wakes on time, and the audio thread's own priority stays
above it.

A SysEx is joined from its packets and sent whole, 256 bytes a call, which the
thread waits on while the driver sends it, so a slow port holds up only its
own output. One that came on another group while one was under way, or that a
loss in the queue broke, is dropped and counted rather than sent with a hole.
A close tells the thread to stop, which it sees between two pieces of a SysEx.
While it waits on a piece, it resets the device, which hands the piece back,
and waits half a second for it. A driver that never does keeps the buffer,
which is left to it, and its device is taken as gone. The thread then ends
what the device holds down, and the close closes the device. The close waits
about a second for the thread and then leaves it behind, with the device and
the output's room, so a close, the stream's stop and the app's exit never wait
on a stuck send in the close itself. The app's tick can still hang behind one
first, as the open question below says. The thread marks its ring read while
it runs, however it ends.
JUCE's standalone sends a block's MIDI from the audio thread instead, in one
burst as the block ends, through calls that can block, so a SysEx sleeps the
audio thread until the driver has sent its last byte. Its scheduler, which the
standalone does not start, takes a lock and allocates on the audio thread, and
drops what is 200 ms late.

Open: a device unplugged while a long message goes out to it. Through Windows
10's WDM driver the send never returns, because `midiOutLongMsg`, and
`midiStreamOut` alike, waits on a write the driver never finishes, holding the
device's handle.
A close goes on past it, but a reset from another thread waits behind it, and
so does every later WinMM call that reads the list of devices again, for good.
The app's tick reads the list half a second after the system tells of the
unplug, so the main thread hangs there and the window can no longer be closed.
The app's exit goes on past the stuck send only if it begins before that read.
Short messages are safe, because once the device is gone each returns an
error, and the list goes on.
JUCE 9
hangs the same way, its writer in `sendMessageNow` and its message thread once
its notice of the change reads the list again. A fix would keep WinMM's list
calls off the main thread, each with a time limit, and it waits for a
decision.
Whether Windows ends the process while the send is stuck is not known.

Each message goes out at its frame's time, and that is the only behaviour. A
message from an input is placed in a block by when it came, here as in JUCE, so
it plays a block late and keeps its timing within one, and sent at its frame it
goes out a block after it came, every time. Sent at once as its block ends, as
JUCE's standalone sends it, a message lands anywhere from no time to a block
early, so its jitter is the device's whole buffer, about 10 ms at Windows'
default. Players hear that where a steady delay of the same length goes
unnoticed, and a drum machine that follows the app's clock would swing.

A device that both sends and takes MIDI appears as an input and an output,
and `Device::pair_among` finds one's pair, which MIDI-CI needs (D24). On macOS
an endpoint whose CoreMIDI entity has endpoints of the other direction pairs
within that entity alone. An entity holds the sources and destinations of one
part of a device, and the list keeps each endpoint's entity (D121):

- a source pairs with the destination at its own index among the entity's
  destinations, and a destination with the source at its index;
- a port past the entity's last port of the other direction pairs with that
  last port, so every source of an entity with one destination pairs with
  that destination;
- if the list doesn't hold that port, such as one offline, the port pairs
  with nothing, so it never takes a port of another device of its name.

For a port whose entity has no port of the other direction, for a virtual
endpoint, which an app makes and which belongs to no entity, and on every
other system, the first of three rules that finds a device decides:

- the same port in the other direction, which is the same interface on WinMM,
  at the same place among the interface's ports, the same port on ALSA, and
  through Windows MIDI Services the same endpoint, and for a MIDI 1.0 endpoint
  the same cable's group. On CoreMIDI it is only a virtual endpoint of the
  same name, because each of a device's endpoints is keyed by an id of its
  own;
- a device of the other direction with the same name, among the devices
  that neither an entity nor the first rule pairs, the first for the first
  device of that name and so on, which pairs a loopMIDI port, and on CoreMIDI
  a device that puts its source and its destination in entities of their own.
  A device that the list doesn't hold under its name, such as one that left or
  was renamed since it was read, has no place among them, so this rule pairs
  it with nothing;
- WinMM's numbered names, `MIDIOUT2 (Keys)` for `MIDIIN2 (Keys)` and back.

A USB keyboard on Windows 10 lists its input and output under one interface
path, so the first rule pairs them. On the Mac mini, an IAC bus's source and
destination, named "Keys In" and "Keys Out", paired by their entity, and so
did the ports of two IAC entities of one name, the first with two sources and
one destination.

Open: on CoreMIDI, a device that puts its source and its destination in
entities of their own pairs by name, so two such devices of one name may pair
the wrong way round, and one whose source and destination have names of their
own, such as "Keys Out" and "Keys In", pairs with nothing. On every system, a
device whose two directions share neither an entity, a port nor a name pairs
with nothing, apart from WinMM's numbered names.

Open: no USB device was checked on a Mac, so the entities of a real device
whose ports are named by direction, and of two real devices of one name, are
unchecked. The [testing guide](testing.md) has the steps to check them by hand.

Open: a device keeps the entity that the list read with it, so an open device
whose entity gains or loses ports pairs as the entity was when the device
opened.

Open: a loopback bus, such as a loopMIDI port, an IAC bus or ALSA's Midi
Through, pairs with itself. With one bus each way between a DAW and the app,
what the app sends back on the bus that it reads comes back to its own input,
and the DAW never reads it.

Open: on WinMM, the first rule pairs the ports of one interface by their order
in each direction. A device whose first port only sends pairs its second input
with its first output.

Which devices the app opens is its binary's to say, in code, before it runs.
`App`'s `with_midi_inputs` and `with_midi_outputs` take a filter each, which
the app calls with each device the system lists and each that appears later.
Every input opens by default, as before, and no output for the plugin's own
MIDI, for a plugin that takes MIDI or sends it, because sending it to every
output would loop a plugin's MIDI back to it through a virtual port that is
both an input and an output, and drive gear that nobody chose to drive, and
opening every output would hold every port from other apps. JUCE's standalone
opens none either way until its settings dialog picks them, a single output
among them. For a plugin that replies to MIDI-CI (D24), the app also opens the
output that pairs with each open input, whatever the outputs' filter says,
unless a third filter, `with_midi_ci_outputs`, refuses it. That filter passes
every output by default. It decides which paired outputs get MIDI-CI's
replies, and the outputs' filter decides which outputs get the plugin's own
MIDI. On WinMM, which lets one app at a time open a device, the app then holds
each open paired output from other apps, such as a DAW, and takes it back
within a second of the other app letting it go. A line says where each
input's replies go, or why they go nowhere. Hapto adds no command-line flags
for it, as an app's command line is its author's, and no settings of its own.
The player stamps each block's MIDI out where its first frame falls in the
device's stream, which is when the
device asked for the buffer, plus the frames the parts of it before this one
and the queue hold,
so blocks rendered back to back keep the spacing of their audio. Each block
reads MIDI in up to where its frames end on that timeline, a buffer back, so
the blocks one buffer holds each read their own share of the time.

The devices are open while a stream plays. When the audio stops, or a stream
does not start, they close, so their ports go back to other apps and each
output ends what its device holds, and the next stream opens them again. A line
says each device that opens, is refused, closes or leaves, once until that
changes, so a stream that starts again, or keeps failing to, says nothing new.
A device that passes but did not open, because another app held it, is tried
again once a second while it still passes. A device that left stays out of what
opens for five seconds, while the system's list may still show it, and comes
back sooner if the list does. The five seconds outlast the list's reads at 0.5,
1.5 and 3.5 seconds after a change, but not its last, at 7.5.
The app matches devices by their id, whatever
their names. A line says when a direction's filter passes none of the listed
devices, and names them. Another says when MIDI was dropped, as an input's
ring, a block's room, an output's queue and the downgrade count it, once for
each kind as its count moves, and once a second at most.

Open: keeping a device's place in the app's settings from run to run, and MIDI
out timed to land with the audio it goes with, which would add the output's
latency to it.

Open: a SysEx longer than an input's room goes out as it comes, so a message
from another input cuts it, because every input shares group 1.

Open: WinMM opens a device by its place in the list, which it finds by the
device's id just before. A device that leaves between the two moves the places,
so another device could open in its stead, and nothing checks the device that
opened.

To confirm, each chosen by one owner:

- the slots, which name an input's packets and an output for a block, in the
  reader and writer that every backend shares, not in each backend
- the three rules that pair an input with its output, in their order. On
  macOS, pairing by CoreMIDI's entity comes before them, the source and
  destination at one index of the endpoint's entity (`MIDIEndpointGetEntity`).
  So a device whose endpoints are named by direction pairs, and two devices of
  one name pair each with its own
- a reply-only output, which the outputs' filter doesn't pass and the filter
  of MIDI-CI's outputs does, and which gets MIDI-CI's replies and none of the
  plugin's own MIDI (D24)
- the names `Device::pair_among` and `InputsReader::read_with_slots`, over
  `pair_in`, which reads as the pair's input, and `read_from`, and
  `read_with_slots` passing a callback each run of packets from one input
  rather than filling a list of slots

To confirm, the choices made beyond the owner's for pairing by entity:

- an entity's extra port, past its last port of the other direction, paired with
  that last port, so the replies to an inquiry on a device's second source reach
  its one destination. The alternatives were the first port, which is the same
  port in an entity with one port the other way; no pair, which sends such
  replies nowhere; and the rules by name, which may take another device's port
- a port whose entity has a port of the other direction pairing within the
  entity or with nothing, never by name, so a port whose partner the list
  doesn't hold, such as one offline, pairs with nothing. The alternative was
  the rules by name for such a port
- the entity kept in the `Device` that the list returns, as the entity's unique
  id, the endpoint's index among the entity's endpoints of its direction and the
  entity's count of endpoints of the other direction, which the backend reads
  with each list (D121). The count tells a port past the entity's last from one
  whose partner is missing. So an open device from an earlier read pairs by the
  same entity, and the pairing can be tested without CoreMIDI. An entity without
  a unique id counts as none. The alternatives were the entity's
  `MIDIEntityRef`, a handle that differed between two processes on the Mac mini
  and isn't documented to last; a key of the entity and the index in each
  endpoint's `DeviceId`, so the first rule would pair them, which changes every
  CoreMIDI device's id; and asking CoreMIDI at each call of `pair_among`, which
  makes the pair depend on the system's state and not on the list passed in

To confirm, the choice made beyond the owner's for the rule by name, on every
system:

- a device that the list doesn't hold under its name not pairing by its name,
  because it has no place among the devices of that name. That is a device
  that left, such as an open input whose device was unplugged, and an open
  device that was renamed since it opened. Its port and WinMM's numbered names
  still pair it. The alternatives were pairing it as the first device of its
  name, which can take another device's output, and, for a renamed device,
  pairing its copy in the list, found by its id, by its new name

**Alternatives.** The alternatives were midir or RtMidi, whose MIDI 1.0 byte
callbacks fight both this design and D114, and RtMidi's places in the list; a
handle that changes the filters while the app runs, which waits for its first
caller; JUCE's lock and whole-message SysEx; sending a block's MIDI at once as
it ends, alone or beside frame timing as a setting, which keeps the least
latency but jitters by the device's buffer; resetting a device to end its
notes, which through Windows MIDI Services ends nothing; a group for each
device, the lowest free, as Windows MIDI Services gives each MIDI 1.0 port of an
endpoint, which tells devices apart but makes a learned mapping hang on which
device opened first and differ from what a host hands a plugin; holding every
other device while one sends a SysEx, which stalls them for a slow device's
whole dump; and handing SysEx buffers back inside the callback, as JUCE, midir
and RtMidi do against WinMM's documentation. A packet could have carried its
device in a field of its own, but `Event` is the core crates' type, so the
reader passes each run's slot beside the list instead. Pairing by name alone
would miss a WinMM port whose two directions WinMM names apart, and a Mac
device whose ports are named by direction.

[History](decision-history.md#d115-the-computers-midi-devices)

### D116. MIDI in musicians' terms

**Question and C++ Seam.** What does a plugin read of MIDI, and in what terms?
(D10, D114) JUCE hands a processor `MidiMessage`s, MIDI 1.0 bytes with
accessors: channels from 1 to 16, but notes as numbers, values at MIDI 1.0's
widths, and a note named only by its key. The C++ Seam read MIDI 1.0 alone.

**Rust.** `hapto-midi`'s `Message`s, a crate of layer 2 on `hapto-ump`.
`Decoder` reads MIDI 2.0, which is all that reaches a plugin, into messages in
MIDI 2.0's meanings. A value from 0 to 1 is an `f32`, and a value that rests at
a centre, a bend or a brightness, is `Centred`, from -1 to 1 with MIDI 2.0's
centre at exactly 0. `Key`, `Group`, `Channel` and `Program` are types of their
own, stored as MIDI sends them and shown as musicians count them: middle C as
C4, channels and groups from 1 to 16, programs from 1 to 128 as General MIDI
numbers them. A key a plugin builds past 127 is none, so a note moved past G9
is not sent five octaves down; a pitch of NaN goes out as the key's own, and a
velocity of NaN as MIDI 1.0's 64, a sender's that has none. Every message's
`Display` is one line in those numbers.

A controller is a `Controller<T>`, typed by the value it carries, so its key
says how to read it: a control change, or a registered or assignable
controller, with the value it rests at. `read` gives its value from a
channel's message that sets it, `read_note` from a note's own controller of the
same number, with the note, and `message` builds the one that sets it, to send.
`controller` holds MIDI 1.0's own typed: the pan, the balance and the
brightness as `Centred`, the wheels, the volume and the expression from 0 to 1,
the damper, sostenuto and soft pedals as a `Pedal`, and the portamento, legato
and hold switches as `bool`. A `Pedal` is down from the middle on, as MIDI 1.0
reads a switch, and keeps its depth for half pedal. Each default is what a
keyboard's own value of it reads as, so volume rests at General MIDI's 100 of
127 exactly as a keyboard's 100 decodes. `controller::number` keeps the plain
numbers, for a match on a message and for the controllers that are commands,
such as all notes off. A type of a plugin's own carries a controller's value
by `ControllerValue`, as a profile's enums will. The `http` crate's typed
header names are the model: the typed key is the short name, and the plain
number is reached beside it.

A note is a `NoteId` from its note-on until its voice ends: the host's own
where its format names notes, which its exporter puts in the packet's
`Origin::Note`, otherwise one the decoder makes up, with the top bit set so it
never meets a host's. A note-off ends every note held on its key, one message
for each, or the note its host named alone. A host's note-off that names a note
the key does not hold ends the key's held notes instead, each under its own id,
because a host that sends a stale id means the note it last played there.
Cubase 12 and 13 on Windows send the second note-off of a key played twice
under the pedal with the first note's id. With none held there, the note-off
comes under the host's id. A note-off for a key with no note the decoder knows
of still comes, under one no note has, so a plugin that ends notes by key hears
it. All Notes Off, All Sound Off and the mode messages end a channel's notes
within its group, as MIDI 2.0's channel mode messages read.

A note's own message names its `NoteKey`: its key, and the note only where its
host named one. A named message names that note whether or not the decoder
holds it, because a note rings on in its release and a host may send its
expression then, as VST3's guide says to expect. The VST3 exporter keeps a named
note's key and tuning after its note-off for the same reason, and its full table
gives up the ended note whose note-off is oldest before any note that sounds. A
message no host named names no note. It is for every voice on the key that
per-note management has not detached, releasing voices included, because MIDI
2.0 shares a key's per-note controllers among its notes, and a drum module's
pressure after a cymbal's note-off chokes the cymbal that still rings. The
plugin tracks detach, as the voices it plays are its own.

Registered parameter 0 is `BendRange`, in semitones, and a note's pitch comes
with its note-on, as MIDI 2.0's pitch attribute, or on its own, as registered
per-note controller 3. Relative registered and assignable controllers are not
decoded: a plugin that steps by them reads its packets. A plugin moves a note to
another key with `NoteOn::with_key`, its own pitch moving with it, and keeps its
id, so its host knows it as the note it came from; its note-off and its own
messages move with it, or MIDI 1.0, which ends a note by its key, leaves it
sounding. A note it sends beside one it read, a chord's say, takes an id of its
own, `NoteId::own`, which never meets a host's or one the decoder makes up.
`Controller::registered` refuses 0/0, the bend range, which would never read.
Registered controllers 0/2 to 0/7, such as the coarse tuning, hold a number in
their top 7 bits, so their value goes out as a share of 2^32 and every other
controller's as a share of 2^32 - 1, on which a number above 64 lands just below
itself. A note-off keeps its attribute, which Hapto doesn't read, in a private
field with an accessor, as a note-on does, so a note-off sent on carries it
back. `NoteKey` is non-exhaustive and made with `NoteKey::new`, so both types
can gain a field without breaking a plugin.

A SysEx comes whole once its last packet does, from a buffer the decoder made.
A 7-bit SysEx comes whole up to `SYSEX_BYTES`, 8,192 bytes, which admits a
synth's bank dump such as a DX7's 4,104, and a longer one is dropped whole and
counted. The VST3 exporter and the C interface read the engine's copy of that
limit and drop a longer SysEx before they build a packet (D59, D62), and the
standalone exporter's packets meet the limit in the decoder's join. MIDI-CI has
each receiver announce its longest SysEx, so a sender of MIDI 2.0 cuts its
messages to fit. An 8-bit SysEx and a mixed data set are not decoded, so a
plugin reads their packets. Open: a room that a plugin declares, which the
exporters then carry across blocks and MIDI-CI announces.

The decoder's tables are made with it, so decoding allocates nothing and never
panics: a note past its table takes the oldest's place, which is counted, so
the newest notes are the ones a note-off finds, and a SysEx past its
buffer, cut short, or begun on another group while one is under way is dropped
and counted.

The engine decodes every block's MIDI once into a `MidiList` that lives with
the processor, and a block hands it out as `Midi` (D23). `Midi::dropped`
counts the block's losses apart by kind, in a `Dropped` of three counts, each
in messages:

- Messages lost before they were decoded, whose content no one knows, so a
  note-off may be among them and leave its note sounding.
- Whole SysEx messages dropped.
- Notes that lost their place in the decoder's table, which still sound.

Only the first can leave a note sounding, so a plugin or a voice helper can act
on it without the false alarms a single count gives. A long SysEx or a dense
run of notes would otherwise look like a lost note-off.

**Alternatives.** The alternatives were MIDI 1.0 bytes with accessors, as JUCE
hands them, which D114 rules out; values at their widths, raw, which leaves
every plugin to scale them and to know which rest at a centre; a note named by
its key alone, which loses the second note on a key and a host's note ids; a
note's own message named by its id alone, which has nowhere to put a controller
sent before its note; a message no host named sent to the newest note on its
key, which MIDI 2.0's shared per-note controllers contradict and which misses a
note in its release; one such message for each note the decoder holds on the
key, which misses a releasing note too, so a plugin must apply the message by
key anyway; and the packets alone, with no decoder, as VST3 and CLAP hand their
events, which leaves every plugin to read MIDI 2.0's bits and to track its
notes. The cost of the choice is the `f32`: a 32-bit value read and sent again
keeps 24 of its bits, so a plugin that needs it exact sends the packet it came
in.

### D117. An instrument's voices

**Question and C++ Seam.** How does an instrument give its notes voices?
(D112, D116) JUCE's `Synthesiser` hands each note to a `SynthesiserVoice` and
renders them into the processor's buffer. It reads MIDI 1.0 alone: a note by its
key and channel, each pedal as a switch, and a note's own expression only in
`MPESynthesiser`, a class of its own. The C++ Seam had no voices, and the MIDI
probe kept a table of its own, some 90 lines of the plugin.

**Rust.** `hapto-midi`'s `Poly<V, L>`, holding a plugin's `Voice<L>`s, each
told when its note starts and when nothing holds it any more, asked to render
and asked whether it is done. `Poly::play` takes a block's audio and its
MIDI, as `self.voices.play(block.audio, block.midi)`, so a processor that
sends MIDI keeps its block's `midi_out` in sight and every processor writes
the same one line: it cuts the audio at each message with `Spans`, acts on
each, renders the voices between, and answers `Status::Sleep` once none
sounds. `handle` and `render` do the two halves, for a plugin that
loops over spans itself. `Spans` moved down to `hapto-midi` and `Status` to
`hapto-audio` for it, and `hapto-host` re-exports both. `Poly` is generic over
the layout as well as the voice, so `handle`, which renders nothing, knows
which voice's methods to call. The layout is `StereoOut` unless named, on
`Voice`, `Poly` and `VoiceAudio` alike, since most instruments are stereo:
`impl Voice for Sine` and `Poly<Sine>`. A `NoteTracker` follows `Poly`'s notes
by the rules below, and a plugin without `Poly`'s voices uses one on its own
(D137).

A note-on takes an idle voice, then a released one, then one only a pedal
holds, then one whose key is held, the oldest of each first. A second note-on
on a key that sounds starts a second note beside the first, as MIDI 2.0 and a
merged track send, but a note only a pedal holds is released when its key is
struck again, and its damper falls whatever the pedals do, so a key played again
and again under the pedal doesn't stack its notes until they take every voice.
JUCE's `Synthesiser`, which a reader may know, does the same.
A note-off ends the note that its id names on its key, so notes that share an
id, as `NoteOn::new` makes them, end one key at a time. The sustain pedal is
continuous: a voice is released once neither its key nor a pedal holds it, and
the expression's damper follows half pedal. The sostenuto pedal holds the
notes whose keys are down as it goes down, and a key it holds, struck again,
rings on while the pedal stays down, as a piano's does, because the new note
takes the pedal's hold from the note it lets go. All Sound Off frees a
channel's voices at once, Reset All Controllers resets what MIDI 1.0's
recommended practice resets and none of MIDI 2.0's per-note controllers but
pressure, and All Notes Off and the mode messages end the notes whose keys are
held, within their group.

`Poly::reset` is for a processor's reset, after a host stops processing. It
frees every voice with no release and returns each channel's bend, pressure
and pedals and every key's per-note bend to rest, so nothing that sounded
before the stop sounds on after it. It keeps what a sender sets once and
doesn't send again: the ranges, the tunings, volume, pan, the sound
controllers, the MPE zones and each key's other per-note controllers,
such as a tuning table that a MIDI 2.0 sender sends once as a per-note pitch
for each key, or a drum kit's pan for each key. It keeps the modulation wheel
and expression too, because a player leaves them where they are and a
keyboard sends neither until it moves, so clearing them would stop a vibrato
and jump the level to full at each stop. So it is not Reset All Controllers,
which a sender chooses to send. The example synth, the MIDI probe and the
instrument template call it from their processor's reset.

The instrument template declares a bypass, because a host that bypasses a
plugin with none stops calling its `process` and so hands it no note-off then.
While bypassed its voices go on playing and reading every message, and the
block is cleared after, so a key or a pedal let go during a bypass is let go
when the bypass ends.

A per-note controller belongs to its key, as MIDI 2.0's appendix on per-note
messages reads it: a note starts from what its key's last note was left at, one
other than pressure may come before its note does, and per-note management's
reset returns the key to the defaults, the sounding note too unless it was
detached. Two things stay with a note. Its pressure is its own, so the key's
next note starts with none of its own and reads its channel's, because the
specification assumes pressure back at 0 when a note ends, and a
drum module that chokes a cymbal at full pressure never sends that 0, which
would otherwise mute the cymbal's next hit. A pitch that its note-on carries
beats the one its key was left at, since it is the newer. A per-note
message that names no note, as a MIDI 1.0 keyboard's poly aftertouch does, is
for every note on its key that per-note management hasn't detached, releasing
ones included, as `NoteKey` says (D116). So `Poly` keeps whether each note was
detached, since the decoder doesn't. A table of the 256 keys last written
keeps them, made with the `Poly`. A note its host names, as VST3's are, starts
from the defaults and keeps its own alone, since such a host means each note's
expression for that note. A message with a host's id is for the newest note
with that id on its key, a releasing one included when it is the newest,
because a host may give a new note the id of one still in its release.

`Expression` is what a note plays at, worked out for each span. Its pitch starts
from its key in equal temperament, or from its note-on's pitch attribute, or
from its own pitch message, and adds its own bend times the per-note bend range
(registered controller 0/7, 48 semitones until set, as MPE's notes have), the
channel's bend times its range, and the channel's fine and coarse tuning, the
coarse one as the whole semitones in its top 7 bits, because MIDI 2.0 leaves the
bits below them undefined. Pressure, timbre (controller 74) and pan (controller
10) are the note's own once it has had one, its channel's until then, and `get`
reads any control change the same way, falling back to the controller's default.
A voice reads a parameter with the parameter's own `get`, so `hapto-midi`
depends on no parameter crate. Polyphonic modulation, which CLAP sends and
Hapto's other formats don't, waits for the CLAP exporter.

A voice renders into a `VoiceAudio`, the span's audio in the processor's own
layout with a gain for each channel from the note's pan, at constant power:
the left gain is the cosine of an angle that runs from zero hard left to a
quarter turn hard right, and the right gain its sine, so a centred note is at
-3 dB on each side and has the power of one panned hard. A note so keeps its
loudness as a player or a part moves it across the field. A mono layout, and
each channel past the first two, plays at full level, and the gains are worked
out once a span. Its frames add a mono voice's sample at those gains through
`AddSample::add_scaled`, so a voice in any layout is placed with no code of
its own, and one that places itself, such as a voice that plays a stereo
recording, writes `audio_mut`. A voice's own test makes an `Expression::at` a
key and a `VoiceAudio` of its own, with no `Poly`.

MPE is off until a plugin turns it on with `Poly::with_mpe`, a code hook on
the `Poly` rather than a setting. With it on, each group starts with MPE's
default layout, a lower zone of 15 member channels under channel 1, and an MPE
Configuration Message, registered controller 0/6 on a zone's master, moves the
zones, shrinking one the other would overlap, and returns the zone's bend
ranges to MPE's 48 semitones for its members and 2 for its master. A
configuration message that changes a zone releases at once the notes on that
zone's channels, as they were and as they become, whatever holds them, and
returns the bend, pressure and pedals of each channel that joins or leaves a
zone's members to rest, at MIDI 1.0's bend range of 2 once it is in no zone.
It does both because MPE asks a receiver to stop the notes and reset the
controls of a channel that enters or leaves its control. Otherwise a note that
its old master's pedal held would hang, and a plain keyboard on a channel that
left would bend by a member's 48 semitones. A bend range sent on any member
channel sets every member of its zone, since MPE allows a zone's members no
range of their own. A note on a member channel reads its bend, pressure and
controllers from its own channel, adds its master's bend to its pitch, answers
its master's pedals and its notes off and sound off messages, and reads a
controller its own channel has not set from its master's. From its note-off,
or from a zone change that releases it, it keeps
the bend, pressure and timbre that its channel had then, as MPE says a
released note must, because the controller gives the channel to its next note
while a pedal or a long release still sounds this one. It keeps that bend in
semitones, so a bend range sent while it rings doesn't move it. Its master's
bend still reaches it. With MPE off, a configuration message changes nothing.

`Poly::new` allocates the voices and the tables. `play`, `handle` and `render`
allocate nothing and never panic. A voice adds nothing once it is done, since
`Poly` frees it after the span it rendered, and a sound that went on would
change with the host's block size. For the same reason a voice resets in
`start` everything its sound depends on, such as its phase, because a voice
that went quiet still renders to the end of its span.

`hapto-host`'s `play::Play`, under its `test-host` feature, plays a plugin in a
test as an exporter does, through the standalone exporter's engine: MIDI 1.0's
bytes through the same upgrade as a host's, MIDI 2.0's messages, notes named
as VST3 names them, with their tuning and pressure, and any typed message as
the packets that `MidiOut::send` makes of it, each at a frame of the whole
play, in blocks of any sizes, into a `Sound`. The example synth's
tests hold a phrase to the same sound, bit for bit, in every form and at every
block size, and hold `Play`'s named notes, which it builds by hand, to what the
VST3 exporter makes of a host's. `Play` is not a host: it keeps the packets at
one frame in the order they were sent, where the VST3 exporter hands over a
frame's controllers first, and it never cuts a block into pieces.

A test reaches the plugin itself through `Play` too. `with_plugin` runs a
closure with the plugin on its main thread, and `tick_until` ticks the plugin
until its work is done or the play's patience runs out, which is 10 seconds
unless `with_patience` sets it. A test of learn, or of the MIDI that a command
sends the processor, then has the engine run learn and that MIDI in their
places. A render plays the notes that the plugin sent before it however many
ticks ago, because a play ticks about ten times faster than a host, whose block
drops a note after 30. `with_plugin` takes the play by `&mut`, so the closure
can't reach the play again. `tick_until` fails the test when a tick had a fault,
as a render does for a block.

An effect's test plays through `Play` as well. `render_through` takes a slice
for each input channel of the play's layout and plays them in the play's
blocks, where `render` plays silence in. `Sound::rms` gives the level of the
loudest channel over any frames, which one loud sample doesn't decide as it
decides `peak`, and it is NaN once a channel holds one over those frames, so
`rms` never reads an output that blew up as quiet. A format's test host, such
as `vst3::TestHost`, plays an effect through that format, with a parameter by
its host id and raw channels back.

**Open.** A test writes a parameter through `Play`'s app as a host does, in
the host's 0 to 1, and `Play` has no write in real units of its own.
`Sound::peak` and `is_silent` skip a NaN sample, where `rms` keeps it, so a
render of nothing but NaN is silent by them, and whether a render panics on a
sample that is not finite is not settled. A voice
written for any layout, `impl<L: Layout> Voice<L>`, needs
its layout named to call its methods in a test of its own. `Poly::play` does
not read the block's count of lost messages, so a note-off among them leaves
its note sounding until All Notes Off, All Sound Off, a reset or a steal ends
it. A tuning of the plugin's own, a pitch for each key, is kept inside
`hapto-midi` and set by no plugin yet. A VST3 host's tuning expression of zero
would move a note off it, because the exporter makes VST3's tuning, which is
relative to the note, an absolute pitch from the key number. A pan change
steps the gains at its message, which can click on a note that is sounding.
MIDI's recommended practice for pan (RP-036), whose curve the gains follow,
asks that such a note move without one.

**Alternatives.**

- Leaving voices to each plugin, as the MIDI probe did in some 90 lines of its
  own. Each instrument would write again which voice a note takes, what holds
  it, the pedals, the per-note controllers and MPE, and a slip in any of them
  is a note that a player hears stuck or bent. One `Poly` gets them right
  once, under its own tests, and the probe, the synth and the instrument
  template share it.
- Voices rendering in `AnyLayout`, whose frames are some 80 times slower than
  a typed layout's.
- A scratch buffer for each voice, mixed by `Poly`, a copy per voice per span
  that leaves a stereo voice nowhere to write.
- Per-note controllers kept by the note alone, as VST3 keeps them, which
  loses those sent before their note and the key's state MIDI 2.0 defines.
- A `render` generic in the layout, which leaves a voice written for one
  layout unable to name its channels.
- Stealing by level, as the probe did, which asks every voice a question only
  some can answer.
- MPE on by default, which reads a plain keyboard's channels as notes of a
  zone and gives a channel's bend 48 semitones where MIDI 1.0 gives it 2.
- `play` taking the whole block through a type of its own, which kept the
  block's `midi_out` out of a processor's sight and gave the call a second
  spelling for a processor that sends MIDI.
- The balanced pan law, the default of JUCE's panner, which keeps both sides
  at full level at the centre, so a note there is 3 dB louder than one panned
  hard and swells as it passes the middle.
- A test that builds a `Driver` and runs learn's audio side itself, to arm
  learn or to call a command. It repeats the engine's order by hand and proves
  that order, where a test through `Play::with_plugin` proves the engine's.
- `Event::of`, an event from a typed message that fits one packet, for a test
  that drives a processor itself. `Event` lives in `hapto-ump`, which the
  typed messages' crate depends on, so neither crate can give it that method,
  and `MidiOut::send` already puts any message, a SysEx's several packets
  included, on a test's `EventList`.

[History](decision-history.md#d117-an-instruments-voices)

### D118. The computer's MIDI devices on Linux

**Question and C++ Seam.** How does `hapto-midi-devices` reach the MIDI devices
of a computer running Linux? (D114, D115) The C++ Seam had no app. midir and
RtMidi read Linux's MIDI through ALSA's sequencer as MIDI 1.0 bytes, and so does
JUCE's device layer. Since kernel 6.5 the sequencer also carries UMP, and
translates between a MIDI 1.0 client and a MIDI 2.0 one itself. Measured on
kernel 7.0, it scales values as the Default Translation does, with two
differences. It holds a data entry MSB sent alone until a new parameter number
comes, letting any notes and controllers sent in between go first, where D114
sends it at the block's end. And it makes a note-on at velocity 0 a note-off at
velocity 0, where D114's note-off has half velocity. Not every kernel has the
UMP side: Debian 13's is built without it (`CONFIG_SND_SEQ_UMP`) and without USB
MIDI 2.0, while Ubuntu's has both from 24.04 on. alsa-lib added the sequencer's
UMP calls in 1.2.10, which Debian 12 and Ubuntu 22.04 predate.

**Rust.** The backend is ALSA's sequencer, through `alsa-sys`'s bindings, with
`unsafe` in the backend's module alone, as WinMM's is. The sequencer shares a
device with every app that subscribes to it, PipeWire's and JACK's bridges among
them, whereas a raw MIDI device opens for one app at a time. It carries software
ports as well as hardware ones, and its System client announces every client and
port that comes, goes or changes.

Each open device has a sequencer client of the app's own, named after the app,
with one port connected to the device's and a thread that waits on it, so each
device owns what it opened, as a WinMM one does. The kernel numbers 64 clients
of apps across the system. An app with all 16 of its inputs and 16 of its
outputs open holds 34 of them, with the two that read and watch the list, and an
open that finds none left is refused for no memory.

An input's client speaks the device's own MIDI version, so the kernel translates
nothing. A MIDI 1.0 device's events become bytes through alsa-lib's MIDI event
decoder and are read with `ByteStream` onto group 1, as WinMM's are, and each
input's `Upgrade` translates them by D114, so a keyboard plays the same here, on
Windows and in a host. A MIDI 2.0 device's packets go into the ring as they
came, on their own groups, as D114 keeps every group a source has. Where the
kernel refuses a MIDI 2.0 client, the input opens as MIDI 1.0 and the kernel
translates. The UMP calls are looked up when first needed rather than linked.
Rust links a Linux binary to bind every function it calls as the binary loads,
so a linked UMP call would keep the app from starting on an alsa-lib older than
1.2.10; looked up, the app starts there and reads MIDI 1.0.

A device's `DeviceId` is built from a key for its port. A card's port is keyed
by its card, found in sysfs so the key survives the card's renumbering, and by
the port's number. A USB card whose device has a serial number is keyed by the
device's vendor, product and serial, so a keyboard keeps its id in any socket;
any other card is keyed by where it sits on its bus. A software port is keyed by
its client's name and its own. A device's shown name is its port's, or its
client's for a MIDI 2.0 device's endpoint.

A MIDI 2.0 device shows in the sequencer as one client with a port for the whole
endpoint and one for each group. Where the app's clients can speak UMP, the list
holds the endpoint's port, so the device opens once with all its groups; where
they cannot, it holds the groups' ports. Every port another app may subscribe to
is listed, in each direction it allows, except the System client's. No other app
may subscribe to the app's own ports, so no list holds one, and each reads only
what its device sends and what the System client announces, passing over
anything another app sends to it directly. The client that reads the list is
kept for the app's life, since a client opened and closed for each look would
itself mark the list changed every time. If it cannot open, the next look tries
again, so the list fills once, say, the sequencer's module loads.

The watch, a client of the app's own, subscribes to the System client's
announcements. Each that a port came, changed or went, or that a client changed
or went, marks the list for the next tick, as WinMM's notice does. A client that
comes has no ports yet, so its own announcement marks nothing; its ports' do. An
overrun of the watch's room marks the list too, since a dropped announcement may
have changed it.

An input's thread wakes as events come and stamps them then. Its client asks for
room for 2,000 waiting events, the kernel's most, where the kernel gives 200
unless asked. A SysEx takes one event's room for each 28 bytes, so the room lets
a dump that comes at once wait while the thread wakes. alsa-lib reads through a
buffer made as long, so a SysEx another app sends as one event, as RtMidi and
midir do, is never too long to read. An overrun ends any SysEx under way, on
every group, with the part that came, and the rest of it is passed over, so the
reader never holds a SysEx with a hole; a WinMM driver's error ends one the same
way. The input subscribes to the System client's announcements before the
device, so it cannot miss the news that the device's client or port went. That
news marks the input left, and the next tick closes it. After an overrun, which
may have dropped the news, the input asks whether the port is still there.

An output's client speaks MIDI 1.0, since the output's thread downgrades each
event, and the kernel upgrades it for a MIDI 2.0 device. The thread sends
through the same feed as WinMM's (D115), so each event goes at its frame's
time, a message on a SysEx's group ends the SysEx under way there, and the
thread keeps what the device holds down. The audio thread wakes it with a
non-blocking eventfd; for an event due later, its wait's timeout wakes it, to
within the system's timer slack. The kernel hands a card's port each event
whole, and drops an event that does not fit the room left in the device's
buffer, a page by default. So a SysEx goes out in pieces of 256 bytes, and the
output stays no more than half a page ahead of a MIDI cable's 3,125 bytes a
second; a device that says it is full is given time to drain. A send waits out
that pace itself, and a close stops a SysEx between two pieces. The output
hears the System client's announcements before it connects to the device, and
asks after an overrun, as the input does.

A close ends the notes and pedals that the output left on, from the feed's
table, and nothing else. The sequencer shares a device among apps, so turning
every note off would cut off another app's notes too. The client never blocks
in a send, the thread waits only for the pace, and a send gives up a second
into the close, so a close ends however the device drains. An input's close
leaves a SysEx under way with no end, and its close's mark breaks the SysEx in
the reader (D115), as on WinMM.

The app opens the computer's MIDI devices through this backend on Linux (D119).
The backend's tests make sequencer clients of their own, MIDI 1.0 and MIDI 2.0
ports that stand in for devices, so they need the sequencer (`/dev/snd/seq`) but
no hardware; GitHub's runners have a kernel built with no sound, so CI's Linux
and coverage lanes run them in a VM booted with Ubuntu's generic kernel. Miri
cannot call into alsa-lib, so under it Linux has no backend.

Open: MIDI 2.0 out. A MIDI 2.0 device takes the writer's MIDI 1.0, which the
kernel upgrades by its own rules; it could take the block's MIDI 2.0 as it is.

Open: a device faster than a cable, which still takes a long SysEx only at a
cable's rate.

Open: the kernel's own queue, which could stamp what comes in and time what goes
out in place of the threads' clocks.

Open: a SysEx a MIDI 2.0 device sends on two of its groups at once does not
reach the block whole, since `InputsReader` finds the SysEx it holds by its
packets' forms alone, whatever their group; holding a SysEx for each group would
mend it.

**Alternatives.** The alternatives were raw MIDI (`midiC*D*` and `umpC*D*`),
which one app holds at a time, has no software ports and tells of devices
through udev alone; one client for the app, letting the kernel translate, which
plays a keyboard differently than D114 does on every other path; one client for
the app with the kernel's conversion off, which also reads a MIDI 1.0 device
untranslated, but routes every device's events through one table the app's
threads share and sends every output from one event pool, which one slow
device's SysEx could fill; PipeWire's own MIDI, which carries UMP but reaches
only a system running PipeWire, whereas the sequencer runs under PipeWire, JACK
and bare ALSA alike; JACK's MIDI, which carries MIDI 1.0 bytes and only while a
JACK server runs; midir, for the reasons D115 gives; the `alsa` crate's
sequencer wrapper, which is safe but has none of the UMP calls; keying every
card by where it sits, which forgets a keyboard moved to another socket; a
close that turns off every channel's notes, as a WinMM reset does, which cuts
off another app's notes on a device they share; and a close that sends
nothing, as midir and RtMidi do, which leaves on every note the app left on.

### D119. The app, the dev host and the VST3 editor on Linux

**Question and C++ Seam.** How do the standalone app, the dev host and a
plugin's VST3 editor run on Linux? (D53, D74, D101, D110, D111) The C++ Seam had
no app or dev host, and its VST3 editor was JUCE's, which attaches to an X11
window on Linux.

**Rust.** Every window is an X11 window. That covers the app's window, the
dev host's windows and the VST3 editor, which attaches to the host's X11
window (D101). On a Wayland desktop they run through XWayland, which GNOME,
KDE and most other compositors run by default. The page
is a WebKitGTK view, with GDK limited to its X11 backend, so the page can be
embedded in an X11 window on a Wayland desktop too.

Inside a host there is no other choice, because every Linux host gives a
plugin's editor an X11 window. VST3 3.8 added a Wayland surface
(`WaylandSurfaceID`), but the plugin must draw on it through a connection that
the host opens (`IWaylandHost`), and GTK draws only through a connection of its
own, so the view declines it, and a host that offers both gives the view an X11
window. The dev host embeds the plugin's VST3 view, so its windows are X11
windows as well. The app could open a native Wayland window, but the page would
then need a second way to open, which only the app would use.

This has two costs, which every Linux host and plugin also has today. At a
fractional scale, such as 125% or 150%, GNOME stretches an X11 window, so it
looks blurred unless the user turns on GNOME's native scaling for X11 apps. KDE
lets X11 apps draw at the real scale. Input methods for Chinese, Japanese and
Korean also work less well through XWayland.

The page runs in a helper process, `hapto-webview-helper`, which the plugin's
bundle is to carry beside its module. One helper shows every open page of a
plugin in the host's process, because WebKitGTK expects one process alone to
use a data folder (D103). The first editor to open starts it, the editors
talk to it over a Unix socket, and it exits once the last of them closes. The
host's process loads no GTK, for three reasons:

- GTK 3 can't run in a process that has GTK 2 or GTK 4 loaded, and Ardour
  and Mixbus use GTK 2.
- GTK's start replaces GDK's event handler, which a host that draws through
  GDK itself, as REAPER does, needs for its own windows.
- GDK ends the process at an X error that nothing traps, as when a host
  destroys its window while the page is still in it.

JUCE 8 also runs its WebKitGTK view in a child process. The helper shows each
page in a GTK plug inside the host's X11 window, because closing wry's own X11
embedding ends the helper's process. It traps every X error, so a host that
destroys its window under a page doesn't end the plugin's other pages. A close
waits until the helper has taken the page out of the host's window, because
the host may destroy its window as soon as the close returns. The helper
starts without the host's library paths and GTK settings, such as
`LD_LIBRARY_PATH`, `GTK_PATH` and `GDK_BACKEND`, because a host such as Ardour
points them at copies in its own bundle, which the system's GTK and WebKitGTK
can't load. When a page has loaded, the helper sends the host's window a
message that no host acts on, and again half a second later. A bug in JUCE's
event loop, seen in JUCE 8.0.12's AudioPluginHost and fixed in JUCE 9.0.5, can
leave the X events of the plug's arrival unhandled until another event
arrives. The message makes JUCE handle them, so the editor doesn't stay blank
until the pointer moves. The second covers a host that is still busy when the
first arrives. Hosts keep the JUCE they were built with, so the helper still
sends them.

GDK scales a window only by a whole number, so the helper zooms the page by the
rest of the host's scale, and the page lays out in the same CSS pixels as on
Windows. WebKitGTK also scales a page's text by GTK's font DPI divided by 96,
and a desktop raises that DPI with its scale, so the text would be scaled twice
and wrap where it doesn't on Windows. The helper sets its own font DPI to 96, so
the text grows only with the rest of the page.

The page holds the keyboard from a click until the hand-back (D107) by
selecting key events on its plug's window only then. X sends a key to the
window under the pointer when that window is inside the focused one, and
passes it up to the first window that selects it, so at other times a key
pressed over the page reaches the host's window. The helper never moves X's
focus, which the host and the window manager own, because a page that took
it would keep the keys from the host's own fields after a click on the page.
So while a field holds the keyboard, a key pressed with the pointer beside
the page reaches the host. Of the plugin's pages, only the one clicked last
holds the keyboard. GTK counts a plug as active only when an XEmbed embedder
says so, and hosts aren't XEmbed embedders, so the helper sends its own plug
XEmbed's activate and focus messages at a click, and their opposites at the
hand-back. The page then knows when it has the focus
(`document.hasFocus()`), which the page's transport needs before it hands
the keyboard back.

The page works in a GTK 2 host such as Ardour, because the host's process
loads no GTK 3. Ardour takes its single-key shortcuts, such as the space bar
and Return, before a plugin's window gets them, so those keys don't reach a
field on the page until the user turns on the keyboard button in the plugin's
window. Ardour treats every plugin editor that isn't built with GTK this way,
so the page does nothing of its own about it.

WebKitGTK draws the page in software unless the page asks for the GPU with
`Page::with_hardware_acceleration`. Its GPU path showed a blank page on a
VirtualBox machine's GNOME desktop and is known to on some NVIDIA drivers,
and JUCE turns WebKitGTK's hardware acceleration off for the same reason.
The editor starts the helper with `WEBKIT_DISABLE_DMABUF_RENDERER` set,
because WebKitGTK's own setting can be set only once wry has built the view,
and set then, it left the page unanswered.

The VST3 exporter ticks each instance from its host's run loop (D53). The
dev host runs its test host's run loop at each of its ticks (D111).

The app plays through cpal's ALSA host, on ALSA's default device, because ALSA
works on every Linux system. On a PipeWire desktop, ALSA's default device goes
through PipeWire. With `hapto-standalone`'s `pipewire` feature, the app plays
through PipeWire directly, with a client of Hapto's own. The app is then a node
in PipeWire's graph. The node's description, which desktops show, is the
plugin's name, and its `node.name` is the plugin's id. The session manager
links the node to the default output and moves it when the default changes, so
the app needs no code of its own to follow the default. The node plays two
channels at the rate that PipeWire's settings name for the graph, and PipeWire
mixes them into the output's own channels. The feature is off by default,
because building PipeWire's bindings needs libclang and the headers of
PipeWire 0.3.49 or newer. `cargo hapto dev --audio pipewire` turns it on for
its build. As the app connects, it also checks that the system's libpipewire
is 0.3.49 or newer, because an older one lacks a field of the buffer that the
app reads.

The app's `--audio`, or `App::with_audio` in the app's code, names the audio
system. Without either, the app plays through PipeWire if it was built with
the feature, PipeWire is running, and PipeWire's graph has an audio output. It
plays through cpal's default host otherwise. The check for an audio output is
for a desktop that runs PipeWire only to share the screen and plays its sound
through PulseAudio. Each audio system implements one interface in the app's
device module, so the app and the dev host use cpal's hosts and PipeWire in
the same way. Hapto's own clients are listed in one table there, which JACK's
client is to join.

PipeWire reports an error on the app's node, such as the session manager
finding no output for it, as a change of the stream's state. The node stays
connected, so the app prints the error and plays on. A node that PipeWire
disconnects, as when PipeWire restarts, is opened again at the next look
(D110). A look checks only that PipeWire's socket exists, in each place where
libpipewire looks for it. The app waits at most 2 seconds for PipeWire at each
step, because each wait blocks the main thread. The steps are the check as the
app starts, reading the settings as it opens the node, and connecting the
node.

JACK is to come later, through a client of Hapto's own as well. A running JACK
server holds the sound card, so neither the ALSA path nor PipeWire reaches it,
and JACK's users expect an app to appear as a JACK client with named ports.
PipeWire also provides JACK's API through its own JACK library, so JACK
programs run on most desktops without a JACK server.

Through ALSA, the app's audio thread runs at normal priority. cpal raises a
thread through RTKit, over D-Bus, only for a raw hardware device, and skips the
ALSA plugins of PipeWire and PulseAudio and `dmix`, because a raised thread that
feeds a sound server can invert priorities. ALSA's default device on a desktop
is one of those, and the sound server reads the app's audio from a buffer on a
real-time thread of its own. cpal's `realtime-dbus` feature would help only a
raw device, and it would make every Linux build of an app need D-Bus's headers,
so it is off. Through PipeWire, the node's process callback runs on PipeWire's
data thread, which PipeWire's own `module-rt` makes real-time through RTKit or
the user's limits, as it does for every client. A real-time thread through
JACK is to come with JACK's client.

The app's window is winit's, through its X11 backend. winit's X11 backend loads
libxkbcommon-x11 when the window opens and panics if the library is missing,
which it is on some desktops. The app checks for it first and names the package
to install. The page's helper goes beside the app's executable or the plugin's
module, where the editor looks for it, and `cargo hapto dev` and `build` put it
there (D109).

Open: nothing ships an app with its helper yet, so the tests name the helper.
A host that runs as a Flatpak, as Bitwig Studio, Ardour and REAPER can, has no
WebKitGTK 4.1 in its runtime, so the helper can't start there and the editor
fails to open with that reason. On NVIDIA's drivers the page is unchecked. Of
the hosts, JUCE's AudioPluginHost 8.0.12 and Ardour 9.0.0 are checked. REAPER,
Bitwig Studio and Mixbus, which is built on Ardour, are not. In a VM's GNOME
session, the app's PipeWire node plays, follows a new default output and plays
again after PipeWire restarts. The app falls back to ALSA there when PipeWire's
socket exists but nothing serves it, and when PipeWire's graph has no audio
output. The linux lane runs a PipeWire of its own, with a null sink as its
audio output and WirePlumber. There a test starts and drops the node three
times, once under valgrind, and the app and its dev host play through it. When
the user's settings for PipeWire or its session manager give the node a target
that doesn't exist and set `node.dont-fallback`, the session manager removes the
node, and the app opens it again at each look, as it does for any output that
fails once it has opened. This is kept, because the case is rare and the app
plays again by itself once the target exists. In a desktop login there,
PipeWire's `module-rt` raises the node's data thread to real-time priority
through RTKit. RTKit doesn't raise a program started over ssh, because polkit
counts it as remote.

**Alternatives.** The alternatives were native Wayland windows, for the editor
or for the app alone, WebKitGTK in the host's process, wry's own X11
embedding, and ALSA alone, which the paragraphs above turn down.
JACK's or PipeWire's own API alone was turned down too, because each reaches
only a system that runs its server. cpal's PipeWire and JACK hosts were turned
down, because neither can name the app's node, client or ports after the
plugin, and cpal's PipeWire thread is real-time only with D-Bus.

[History](decision-history.md#d119-the-app-the-dev-host-and-the-vst3-editor-on-linux)

### D120. The app, the dev host and the VST3 editor on macOS

**Question and C++ Seam.** How do the standalone app, the dev host and a
plugin's VST3 editor run on macOS? (D53, D74, D101, D103, D105, D110, D111) The
C++ Seam had no app or dev host, and its VST3 editor was JUCE's, which attaches
to an `NSView` on macOS.

**Rust.** The VST3 exporter's timer (D53), its module's entry points, the data
folder (D103), the page, the VST3 editor, the standalone app and its dev host,
and the VST3 bundle are built on macOS.

Hapto supports macOS 14 and later, on Apple silicon and on Intel Macs. macOS 14
is the first release whose WebKit gives a page a data store named by an id, so
on every supported Mac each plugin's page keeps its storage in a store of its
own, through one code path. On macOS 13 and older, wry gives the page the app's
default store instead. `cargo hapto build` builds the module for macOS 14
(D109). Cargo doesn't build a crate again when `MACOSX_DEPLOYMENT_TARGET`
changes, so the command sets the variable only for its builds for each processor
with `--target`, whose folders no plain `cargo build` writes. `dev` builds the
app as Cargo does, for Rust's default deployment target, which is macOS 11 on
Apple silicon.

Every window is an AppKit window. That covers the app's window, which winit
opens, the dev host's windows and the VST3 editor, which attaches to the
`NSView` that the host passes (D101). AppKit makes and changes views only on
the main thread, which is where VST3 calls the view and where the app runs its
event loop.

The page's WKWebView, which wry places in the host's view, lives in the host's
process, and WebKit runs the page itself in processes of its own. Every Mac
host already runs AppKit and its main run loop, which is all that WebKit needs
from the host's process, so the page needs no helper process of Hapto's, as it
does on Linux (D119), and the editor's tick has nothing to dispatch for it.

wry reads the window of the host's view as it builds and places the page. So
the editor refuses to open in a view that is in no window, with that reason,
and doesn't place a page whose view has left its window. When WebKit's process
for a page ends, as when it crashes or the system ends it to free memory, the
editor reports at its next tick that the page has gone, as it does on Linux
when the page's helper exits.

Each plugin's page keeps its storage, such as `localStorage`, in a WebKit data
store named by a version 8 UUID made from the path of the `WebKit` folder in
the plugin's data folder (D103), so it is apart from every other plugin's page
and from the host's own web views. WebKit keeps every store inside the app
that shows it, in a folder below `~/Library/WebKit` named after the app, and
offers no public way to name another folder. As a result, on macOS what a page
stores in one host, or in the standalone app, isn't there in another, while on
Windows and Linux every host shares the plugin's data folder.

At the hand-back (D107), the editor makes the host's view the window's first
responder again, so the host's own key handling gets the keys.

The VST3 exporter ticks each instance from its own run loop timer on the main
thread (D53). The SDK defines `IRunLoop` for Linux alone, so a Mac host passes
none, and none is needed. The dev host's test host runs no run loop on macOS
either. A Hapto module is never unloaded on macOS, because dyld never unloads an
image that has thread-local variables, and Rust's standard library gives every
module some (D105).

The app plays through cpal's CoreAudio host, on the system's default output, and
follows a new default as it does on Windows (D110). CoreAudio calls the app's
audio callback on a real-time thread of its own, so the app raises no thread's
priority itself. The window has winit's default menu. AppKit handles its Quit by
ending the process before `run_app` returns, so the app keeps its saved block as
its event loop ends, however it ends (D110). The computer's MIDI devices are to
come through a CoreMIDI backend of the device layer (D115), and until then the
app lists none on macOS.

A VST3 bundle on macOS holds the module in `Contents/MacOS`, named after the
plugin's file, with an `Info.plist` and a `PkgInfo`. The `Info.plist` names the
plugin's id as the bundle's identifier, its file name as its name, the package's
version as numbers alone, and macOS 14 as the oldest release. So a plugin
crate's manifest needs an id for a macOS bundle. The bundle installs to
`~/Library/Audio/Plug-Ins/VST3`, or to `/Library/Audio/Plug-Ins/VST3` for every
user (D109). The module is a universal binary, one file that `lipo` joins from a
build for Apple silicon and one for Intel Macs, so one bundle loads in a host on
either kind of Mac, and in a host that runs under Rosetta. A debug bundle is
universal too, because the build for the second processor adds only about ten
seconds from cold. The builds need Rust's standard library for both targets,
which the command checks for before it builds anything. Before the bundle is
signed, its extended attributes are cleared, because `codesign` refuses a file
with Finder information. It is signed ad hoc, because macOS on Apple silicon
loads no code without a valid signature. That is enough on the Mac that built
it. A plugin that people download needs a signature with a Developer ID and
Apple's notarization, which are to come later.

The dev host shows the bar's page and the settings window's page in WKWebViews
in the app's process, and attaches the plugin's VST3 view to a child view below
the bar (D111). It lays that view out in points, because on macOS a VST3 view
gives its size in points and an AppKit view's frame is in points too, so the
layout doesn't depend on the display's scale.

wry defines its Objective-C classes with objc2's `define_class!` and names none
of them, so objc2 names each after its Rust path and wry's version, such as
`wry::wkwebview::class::wry_web_view::WryWebView0.57.4`. Only the URL scheme
handler's class name carries the module's address. The first module that opens
a page registers the classes, and every later module that links the same
version of wry reuses them, so its pages run the first module's code. objc2
reuses the classes on purpose, and this works only while their data has the
same layout in each module.

On a Mac with macOS 26.3, the layout matched for modules built with Rust 1.88
and Rust 1.99, and the pages of both worked in either order. On the same Mac, a
data store named by a UUID kept a page's storage between runs, another app with
the same UUID got an empty store, and a library with thread-local variables
stayed loaded after `dlclose`, while one without them was unloaded.

On the same Mac, JUCE's AudioPluginHost 9.0.6 put its view in a window before
it attached the editor, and the example gain's page had its first `ready`
answered 138 ms after the editor opened. A test plugin with a blank editor
ticked about 60 times a second with that editor open or closed.

On the same Mac, the app followed a new default output within a second. When the
output's rate changed, cpal reported that the stream had to be built again, so
the app dropped it and played again at the new rate at its next look.

On the same Mac, pluginval at strictness level 5 and the Steinberg validator,
with its 47 tests, passed the bundles of the example EQ and the MIDI probe,
which each passed `codesign --verify --strict` and `plutil -lint`. The Steinberg
validator passed them as an arm64 program and as an x86_64 one under Rosetta.
AudioPluginHost kept running, with the gain's editor open, while the gain was
installed again.

On the same Mac, the dev host ran the gain through VST3, with the gain's page in
its view below the bar, and through the C interface. The app's test checked that
the app and the dev host each kept its block when its stdin closed and when the
app menu's Quit ended it.

Open: a Rust release that changes the layout of `Mutex` or `HashMap`, which
wry's view holds, would break the classes' reuse, and the fix belongs in objc2
or wry. A host that attaches the view before it puts the view in a window gets
no page, and which hosts other than AudioPluginHost do so is unchecked. The page
and the dev host are unchecked on a display with a scale of 2, as on a Retina
display, because the Mac they were checked on has only displays with a scale
of 1. Whether WKWebView in a host's process loads a dev server's page over plain
`http://127.0.0.1` (D26) is unchecked too. Under `cargo hapto dev` the app runs
from a numbered copy (D109), so the app's menu and the Dock show the copy's
name, such as `hapto-example-gain-standalone-1`.

**Alternatives.** The alternatives were:

- A helper process for the page, as on Linux, which keeps no toolkit out of the
  host's process on macOS, since every host runs AppKit already, and would need
  another process's view in the host's window.
- macOS 12 as the oldest release, with each page kept apart in the host's
  default store through an origin made from the plugin's id. That works, and
  Audio Units take MIDI 2.0 from macOS 12, but it is a second code path for
  the page.
- WebKit's private calls that name a store's folder, which would let every host
  share a page's storage but may change with any release of macOS.
- A module for arm64 alone, which an Intel Mac, or a host that runs under
  Rosetta, can't load.

[History](decision-history.md#d120-the-app-the-dev-host-and-the-vst3-editor-on-macos)

### D122. The Audio Units exporter

**Question and C++ Seam.** How does a plugin reach Logic, GarageBand and the
other Audio Units hosts without JUCE? (D53, D59, D62, D86, D100, D101, D114,
D120) The C++ Seam built its Audio Units through JUCE's wrapper, and Hapto's
JUCE adapter still can (D62, D65), but then a plugin needs JUCE and CMake in its
build for the hosts that load only Audio Units.

**Rust.** `hapto-host`'s `au` feature builds a native exporter of Audio Units
version 2, and `export_au!` exports a plugin through it. The exporter builds on
macOS alone, and on any other system the macro exports nothing (D123). On macOS
it refuses to build a crate built with `panic = "abort"`. The exporter is a
shell over the same engine as the VST3 exporter.

The macro exports one factory function, `HaptoAudioUnitFactory`, which the
bundle's `Info.plist` names. The factory makes one allocation for each instance,
with AudioToolbox's interface at its start, and `Close` frees it. Each selector
counts itself as in progress from its first line, so a `Close` that arrives
while one is in progress, from inside it or on another thread, releases the
engine and leaves the allocation in place, because that call still holds it. The
component's type follows the plugin's category and MIDI. An effect with no MIDI
input is an `aufx`, an effect with MIDI input an `aumf`, and an instrument an
`aumu`. An effect needs a layout with inputs, because Logic and `auval` refuse
an effect without an input bus, so `export_au!` refuses to build one. The lookup
returns each selector's function under the selector's own prototype, which takes
the instance as a reference. It returns null for a selector that the type has no
use for, because AudioToolbox and `auval` treat an offered selector as
supported, so an `aufx` offers no MIDI selectors.

`Open` builds the engine bound to the thread that calls it, as VST3's
`initialize` does, and starts the engine's timer on that thread's run loop
(D53). A main-thread selector called on another thread is refused, which counts
as a fault, but when the bound thread is the process's main thread, `Initialize`
and `Uninitialize` from another thread run there. macOS's out-of-process hosting
opens a component on the main thread of the process that hosts it and calls
`Initialize` from a thread of its own, so the call hands its body to the main
thread through the main dispatch queue and waits. A body that the main thread
hasn't started within two seconds never runs, and the call is refused with
`kAudioUnitErr_CannotDoInCurrentContext`, because the main thread may be waiting
for the caller. The render and the parameter and MIDI selectors take no lock and
allocate nothing. The MIDI selectors may be called on any thread, so they put
each packet in a queue, and the next render takes them out. A non-real-time
selector holds no lock while it calls the plugin, another unit or a host's
callback.

Each bus takes 32-bit floats, native, packed and non-interleaved, as Apple's
base classes take them, and its format changes only while the instance is
uninitialized. The component publishes the plugin's layouts as its channel
counts. A plugin with an input bus starts it at the first layout that has
inputs, and leaves the layouts without inputs out of its channel counts, because
the bus always has channels. An input that another unit feeds takes that unit's
format, which a host can't set while the connection lasts, and a connection that
changes it notifies the format's listeners. `Initialize` builds the processor
for the buses' formats and for the maximum frames per slice, which is 1,156
until the host sets it, and at most Hapto's own limit of 65,536 (D72). A render
keeps the order of Apple's base classes. It makes its checks, calls the
notifications before it, pulls the input through a connection or a callback,
plays the block, and calls the notifications after it. It checks its frames
against the buffers that `Initialize` made as well as against the maximum,
because a host may set another maximum while `Initialize` runs. An instrument
whose input nothing feeds renders with silent input, an input that its source
marks as silence is silence, and an output that the plugin leaves silent is
marked so. A render whose input can't be pulled still plays its block on silent
input and returns the pull's error, so the MIDI that waited for the block
reaches the plugin on time and the host's buffers hold this block's output. The
first error of a failed render is kept until the host reads it. An
`Uninitialize` from a callback of the instance's own render is refused, because
it would wait for that render forever.

A plugin with a bypass parameter is bypassed through it, and the host's bypass
property and the parameter follow each other. A plugin without one has its input
passed through. Either way the plugin receives no MIDI while bypassed, and it is
reset as it comes out of bypass, as Apple's base classes reset it.

The parameters are listed in declaration order under their host ids, in their
own units, with each one's range, unit, default and text from its declaration. A
skewed range gets the display curve whose middle lies nearest its own, such as a
logarithmic one for a frequency, so a host's own slider and automation lane
follow the skew. A host's write lands at once, so a read returns it. A scheduled
ramp lands at its end value, and a scheduled event that names no parameter
leaves the others to apply. An edit that the plugin makes reaches the host
through `AUEventListenerNotify`, as a gesture's begin, value and end.

The component reports MIDI 2.0 as its protocol to a host that sets MIDI 2.0
as its own (`kAudioUnitProperty_HostMIDIProtocol`), and MIDI 1.0 to every other
host. AudioToolbox converts the MIDI that a host sends to the protocol that the
component reports, as `MusicDevice.h` says. So a MIDI 2.0 host's MIDI arrives as
it was sent, and a MIDI 1.0 host's arrives as MIDI 1.0, which the engine
upgrades (D114), as D121 chose for CoreMIDI, so that a keyboard plays the same
in every format.

Apple's header says that a host sets its protocol before it initializes the
instance. AudioToolbox on macOS 26.3 returns no error to a host whose value the
component refuses, and keeps the host's value as its own, so the component
takes every value that a host sets:

- A value other than MIDI 1.0 and MIDI 2.0 counts as no protocol, which gives
  MIDI 1.0.
- While the instance is uninitialized, the component reports from the value
  that the host set last.
- `Initialize` latches that value, and the component reports from it until
  `Uninitialize`, because AudioToolbox reads the component's protocol at each
  `Initialize`.
- When the protocol that the component reports changes, the listeners of
  `kAudioUnitProperty_AudioUnitMIDIProtocol` are notified.

The component takes the host's messages and event lists at their frames of the
next render, before `Initialize` too, as JUCE's wrapper takes them. It takes a
SysEx at the start of the next render, after `Initialize` only, as Apple's base
classes take it. A SysEx longer than the engine takes whole is dropped and
counted, as the other formats drop it.

A plugin that sends MIDI, or replies to MIDI-CI (D24), names one MIDI output
and offers both of the output callbacks that Apple's header defines:

- The event list's block (`kAudioUnitProperty_MIDIOutputEventListCallback`)
  receives MIDI event lists in the host's protocol, with what the UMP and MIDI
  2.0 Protocol specification allows in each. A MIDI 2.0 list holds MIDI 2.0's
  channel voice messages as the plugin sent them, and MIDI 1.0's upgraded as
  the engine upgrades a host's (D114), with what each group's messages
  selected kept from block to block. A MIDI 1.0 list, for a host that set MIDI
  1.0 or no protocol, holds MIDI 1.0's channel voice messages as they were
  sent, and MIDI 2.0's downgraded by the Default Translation (D114). Both hold
  the utility, system, SysEx, flex data and stream messages as they were sent,
  and drop the types that the specification reserves.
- The packet list's function (`kAudioUnitProperty_MIDIOutputCallback`)
  receives MIDI 1.0 bytes, downgraded the same way. Each SysEx goes whole in a
  packet of its own, joined for each group, and every group goes into the one
  byte stream.

The component calls them as follows:

- When both are set, it calls the event list's block alone, as JUCE's wrapper
  does. `AUAudioUnit.h` says that the framework gives an Audio Unit both
  blocks, and it and `AudioUnitProperties.h` say that the framework converts
  what the Audio Unit sends to the host's protocol.
- It calls a callback in the render, after the block plays, with the render's
  time stamp, and each packet's time stamp is its frame in the render, as
  Apple's header describes.
- The packets are in time order, as CoreMIDI requires, and those at one frame
  in the order that the plugin sent them.
- `Initialize` makes the lists, 64 KiB each, whether or not a callback is set
  yet, so a callback that a host sets at any time, after `Initialize` too,
  takes effect at the next render.
- A render whose MIDI out fills a list passes it on and goes on in an empty
  one, so nothing is dropped for lack of room beyond the block's own (D23).
- A host's set of a callback returns once a render that is under way has
  finished, so a callback that the host replaced or cleared is never called
  after its set returns, and the host may free the callback's data then. A
  render counts itself as started before it reads the callbacks, so the set
  waits without holding the render's buffers, which would make a render that
  started meanwhile fail.
- A message that its list can't carry, a SysEx that a join drops, and the
  packets of a list whose callback returns an error are counted as lost. Only
  the exporter's tests read the count.
- A reset forgets what the upgrade and the joins keep.

For `kAudioUnitProperty_MIDIOutputBufferSizeHint`, the component returns four
messages for each packet of a block's MIDI out, the most that a packet
downgrades to, because `AUComponent.h` documents
`kAudioUnitErr_MIDIOutputBufferFull` for a component that sends more than the
framework's default buffer holds. A host's set of the hint changes nothing. On
macOS 26.3, a host reads the hint as the component returns it, in process and
out of process, but the hint doesn't raise AudioToolbox's limit out of
process, which follows.

The class info holds the keys that every component's state has, with the
parameters in the base classes' layout under `data`, and Hapto's saved block
under `hapto-state`. A restore prefers Hapto's block, then the one that the JUCE
adapter's component saved under `jucePluginState`, then `data`. It takes version
0 and version 1, which an AUv3 writes, and refuses another component's state.
The component lists the plugin's factory presets, and a host's present preset
from 0 loads one (D160). The preset that a host sets below 0 is a name that the
class info keeps. When state that the host doesn't list changes, the
listeners of the class info and of the present preset are notified, because
Logic listens to the preset alone. While a gesture is open, the notification
waits until the gesture ends, because Logic records none of a gesture's changes
when the preset changes inside it, as clap-wrapper found. A host's set of a
format, the maximum frames, the bypass, a bus's allocation, the offline flag or
the host's protocol notifies the property's listeners only when its value
changed. A connection, a render callback, a MIDI output callback and a preset
notify theirs on every set, and a restored class info notifies the present
preset's, as Apple's base classes notify them. A listener that an earlier
listener removed during the same notification isn't called.

A plugin that makes an editor offers it as a Cocoa view, and one that makes none
offers no view, so the host shows its own controls. The engine asks the plugin
for its editor when the instance opens, on the instance's main thread, and keeps
it for the first view, so a host may ask on any thread whether there is a view.
The view factory and the view are Objective-C classes made at run time, a
factory for each plugin and one view class. The factory's name holds a token of
the plugin's type and of the loaded binary, and the view class's name a token of
the binary, so two plugins, or two builds of one, never share a class. The
runtime puts a class made at run time in the main bundle, so the `CocoaUI`
property names that bundle, as JUCE's wrapper does. The factory describes itself
with the plugin's name, which a host shows for the view. It finds its instance
through a private property, whose value carries the plugin's token too, so one
plugin's factory never reads another's instance.

The view holds the editor's slot and the instance's engine. A host gets the view
from the factory and only then puts it in a window, and the page's WebView opens
only in a view that is in a window, so the editor opens when the view first
moves into one. macOS's hosting service, which runs a component out of process
for Logic Pro and GarageBand, makes and places the view the same way. A view
that leaves its window keeps its editor until it is freed, and a view that moves
into a window again tells the editor its size again, because the WebView doesn't
place itself while it is in no window. The editor opens in a child view that
fills the view, because the WebView keeps a strong reference to the view that it
opens in, and that reference to the view itself would keep the view alive after
the host lets it go. The view passes the editor the size that the host gives it,
in points (D101), and closes the editor when it is freed on the main thread.

AudioToolbox frees an instance at `Close` even while the host still shows its
view, so the engine's release closes each editor that is still open and marks
its slot as released before the engine can be freed. A release that leaks the
engine, such as a `Close` on another thread, marks no slot, but the engine stays
allocated and records that it was released. So a view checks its slot and then
the engine before it opens the editor, and opens nothing for a closed instance,
even when the host puts the view in a window later. The view holds no reference
to the engine while the editor opens, because a host may close the instance from
inside the open, and then it counts no fault for the open. The engine closes
editors at its release for every exporter, but a VST3 host meets it less often,
because a VST3 view keeps its component alive.

On a Mac mini with macOS 26.3, `auval -strict` passed the example gain as an
`aumf` and the example EQ as an `aufx`, each built into a bundle by hand.
AudioToolbox there hands a host's `MusicDeviceMIDIEvent` and `MusicDeviceSysEx`
to the event-list selector, one packet a call, and refuses a SysEx before
`Initialize` itself. The exporter's tests register their plugins in the test's
own process with `AudioComponentRegister` and drive them through AudioToolbox,
and the engine's shared tests run through it as well. The allocation gate
renders through it, with MIDI out through each callback.

AudioToolbox on that Mac also stands between a host and the component's MIDI,
as follows. Apple's headers document the conversions.

- AudioToolbox handles a host's reads of the host's protocol itself, and
  returns the value that the host set. It passes every value that a host sets
  to the component, returns no error to the host whatever the component
  returns, and reads the component's protocol at each `Initialize`.
- AudioToolbox converts a MIDI 2.0 event list to MIDI 1.0 for a component that
  reports MIDI 1.0. For one that reports MIDI 2.0, it converts MIDI 1.0
  messages and event lists by CoreMIDI's rules, so MIDI 1.0 that a MIDI 2.0
  host sends reaches the plugin as D121 describes CoreMIDI's translation, not
  as D114's.
- Whichever output callback a host sets, AudioToolbox sets both of the
  component's to its own, so the component sends event lists. AudioToolbox
  passes on what the component sends in the form that the host's callback
  takes. A host's event list block receives a message at a time. A host's
  packet list function receives the messages at one frame in one packet, and
  a SysEx longer than about 1,000 bytes in several.
- AudioToolbox refuses the event list's callback from a host that set no
  protocol with `kAudio_UnimplementedError`. It refuses the packet list's
  callback the same way from a host that set a protocol but not the event
  list's callback first. When it refuses a callback, it first passes the
  component its own callback again, or null when it has none.
- AudioToolbox refuses a host's clearing of either callback the same way.
  Then the component's next MIDI out crashes in AudioToolbox's code. So the
  exporter's tests clear callbacks, and set the packet list's callback alone,
  in the component itself, past AudioToolbox.
- AudioToolbox passes a host's reads of the buffer size hint to the
  component. In process, it took a render of 2,048 messages through each
  callback with no error, whether the component returned a hint or not.
- Out of process, AudioToolbox passes at most a fixed amount of MIDI in a
  render back to the host and drops the rest, with a render status of 0. A
  host's event list block received at most 128 messages of a MIDI 2.0 event
  list of two-word messages, and 146 one-word messages of a MIDI 1.0 list,
  which both fit a buffer of 4 KiB of event packets, an inference from the
  counts. A host's packet list function received about 2 KB, such
  as 131 calls of 12 bytes or 56 Replies to Discovery of 33 bytes. The limit
  stayed the same with blocks of 256, 1,024 and 2,048 frames, with a buffer
  size hint of 64 and of 1,000,000, and with output lists of 1 KiB, which the
  component passed in several calls for each render. In process, every
  message arrived.

A component can't tell whether AudioToolbox loads it out of process, so the
exporter sends at most 96 packets of MIDI-CI's replies in a render (D24),
which leaves room for 32 of the plugin's own messages in a MIDI 2.0 event
list. A plugin that sends more MIDI than the rest of that room in one render
loses what passes the limit whenever AudioToolbox loads it out of process,
which the component can't prevent.

Open: clap-wrapper's source says that Logic may call `Initialize` on a worker
thread while the editor runs. When Logic opened the instance on its main thread,
the call now runs there, but whether Logic does so is unchecked. The view is
unchecked in a real host. A render's error reaches the host when it reads it,
but no listener is notified of it from the render thread. Automation that a host
recorded against the JUCE-built component doesn't reach this one's parameters,
because JUCE names each parameter by a hash of its own. The context name, the
CPU load and AUv3 are to come.

Open: no real host has been checked to set MIDI 2.0 as its protocol, so MIDI
2.0 in is checked only through the test host and AudioToolbox.

Open: MIDI out is unchecked in a real host, and so is the packet list's
callback alone, which AudioToolbox on macOS 26.3 never sets alone. On macOS
26.3, a host that clears a MIDI output callback crashes in AudioToolbox's code
at the component's next MIDI out, as it did with Hapto's component, and whether
a host clears one is unchecked.

To confirm, each chosen by one owner:

- MIDI 2.0 reported only to a host that sets MIDI 2.0 as its own protocol, and
  MIDI 1.0, which the engine upgrades, to every other host
- every value of the host's protocol taken, a value other than MIDI 1.0 and
  MIDI 2.0 counted as no protocol
- the host's protocol latched at `Initialize` until `Uninitialize`
- the listeners of the component's protocol notified when it changes
- a read of the host's protocol refused, as Apple's header makes it a property
  that a host only sets
- MIDI out through both callbacks, in the host's protocol through the event
  list's and in MIDI 1.0 bytes through the packet list's
- each callback called in the render with the render's time stamp
- the event list's block alone when a host sets both callbacks
- MIDI 1.0's channel voice messages upgraded for a MIDI 2.0 list, with each
  group's state kept from block to block
- the protocol's other defined types in an event list of either protocol as
  they were sent, and the reserved types dropped
- a callback that a host sets after `Initialize` taking effect at the next
  render
- a host's set of a callback waiting for a render under way, by a count of
  renders
- a render whose MIDI out fills a list going on in another
- one MIDI output for every group, named "MIDI Out"
- the groups merged into one byte stream in a packet list, with a join for
  each group
- the MIDI output and its callbacks offered only by a plugin that sends MIDI
  or replies to MIDI-CI
- the packets in time order, and those at one frame in the order sent
- each SysEx whole in a packet of its own in a packet list
- what the MIDI out loses counted, for the exporter's tests alone
- the buffer size hint at four messages for each packet of a block's MIDI out,
  with a host's set of it changing nothing
- a budget of 96 packets of MIDI-CI's replies in each render, which leaves 32
  of the 128 messages that AudioToolbox passes out of process for the
  plugin's own MIDI, chosen in the implementation

**Alternatives.** The alternatives were:

- AUv3 first, an app extension that runs in a process of its own. It needs an
  app to contain it and classes that the system loads, and every host on the
  Mac that loads AUv3 loads AUv2 too.
- JUCE's wrapper through the C interface (D64), which works now but puts JUCE
  and CMake in the plugin's build.
- An unbound engine for every plugin that is `Send`, as the C interface builds,
  which would serve a host that initializes on another thread, at the cost of a
  second way to build the engine.
- Classes defined with objc2's `define_class!`, whose names are fixed when
  Hapto is built, so two Hapto plugins in one host would collide.
- MIDI 1.0 reported to every host, as at first, which loses MIDI 2.0's widths,
  per-note controllers and note attributes from a MIDI 2.0 host.
- MIDI 2.0 reported to every host, which would have AudioToolbox upgrade a
  MIDI 1.0 host's MIDI by CoreMIDI's rules, so a keyboard would play
  differently in Audio Units than in every other format.
- Both callbacks called when a host sets both, which sends a host that keeps
  both every message twice, or the one that the host set last.
- One list for each render, sized for the block's whole room, which a MIDI 1.0
  host's downgrade can outgrow fourfold, or dropping what doesn't fit, which
  loses MIDI that the block held.
- An output for each group, as VST3 has an event bus for each, which no Audio
  Units host is known to read.
- A host protocol other than MIDI 1.0 and MIDI 2.0, or a change while
  initialized, refused, as the first form had it. AudioToolbox hides the
  refusal from the host and keeps the host's value, so the component could
  report MIDI 2.0 to a host that set MIDI 1.0, whose MIDI 1.0 would then reach
  the plugin by CoreMIDI's rules.
- The host's protocol followed while initialized, which would change the
  protocol under AudioToolbox, which reads it at `Initialize`.
- MIDI 1.0's channel voice messages put in a MIDI 2.0 list as they were sent,
  which the UMP and MIDI 2.0 Protocol specification forbids, and the
  protocol's other types dropped from a MIDI 1.0 list, which the specification
  allows there.
- A set of a callback that holds the render's buffers until a render under way
  finishes, as `Uninitialize` does, which would make a render that started
  meanwhile fail. A set that returns at once would leave a window of one
  render in which the old callback may be called.
- What the MIDI out loses reported as a fault, or to the plugin, which can't
  act on it.
- No buffer size hint, which AudioToolbox on macOS 26.3 doesn't
  need, but which `AUComponent.h` documents for a component that sends more
  than the framework's default buffer holds.
- A budget for the replies of all 128 messages, which leaves the plugin's own
  MIDI no room in a render that sends a burst of replies, or a smaller one,
  which leaves it more room but sends a burst over more renders. A budget
  that follows the buffer size hint doesn't help, because AudioToolbox doesn't
  size its limit by the hint.

[History](decision-history.md#d122-the-audio-units-exporter)

### D123. The Audio Units bundle

**Question and C++ Seam.** How does `cargo hapto` lay out, install and validate
a plugin's Audio Unit? (D120, D122) The C++ Seam's components came from JUCE's
CMake, whose settings repeat the plugin's codes, type and name for the bundle's
`Info.plist`.

**Rust.** On macOS, `cargo hapto build` lays out a `.component` bundle beside
the VST3 bundle when the plugin crate exports an Audio Unit. The component holds
the same universal module, because the two formats' entry points have names of
their own, and its `Info.plist` adds an `AudioComponents` entry to the VST3
bundle's keys. It has the same identifier as the VST3 bundle and is signed ad
hoc as that one is (D120).

`export_au!` puts a record of the component in the module, in a section of its
own, `__DATA,__hapto_au`. The record holds its own format and version, then the
component's type, subtype and manufacturer codes, the vendor, the plugin's name
and the component's tags, from the plugin's `INFO`, and the command reads it
from the build for Apple silicon. So the entry matches the code, including the
type, which follows the plugin's MIDI input (D122). A module without a record
gets no component. The command links no Hapto crate, so it keeps its own copy of
the record's format, and a golden record,
`crates/host/tests/fixtures/au_record.bin`, binds the two copies: `hapto-host`'s
tests check that a record matches it, and `cargo hapto`'s tests parse it. The
entry names the factory, `HaptoAudioUnitFactory`, takes the package's version as
a number in Audio Units' layout, and tags the component with Apple's standard
tag for its category and for each feature that has one. It doesn't declare the
component `sandboxSafe`, because nothing has checked it inside a host's sandbox.
A sandboxed host, GarageBand among them, may then open it out of process, in a
process of macOS's own that calls `Initialize` from another thread than
`Open`'s, which D122 serves.

The build checks the version before it lays out either bundle, so a version
that Audio Units' layout can't hold fails the build of a plugin that exports a
component, and leaves both bundles as they were. Each bundle is put together in
a staging folder under `target/hapto/` and moves into `target/bundle/` only once
it is whole and signed, so a failed step leaves no half-built bundle. When the
module records no component, the build removes the component that an earlier
build laid out, and an install warns about an installed one, which hosts still
find.

`--install` copies the component to `~/Library/Audio/Plug-Ins/Components`, and
`--install-system` to `/Library/Audio/Plug-Ins/Components`. Then the command
ends AudioToolbox's registrar, which reads the installed components again when a
host next asks, so a host started after the install finds the new build. A host
that has the component loaded keeps the old code until it starts again. An
install tries every bundle whether or not one before it failed. When the
folders for every user refuse the copies, the command prints one set of `sudo`
commands that installs every refused bundle, followed, when a component is among
them, by the `killall` that ends the registrar, which runs as the user.

`cargo hapto validate` installs the component for the user and runs `auval
-strict -v` with its codes twice, in `auval`'s own process and out of process
(`-oop`), because macOS loads some components for a host in a process of their
own. It runs them after pluginval on the VST3 bundle, and runs each validator
whether or not the others passed. `auval` sees only the components that the
desktop session's registrar lists. It works in a desktop session, which CI's
macOS runners have, but over SSH it reports an installed component as missing.
So the command adds that hint to a failure only when `auval`'s output says that
it didn't find the component.

On any other system `export_au!` exports nothing, so a crate writes the line
once, without a `cfg` on the system, as it writes the VST3 one. The examples and
the crates that `cargo hapto init` writes turn `au` on by default. The JUCE
adapter's static library builds with `cabi` alone, so it holds no component of
Hapto's.

On a Mac mini with macOS 26.3, `cargo hapto validate` passed the example gain as
an `aumf`, the EQ as an `aufx` and the MIDI probe as an `aumu`, with no warning
from `auval -strict`, in process and out of process. With its page built, the
gain's view factory loaded and passed `auval`'s check of its Cocoa view. CI's
full run validates the EQ and the MIDI probe on macOS.

On an M4 with macOS 26.3, Logic Pro 12.2 runs a component of Hapto's out of
process, in macOS's hosting service, GarageBand loads it too, and REAPER loads
it in its own process. Each plays it, and the page opens in each one's window.

Open: a component of Hapto's and one that the JUCE adapter built with the same
codes would both be installed under one description, and the registrar would
keep one of them. A component that people download needs a Developer ID
signature and notarization.

**Alternatives.** The alternatives were:

- The entry from `[package.metadata.hapto]`, with a new `midi-input` key, which
  would move a field of `INFO` out of Rust and leave a plugin whose `INFO` is
  written by hand without a bundle.
- A file that a test of the plugin crate writes, as `cargo hapto juce` writes
  `hapto-juce.cmake`, which is one more generated file to keep up to date.
- A module built for each format, which doubles the builds, because one module
  serves both.
- `export_au!` refusing every system but macOS, as D122 first had it, so that a
  crate for every system gates the line on `target_os = "macos"`.

[History](decision-history.md#d123-the-audio-units-bundle)

### D121. The computer's MIDI devices on macOS

**Question and C++ Seam.** How does `hapto-midi-devices` reach the MIDI devices
of a Mac? (D114, D115, D118) The C++ Seam had no app. midir and RtMidi read a
Mac's MIDI through CoreMIDI as MIDI 1.0 bytes, and so does JUCE's device layer.
Since macOS 11, CoreMIDI carries MIDI 1.0 and MIDI 2.0 alike, as UMP in event
lists, and it translates between the two itself, to the protocol that each input
port or destination was created with. On a Mac mini with macOS 26.3, its
translation from MIDI 1.0 to MIDI 2.0 was compared with D114's. It matches for
notes, velocities, controllers, pressure and pitch bend, and it differs in two
ways. CoreMIDI carries a bank select only in the next program change, so it
passes on no controllers 0 and 32, and a later program change carries no bank.
D114 also passes controllers 0 and 32 on as controllers, and it gives the bank
to every later program change on the channel. CoreMIDI also sends a registered
or assignable controller once for each data entry byte, so it sends two when the
high byte (6) and the low byte (38) arrive at the same time, where D114 joins
them into one.

**Rust.** The backend is CoreMIDI, through `objc2-core-midi`'s bindings, with
`unsafe` in the backend's module alone, as in the WinMM and ALSA backends. The
objc2 project's crates are already in the lockfile through cpal, so the backend
adds one crate, `objc2-core-midi`, which the project generates from Apple's
headers as it does the others. It is offered under the Zlib, Apache 2.0 or MIT
licence, as they are, and the app's macOS part of THIRD-PARTY-NOTICES lists it.

The app has one CoreMIDI client, named after the app. CoreMIDI delivers the
notifications of every client in a process on the run loop of the thread that
made the process's first client. On the Mac mini this also held for a client
made with a block, though the documentation of `MIDIClientCreateWithBlock` says
that CoreMIDI chooses the thread. So the backend makes its client on a thread of
its own, which runs its run loop for the life of the process, and runs it again
if it ever returns. The list's changes then reach the app whether or not its
main thread runs a run loop. The client is made before the list is first read,
in case CoreMIDI ties its notifications to its first call of any kind, and a
client that can't be made is tried again at the next call, as the sequencer's
list client is. Apple asks an app not to dispose of its last client, because the
MIDI server may stop, so the client is never disposed of. Each open input is an
input port of that client, connected to the device's source, and each open
output is an output port with a thread of its own. CoreMIDI shares every device
among the apps that connect to it, so no open is refused because another app
holds the device.

The list holds every source and destination that CoreMIDI lists, except those
that are offline or private to the app that made them. A device's `DeviceId` is
built from a key for its endpoint, which is the unique id that CoreMIDI gives
the endpoint. A virtual endpoint, which an app makes, belongs to no device and
may get a new id each time its app runs, so its key is its name. A device's
shown name is CoreMIDI's display name for the endpoint. The list also reads
the entity of each device's endpoint, as the entity's unique id, the endpoint's
index among the entity's endpoints of its direction and the entity's count of
endpoints of the other direction, by which `Device::pair_among` pairs (D115).
Each `Device` keeps them, so a device that the app opened from an earlier read
pairs by the same entity.

CoreMIDI's list is read by index, and an endpoint that an app disposes of
during a read moves every later endpoint down a place, so a read can miss one.
So the backend reads every endpoint of the list first, and again until two
reads agree, at most 32 times, before it reads their properties. It leaves out
an endpoint whose unique id it can't read, because CoreMIDI's list can still
hold an endpoint that an app has disposed of, whose properties are gone. A
live endpoint whose name it can't read is listed with an empty name. The name
is read before the unique id, so an endpoint that goes between the two reads
is left out. An open device's endpoint counts as left by the same rule.

The watch is the client's notification block. It marks the list for the next
tick at each notification that an object was added, removed or changed, that
the setup changed, or that a driver had an I/O error, as WinMM's notice and the
sequencer's announcements do. At a tick, an open device's endpoint is looked up
in the list again only if CoreMIDI has sent a change notification since the last
lookup, and the device closes at that tick if the endpoint has left the list. An
output also counts as left once a send finds its destination gone.

An input's port receives the source's own MIDI version, which the endpoint's
protocol property gives, so CoreMIDI translates nothing. A MIDI 1.0 source's
messages arrive as MIDI 1.0 packets, which the backend moves to group 1, as the
WinMM and ALSA backends put a device's bytes on group 1, and each input's
`Upgrade` translates them by D114. So a keyboard plays the same on a Mac as on
Windows, on Linux and in a host. A MIDI 2.0 source's packets go into the ring as
they came, on their own groups. CoreMIDI calls the port's block with each list
of packets on a high-priority thread of its own. The block takes a lock that a
close also takes, so CoreMIDI's thread can wait briefly for a close, and then
pushes the packets into the input's ring. Each packet keeps the time that
CoreMIDI stamped it with, converted from the system's host time to the crate's
clock, rather than the time the block ran. A list that CoreMIDI hands a block
may hold a packet longer than the 64 words its type declares, so the backend
reads each packet by its own word count. A close disposes of the port and takes
the ring back from the block, so a call that comes after it finds nothing to
push to. A SysEx under way is left with no end, because the close's mark in the
ring breaks it in the reader, as on Windows and Linux.

An output's thread waits on a dispatch semaphore until the next event in its
ring is due or the audio thread signals it. The audio thread signals it without
blocking, because signalling calls into the kernel only to wake a waiting
thread. Once an event is due, the thread sends it through the output's feed,
which every backend shares (D115). The feed downgrades it to MIDI 1.0, joins a
SysEx to send it whole, drops a SysEx and counts it when a message comes on the
SysEx's group, and keeps what the device holds down. The thread hands CoreMIDI
each message at once, in an event list of its own, and each SysEx in lists of
its own. A list holds at most 64 KiB, the most that CoreMIDI takes, so a longer
SysEx goes out across lists, and a SysEx's packets hold no other message, as
CoreMIDI asks. Every message goes on group 1, as it would if sent as bytes to a
MIDI 1.0 device, and CoreMIDI upgrades the lists by its own rules for a MIDI 2.0
device. Unlike the ALSA backend's output, it paces nothing, and whether a slow
device keeps up is unchecked, as an Open below says. A close stops the thread,
which first ends the notes and pedals that the output left on, and nothing else,
because CoreMIDI shares a device among apps, as the sequencer does on Linux. The
close then disposes of the port. `MIDIFlushOutput` is never called, because on
the Mac mini it sent the destination a System Reset.

The backend's tests make virtual endpoints through the app's own client, which
stand in for devices. These are MIDI 1.0 and MIDI 2.0 sources and MIDI 1.0
destinations, so the tests need CoreMIDI's server but no hardware, and they run
in CI's macOS lane. If a test made a client of its own first, on a thread that
runs no run loop, CoreMIDI would deliver the backend's notifications to that
thread, and the backend would never get them.

Four tests check the list's reads while endpoints come and go:

- While another thread makes and disposes of virtual endpoints, the list holds
  none that has gone.
- While twenty endpoints made earlier are disposed of, every read of the whole
  list holds a source and a destination made after them. A read that took
  each endpoint's properties between its reads by index missed them.
- In the same way, every read of CoreMIDI's endpoints alone, with no property
  read, holds the two. It reads often enough that a single read of the list,
  with no second read to agree, missed them in every run on the Mac mini.
- A live endpoint whose app removed its name is listed with an empty name.

The tests make no entity, which would change the Mac's own MIDI setup. So an
ignored test checks by hand, with a device or an IAC bus that a person turns
on, that each listed device keeps the entity that CoreMIDI reports, and that a
source whose entity has destinations pairs with the destination at its index,
or with nothing when that one isn't listed. Miri can't call into CoreMIDI, so
macOS has no backend under Miri.

The app's own UMP endpoint (D158) is a `MIDIUMPMutableEndpoint` on macOS 15
and later, made on the main thread alone, as Apple asks. The list leaves out
its source and destination, and an output on it sends MIDI 2.0 alone, each
message on its group and stamped with the host's time.

Open: MIDI 2.0 out, as on Linux. A MIDI 2.0 device takes the writer's MIDI 1.0,
which CoreMIDI upgrades by its own rules.

Open: a real MIDI 2.0 device and a USB device's unplug and replug are unchecked,
because the Mac mini had no MIDI device. So is whether CoreMIDI keeps a device's
unique id when the device moves to another socket, and whether a USB device's
packets carry the time its driver received them.

Open: another app that sends a long SysEx at once, through a virtual port or the
IAC bus, hands an input more packets in one list than its ring may hold, and
what doesn't fit is dropped. So does the app's own output looped back through
the IAC bus. An input's room must hold such a SysEx whole.

Open: on the Mac mini, a process listed no virtual source that another process
had made, both when the two ran over SSH and when they ran as launch agents, but
a process's own sources were listed straight away. It is unchecked whether this
also holds in a desktop session, where it would hide every other app's virtual
ports from the app.

Open: if other code in the app, such as a plugin's code in the dev host, makes a
CoreMIDI client before Hapto does, CoreMIDI delivers the notifications on that
code's thread, so the list follows changes only if that thread runs its run
loop.

Open: whether a slow device drops part of a long SysEx that is sent to it at
once. No device here could check it.

Open: as on Linux, a SysEx that a MIDI 2.0 device sends on two of its groups at
once does not reach the block whole.

Open: CI's macOS runner is thrown away after each run, so a step there could
add an entity to its IAC Driver through CoreMIDI's setup calls and check the
backend's entities in CI. The call worked on the Mac mini, though Apple
documents it for external devices. Whether the runner's IAC Driver is online
is unchecked.

Open: CoreMIDI's server exits about five and a half seconds after its count of
clients reaches zero, even if a client connects meanwhile, and launchd starts
it again at most every ten seconds. On macOS 26.3, a process whose first
client was made while the server stopped was refused, with -2 or -304, and
was still refused 12 seconds later. So an app that starts in that window has
no MIDI until it starts again, on `main` too. If CI's macOS lane ever shows
it, a background process that holds a CoreMIDI client during the test step
keeps the server running.

To confirm, the choices made beyond the owners' for the list's reads:

- reading every endpoint of the list until two reads agree, at most 32 times,
  and taking the last read when none agree. The alternatives were one read of
  every endpoint before any property, which already ended the misses that the
  tests' opens showed, and a second read only when a read finds an endpoint of
  0. The bound was 8 until two tests that disposed of endpoints at once made
  eight reads all differ
- leaving out an endpoint whose unique id can't be read, and listing a live
  endpoint whose name can't be read with an empty name, the name read first.
  The alternative was leaving out an endpoint whose name can't be read, which
  drops a live endpoint whose app removed its name

**Alternatives.**

- The `coremidi` crate, which wraps CoreMIDI safely but brings crates of its own
  beside the objc2 project's.
- Letting CoreMIDI translate a MIDI 1.0 source to MIDI 2.0, which plays a
  keyboard differently than D114 does everywhere else, as measured above.
- Reading every source as MIDI 1.0, which drops what a MIDI 2.0 device sends
  beyond it.
- A client for each open device, as on Linux, which adds nothing, because each
  open device already has a port of its own, and every client's notifications
  reach the same run loop anyway.
- The client on the app's main thread, whose run loop runs in the app but not in
  a tool or a test.
- Handing CoreMIDI each message stamped with the time it is due, so CoreMIDI
  sends it then. On the Mac mini, a message stamped 200 ms ahead reached a
  virtual destination 200.0 ms later, and disposing of the port cancelled what
  CoreMIDI held for later. But the feed's table of what the device holds down
  would count a note-off as sent before CoreMIDI sent it, so a close that
  cancelled the note-off would leave its note on.
- A close that turns notes off, for D118's reason.

### D124. The computer's MIDI devices through Windows MIDI Services

**Question and C++ Seam.** How does the app reach MIDI 2.0 devices on
Windows? (D115, D118) The C++ Seam had no app, and JUCE's device layer reaches
Windows' devices through WinMM and the WinRT MIDI 1.0 API, which carry MIDI 1.0
alone. Windows MIDI Services, the Windows MIDI service and its API
`Windows.Devices.Midi2`, carries MIDI 1.0 and MIDI 2.0 devices as UMP on
Windows 11 25H2 and later. Microsoft has locked the API and plans to make it
part of Windows in 2027. Until then no installer makes it available to other
programs, so an app has the API only from Microsoft's
`Windows.Devices.Midi2.dll` and `.pri` beside its EXE.

**Rust.** On Windows the device layer has two backends, WinMM and Windows MIDI
Services, and a list reads through one of them for its whole life.
`Devices::with_api` reads through the `MidiApi` that an app asks for, or
returns an `ApiError` that says why the computer can't reach devices through
it. An app keeps to WinMM by passing `MidiApi::Winmm` to `Devices::with_api`,
or to `hapto-standalone`'s `App::with_midi_api`, and the standalone app fails
as it starts, with the reason, if the API that it asks for isn't available.
`Devices::new` reads through Windows MIDI Services wherever `with_api` can open
it, except in Hybrid mode, and through WinMM otherwise. In Hybrid mode a
class-compliant MIDI 1.0 keyboard, on Windows' own MIDI 1.0 class driver,
reaches only WinMM, so a new list keeps the common devices there. The choice
is made on the PC that the app runs on, whatever system built it, because the
bindings come from metadata in the repository and the API is loaded at run
time.

Windows MIDI Services opens when these checks pass, in this order:

- The Windows build, which `RtlGetVersion` returns, is 26200 (Windows 11 25H2)
  or later. Windows 11 24H2 runs the same code but never gets the API, so only
  the build tells them apart.
- The API's class loads, from Windows' own copy or from one beside the app.
  The check calls `windows_core::factory`, which returns an error, because a
  generated call into the API panics when the API is missing.
- Windows MIDI Services isn't set to its Legacy mode, which turns the service
  off. The mode is a registry value, which the service and the drivers read
  too.
- The MIDI service, `midisrv`, exists and isn't disabled, which the service
  manager reports without starting it.

These are the checks of Microsoft's own detection sample, which also uses
Windows MIDI Services in Hybrid mode, and `with_api` opens it in Hybrid mode
too. In that mode, devices on MIDI 1.0 drivers, Windows' own class driver
among them, reach only WinMM, and devices on the service's own MIDI 2.0 driver
reach only Windows MIDI Services, so a list in Hybrid mode holds the second
set. The answer is cached for the life of the process. The calls into the
API's static classes are methods of the value that only the detection makes,
so no generated call runs before the API has loaded. That value proves that
the API's first interfaces loaded, so a call through an interface that a later
release added checks for that interface first. Microsoft once added a method
to a first interface instead, `IsEndpointDiscoveryComplete` after In-box Dev
Preview 8, so a call to it would need a copy of the API from Preview 9 or
later. The backend calls no such method.

The checks run on the caller's thread, and none of them waits for the service.
One backend thread owns the endpoint watcher and the MIDI 1.0 port watcher. It
starts the first time a list needs it and runs for the rest of the process. It
runs in the multithreaded apartment, which then stays for the process, so no
COM reference outlives it. It starts the service when the
service isn't running.

The first list waits for the thread to start the service and for both
watchers to find what is there, so a list through the backend holds the
devices from the start, as a list through WinMM does. On the test guest that
took about a third of a second, and about a second when the service had to
start, against 12 ms and 0.67 s for a list through WinMM. The API's own
`FindAll` took as long. The wait lasts three seconds at most. If the service
fails in that time, or hasn't listed its devices by then, `with_api` returns
an `ApiError` and `Devices::new` reads through WinMM. Later lists don't wait.
Nothing joins the thread, so neither a list that drops nor the app's exit
waits for it, and a panic on the thread is kept as the service's state. Once
the thread has found that a watcher has stopped, `with_api` returns an
`ApiError`, so a later list can read through WinMM.

The watchers keep what a list reads. The API calls their handlers on
thread-pool threads of the app's own process. Each one
reads the endpoint or port that came or changed, keeps what the list needs of
it, and marks every list for its next tick if that changed. A handler drops a
panic in itself, because a panic that reached the API's callback would abort
the app.

No version of the `windows` crate has `Windows.Devices.Midi2`. So `cargo xtask
gen` writes the bindings with `windows-bindgen` 0.101 from the package's
`Windows.Devices.Midi2.winmd`, which the repository carries, and the drift gate
checks them. Older generators write bindings for this API that don't compile.
The generated code calls `windows-core` 0.101, and its collection and time
crates at that version.
WinMM and the checks keep the `windows` 0.62 that cpal, wry and webview2-com
share, so the build holds two versions of `windows-core`.

The endpoints become devices as D118's ports do on Linux:

- A MIDI 1.0 endpoint is listed once for each cable in each direction, a cable
  for each group terminal block, and its input's messages move to group 1 for
  D114's upgrade, as a WinMM port's do. A MIDI 1.0 endpoint that describes no
  cable is one cable on group 1 in each direction.
- A cable takes the name of the MIDI 1.0 port that the service makes for it,
  the name that WinMM shows, which follows the PC's naming setting. The ports
  come from their own watcher, as Microsoft advises, because the service makes
  them as separate devices whose notifications aren't ordered with the
  endpoint's. Until a cable's port has come, the cable takes its block's name,
  or else the endpoint's.
- A MIDI 2.0 endpoint is listed once in each direction that it carries, with
  all its groups and the endpoint's name. The directions come from its active
  function blocks once every block that it declares has come, because the
  service adds them one at a time, and from its group terminal blocks until
  then. An endpoint with no blocks carries both.
- A device is keyed by `wms:` and the service's id for its endpoint, and a
  MIDI 1.0 cable by its group after that. WinMM keys the MIDI 1.0 port that the
  service makes for an endpoint with no driver of its own, such as the General
  MIDI Synth's, by the endpoint's id, so without the prefix a WinMM device and
  one of these would have the same id. With it, a device's id says which API
  opens it. The service keeps a USB device's id in any socket when the device
  has a serial number, as the Xkey25's did on the test guest.
- The list follows the watchers, so a MIDI 2.0 endpoint's devices can change
  after it appears, as its name and blocks arrive, and a cable can take a new
  name when its port comes.
- The service's diagnostics loopback endpoints stay out of the list.

The app has one session in the service, which opens with its first
connection and lasts for the process, as Microsoft asks of a library. The
session takes the app's name, which `set_app_name` sets once for the process,
before the device layer first reads it. Without a call, the name is the EXE's
file name without its extension. `hapto-standalone` sets the plugin's name, or
the one that `App::with_midi_name` gives. ALSA's and CoreMIDI's clients take
the same name. A service that restarts forgets the session and refuses every
connection in it. So a connection that the service refuses in an older
session, to an endpoint that is still listed, is tried once more in a new
session.

An endpoint has one connection while any of its inputs or outputs is open,
which they share. The connection opens with the first of them, on the thread
that opens it, and closes with the last, so no backend thread holds it,
because the API's objects can be used from any thread. A connection is kept
by its endpoint's arrival, which is new each time the endpoint comes. So an
endpoint that went and came back opens on a new connection, even while an
output that was open on the old one hasn't closed yet. The first input is on
the connection before it opens, because messages come as soon as it does. The
service gives no reason when it refuses a connection, so an open that it
refuses returns `OpenError::Gone` if the endpoint has left the list,
`OpenError::InUse` if the endpoint takes only one app at a time, and
`OpenError::Refused` otherwise. The messages arrive through the connection's
`MessageReceived` event, one at a time, on a thread of the API's in the app's
process. The handler copies each one into the ring of each input that it
reaches, at the service's timestamp:

- A MIDI 1.0 cable's input takes the messages on the cable's group, moved to
  group 1 for D114's upgrade, as a WinMM port's are.
- A MIDI 2.0 endpoint's input takes every message as it came, on its own
  group, as on ALSA and CoreMIDI.

The service stamps a message with the performance counter, which the device
layer's clock reads too, from a start of its own, so the message is placed by
how long before now its stamp was. The service keeps a stamp from the past,
and holds a message stamped in the future until then. An input closes at the
next tick once the list no longer holds its device, or once its endpoint has
gone and come back, which ended the connection that it was open on.

Unless the PC sets `UseMMCSS` in Windows MIDI Services' registry key, which is
off by default, Microsoft's thread that receives a connection's messages sets
the whole app's priority class to realtime, or to high without an
administrator's rights, and never puts it back. WinMM on a PC with the service
runs the same code, so an app gets it from either API, as the test guest
showed. Hapto leaves it as it is.

Each output has a thread of its own, as a WinMM output has, which sends each
event through D115's feed when it is due, with the connection's
`SendMultipleMessagesWordArray`, for the service to send at once. Each
message goes in a send of its own. A SysEx goes whole, in as few sends as the
connection's limit on the words of one send allows, and each send holds whole
packets. The first send that fails drops the rest, and so does a close, which
the thread sees between two sends. In Microsoft's code, a send that finds the
service's queue full waits up to a second for room. One that still finds it
full is made once more, as a WinMM send is to a device that says it is busy.
What an output sends follows what its endpoint takes:

- A MIDI 1.0 cable gets D114's downgrade, as a WinMM port does, on the
  cable's group.
- A MIDI 2.0 endpoint gets the block's MIDI 2.0 as it is, on each message's
  group.
- A MIDI 2.0 endpoint that takes MIDI 1.0 gets D114's downgrade as MIDI 1.0
  packets, on each message's group. That is one that negotiated the MIDI 1.0
  protocol with the service, or one that hasn't negotiated and whose group
  terminal blocks declare only MIDI 1.0. The service passes a MIDI 2.0
  endpoint what it is given, so such a device would drop MIDI 2.0 channel
  voice messages.

The service can settle an endpoint's protocol after it lists the endpoint, so
an output's thread reads it again whenever the list has changed. A close ends
the notes and pedals that the output left on, each on its own group, and
nothing else, because the service shares an endpoint among apps, and turning
every note off would also cut off another app's notes. The close waits a
second for the thread. A thread that is still in a send then is left behind,
the writer hands it nothing more, and it gives up its share of the
connection when it ends.

Hapto ships no copy of Microsoft's DLL, and `cargo hapto` puts none beside an
app. An app reads through Windows MIDI Services wherever Windows has the API,
which Microsoft plans for Windows 11 25H2 and later in 2027, and through WinMM
until then, as an app on JUCE's backend for the service does. On the test
guest, Windows 11 26H2 with the service and Microsoft's MIDI tools installed,
Windows registered no class of the API, and Microsoft's own tools carried a
copy of the DLL beside them.

An author who wants Windows MIDI Services before Windows has the API can put
Microsoft's `Windows.Devices.Midi2.dll` and `.pri` beside the app's EXE, and
the backend loads that copy. Whoever ships the DLL takes on Microsoft's go-live
terms:

- The app can be updated to remove the DLL once Windows has the API.
- The app is updated with each further preview of the API.
- The app's customers are told that it uses a preview API, until the DLL is
  removed.
- The DLL doesn't ship to Windows older than 11 25H2.
- Bugs go to Microsoft's MIDI repository on GitHub.
- Once the app is built against the API that ships in Windows, its customers
  are told about the new version.

Microsoft also asks that the DLL not stay on a PC whose Windows has the API.
Once Windows has it, Windows uses its own copy, but only the app's own update
removes the DLL from the PCs that have it. The DLL also needs the Visual C++
runtime, which a Rust EXE alone doesn't.

The backend's tests that need the service run on a PC with Windows 11 25H2 or
later through `scripts/run-midi-services-tests.sh`. The script builds them on
another Windows, fetches Microsoft's package at a pinned version and checksum,
and runs them over SSH, once with the DLL beside them and once without it.
GitHub's Windows runners run Windows Server, which the API doesn't support, so
CI builds the backend and checks its bindings but runs none of those tests.

The app's own UMP endpoint is a virtual device of the service, which D158
describes.

Open: a watcher that stops isn't started again, so a list on the backend keeps
what it last held, and only a later list reads through WinMM.

Open: an output to a UMP device that negotiated the MIDI 1.0 protocol is
checked only in the feed's tests, because the test guest's loopbacks and the
virtual device that a test makes negotiate none.

Open: a list through Windows MIDI Services misses the devices that only WinMM
reaches, such as the GS Wavetable Synth and software that installs as a WinMM
driver, and in Hybrid mode the devices on MIDI 1.0 drivers. A list through
both APIs would cover them.

Open: a SysEx sent in pieces over several sends can interleave with another
app's SysEx on the same group, and no device here has measured what a long
SysEx does to a slow MIDI 1.0 cable through the service. So how an output
sends a long SysEx is undecided.

Open: an open or a close holds the backend's lock while it calls into the
service, so a service that stalls stalls the thread that opens or closes a
device, and every other open and close through the backend.

**Alternatives.** The alternatives were:

- Shipping the DLL with every app, which has every author take on Microsoft's
  terms, often without knowing it.
- `cargo hapto` putting the DLL beside an app that opts in, fetched from
  Microsoft's release at a pinned version. It brings MIDI 2.0 before 2027 to
  the apps whose authors take on Microsoft's terms, but it needs a layout for
  an app that `cargo hapto` doesn't have yet, a download, and Hapto's own
  examples under the terms.
- A backend chosen when Hapto compiles, which can't serve Windows 10 and
  Windows 11 from one build.
- A process-wide setting that forces WinMM. A choice made for each list keeps
  the list consistent with the devices opened from it.
- Windows MIDI Services in Hybrid mode for `Devices::new` too, as Microsoft's
  detection sample does, which leaves class-compliant MIDI 1.0 keyboards out of
  a new list.
- Starting the service as part of the choice, as Microsoft's sample does,
  which would keep the caller's thread waiting for seconds.
- A backend thread for each set of users, joined when the last of them drops,
  which keeps the main thread waiting for a service that is still starting and
  opens a new session each time.
- The COM extensions' callback for MIDI in. It hands over the same buffer with
  the same timestamp and allocates nothing, but it needs interfaces declared by
  hand and `unsafe` code, and a virtual device's own connection needs the
  events anyway.
- Generating WinMM's bindings too, or moving WinMM to `windows` 0.101, which
  would compile a second copy of the `windows` crate beside cpal's and wry's.
- Every endpoint listed whole, MIDI 1.0 included, which makes a four-cable
  interface one input.
- Each group listed as its own device, so the list changes whenever a MIDI 2.0
  endpoint's blocks change.
- A USB device with a serial number keyed by its vendor, product and serial,
  as on Linux. The service already keeps such a device's endpoint id in any
  socket, and the serial comes from the parent device's information, which can
  be missing while the device leaves.
- A cable named after its group terminal block, which gives Microsoft's
  new-style names whatever the PC's setting, so an app's filter written against
  WinMM's names stops matching.
- The MIDI 1.0 ports read inside the endpoint's handler, which races the
  ports' own notifications.
- The service's scheduler in place of the output thread. ALSA's queue and
  CoreMIDI's timestamps could schedule too, but every backend sends from
  D115's feed, so an event leaves at its time in the same way on every
  system.
- A name for Windows MIDI Services' session alone, which leaves the ALSA and
  CoreMIDI clients named after the EXE.
- The connections held by the backend thread, which would make each open and
  close wait on another thread, when the API's objects can be used from any.
- Each `Device` tagged with the API that listed it, in place of the prefix,
  which leaves a WinMM device and a Windows MIDI Services one with one id, so
  `Inputs::close` can't tell them apart.
- `OpenError::Gone` for every refusal, which tells the user that a listed
  device has left.
- A session that closes with the last connection, which Microsoft advises
  against and which still leaves an open connection in a forgotten session.
- MIDI 2.0 as it is to every UMP endpoint, as the plan's seventh decision
  first said, which a device that negotiated the MIDI 1.0 protocol ignores.
- A second feed for packets beside D115's, which leaves the backends that send
  bytes as they were but repeats the feed's timing, losses and held notes.
- Held notes counted by group for outputs alone, which leaves a MIDI 2.0
  input's notes on other groups ended on group 1, on ALSA and CoreMIDI too.
- A first list that fills after `Devices::new` returns, with a method that
  says when it holds what the system had. Code that reads a new list once
  then finds no device on Windows alone.
- A second constructor that doesn't wait, for an app that wants its window at
  once, which gives two ways to make a list.

[History](decision-history.md#d124-the-computers-midi-devices-through-windows-midi-services)

### D125. Typed parameters and the control hook

**Question and C++ Seam.** How does a page step a parameter, reset it or set it
from typed text, and give a control of its own drawing the pointer, the keys and
its ARIA attributes? (B2, B3, D83, D107) Not checked against C++.

**Rust.** In two layers of `@hapto/page`, both over the parameter's own calls,
so a page writes a parameter one way.

- **`useParam` by kind.** `createHooks` takes the generated `PARAMS` beside its
  type, so `useParam` reads each parameter's name, kind and labels. Its result
  is typed by the kind. Every kind has `id`, `name` and `kind`, a bool adds `on`
  and `setOn`, and a choice adds `choice`, `choices` and `setChoice`, typed by
  its labels. A choice's label is read from its position, rounded as Rust snaps
  it, a tie to the even index. A page with no events, commands or values passes
  the map alone, and the compiler infers its type. The other three maps then
  default to `Empty`, which has no keys, so a name passed to their hooks is
  still a compile error (B3). A key that the map lacks reads as a continuous
  parameter named by its key, so a page whose map is older than its plugin still
  renders.
- **Steps, resets and entries.** Every result has `step(n)`, `reset()` and
  `enter(text)`, which send `step`, `reset` and `enter`, three page messages of
  protocol version 4. The native side computes the value and answers as it
  answers a `set`. `Kind::step_by` in `hapto-params` moves a stepped range from
  point to point of its lattice, an end off the lattice being one step past the
  last point, a bool or a choice by one value, and a range with no interval by a
  hundredth of its 0..1, so a skewed range moves evenly along its control. A
  step always moves a value that isn't at the end it moves toward, to the next
  `f32` where the step is too small for an `f32` to show. A reset goes to the
  default. An entry is read in the parameter's units by `ParamDecl::parse_real`,
  or by the declaration's own parse (D145), and text that it can't read changes
  nothing. A bool reads on, true or 1 as on
  and off, false or 0 as off, and any other text as nothing, for a host's text
  entry too (P17). Each one starts from the value that a write compares with,
  which is the value that the page's open drag shows or else the store's. It
  joins that drag, or is a gesture and an undo step of its own. Inside a drag
  `useParam` shows the native side's answer to it, because only the native side
  has the new value, and holds the native side's states again from the drag's
  next `onDrag`. So the page needs no range, step, default or unit, which stay
  in Rust (B3).
- **Before the snapshot** a step, reset or entry waits as a held call does
  (D79), as a barrier. The writes made before it go out before it, and the
  writes made after it go out after it, because the native side computes its
  value from the value before it. Calls and these share one cap,
  `HELD_BARRIERS`. Past it a call is refused, and a step, reset or entry is
  dropped.
- **`useControl(param, options)`** returns the props for an element that the
  page draws. A bool is a switch. A click, Enter or Space turns it over, and on
  a `button` the button's own click does it for Enter and Space. Any other kind
  is a slider. A drag along `options.drag`, vertical by default, moves it with
  the pointer captured, `options.travel` pixels for the whole range and ten
  times finer with Shift. Its gesture opens at the first move, so a click opens
  none. It ends at the release, when the capture is lost, when the control
  unmounts or its parameter changes, and when a press or a move shows that its
  release went elsewhere. The arrow keys move a slider by one step, Page Up and
  Page Down by ten, and Home and End to its ends. The wheel moves it by one step
  for each event, its default prevented, and a double-click resets it. The
  steps of a held key and of a run of wheel events are one gesture, so one undo
  step, where each step alone would be its own. It opens at the first step and
  ends when every key that steps is released and the wheel has been quiet for
  300 ms (`WHEEL_QUIET`), because a wheel has no event for its end. It ends at
  once when the control loses the focus, a pointer presses it, it unmounts or
  its parameter changes. Undo is refused while a gesture is open (D33), so
  during the wheel's quiet time too, and the host hears the parameter touched
  for that long. A held key is tracked by its place on the keyboard, because a
  key's name can change before its release. A page that sets its own `onKeyUp`
  or `onBlur` calls the returned one, which ends the gesture, and two controls
  of one parameter each take a `useParam` of their own, because one result has
  one gesture. The keys and the wheel do nothing during a drag. A slider gets
  `touch-action: none`, so that a touch drag doesn't scroll the page. The
  browser's own drag, of a picture or of selected text, takes the pointer that a
  control captured, so either kind stops it, and text in a control can't be
  selected. The
  element gets its ARIA role, state and the parameter's name, and joins the tab
  order. It needs keys (D107)
  while it has the focus from the keyboard, which `:focus-visible` matches,
  until a pointer presses it. So a click leaves the host's keys with the host,
  as a range input does. The page's own ref for the element goes in
  `options.ref`, because a `ref` prop after the spread would replace the one
  that adds the wheel.
- **The examples.** The template's page draws a knob on its kind's parameter and
  a switch on its bypass, and the example gain's page draws a slider, each in
  its own `main.tsx`, as code the author owns.

Open: where `useControl` stops. A text field stays an `<input>` that calls
`enter`. The wheel moves one step for each event whatever its size, so a
trackpad moves a control faster than a mouse's wheel does, and a parameter with
a fine step moves slowly, as the template's gain does in steps of 0.1 dB. A
key's release that never reaches a control which keeps the focus leaves its
gesture open until the focus leaves or a pointer presses the control, which has
not been seen in a host. A key pressed with the control at the end of its range
sends the host a begin and an end with no value between them, where a step
alone sent nothing, and what a host's touch automation makes of that is not
checked. A parameter that a plugin makes while it runs (D96) is not in the
generated map, so `useParam` reads it as a continuous parameter named by its
key until its name and kind reach the page another way. A plugin sends no
events yet, so the page's bindings type none and export no `useEvent`, though
its commands and values are generated (D126, D128).

**Alternatives.** The alternatives were a package of ready-made knobs, sliders
and switches, which is a library of widgets to style, theme and keep stable; the
hooks alone, which leave every control to write its own pointer, key and ARIA
code; `useSlider` and `useSwitch`, two hooks that an author picks between; a
wheel and Page keys that move a share of the travel, at least one step; a step
that the page computes from the position, which moves by a share of the travel
rather than by the parameter's step; and the range, step and default copied into
the generated map, which a page's own arithmetic would read and which would
drift from Rust's snapping.

[History](decision-history.md#d125-typed-parameters-and-the-control-hook)

### D126. Commands are the plugin's methods

**Question and C++ Seam.** How does a page call the plugin, so that the call
reaches the plugin's own state and the page's types follow the plugin's code?
(B3, D99, D100) Not checked against C++.

**Rust.** Through the plugin's own methods, which the plugin's tick runs.

- **The commands.** `#[hapto_host::commands]` on an impl block of the plugin
  makes each function of the block a command, under its own name, so the block
  is the page's API, and helpers go in another impl block. A plugin has one such
  block. A command is a method that takes `&mut self` or `&self`, or an
  associated function that takes neither, and the block holds nothing but
  commands. The plugin names the block in `Plugin::COMMANDS` with
  `Commands::methods()`. The const is provided, and its default,
  `Commands::NONE`, is for a plugin whose page calls none, so a plugin without
  commands writes nothing. For a block that isn't generic, the macro checks
  while compiling that the plugin's `Plugin::COMMANDS` names the block, so a
  forgotten const fails to build, at the block, with the line to add. The check
  reads the type's `impl Plugin`, so the block's type must be the plugin.
  `Page::command` and the bridge's registry of closures are gone, so a method is
  the one way to add a command.
- **What the macro refuses.** A block that is a trait's impl or holds anything
  but functions, the attribute on a function outside a block, a command that is
  compiled only on some systems, that is generic, `unsafe`, `extern` or
  variadic, that takes `self` by value or as a typed `self`, or a parameter by
  pattern, by reference or as `impl Trait`, or that returns `impl Trait`, and an
  async command that takes `self` (D127). A command compiled only on some
  systems is refused because the page's types would then differ between systems,
  so `cargo hapto check` would fail on the others. The command calls a function
  that has a version for each system instead. An attribute that a `cfg_attr`
  adds to a command is refused only when it is a `cfg`, because any other leaves
  the command on every system. A refused block stays as it was written, with
  the errors beside it, so the compiler reports only the refusal, not the
  errors of code that calls a command.
- **The call.** A page's `invoke` goes from the dispatcher to the editor's parts
  (`EditorParts::call`), and waits there for the plugin's next main-thread tick,
  usually about 16 ms. The tick runs it with the plugin borrowed mutably, after
  Hapto's own tick and before `Plugin::idle`. So it sees a session that the
  host's load restored, and idle sees what it did. The editor's tick then
  answers the page, after the changes that it posts, so the page shows what the
  command changed by the time its call resolves. A write of a parameter or a
  value doesn't wait, because it is no command. So a write that the page sends
  after a call and before that tick takes effect before the command runs, and
  what the command then writes stands. The tick tells the page, so its control
  ends on what the plugin holds, and a page that needs the write to come second
  awaits the call. A plain command returns at once, and an async one's future
  runs on Hapto's runtime (D127).
- **Arguments and results.** The page sends a command's arguments as an object
  keyed by its parameter names, and nothing for a command that takes none. Each
  parameter's type is owned, and serde decodes it. An `Option` parameter may be
  left out, and reads as `None`. A command returns a value, or a `Result` whose
  error is `Display`. An `Err`'s text rejects the page's promise as an `Error`,
  so an outcome that the page acts on, such as a file that isn't there, belongs
  in the `Ok` type as an enum. An argument that doesn't fit, an argument or a
  name that the plugin doesn't have, and a panic each fail the call with an
  error. A panic is a fault of the instance (`Fault::CommandPanic`), and the
  calls after it still run.
- **Tests.** `Driver::call` calls a command on a plugin with JSON arguments, as
  the page's call does, and returns the result that the page would get, so a
  test checks a command's names, encoding and errors with no host (D127).
- **Types.** With `--page-bindings <folder>`, the standalone app writes the
  commands' types into the page's bindings (D128). They hold an interface
  `Commands`, with
  each command's arguments, its result and the first paragraph of its doc
  comment, and a declaration of each type of the plugin's own that they name,
  through ts-rs, so such a type derives `ts_rs::TS`, and the plugin depends on
  ts-rs 12, the version that Hapto uses. An `Option` parameter's key is
  optional. A 64-bit integer is a `number`, as JSON carries it. A `*/` in a doc
  comment is written as `*\/`, so the comment ends only where it should, and a
  type of the plugin's own named `Commands` is refused, because it would clash
  with the interface (D128 lists the bindings' other names). `cargo hapto`
  writes and checks the bindings (D109), so a renamed method or a changed
  argument fails the page's type check (B3). A page takes `useCommand` from the
  bindings, typed by `Commands`, so a command that its plugin adds is typed in
  the page at once.
- **Sessions.** A call can outlive the page session that made it, so its answer
  carries the session, and the dispatcher drops an answer for a session that has
  ended (D99). An answer that the plugin's side drops unsent answers its call
  with an error, so a page never waits for good. A page that reloads before the
  dispatcher reads its `ready` may still get an answer to the earlier page's
  call, whose call ids it counts again, so the page's client ignores a reply
  that arrives before its snapshot. Its own calls go out only after the
  snapshot.
- **One thread.** The plugin stays main-thread state, lent to one call at a
  time, and a command reaches it with no lock. Every format calls the plugin's
  controller side on one thread and wants the host told from it, Hapto's undo,
  gestures, saved state and learn rest on one writer per tick, and a lock that
  worker threads shared would let slow work block the host's main thread.

Open: a plain command that shows a modal dialog holds the plugin while the
dialog is open, and a host's call that needs the plugin is refused as reentered,
as it is during idle. Long work goes in an async command (D127). A type that
ts-rs can't write fails the plugin's build, and two of the commands' types with
one TypeScript name fail the app's `--page-bindings`. A native editor would call
the commands by name with JSON, through its
parts, and no typed call for Rust is designed.

To confirm, the choices made beyond the owner's: commands run before idle rather
than after it, a command's arguments as an object even when it takes one, the
first paragraph of a doc comment in the TypeScript,
`--page-bindings <folder>` in
place of `--param-map <file>`, a fault kind of its own for a command's panic, an
answer posted after its tick's changes, `EditorParts::in_command`, `Plugin:
Sized`, which a const of type `Commands<Self>` needs, a refused block kept as
written, and a reply before the page's snapshot ignored.

**Alternatives.** The alternatives were Tauri's ways and four of Hapto's own.
Tauri lists each marked command again in a handler, runs a command on the main
thread as its message arrives with the app's state behind a lock, runs an
`async` command on its async runtime with a channel for progress, and rejects a
call with its error serialized as data. One of Hapto's own was a call that runs
at once when the plugin is free and at the tick otherwise. Another was a
required `type Commands` in every plugin, which still misses a block that it
doesn't name. Another found the block with no line, through a probe in Hapto's
macros at compile time, which misses a generic plugin's commands without an
error. The last was a `Task` of work on a worker thread followed by steps with
the plugin, which was built and then dropped, because a step can't start more
work, so a pick, decode and keep flow can't be written with it. For a command
compiled only on some systems, the alternative was to keep the `cfg` on its
entry, so that the command exists where its code does, at the cost of page types
that differ between systems. Tauri's core takes that `cfg` on each entry of
`generate_handler!`, because it writes no TypeScript. tauri-specta, which
writes Tauri's TypeScript, lists its commands by path with no `cfg`, so a typed
command exists on every system there too.

[History](decision-history.md#d126-commands-are-the-plugins-methods)

### D127. Long work as async commands

**Question and C++ Seam.** How does a command do long work, such as loading a
file, without blocking the page or the host, and bring its result back to the
plugin and its progress to the page? (D99, D105, D126) Not checked against C++.

**Rust.** As Tauri does it. An async command runs on a tokio runtime, reaches
the plugin through a handle that runs code at the plugin's next tick, and
streams progress through a channel that the page passes.

- **The runtime.** `hapto_host::async_runtime` is a tokio runtime with two
  worker threads, which starts the first time it is needed and which every
  instance of the plugin in the host's process shares, as Tauri's
  `async_runtime` is. Tauri takes a worker for each core, but a host runs many
  plugins in one process, and each plugin's runtime keeps its workers until the
  process ends, so Hapto keeps two. Blocking work goes to `spawn_blocking`'s
  threads, which start as they are needed and end when they are idle. At most
  eight run at once, where tokio allows 512, because a plugin is a guest in the
  host's process, and work past them waits in a queue for a free thread. `spawn`
  and `spawn_blocking` start work on the runtime from code that doesn't run on
  it, and return a `JoinHandle`, whose `JoinError` holds a panic's message and
  converts into a `String`, so `?` passes it on. Tauri's `block_on` and its
  handle to the runtime are left out, because blocking the host's main thread on
  async work freezes the host, and a plugin that needs tokio's own types depends
  on tokio. The runtime's threads run the plugin's code until the process ends,
  so on Windows and Linux starting the runtime pins a VST3 module or a build for
  the C interface, with the call that pins a module once an editor has opened
  (D105).
- **Async commands.** An `async fn` in the commands block is a command whose
  future runs on the runtime, as Tauri spawns an async command on its runtime.
  So the future is `Send`, the code between its awaits never runs on the host's
  threads, and tokio's own functions and the crates built on tokio work in it.
  Its arguments are decoded at the tick, so arguments that don't fit fail the
  call at once, and its result answers the call at the first tick after the
  future ends. It takes no `self`, because the plugin is free while it waits.
  When the instance ends first, its async commands are aborted at their next
  `.await`, because a host adds and removes instances all session, which a Tauri
  app, the whole process, never does. Work that a command starts with `spawn`
  isn't aborted with it.
- **The plugin's handle.** `PluginHandle<P>`, named after Tauri's `AppHandle`,
  is `Send` and `Clone`. A command takes one as a parameter, which Hapto passes
  in by its type, as Tauri passes `AppHandle`, so the page sends nothing for it,
  and an alias of the type works. An async command takes one in place of `self`,
  and a plain one may take one to hand to work that outlives it. `with(f)` sends
  a closure that the plugin's next tick runs with the plugin, after the page's
  calls and before idle, and returns its result as a future. Tauri's
  `run_on_main_thread` returns nothing, because a Tauri app's state is shared
  behind a lock, but a plugin's state is reached only at its tick (D126), so
  `with` returns what the closure returned. `post(f)` sends one with nothing to
  wait for. A thread of the plugin's own keeps a handle from the parts
  (`PluginHandle::of`), for work such as a file watcher's, and the plugin stops
  and joins it when it drops. Neither suits the audio thread, because a send
  allocates and takes a lock, and a debug build panics at one made under the
  audio-thread mark (D67). The closures run in the order they were sent, one
  sent while they run waits for the next tick, and an engine bound to no thread,
  as the C interface makes for a `Send` plugin, runs them at its tick too.
  `EditorParts::in_command` is true while they run, as it is during a command,
  because one may show a dialog. A panic in a closure reaches the code that
  awaits its result, as if that code had called it, and one that nothing waits
  for is a fault of the instance (`Fault::PostedPanic`). Once the instance ends,
  on every path of its release, the closures still waiting never run, even those
  that the tick already took, and the handle returns `Ended`, which converts
  into a `String` too. A panic in the drop of what a waiting closure captured
  is a fault of the instance, and the rest of the release still runs.
- **Channels.** A command that takes a `hapto_host::ipc::Channel<T>` streams
  messages to the page that called it, as Tauri's `tauri::ipc::Channel` does,
  and the module keeps it apart from `hapto_host::midi::Channel`. The page
  passes `new Channel<T>(onmessage)` from `@hapto/page`, which goes into the
  arguments as `__CHANNEL__:<id>`, Tauri's text for it. The messages, the async
  commands' results and the channels' ends travel to the main thread in the
  instance's one mailbox, and reach the page in the order they were sent. So a
  command's progress arrives before its result, a plain command's as an async
  one's. A channel ends, and the page frees it, once every clone of it on the
  native side is dropped, so a command may keep one after it returns. Once the
  page is gone, because the editor closed or the page reloaded, a send succeeds
  and drops the message, as Tauri's does for a closed window, so `?` on a send
  never stops work that the plugin keeps. `is_closed` says that the page is
  gone, for a stream that lives past the call, such as a log, which a plugin
  writes as a plain command that keeps its channel and sends from idle. Tauri
  has no `is_closed`, but a plugin's editor opens and closes while the instance
  lives, so a stream needs to stop. A send fails only once the instance has
  ended (`SendError::Ended`), or for a message that doesn't encode
  (`SendError::Encode`). A channel stays off the audio thread too. A debug
  build checks for the audio-thread mark at its sends, at its `is_closed` until
  its page is gone and at its last clone's drop, as at a handle's sends. The
  generated TypeScript types it as `Channel<T>` and imports the type. The
  protocol, at version 5, adds the `channel` and `channelEnd` messages, which
  the dispatcher posts only to the page session that made the call (D99).
- **The editor's side.** `EditorParts::call` takes an `ipc::Reply`, which takes
  the call's result and the messages of its channels, and says whether its page
  still takes them. A closure that takes the result is one, and it closes the
  call's channels at their first message. The bridge's `Call` carries the call's
  `Channels`, which hold the dispatcher weakly and say once its page session has
  ended, so nothing queues for an editor that the host closed.
- **Tests.** `Driver::call` calls a command as the page does, through the
  instance's own mailbox, so a handle that the command takes, or that the plugin
  keeps, works as it does in a host and lives past the call. It drives an async
  command's future on the calling thread, with the runtime entered, and runs
  each closure that a handle sends as the future waits, so a test reads as the
  plugin's ticks would run it. It waits ten seconds at most, the tests' bound
  on a hang, and then fails with a panic that names the command, so a command
  that never ends fails its test instead of hanging the run until the CI job's
  limit. A test names a channel as the text
  `"__CHANNEL__:1"`, and `Driver::messages(1)` takes what the command sent
  through it, in order. A test's channel never closes, so a command that streams
  until its page is gone is a plain command that keeps its channel, whose
  messages a test takes after each tick. `Driver::run_posted` runs the closures
  that a test's plugin sent later. It replaces `Commands::call`, so a test has
  one way to call a command, as Tauri's tests call through a mock app that holds
  the real state.
- **Sessions.** A page that reloads lets an async command finish, as Tauri's
  spawned task does, and only its answer and its channels' messages are dropped.

On Windows 11, a DLL linked with MSVC from the static library of a build for the
C interface stayed loaded after `FreeLibrary` once it had started the runtime,
and its process was alive 15 seconds later. Without the pin the DLL was
unloaded, and its process crashed within 15 seconds, as a blocking thread of the
runtime went on in code that was no longer mapped.

On Debian 12 in a container, with glibc 2.36 on x86_64, the static library of a
debug build for the C interface, built with Rust 1.99.1, was linked into a
shared library with the system's `cc` and the libraries that rustc's
`native-static-libs` lists. A small C host loaded and unloaded it with `dlopen`
and `dlclose`. After a call that started the runtime
(`async_runtime::spawn_blocking`), the loader's own log (`LD_DEBUG=files`)
showed the library opened a second time (`direct_opencount=2`), which is the
pin's call. After `dlclose` the library was still mapped (`/proc/self/maps`),
and the process lived 15 seconds more and exited with code 0. After a call that
touched nothing, `dlclose` unmapped it, so the library is one that can be
unloaded. `cargo test -p hapto-host --no-default-features --features cabi --lib
--locked` passed there, 176 of 176.

Without the pin, on the same system, the library also stayed mapped after
`dlclose` once the runtime had started, and nothing crashed. That call ran on
the host's main thread, which was still alive at the `dlclose`. A later run, on
the same system with the same two debug builds, made the call on a second
thread of the host, which ended before the `dlclose`. Only the host's main
thread and the three threads that the library had started were left. Both
libraries stayed mapped, and 15 seconds later the process had three threads and
exited with code 0. So the runtime's threads alone keep the library loaded.

A call that left a `thread_local!` value with a destructor and
`std::thread::current`'s handle, with no runtime, kept the library mapped too,
on the host's main thread or on a second thread that ended after the `dlclose`,
and the process exited with code 0 each time. A later run, on the same system,
left the two apart, in a debug build of a library that uses only Rust's
standard library, built with Rust 1.99.1. Each was left on a second thread that
ended after the `dlclose`. With only the `thread_local!` value, the library
stayed mapped, and the process exited with code 0. With only the handle,
`dlclose` unmapped the library, and the process died of a segmentation fault,
with exit code 139, as the host let the thread end. With the handle alone on the
host's main thread, `dlclose` unmapped the library too, and the process exited
with code 0. So on glibc 2.36 a live thread with a `thread_local!` value's
destructor in a library keeps the library loaded, and tokio keeps such a value,
its runtime's context, on each of the runtime's threads. The destructor behind
std's handle to a thread keeps nothing loaded, and runs code that is no longer
mapped once the library is gone (D105). The crash that the pin is for, the
runtime's, is a Windows one. On glibc 2.36 the pin makes explicit what the C
library already does, and it guards a C library, or a version of glibc, that
does not.

Open: an author can't hand Hapto a runtime of their own, as
`tauri::async_runtime::set` allows, because a plugin has no `main` to start one
in. A channel that the page passes to a call that never opens it, such as a call
of a command that doesn't exist, stays open on the page until it reloads. A
channel is never optional, so an `Option<Channel<T>>` parameter fails to build,
as in Tauri. A plain command or a `with` closure that shows a modal dialog holds
the plugin while the dialog is open, and nothing yet says how a dialog gets the
editor's window as its parent. Whether an async file dialog, such as the one
from rfd that Tauri's dialog plugin uses, works inside every host on every
system is not checked. On Linux the pin is checked only with glibc 2.36 on
x86_64, in a debug build that a small C host loaded. Another C library, such as
musl, another version of glibc, another architecture, a release build, the JUCE
adapter's own build and a real Linux host are not checked. A panic in work that
a command awaits through `spawn_blocking` reaches the page as the `JoinError`'s
text, as in Tauri, and counts no fault, unlike a panic in the command's own
code.

To confirm, the choices made beyond the owner's: `post` beside `with`, a panic
in a `with` closure raised again in the command that awaits it, `Ended`,
`SendError` and `JoinError` and their conversions into `String`, an async
command's arguments decoded at the tick, `Reply` as a trait that an `FnMut`
closure implements, `Reply::message` saying whether the page takes the message,
`Driver::run_posted`, the closures that the tick took dropped once a release
from inside one of them ends the instance, `Fault::PostedPanic`, a channel's end
as a message of its own, and Tauri's text for a channel in the arguments.

**Alternatives.** The plan was a main-thread executor of Hapto's own, as Zed's
gpui has, which polls the futures at each tick. A future then needn't be `Send`
and a modal dialog may run inside it, but the code between its awaits runs on
the host's main thread, and tokio's crates work only through a runtime that
Hapto enters while it polls. Tauri users wouldn't know that model, so the owner
chose Tauri's runtime. The handle was to be called `Cx`, from gpui and Bevy, and
the owner chose a name after Tauri's `AppHandle`. Progress through a value that
the plugin binds was the other way to report it, but a bound value is one for
each plugin, not one for each call, so two loads at once would mix. The runtime
could have taken a worker for each core, as Tauri's does, and an instance's
async commands could have run to their end, as Tauri's tasks do. The channel
could have stayed at `hapto_host::Channel`, beside the MIDI channel. A send
could have failed once the page was gone, as it did after the first audit, but a
load's `?` on its progress then threw the load away when the user closed the
window. A test could have dropped a channel's messages, as it did at first, but
then it couldn't check a command's progress. Tests could have kept
`Commands::call`, which took a plugin made with no parts, but it gave a command
a handle that ended with the call and ran no closure that a kept handle sent, so
a test differed from a host.

[History](decision-history.md#d127-long-work-as-async-commands)

### D128. Generated values and one bindings file

**Question and C++ Seam.** How does a page show the plugin's values and call its
commands with types that follow the plugin's code, with nothing typed by hand?
(D106, D126, D127) Not checked against C++.

**Rust.** As tauri-specta does it, through one file of bindings that the
plugin's app writes from the plugin's code and that the page imports.

- **The values.** A plugin holds its page's values in a struct of `Value<T>`
  and `LiveValue<T>` (D140) fields that derives `hapto_host::ValueFields`, and
  names the struct in its `impl Plugin` with
  `const VALUES: Values = Values::fields::<GainValues>();`, as it names its
  commands (D126). Each value's key is its field's name, without `r#`, and the
  first paragraph of the field's doc comment is the key's doc comment in
  TypeScript. Each `T` implements `ts_rs::TS` beside serde's traits, as a
  command's types do. The const is provided, and its default,
  `Values::NONE`, is for a plugin whose page shows none. `hapto-host` exports
  the derive under the trait's name, as serde exports its derives.
- **What the derive refuses.** A generic struct, because the page's TypeScript
  names each value's type, and an enum or a struct without named fields,
  because a field's name is its value's key. A field that is neither a
  `Value<T>` nor a `LiveValue<T>` (D140), a
  `T` that ts-rs can't write, and a struct named in `Values::fields` that
  doesn't derive it each fail to build with the compiler's error, once, at the
  field or the struct. Rust removes a field whose `#[cfg]` is off before a
  derive runs, as for serde's and ts-rs's derives, so the derive can't refuse a
  field with `#[cfg]` as `#[commands]` refuses such a command. The field is
  left out where its `#[cfg]` is off, so the page's bindings differ wherever
  the `#[cfg]` does, such as between systems or features, and
  `cargo hapto check` fails where they aren't the ones that the page holds. So
  an author keeps each field everywhere, with a type that says when it has
  nothing to show, such as an `Option<T>`.
- **The binding.** The editor binds the whole struct in one call,
  `page!(parts).values(&self.values)`, and `Page::value`, which bound one value
  by key, is gone. `Page::values` hands each field to the page under its key,
  through the bridge's `BoundValues::value`. It first checks that the struct is
  the one that `Plugin::VALUES` names, and panics with both names, or with the
  const to add when the plugin names none, because the page's types come from
  the const and its values from the struct. It panics when it is called twice,
  and `Page::into_editor` panics when the plugin names a struct of values, even
  one with no fields, and the page binds none, so each mistake shows the first
  time the editor opens, on every system. The bridge's registry of bound values
  is `BoundValues`, the glossary's term, so that it isn't confused with the
  host's `Values`.
- **One file of bindings.** With `--page-bindings <folder>`, the standalone
  app writes the page's bindings, `hapto.ts`, in place of `params.ts` and
  `commands.ts`, as tauri-specta writes one `bindings.ts`. Hapto's docs call
  the file the page's bindings, after tauri-specta, because "module" already
  means the plugin's binary. They hold the parameter map, an interface
  `Commands`, an interface `Values` with each value's type, one declaration of
  each type of the plugin's own that a command or a value names, and the page's
  hooks, `useParam`, `useValue` and `useCommand`, with `usePresets` for a
  plugin with presets (D160). So a page imports the hooks
  from its bindings, and a value that its plugin adds is typed in the page at
  once. The bindings make the hooks with `webviewHooks` from `@hapto/page`,
  whose client on `webviewTransport()` is made the first time a hook runs, so
  importing the bindings does nothing, as importing tauri-specta's bindings
  does nothing until a command is called. Every hook gets the client as it
  renders, so the WebView's transport watches the keyboard from a page's first
  render, even on a page of commands alone. `createHooks` stays beside it, for
  a page or a test with a transport of its own. A window has one client, so a
  page that imports its hooks from its bindings makes no other. The bindings
  import `@hapto/page`'s types under names of their own, `HAPTO_CHANNEL` and
  `HAPTO_EMPTY`, as tauri-specta imports Tauri's `Channel` as `TAURI_CHANNEL`,
  so a type of the plugin's own may be named `Channel`. A type of the plugin's
  own is refused when the bindings declare or import its name, such as
  `Params` or `useValue`, or when it is named `Array`, which ts-rs writes for a
  list. Two types with one TypeScript name are refused too. `cargo hapto`
  writes and checks the one file as it did the two (D109), under a header that
  says it comes from the plugin's code. `cargo hapto init`'s template holds one
  file of bindings for both kinds, with the knob's key and name as
  placeholders. `hapto_host::page_bindings` writes the bindings. It takes the
  parameter map's text, which `hapto-bridge` writes, because the host doesn't
  depend on the bridge. It is hidden plumbing for the app, and
  `Commands::typescript` is gone, so one function writes the page's
  TypeScript.
- **Events.** The bindings pass `HAPTO_EMPTY` for the page's events and export
  no `useEvent`, because a plugin has no events yet.

Open: a value made at run time, which no struct can declare, has no binding,
and one struct can't hold another, as a `#[derive(Params)]` struct can, so a
reusable part of a plugin can't bring values of its own. An editor of another
kind binds by key through `BoundValues::value`, which checks nothing against
`Plugin::VALUES`, because `EditorParts::bind_values` stays hidden until such an
editor needs it. A page's `params.ts` and `commands.ts` from before stay on
disk until its author deletes them. A page whose first render runs none of the
hooks, such as one that shows a loading screen first, has no client until a
hook renders, so until then it gives the keyboard back to the host only
through the hand-back's backstop. A `*/` in
the doc comment of a field of the plugin's own type ends ts-rs's comment
early, so the bindings fail their type check. ts-rs writes those comments
without escaping them, so the fix is ts-rs's.

To confirm, the choices made beyond the owner's: a generic struct refused, the
bound struct checked by a panic at the binding, a page that binds no values
refused by a panic in `into_editor`, the names `webviewHooks`, `HAPTO_CHANNEL`
and `HAPTO_EMPTY`, `Array` reserved, the file name `hapto.ts`, the source files
named `page_bindings.rs`, `page_bindings` taking the parameter map's text,
`Values::keys`, one template file of bindings with the knob's name as a
placeholder, and the example gain's learn state as an enum that the page's
TypeScript names.

**Alternatives.** Each was compared with Tauri's and tauri-specta's ways first.
The values could have stayed bound by key in the editor, with the app running
the plugin's editor bindings, without a window, to learn their keys and types.
That changes nothing for an author, but the app would build a plugin and an
editor only to write types, and a key would still be a string. The bindings
could have been four files, `params.ts`, `commands.ts`, `values.ts` and a
`hapto.ts` that binds the hooks. They could have exported a `bindHooks(client)`
that each page calls, which lets a page pick its transport at the cost of one
more step in every page. `Page::value` could have stayed beside `Page::values`,
for a value made at run time, whose key would be untyped on the page. The
bindings could have made their client at import, which a test that imports a
page's component then starts too. `page_bindings` and `Commands::typescript`
could have stayed public, as two writers of the page's TypeScript. The values
could have been an attribute, `#[hapto_host::values]`, which sees a field's
`#[cfg]` before Rust removes it and refuses it on every system, at the cost of
the derive that the owner chose. The bridge's type could have kept its name,
`Values`. The file could have kept the name "module", with a glossary entry for
the word's two senses.

[History](decision-history.md#d128-generated-values-and-one-bindings-file)

### D129. A fake WebView for a page's tests

**Question and C++ Seam.** How does a test render a page's component that
imports its hooks from the page's bindings, which use the WebView's transport?
(D128) Not checked against C++.

**Rust.** As Tauri's `@tauri-apps/api/mocks` does it, a test installs a fake
of the plugin's window and clears it after each test.

- **The window's client.** `webviewHooks` keeps the window's one client on the
  window, as `window.__haptoClient`, with the transport that it was made on, as
  Tauri keeps its state on `window.__TAURI_INTERNALS__`. So every set of hooks
  made in a window shares one client, and a test reaches the client that the
  bindings made. Bindings that Vite's hot reload evaluates again reuse the
  window's client, so a hot reload makes no second client or keyboard watcher.
  Each hook lists its client among its effects' dependencies, so a mounted hook
  that renders after the window's client changed binds to the new one.
  `webviewTransport` returns a `WebViewTransport`, whose `close` stops its
  keyboard watcher, drops its listeners and removes its `window.__hapto`.
- **The fake.** `mockWebView(options)` from `@hapto/page/mocks` installs a fake
  `window.ipc` and returns a `MockWebView`, which is
  `memoryTransport().native`, a `NativeEnd`, with two methods added. Its
  `param(id, state)` and `value(key, value)` send the page a parameter's state
  and a value, so a test that sends one writes no message of the protocol.
  Its `send` delivers any message to the page, and
  its `received` holds what the page sent, without the keyboard's hand-back,
  which it tells by its text, as the native side does. Messages cross as JSON,
  as in a WebView. The fake sends a snapshot of `options.params` and
  `options.values` in reply to each `ready`, as `mockIPC` replies to each call,
  so a component shows them before its first paint and a test reads them as
  soon as `render` returns. A value given as `undefined` is left out. The fake
  replies to each command with what `options.invoke` returns, one handler for
  every command, as `mockIPC`'s callback does. What the handler returns, or
  what its promise resolves to, is the result, and what it throws or rejects
  with is the error, as is a result that JSON can't carry. With no handler,
  every command fails. The fake replies to no write, so a test that checks how
  a control shows the plugin's reply sends the state itself. A fake delivers
  only while it is the window's `ipc`, so a reply that it sends after its test
  ends reaches no later test's client. A hook that renders with no fake
  installed makes a client whose messages reach nothing, so a test renders
  after `mockWebView`.
- **The reset.** `clearMocks()` closes the window's client and removes the fake
  `ipc`, so the next hook that renders makes a new client, which sends `ready`
  again. The client is abandoned, not disposed. It stops, and a command still
  in flight never settles, as Tauri's `clearMocks` leaves its calls and as a
  page's promises are left when its window closes. So a page that runs a
  command without catching its error fails no test. `Client.dispose` still
  rejects the pending commands of a client that a page or a test makes itself.
  A test file calls `clearMocks` after each test, as with Tauri. `mockWebView`
  closes the client first too, so a test starts with a new client even when the
  test before it left one.
- **The example.** The example gain's page has component tests on its real
  bindings, in `examples/gain/page/src/Gain.test.tsx`, which CI's `page` lane
  runs. Its components move from `main.tsx` to `Gain.tsx`, so a test imports
  them without mounting the page. The template's page has no tests, as
  create-tauri-app's templates have none.

Open: messages cross as JSON, so a command that takes a `Channel` gets the
channel's id as text, `__CHANNEL__:<id>`, where Tauri's mock hands its callback
the `Channel` itself, and a test sends the channel's messages through the
native end by hand. Channel ids count on from test to test, so a test reads its
channel's id from the arguments. The fake's options aren't typed by the page's
bindings, as `mockIPC`'s aren't, so the type check misses a renamed parameter,
value or command, and a test fails only where an assertion depends on it. A
page that makes its own client on `webviewTransport` keeps it across tests,
because `clearMocks` closes only the window's client, so such a page tests on
`memoryTransport`. The window's client outlives a hot reload, so it keeps a
protocol failure, and the code of `@hapto/page` that made it when the package's
own code changes, and either needs a full reload of the page. A test reads
what the page sent as the protocol's messages, so a change to one of the
page's messages breaks the tests that read it.

To confirm, the choices made beyond the owner's:

- the name `mockWebView`, with one options object, where Tauri has
  `mockIPC(cb, options)`, and the entry point `@hapto/page/mocks`
- the returned end, where Tauri returns nothing and its docs spy on
  `invoke`, its name `MockWebView`, and no method of its own for an event,
  which the generated bindings give a page no hook to hear
- `mockWebView` clearing first, which `mockIPC` doesn't do
- no window parameter, as Tauri's mocks take none
- messages that cross as JSON, and `received` without the hand-back
- the name `__haptoClient`, and `WebViewTransport`'s `close`
- the exported `NativeEnd`, `WebViewTransport`, `MockOptions` and `MockParam`
- the fake's options as records keyed by id and key
- a result of `undefined` sent as `null`, and a value of `undefined` left out
- a missing handler that fails every command
- a fake that replies to no write
- the snapshot sent at once inside the page's send, while a command's reply
  comes after it
- the gain's components in `Gain.tsx`, and its test environment in its
  `vite.config.ts`

**Alternatives.** Each was compared with Tauri's way first. `clearMocks` could
have reached the client through a registry in the package, or each test could
have reset its modules and imported its component again. The test could have
sent the snapshot itself, with `PROTOCOL_VERSION`, which the package would then
export. The fake could have taken Tauri's shape, `mockIPC(invoke, { params,
values })`, which every test that calls no command would pass a handler to.
Commands could have had a map of functions typed by the bindings' `Commands`,
or replies sent through the native end alone. The fake could have replied to
each write with the state that it set, as a plugin does. `clearMocks` could
have rejected the commands in flight, as `Client.dispose` does, which fails a
test whose page runs a command without catching its error. The template's page
could have had tests too, with vitest, jsdom and Testing Library in every new
plugin's `devDependencies`, or only the docs could have shown one.

[History](decision-history.md#d129-a-fake-webview-for-a-pages-tests)

### D134. A parameter's menu and MIDI learn

**Question and C++ Seam.** How does a page arm and forget MIDI learn on a
parameter, and what menu does a right-click on a control open? (M1 to M3, L10,
D125) In the C++ Seam, contributors added items to a parameter's menu, learn's
among them, and the page drew the menu.

**Rust.** Through the page protocol, which carries learn and the menu, so a
plugin's only code for either is `midi_learn` in `new`. The menu pops up in
the host's own menu where a VST3 host offers one, as JUCE's VST3 wrapper does
through `getContextMenuForParameter`, and in the system's menu elsewhere, as a
Tauri app pops a native menu up from its page.

- **The protocol.** At version 6, a parameter's state carries its `learn`,
  which is `armed` while learn waits for a controller, `learned` while one
  drives the parameter, `unavailable` where learn can't drive it, and `off`
  otherwise. The page sends `learn` and `forget` for a parameter, and the
  native side answers at once with the parameter's state. The page sends
  `menu` with a point in CSS pixels and its own items, and the native side
  answers `menuChosen` with the page's item that the user chose, or sends
  nothing. A page that draws its own menu sends `listMenu`, and the native side
  answers it once with `menuItems`, even for a parameter that it doesn't list.
  The page then sends `choose` with the chosen item's `id`. An entry is a
  separator, a submenu with entries of its own, or an item with an `id`, a
  `text`, `enabled` and `checked`.
- **Learn and Forget.** The native side reaches the plugin's learn through
  `EditorParts::with_learn`, which returns `None` while learn is borrowed, as
  while a command holds it across a dialog, so a page's message never panics
  on it. `EditorParts::has_learn` tells that from learn being off. While learn
  can't be read, a parameter's state keeps the learn state last posted, and
  the dispatcher reads it again at the next tick. Learn arms learn on the
  parameter for a controller, and Forget forgets its controller, which also
  cancels an arm on it. They are in a parameter's menu while learn can drive
  it, after the host's own items in a host's menu, and before the page's items.
  Learn is checked while it waits, and choosing it then stops the wait (D143).
  Forget can be chosen while a controller drives the parameter or learn waits
  for one. They are bound to the parameter whose menu they are in (L10). Their
  labels are "Learn MIDI controller" and "Forget MIDI controller", and
  `Page::with_learn_texts` sets others, as for a plugin in another language.
  While a controller drives the parameter, Hapto's own Forget names it (D138).
- **A parameter without learn.** A declaration keeps learn off its parameter
  with `learnable = false` in its `#[param]` mark, which is
  `with_learnable(false)` on the declaration, and its `ParamDecl` says so in
  `learnable`. Learn then refuses to arm it or map it with
  `LearnError::NotLearnable`, and drops a saved mapping of it as a load reads
  it, so a version of the plugin that turns learn off for a parameter loads an
  older project without the mapping. `Learn::is_target` says which parameters
  learn takes. The trait of the things that name a target is `ToTarget`,
  with `to_target`, so that `learnable` has one meaning.
- **One menu type.** Each parameter's menu is a `ContextMenu` of
  `hapto-host`, whichever menu it is. It has its own items, `choose` runs one
  of them, and `popup` pops it up at a point in logical pixels with the
  editor's items, whose ids reach one callback as the user chooses them. Its
  item is `hapto-host`'s own `MenuItem`, which has the shape of the
  protocol's and which the webview turns into the protocol's and back, so a
  change to the protocol changes no type of `hapto-host`, and the native side
  answers each of the page's requests about a menu the same way whichever
  menu it is.
- **The host's menu.** In a VST3 host that offers `IComponentHandler3`,
  `HostMenus::menu` gives the host's own menu for the parameter, from
  `createContextMenu`, with the host's items, then a separator, then Hapto's
  and the page's. The plugin's entries have tags past the host's highest, and
  an entry that runs nothing has the tag 0, because JUCE's host runs the first
  entry whose tag is the chosen one's. A target that the host's `getItem`
  gives is taken as lent, as JUCE's host lends it. A host's item runs only
  when its place is in the menu and a user can choose it.
- **The system's menu.** Elsewhere `SystemMenu::menu` gives the system's menu,
  which has no items of its own and is drawn by hand on each system rather
  than through muda. On Windows it is Win32's `TrackPopupMenuEx`, and on macOS
  AppKit's `NSMenu`, over the host's window. `hapto-host` has both, because it
  holds Hapto's platform code and the webview has no unsafe code. The AppKit
  menu holds the host's view weakly, because an Audio Units view owns the
  editor that keeps the menu. Each numbers its items through one `Tags` type,
  as the VST3 menu does, and the Win32 menu doubles each `&` in a label, so
  Win32 shows it instead of reading it as a shortcut mark. On Linux the host's
  process loads no GTK, so the WebView's helper draws a GTK menu, one for each
  page that each of the page's menus reuses, and the choice crosses its socket
  with the menu's serial number.
- **When it pops up.** The native side keeps the page's requests about menus
  and answers them at the editor's tick, outside the dispatcher's borrow,
  because a menu runs a message loop of its own while it is up. Meanwhile the
  editor slot skips the editor's ticks and keeps a close until the tick
  returns, as it does while a command shows a dialog. Only the newest of the
  menus asked for since the last tick pops up, because a newer menu takes an
  older one's place. A session that ends drops the requests that it left.
- **Ids.** Hapto's items are `hapto:learn` and `hapto:forget`, the page's own
  are `page:` and the page's `id`, and the host's are `host:` and the item's
  place in the host's menu, so a choice goes by its prefix to one side (M2).
  `@hapto/page` gives each of the page's items an `id` that no other item of
  the page has, so a choice from an older menu can't run a newer menu's item.
  The protocol carries a menu as a tree, as the host's menu and the system's
  are, where M1 has a flat list with parent ids.
- **The page.** `useParam`'s result has `learn`, `learnController`,
  `forgetController`, `openMenu` and `listMenu`. Calling an item's `action`
  runs that item, for the page's own items and for the native side's items
  that `listMenu` gives in the same shape, so a page that draws its own menu
  draws both alike. `useControl` opens the menu at a right-click with
  `options.menu`, on a switch as on a slider, and a control inside another
  opens its own menu alone. A right-click ends a drag that its press began, as
  a press with Ctrl held does on macOS, where the right-click comes after the
  press, so Ctrl changes nothing on Windows and Linux. `mockWebView` chooses
  in a menu the enabled item whose text its `menu` returns, and lists a menu's
  items with what its `listMenu` returns.
- **The example.** The gain drops its learn command, its learn value and its
  idle, so its only learn code is `midi_learn` in `new`. Its page's Learn
  button calls `learnController`, and is disabled while learn waits or can't
  drive the gain. Its slider's menu adds a Reset of the page's, which is always
  enabled. M3's rule applies to a Reset of Hapto's own. Hapto has none, so the
  page decides when its own Reset is enabled. Its tests arm learn through
  `Driver::with_learn`, as the page does through the editor's parts.
- **The C interface.** The JUCE adapter shows no editor yet, so it has no menu.

Open:

- A host's item is named by its place in the host's menu, so a host whose menu
  changes between a page's list and its choice runs the item now in that
  place.
- L10's item that sets a controller by hand isn't offered.
- A menu pops up at the editor's next tick, up to one tick after the
  right-click.
- The JUCE adapter's host menu waits for its editor.
- Audio Units hosts offer no menu, so an Audio Unit's page shows the system's.
- The Win32 menu runs in the thread's DPI awareness, not the host window's,
  which JUCE sets around its own menus, so a host that hosts plugins in another
  DPI mode may place the menu off the point.
- The Win32 menu's owner is the host's window, which gets `WM_INITMENUPOPUP`
  even with `TPM_NONOTIFY`, so an MFC host's command updates could disable
  Hapto's items, whose ids start at 1. A window of Hapto's own as the owner
  would avoid that.
- The helper keeps each page's GTK menu until it exits, because only `destroy`
  frees a menu, and gtk-rs marks it unsafe.
- No test runs the AppKit menu or the GTK menu. The macOS and Linux lanes
  could, with a timer that chooses an item, as the Win32 test does.

To confirm, the choices made beyond the owner's:

- the names `learnController`, `forgetController`, `openMenu`, `listMenu`
  and `ParamMenuItem`, and an entry of the page's told by `separator` or
  `items` in place of a `kind`
- the texts "Learn MIDI controller" and "Forget MIDI controller" as the
  default
- Forget cancelling an arm on its parameter as well
- the menus answered at the editor's tick, the newest alone
- a tree in the protocol, where M1 has a flat list
- `Driver::with_learn`
- the option and the field `learnable`, in place of a flag word such as
  `no_learn`, whose method would be `as_no_learn`
- the error `NotLearnable`
- the name `ContextMenu`, for the host's menu and the system's alike, and
  its item's variant `Separator` with no braces, where the protocol's has
  them
- `EditorParts::with_learn` returning `None` while learn is borrowed, with
  `EditorParts::has_learn`, in place of a panic
- the fake's `menu` that chooses by an item's text
- a fault for parts dropped with learn, undo or a saved value in them, where
  another mistake in a plugin's source panics

**Alternatives.** A plugin could have kept learn off a parameter through a
field of learn's `Config`, or a method of `Learn` that it calls in `new`.
The system's menus could have come from muda, Tauri's menu
crate, which builds them for an app that owns its event loop and window. The
page could have drawn every menu, as the C++ Seam's did, or the menu could have
been the host's alone, with nothing where a host offers none. The protocol
could have carried M1's flat list with parent ids. The webview could have drawn
the Win32 menu itself, with unsafe code of its own. The menus could have popped
up while the dispatcher handled the page's message, but a tick during the menu
would then have borrowed the dispatcher a second time. The page's Reset could
have been disabled at the default, with the default's position in the protocol.
A page could have told `off` from `unavailable` by no state of the protocol's,
or the texts of Learn and Forget could have come in the page's `menu` message.
The host's menu and the system's could have kept two shapes, with the webview
joining them. Parts dropped with learn, undo or a saved value in them could
have panicked as the instance is built, as other mistakes in a plugin's source
do. But a plugin can drop its parts later too, where only a fault can say so,
and one mistake then has one answer.

[History](decision-history.md#d134-a-parameters-menu-and-midi-learn)

### D130. The per-note controllers a plugin reads

**Question and C++ Seam.** Which MIDI 2.0 per-note controllers can a host send
a plugin's notes? (D59, D116) Not checked against C++.

**Rust.** Those that the plugin declares, beside VST3's six note expressions.

- **The declaration.** `PluginInfo::note_controllers` lists the per-note
  controllers that a plugin reads, each a `NoteController`, and
  `manifest_info!` leaves it empty unless it is given. A registered controller
  is one that MIDI 2.0 defines. It takes the name that
  `hapto_midi::controller::per_note_name` gives it, from the UMP
  specification's table, the orchestral articulation profile's playing
  position (12) and the piano profile's key, hammer and damper positions (13
  to 15). It rests where `per_note_default` says: balance, pan, playing
  position and sound controllers 71 to 78 at the centre, volume and
  expression at full, and the others at 0. An assignable controller is the
  plugin's own, under the plugin's title, and rests at 0. `with_default` sets
  another rest for either kind. Each reaches the plugin as
  `Message::NoteControl` or `Message::NoteAssignable`.
- **What fails to build.** The field's doc states the rules. A registered
  number that MIDI 2.0 reserves, an assignable controller without a title, a
  rest outside 0 to 1, a controller declared twice, and a declaration in a
  plugin that takes no MIDI each fail the plugin's build, in its info or in
  each exporter's macro.
- **VST3.** The component lists VST3's six note expressions for every plugin
  that takes MIDI (D59), then each declared controller under VST3's type for
  it, 201000 and up for an assignable controller and 202000 and up for a
  registered one. A registered controller that one of the six stands for (3,
  7, 10, 11, 74 and 77) isn't listed again, so its declaration adds nothing in
  VST3. A declared controller's value, from 0 to 1, becomes its 32 bits and
  reads as percent, and one that rests at the centre is bipolar. Playing
  position and the piano's positions list only where the profile that claims
  them is on, once the plugin offers it (D154). An expression of a type that
  is neither one of the six nor declared is dropped.
- **Out.** A per-note controller that the plugin sends goes out as its note
  expression, under the same type, if it is one of the six or declared, on
  any channel, and the host named the note. Any other is dropped and counted,
  because the component gives the host no title or default value for its
  type.
- **The other formats.** Only the VST3 exporter reads the declaration so far.

Open: `Poly` keeps no assignable per-note controller. It doesn't keep playing
position or the piano profile's positions either, because `Expression::get`
would read them as the channel controllers of the same numbers. So a voice
can't read any of these through `Expression::get`. Open: VST 3.8 added
`NoteExpressionIntValueEvent`, a note expression with a 64-bit value, which the
component reads only for a note's attribute (D131), because no document says
how a host scales a per-note controller in it. Open:
whether Cubase lists the declared controllers, sends them, and records the ones
that the plugin sends, because the route hasn't been checked in a host yet.

**Alternatives.** The component could list all 512 of VST3's types for
MIDI 2.0's per-note controllers for every plugin that takes MIDI. It could
instead list the 17 registered controllers that MIDI 2.0 defines and the six
don't stand for, with all 256 assignable ones. A host such as Cubase shows
every listed type in its list of note expressions, so either buries the six,
and an assignable controller would have no title. The declaration could be a
const of `Plugin` with a default, which breaks no code but splits what a
plugin takes between `PluginInfo` and the trait. A registered controller that
one of the six stands for could be listed under MIDI 2.0's type too, so a host
would show it twice, once on its own curve and once linear. A controller's
rest could be a flag for the centre, which can't say that one rests at full.
On the way out, the component could send each per-note controller under
VST3's type for it, listed or not, but a host would then receive a type
without a title or a default value.

[History](decision-history.md#d130-the-per-note-controllers-a-plugin-reads)

### D131. A note's attribute through VST3

**Question and C++ Seam.** How does a note's MIDI 2.0 attribute, such as an
orchestral articulation, pass between a VST3 host and a plugin? (D59, D130) Not
checked against C++.

**Rust.** As VST 3.8's integer note expression for the note's id, both ways.

- **The encoding.** VST 3.8.1 reserves note expression types 203000 to 203255
  for a note-on's attribute and 204000 to 204255 for a note-off's, each 203000
  or 204000 plus the attribute type, but says neither which event carries them
  nor how its value holds the attribute. The component reads a note-on's
  attribute as a VST3 plugin that isn't public reads what Cubase 16 sends, from
  a `NoteExpressionIntValueEvent` of that type for the note's id, whose value
  holds the attribute's 16 bits of data in its low bits. It reads a note-off's
  attribute the same way.
- **In.** The expression may come before or after its note's event in the
  block, so the component reads a block's attributes before its notes. It keeps
  256, note-ons' and note-offs' together, and counts any past that as dropped.
  Attribute type 0 is no attribute, which the component skips. Of the others,
  the last one for a note's event wins. An attribute for no host id is lost,
  and so is one that comes in another block than its note's event. A note-on at
  velocity 0, which ends its note, takes the attribute that the host gives a
  note-off.
- **A tuning beside it.** A MIDI 2.0 note-on has one attribute. A tuned
  note-on without the host's attribute takes its tuning as its pitch attribute.
  With one, the host's attribute takes the slot, and the tuning comes right
  after the note-on as the note's own pitch, Pitch 7.25 (3), so a voice hears
  both. A plugin that reads only the note-on's pitch, or that sends the note-on
  on alone, has the key without the tuning. A note's tuning expressions move it
  from its tuning, or from the host's pitch attribute where it has none.
- **Out.** A note-on's attribute other than a pitch goes out right after it, as
  the same expression, and a note-off's attribute right before it, while its
  note still sounds, for a note with a host id. A note-on's pitch goes out as
  its tuning. An attribute for a note that the plugin made up is lost and
  counted, because VST3 has no note to put it on.

A note-on's attribute may also come as a note expression's value from 0 to
1 of the same type, which the component lists in 65,535 steps where the
plugin's Orchestral Articulation Profile is on (D154), and reads as the data
of the nearest step, beside the integer note expression. That reading is
D154's, and is on its list to confirm.

A host reads which articulations a plugin plays through
`NoteOnOrchestralArticulation::IInfo` (D132). Open:
`hapto-midi` gives a plugin no way to set an attribute other than a pitch on a
note that it makes, so only a note that a plugin passes on carries one out.
Open: none of this has been checked with Cubase 16 and a Hapto plugin, so
whether Cubase sends a note-off's attribute, and records the ones that a plugin
sends, is open too.

**Alternatives.** The tuning could keep the slot and the host's attribute be
dropped, or the attribute take it and the tuning be dropped, and each loses
what the host sent. The component could carry a note-on's attribute alone, but
the SDK reserves a note-off's types beside it.

[History](decision-history.md#d131-a-notes-attribute-through-vst3)

### D132. The articulations a plugin plays

**Question and C++ Seam.** How does a plugin tell a host which orchestral
articulations it plays, when those change with the sound it loads? (D24, D58,
D131) Not checked against C++.

**Rust.** Through `Plugin::articulations`, which the engine reads at each
tick, as it reads the latency.

- **The declaration.** `hapto_midi::Articulations` holds what a receiver plays
  on a channel, by the number of variations, 0 to 16, of each of the 16
  subclasses in each classification, which is what the Orchestral Articulation
  Profile's details reply carries. `Classification` names the profile's eight
  classifications, attribute types 0x10 to 0x17, and its six custom ones, 0x1A
  to 0x1F. `with` panics on a subclass past 0xF or more than 16 variations, so
  a table that the code spells out fails to compile, and `checked_with`
  returns `None` for them, for a table built from a patch's data.
- **The method.** `Plugin::articulations(&self, group, channel)` returns what
  the plugin plays on that channel now, and `Articulations::NONE` by default. A
  plugin that loads another sound returns the new list, and never signals the
  change itself.
- **The engine.** For a shell whose host reads them
  (`HostLink::READS_ARTICULATIONS`) and a plugin that takes MIDI input, the
  engine reads the 16 channels of each group that the plugin takes (D133) at
  creation and at each tick. At
  a tick it reads them, and the latency, before it takes or keeps anything
  else, so a panic in the plugin leaves the rest for the next tick. It keeps a
  change only while a host is linked, and tells the host of it, so a host that
  links later is told at its first tick.
- **VST3.** Only the VST3 exporter's host reads them today. The component
  implements `NoteOnOrchestralArticulation::IInfo`, whose `getVariationsInfo`
  returns what the engine kept for each channel of each group's event bus. It
  returns `kResultFalse` for a channel with no articulations, and for a call
  that the threading rule refuses. The SDK also allows a table of zeros for such
  a channel, but Cubase 16.0.10 crashes on one. It asks for the table as it adds
  an instrument track and builds an Expression Map from it, which needs at least
  two subclasses, and it uses the map without checking that it got one. Once the
  plugin offers the Orchestral Articulation Profile, it returns them only where
  the profile is on, and the component lists their note-on attribute types there
  as note expressions (D154). VST3 numbers its classifications from 0 for
  attribute type 0x10, so the reserved ones and VST3's seventeenth stay empty.
  VST3 names no restart flag for it, so a change that a host can see sets
  `kNoteExpressionChanged`, because note expressions carry a note's
  articulation, and `kKeyswitchChanged`, because key switches are VST3's older
  articulations. A change on a channel where a profile keeps them off sets
  neither (D154).
- **The MIDI probe.** Its one parameter picks which of two sets of
  articulations it plays on every channel, and it offers the Orchestral
  Articulation Profile on channel 1, so a VST3 host reads them there alone
  (D154), and a check by hand can watch it read them again.

Open: which of the two flags makes Cubase 16 read `IInfo` again, because neither
has been checked in a host. Open: whether to return `kResultFalse` for a table
with a single subclass too, on which Cubase 16.0.10 would crash in the same way.
Open: `hapto-midi` decodes no articulation from a note-on, so a plugin reads the
bits of a note's attribute to learn which one the note asks for. Open: the
profile's details reply also declares optional features beside its sounds, such
as its mute controllers and playing position. A plugin declares those through
`registered_controllers` and `note_controllers`, which D154 lists where the
profile is on, but no MIDI-CI responder returns the details reply from the
declarations yet (D24).

**Alternatives.** A fixed list in `PluginInfo` can't follow a sampler whose
patches change what it plays. A handle that the plugin sets as a patch loads
would tell the host at once, but a plugin that forgets to set it offers an old
list, where a method that Hapto reads is right by construction, as the latency
is. The declaration could name a channel alone, but Hapto addresses MIDI 2.0 by
group and channel, so an exporter that reads another group needs no new
signature. One restart flag alone would miss a host that reads only the other.

[History](decision-history.md#d132-the-articulations-a-plugin-plays)

### D133. A plugin's groups as VST3 event buses

**Question and C++ Seam.** How many UMP groups of MIDI does a plugin take and
send, and how does VST3 carry them? (D22, D59, D116) Not checked against C++.

**Rust.** As many as `PluginInfo::midi_groups` declares, from 1 to 16, each on
an event bus of its own.

- **The declaration.** `PluginInfo::midi_groups` counts the groups that a
  plugin takes and sends, the same in and out, and `manifest_info!` gives 1
  unless it is given. A plugin fails to build if it declares none or more than
  16, or more than one without taking or sending MIDI, through `check_info` in
  each exporter's macro.
- **Every format.** The engine drops a packet on a group past the plugin's,
  in and out, in every format. One that comes in is counted, and a SysEx is
  counted once, as a dropped SysEx. One that the processor sends is the
  plugin's mistake, so a debug build panics, as it does for MIDI sent without
  `midi_output`. The C interface and the MIDI 2.0 event lists of Audio Units
  carry each of the plugin's groups, and the standalone app carries the first
  group alone.
- **The buses.** The VST3 exporter offers an event input bus for each group
  of a plugin that takes MIDI, and an event output bus for each group of one
  that sends it, named Group 1 onward. The first is `kMain` and the rest are
  `kAux`, as the SDK puts a main bus first. By their documentation, Cubase and
  Reaper route a plugin's later buses, and Bitwig and Live route only the
  first. The component keeps whether the host has each event bus active, as
  JUCE's wrapper does, so a block reads no event from an inactive input and
  writes none to an inactive output.
- **In.** Every kind of host event on a bus, such as a note, its pressure, its
  expressions and attributes, a SysEx or a legacy controller event, reaches
  the plugin on that bus's group. The component keeps a note under its group
  and host id, so two buses' notes under one id stay apart. An event on a bus
  past the plugin's groups is ignored.
- **Controllers.** Each group has its own grid of 2,080 hidden proxies, 16
  channels by 130 controllers, which `IMidiMapping` and the MIDI 1.0 list of
  `IMidiMapping2` map on its bus. The first group's grid and the pool keep the
  ids that a host saved, and the later groups' grids follow the pool, in the
  range that `RESERVED_HOST_IDS` keeps. The automation walk passes over a
  queue for each proxy beyond its own bound (D72), so a block that moves every
  proxy still reaches the plugin's own parameters.
- **Learn's controllers.** The pool of MIDI 2.0 assignable controllers (D22)
  carries the controllers of learn's mappings on each of the plugin's groups,
  and `IMidiMapping2` lists each bound proxy on the bus of its controller's
  group. `IMidiLearn2` takes a controller that the host reports on any of the
  plugin's buses. A mapping on one channel of any group takes a proxy on each
  of the plugin's groups, so its first movement on every bus reaches the
  plugin. Every group shares the pool's 128 proxies, so such a mapping takes
  16 of them in a plugin with 16 groups.
- **Out.** Each packet that the plugin sends goes out on its group's bus. Each
  group joins its own SysEx, so two groups' SysEx messages may interleave. A
  packet on a bus that the host deactivated is dropped and counted, with a
  SysEx counted once.
- **Articulations.** The engine reads the articulations of each channel of
  each group (D132), and `IInfo` returns each group's on its bus.

Open: the public test host drives and reads only the first event bus, so a
plugin's author can't yet test a later group through it. Open: whether Cubase
and Reaper route a Hapto plugin's later buses, because neither has been checked
by hand.

**Alternatives.** One bus leaves a plugin that takes more than 16 channels out
of reach through VST3. Separate counts in and out would fit a plugin that takes
four groups and sends one, at the cost of a second field. Named ports, as MIDI
2.0's function blocks are, would show a host a name such as Strings, at the
cost of a list where a count does. Proxies on the first group alone would keep
the count of parameters low, but would leave the later groups without
controllers, pitch bend or channel pressure from a host that sends them as
parameters. Names such as MIDI In 2 match what a DAW shows for other plugins,
but not what the plugin and MIDI 2.0 call the group. Dropping a stray packet in
VST3 alone would let the C interface and Audio Units hand a plugin a group that
it never declared. A mapping on one channel of any group could take a proxy
only where the host reports its controller, as a mapping on any channel does,
which would save proxies but lose its first movement on each group.

[History](decision-history.md#d133-a-plugins-groups-as-vst3-event-buses)

### D135. MIDI in the dev host

**Question and C++ Seam.** How does the dev host play the computer's MIDI
devices into the plugin in each format, as a host does, and show each message
that goes in and out? (D111, D114, D115, D116) Not checked against C++.

**Rust.** The dev host opens the devices as the app does, and each format's
test host translates MIDI as a host of that format does.

- **Devices.** The dev host opens the computer's MIDI devices through the
  app's own code (D115), with the plugin's filters, its choice of API and its
  MIDI name, and merges the inputs, a MIDI 1.0 device's on group 1. The MIDI
  tab lists each device in a direction that the plugin uses, with a switch,
  whether the device is open, and why it did not open. A switch overrides the
  plugin's filter and names the device by its direction and name, so two
  devices with the same name share one switch. The session keeps each switch
  that differs from the plugin's filter. A switch that agrees with the filter
  is forgotten, so a later change to the filter in code takes effect. Rescan
  reads the system's list at the next tick. The devices close while
  processing is stopped and open again for the next stream, as they do when
  the app's stream stops.
- **VST3** has no MIDI messages of its own, so the VST3 test host's
  `AudioSide::process_midi` turns each block's packets into what a VST3 host
  sends, with the exporter's own conversions. It sends on the first of the
  plugin's event buses alone, which carries group 1, where a MIDI 1.0
  device's input lands. A packet that a MIDI 2.0 device sends on another
  group is dropped and counted. A note that a MIDI 2.0 source sent, and its
  pressure, become events with the note's 16-bit velocity and its pitch
  attribute's tuning. A registered controller that a MIDI 2.0 source sent,
  and that the plugin ties to a parameter, becomes a point on that parameter
  (D150). Everything else becomes MIDI 1.0 first, by the Default
  Translation, so MIDI 1.0 reaches the plugin as a host that works in MIDI
  1.0 sends it. Its notes and a program change become events. A controller,
  channel pressure and the pitch bend become points on the proxy parameters
  that the plugin names through `IMidiMapping`, so an RPN or an NRPN arrives
  as the four controllers that carry it. A SysEx message, joined from its
  packets, becomes a data event.
  The plugin's events come back as the exporter reads a host's, each on the
  group of its event bus, so its notes keep their tuning, and its controllers,
  program changes and system messages come back as MIDI 1.0. VST3 puts a
  note's own controllers and an attribute other than its pitch on the note's
  host id, and it has no event for a note's pitch bend. A note from a device
  names no host id, so these are dropped and counted, and the note itself
  still plays. A block carries as many events as the engine takes, up to
  4,096 points on 256 parameters, and SysEx messages as long as the engine
  takes. It drops and counts the rest.
- **The C interface** takes UMP, so it gets each packet as the app hands it
  over. That is MIDI 2.0 from a device, because the device layer upgrades
  each input (D115).
- **Activity** shows each message in and out, laid out as the Windows MIDI
  Services monitor shows one. Each row has where the message went, which is
  the plugin or out to the devices, its packet's words, its group and channel
  counted from 1, its message type, and its frame. Its fields name keys so
  that middle C is in octave 4, and count programs from 1 (D116). A message
  is stamped with the time that its frame plays, from its block's start on
  the devices' clock, and the messages in and out of one block keep its frame
  order. No entry is stamped before the entry logged before it. The audio
  thread hands each message to the main thread through a wait-free ring that
  holds 4,096 of them and allocates nothing. When the ring is full, the audio
  thread counts the messages that it can't log, and the log says how many it
  missed and how many packets the format dropped. The device layer's lines,
  such as a device that opened or did not, go to the log too.
- **The VST3 test host** holds as many events in a block as the engine takes
  and sends, which is 2,048, and its queues share a pool of 4,096 points, so a
  block of real MIDI allocates nothing. The allocation gate plays the dev
  host's callback with MIDI in and out in both formats.

Open: the virtual MIDI endpoint stays planned. The translation in
VST3 is one host's, and real hosts differ. Some send a note expression for
MPE in place of points on the proxies, and Cubase reads MIDI 2.0 controllers
through `IMidiMapping2`, so a real host still comes before a release. No test
lists real devices, because the device layer has no fake backend.

**Alternatives.** MIDI in the C interface alone would have been less work, but
VST3 is the format that most hosts load, so the dev host would have shown the
format least like a host's. One switch for every input, or the plugin's filters
alone, were the other ways to choose devices, but an author who tests with one
keyboard among several devices wants that one. A translation of the dev host's
own would have checked the exporter with independent code, but it repeated the
exporter's work and did less of it, so the test host shares the exporter's
conversions, and the exporter's own tests check them against the SDK. A switch
that upgraded MIDI 1.0 before the C interface got it was built and dropped,
because the device layer upgrades each input already, and the engine upgrades
MIDI 1.0 as it arrives (D114), so the switch changed nothing that a plugin
reads. The test host's queues could each have held more points, but each
would then hold its room alone, and one pool holds a block's points wherever
they fall.

[History](decision-history.md#d135-midi-in-the-dev-host)

### D138. The controller that drives a parameter

**Question and C++ Seam.** How does a page name the controller that drives a
parameter? (D134) D134 tells a page that a controller drives a parameter, but
not which one, so a plugin whose page shows it had to list learn's mappings
at every tick and bind the list as a value. Not checked against C++.

**Rust.** A parameter's state carries the controller's name, which Rust makes
as it makes the parameter's `text`.

- **The name.** It is the `Display` of learn's `Source`. It starts with the
  control, as in "CC 20", "NRPN 300" or "note C4", whose key is named by
  `hapto-midi`'s `Key`. The channel and the group come next, counted from 1,
  where the source has them, as in "CC 20 on channel 2, group 3". The first
  group goes unnamed, because MIDI from a device without groups arrives
  there. A capture always takes its message's group, so almost every name
  would otherwise end in "group 1".
- **The protocol.** At version 7, a parameter's state carries the name as its
  `controller`, which is left out while no controller drives the parameter.
  While learn waits for another controller, the state is `armed` and still has
  the name, because the first controller drives the parameter until then.
- **When it reaches the page.** The dispatcher's `Learning` reads the learn
  state and the name in one call, as a `LearnReading`. When learn's count of
  changes moves, the next tick posts each parameter whose reading isn't the
  one last posted. So the page gets the new name even when the parameter stays
  `learned`, as when one mapping replaces another or a project loads.
- **The menu.** Hapto's own Forget names the controller that it forgets, as
  in "Forget CC 20 on channel 2". A label that `Page::with_learn_texts` sets
  never does, because the name is in English, so a label in another language
  would be only half translated.
- **The page.** `useParam`'s result has `controller`, which is `undefined`
  while no controller drives the parameter. A parameter's state in
  `mockWebView` takes one too, and its learn is then `learned` unless the
  test gives another. The gain's page shows it beside its Learn button.

Open: a page in another language shows the name in English, because Rust makes
it and nothing translates it. A hook in which the plugin names a `Source`
itself, beside `Page::with_learn_texts`, would fix both the page and Forget.

To confirm, the choices made beyond the owner's:

- the names `controller`, `LearnReading` and `Learning::read`
- "note C4" for a note, and no name for the first group
- `controller` left out of a state with none, in place of a null
- Forget naming the controller only where the plugin sets no labels
- a fake's parameter that is learned once the test gives it a controller

**Alternatives.** The page could have got the source's numbers and made the
name itself, which a page could then translate, but each page would count the
channels and name the keys for itself. The name could have been part of the
`learned` state, but a parameter that is `armed` can have one too. Forget's
label could have stayed the same, or a plugin's own label could have marked
where the name goes, but that label would still have been half translated. The
protocol could have stayed at version 6, which no release has, but the shape
file keeps one line for each version, and its check refuses a changed one.

[History](decision-history.md#d138-the-controller-that-drives-a-parameter)

### D139. Values that skip equal writes

**Question and C++ Seam.** How does a plugin refresh its page's values at each
tick, and make them, without a line of its own for each? (U7, D106, D128) Not
checked against C++.

**Rust.** With two calls.

`Value::set_if_changed` writes a value as `set` does if it differs from the one
held, and returns whether it did. It compares and writes under one lock, so a
write from another thread never lands between the two.

- **An equal value is no write.** It moves no change count, so the page isn't
  sent the value again, and a saved value isn't captured again. The origin
  stays that of the write that stored the value, and undo records nothing.
- **In a gesture.** An open gesture doesn't take an equal value, so a gesture
  whose writes are all equal records no step. If the value is one that the host
  wrote during the gesture, it stays the host's.
- **While a restore applies.** An equal value is no write there either, so it
  doesn't take the restore's origin.
- **A value that isn't equal to itself.** It is written at every call, because
  `PartialEq` says that it differs. A NaN is one. Undo compares by its own rule
  (U7), in which a NaN equals itself.

`ValueFields::new` makes a struct whose values all have defaults, such as
`PanelValues::new(parts.set())`. The derive writes it for every struct, with a
bound on each field, and only a call is held to the bounds. So a struct with a
value that has no default still derives, and a call of its `new` fails to build,
with an error that names the field's type and says what to do. A struct that has
a `new` of its own keeps it, because Rust prefers a type's own method to a
trait's.

Open: a struct that mixes values at their defaults with another, such as a saved
value, makes each field itself.

To confirm, the choices made beyond the owner's: the bool that `set_if_changed`
returns, what an equal value means in a gesture and while a restore applies, no
such call on a `ValueGesture` or for a derived write, and `new` as a method of
`ValueFields` that takes the parameter set.

**Alternatives.** `set` could have skipped an equal value itself, but a type
that can't be compared would then have no setter. A value could have been
compared as it is posted, but undo and every other reader of the count would
still see a write. The derive could have written `new` as a function of the
struct's own, which clashes with one that the struct already has, or have
implemented `Default`, which has no parameter set to make a value in. A second
derive, for a struct whose values all have defaults, would be one more name to
learn.

[History](decision-history.md#d139-values-that-skip-equal-writes)

### D140. Values that the processor writes

**Question and C++ Seam.** How does a page show what the audio thread is doing,
such as a level or the keys held down? (D9, D106, D128, D139) Not checked
against C++.

**Rust.** With a `LiveValue<T>`, which is a field of the struct of the page's
values (D128). The processor writes it through a `LiveWriter<T>`, and the page
reads it with `useValue`.

- **A level meter.** Nearly every plugin has one, so this is designed for it
  first. The plugin holds a `LiveValue<[f32; 2]>`, and its processor ends each
  block with `self.level.write_max(block.audio.peaks())`. Several blocks may run
  between two ticks, so the writer keeps the largest level of each channel until
  a tick has taken it, and then starts again. So no peak is lost. The writer
  learns that its last value was taken from `triple_buffer`'s
  `Input::consumed`. `Audio::peaks` is new, and returns an array of the
  channels' peaks in every layout. On the page, `useFalling(level, rate)` in
  `@hapto/page` shows a higher level at once and falls to a lower one at that
  rate, a step in each frame. A meter that falls a step as each value arrives
  would stop partway, because an unchanged value sends no message.
- **Other values.** `write` sends the newest, such as the keys that a synth
  holds down. Those have a type of Hapto's, `hapto_host::KeySet`, which is a bit
  for each of MIDI's 128 keys and reaches the page as the list of key numbers.
  It lives in `hapto-host` because the page's types are made there, and
  `hapto-midi` has neither serde nor the bindings' crate. A processor collects
  one from the keys of its tracker's held notes. `merge` combines a value with
  the one that no tick has taken yet, such as a peak with its RMS level, of
  which the tick takes the largest peak and the newest RMS. A tick that takes a
  value while `merge` runs may get it again at the next tick, so the function
  that combines them is one that the same value twice doesn't change.
- **A reading to keep.** A clip light that stays lit until it is clicked is a
  plain value. The plugin reads the live value at its idle and sets the plain
  one, and the page sets it back.
- **The write.** It copies the value into a `triple_buffer` and swaps one
  atomic, with a page open or with none. It never waits, locks, allocates or
  frees. The swap is the hand-off, so this adds none of its own for a model to
  check, and a test makes the tick land in the one place where it can race with
  `merge`.
- **A large value.** `write` takes its value by value, so a processor may build
  it on the audio thread's stack, which a host may keep small. An instrument
  built on Hapto writes a view of every key, 42,520 bytes. In a release build on
  Windows, the function that wrote it from a reference that a `&mut self` method
  returned reserved 42,560 bytes of stack with `write`, and 40 bytes with
  `write_with`. `write_with` passes a closure the writer's own copy of the last
  value written, which the closure changes in place, so a closure that sets only
  some fields writes the others as they were. The writer then copies the value
  into the buffer with one `memcpy`, in a debug build too. A test writes a value
  of 1 MiB in place on a thread with a stack of 256 KiB. `merge` has no form in
  place, because no value that is merged is large yet. Hapto keeps every copy
  of the value on the heap (D164), the writer's two among them, so a processor
  that holds a writer stays small however large the value is. A value of more
  than 16 KiB is made, read and written by reference, as D164 says.
- **The tick.** The plugin's tick takes each value once, before it runs any of
  the plugin's code, and stores it if it differs from the one that the page
  reads, as `Value::set_if_changed` does (D139). Every page and the plugin's
  own code then read the one that was taken. So the page gets one message a
  tick at most, and none for a value that hasn't changed. And a peak that one
  reader saw isn't lost to another, such as a second window of the editor, as
  it would be if each reader took the value itself. The parameter set keeps the
  list of live values, so the plugin needs no parts for it. The tick reads and
  compares the value where it is kept and copies it with one `memcpy`, so it
  puts none of the value on the main thread's stack (D164).
- **Each activation.** `LiveValue::writer` makes a writer for one activation's
  processor. The one before it writes to a buffer that nothing reads, so the
  processor that an activation replaces may play on until it is dropped.
- **The resting value.** It is the one that the live value is made with, such as
  silence. The page shows it before the first write and while the plugin isn't
  active, so a meter or a lit key doesn't stay up. It shows it too once the host
  has run no block for half a second, because some hosts run none while the
  transport is stopped, and never deactivate the plugin. The audio thread notes
  each block that plays and the engine counts its ticks since, so a processor
  that panicked counts as one that plays none. When blocks come back, so does
  the last value, so a processor may write only what changed. A writer that is
  dropped leaves the resting value too, which a test with no host relies on.
- **Numbers.** A value that isn't equal to itself, such as one that holds a NaN,
  counts as the resting value, so it neither counts as changed at every tick nor
  reaches the page as null. `write_max` takes a NaN as its own channel's resting
  value, and leaves the other channels as they are. It writes an infinity as the
  largest finite number, because JSON has none. Any other infinity reaches the
  page as null, as a plain value's does.
- **The page.** It can't set one. The bindings declare its key `readonly`, and
  `useValue`'s result for such a key has no `set`, nor for a key that may be
  such a one. A `setValue` that names one
  all the same stores nothing and is counted in `Refusals::read_only_values`.
  It is answered with the value held, as one that doesn't decode is. The
  protocol doesn't change.
- **The plugin's main thread.** `LiveValue::get` returns a copy of what the
  last tick took, and `LiveValue::with` calls a closure with it where it is
  kept.
- **A stream.** The page's README listed a `useMeter` as not built, which would
  send the page every value that the processor writes. A level meter no longer
  waits for it, so it is now `useStream`, for a page such as an oscilloscope.

Open:

- A processor can't tell whether a page shows its value, so a spectrum's
  transform runs with no page open.
- serde writes no array longer than 32, so a longer one needs a type of its own,
  which the docs of `ValueFields` show.
- A value can't be kept from resting, so an instrument that sleeps with its
  pedal held shows the pedal up.
- A processor that plays a block and doesn't write leaves its last value up, as
  one that returns early does. The docs say to write in every block.
- While a menu or a command's dialog is up on Windows or macOS, its message loop
  runs inside the tick, so every meter stops until it closes.
- A page that has stalled, such as a hidden window's, still gets a message at
  each tick that the value changes, as it does for an automated parameter.
- `merge`, and `write_max` for more than 4,096 channels, take their values by
  value, so no call merges a value of more than 16 KiB yet (D164).

To confirm, the choices made beyond the owner's:

- the names `LiveWriter`, `write`, `write_max`, `merge`, `Audio::peaks` and
  `useFalling`
- the name `write_with`, and a closure that gets `&mut T` in place of a
  `write_from(&T)`. A processor that holds only part of the value, such as the
  inside of a wrapper type, would have to build the whole value on the stack to
  call `write_from`. But `write_with(|value| *value = *other)` copies through
  the stack in a debug build, which `write_from` would not.
- `write_with` changing the writer's own copy and copying it into the buffer
  once, in place of copying the last value into the buffer, changing the buffer
  and copying it back, which takes two copies. A closure that panics leaves the
  writer's copy part-changed and writes nothing. Hapto runs no more blocks on a
  processor that panicked, and the next activation's writer starts from the
  resting value, so Hapto never writes that copy.
- a slice copy into the buffer, which is one `memcpy` in a debug build too, and
  `write` and the writer's drop going through it as well, in place of
  `Input::write`
- no `merge_with` until a value that is merged is large
- `write_max` for several channels written in place, and not through `merge`,
  whose arrays a debug build copied through the audio thread's stack many times
- the resting value, and half a second without a block before it shows
- a NaN shown as the resting value, and a panic for a resting value that is one
- the tick, and not each page, taking the value
- the value tied to the parameter set, so that it needs no parts
- `readonly` in the bindings' `Values` as the mark of a value that the page
  can't set
- `triple_buffer` as a dependency of `hapto-params`

Where the value is kept, `from_ref`, `with`, the limit on the calls by value and
the `unsafe` copy are D164's, which says what both owners decided and what is
still to confirm.

**Alternatives.** Each plugin could have kept writing atomics of its own, which
is what this replaces. A type of its own for a meter, `Meter<2>`, would have
left nothing to choose in the processor, but a gain reduction or a spectrum
would then need another. Each write between two ticks could have been sent in a
batch, which a meter would throw away but for the largest. The page's side could
have taken the value as it posts it, which needs no list of live values, but
then two readers share out the peaks between them, and a peak from before a page
opened waits to be shown in it. The value could have gone back to silence at a
tick with no new one, as a meter written by hand with an atomic's `swap` does,
but a block is often longer than a tick, so the meter would flicker. A value
could have had a wrapper type in the bindings, as `Live<number>`, in place of
`readonly`, at the cost of one more name that a page imports.

[History](decision-history.md#d140-values-that-the-processor-writes)

### D141. Values that the plugin hands its processor

**Question and C++ Seam.** How does a plugin give its processor something large
that a worker thread loaded, such as a sample, an impulse response or a neural
model, while the processor plays? (D9, D127) Not checked against C++.

**Rust.** Through a `Handoff<T>`, where `T` is `Send`.

- **The calls.** The plugin makes one with `Parts::handoff`. In `activate`,
  `Handoff::receiver` returns a `HandoffReceiver<T>` for that activation's
  processor. `Handoff::send` hands over a value from any thread but audio. The
  processor calls `take_newest` at the top of each block, which returns whether
  there was a value to take, so the processor can start the new one from its
  beginning. It plays the value through `get_mut`, which returns `None` until it
  has taken the first.
- **The audio thread.** It never allocates, frees, locks or waits, and never
  drops a `T`. Two `triple_buffer`s connect each receiver with the main thread.
  One carries a box with the newest value, which the audio thread moves out of
  the buffer. The other carries back the box that it replaced. The audio thread
  takes a new value only once the main thread has collected the last box that
  came back, because it would otherwise overwrite that one, which frees the
  value in it. So a value sent just as the processor takes the one before it may
  wait for the next tick.
- **When a value is freed.** One that the processor replaced is freed at the
  next tick or send, or as the processor drops. One that no processor took is
  freed as a newer one is sent. Each may hold hundreds of megabytes, so it
  doesn't wait for a later send, as learn's replaced table does (D9).
- **Between activations.** A value outlives its activation. Many hosts
  deactivate the plugin to change the block size, and a plugin that lost its
  impulse response then would go quiet until the user loaded it again. As a
  receiver drops, it leaves its value for the next one, unless a newer value was
  sent. A plugin that keeps its last processor past `deactivate` keeps the value
  with it until that processor drops.
- **A value for one sample rate.** The plugin calls `Handoff::clear` in its
  `activate`, and sends another value. A clear also reaches a processor that is
  running, so it unloads a sample too. A load for an old rate may end after the
  rate has changed, so the plugin checks the rate on its main thread, where it
  activates, before it sends.
- **A drop that panics.** A value's drop is the plugin's code. A panic in it
  counts as a fault at a tick or a deactivation, and in a send it unwinds into
  the code that called `send`. Each value is freed on its own with no lock held,
  and those that remain wait for the next tick, because a second panic while the
  first unwinds would abort the host.

Open:

- A processor can't hold the old value and the new one at once, so a fade from
  one to the other lasts one block at most.
- A voice of `Poly` can't borrow the value, so an instrument hands over a
  whole `Poly`. The new one plays no note and has its pedals at rest, so a
  load cuts the notes that sound, and a pedal held through it does nothing
  until it moves again.
- Both values are in memory until the old one is freed, and nothing tells the
  main thread when the processor takes one.
- A processor can't hand a value to the main thread, such as a recording.

To confirm, the choices made beyond the owner's:

- the names `HandoffReceiver`, `receiver`, `take_newest`, `get_mut` and `clear`
- a value that outlives its activation, and a clear that reaches a running
  processor
- a `bool` from `take_newest`
- a handoff that any thread may keep a clone of

**Alternatives.** Each plugin could have kept rings of its own, which is what
this replaces. A mistake in one frees memory on the audio thread, and a send can
find it full. The processor could have shared the value through an `Arc`, as
JUCE's tutorial does with a `ReferenceCountedObject`, but then it couldn't
change the value, as one that plays voices does. A value could have ended with
its activation, so that none built for another sample rate plays, but a plugin
would then go quiet at a change of block size. `take_newest` could have returned
the new value, but a processor that used that alone would play one block and
stop.

[History](decision-history.md#d141-values-that-the-plugin-hands-its-processor)

### D136. MIDI from a plugin to its own processor

**Question and C++ Seam.** How does a plugin send MIDI to its own processor, as
a keyboard on its page does? (D23, D114, D116, D126, D133) Not checked against
C++.

**Rust.** Through a `MidiSender`, which `Parts::midi_sender` returns. Its `send`
takes any `Message`, as `MidiOut::send` does, and the engine plays what was sent
at the start of the next block. So the processor reads it in `block.midi` and
needs no code for it, in every format.

- **In the block.** The sent messages are at frame 0, in the order they were
  sent, ahead of the host's own MIDI in that block. A block of no frames plays
  nothing, so they wait for the next block with frames. A block may start
  between two sends, so a chord's notes can start in different blocks.
- **Learn.** They join the block once learn's audio side has read it. So a key
  clicked on the page while learn is armed isn't learned, and a controller sent
  from the page moves no parameter that learned it.
- **The origin.** Each packet has the origin `Origin::Plugin`. So a plugin that
  maps the host's controllers to its own, as a piano does for a pedal that the
  user taught it, can leave its page's alone. A processor that passes such a
  packet on sends it to the host like any other.
- **The host.** It doesn't record them, because they don't come from its track.
- **Activation.** An activation drops what was sent before it ends, so nothing
  sent while the plugin is inactive plays, and nothing sent from `Plugin::new`
  or `Plugin::activate` does. So a plugin gives its new processor its program
  directly.
- **Late notes.** A note-on is dropped if the host has run no block for half a
  second, so the keys clicked meanwhile don't all sound when its blocks return.
  Any other message waits. A host that bypasses an Audio Unit runs none, for
  example. The engine counts its ticks since the last block, because the audio
  thread must not read a clock.
- **The queue.** They wait in the queue that the Audio Units exporter keeps its
  host's MIDI in, whose audio side neither waits, locks nor allocates, and which
  has loom models. It holds 2,048 packets, as many as a block takes, and the
  first message sent makes it, so a plugin that sends none takes no memory for
  it. It adds the packets of one message together, and a drain takes only what
  was added before it began, so no drain takes part of a message.
- **No room.** A message that finds no room is dropped, and the next block's
  `Midi::dropped` counts it, as it counts the MIDI that the host's side lost. So
  a processor that acts on a loss acts on this one too. `send` returns nothing,
  as `MidiOut::send` does.
- **Groups.** A message on a group past the plugin's `midi_groups` never
  reaches the processor, as a host's doesn't (D133). Sending one is the
  plugin's mistake, so a debug build panics at the send, as it does for a block
  whose processor sends one out. A release build drops it and counts it, as it
  counts a host's.
- **Threads.** A sender is `Send`, `Sync` and `Clone`, because the queue takes
  packets from any thread. It sends from any thread but audio, because a send
  allocates, and a debug build panics at one made under the audio-thread mark
  (D67).
- **A plugin without MIDI input.** `Parts::midi_sender` panics, as
  `Parts::midi_learn` does (L11). The processor would get no MIDI, and the
  plugin's author fixes it in its source.
- **Tests.** `Driver::sent_midi` takes what was sent, so that a test with no
  host can put it in the next block that it hands the processor. It panics in a
  host, where the engine takes it, because two drains at once would leave the
  queue unable to drain again.
- **A note-off's constructor.** `NoteOff::new` makes one from a key, as
  `NoteOn::new` makes a note-on, because a page's keyboard has no note-on left
  when a key is let go.

Open:

- A sent note and a host's note on the same key, channel and group aren't kept
  apart, because one decoder reads both. A note-off sent for the key ends both
  notes. So does the host's, but a host that names its notes, as VST3 does, ends
  only its own. A plugin that needs them apart sends its notes on a channel
  that the host doesn't play, where they miss the host's pedals and bends.
- A key pressed and let go between two blocks starts and ends at frame 0, so an
  instrument with a short release may not sound it. Spreading such events over
  the block would sound them.
- A SysEx waits whole, but a block that the host's MIDI has nearly filled may
  take only part of it. And a message sent on the group of a SysEx that a host
  spreads over several blocks cuts that SysEx short, as any message between its
  packets does.
- A note-off is lost when the page has filled the queue while the host runs no
  block, as a fader that moves for half a minute does. The next block counts it.
- A reset runs before the block's MIDI, so a message sent just before the reset
  plays after it.
- A sender on another thread may be partway through a push while an activation
  empties the queue. What other threads pushed behind it then stays, and plays
  after the activation.
- A host that has stopped running blocks plays nothing that the page sends.
  VST3 and Audio Units give a plugin no call that asks for a block.

To confirm, the choices made beyond the owner's:

- frame 0, ahead of the host's own MIDI
- what an activation drops
- note-ons alone dropped after half a second without a block
- the names `MidiSender`, `Parts::midi_sender`, `Driver::sent_midi` and
  `Origin::Plugin`
- a loss counted in `Midi::dropped`, with nothing returned from `send`
- the panics: for a plugin without MIDI input, for `Driver::sent_midi` in a
  host, and in a debug build for a group past the plugin's
- a sender that any thread may keep
- `NoteOff::new`

**Alternatives.** Each plugin could have kept a ring and a message type of its
own. The sender could have had a new ring, from a crate such as `rtrb` or like
the one in `hapto-midi-devices`, but `hapto-host` already had a queue that takes
packets from any thread. `send` could have returned an error for a full queue,
but a page has nothing to do with one. The engine could have kept a sent note
apart from a host's by giving it an id, as VST3 gives a host's note one. But a
host that doesn't name its notes would still end both, and a plugin's MIDI out
would send that id to a host that never made it. A message could have been
dropped for its own age, whatever it was, but a fader or a program change that
is dropped leaves the page and the processor apart from then on.

[History](decision-history.md#d136-midi-from-a-plugin-to-its-own-processor)

### D142. A learned controller and the plugin's MIDI

**Question and C++ Seam.** Can a plugin keep a learned controller out of the
MIDI that it reads? (L5) The C++ Seam never removed a message. So when a
piano's user teaches the expression pedal to the output level, the pedal moves
both the level and the piano's expression.

**Rust.** Yes, with `Config::exclusive`. It's off by default, so L5 holds for a
plugin that doesn't turn it on, and it's fixed when learn is made, as the rest
of `Config` is.

- **What is removed.** Learn removes each message that a mapping matches, by its
  control, and by its group and channel where the mapping names them. That
  includes a message that writes no value, such as an NRPN's high byte that
  comes without its low byte. While a target is armed, learn also removes each
  message that it captures, whether or not the poll maps that one.
- **What stays.** Everything else stays, in its order, such as SysEx, per-note
  controllers and note-offs. A note-off stays because a note that was held when
  its key was mapped would otherwise never end.
- **A footswitch's release.** A footswitch at 0 stays too, even when it drives
  a target, because one that was down when the user taught it would otherwise
  stay down. The footswitches are controllers 64 to 69: the sustain pedal,
  portamento, the sostenuto and soft pedals, legato and hold 2. A release does
  nothing in a plugin whose switch is up, so learn doesn't track which are
  down. It removes every other value, because a piano plays a half-pressed
  pedal.
- **A channel mode message.** Controllers 120 to 127, such as All Notes Off,
  stay too, because a panic button that the user taught must still end a
  hanging note. Learn captures none of them unless the plugin turns
  `reserve_channel_mode` off, but a mapping made by hand, or loaded with a
  project, may listen to one.
- **A shared controller.** A controller that the plugin shares stays on the
  channels where it shares it (D155).
- **The block after the poll.** Learn removes the taught controller from every
  block, because the poll publishes its mapping before it disarms, and a block
  reads the arm before the mappings.
- **The rest of the engine.** Learn runs before anything else reads the block's
  MIDI. So a removed message is in neither the messages nor the packets of
  `block.midi`, and it isn't counted as dropped. A plugin that passes its MIDI
  on to the host doesn't pass it on.

Open:

- The plugin keeps the last value that it read of a controller before the user
  taught it. So an expression pedal taught while it's at 0 leaves a piano
  silent. Learn could send the plugin the controller's resting value as it maps
  it, which would also replace the rule for footswitches.
- A pedal that rests above 0 stays down if it was down when the user taught it.
- A plugin whose processor learns controllers of its own can't learn one that
  already drives a target, because the processor doesn't read it. A plugin that
  did so for its pedals names them as remaps instead (D143).
- A mapping listens to one byte of a MIDI 1.0 14-bit pair, so the other byte
  still reaches the plugin.
- A taught bank select (controllers 0 and 32) still sets the bank of the next
  program change, because the upgrade puts it there before learn runs.
- The increments and decrements of a taught NRPN still reach the plugin. They
  name no number, so a plugin that steps the last number it read steps another
  one.
- A note that was held when its key was mapped can end early. If a VST3 host
  plays the key again under another id, learn removes the new note-on, and the
  new note-off then ends the held note.

To confirm:

- the messages that always stay, a footswitch's release and the channel mode
  messages

**Alternatives.** It could have been on by default, but then a plugin's own MIDI
code would lose messages that the plugin never asked to lose. A plugin could
have gone on removing the messages itself, but its processor would need a copy
of learn's mappings, would get it a tick late, and would have to match messages
as learn does. For a pedal, learn could have tracked which pedals the plugin
read as down and kept only each one's first release, which takes more code and
sounds the same. It could have sent a release of its own when the user teaches a
pedal, but then the plugin would read MIDI that nothing sent. It could have
left the pedal down, but then the notes that it holds would sound until a reset.

[History](decision-history.md#d142-a-learned-controller-and-the-plugins-midi)

### D143. A remap

**Question and C++ Seam.** How does a user teach an instrument which controller
is its sustain pedal? (L1, L5, L9, D134, D142) Foot pedals send different
controllers, but learn only moved parameters, and only from the start of a
block. So an instrument wrote a learn system of its own for its pedals. Not
checked against C++.

**Rust.** Through a remap, a controller that the plugin reads and that the user
may replace with another one. The plugin names each one in `Plugin::REMAPS` with
a key, as `Remap::new("sustain", 64)`. Its processor needs no code, because it
reads 64 whichever controller the pedal sends.

- **A target.** A remap is one of learn's targets, `TargetId::Remap`, so it's
  armed, mapped, saved and loaded as a parameter is. `Learn::mappings` lists it,
  so the VST3 exporter binds its NRPN as any other mapping's (D22). It takes
  controllers alone, never notes.
- **The taught controller.** Learn rewrites each of its messages into the
  remap's own controller, at the same frame, on the same group and channel. With
  no curve, the 32 bits of the value stay as they are. A fine NRPN waits for its
  low byte, as it does for a parameter. Where the plugin shares a controller
  that plays a remap on another controller, the controller stays as itself,
  and the rewrite follows it as a copy (D155).
- **The remap's own controller.** Learn removes it on the groups and channels
  that the mapping listens to, and leaves it alone on the others and where the
  plugin shares it (D155). If the user taught it to another remap, it plays
  that one, so two pedals can swap. Where the plugin shares both controllers,
  each also reaches the plugin as itself, so each pedal plays both remaps.
- **One thing at a time.** A controller that the user taught to a remap does
  nothing else, except where the plugin shares it, where it also reaches the
  plugin as itself (D155). The newer mapping wins. Mapping a remap unmaps
  every other target that one of its messages could reach, and mapping any
  other target unmaps a remap in the same way. Until the user teaches the remap
  another controller, its own one may drive other targets too, unless learn is
  exclusive (D142).
- **A loaded project.** The remaps' entries land after the other entries, in the
  order of their keys, so a clash ends the same way whatever the order in the
  file. A parameter made at run time is mapped after them. An entry that learn
  held for a target (D54) lands only if the user hasn't since taught its
  controller to a remap.
- **What teaches.** While a remap is armed, learn removes each message that it
  captures, because the plugin would otherwise play it as what it was before.
  While anything is armed, it also removes each captured message that plays a
  remap. The armed target may take that controller, and the plugin would then
  never read the release. A controller that the plugin shares stays in both
  cases (D155).
- **A pedal's release.** D142's rule holds for what the plugin would read, so a
  remap on a footswitch's controller, 64 to 69, comes up in the plugin as its
  pedal teaches, whichever controller plays it and whichever way round. The own
  controller of a remap that another one plays is removed even at 0, because it
  would lift a pedal that the other one holds down.
- **Reserved controllers.** A remap may be taught any remap's own controller,
  even one that `reserved_ccs` keeps from parameters, so a plugin can reserve
  its pedals and still let them swap. Every other reservation holds.
- **Reversed.** `Learn::set_reversed` inverts the mapping's curve, or maps the
  remap to its own controller with an inverted one. It stays when the user
  teaches the remap another controller, unlike a parameter's curve, because a
  page shows it as a switch of the pedal's own.
- **Forgotten.** `Learn::reset` gives the remap its own controller back, not
  reversed, and takes it from the targets that kept it from the remap. So Forget
  on one of two swapped pedals gives both their own.
- **Saved.** An entry's `target` is `remap/` and the key. A parameter's key has
  no `/`, so a parameter may have a remap's key.
- **The page.** At protocol 8, a remap has a state of its own, with its learn,
  its controller's name (D138) and whether it's reversed. Its learn is `learned`
  only while a controller other than its own plays it, so one that's only
  reversed is `off`. The bindings type the hook's keys and are written without
  making the plugin, so the plugin names its remaps in a constant.
- **Cancelling.** `cancelLearning`, on `useParam` and on `useRemap`, stops learn
  waiting on that one target, so a control that goes away can't cancel another's
  learn. Choosing Learn in a parameter's menu while it's checked does so too.

Open:

- A remap has no native menu, though a parameter has one (D134), because the
  protocol and the host's menu both name a parameter.
- A pedal that's down while its controller changes, as when the user forgets the
  controller or loads a project, stays down until the new one moves. A pedal
  that the user teaches by pressing it comes up when the user lets go.
- A pedal that reads as down when the user reverses it stays down until it next
  moves, because the plugin reads the reversed value from the controller's next
  message. Learn could play the controller's last value again under the new
  curve.
- A remap on a controller outside 64 to 69 reads no release that learn takes,
  so a switch there can stay down, and a wheel can stay where it was. Its 0
  can't always stay, because 0 isn't where every controller rests: an
  expression pedal at 0 is silence. A remap could name the value that it rests
  at. That would settle this item, and D142's for a remap's own controller.
- A remap whose controller another target takes is no longer reversed.
- The user can teach a control change or an NRPN, but not a pitch bend or a
  channel pressure.

To confirm, the choices made beyond the owners':

- the names `Plugin::REMAPS`, `Learn::played_by`, `set_reversed` and `reset`
- `remap/` before a saved key, in place of refusing a parameter's key
- what a pedal's release means here
- a remap that stays reversed on another controller
- Forget, which takes the remap's own controller back

**Alternatives.** The plugin could have rewritten the MIDI itself, but each
instrument would write that again, and learn's own mappings wouldn't know its
controllers. A remap could have been a hidden parameter that the processor
reads, but a parameter moves at the start of a block and has no channel. The
keys could have come from `Config` alone, but then the bindings couldn't type
them.

[History](decision-history.md#d143-a-remap)

### D137. Notes tracked apart from voices

**Question and C++ Seam.** How does a plugin that doesn't play its notes on
`Poly`'s voices follow them? (D116, D117) `Poly` both followed the notes and
gave them voices, so a mono synth, an arpeggiator, an engine with voices of its
own and a piano each had to write the rules for keys, pedals and MPE again. The
C++ Seam had neither.

**Rust.** `hapto-midi`'s `NoteTracker` follows notes by D117's rules, and
`Poly` is a tracker with a voice for each of its places. It follows notes
rather than a piano's keys.

- **The places.** `NoteTracker::new(room)` makes a fixed number of places, and
  a note-on takes one by D117's rule for voices. So `Poly` keeps a voice for
  each place, and an engine of the plugin's own can do the same, with
  `TrackedId::index`.
- **The events.** `handle` takes a message and a closure, and calls the
  closure with a `NoteEvent` each time the message does something to a note. A
  note starts (`Start`), its key comes up while a pedal holds it (`KeyUp`), it
  is released (`Release`), or it ends at once, because All Sound Off came or a
  new note takes its place (`Cut`). A note that loses its place is cut just
  before the new one starts, so an engine that finds its voices by their
  notes' ids leaves none sounding. Each event gives its `TrackedNote`.
- **The notes held.** `held` lists them oldest first, and from its back newest
  first. A mono synth asks for the newest or the lowest after each message,
  and attacks, glides or releases as that note changes. It asks once `handle`
  returns, because the closure can't reach the tracker.
- **Released notes.** A released note stays tracked, so its expression follows
  MIDI 2.0's per-note controllers while its sound fades. A plugin that renders
  a sound for each note drops a note with `retain` once its sound ends, as
  `Poly` does. Otherwise a new note can cut a sound that still fades while a
  silent note keeps its place. A plugin with one sound for each key drops
  every released note, so that none is cut after its key is struck again.
- **Ids.** A `TrackedId` is the note's place and the count of notes before it,
  so no two notes share one, even where a host reuses a note id.
- **Dampers.** `dampers` returns the damper of each of the 128 keys, on the
  scale of `Expression::damper`, and includes the keys with no note, because
  an undamped string rings in sympathy. The sustain pedal furthest down on any
  channel lifts every damper, and a key that is down or that the sostenuto
  pedal holds keeps its own off the string. A plugin that plays its channels
  apart has a tracker for each. A damper moves with no event of its own, so a
  plugin reads them for each span, as it reads an expression.
- **The reset.** `reset` drops every note with no event, and clears and keeps
  what `Poly::reset` does.
- **`Poly`.** Its behaviour is as it was, and it plays its voices from the
  tracker's events as a plugin would. `Poly::tracker` lends the tracker to
  read, so a plugin on `Poly` tells a note that is held from one that sounds
  on through its release, which `Poly::notes` lists alike.

Open: a note that `retain` drops while it is held is held no more, so a plugin
that reads the dampers, or plays the notes held, has to keep its held notes even
when they are silent. All Sound Off cuts the notes tracked, so a plugin whose
sound goes on with no note, as a piano's sympathetic strings do, reads the
message itself.

To confirm, the choices made beyond the owner's:

- the names `NoteEvent`, `TrackedNote`, `TrackedId`, `KeyUp` and `Cut`
- a closure that `handle` calls, as the first sketch had, in place of an
  iterator that it returns
- a mono synth that asks for the notes held, in place of an event that says a
  start is legato
- a note that loses its place as a `Cut`
- `NoteEvent` exhaustive, so that a plugin's `match` has to say what each does
- `retain`, as `Vec::retain`, in place of a call that ends one note by its id,
  and letting it drop a held note as `Poly` does
- `dampers` for every key and channel at once with no event, in place of a
  query for one key or an event when dampers move, and on
  `Expression::damper`'s scale, where 0 is off the string
- `Poly::tracker`, which lends the whole tracker to read, in place of a
  `Poly::held` that forwards one of its lists

**Alternatives.** Each event could have given the newest note still held, as
the first form did. But that serves only last-note priority, and it needs
every change that a message makes to be collected before the first event, so
that none gives as held a note that the same message released. A start could
have named the note whose place it took, but an engine that finds its voices
by id could overlook that and leave a voice sounding. `handle` could have
returned the events as an iterator, as `Decoder::decode` does, but that needs
the same list, and it would keep the tracker borrowed just as the call does.
The events could have come through a trait with a method for each, as JUCE's
`Listener` does, which needs a type to hold what a closure captures. The
tracker could have followed a piano's keys, as its first sketch did, which
serves no mono synth, arpeggiator or MPE. A released note could have left at
once, which loses its expression while it fades. The tracker could have kept a
value of the plugin's in each place, as `NoteTracker<T>`, which a table indexed
by `TrackedId::index` does without a type parameter. Each key's damper could
have been an event, but one move of the sustain pedal would then be 128.
`dampers` could have followed one channel, but a piano that reads the first
channel's would then never damp a keyboard on another.

[History](decision-history.md#d137-notes-tracked-apart-from-voices)

### D144. The audio thread's writes and the host

**Question and C++ Seam.** Does the host hear a parameter write made on the
audio thread? (H4, D1, D28, P6) A learned controller wrote its parameter with no
word to the host, so the host showed the old value and couldn't record the move.
A processor that changes one of its own parameters had no write that the host
hears. The C++ Seam relayed learned writes, off by default, as H4 says. JUCE's
`setValueNotifyingHost`, called from `processBlock`, reaches a VST3 host as an
output parameter change in `process`, with no gesture, because its wrapper drops
a gesture that isn't on the message thread. It reaches an Audio Units host as a
value event, sent from the audio thread.

**Rust.** H4's relay, which tells the host at the main thread's tick and never
stores the value again.

- **What it tells.** `AudioParams::edit(param, value)`, the processor's own
  write in real units, of a typed parameter or by id, is always relayed. It
  returns whether it changed the value. A learned write is relayed when the
  plugin sets `Config::tell_host`, which is off by default because most hosts
  map MIDI themselves (H4), and `Learn::set_tell_host` changes it later. A write
  that changes nothing isn't relayed, and the host hears the snapped value that
  the store holds. Undo records none of it. A parameter made at run time, which
  no host lists, is stored, and the host hears only that its project changed.
- **A sync from the audio thread.** `AudioParams::sync` writes as
  `ProgramParams::sync` does: the host re-reads every value at the next tick and
  records no automation. It's for a change that follows from MIDI that the host
  records itself, such as a message that changes an instrument's setting. An
  edit there would put the message's effect in an automation lane too, which
  Touch would undo a moment later and every playback would write again.
- **Bursts.** Each burst reaches the host as one gesture: a begin, the newest
  value at each tick, and an end at the 60th tick with no new value
  (`RELAY_IDLE_TICKS`), about a second. A controller turned a step at a time, a
  quarter of a second apart, stays one gesture. Learn's bursts of a UI-tier
  target end after 15 ticks, which is a different job: they make a sweep one
  undo step. `HostEventDrain::tick` ages the bursts once per main-thread tick,
  apart from `drain`, which may run more often. Every shell tells the relay
  through `HostLink::tell`, as it tells a user's drag. In VST3 that's
  `beginEdit`, `performEdit` and `endEdit`, in Audio Units the gesture and value
  events, and in the C interface the host's `begin_edit`, `perform_edit` and
  `end_edit`. The standalone app has no host to tell.
- **The user.** A gesture of the plugin's own `Edit` counts as the user's, as H4
  says.
- **A write that came after.** The relay keeps the change count of each
  parameter's newest relayed write, and tells the host only when the store's
  count is still that one. So a user's click, a sync, a restore or a host's
  write after a relayed write leaves the relayed value untold, which a host that
  sends a told value back would otherwise apply over the newer one.
- **The echo.** A VST3 host sends each told value back to the processor in a
  later block, and so does the JUCE adapter through the C interface's `set`.
  While the relay tells the host of a parameter, those two shells ignore the
  host's writes of it, all of them and not only those equal to a told value,
  because an echo of an older value would step the parameter back. An Audio
  Units host reads a parameter that it's told of and sends nothing back, so its
  writes always land.
- **Edge cases.** A deactivation doesn't end a burst, which ends at its 60th
  quiet tick, because ticks go on. A release, or a host's new handler, ends it
  as it ends a user's gesture. On Linux, a VST3 host that ticks the instance
  only from editors' frames stops ticking it when the last frame goes, so the
  relay's bursts end then. A host that calls back into the plugin from
  `beginEdit` finds the drain borrowed, so a nested tick does nothing. Every
  listed parameter is automatable, so none is left out for that. While the host
  automates the parameter, it hears the relay as it hears a user's drag, and
  takes it or not by its automation mode.
- **The page.** Nothing changes there. The page shows an edit or a learned write
  at its next tick, as it shows a host's.

Open:

- VST3 also has `outputParameterChanges`, which is sample-accurate, and which
  the specification intends for a change that the processor makes. A host that
  records only those hears nothing of the relay.
- The host gets one value per tick, so it records a burst at the tick's rate,
  about 60 a second, and not at the block's.
- While the relay tells a VST3 host or the JUCE adapter of a parameter, the
  host's own automation of it is ignored too. Whether a host sends back each
  told value, and how late, isn't checked against Cubase, Live or Reaper.

To confirm, the choices made beyond the owners':

- the names `AudioParams::edit`, `AudioParams::sync`, `Config::tell_host`,
  `Learn::set_tell_host` and `RELAY_IDLE_TICKS`
- a processor's own edit, always relayed, with no option
- the 60 quiet ticks that end a burst
- a burst that stops telling the host at the tick when a gesture opens, and not
  only at a tick with a value
- an edit that returns whether it changed the value, and is no edit when it
  didn't
- every host write of the parameter ignored while the relay tells a VST3 or C
  interface host of it

**Alternatives.** The relay could have been VST3's `outputParameterChanges`, as
JUCE's is, which is sample-accurate. But it carries no gesture, which a host's
touch and latch modes need, and Audio Units and the C interface have nothing
like it. The option could have covered the processor's own edits too, but a
processor that calls `edit` asks for the host to record it, and one that doesn't
calls `sync`. The tick could have scanned every parameter for a flag, as the
drain does for the UI's edits, but a plugin with thousands of parameters would
then pay for that at every tick while a controller moves, so the audio thread
puts each parameter that it writes in a ring, once. The shells could have
ignored only an echo equal to the last told value, but an echo of an older value
would still step the parameter back.

[History](decision-history.md#d144-the-audio-threads-writes-and-the-host)

### D145. A parameter's own text

**Question and C++ Seam.** How does a plugin show a parameter's value as text of
its own, such as "12.00 kHz", "-inf" at a gain's bottom or a key's name, and
read what a user types back? (P17, D90, D93, D125) A parameter showed only a
number with the decimals of its step, a choice's label, or On and Off. The C++
Seam's plugins gave JUCE's parameters a `stringFromValue` and a
`valueFromString` of their own.

**Rust.** A float's declaration takes a format, `fn(f32) -> String`, and a
parse, `fn(&str) -> Option<f32>`: `FloatDecl::with_format` and `with_parse`,
the derive's `format = …` and `parse = …`, and the same two on `ParamDecl`. A
parameter made at run time takes them too. `ParamDecl::format_real` and
`parse_real` call them, so every host, the C interface, the page's `text` and
`enter`, and the dev host use them.

- **Plain functions.** A declaration stays a `const`, so `checked` still
  refuses a mistake at `cargo check` (D93). A closure that captures nothing is
  one, as `|db| text::decibels(db, FLOOR)` is, where the range starts at the
  constant `FLOOR` too.
- **The unit.** The format's text is what comes before the unit, as JUCE's
  label and nih-plug's unit are. A host shows the declaration's unit beside
  the text, VST3 in `ParameterInfo::units`, and the page after a space. A text
  whose unit changes with the value, or that shows a word such as "Off" at
  some values, writes its own unit, and its declaration has none. A
  declaration may have both, so "-inf" shows as "-inf dB" on the page.
- **A unit written twice.** Building the set, or a parameter made at run time,
  calls the format at the range's start, the default and the end, and refuses
  with `DeclError::UnitInText` a declaration whose unit already ends one of
  those texts, with at most one letter right before it, as "Hz" ends
  "12.00 kHz". So `unit = "Hz"` with `text::hertz`, which hosts would show as
  "440 Hz Hz", is refused, on a range that shows only kilohertz too.
- **What a format is given.** A legal value, snapped to the range and its
  steps, or the range's start for one that isn't finite, because Audio Units
  passes the host's own number.
- **What a parse is given.** The text with the whitespace at both ends
  trimmed, and without the unit when it ends with the unit in any ASCII case
  after a character that isn't a letter. So with the unit "s", "250 ms"
  reaches the parse whole. Hapto's own reading removes the unit the same way.
- **What a parse returns.** `None` names no value, so VST3's call answers
  `kResultFalse`, the C interface's `false`, Audio Units'
  `kAudioUnitErr_InvalidPropertyValue`, and the page's `enter` changes nothing
  and is answered with the state (D15). A value is written as any is, so it
  clamps to the range and snaps to its steps, and Audio Units answers it made
  legal so, because a host takes the value it answers as it is. An infinity
  reads as the end it points to, so a parse can name an end without knowing
  the range, and NaN names no value.
- **A format without a parse.** Typed text is read as Hapto reads it, a number
  in the parameter's own units, which refuses "12.00 kHz" rather than read it
  as 12 Hz. A format that shows other units, such as a percentage of 0 to 1,
  needs a parse.
- **Bool and choice.** They take neither, because a bool's text is On and Off
  and a choice's is its labels, which Audio Units lists as value strings and
  the page's map types. The derive's option on one fails `cargo check` with
  the compiler's "no method" error (D93), and a table's with one is refused
  with `DeclError::TextNotContinuous`. A bool that needs other words is a
  choice of two labels, which hosts then show as a list and not as a switch.
- **Threads.** Hapto never calls them on the audio thread, which
  `format_real` and `parse_real` assert in a debug build. A host asks for text
  on any other thread, Audio Units on several at once, so a format or a parse
  must not read the plugin's state.
- **A panic** in one is a fault of the host's call that asked, which its
  exporter catches as it catches any panic in plugin code there.
- **Common pairs.** `hapto_params::text` has `hertz`, `milliseconds` and
  `decibels`, each with its parse, and `hapto_midi::key_name` and
  `parse_key_name` show and read a key's name. There is no percentage, because
  a range from 0 to 100 with the unit "%" already shows and reads as one.
- **Saved projects.** The text is never saved.

Open:

- A later `BoolDecl::with_labels(off, on)` would give a bool other words and
  keep it a bool.
- A decimal comma, as in "1,5 s", reads as no value, in the common parses and
  in Hapto's own reading.
- A text that depends on another parameter, such as a time synced to the
  tempo, can't be written per instance, because a format captures nothing.
  Such a plugin declares two parameters.
- The JUCE adapter cuts the text to the length that the host asks for. JUCE
  passes that length to `stringFromValue`, so a JUCE plugin can write "12k",
  but an AAX control surface with a short display shows "12.00 " here.
- The check for a unit written twice sees three values, and no word such as
  "Off" before the unit, so such a format declares no unit by its docs alone.

To confirm, the choices made beyond the owners':

- the unit as a label beside the format's text, and the refusal of a unit
  that the text already ends with
- the value snapped before the format sees it, and the unit removed before the
  parse sees the text
- an infinity from a parse read as an end of the range
- the common pairs and their text, and the floor of `decibels` given through a
  closure
- `key_name` and `parse_key_name` in `hapto-midi`, where a number reads as
  itself

**Alternatives.** A boxed closure, as nih-plug's `Arc<dyn Fn>`, can capture
state, but a declaration would no longer be a `const`. A format given the
declaration would let `decibels` find the bottom itself, but the bottom is a
constant the plugin already wrote. A bool's or a choice's format would disagree
with the labels that Audio Units and the page list. A choice of many labels,
such as a key's 129, could have become a stepped float with a key's name as its
format, as the first sketch had it, but a stepped float is continuous to every
host (D12), so VST3 would lose its list, Audio Units its value strings, and a
host its menu of keys. A format with no parse could have refused all typed
text, but a host's box would then never work for a format that only changes the
decimals.

[History](decision-history.md#d145-a-parameters-own-text)

### D146. The MIDI-CI crate

**Question and C++ Seam.** What does `hapto-ci` hold, and what does it depend
on? (D24, D25) Not applicable.

**Rust.** A core-tier crate that doesn't depend on `hapto-host`, so an app or a
controller's firmware can use it as a plugin does.

- **Messages.** Every message of MIDI-CI v1.2 (M2-101), read and written, with
  the version rules of its section 5.3. Reading borrows from the SysEx and
  allocates nothing, and the message layer builds without `std`. A reserved
  Sub-ID#2 reads as unknown, which a responder answers with NAK 0x01.
- **The rules.** Writing refuses only what the wire can't carry. A separate
  check, `Message::check_rules`, reports the rules of MIDI-CI that a message's
  bytes don't enforce, such as the address and the destination that each
  message allows and the values that MIDI-CI fixes for some fields. So a
  responder and a conformance check share one statement of the rules, and a
  test can still send a message that breaks one on purpose.
- **The responder.** It replies for one device through a `Device` trait,
  which `hapto-host` implements for every plugin. The device keeps its
  profiles' state, and the responder reads them again after each change that
  it passes on and at each tick, and reports what changed. It covers
  management, Profile Configuration, Property Exchange and Process Inquiry, on
  the main thread. After an Invalidate MUID for its own MUID, or a collision
  that it resolves with one, it takes a new MUID and sends a Discovery from
  it. A device calls `Responder::announce` when it starts, to send a
  Discovery from its MUID (D24). A reply larger than the
  initiator's largest SysEx goes out as a NAK, because MIDI-CI splits only
  Property Exchange's replies. A Property Exchange request that gets no reply
  within the specification's 3 seconds ends.
- **The initiator.** It sends discoveries, profile inquiries, Set Profile On
  and Off, details inquiries and Property Exchange requests, keeps the devices
  that reply to its Discovery, and invalidates a MUID that two of them share.
  The dev host (D148) and tests use it.
- **Allocation.** The responder, the initiator and the suite keep lists, so
  they sit behind an `alloc` feature, on by default. The message layer builds
  without it, for a device's firmware without an allocator.
- **Profiles.** A module for each published profile gives its ID, its details
  replies and its profile data as types that read and write, tested against
  the specification's own tables. The modules cover the Piano (M2-126),
  Orchestral Articulation (M2-123), Default Control Change Mapping (M2-113),
  Default Drum Note Map (M2-125), MPE (M2-120), Drawbar Organ (M2-121), Rotary
  Speaker (M2-122) and both General MIDI 2 profiles (M2-118, M2-119). What a
  profile's MIDI messages mean to a receiver stays in the plugin, and a plugin
  can offer any profile ID, typed or not.
  - Each module's `ID` is the profile at the level that meets its minimum
    requirements, and the levels that the common rules define are constants
    in `level`.
  - Reading borrows the bytes and allocates nothing, so the modules need no
    `alloc` feature. It reads a format's bytes and ignores any after them, as
    reading a message does, and keeps the bits and values that a profile
    reserves, so writing what it read gives the same bytes. It refuses a
    reserved value only where the value determines the layout of what
    follows, which the piano's command and its number of points do.
  - The reply to target 0x00, which every profile shares, is `Channels`, and
    the responder and the conformance suite use it.
  - MIDI-CI keeps details targets 0x00 to 0x3F for registered data, whose
    format is the same for every profile, but four profiles put their own
    details at target 0x01, and their modules follow them.
  - The orchestral details carry each classification's row of variations as
    the wire has it, which `hapto_midi::Articulations::subclasses` returns,
    so the table keeps one type, in `hapto-midi`, and `hapto-ci` depends on
    no crate above it.
  - The drum map's details reply is written with the 10 bytes that its table
    of bytes defines, and read from 10 bytes or more, because the
    specification also gives it as 11 and 20 bytes.
  - The tables that a specification gives beside its wire formats are data in
    its module: the drum map's names, pans and sets of sounds that mute each
    other, and the values that Reset All Controllers sets under the Default
    Control Change Mapping. The engine's use of them comes later.
- **Property Exchange.** It sits behind a `pe` feature and runs on the main
  thread only. JSON goes through `serde_json`, which Hapto already uses, and
  zlib through `miniz_oxide`, with a cap on the size it inflates. ResourceList,
  DeviceInfo and ChannelList come from what Hapto knows, and ProgramList and
  the controller lists (M2-107, M2-117) from what the plugin declares. The
  feature needs an allocator but not `std`, and the message layer's chunks,
  Mcoded7 and status codes need neither. The responder and the initiator read
  the time through `set_time`. D157 holds the rest.
- **Conformance.** A suite checks any MIDI-CI device from the initiator's side
  through a port, for what the crate supports. It fails a device that breaks a
  rule that MIDI-CI states with "shall", and warns on one that it states with
  "should". It ignores its own echo and other devices on the port, and leaves
  the device's profiles as it found them. After its Invalidate MUID it looks
  for the device's Discovery from the new MUID, and warns when none comes.
  It doesn't check the Discovery that a device sends when it starts, because
  the suite runs after the device has started. The dev host runs it against
  the plugin,
  `cargo hapto` against a device on a MIDI port, and a plugin's tests against
  its `Device` in the same process.

Built so far: the messages, the rules, the profile modules, and the responder,
the initiator and the conformance suite for management, Profile Configuration,
Property Exchange (D157) and Process Inquiry. For Process Inquiry the responder
replies to the capabilities itself, and hands every report that it accepts, one
of no data too, to `Device::report` as a `ReportRequest`, which writes the
report's beginning, its end and the NAK that ends one cut short, and says what
the report covers. The device sends each report in the stream that carries its
own MIDI, in the order asked, so the report stays in order, as D156 does for a
plugin. `Loopback` sends a report of no data itself for a device in the same
process, because a port carries SysEx alone. The suite checks the capabilities
reply and its reserved features, and the framing of a report of no data that
asks for every kind but one of each bitmap, so a reply that announces a kind not
asked for, or sets its reserved byte, fails. The initiator sends Process
Inquiry's messages as it sends any other.

Open: the conformance suite has run against this crate's responder and
against JUCE 8.0.12's `juce_midi_ci` in the same process, but not yet over a
MIDI port.

Open: the initiator returns a device's Discovery and sends no Reply to
Discovery, though MIDI-CI's section 5.6 says that a device that receives a
Discovery "shall become a Responder and send this Reply to Discovery
message", and that the reply "is mandatory for all MIDI-CI Devices". Plugins
send a Discovery when they start and after an Invalidate MUID (D24), and the
dev host's tab (D148) and `cargo hapto` stay silent when they get one.

Open: a device with several function blocks needs a responder for each,
because MIDI-CI gives each its own MUID, and nothing joins them yet.

Open: whether a profile's receiver logic, such as a piano's, moves into a crate
of Hapto's own once a second plugin needs it.

To confirm, each chosen by one owner:

- the responder, the initiator and the conformance suite in the one core crate
- one responder for each function block, behind a `Device` trait whose offers
  it reads again after each change and at each tick
- each published profile's wire formats as types in the crate, with the
  receiver's logic left in the plugin
- `serde_json` and `miniz_oxide` behind a `pe` feature
- the `alloc` feature, on by default
- a Set Profile On for a profile that is already on answered with its report
  again, and a single-channel profile's reports with a count of 1
- a profile that stays on with another number of channels reported with a
  Profile Enabled Report that carries the new number
- `Config::max_reply`, a limit of the device's own on a reply, past which the
  reply goes out as a NAK
- the Enabled and Disabled Reports always sent, and the Added and Removed
  Reports only after a Profile Inquiry
- no NAK to a message for every device but a Discovery that can't be read,
  and a NAK in place of a reply larger than the initiator's largest SysEx
- a peer that sent no Discovery taken to read 512 bytes, and any peer 128 at
  least
- the time through `set_time`, a duration since any fixed start, which
  Property Exchange brought, in place of a clock of the responder's own
  (chosen in the implementation)
- `pe` on `alloc` without `std`, with `serde_json` and `miniz_oxide` 0.9,
  under MIT, Zlib or Apache-2.0, which `deny.toml` allows, named in
  `hapto-ci`'s own manifest without their default features, and chunks,
  Mcoded7 and the status codes in the message layer, without either (chosen
  in the implementation)
- a Discovery from the responder's own MUID read as a collision, unless it
  is the echo of the responder's own Discovery (D24), and the Invalidate MUID
  that resolves one sent from the new MUID
- 512 bytes asked of a responder that announces Profile Configuration
- details target `0x00` counting 16 channels for each group
- the initiator reading a second reply on one group to one Discovery as a
  collision
- the suite failing on a rule stated with "shall" and warning on one stated
  with "should", and putting each profile back as it found it
- the suite failing a reply that lists a profile both enabled and disabled
- the profile modules under `hapto_ci::profiles`, named `piano`,
  `orchestral`, `cc_map`, `drum_map`, `mpe`, `drawbar_organ`,
  `rotary_speaker`, `gm2` and `gm2_channel`, in place of nine modules at the
  crate's root
- the levels as `u8` constants in `hapto_ci::level`, in place of a `Level`
  type that would change `ProfileId::standard`
- each module's `ID` at level 0x01, the minimum, with other levels named
  where a profile defines them, such as the Drawbar Organ's `LEVEL_EXTENDED`
- a Set Profile On at level 0x7F read as one for level 0x01 by the Piano and
  Orchestral Articulation profiles, which reserve 0x7F
- `profiles::DataError`, a public error type of its own, in place of
  `ReadError`, whose variants carry a message's header
- reading that keeps reserved bits and values and ignores bytes after a
  format, and refuses a reserved value only where it determines the layout
  of what follows, in place of reading that refuses every reserved value
- a Get's reserved number of points kept as `piano::Prefer`, in place of a
  refusal, chosen in the audit
- an enumerated byte as a newtype with constants that keeps a reserved value,
  as `mpe::Support`, `mpe::Response` and `piano::Prefer` are, in place of an
  enum that refuses one
- `read` on each type, and `to_bytes` returning an array, with a `Result`
  only where a field can hold a value that the wire can't carry, and the
  curve's `write`, `write_to` and `wire_len`, as a message has them
- `piano::Points` borrowing the wire's bytes or a slice, and comparing and
  hashing by velocity
- `piano::Count`, non-exhaustive, and `piano::Command` as enums
- `drum_map::Sounds::with` panicking outside notes 27 to 88, beside
  `checked_with`, as `Articulations::with` does
- the names that the audit chose: `mpe::Support::DEFAULT_MESSAGE`,
  `drawbar_organ::LEVEL_EXTENDED`, `piano::Count::received`, and the curve's
  `lowest_note` and `highest_note`
- details target 0x01 for the orchestral, drum map, MPE and Drawbar Organ
  details, as those profiles give it, though MIDI-CI keeps 0x00 to 0x3F for
  registered data
- the orchestral details as rows of the wire, filled from
  `Articulations::subclasses`, in place of `Articulations` moved into
  `hapto-ci`
- the drum map's details written as 10 bytes and read from 10 or more, in
  place of 11 bytes with a pad, or 20
- a velocity curve's point as seven, seven and two bits, lowest first, as
  Figure 12 of the Piano Profile draws it, though its labels number the bits
  otherwise
- `drum_map::EXCLUSIVE`, `NAMES` and `PANS`, and `cc_map::RESET`, chosen in
  the audit, as tables in their modules
- a NAK in place of a details reply to target 0x00 whose count is past 14
  bits
- `Config::report`, the kinds that a device reports, which also decides
  whether Discovery announces Process Inquiry, and `Config::channels`, one
  set of channels in use for every group the responder replies on, every
  channel by default
- every report that the responder accepts, one of no data too, handed to
  `Device::report` for the device to send in the order asked, which NAK 0x40
  refuses when the device can't take it. The responder could answer a report
  of no data itself, but it then overtakes an earlier report of data that the
  device still has to send, and an initiator that matches the two by order
  reads the wrong one.
- `Device::report` returning false by default, so a device that sets
  `Config::report` without it gets NAK 0x40. A default that sends NAK 0x20
  would tell the initiator not to ask again.
- `ReportRequest` non-exhaustive, with `new` for a device's test, and its
  Message Data Control as `control`, with `is_full` and `is_empty`
- `Loopback` sending the beginning and end of a report of no data itself, for
  a device in the same process, because a `Port` carries SysEx alone. The
  suite could skip the framing check for a device in the same process
  instead.
- the capabilities reply from the function block even to an inquiry at
  another address, as a Discovery's reply is
- NAK 0x00 for a reserved Message Data Control, NAK 0x03 for a report at a
  channel that the device doesn't use, and system kinds left out of a reply
  away from the function block, in place of a NAK
- the suite's Process Inquiry checks skipped for a device that doesn't
  announce it, and its framing check skipped for one whose capabilities reply
  doesn't set the report's bit
- the report's framing checked with a report of no data alone, which asks for
  every kind but one of each bitmap, so a reply that announces a kind not
  asked for fails, and the capabilities reply's reserved features and the
  report's reply's reserved byte checked as MIDI-CI fixes them
- a constant of `ReportKinds` for each kind, with const `union` and
  `intersection`, so a plugin declares its kinds in a constant, and
  `report::FEATURE` for the capabilities reply's bit
- the suite's check of the device's Discovery after its Invalidate MUID,
  which warns when none comes, and finds it among the replies to the
  Invalidate MUID and to the suite's own Discovery after it, which a port
  waits at least 3 seconds for. The alternative was a wait of its own, which
  `Port` has no call for (chosen in the implementation).
- the initiator returning a device's Discovery and listing nothing from it,
  so a caller sends a Discovery of its own to list the device under its new
  MUID (chosen in the implementation)
- a Discovery from the new MUID after the Invalidate MUID that resolves a
  collision (D24, chosen in the implementation)
- no check of the Discovery that a device sends when it starts. Over a port,
  the device started before the suite ran, so a check there would warn on
  every device. In the same process, `Loopback` takes a responder that its
  caller built, so a check there would test the caller's call of
  `Responder::announce`, not the device. The engine's and the exporters' own
  tests check it for a plugin (chosen in the implementation).

**Alternatives.** `midi2`'s `ci` module holds a Discovery query only (D24), and
a C++ library would bring a C++ build into every plugin. A JSON parser and
zlib written in the crate would add no dependency but more code to fuzz. The
crate could hold each profile's receiver logic, but only one plugin has any.

[History](decision-history.md#d146-the-midi-ci-crate)

### D147. The profiles a plugin offers

**Question and C++ Seam.** How does a plugin offer MIDI-CI profiles, answer
their details and hear them turn on and off? (D24, D132, D146) Not applicable.

**Rust.** Through methods of `Plugin` that the engine reads, as it reads the
articulations (D132), so an instrument whose patches change its profiles never
reports a change itself.

- **The offer.** `Plugin::profiles` lists the profiles that the plugin offers
  now, each at a channel, a group or the function block, and whether each
  starts on. The engine reads it at creation and at each tick. It tells every
  MIDI-CI peer what changed with the Added, Removed, Enabled and Disabled
  reports, and the host with its format's own signal, which in VST3 is the
  items that the profile lists and a restart when they move (D154).
- **On and off.** `Plugin::set_profile` takes a Set Profile On or Off on the
  main thread and returns nothing. The engine reads the plugin's profiles
  afterwards and reports what they list, so a plugin refuses a change by
  leaving its offer as it was, and grants fewer channels than a multi-channel
  profile such as MPE asks for by listing the channels that it grants. A
  profile that the plugin keeps on with another number of channels is
  reported on again, with the new number.
- **The processor.** The engine calls `Processor::profile` on the audio
  thread for each change, with the offer as it now stands. Where the engine
  replies in-band, a Set Profile On or Off that an initiator sends reaches
  it at the request's frame, in the block that carries it, between the
  pieces before and after. The Piano Profile resets its values at the
  moment that Set Profile On arrives, and a sequencer sends a file's
  settings straight after its own Set Profile On, so a tick later is too
  late. A Set Profile On for a profile that is on comes too, and one at a
  channel brings the channels that it asks for, from 1 to the offer's
  most. The block numbers each request that it passes and hands it to the
  main thread, and the tick, after `set_profile`, sends the offer at that
  place as it stands. So the processor ends with the plugin's offers,
  whatever the plugin, the responder or the host did with the request. A
  block passes on only what differs from what the processor was told, and
  drops what a tick sent before it read a request that the processor took
  since. So a change comes once, and one that the plugin refuses is undone
  before `process` in the first block after the tick, as a change of its
  own. A profile that the plugin turns off to make room for another turns
  off then too, after the other turned on. A change that the plugin makes
  itself, the change that a request past a block's 16 makes, and a profile
  that leaves the list, as off, come before `process` in the first block
  after the tick that read them. The calls allocate nothing, and a
  processor that reads raw packets can't miss them. A change, a removal or
  a request's offer that doesn't fit its queue is sent again at the next
  tick. A Set Profile On or Off to the broadcast MUID reaches neither the
  responder nor the processor, because MIDI-CI allows the broadcast MUID
  only for the messages that it names. A MIDI Clip File's Set Profile On,
  from and to the broadcast MUID, tags the file for a sequencer, which
  sends its own to the receiver (M2-116).
- **Details.** The engine answers target 0x00 from the offer, and
  `Plugin::profile_details` answers every other target. For a profile whose
  reply may also be a notification, such as the drum map's (M2-125), the
  engine reads the details again at each tick and sends the reply when its
  bytes change.
- **Profile data.** `Plugin::profile_data` takes Profile Specific Data, with
  its profile and address checked, and may answer it.
- **The report.** `Processor::report` writes the messages that would set
  another device to the processor's state, for a MIDI Message Report, and
  the engine sends the report's beginning and end around them (D156).
- **Property Exchange.** The engine serves ResourceList, DeviceInfo from the
  plugin's `PluginInfo` and ChannelList from its profiles, with no method of
  the plugin's own (D157). A profile that turns on or off changes ChannelList,
  which its subscribers then hear of. ProgramList comes from
  `Plugin::programs`, which lists the factory presets that Program Change
  loads unless the plugin lists its own, and the controller lists come from
  `Plugin::CONTROLLERS` and `Plugin::controllers`. A plugin's own `X-`
  resources come later, through methods that the plugin implements.

Built so far: the offer, on and off, the details of target 0x00 and those
that `Plugin::profile_details` writes, profile data, the seven resources of
Property Exchange, ProgramList and the controller lists among them, all
through the C interface,
`Processor::profile` in every
format, `Processor::report` (D156), and VST3's own signal to its host (D154).
Not built yet:

- the details that a profile sends as notifications, such as the drum map's
  reply when a program change changes its sounds, which come with the
  engine's rules for the profiles, in a later change
- the signal of another format that has one, such as a CLAP host's extension
  for profiles, which has no exporter yet

Open: whether the engine watches General MIDI's System On and Off for a plugin
that offers the General MIDI 2 function block profile, which M2-118 asks to
report.

To confirm:

- the offer read at each tick, as the articulations are
- `set_profile` on the main thread, returning nothing, with the profiles that
  the plugin lists next showing what it did
- `Processor::profile` at the frame of an initiator's Set Profile On or Off
  where the engine replies in-band, and before `process` in the block after
  the tick for every other change (chosen in the implementation)
- a Set Profile On for a profile that is on passed to the processor, and a
  Set Profile Off for one that is off not (chosen in the implementation)
- a request that the plugin refuses undone at the next tick as a change of
  its own, so the processor acts on it for up to a tick, and a profile that
  the plugin turns off for another turned off a tick after the other turned
  on (chosen in the implementation)
- a Set Profile On's channels passed at its frame as asked, from 1 to the
  offer's most, and at the tick as the plugin grants them (chosen in the
  implementation)
- `Processor::profile` passed the new state alone, so a processor that resets
  the channels a profile left keeps the old state itself
- the Reply to Discovery always announcing Profile Configuration, because a
  plugin may list profiles later
- the details of a profile whose reply is also a notification read again at
  each tick
- `Processor::report` for a MIDI Message Report, whose shape D156 lists to
  confirm
- the three resources of Property Exchange served with no code of the
  plugin's own, and its later resources through methods of `Plugin` (chosen
  in the implementation)

**Alternatives.** A fixed list in `PluginInfo` can't follow an instrument whose
patches change its profiles. A message of Hapto's in `block.midi` would be
missed by a processor that reads raw packets, and a change that the plugin
forwards itself would leave each plugin to time it its own way.

[History](decision-history.md#d147-the-profiles-a-plugin-offers)

### D148. The dev host as a MIDI-CI initiator

**Question and C++ Seam.** How does a plugin's author test MIDI-CI without a
device or a DAW? (D24, D135, D146) Not applicable.

**Rust.** Through the dev host's MIDI-CI tab, an initiator built on
`hapto-ci`.

- **The C interface.** The initiator sends real SysEx into the plugin that
  the dev host plays, as a device would. Each message goes through a queue
  from the main thread into the plugin's next block, at frame 0, and waits
  while a device's SysEx on the first group is under way or the block has no
  room for it. The plugin's SysEx out on that group comes back through a
  ring of the tab's own, which the main thread joins into messages. One
  exchange runs at a time, and it counts only the replies to the MUID that
  sent it. It ends once a block has taken the message, the plugin's tick has
  run after that block, and two more blocks have played, so its end depends
  on blocks, not on a timeout. An exchange waits as long as blocks take. If
  no block plays for about two seconds, the tab notes in its log that it
  waits for one.
- **One request at a time.** The tab ignores a request while one is under
  way or waiting, so a second Discover can't make the plugin look like two
  devices with one MUID. A full Profile Inquiry drops the profiles at a place
  that no longer replies, and reads each profile's channels at target 0x00,
  so Turn on asks a multi-channel profile for the most that it can use.
- **VST3.** The dev host plays the DAW. It reads what the plugin declares
  through `IInfo`, note expressions and `IMidiMapping2`, shows what a host
  would see, and answers the computer's MIDI devices from that. A switch turns
  on the plugin's in-band answering, for experiments only (D24).
- **What the tab shows.** The plugin's identity, MUID, categories and largest
  SysEx, its profiles at each address with buttons to turn them on and off,
  each details reply decoded by `hapto-ci`'s profile types, its Property
  Exchange resources, and each transaction, decoded, in a log.
- **The report.** Report, on for a plugin that announces Process Inquiry,
  asks for a full MIDI Message Report of every kind at the function block
  (D156). The log shows each message of the report between its beginning and
  its end, decoded, and how many it held. For a plugin that replies in-band,
  the report's channel messages go to the tab with the plugin's MIDI-CI, and
  none of them to the devices, from the report's beginning to its end or the
  end of its block, because the engine sends a report whole in one block. A
  beginning that the processor's own SysEx sends then keeps no later block's
  MIDI off the devices.
- **Conformance.** A button runs `hapto-ci`'s suite against the live plugin
  from a thread of its own, which waits for each exchange while the main
  thread ticks. Each exchange carries a number, so a reply never reaches the
  wrong one. The suite stops when no block plays for about two seconds. It
  ends by giving the plugin a new MUID, which the tab reads from the suite's
  message, and the tab then finds the plugin again.
- **Routing.** A device's MIDI-CI reaches the plugin, and the replies go back
  to that device's paired output, so an outside initiator can check the plugin
  through a loopback port.

Built so far: the tab in the C interface. It shows the plugin's identity and the
MUID, identity and largest SysEx that Discover finds, and lists the plugin's
profiles at each address, with buttons to turn each on and off and to read its
details at target 0x00. It runs the conformance suite, asks for a MIDI Message
Report, and logs its messages and the plugin's replies, decoded. The dev host's
C interface gives the plugin's MIDI out room for the replies. It lists the
plugin's Property Exchange resources, gets each one and shows its data, and
starts and ends a subscription, which gets the resource again at each notify and
which a second Discover of the same MUID keeps, with the `resId`s that it
needs. The tab sends a resource's Get and subscription with the `resId` of the
latest link to that resource in data that it got, so a Get of ProgramList works
once the tab has got ChannelList. An exchange whose
reply comes in chunks lasts until its last chunk, waiting for each next chunk
for four ticks in which blocks played, because the plugin sends one chunk a
tick. In VST3 the tab shows that the host handles MIDI-CI. Not built yet:

- playing the DAW in VST3 from the plugin's declarations through VST3's
  interfaces (D154), and the switch for in-band answering
- each details reply decoded by the types of `hapto-ci`'s profile modules
  (D146)
- a Set of a resource, and a request's encoding
- pagination, which the tab doesn't need, because a Get without `offset` and
  `limit` gets the whole list
- a reply to a device on its paired output, as the app sends one. Until
  then the dev host sends none of the plugin's MIDI-CI to the devices, so
  D24's condition holds, and an outside initiator gets no reply.

To confirm, each chosen by one owner:

- the dev host's tab as the initiator, with the conformance suite run from it
- the dev host playing the DAW in VST3, from the plugin's declarations
- in-band answering in VST3 as the dev host's switch, not a plugin's option
- the tab sending its messages to the plugin that the dev host plays, through
  a queue into its blocks, not to a second instance
- the suite run against that plugin from a thread of its own
- the VST3 tab showing what it can't do yet, until the declarations are read
- none of the plugin's MIDI-CI going to the devices until the dev host sends
  each reply to the output paired with its input, as the app does
- Report asking for a full report of every kind at the function block, with
  the report's channel messages kept off the devices until its end or the end
  of its block

To confirm, chosen in the implementation:

- the tab's Property Exchange: a Get of each resource, a subscription that gets
  the resource again at each notify and that a second Discover of the same
  MUID keeps, and an exchange that lasts for its chunks, counted in ticks
- a plugin's Discovery logged and left alone, both the one that it sends
  when it starts and the one after an Invalidate MUID. The tab finds the
  plugin at the next Discover, under its new MUID after an Invalidate MUID,
  as it does after the suite. The alternative was a Discover of the tab's own
  whenever the plugin announces itself.
- the `resId` of a resource taken from the first link to it in the latest
  data that linked to it, and kept with the subscriptions across a second
  Discover of the same MUID (D157, the second changed by the audit, which
  found that a kept subscription's notify then got status 400). The
  alternative was a field on the page for the `resId`. CtrlMapList's comes
  from the first `ctrlMapId` in the latest controller list, so the tab
  browses one map at a time.

**Alternatives.** An author could test with an outside initiator alone, such
as JUCE's CapabilityInquiryDemo, which needs a loopback port and shows nothing
of the VST3 path. The VST3 switch could be the plugin's own option, but a
plugin's author can't know whether a host speaks for the plugin (D24). The
tab could drive a second instance of its own, but that instance wouldn't
share the state of the plugin that the author plays. The suite could run
against a fresh instance without waiting for blocks, but it would then not
check the plugin that plays. The replies could go to every device output, so
an outside initiator on one loopback port could check the plugin now, but
the tab's own traffic would reach the devices too, against D24's condition
that a reply goes to the port that asked.

[History](decision-history.md#d148-the-dev-host-as-a-midi-ci-initiator)

### D150. The registered controllers a plugin ties to its parameters

**Question and C++ Seam.** Which MIDI 2.0 registered controllers does a host
send to a plugin's parameters, and how? (D22, D130, D133) Not checked against
C++.

**Rust.** Those that the plugin declares, each tied to one of its parameters.

- **The declaration.** `PluginInfo::registered_controllers` lists them, each a
  `RegisteredController` made by `new(bank, index, key)`, and `manifest_info!`
  leaves the list empty unless it is given. The key names the parameter,
  because a parameter's id exists only once its set is declared, and its VST3
  id is the key's hash (D31). The declaration holds the numbers alone. Named
  constants for a profile's controllers would belong in
  `hapto_midi::controller` with the profile, as `Controller` constants, and
  none is added yet. Property Exchange's controller lists name each tied
  controller from the same declaration, with a title, a default and steps
  from its parameter (D157), and the MIDI Message Report is expected to read
  it too, with the current value.
- **What fails.** These each fail the plugin's build, in its info or in each
  exporter's macro, the standalone exporter included:
  - a bank or an index past 127
  - bank 127, index 127, which is MIDI 1.0's null function and selects no
    controller
  - the MPE Profile's bipolar pressure and third dimension (bank 0x20,
    indexes 0x20 and 0x21), which carry each note's expression on its own
    member channel, so one parameter on every channel would keep only the
    latest channel's value
  - an empty key
  - a declaration in a plugin that takes no MIDI input
  - the same controller twice
  - two controllers tied to one parameter

  A plugin declares its parameters as an instance is built, so a key that
  names no parameter can only be found then. The engine then refuses to build
  the instance in every format, as it does for a refused declaration, and
  writes a line that names each such controller, its bank and index in hex,
  and its key. A parameter made at run time is in no set, so its key is
  refused the same way. VST3 can automate every declared parameter, so no
  other kind is refused.
- **VST3.** `IMidiMapping2`'s list of MIDI 2.0 controllers holds each declared
  controller on every channel of each of the plugin's event buses, marked
  registered and mapped to its parameter's id, and then the pool's bound
  proxies (D22). A controller that a profile claims lists only where the
  profile is on, once the plugin offers it, so the declared part changes
  only when the plugin's profiles move one, and the component then restarts
  with `kMidiCCAssignmentChanged` (D154). Cubase reads the list (D22), but
  no host has been checked to send a registered controller to a listed
  parameter or to record one. A host that
  does is expected to send the controller's 32-bit value over its full scale
  as the parameter's 0 to 1, which the parameter takes as automation. So 0 is
  the range's start, full scale its end, and MIDI 2.0's centre
  (`0x8000_0000`) just past the normalized middle, which is the centre of a
  linear range and the skew centre of a skewed one. The value keeps the
  precision of the parameter's `f32`, past MIDI 1.0's 14 bits.
- **Values that aren't positions.** The value moves the parameter along its
  range, so a controller suits a parameter only when its value is a position
  in a range, as the fine tuning's (0/1) is. MIDI 2.0's coarse tuning (0/2),
  pitch bend range (0/0), tuning program and bank (0/3 and 0/4) and MPE
  configuration (0/6) hold a number in some of their bits, and the Piano
  Profile's piano size, piano type and scale tuning hold a number or an entry
  of a list. A parameter reads one of these correctly only if its range
  matches the encoding, so the docs tell a plugin to leave such a controller
  out and read it from its MIDI as `Message::Registered`.
- **The grid.** The grid still carries MIDI 1.0's parameter-number
  controllers. A declared controller that a host sends as an RPN through it
  reaches the plugin's MIDI as `Message::Registered` at 14 bits, and the
  engine's route below moves the parameter from it and takes it out of the
  block. A host may instead turn a
  MIDI 1.0 device's RPN
  into the registered controller and send it to the parameter, as the
  SDK's description of `IMidiLearn2` and the UMP specification's translation
  of an RPN allow. If a host sends each change one way, the change reaches
  the plugin once, as the parameter or as the message.
- **Learn.** Learn binds no registered controller (D22), so it can't take a
  declared one, and no pool proxy carries one. Learn can still map another
  controller to the same parameter, as it can to any parameter that the host
  automates. Its write lands after the route's in the same block.
- **The test host.** The audio side of `vst3::TestHost` sends a MIDI 2.0
  registered controller that the plugin declares to its parameter, as a host
  that reads the list is expected to. It takes the declared controllers from
  the plugin's info, so making an audio side calls nothing of the plugin's,
  and it frees no slot of the pool. It doesn't read the profiles, so it sends
  a declared controller on every channel, even one where a profile keeps it
  off the list (D154). It sends a registered controller that came as MIDI
  1.0 through the grid as an RPN, as one possible host does, and a MIDI 2.0
  assignable controller through the grid as an NRPN.
- **The other formats.** Every exporter checks the declaration, and the
  engine refuses an untied key in every format.
- **The engine's route.** Wherever a declared controller reaches the
  plugin's MIDI from the host, as MIDI 2.0's registered controller or as
  MIDI 1.0's RPN, which the block upgrades to 32 bits, the engine moves its
  parameter in the block that it arrives in (`engine/tied.rs`). That is the
  C interface, Audio Units, the standalone app, and VST3 for an RPN through
  the grid.
  - **Where.** The route runs after MIDI-CI's take, which reads each
    packet's port by its place, and before learn, the plugin's own MIDI from
    its `MidiSender`s and the processor. So learn and the processor read the
    new value, and the plugin's own MIDI moves nothing. A relative registered
    controller moves nothing either and stays in the block.
  - **The message.** It leaves the block once it moves the parameter, as a
    VST3 host's mapping takes it, so the processor reads the controller only
    through the parameter, and `Poly`, which reads the tuning, the pitch bend
    ranges and MPE's configuration itself, doesn't apply a tied one too.
  - **The host.** The engine writes the parameter as the plugin's own sync
    that asks for no re-read (`AudioParams::sync_untold`), so the host
    records no automation, because it recorded the message. The tick then
    asks the host to re-read every value at once for a first move, at most
    every 10 ticks while tied controllers move, and once more at the first
    tick after they stop (`Tied::rescan_due`), so a sweep costs a host about
    six re-reads a second. The JUCE adapter tells its host each moved value,
    because JUCE has no re-read, and ignores the host's write of the value
    that it was last told while the plugin's value has moved since, because
    JUCE's VST3 wrapper writes its copy back.
  - **A Program Change.** A tied controller that follows a Program Change in
    the host's MIDI keeps its value when the preset that the Program Change
    loads arrives at the next tick: the tick that takes the Program Change
    writes the controller's last value again once the preset has loaded
    (`Tied::after_program`), and one that came before the Program Change
    gives way to the preset.
  - **Values.** A bool, a choice, or a linear range whose steps run evenly
    to its end, at most 4,096, takes M2-115's bins (section 5.2): of `n`
    steps, step `k` is every value from `k * 2^32 / n` up to the next. Any
    other parameter takes the 32 bits as its 0 to 1, as
    `hapto_ump::scale::unit_of_32` gives them, which a VST3 host is expected
    to send. The upgrade scales an RPN of index 0 to 31 up by zero
    extension, and any other by Min-Center-Max, as M2-115 sections 3.1 and
    4.1 say.
  - **Channels.** A controller that a profile claims moves its parameter
    only where an offer of that profile is on, as VST3 lists it (D154),
    including each channel that an offer of more than one channel spans: the
    main thread writes each controller's channels at each tick, as atomics
    that the audio thread reads, and a plugin without MIDI-CI has every
    channel.
  - It allocates nothing on either thread.

To confirm, each chosen by one owner:

- the declaration as a field of `PluginInfo`, beside `note_controllers`
- the parameter named by its key, and the controller by a bank and an index,
  with no constants for a profile yet
- each controller listed on every channel of every group, with no channel or
  group of its own, unless a profile that the plugin offers claims it (D154)
- the declared controllers listed before the pool's proxies
- two controllers tied to one parameter refused, as well as one controller
  declared twice
- the null function and MPE's bipolar pressure and third dimension refused
- a controller whose value is a number or an entry of a list left to the
  plugin's MIDI by the docs, rather than refused or converted
- a key that names no parameter found as an instance is built, which then
  fails in every format, with every such key named
- the host's value taken as the parameter's automation, so MIDI 2.0's centre
  rests just past the normalized middle
- an RPN through the grid reaching the plugin's MIDI, where the engine's
  route moves the parameter (changed when the route was added, from leaving
  the parameter where it was)
- the VST3 test host's audio side sending a declared registered controller
  to its parameter, from the plugin's info
- the standalone exporter checking the info while compiling, as the other
  exporters' macros do

To confirm, each chosen by one owner on 2026-12-17 for the engine's route:

- the engine moving a declared controller's parameter in every format, as a
  sync that the host re-reads and records no automation for, rather than an
  edit that a host in write mode records, or a write that the host isn't
  told of
- the message taken out of the block once it moves the parameter, as a VST3
  host's mapping takes it, so `Poly` or the plugin's own code doesn't apply
  it a second time (changed by the audit, from the message still reaching
  the processor, as learn's messages do unless its `Config::exclusive` is
  on)
- a stepped parameter taking M2-115's bins, as the controller lists' step
  counts and labels promise, rather than its own nearest step
- the route following VST3's channels, every channel but a profile's claimed
  controller only where the profile is on
- the host's re-reads at most every 10 ticks while tied controllers move,
  and once when they stop, with the JUCE adapter ignoring its host's echo of
  a value that it was told (added by the audit, which found a re-read of
  every value at every tick during a sweep, about 257,000 reads a second in
  a VST3 host that lists the controller proxies, and a JUCE host stepping a
  moving parameter back to the value that it was told)
- a tied controller after a Program Change written again once the preset
  loads, so the later message wins (added by the audit, which found the
  preset's value overwriting it at the next tick)

To confirm, each chosen in the route's implementation:

- the route running after MIDI-CI's take and before learn, so learn's
  mapping of another controller to the same parameter writes after it and
  wins in a block that holds both, whatever their order (changed by the
  audit, which found that this record said the later message won)
- bins for a linear range only when its steps run evenly to its end and
  number at most 4,096, so its steps land on the parameter's own values; any
  other range takes the 32 bits as its 0 to 1. A MIDI 1.0 sender that puts
  each step in the middle of its share of 14 bits reaches every step of up
  to 5,497 after Min-Center-Max, and 4,096 is the power of two below that
  (changed by the audit, from 8,192, half of MIDI 1.0's 14 bits, at which
  such a sender's RPN lands a step high for some counts)
- the channels kept as an atomic for each group of each controller, which
  the main thread writes at each tick from the offers that the responder's
  tick read, and VST3's lists following the same channels, each channel
  that a multi-channel offer spans (changed by the audit, from VST3 reading
  an offer's first channel alone)
- the write after a Program Change made at the tick that takes the Program
  Change's request, and only when a preset loaded, because the block that
  holds the Program Change may play between the tick's read of the request
  and its write
- an RPN of index 0 to 31 upgraded by zero extension, as M2-115 section 4.1
  requires, with `hapto_ump::scale::extend_14_to_32` for it and for the
  pitch bend range that `hapto-midi` sends (fixed in the audit, from
  Min-Center-Max, which put noise in the low 18 bits of values above the
  centre)

Open: whether Cubase 16 and MultitrackStudio send a registered controller to the
parameter that the list names, which conversion of its 32 bits to the 0 to 1
they use, and whether they record it, because no host has been checked. Open:
whether a host sends one change both ways, which would move the parameter twice,
through the mapping and through the grid's RPN. A check in Cubase would send a
MIDI 1.0 RPN and see whether it reaches both. Open: a data entry high byte that
arrives in one block, and its low byte in a later one, moves the parameter to
the high byte's value for a block. MIDI's translation allows a short wait for
the low byte, which the route doesn't take, so a stepped parameter of more than
64 steps can show the wrong step for a block. Open: the SDK's table of MIDI
messages says that a host can tune through note expressions in place of the
tuning controllers, so a host that does that and also sends a tuning controller
to its parameter would tune a note twice. Open: Hapto turns a choice's 0 to 1
into the nearest entry, rounding the value times one less than the number of
entries, where the SDK's conversion truncates the value times the number of
entries. So a controller that holds an entry of a list lands in another entry,
which this change leaves as it is, because the conversion is every discrete
parameter's in VST3. The engine's own route takes M2-115's bins instead, which
the SDK's truncation matches. Open: the route tells the host of a moved
parameter through a re-read of every value. A format with a per-parameter event
that the host doesn't record, such as CLAP's, would tell it of that parameter
alone, which needs such an event at the C interface first.

**Alternatives.**

- The declaration could be a const of `Plugin` with a default, as
  `Plugin::MIDI_CI` is (D25). That breaks no plugin's code, but it splits
  what a plugin takes between `PluginInfo` and the trait, which D130 chose
  against.
- It could name the parameter by its `ParamId`, which doesn't exist while
  compiling, or by its host id, which is a hash that a reader can't check.
- Each controller could carry a group and a channel, which a multi-timbral
  plugin with a parameter for each channel would need. A plugin's parameter
  is the same on every channel, so the list names every channel, and a scope
  can join later without breaking a declaration.
- The pool's proxies could come first in the list. The declared controllers
  never change, so listing them first keeps the part that a host reads again
  after a tick at the end.
- Two controllers could share a parameter, which a host would move from both.
  Refusing it now leaves room to allow it later without breaking a plugin.
- A controller whose value isn't a position could be refused, which would
  also refuse a parameter whose range matches its encoding, or converted,
  which would need a declaration of each encoding.
- The engine could leave a declared controller in the plugin's MIDI as
  MIDI in every format but VST3, as it did before the route. The plugin
  would then read it itself, and MIDI-CI's controller lists couldn't name it,
  because nothing would move the parameter that they describe.
- The message could still reach the processor, as it first did. `Poly` and
  a plugin that reads the controller would then apply it twice, once through
  the parameter, as a synth written from the docs' first example did.
- The host could re-read every value at every tick that follows a move, as
  a sync asks, which costs a VST3 host that lists the controller proxies a
  read of thousands of values 60 times a second.
- Learn could take the route's writes in message order, so the later
  message in a block wins, which would need learn's pass to call the route
  for each message that it doesn't map. A block is a few milliseconds, so
  the order lasts no longer than that.
- The engine could ask the preset load to keep a parameter that a tied
  controller moved since the Program Change, as it keeps a saved value that
  the plugin set. That would reach into each format's load, where the write
  after the load stays in the route.
- The VST3 exporter could drop a declared controller's RPN from the grid, so
  the message never reaches the plugin, but the controller from a host that
  sends only MIDI 1.0 would then be lost.
- The VST3 exporter could map each declared controller to a hidden proxy, as
  the pool does for learn, and turn its value into `Message::Registered` at
  full width, so the plugin reads it the same way in every format. But the
  host would show no parameter for it, and the controller wouldn't move a
  parameter that the host saves and automates.
- The test host could read the list from the plugin, as a host does, but the
  read frees the pool's slots that wait for it, so making an audio side
  would change which slot learn takes next.

[History](decision-history.md#d150-the-registered-controllers-a-plugin-ties-to-its-parameters)

### D154. What a plugin's profiles bring to VST3

**Question and C++ Seam.** What does a plugin's MIDI-CI profile bring to
VST3, which has no interface that lists a plugin's profiles? (D24, D130, D132,
D147, D150) Not applicable.

**Rust.** A VST3 host handles MIDI-CI for its plugins (D24), so the only sign
of a plugin's profiles that it can read is the items that the plugin lists
through VST3's own interfaces: the note expressions,
`NoteOnOrchestralArticulation::IInfo` and `IMidiMapping2`'s list of MIDI 2.0
controllers. The VST3 exporter builds those items from what the plugin already
declares, and lists each profile's items where the profile is on.

- **The items.** A profile claims the items that its specification defines
  and that VST3 carries, and the plugin's declarations say which of them it
  has:
  - The Note-On Orchestral Articulation Profile claims the articulations
    (D132), which `IInfo` returns, the note-on attribute type of each
    classification that the plugin plays (D131), playing position
    (registered per-note controller 12, D130), and the mute's type and
    amount (registered controllers 0x20/0x22 and 0x20/0x23, D150).
  - The Piano Profile claims the key, hammer and damper positions
    (registered per-note controllers 13 to 15) and the registered
    controllers of bank 0x41.
  - The Drawbar Organ Profile claims the registered controllers of bank
    0x40, and the Rotary Speaker Profile those of bank 0x60.

  An offer matches a profile at any level but at no other version. Bank 0x20
  holds MPE's controllers too, so the Orchestral Articulation Profile claims
  its two indexes alone. No other published profile uses banks 0x40, 0x41 or
  0x60, so each of those profiles claims its whole bank. The profile IDs are
  constants of the exporter's own, which can move to `hapto-ci` once it names
  the profiles.
- **Where they list.** Once the plugin offers a profile, on or off and at any
  address, the items that it claims list only where an offer of it that is
  on reaches, and once there, however many offers reach. An item that no
  offer claims lists on every channel, as before. The four profiles are
  single-channel profiles in their specifications, though the Rotary
  Speaker's doesn't say so, so a plugin offers each at a channel, which
  reaches that channel of its group's bus. An offer at a group or the
  function block is read leniently, as reaching every channel of the group's
  bus or of every bus that the plugin takes, and an offer on a group that the
  plugin doesn't take reaches no bus.
- **The attribute types.** Where the Orchestral Articulation Profile reaches,
  the component lists the note-on attribute type of each classification that
  the plugin plays there, as a note expression of the SDK's type from
  `kMidi2NoteOnOrchestralArticulationStart`, so a host has a sign that it
  should send it. It is one-shot and absolute, and titled with the profile's
  name for the classification. The profile names the six custom
  classifications together and numbers them 11 to 16, so their titles, such
  as "Custom 1 (classification 11)", are Hapto's own. Its value rests at 0
  and takes 65,535 steps from 0 to 1, so each step is one value of the
  attribute's 16 bits of data, and it has no text. The component reads the
  attribute from an integer note expression (D131), and from a note
  expression's value as the data of the nearest step.
- **No counterpart.** A profile that claims nothing lists nothing, and the
  docs of `Plugin::profiles` say that a VST3 host can't find it among the
  plugin's lists:
  - MPE, whose counterpart in VST3, the physical UI mapping
    (`INoteExpressionPhysicalUIMapping`), isn't built yet.
  - The Default Control Change Mapping, because the grid maps every MIDI 1.0
    controller on every channel already (D22).
  - The Default Drum Note Map, because the per-note controllers that it
    uses are MIDI 2.0's own, which list as the plugin declares them.
  - Both General MIDI 2 profiles, because their controllers are MIDI's own.
- **On and off.** VST3 gives a host no call to turn a plugin's profile on or
  off, so a profile's state is the plugin's own. The engine keeps the offers
  and the articulations that the host last read (D132). At each tick that
  has a host to tell, it compares them with the offers that the plugin
  listed at the tick, a change that didn't fit the processor's queue (D147)
  included, and with the articulations that it read. When either changed,
  the exporter finds each list in which an item moved, and the tick
  restarts the component once with their flags, beside the tick's other
  changes. A change that moves no item,
  such as one of a profile with no counterpart, one of a profile whose items
  the plugin doesn't declare, or one of articulations that a profile keeps
  off every channel, restarts nothing. A change made with no host linked is
  told at the first tick after one links.
- **The flags.** `kNoteExpressionChanged` asks a host to read the note
  expressions again, and `kMidiCCAssignmentChanged` the controllers, as learn
  sets it. A host has no defined signal to read `IInfo` again, and
  `kKeyswitchChanged` asks it to read `IKeyswitchController`, which the
  component doesn't implement, so a change of `IInfo` sends D132's two flags,
  `kNoteExpressionChanged` and `kKeyswitchChanged`, for want of one.
- **Threads.** While no offer that the host last read claims an item, every
  list is the one that the plugin's declarations make, on any thread and
  before `initialize`, as before, so a plugin without a MIDI-CI identity
  never reaches the engine for its lists. Once one does, the note
  expressions and the controller list come from the engine's main-thread
  state, as `IInfo` always has (D132). A call that the threading rule
  refuses then counts as a fault, and gets a count of 0, a refused note
  expression, and a list of controllers that writes nothing and returns
  `kResultFalse`, rather than a list without the plugin's registered
  controllers, and that frees no slot of the pool.
- **Count and index.** The lists change only at the tick that sends their
  restart, so a host's count and its index calls agree between ticks. A list
  of controllers read with a count from before the change writes nothing, as
  `IMidiMapping2`'s already did (D22), and a note expression's index past the
  new count is refused.
- **The audio thread.** It reads no profiles, so it takes and sends a
  declared per-note controller on every channel, because a host sends only
  the types that it finds listed. The VST3 test host's audio side takes the
  controllers from the plugin's info (D150), so it sends a declared
  registered controller to its parameter on every channel.

To confirm, each chosen by one owner:

- the four profiles' items derived from the plugin's own declarations and listed
  only on each profile's address
- a profile with no counterpart listing nothing, with the docs saying so
- a profile's state as the plugin's own, only a profile that is on listed, and a
  change restarting the component with the flags of what it moved
- MPE's physical UI mapping left for later
- the Rotary Speaker Profile's registered controllers among the items,
  where the plan had the profile among those with no counterpart
- the mute's type and amount among the Orchestral Articulation Profile's
  items, which the plan didn't name
- whole banks claimed for 0x40, 0x41 and 0x60, and two indexes in bank 0x20
- a match at any level of a profile but at version 1 alone
- the four profiles offered at a channel, with an offer at a group or the
  function block read leniently
- an offer, on or off and at any address, claiming its profile's items for
  every channel, so they list nowhere while it is off or reaches no bus
- the profile's address winning over a declaration that covers every channel
- one restart for each tick, with the flags of the lists that moved alone,
  none for a change that moves no item, and none for a change of
  articulations that no list shows
- the offers that the plugin listed, rather than those that the processor
  was sent, as the ones that the host reads
- the attribute types' info: one-shot and absolute, 65,535 steps from 0 to
  1 that rest at 0, no text, the profile's names for the classifications and
  Hapto's titles for the custom ones
- an attribute read from a note expression's value as the data of its
  nearest step, beside the integer note expression (D131)
- the lists as the declarations make them, on any thread, while no offer
  that the host read claims an item, and the whole list of controllers
  refused off the main thread once one does
- the audio thread and the test host's audio side taking every declared
  controller on every channel

Open:

- No VST3 host has been found that reads a plugin's lists as a sign of its
  profiles, or that replies to MIDI-CI for a plugin from them, so none of
  this has been checked by hand.
- MPE's counterpart, VST3's physical UI mapping, isn't built. MPE is a
  multi-channel profile, so the mapping would need the offer's count of
  channels.
- The SDK defines a note-off attribute type for orchestral articulations,
  `kMidi2NoteOffOrchestralArticulation`, and the Piano Profile defines a
  note-on attribute type for the key's velocity, 0x04, which VST3's range of
  note-on attribute types covers. Neither is listed, because no declaration
  says whether a plugin reads them.
- A drum map's names for its notes would fit VST3's pitch names
  (`IUnitInfo`), which the component doesn't offer, and a General MIDI 2
  sound set's would fit its program lists.

**Alternatives.**

- The interfaces could stay apart from the profiles, with a check that an
  offer agrees with the declarations, or with no check at all, so a plugin's
  lists wouldn't follow its profiles.
- A profile with no counterpart could produce a note while the plugin
  builds.
- Every offered profile could list its items whatever its state.
- A bank could be claimed index by index, as its specification defines them,
  so a reserved index would list as before.
- An offer that reaches no bus could claim nothing, so a mistaken address
  would leave the items on every channel. An offer of a single-channel
  profile at a group or the function block could be ignored instead of read
  leniently.
- The attribute types could stay continuous and be read from integer note
  expressions alone, but a host that sends a listed type as a note
  expression's value would then lose the articulation without a sign.
- The lists of a plugin with a MIDI-CI identity could always come from the
  engine's state, so even a plugin whose offers claim nothing would refuse a
  read off the main thread.

[History](decision-history.md#d154-what-a-plugins-profiles-bring-to-vst3)

### D155. Controllers that learn shares

**Question and C++ Seam.** Which controllers can a plugin keep working beside
the user's learned mappings, as a profile requires? (D142, D143, D147) A MIDI-CI
profile can require a receiver to respond to some controllers whatever the user
has learned. The Piano Profile requires the sustain pedal (64), and it names
six more controllers: the volume (7), the expression (11), the sostenuto and
soft pedals (66 and 67), the release time (72) and the brightness (74). The
common rules for profiles reset the destinations of the controllers that a
profile uses when it turns on. An exclusive learn removed a mapped controller
(D142), and a remap removed its own controller where its mapping listens
(D143), so the user's mappings took these controllers from the profile. Not
applicable to the C++ Seam.

**Rust.** Through `Plugin::shared_controllers`, which adds to a
`hapto_learn::SharedControllers` the control changes, by group and channel,
that learn shares with the processor instead of taking them. The shared
controllers always reach the processor on their channels, and a user's mapping
adds a second way in.

- **The list.** The engine reads it at creation and at each tick, after the
  plugin's idle and MIDI-CI's part of the tick, for a plugin whose parts have
  learn on. When it changed, `Learn::set_shared` publishes a new table with it
  at once, so it crosses to the audio thread in learn's triple buffer, as the
  mappings do, and the first block after the tick shares what the tick read.
  It's empty by default, and the engine never calls `shared_controllers` on a
  plugin without learn. With an empty list, learn's audio side takes the same
  early return as before, and where it goes on to remove or rewrite messages,
  each message gets one more check, which finds the list empty. A project
  doesn't save the list, because it follows the plugin's state.
- **A mapping.** A shared message moves its target and stays in the block,
  even while learn is exclusive.
- **Capture.** Learn captures a shared message as any other, so sharing a
  controller never stops the user from learning it, and the message stays in
  the block while learn captures it.
- **A remap's own controller.** A remap whose own controller is shared keeps it
  on the shared channels, so its own controller and the one that the user
  taught both play it, and the last one to move wins. D143's rule that the own
  controller is removed even at 0 doesn't hold there. A remap on its own
  controller, such as a pedal reversed on it, plays as before, with no copy,
  and it plays while learn captures the controller too, where D143 would remove
  it.
- **A controller that plays a remap.** A shared message that plays a remap on
  another controller reaches the plugin as itself, followed at the same frame
  by a copy as the remap's own controller. While learn captures it, the copy is
  left out, unless it's a footswitch's release (D142). The block's room is
  fixed, so when it's short, the earliest copies are dropped and counted, as
  any event that finds no room is. So a remap that gets a copy ends the block
  at its latest value, and a block with no room left drops every copy.
- **A shared controller taught to a remap.** It does both, as itself and as the
  remap:
  - The expression pedal (11) taught to the sustain pedal also moves the
    expression, so a piano is silent while that pedal is up.
  - A pedal that sends 64 reversed, taught to the soft pedal reversed, lifts
    the dampers while it's up, because the profile reads 64 as it comes.
  - Two pedals swapped on shared controllers each play both remaps.
- **Everything else.** Only the named channels change. Notes, NRPNs and the
  controllers of other channels are as before.
- **A test with no host.** `Driver::read_shared_controllers` reads a plugin's
  list as the engine does, after the plugin's idle.

Open:

- How a parameter's learn menu, and a remap's state on the page, warn the user.
  A plugin should warn when the user teaches one of its shared controllers,
  because the controller still reaches the processor as itself, as the cases
  above show. `Learn::played_by` returns no controller for a remap whose own
  controller another target took, though that controller still plays the remap
  on the shared channels.
- In an exclusive learn, a slider that the user teaches a reversed pedal's own
  shared controller takes the controller from the remap, which is then no
  longer reversed (D143). The profile then reads the pedal unreversed, so a
  sustain pedal reversed on 64 lifts the dampers while it's up.
- The engine adds the MIDI that the plugin sends to its own processor (D136) to
  the block's list after learn runs. So a copy can take the room that one of
  those messages needed, and that message is then dropped.

To confirm, each chosen by one owner:

- that a piano's mappings share the profile's controllers instead of taking
  them, that a plugin names the controllers, that the list is empty by
  default, and that a plugin that names none writes and pays nothing for it
- the copy of a shared controller that plays a remap on another controller, in
  place of a rewrite that takes the controller from the plugin, so that a
  shared controller taught to a remap does both, as the cases above show. One
  owner chose it on 2026-12-13 with those cases in view

To confirm, the choices made beyond the owner's:

- `Plugin::shared_controllers`, read at each tick as the profiles are, in place
  of a field of the offer or a handle that the plugin writes to
- control changes alone, each on one group and channel, with no "any" group or
  channel
- no copy for a remap on its own controller
- a shared message that learn captures stays in the block, and its copy is
  left out. A remap's own shared controller stays as the remap plays it, so a
  reversed pedal stays reversed. The alternatives were keeping it as it came,
  which flips a reversed pedal while a slider learns, and removing it, which
  takes it from the profile
- the earliest copies dropped when the block is short, so a remap that gets a
  copy ends the block at its latest value. The alternatives were dropping the
  last copies, which can leave a pedal down when its release's copy is
  dropped, and room kept free for the copies, which takes room from the
  host's MIDI
- `Driver::read_shared_controllers` for a test with no host
- a panic in `shared_controllers` at a tick, a fault that leaves the list as it
  was, and at creation, one that fails the instance's creation, as a panic in
  `new` does

**Alternatives.** A field of `Offer` would tie the list to MIDI-CI, which a
plugin without an identity has no part in. A handle that the plugin writes to
would hold a second copy of the plugin's state, which the plugin must update at
each change, where the engine already reads its profiles at each tick. A list in
`Config` is fixed when learn is made, so it couldn't follow a profile. For a
shared controller that plays a remap, a rewrite would take the controller from
the profile, and keeping it as itself alone would stop the user's pedal playing
the remap there.

[History](decision-history.md#d155-controllers-that-learn-shares)

### D156. The MIDI Message Report

**Question and C++ Seam.** How does a plugin reply to MIDI-CI's MIDI Message
Report with its state? (D24, D146, D147) Not applicable.

**Rust.** A DAW that opens a project, or that connects to a running
instrument, can ask it for its controllers and notes held instead of guessing
them. A plugin declares what it reports, its processor writes its state, and
the engine replies, orders the messages and sends the report whole.

- **The declaration.** `Plugin::MIDI_REPORT`, a `ReportKinds` constant beside
  `Plugin::MIDI_CI`, which names no kind by default. For a plugin with an
  identity that takes MIDI, a kind makes the Reply to Discovery announce
  Process Inquiry, the capabilities reply set the report's bit, and the reply
  to a report announce the kinds that were asked for and are declared
  (`hapto-ci`'s `Config::report`, D146). A plugin that declares none refuses
  both inquiries with NAK 0x01, so it needs no new code. It's a constant
  because the Reply to Discovery can't change while the plugin keeps its MUID.
- **The threads.** The responder reads the inquiry at the tick, on the main
  thread, and hands every report that it accepts, one of no data too, to a
  queue of its own. The queue holds one packet for each report, with the port
  that asked and the report's sequence number, and 16 reports at most, so
  the 17th that waits gets NAK 0x40. The next block calls `Processor::report`
  after `Processor::profile` and before `process`, so the report holds the
  state that the block starts from, and sends the beginning, the processor's
  messages and the end at frame 0, after the block's replies and ahead of the
  plugin's own MIDI. So the report's SysEx and its channel messages go out in
  order in one stream, as MIDI-CI section 9.8.2 asks, nothing of the
  plugin's own lands between its beginning and its end, and the reports go
  out in the order asked. A report of no data, or of no kind that the plugin
  declares, doesn't call `report`.
- **The processor.** `Processor::report(&self, &mut MidiReport)`, which
  writes nothing by default. `MidiReport` says the kinds, whether the report
  is full or of what changed, and which groups and channels it covers, and
  takes typed `hapto_midi` messages or UMP packets in any order. It keeps a
  message of a kind that the report asks for, at a place that the request
  covers, and drops the rest as the processor sends them, so they take no
  room. Its docs give the kind of each message. A plugin's test reads what
  its processor reports through `MidiReport::new` and `ReportRequest::new`.
- **What a report leaves out.** Note-offs, relative controllers and per-note
  management, which hold no state that a report carries. The control changes
  All Sound Off, Reset All Controllers and All Notes Off (120, 121 and 123),
  which act rather than hold a value. Bank select (0 and 32), data entry (6
  and 38) and the parameter numbers (98 to 101), because MIDI-CI section
  9.7.2 says that a report carries the bank with its program, and MIDI 2.0
  carries the registered and assignable controllers as messages of their own.
  Hapto's upgrade passes bank select on as control changes as well as with
  the program, so a plugin that reports the control changes that it read
  would otherwise send the bank twice. Of the mode messages, the processor
  sends only the current mode's, as section 9.7.2 asks, because only the
  processor knows which is current.
- **The order.** The engine sends what the report keeps in MIDI-CI's order
  (section 9.7.1): each group's system messages, then each channel in turn,
  its kinds in the order of their bits. Control changes 0 to 63 keep the
  order that the processor sent them in, because section 9.7.2 gives two
  orders for them, each high byte followed by its low byte for a device that
  reads 32 to 63 as low bytes, and by number for one that doesn't, and only
  the processor knows which it is. Control changes 64 to 127 go by number,
  and the rest of a kind in the order sent. The engine sends a note-off after
  each note-on, at the end of the note's channel, so a receiver hears each
  note's per-note controllers while it sounds. So a synth that reports its
  control changes and the notes that it holds takes a few lines.
- **A full report.** A full report holds every controller of the kinds that
  it asks for, at its value now, on each channel that it covers, the notes
  held, and each held note's per-note controllers. A report of what changed
  holds the controllers and per-note controllers away from their defaults,
  and the notes held. MIDI-CI's section 9.5.1 says that a full report should
  send a note-on for each held note and a note-off for each idle key. The
  idle keys' note-offs would sound nothing, but on 16 channels they take
  2,048 packets, twice the replies' room, so a report holds the notes held
  alone.
- **Room.** A report goes out whole in one block, in the replies' room of 1,024
  packets (`HAPTO_MIDI_CI_EVENTS`), or the shell's smaller budget of reply
  packets where it sets one (D24), which the block's other replies share. A
  report waits while any reply waits, so it never overtakes one. A message
  counts the packets that it takes in the host's protocol, one in MIDI 2.0, and
  in MIDI 1.0 as many as the downgrade makes of it, so a registered controller
  counts four. Where the engine can't tell the protocol, it counts the larger. A
  report larger than the room, or one whose processor kept more than the list's
  1,024 packets, gets NAK 0x20, which ends it. One that fits the room but not
  beside the block's other replies waits for the next block, with the reports
  after it, and so does a NAK that doesn't fit. The lists have their room from
  the activation, for a plugin that declares a kind, so a block that reports
  allocates nothing.
- **A stale report.** A report waits in the queue from the tick to the block
  that sends it. A later message that retires the plugin's MUID, through an
  Invalidate MUID or a collision, or that invalidates the initiator's MUID,
  makes the main thread cancel each report that waits from that MUID or to
  that initiator, and the block drops it with no NAK, because MIDI-CI section
  5.9 lets neither MUID take part in a transaction any longer.
- **MIDI 1.0.** The engine reports in MIDI 2.0. Through the C interface, a
  block whose caller sets `HAPTO_MIDI_OUT_1` tells the engine that its host
  takes MIDI 1.0. The engine then leaves the per-note kinds out of the
  report and out of its beginning, because MIDI 1.0 can't carry them. After
  a channel's last registered controller it sends control changes 101 and
  100 at their full value, and after its last assignable one 99 and 98,
  which the downgrade turns into the null RPN or NRPN that section 9.7.2
  asks for. The downgrade sends a
  program's bank select before its program, and each registered or
  assignable controller as its four control changes.
  `MidiReport::send_packet` drops a MIDI 1.0 packet, because the engine
  reads the report in MIDI 2.0.
- **Where it goes.** Every packet of a report carries the port that asked, as
  a reply does (D24). In the standalone app it goes to the output that pairs
  with that input, and to none of the outputs of the plugin's own MIDI,
  because its messages describe the plugin rather than ask another device to
  do anything. The dev host sends a report's channel messages to its MIDI-CI
  tab with the plugin's MIDI-CI, and none of them to the devices.
- **Formats.** The C interface and the standalone app send reports, and the
  dev host asks for one. VST3 has no in-band MIDI-CI (D24). Hapto's own Audio
  Units exporter replies in-band (D24) but keeps reports off, as the JUCE
  adapter does as Audio Units, below.
- **Reports off.** A caller of the C interface that can't show that its MIDI
  out reaches the port that asked turns reports off with
  `HAPTO_HOST_NO_MIDI_REPORT`, a flag of `HaptoHost`'s `flags`, which
  `create` reads. The plugin then acts as one that declares no kind: its
  Reply to Discovery doesn't announce Process Inquiry, it refuses both
  inquiries with NAK 0x01, and no report reaches its MIDI out. Its other
  replies, such as its profiles', don't change. One owner chose on
  2026-12-14 that the JUCE adapter's Audio Units and AUv3 builds, which set
  `HAPTO_MIDI_CI` (D24), turn reports off until an Audio Units host is shown
  to send a plugin's MIDI to the port that asked, because a report's notes
  and controllers would otherwise reach the track. Its VST3 and standalone
  builds don't set `HAPTO_MIDI_CI`, and the C interface's other callers,
  the test host included, keep reports on.

Built so far: the declaration, the responder's replies, the report through
the C interface and the standalone app, reports off through
`HAPTO_HOST_NO_MIDI_REPORT` and in the JUCE adapter's Audio Units builds, the
dev host's Report (D148), and the MIDI probe's report of its control changes
and the notes that it holds.

Open: no Audio Units host has been checked to send a plugin's MIDI to the
port that asked (D24), so the JUCE adapter's Audio Units and AUv3 builds keep
reports off. Once a host is shown to do so, the adapter can stop setting
`HAPTO_HOST_NO_MIDI_REPORT` there, for that host or for all.

Open: a render of Audio Units out of process carries about 128 MIDI 2.0
packets. Once that exporter replies in-band, a report larger than that needs
a room of its own there, or a way to continue across renders.

Open: an Invalidate MUID or a collision that the main thread reads while a
block sends a report comes too late to cancel it, so that report still goes
out once from the old MUID, or to the invalidated initiator.

Open: the standalone app doesn't know whether a device takes MIDI 1.0 or
MIDI 2.0. So it counts the larger size, announces the per-note kinds and
sends no null parameter number, and a MIDI 1.0 device keeps the report's
last parameter number selected, so a data entry that it reads later changes
that parameter.

Open: no initiator outside Hapto has read a report. JUCE 8.0.12's
`juce_midi_ci` doesn't support Process Inquiry, and the conformance suite
checks only a report of no data, because its port carries SysEx alone.

To confirm, each chosen in the implementation:

- `Plugin::MIDI_REPORT`, a constant beside the plugin's other MIDI-CI
  declarations
- `Processor::report(&self, &mut MidiReport)`, called after
  `Processor::profile` and before `process` in the block after the tick, its
  packets at frame 0 after the block's replies and ahead of the plugin's own
  MIDI
- every report that the responder accepts, one of no data too, going
  through the engine's queue, so the reports go out in the order asked. The
  responder could answer a report of no data itself, a block sooner, but it
  then overtakes a report of data asked for before it.
- a queue of 16 reports, with NAK 0x40 for the 17th that waits, which goes
  out with the tick's replies, ahead of the reports that wait. A larger
  queue costs a packet of room for each report.
- a report whole in one block in the replies' room, with NAK 0x20 for one
  that never fits, and a report that doesn't fit beside the block's other
  replies waiting for the next block, as does a NAK that doesn't fit. NAK
  0x40 could refuse such a report instead, which asks the initiator to try
  again, and room for a NAK could be held back for each report that waits.
- each message counted in the host's protocol where the C interface's
  `HAPTO_MIDI_OUT_1` tells it, and as the larger of MIDI 1.0's and MIDI
  2.0's where nothing does, as in the standalone app. Counting the larger
  always is simpler, but refuses a report that fits a MIDI 2.0 host, such as
  300 assignable controllers.
- for a host that takes MIDI 1.0, the per-note kinds left out of the report
  and its beginning, and control changes 101 and 100, or 99 and 98, at their
  full value after a channel's last registered controller and its last
  assignable one, so the downgrade sends the null RPN or NRPN. The
  downgrade could add the null instead, but it reads one message at a time
  and keeps no state between them.
- `MidiReport` dropping what the request doesn't cover as the processor
  sends it, so only what the report keeps takes room. The processor could
  check `covers` and `kinds` itself, but then one that writes all that it
  holds is refused even a report of one channel beside a large state.
- `MidiReport::send_packet` dropping a MIDI 1.0 packet, which it could
  upgrade instead
- the engine putting the processor's messages in MIDI-CI's order, with
  control changes 0 to 63 in the order sent and 64 to 127 by number, and
  writing each note-off itself, at the end of its channel, with release
  velocity 0x8000. Control changes 0 to 63 by number would break the order
  of a device that reads 32 to 63 as low bytes, and a declaration of which
  order the plugin follows would be one more constant.
- note-offs, relative controllers, per-note management, the control changes
  120, 121 and 123, bank select (0 and 32), data entry (6 and 38) and the
  parameter numbers (98 to 101) left out of a report. The processor could
  leave out bank select and the parameter numbers itself, as its docs would
  say, but each plugin that reports the control changes that it read would
  have to.
- the mode messages left to the processor, which sends only the current
  mode's. The engine could keep only the last of Omni Off and Omni On and of
  Mono On and Poly On, but it would then pick by the order sent.
- a full report of notes covering the notes held, as the processor writes
  them, for the room's sake. The engine could keep a processor's note-off for
  a key that has no note-on on its channel, so a plugin with few channels
  could send them.
- a report cancelled with no NAK when a later message retires its MUID or
  invalidates its initiator. A new MUID could send a NAK instead, but MIDI-CI
  gives it no transaction with the initiator to refuse.
- a report's packets sent to the port that asked alone, in the standalone app
  and the dev host, and the dev host keeping a report's channel messages off
  the devices until the report's end or the end of its block
- reports turned off by `HAPTO_HOST_NO_MIDI_REPORT`, a flag in a new
  `flags` field of `HaptoHost`, which `create` reads once, so the setting
  holds for the instance's life and is known before the first Reply to
  Discovery. It moves `HAPTO_ABI_VERSION` to 4. A flag of `HaptoProcess`
  would arrive with each block, so it could change under one MUID, and a
  call in the plugin's table after `create` could come after the first
  reply.
- a plugin with reports off acting as one that declares no kind, with NAK
  0x01 for both inquiries and its profiles' replies unchanged. Its blocks
  keep no room for a report.
- the JUCE adapter setting the flag from JUCE's `wrapperType`, which JUCE
  sets before the adapter's constructor runs, for Audio Units and AUv3
  alike
- the MIDI probe reporting the control changes that it read, of the mode
  messages only the current mode's, and the notes that it holds, the same in
  a full report and one of what changed
- `MidiReport::new` public, so a plugin's own test can read what its
  processor reports
- Hapto's Audio Units exporter keeping reports off, for the reason that keeps
  the JUCE adapter's off as Audio Units, chosen in the rebase onto the
  exporter's MIDI out
- a report counting against a shell's budget of reply packets, with NAK 0x20
  for one larger than the budget, chosen in the same rebase
- a report waiting while any reply waits, so it never overtakes one nor starts
  inside a reply that a budget sends over several blocks, chosen in the same
  rebase. A report could go out in the room that the replies leave instead.

**Alternatives.** The declaration could be a constant on `Processor`, beside
`report`, but the plugin holds MIDI-CI's other declarations, and a method
read at each tick would let the kinds change where the Reply to Discovery
can't. The main thread can't reach the processor, so a report from the plugin
there would miss the controllers and notes that only the processor holds. The
audio thread could write the messages into a queue for the main thread to
frame, which costs a block more and a queue as large as a report. A report
that spans blocks, as a snapshot that the engine drains or one that the
processor resumes from a position, would let the plugin's own MIDI land
inside it, or need room to hold that MIDI back, and a resumed report isn't one
state. The processor could keep MIDI-CI's order itself, and send its own
note-offs, but the order across channels and kinds is easy to get wrong in
every plugin. A full report with a note-off for every idle key would take
2,048 packets for 16 channels, twice the replies' room.

[History](decision-history.md#d156-the-midi-message-report)

### D157. Property Exchange

**Question and C++ Seam.** How does a plugin take part in MIDI-CI's Property
Exchange, and what does it serve from what Hapto knows, from its programs and
from the controllers that it declares? (D24, D146, D147, D148, D160) Not
applicable.

**Rust.** `hapto-ci`'s `pe` feature (D146) holds the protocol, and hapto-host
turns it on, so a plugin that names a MIDI-CI identity serves ResourceList,
DeviceInfo and ChannelList with no code of its own, ProgramList from its
programs, and the controller lists from the controllers that it declares,
wherever the engine replies in-band (D24). Bank select and Program Change
select one of its programs in every plugin, with an identity or without.

- **The protocol.** The responder replies to the capabilities inquiry with 4
  requests at once and version 0.0, which MIDI-CI's Table 31 gives the common
  rules' versions 1.0 and 1.1, and which it lists no other version for. It
  replies to Get, Set and Subscription, follows a Notify, an ACK's Timeout
  Wait and a NAK that ends a transaction, and cuts each reply into chunks that
  fit the initiator's largest SysEx (M2-101 section 8.3). An ACK or a NAK
  names a Set or one of the responder's own Subscription messages by its
  Sub-ID#2, so the two don't mix when they have the same request id, and a
  Notify names a Set. A Set's chunks are followed by their numbers until its
  last, and their data is dropped, since no resource can be set. A chunk out
  of order gets NAK 0x21. Only a Set in several chunks stays under way: an
  initiator may have 4 of those at once, and every initiator 32, of which the
  responder keeps only the chunks' numbers. A header is written on one line,
  status, resource or command first, every character past 7-bit ASCII as a
  `\u` escape (M2-103 sections 6.1.1 and 7.1.1). A configuration with Property
  Exchange takes SysEx of at least 512 bytes, as MIDI-CI's Appendix F asks.
- **The resources.** The responder builds ResourceList, DeviceInfo and
  ChannelList from its `Config` and the device's offers (M2-105), and
  ProgramList and ChannelList's link to it from the device's programs
  (M2-107).
  - DeviceInfo names the plugin's vendor as the manufacturer, its name as both
    the family and the model, and its version. An empty vendor gives way to
    the name, an empty name to "Unnamed", and an empty version to "0.0.0",
    because DeviceInfo has no empty name. Its ids are the Reply to Discovery's,
    and its serial number is the product instance id, which a plugin has none
    of.
  - ChannelList has an entry for each channel at which a profile is on. A
    profile on several channels has its entry at its first channel, its
    Manager Channel, and a cluster of the channels after it, whose type is
    `profile`, because a Manager Channel isn't a member of its cluster (M2-105
    section 4.4). A profile at a group or the function block adds none,
    because it names no channel of its own.
  - While the device lists a program, ChannelList's entry at channel 1 of
    the responder's first group names the current program as `programTitle`
    and `bankPC` while one is current, and links to ProgramList with the
    `resId` `programs` and the title "Programs". With no profile on at a
    channel, that entry is the device's in Mode 1, Omni On, and the only
    one, as M2-105 section 4.4 asks of a device in Mode 1. It is titled
    "Channels 1 to 16", with `clusterChannelStart` 1, `clusterLength` 16 and
    `clusterMidiMode` 1. With a profile on at a channel, the program and the
    link go on the profile's entry at channel 1, or on a plain entry titled
    "Channel 1" before the others, so channel 1 never has two entries.
  - ProgramList lists each program, as one collection whose `resId` is
    `programs`, with its title, its bank's two halves and its program as
    `bankPC`, its categories as `category` and its tags as `tags` when it has
    any. A program with an empty title is titled "Unnamed", and an empty
    category or tag is left out, because M2-103 section 8.3 and the published
    schema allow no empty string there. A Get pages by `offset` and `limit`
    (M2-103 version 1.2, section 8.6.2, which M2-107 cites as section 6.6 of
    version 1.1), and every reply carries `totalCount`, the whole list's
    length. Without an offset the page starts at 0, and without a limit it
    runs to the end. An offset past the end gets an empty page, and so does
    a limit of 0, which M2-103 doesn't allow.
  - ResourceList lists DeviceInfo and ChannelList, each in ASCII, Mcoded7 and
    zlib with Mcoded7, and ChannelList as one that can be subscribed to. While
    the device lists a program it lists ProgramList too, in the same encodings,
    as one that can be subscribed to. Its entry leaves out `requireResId` and
    `canPaginate`, because M2-107 sets both by default and the MIDI
    Association's MIDI 2.0 Workbench reports an entry that states them,
    `requireResId` as an error and `canPaginate` as a warning. M2-103 section
    14.3 allows the shorter entry. Sections 8.5 and 8.6.2 ask a device to
    declare both, and M2-107's defaults do that.
  - While the device lists a controller, ResourceList lists AllCtrlList and
    ChCtrlList, each as one that can be subscribed to, and CtrlMapList while a
    controller has labels (M2-117), none with `requireResId`, which M2-117 sets
    for the two that need a `resId`. ChannelList's entry at channel 1 links to
    ChCtrlList's one collection, whose `resId` is `controllers`, with the title
    "Controllers", after a link to ProgramList, and again with the `role`
    `cluster` when the entry has a cluster (M2-117 section 3.4.1), as the Mode 1
    entry does. A device with controllers and no program gets that entry too.
  - ChCtrlList lists each controller that applies on channel 1 of the first
    group, in order of priority, from 1, and those without one last, as
    M2-117 section 2.1.1 asks, each with its title, `ctrlType` and
    `ctrlIndex`, and what else it says: `priority`, `default`, `stepCount`
    or `minMax`, `transmit` and `recognize` where they aren't absolute
    values, `paramPath`, `typeHint`, and `ctrlMapId` while it has labels. A
    `typeHint` of `valueSelect` without labels is left out, because M2-117
    section 2.1.1.2 asks it to name a `ctrlMapId`. A message is listed once
    unless one entry only sends it and the other only reads it (sections
    2.1.1 and 2.1.3), the first that the device listed kept. AllCtrlList
    lists the same, each on every channel of the responder's groups that
    the device uses (`Config::channels`) and that the controller applies on,
    because a plugin reads its controllers on every channel. A controller
    applies on every channel unless `ControllerBuilder::only_on` names some.
    CtrlMapList lists a controller's labels, each a value of 32 bits and a
    title, by the `ctrlMapId` of its entry, which names the message, such as
    `cc80` or `rpn65_2`, with only the characters that M2-117 allows.
- **Programs.** `hapto_ci::Device::programs` adds the device's programs to a
  `Programs`, marks the one that it plays now with `Programs::set_current`,
  and by default adds none. `Programs::push` takes a title and anything that
  converts into a `BankPc`, which holds a bank of 14 bits and a program of
  7, and returns a `ProgramBuilder`, whose `category` and `tag` add the
  program's categories and tags. The list writes each into the strings of an
  entry that it kept. `BankPc::from_place` numbers a list's places across
  banks, and hapto-host's `MidiProgram` converts into a `BankPc`. The
  engine's device passes on `Plugin::programs`, with the current preset's
  place among the factory presets as `factory`, when the current preset is
  a factory preset, modified or not, which the engine finds by the preset's
  name. By default the method lists each factory preset when the presets
  turn Program Change on (D160), with the preset's name as the title, its
  MIDI program and its category, and marks `factory` current. A plugin
  overrides it to list what it finds at run time, such as a piano whose
  instrument packs are files on disk.
- **Controllers.** `hapto_ci::Device::controllers` adds the controllers that
  the device reads and sends to a `Controllers`, and by default adds none.
  `Controllers::push` takes a title and a `ControllerMessage`, and returns
  a `ControllerBuilder`, whose methods add the priority, the default, the
  steps or the range, the path, the type hint, the values that it sends and
  reads, and the labels. `edit`, `retain` and `clear` change the list, which
  keeps its entries' strings as `Programs` does. `step_value` gives the
  value of a step, in the middle of its share of the range, as MIDI 2.0's
  bit scaling gives it (M2-115 section 5.1). The builder leaves out what the
  lists can't serve: no steps, a `paramPath` past 256 bytes, and an empty
  title or label, and it takes a range's ends in order. In hapto-host a
  plugin names the controllers that it reads from its MIDI in
  `Plugin::CONTROLLERS`, each a `ListedController`: a control change of 7
  bits, from 0 to 119, or of 14 bits, as MIDI 1.0 pairs them, a registered
  or assignable controller, channel or poly pressure, or pitch bend, with a
  title and what a DAW shows for it. The engine builds the declared list
  once, when it makes the plugin: those controllers first, and then each
  per-note controller of `PluginInfo::note_controllers`. A stepped
  controller rests at the step whose share holds its default, at that
  step's value. Each registered controller of
  `PluginInfo::registered_controllers` comes between them, titled as its
  parameter is, with a path from its group, resting at its default, and
  stepped as the engine's route steps it (D150): a bool `momentary` with 2
  steps, a choice `valueSelect` with its labels, and any other parameter
  `continuous`, with steps only for a linear range whose steps run evenly
  to its end, at most 4,096. Each entry reads absolute values and sends
  none. At each
  read the engine copies the list, limits each controller that a profile
  claims to where an offer of that profile is on, as the VST3 exporter lists
  it (D154), and removes it while the profile is offered and on nowhere.
  `Plugin::controllers` then gets the list to change, and by default leaves
  it so. `ListedController::add_to` adds a controller there in the words
  that `CONTROLLERS` uses.
- **Selection.** On the audio thread the engine reads each Program Change on
  any group and channel, in the bank that bank select chose last on that
  channel, or bank 0, and keeps the last, without allocating. At the next
  tick it reads the plugin's programs, calls `Plugin::select_program` with
  the place of the first program of that bank and program, and loads the
  factory preset whose place the method returns, if any, unless the program
  is already current and that preset in effect (D160). By default it
  returns the place when the presets turn Program Change on, which is that
  factory preset's place in the default list. A plugin that lists its own
  programs selects them itself and returns `None`. A Program Change that
  names no listed program selects nothing, a panic in the plugin's code is a
  fault, and the processor still gets each Program Change.
- **When the programs are read.** The responder reads the programs for a Get
  of ResourceList, ChannelList or ProgramList, the controllers for a Get of
  ResourceList, ChannelList or a controller list, each at the start of a
  subscription to a list of theirs, and both at each tick while an
  initiator subscribes to any list. A tick reads them into lists that keep
  their strings, copies a change into the strings of the lists that it
  keeps, and builds ChannelList again only when the offers, the programs,
  the current program or the controllers changed. So a tick without a
  subscriber reads nothing. A tick with one that finds them unchanged
  allocates nothing, but it copies and compares every program's and
  controller's strings, which takes about 0.2 ms for 10,000 programs in a
  release build.
- **Refusals.** A resource that the device doesn't serve gets status 404. A
  Get or a subscription of ProgramList gets 404 while the device lists no
  program, 400 without a `resId`, and 404 with another `resId`, because
  M2-103 section 8.5 asks for the `resId` and its status table has no status
  closer to a missing one. ChCtrlList and CtrlMapList are refused the same
  way, and AllCtrlList gets 404 while the device lists no controller. A
  Set of any of the seven, and a subscription to DeviceInfo, ResourceList
  or CtrlMapList, get 405, as JUCE refuses a subscription. A header that can't
  be read gets 400, an unknown encoding 415, a Get or a Set that asks for
  flow control 406, the Set at its first chunk, a fifth Set in chunks from
  one initiator, a 33rd from all, or a 33rd subscription 343, and a reply
  too large for 14 bits of chunks, or past `PropertyExchange::max_data`,
  413.
- **Subscriptions.** A subscription to ChannelList, ProgramList, ChCtrlList or
  AllCtrlList gets an id
  of `sub` and a number below 100,000 that counts up from 1, wraps to 0 and
  skips an id in use. A subscription knows its resource, and a change marks
  only the subscribers of the list that changed. ProgramList changes when a
  program is added, removed or changed. ChannelList changes with a profile,
  with whether the device lists a program, and with the current program's
  title and `bankPC`. So a change to a program that isn't current marks
  ProgramList's subscribers alone, and a change of the current program marks
  ChannelList's alone. When the device stops listing programs, the responder
  ends each subscription to ProgramList with an end of its own (M2-103
  section 11.5), since the resource is gone, and marks ChannelList's
  subscribers. A change of the controllers marks the subscribers of
  ChCtrlList and AllCtrlList, a change of their order alone among them,
  though it serves the same lists, and ends their subscriptions when the
  device stops listing controllers. The next tick sends each marked subscriber a
  notify,
  which asks it to get the list again, as many at once as the initiator's
  capabilities inquiry announced, or one. A notify fits any size of data, and
  M2-103 contradicts itself on a full update of a list (sections 11.1 and
  11.3). A subscription ends when its initiator ends it, when an Invalidate
  MUID names either side, as do the Sets under way, or when the initiator
  refuses a notify or doesn't reply to it in time, after which the responder
  sends an end of its own (M2-103 sections 11.2 and 11.5). So subscribers that
  stopped answering don't keep the 32 subscriptions' room.
- **Time.** The responder and the initiator each read the time through
  `set_time`, a duration since any fixed start, which ignores a time that goes
  back, and end at their tick what has waited three seconds, plus the waits
  that an ACK or a Notify asked for. A Set that stops gets NAK 0x42. The
  engine's clock starts when the plugin is made, and a test sets the time it
  wants.
- **Size and room.** A block sends at most 1,024 packets of replies, and a
  chunk is at most 4,096 bytes, the engine's `MAX_SYSEX`. Chunks that don't fit
  wait on the main thread in order, up to 131,072 packets, 768 KiB of SysEx,
  and the next ticks push them as blocks drain the queue. A reply in several
  chunks waits whole or is dropped whole, so the engine sets the responder's
  `max_data` to 512 KiB, and a Get of more gets status 413 rather than no
  reply. A block continues while any wait,
  and the audio thread allocates nothing. Every message that the responder
  sends to one MUID goes to the port that the MUID's last message came in on,
  and one to a MUID not heard from to every port (D24).
- **The initiator.** `Initiator::get`, `set`, `subscribe` and
  `end_subscription` send a request and return its id, one at a time until a
  device's capabilities reply says more, each id the one after the last
  request's. A Set of data past 7 bits in ASCII is refused and sends nothing.
  The initiator joins and decodes each reply, refuses data past a cap of 1 MiB
  once decoded, which `set_data_cap` changes, and hands out each reply, update
  and failure as a `PropertyEvent`, keeping at most 1,024 until they are
  taken. It replies to a device's Subscription message with 200, with 400 to
  one that starts a subscription, names no command or can't be read, and with
  342 to one that ends early, and follows 8 such messages in several chunks
  from a device and 32 from all. A request without a reply fails after three
  seconds with a NAK to the device. Its types are named for Property Exchange
  at the crate's root, `PropertyRequest` and `PropertyFailure`, and `Encoding`,
  `Command` and `PropertyReply` are `non_exhaustive`.
- **The conformance suite.** For a device that announces Property Exchange, it
  checks the capabilities reply, ResourceList, DeviceInfo and ChannelList
  against their published schemas, and ProgramList through ChannelList's
  links, even when ChannelList fails its schema. It checks that
  ResourceList's entry for ProgramList keeps `requireResId` and
  `canPaginate` true, that each link's `resId` gets the list and
  ResourceList lists it, that its entries follow
  `M2-107-S_v1-0_ProgramList.json` with no empty string, and that
  `totalCount` counts the whole list and three pages hold the entries at
  their places. It checks the controller lists the same way, through
  ChannelList's links to ChCtrlList: that each link's `resId` gets the list
  and ResourceList lists it, that each entry of ChCtrlList and AllCtrlList
  follows its schema, AllCtrlList's with a channel, names a controller once
  on a channel unless one entry sends it and the other reads it, gives the
  `ctrlIndex` that its `ctrlType` takes, a `paramPath` that is a JSON Pointer
  of 256 bytes at most, a `ctrlMapId` of M2-117's characters, and a `minMax`
  in order and not with a `stepCount`, and names a `ctrlMapId` with
  `valueSelect` (M2-117 sections 2.1.1 to 2.1.3), and that each `ctrlMapId`
  gets a CtrlMapList that follows its schema. It reads ResourceList's
  `requireId` as `requireResId`. It checks each reply's header and
  chunks, the replies to
  another MUID of its own that takes 512 bytes, which it invalidates
  afterwards, a Get of a resource that no device serves, a Set of DeviceInfo
  and a subscription's start and end, to a resource that needs no `resId`,
  which ProgramList does by default. It keeps no more of a reply than the
  initiator does, and replies to a device's Subscription message. Each rule
  that M2-101, M2-103, M2-105 or M2-107 states with "shall" fails. These
  warn:

  - a status that only the status table suggests, such as 404
  - an encoding spelt in another case, such as M2-103's own `MCoded7`
  - a reply that ends early with a chunk numbered 0
  - a ProgramList that no link reaches
  - ResourceList's entry for ProgramList with `requireResId` or `canPaginate`
    false. M2-103 section 14.3 forbids it unless the resource's own
    specification allows it, and M2-107's "may be paginated" might.
  - a refusal of a page past the end, which M2-103 doesn't address
  - a controller list out of order of priority, which M2-117 says "should"
    be
  - a ChCtrlList that no link reaches
  - ResourceList's entry with `requireId`, which M2-117's tables use and the
    common rules name `requireResId`
  - ResourceList's entry for a resource that the MIDI Association defines
    stating `schema`, or `requireResId`, `canPaginate`, `canGet` or `canSet` at
    the resource's default, which M2-103 section 14.3 lets the entry leave out
    and the MIDI 2.0 Workbench reports
  - ResourceList's entry for a resource that the MIDI Association defines
    overriding another of those defaults, which M2-103 section 14.3 forbids
    unless the resource's own specification allows it, as LocalOn's does for
    `canSet`. ProgramList's overrides of `requireResId` and `canPaginate` are
    left to the check of its defaults.
- **Formats.** The C interface and the standalone app serve the resources, and
  so would the JUCE adapter's Audio Units builds, through the C interface.
  VST3 serves none (D24), and the Audio Units exporter serves them once it
  replies in-band. Program Change selects a program in every format whose
  host passes MIDI. A plugin without an identity links none of it, because the
  engine's tick returns first on a constant.
- **What comes later.** A plugin's own `X-` resources come through new
  default methods of `hapto_ci::Device`, which the responder adds to
  ResourceList after those that it lists, and methods of `Plugin` that the
  engine's device passes on. None of this changes what is built.

Built so far: all of the above but what comes later, through the C interface
and the standalone app, with the dev host browsing the resources (D148),
ProgramList and the controller lists among them. The JUCE adapter's Audio
Units builds haven't been tried with Property Exchange. Not built yet: Set of
a resource, flow control, and a controller's `description`, `numSigBits` and
`defaultCCMap`, which no declaration says yet.

Open: M2-117 declares `requireId`, which M2-103 doesn't define, beside M2-103's
`requireResId`, and allows only `a` to `z`, `0` to `9` and `_` in its ids, while
its examples use camelCase. The responder states neither property, because
M2-117 sets both. The published schema of ResourceList refuses `requireId`, and
the responder's `ctrlMapId`s keep to M2-117's characters. The suite takes
`requireId` as `requireResId`, with a warning.

Open: the published schemas of AllCtrlList and ChCtrlList take a channel up
to 16, where M2-117's Table 5 takes 1 to 256, and a `ctrlIndex` up to 127,
where a per-note controller's index runs to 255. hapto-host's responder
replies on one group, so it writes channels up to 16, but a responder of
`hapto-ci` on several groups writes channels past 16, and a per-note
controller past 127 fails the schema. The suite follows M2-117's text and
MIDI 2.0, and takes an index to 255 only for a per-note controller.

Open: ChannelList's schema that M2-105's ResourceList example names,
`M2-105-S_v1-0_ChannelList.json`, allows channels up to 16 and no cluster, so
it refuses M2-105 version 1.1's clusters. The suite checks version 1.1's
schema. A plugin that lists programs and has no profile on at a channel now
fails version 1.0's, because its Mode 1 entry is a cluster. Whether any
initiator checks version 1.0 is unknown.

Open: the protocol has run against JUCE 8.0.12's `juce_midi_ci` in the same
process, both ways, but not yet over a MIDI port or in a DAW. ProgramList and
ChannelList's link to it haven't run against it yet.

Open: one current program can't describe a multitimbral plugin with a
program on each channel. `Programs` can take a current program for each
channel later without a breaking change.

Open: a Get of a whole ProgramList of about 9,000 programs or more passes the
outbox's 768 KiB, so its reply is dropped whole and the initiator times out.
A Get of pages works.

Open: M2-105's own example of a device in Mode 1 (Table 20) names the mode
`clusterMode`, where its Table 10 and the schema of version 1.1 name
`clusterMidiMode`, which the responder writes.

Open: the published ProgramList schema puts `minItems` inside the items of
`category` and `tags`, where it limits nothing, so the suite takes an empty
array of either.

Open: Mcoded7 writes into anything that extends a byte list, so firmware
without an allocator has no way to encode or decode into a slice with an
error for one too short. A slice API can come later.

To confirm, each chosen by one owner:

- ProgramList's programs given to the responder through a new default method
  of `hapto_ci::Device`, which the engine's device fills from a new method of
  `Plugin`. It defaults to each factory preset in `PRESETS`, when the presets
  turn Program Change on, with the preset's name as `title`, its bank's two
  7-bit halves and its program as `bankPC`, and its category as a one-item
  `category`. A plugin overrides it to list what it finds at run time.
- the current program marked inside `Programs` with `set_current`, by the
  method that lists the programs, so the two can't disagree, and a current
  program for each channel can come later without a breaking change
  (changed by the audit, from a second method that returned the place)
- `Plugin::select_program`, which the engine calls with the place of the
  program that bank select and Program Change chose, for every plugin that
  lists programs, and whose default loads the factory preset at that place
  (added by the audit, which found that a plugin that lists its own programs
  had to read Program Change itself)
- ChannelList's program and link on its entry at channel 1, which is a
  device's one entry in Mode 1 only while no profile is on at a channel, as
  M2-105 section 4.4 asks of a device in Mode 1. With a profile on, they go
  on the profile's entry at channel 1, or on a plain entry there (changed by
  the audit, from an Omni On entry beside the profiles' entries, which gave
  channel 1 two entries).
- `push(title, bank_pc)` returning a builder with `category` and `tag`, as
  CLAP's preset discovery adds a preset's features one at a time, the entry
  named `ProgramEntry` apart from `midi::Program`, `push` taking anything
  that converts into a `BankPc`, which `MidiProgram` does, `BankPc::from_place`,
  and examples without `unwrap_or_default`, which gives a program past the
  last bank the first program's number (changed by the audit, from
  `push(title, bank_pc, categories: &[&str])` and `Program`)
- ProgramList and ChannelList's link to it in one change, and the controller
  lists of M2-117 in a second
- the controller lists from what the plugin declares: each controller of a
  new `Plugin::CONTROLLERS`, which a plugin names whatever the message, a
  control change, a registered or assignable controller read from its MIDI,
  pressure or pitch bend, beside each registered controller that it ties to
  a parameter and each per-note controller that it reads. The alternative
  was a declaration of control changes alone, which would leave out the
  piano's settings, which it reads as registered controllers.
- both ChCtrlList, linked from ChannelList's entry at channel 1, and
  AllCtrlList, which lists each controller on every channel that the plugin
  plays. The alternatives were ChCtrlList alone, and AllCtrlList at
  channel 1 alone, which understates a plugin that plays every channel.
- the list arriving at `Plugin::controllers` filled with what the plugin
  declares, for it to change. The alternative was a method that builds the
  list itself from the declarations, which would need the parameters passed
  in.
- ChCtrlList and AllCtrlList open to subscriptions, which M2-117 leaves
  closed by default
- a registered controller that a plugin ties to a parameter left out of the
  lists until every format moves its parameter with it (chosen in the
  audit, which found that only VST3, which serves no list, moved the
  parameter). The engine's route moved it in every format the same day
  (D150), so the lists name it again, and a plugin can't name it in
  `CONTROLLERS` too. The
  alternatives were moving the parameter in every format in this change,
  and listing it with a note that the plugin reads it itself.
- `ListedController` as the name of the declaration's type (chosen in the
  audit, from `Controller`, which `hapto_host::midi::Controller` already
  names). The alternatives were `NamedController` and `CiController`.
- a controller that a profile claims listed only where an offer of the
  profile is on, as VST3 lists it (chosen in the audit). The alternative was
  every channel, as for the rest.

To confirm, each chosen in the implementation (D146's list holds `pe` without
`std` and the time through `set_time`):

- hapto-host turning `pe` on for every plugin, so each one with an identity
  serves the resources
- ResourceList, DeviceInfo and ChannelList built by the responder from
  `Config` and the offers, with DeviceInfo's names from `PluginInfo` as
  above
- ChannelList listing each channel profile that is on, at its Manager Channel
  with a cluster of the channels after it, and no group or function block
  profile (changed by the audit, which found the Manager Channel inside the
  cluster)
- ResourceList offering the three encodings for every resource
- the status of each refusal above, 405 for a Set of a resource that can only
  be read
- a Set refused only once its last chunk has come, unless it asks for flow
  control, and NAK 0x42 to one that stops
- a notify, never a full or partial update, for each change of ChannelList
  or ProgramList, and a subscription ended, with an end of the responder's
  own, when its notify is refused or not replied to (changed by the audit,
  from sending no notify again)
- 4 requests at once, counting only Sets in several chunks, and 32 Sets and
  the requests at once of 32 initiators in all
- chunks that wait on the main thread for room, up to 131,072 packets, a reply
  in several chunks dropped whole, and every message routed by its
  destination's last port (changed by the audit, from a reply routed by the
  port of the message that it replies to)
- the initiator's API, its one request at a time before a capabilities reply,
  its request ids in turn, its cap of 1 MiB of decoded data, its 1,024 events,
  and its NAK 0x42 to a device that didn't reply
- the names `PropertyRequest` and `PropertyFailure` (changed by the audit,
  from `Request` and `Failure`)
- the status codes as `u16` constants, where a newtype would be the Rust
  shape that the style guide asks for
- the suite's checks, which fail and which warn, and none of them for a device
  that doesn't announce Property Exchange
- `X-` resources through default methods of `Device` and `Plugin`, in a
  later change
- ProgramList's pages by `offset` and `limit`, with `totalCount` in every
  reply, an offset past the end and a limit of 0 answered with an empty page,
  an offset alone running to the end, and a limit alone starting at 0. The
  alternative was status 400 for a limit of 0, or for an offset without a
  limit, which M2-103 doesn't allow either.
- one program collection, whose `resId` is `programs` and whose link is
  titled "Programs", with 400 for a request without a `resId` and 404 for
  another. The alternatives were a collection for each bank or each
  category, which a plugin's list doesn't name.
- ProgramList served only while the device lists a program, with 404
  otherwise, and each subscription to it ended with an end of the
  responder's own when the list empties (changed by the audit, from a notify
  whose Get then got 404). The alternative was an empty list for a device
  without programs, which ResourceList would then list for every plugin.
- a subscription that knows its resource, and a notify only to the
  subscribers of the list that changed
- in the engine, the current preset counted as a program when it is a
  factory preset, modified or not, and passed to `Plugin::programs` as its
  place among the factory presets. A place past the list counts as none. The
  alternative was a modified preset counted as no program.
- `Programs` keeping its entries' strings, and a tick copying a change into
  the kept list's strings, so a tick with subscribers that finds the lists
  unchanged allocates nothing (changed by the audit, from a swap of the two
  lists, which left the next tick's list short of room)
- the programs read only for a Get that needs them, at the start of a
  subscription, and at a tick with a subscriber of either list
- the names and shapes `Programs`, with `new`, `push`, `set_current`,
  `current`, `current_entry`, `place_of`, `clear`, `len`, `is_empty`, `get`,
  `as_slice` and `iter`, `ProgramBuilder`, with `category` and `tag`,
  `ProgramEntry`, with `title`, `bank_pc`, `categories` and `tags`, and
  `BankPc`, with `new`, which refuses a bank past 14 bits or a program past
  7, `from_place`, `bank`, `program` and `to_array`, all behind `pe`,
  `Plugin::programs(&self, &mut ci::Programs, factory: Option<usize>)`,
  `Plugin::select_program(&mut self, place: usize) -> Option<usize>`, and
  `From<MidiProgram> for BankPc`. The alternative was `push` taking the bank
  and the program as integers, which it would then have to refuse past their
  widths at run time.
- `push` returning a `ProgramBuilder` that holds the new entry, not the
  entry itself, because hapto-ci refuses `unwrap` and indexing outside its
  tests, and so `ProgramEntry` stays read-only
- `select_program` returning the place of a factory preset for the engine to
  load, so the default keeps the engine's load, its count of the host's
  loads and its report of a preset that doesn't load, in an engine bound to
  no thread too. The alternative was a `PresetLibrary` argument, which such
  an engine doesn't have.
- the audio thread keeping the last Program Change for every plugin, where
  before it looked up a factory preset only for a plugin with Program Change
  on, because it can't read a plugin's own list. So the last Program Change
  before a tick counts even when it names no listed program, where before
  the last one that named a factory preset counted.
- the selection at the tick inside the plugin's borrow, before the parts'
  tick, so a tick that finds the plugin busy leaves it to the next. Before,
  the load came ahead of the borrow.
- the Mode 1 entry titled "Channels 1 to 16", as a profile's cluster is
  titled, and the plain entry "Channel 1". The alternatives were "Omni On",
  which names a mode where M2-105's Table 10 asks for a channel's name, and
  the plugin's name, which DeviceInfo already gives (changed by the audit).
- an empty title served as "Unnamed", as DeviceInfo serves an empty name,
  and an empty category or tag left out (added by the audit). The
  alternatives were leaving such a program out, which would shift the
  places that `select_program` gets, and refusing an empty category in
  `check_presets`.
- the suite's four checks of ProgramList, skipped for a device that neither
  lists ProgramList nor links to it:
  - The defaults' check warns when ResourceList's entry sets `requireResId`
    or `canPaginate` false (added by the audit).
  - The link's check fails when a link's Get fails or ResourceList doesn't
    list ProgramList that a link reaches, and warns when no link reaches a
    listed ProgramList, because M2-105 section 4.5 says "should".
  - The entries' check reads the published schema, closed but for `x-` keys.
  - The pages' check asks for three pages, and warns when the one past the
    end is refused, which no "shall" covers (changed by the audit, from a
    failure).

  The suite follows at most 8 collections, and follows ChannelList's links
  even when ChannelList fails its schema (changed by the audit).
- the subscription check reading ProgramList's `requireResId` as true when
  ResourceList leaves it out, as M2-107 sets it (changed by the audit, which
  found it read as false)

To confirm, each chosen in the implementation of the controller lists:

- ChCtrlList as one collection, whose `resId` is `controllers` and whose
  link is titled "Controllers", as ProgramList's is
- a `ctrlMapId` made from the message, its `ctrlType` in lower case and its
  numbers, such as `cc80` or `rpn65_2`, which stays the same from one run to
  the next and keeps to M2-117's characters. The alternative was the
  parameter's key, which may hold other characters.
- each declared controller reading absolute values and sending none,
  because a plugin reads them. The alternative was M2-117's default, which
  says that the device sends each one too.
- a labelled controller as `valueSelect` with its labels at the middle of
  each step's share of the range, of two steps at 0 and the most value, and
  a stepped controller resting at the step whose share holds its default,
  at that step's value (changed by the audit, from the default as given)
- `paramPath` from the controller's group and title, as JSON Pointer escapes
  them, written without allocating and left out past M2-117's 256 bytes
- the declared list built once, when the engine makes the plugin, and
  copied into the room of the list that each read fills
- the lists ordered by priority when the responder serves them, those
  without a priority last, each in the order that the device listed it
- CtrlMapList listed only while a controller that the lists serve has
  labels
- `ListedController`'s default kept in millionths, so that it can be
  compared whole, and refused while compiling: controllers without MIDI
  input or without a MIDI-CI identity, one message named twice, a control
  change named alone and as half of a 14-bit pair, control changes 120 to
  127, which are MIDI's channel mode messages, a 14-bit pair other than
  MIDI 1.0's, registered controller 127 of bank 127, MIDI 1.0's null
  function, steps and labels of different counts, and a registered
  controller both named and tied (changed by the audit, which added all but
  the first and the third and lifted the last, which the engine's route
  brought back)
- AllCtrlList on each channel of the responder's groups that the device
  uses and that the controller applies on (changed by the audit, from the
  first group's 16 channels)
- a message listed once unless one entry only sends it and the other only
  reads it, the first that the device listed kept, and a `valueSelect`
  without labels left out, so a device's own list can't break M2-117's
  "shall" rules (changed by the audit)
- ChannelList's entry with a cluster linking ChCtrlList again with the
  `role` `cluster`, and ChCtrlList holding the controllers that apply on
  channel 1 (changed by the audit)
- a Get past `max_data` answered with status 413, and the engine's
  `max_data` of 512 KiB, two thirds of what the outbox holds (changed by the
  audit, which found a large AllCtrlList dropped with no reply)
- the suite's three checks of the controller lists, which follow M2-117's
  text where the published schemas take less, as the Open item says, a
  `ctrlIndex` of the count and the numbers that its `ctrlType` takes, a
  `paramPath` counted in bytes and read as a JSON Pointer, an empty one
  allowed, and ResourceList's `requireId` read as `requireResId` with a
  warning (changed by the audit, from a `ctrlIndex` of 1 or 2 numbers to 255
  for every type and a `paramPath` of 1 to 256 characters)
- the MIDI probe example listing the two control changes that its voices
  read

To confirm, each chosen by one owner on 2026-12-17 for ResourceList's defaults:

- ProgramList's entry in ResourceList stating `canSubscribe` alone, and leaving
  M2-107's defaults for `requireResId` and `canPaginate` out. The alternative
  was stating both, as sections 8.5 and 8.6.2 ask, for an initiator that reads
  only the common rules, which the responder did before.
- ChCtrlList's and CtrlMapList's entries without `requireResId`, which M2-117
  sets. The alternative was stating it, as M2-103 section 8.5 asks.
- the suite's warning for an entry of a resource that the MIDI Association
  defines that states `schema`, or `requireResId`, `canPaginate`, `canGet` or
  `canSet` at the resource's default. The alternative was no check, because
  section 14.3 allows both forms.
- the suite's warning, rather than a failure, for an entry that overrides one of
  those defaults, which section 14.3 says "shall not" happen, as the check of
  ProgramList's defaults warns (added by the audit, which found an override
  reported as a restated default)
- the suite's table of the defaults that each defined resource's specification
  sets, taken from the MIDI 2.0 Workbench's table of resources and checked
  against M2-107 and M2-117 for the resources that the responder serves (added
  by the audit). The suite now also reads JSONSchema and State as resources that
  need a `resId`. Before, it read only ProgramList and the controller lists that
  way.

**Alternatives.** A full or partial update would save the initiator a Get, but
M2-103 asks that each fit one chunk and defines a full update of a list two
ways. The time could come as an argument of `tick` and `receive`, which would
break every caller, or through a clock trait, which a test would implement
anyway. The plugin could serve the resources itself, as JUCE leaves them to
the developer, but each author would then write the same JSON. Chunks that
don't fit a block could be dropped, and the initiator would time out.
ChannelList could list every channel that the plugin takes, which Hapto
doesn't know, or every profile offered, on or off. A subscription whose notify
fails could stay until an Invalidate MUID, as before the audit, but an
initiator that crashed then holds its room for good.

[History](decision-history.md#d157-property-exchange)

### D158. The app as a MIDI 2.0 endpoint

**Question and C++ Seam.** How does the standalone app offer itself to a DAW
as a MIDI 2.0 device? (D24, D115, D121, D124) Not applicable.

**Rust.** Through `App::with_endpoint`, which an author calls with an
`Endpoint`, and `hapto-midi-devices`' `VirtualEndpoint`, which makes the app's
own UMP endpoint through the system's MIDI API. A DAW lists the endpoint as it
lists a device, discovers its name, product instance id, device identity and
function blocks, plays the plugin through it, and reaches the plugin's MIDI-CI
responder there. An app whose author doesn't call `with_endpoint` is as it
was, so the example gain has no new code.

- **What it declares.** `EndpointInfo` holds the name, the product instance
  id, the device identity, which is `hapto_ci::Identity`, and up to 32
  function blocks, each a `FunctionBlock` with a name, its groups, a
  direction, a UI hint that can only narrow the direction, and a MIDI-CI
  version. The endpoint declares the MIDI 2.0 Protocol alone, no
  jitter-reduction timestamps, and blocks that never change.
  `EndpointInfo::check`, which `VirtualEndpoint::new` calls first, checks
  each field against the UMP and MIDI-CI specifications' limits: a name of 1
  to 98 bytes and a block's of 1 to 91, with no NUL, which would end a name
  early in its packets, and a MIDI-CI version of 15 at most, because MIDI-CI
  keeps the bits above its minor version.
- **What the plugin fills in.** `Endpoint` takes what the author leaves out
  from the plugin. The name is the app's MIDI name, which `with_midi_name`
  sets, or else the plugin's. The identity is the plugin's MIDI-CI identity,
  or else the manufacturer ID that MIDI reserves for research and
  development, `0x7D`, with zeros, which MIDI keeps off products that ship,
  so a line says so. One block, named as the endpoint is, cut to the 91 bytes
  that a block's name holds, spans the plugin's groups from group 1. It takes
  MIDI if the plugin does, and sends MIDI if the plugin sends MIDI or replies
  to MIDI-CI. A UI shows it as a receiver when it sends nothing but MIDI-CI's
  replies. The block that holds group 1, where the plugin's responder
  replies, declares MIDI-CI 1.2 if the plugin replies to MIDI-CI, and no
  other block may declare MIDI-CI.
- **The author's mistakes.** What the author gives that the endpoint can't
  declare panics as the app starts, with what to change, as the style guide
  asks of a mistake in the source: a name, an id, an identity or a block
  past its limits, an identity other than the plugin's MIDI-CI identity,
  which MIDI-CI's Reply to Discovery declares, a block off group 1 that
  declares MIDI-CI, no block on group 1 for a plugin that replies to
  MIDI-CI, and `with_endpoint` for a plugin that takes and sends no MIDI.
- **The product instance id.** The app makes it from the plugin's id, each
  character other than an ASCII letter, a digit, `-` and `_` made a `-`, cut to
  30 characters, or `hapto` for an id with no character left. A second copy
  of the app that runs at once takes `-2`, a third `-3`, and so on to `-9`.
  Windows MIDI Services keeps the first 32 characters of an id, in lower
  case, in the virtual device's ids, takes no other character, and refuses a
  second device whose id it keeps the same as one's. After such a refusal
  every virtual device that the process makes fails, as the test guest
  showed, so the device layer checks the id as the service keeps it against
  the service's list and the app's own endpoints first, and returns `Taken`.
  Microsoft's fix, which refuses the second device alone, reaches Windows 11
  25H2 and later through Windows Update in the first quarter of 2027. The
  check stays, because a computer without the update still fails.
  The cut to 30 leaves each copy's id to `-9` its own there. On macOS an id
  that another app's endpoint has is `Taken` too. An id that the author gives
  holds for every copy, so a second copy offers no endpoint.
- **The app's other copies.** The app leaves the endpoints of its other
  copies, whose ids are its own with `-2` to `-9`, out of what it follows, so
  two copies never read each other's MIDI. `endpoint_devices` finds them: on
  Windows by the id that the service puts in a device's own id, for Windows
  MIDI Services' devices and WinMM's ports alike, and on macOS by the tag on
  their sides, below, or else by CoreMIDI's list of UMP endpoints. The app
  reads its list again each second while it offers an endpoint, and whenever
  a device's name changes, so a renamed device's name reaches the filters,
  the lines and the dev host.
- **Windows.** The endpoint is a virtual device of Windows MIDI Services,
  whether the app's devices are read through Windows MIDI Services or WinMM.
  The service makes a device side, which only the app opens, a client side,
  which other apps list and open, and MIDI 1.0 ports for the client side,
  which apps on WinMM open. The backend finds the client side through the
  device's association id, and tells a gone endpoint's client side from
  another app's later one with the same id by the arrival in the list that it
  first saw. The device lasts while the app's connection to its device side
  is open. Its input and output share that connection, which closes once the
  endpoint and every input and output on it have gone. A device whose device
  side never opened keeps its id in the service while the process lives, so
  the id stays `Taken` for the next try. Microsoft's API replies for the
  device, from the configuration that made it, which declares the count of
  blocks, to an Endpoint Discovery and to a Function Block Discovery for a
  block that the device has, and keeps both from the connection. Every other
  message reaches the connection's handler, where the app replies to a Stream
  Configuration Request itself, as the test guest showed. The API's own
  MIDI-CI responder for a virtual device stays off. The endpoint is refused
  when the service has no transport for virtual devices.
- **macOS.** The endpoint is a `MIDIUMPMutableEndpoint` of CoreMIDI, on macOS
  15 and later, with a `MIDIUMPMutableFunctionBlock` for each block. Nothing
  that Apple publishes says that CoreMIDI replies to UMP Stream messages for an
  app's endpoint, so the app replies to each one that reaches the endpoint's
  destination, from as soon as the initializer makes the source. What the
  app sends goes out on the endpoint's source with the host's time, because
  a virtual source reads a timestamp of 0 as 0, not as now. Apple asks for
  every call to the endpoint to be made on the main thread, so
  `VirtualEndpoint::new` refuses to make it on another thread and says why.
  The standalone app makes it on the main thread, where its event loop
  runs. An endpoint with no block registers its empty list, so CoreMIDI says
  that its blocks are static, as its Endpoint Info Notification does. A
  device's id numbers it among the devices of its key in the app's list,
  which leaves the endpoint's own sides out, so another copy's port named
  as the endpoint opens as itself.
- **Tags on macOS.** The endpoint tags its source and destination with its
  product instance id, in a CoreMIDI property of hapto's own,
  `dev.hapto.productInstanceID`, which another process reads as soon as the
  endpoint is made. CoreMIDI's manager of UMP endpoints listed another
  process's endpoint about a quarter of a second later on macOS 26.3, which a
  second copy, as it starts, doesn't wait for.
- **macOS 15's registration.** macOS 15 registers the endpoint's function
  blocks and then says that the call failed, without an error. Such a failure
  counts as done when the endpoint then holds exactly the registered blocks:
  as many, in their order, each registered to the endpoint, with its name and
  groups, no two with one id, and static. The app then turns the endpoint on.
  The backend reads CoreMIDI's error through a pointer of its own, so such a
  failure is told apart without objc2's stand-in error.
- **A refusal for now.** CoreMIDI sometimes refuses to register the blocks or
  to turn the endpoint on with `kMIDINotPermitted` (-10844), as on macOS 15
  just after another endpoint dropped. The app then tries the same call
  again after waits that start at 10 ms and double up to 200 ms, which add up
  to 2 s at most for the endpoint's two calls, and no other refusal is tried
  again. A refusal after the last try says how many tries it took. The waits
  run in `VirtualEndpoint::new`, on the main thread.
- **A refused endpoint.** Any other failure after the initializer refuses the
  endpoint, with its reason, and disposes its source and destination, so a
  refused endpoint leaves neither in other apps' lists.
- **Autorelease pools.** The main thread of an app that doesn't run AppKit's
  event loop has no autorelease pool, so an object that CoreMIDI autoreleases
  there is never released, and an endpoint that something still holds stays
  in other apps' lists. The app makes the endpoint, reads which blocks it
  holds, turns it off and releases it inside pools of its own.
- **Dropping it on macOS.** When the endpoint drops, the app turns it off,
  disposes its source and destination with `MIDIEndpointDispose`, and then
  releases it. macOS 26.3 removes the endpoint on the release alone.
- **Elsewhere.** On Linux, on Windows without Windows MIDI Services and on
  macOS before 15, `VirtualEndpoint::new` returns an `EndpointError`. The app
  says why in a line and runs without the endpoint.
- **UMP Stream messages.** The device layer's replies cover Endpoint
  Discovery, Function Block Discovery and the Stream Configuration Request,
  which always gets MIDI 2.0 with no timestamps, whatever it asks for. A
  discovery of a block that the endpoint lacks gets no reply. No UMP Stream
  message that reaches the endpoint passes to its input, so none reaches the
  plugin as MIDI. MIDI 1.0 channel voice packets that a DAW sends reach the
  plugin upgraded to MIDI 2.0, as a device's do (D114), on Windows, and as
  CoreMIDI translates them on macOS.
- **What goes out.** The output on the endpoint sends MIDI 2.0 alone, as the
  endpoint declares: it upgrades the plugin's MIDI 1.0 channel voice
  messages, and drops and counts utility messages, JR Timestamps among them,
  and UMP Stream messages, which the endpoint replies to itself.
- **The app's devices.** The endpoint's input and output are devices that
  `Inputs` and `Outputs` open as they open the computer's, each in a slot of
  its own. They pair with each other (D24), so MIDI-CI's replies to what came
  on the endpoint go back out on it. The app opens the input for a plugin that
  takes MIDI, and the output for one that sends MIDI or replies to MIDI-CI,
  whatever the filters say, and calls no filter with either, the filter of
  MIDI-CI's outputs included. The plugin's own MIDI goes out on the endpoint
  too. The app's own lists leave the endpoint out, through either of Windows'
  APIs and on CoreMIDI, so the app never reads back what it sends there.
- **Lifetime.** The endpoint goes when the app ends or crashes, because the
  service and CoreMIDI drop it with the app's connection or client, and when
  it drops. On Windows the service keeps it until its input and output close
  at their next tick. When Windows MIDI Services restarts, it removes the
  endpoint. The app notes that at its next tick, closes the endpoint's input
  and output, which stay the app's own, and makes it again a second later.
  Its devices open at once, with no wait for a device that left. A failure
  that may pass is tried again after waits that double from 2 s up to a
  minute: `Taken`, as while another copy runs, and a service that hasn't
  started. A refusal is tried three times in a row at most, so a refusal
  that lasts never freezes the window again and again, and then a line says
  that the app tries no more. On the test guest the service refused the
  first try after a restart and took the next. On macOS the app never makes
  its endpoint again, because CoreMIDI never removes it while the app runs.
- **The dev host.** It offers no endpoint, and a line on the terminal says so,
  because it sends none of the plugin's MIDI-CI to the devices yet (D148).
- **Lines.** A line says that the app offers the endpoint, with its name and
  product instance id, or why it doesn't, another that it went and is made
  again, one that it tries no more, and one for the manufacturer ID `0x7D`.

Built so far: the endpoint on Windows MIDI Services, which the test guest runs
through `scripts/run-midi-services-tests.sh`, 31 tests in all, a MIDI-CI
Discovery and a Profile Inquiry through it to a plugin's responder among
them, and on CoreMIDI, whose test binary runs its tests on the main thread
without libtest's harness. All of them pass on a Mac with macOS 26.3, one
that runs the binary again as another process among them, and so do two
copies of the MIDI probe by hand, each of which offers and opens its own
endpoint alone. On CI's macOS 15 runner, an ignored test showed that CoreMIDI
registers the blocks of every static variant that it tries but says the call
failed without an error, while the endpoint holds the blocks, and with that
counted as done every test passes there. Disposing a dropped endpoint's
source and destination removes them on macOS 15, and only the manager's
list keeps the endpoint. An audit of the pull request found the issues that
the history lists, and the tests of their fixes were caught by deliberate
bugs on both systems. The MIDI probe offers an endpoint.

Open: the plugin's Reply to Discovery names no function block (D24), though
the endpoint declares one. MIDI-CI asks a device with function blocks to name
the one that replies.

Open: no Function Block Info Notification follows a change of the
responder's MUID, which MIDI-CI asks of a block that declares MIDI-CI,
because nothing watches the MUID.

Open: on macOS, CoreMIDI's function block takes no MIDI-CI version, so the
blocks that CoreMIDI's manager lists declare none, though the app's own
Function Block Info replies carry it.

Open: on macOS, CoreMIDI translates the MIDI 1.0 that a DAW sends to the
endpoint by its own rules, not D114's upgrade. On macOS 26.3 a bank select
and a program change came as one program change, and an RPN's two data
entry bytes as two messages, one for each byte.

Open: CoreMIDI's manager numbers an endpoint's blocks from 1 on macOS 15 and
26.3, where the UMP specification and the app's replies number them from 0.
The manager's test checks the manager's ids.

Open: on macOS 15, CoreMIDI's manager lists every block's direction as 0,
while macOS 26.3 lists the declared one, so a DAW that reads the manager on
macOS 15 sees no direction. The app's own replies to a Function Block
Discovery still declare the right direction to an app that asks over UMP.

Open: on macOS 15, CoreMIDI's manager keeps a dropped endpoint in its list
until the app quits, which removes its client's objects, though no source or
destination is left for another app to open. This matters only within one
process, because on macOS the app never makes its endpoint again, since
`is_gone` is always false there, and each copy of the app is a process of
its own. A test that waits in vain for a dropped endpoint to go says what
turning it off and disposing its source and destination returned, whether
they are still CoreMIDI's objects and listed, and whether the manager still
lists it.

Open: on macOS, an endpoint that another app made without hapto's tag is
found through CoreMIDI's manager alone, which lists another process's
endpoint late, so the app's other copies are left out at once and such an
endpoint only after a moment.

Open: two tests can't make the failures that they would check. Nothing
refuses an endpoint on purpose after its initializer, so the disposal of a
refused endpoint's sides is untested, and a failure that leaves CoreMIDI's
error pointer empty happens on macOS 15 alone.

Open: two copies of the app that start at the same moment on Windows can both
find an id free. The service then refuses the second, and that process makes
no virtual device until it restarts. With Microsoft's fix the process can
still make devices, so only the second copy's endpoint is refused.

To confirm, the choices made in the implementation beyond the owners':

- the API: `App::with_endpoint(Endpoint)`, with `Endpoint`'s `with_name`,
  `with_product_instance_id`, `with_identity` and `with_block`, and in the
  device layer `EndpointInfo`, with a public `check`, `FunctionBlock`,
  `BlockDirection`, `VirtualEndpoint`, `EndpointError` and
  `endpoint_devices`, with `hapto_ci::Identity` as the identity, and
  `hapto-standalone` re-exporting `BlockDirection` and `FunctionBlock`. The
  alternatives were the plan's
  `Endpoint::new("Name").function_block("Name", Group::FIRST, 1)`, which takes
  a name that the plugin can give and `hapto-midi`'s group, which the device
  layer doesn't depend on, and an identity type of the device layer's own
- a block's UI hint as a `BlockDirection` that can only narrow the block's
  direction, its direction by default. The alternatives were a type of its
  own with the specification's four values, and no hint, which shows a
  receiver that replies to MIDI-CI as both
- what the plugin fills in, as above, the block named as the endpoint, cut
  to 91 bytes, and the copies' endpoints named as the first's. The
  alternatives were a name of the endpoint's own, such as the plugin's name
  with "MIDI 2.0" after it, a block for each group, a copy's number in its
  endpoint's name, and an identity that the author must give
- the block that holds group 1 declaring MIDI-CI, set by the app, and no
  other block. The alternatives were the author setting it, which a mistake
  leaves on a block where no responder replies, and every block, which would
  share one MUID
- an identity of the author's that differs from the plugin's MIDI-CI
  identity refused. The alternative was saying in the docs that the two
  differ
- a line for the manufacturer ID `0x7D`, which D25 leaves to the plugin's
  author. The alternatives were no line, and refusing `0x7D`, which would
  keep an endpoint from a plugin under development
- the author's mistakes panicking as the app starts. The alternative was a
  line and no endpoint, which the style guide keeps for failures that
  depend on data
- the product instance id from the plugin's id, cut to 30 characters, or
  `hapto`, with `-2` to `-9` for later copies. The alternatives were a new
  random id for each run, which a DAW can't recognise again, the process's
  id, an id kept in the app's data folder, and a cut to 32 on Windows alone,
  where copies' ids collide
- the app's other copies' endpoints left out, matched by their ids, with
  the list read again each second while the app offers an endpoint. The
  alternatives were matching by name, which another app's device of that
  name would match, and listing them, which loops two copies' notes
- the tag of hapto's own on the sides on macOS. The alternative was
  CoreMIDI's manager alone, which lists another process's endpoint late
- a list read again when a device's name changes. The alternative was
  reading it again only when a device comes or goes, which keeps a renamed
  device's old name
- the endpoint opened whatever the filters say, with no filter called for it,
  and the plugin's own MIDI sent out on it. The alternatives were passing the
  endpoint's devices to the filters as the computer's are, and keeping the
  plugin's own MIDI off the endpoint unless the outputs' filter passes it
- the MIDI 2.0 Protocol alone, with no jitter-reduction timestamps, and a
  request for MIDI 1.0 answered with MIDI 2.0. The alternative was both
  protocols, with the output downgrading after a request for MIDI 1.0, which
  Windows' feed can do but Microsoft's notification after a discovery
  wouldn't follow
- the output on the endpoint upgrading the plugin's MIDI 1.0 and dropping
  utility and UMP Stream messages, counted with the outputs' drops. The
  alternatives were sending them as they came, which breaks what the
  endpoint declares, and keeping MIDI 1.0 from the endpoint
- names with a NUL, empty block names and MIDI-CI versions past 15 refused.
  The alternative was sending them as they are
- the app's own replies, through the connection's handler, to what
  Microsoft's API doesn't reply to. The alternative was the API's
  `StreamConfigRequestReceived` event, which needs more bindings and covers
  the request alone
- MIDI 1.0 ports for the endpoint on Windows, and the virtual device's types
  among the bindings' main types. The alternative was UMP endpoints alone,
  which keeps the endpoint from apps on WinMM, most DAWs among them
- the client side found through the device's association id, and a gone
  endpoint told apart by its arrival in the list. The alternatives were the
  id as the service keeps it alone, and forgetting a gone endpoint once a
  look finds it unlisted, which needs a look at the right moment
- a device whose device side never opened keeping its id `Taken` while the
  process lives. The alternative was trying the same id again, which the
  service refuses, and which stops the process making devices
- a new endpoint on Windows waiting up to 2 s, on the main thread, for the
  list to hold its client side. The alternative was no wait, which leaves
  the endpoint unable to tell that the service removed it until the list
  held it
- the endpoint left out of the app's own lists. The alternative was listing
  it, which the default filter of inputs would open, so the app would read
  back what it sends
- UMP Stream messages kept from the endpoint's input alone, while another
  device's still reach the plugin, as before. The alternative was keeping them
  from every input
- the endpoint made again after the service restarts, with its old devices
  still the app's own and no wait for a device that left, and waits that
  double. The alternative was a line and no endpoint until the app restarts
- `Taken` and a service that hasn't started tried again for as long as the
  app runs, and a refusal three times in a row. The alternatives were trying
  every failure that may pass for ever, which froze the window at each try
  of a refusal that lasted, and stopping at the first refusal
- no endpoint in the dev host. The alternative was one in the dev host's C
  interface, which needs the dev host to send replies to devices first
- no endpoint on Linux yet, where ALSA's sequencer makes UMP endpoints from
  kernel 6.5 and alsa-lib 1.2.10 on
- `EndpointError::Refused` carrying a sentence that names the step that the
  system refused and its reason, such as an `NSError`'s description, code and
  domain, which the app prints in its line, or that the system gave no reason.
  The alternatives were a struct with the step and the system's code apart,
  which a program could match on, and an enum of the steps, which differ from
  one system to another
- on macOS, the endpoint made on the main thread alone, with a refusal that
  says so on another thread. The alternative was sending the calls to the main
  thread's queue and waiting for them, which never returns while the main
  thread waits on the caller, as libtest's does, or doesn't run its run loop
- on macOS, a registration of the blocks that fails without an error
  counted as done when the endpoint holds exactly the registered blocks, as
  above, read through an error pointer of the backend's own. The
  alternatives were making the endpoint without CoreMIDI's function blocks on
  such a system, while the app's replies over UMP still declare them, and
  objc2's stand-in error, whose domain is objc2's private one
- an empty list of blocks registered, so CoreMIDI says the blocks are
  static. The alternative was registering none, which CoreMIDI lists as not
  static
- what the endpoint sends stamped with the host's time. The alternative was
  0, which a virtual source reads as 0
- a refused endpoint's source and destination disposed. The alternative was
  leaving them to the endpoint's release, which macOS 15 may not remove
- the endpoint made, checked, turned off and released inside autorelease
  pools, though they didn't change what macOS 15 keeps. The alternative was
  no pools, which leaves what CoreMIDI autoreleases on such a main thread
  unreleased
- the endpoint's source and destination disposed with `MIDIEndpointDispose`
  after it is turned off, on every version of macOS. Apple documents that
  call for an app's own virtual source or destination, not for a UMP
  endpoint's. The alternative was leaving them to the endpoint's release,
  which removes them on macOS 26.3
- on macOS 15 alone, the manager's test accepts a dropped endpoint that the
  manager keeps, with a line that says what is left of it, while the test of
  the sides is strict there too. The alternative was failing it
- the registration and the call that turns the endpoint on tried again
  after `kMIDINotPermitted` alone, with waits from 10 ms that double up to
  200 ms, for 2 s at most for both calls, on the main thread. The
  alternatives were no new try, which refuses an endpoint that CoreMIDI
  takes a moment later, 2 s for each call, and trying again after any
  refusal
- the tests that make an endpoint on CoreMIDI in a test binary of their own,
  which runs them on the main thread through `libtest-mimic`, as hapto-host's
  Audio Units view tests run, while the tests that make none stay in the
  library, and CI setting `HAPTO_UMP_ENDPOINTS` on macOS, in `ci.yml` and
  in the nightly release tests, so a runner without UMP endpoints fails
  the binary. The alternatives were one test
  thread that hands each call to the main thread, which libtest's main
  thread doesn't serve, and a binary that skips its tests there

**Alternatives.** The endpoint could have been an API apart from `Inputs` and
`Outputs`, with its own reader and writer, but then the app's routes, slots
and pairing, which MIDI-CI's replies need, would have needed a second path.
`Devices` could have listed the endpoint among the computer's devices, but the
filters would then decide it, and a list through WinMM would hold its MIDI 1.0
ports too.

[History](decision-history.md#d158-the-app-as-a-midi-20-endpoint)

### D159. CI's test builds

**Question and C++ Seam.** How does CI build its tests, so that a full run
ends well inside its time limit and still tests what a host runs? Not
applicable.

**Rust.** The `rust`, `linux` and `loom` jobs of `ci.yml` set
`CARGO_PROFILE_RELEASE_LTO=false` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`,
which is Cargo's own default release profile. So their tests on optimised code
build without the fat LTO and single codegen unit of the workspace's release
profile. Every job of `ci.yml` sets `CARGO_PROFILE_DEV_DEBUG=line-tables-only`,
so its debug builds keep only line tables. The release profile in `Cargo.toml`
is unchanged, and it builds everything that ships. The nightly workflow's
`release-tests` lane runs the same tests with that profile.

- **Why.** In December 2026 a full run took a median of 35 minutes, and the
  Windows and macOS legs of `rust` took most of it. Two thirds of each leg was
  `Test (release)`, most of it building about 150 test binaries with fat LTO.
  A local build of those tests with four jobs took 488 seconds with the
  release profile and 226 without fat LTO. Line tables alone cut a debug
  build of the tests from 85 seconds to 62, and its target folder from 5.2 GB
  to 2.8 GB.
- **What the tests still check.** The optimisation level is 3, and debug
  assertions and overflow checks are off, as in the release profile. So a test
  that branches on debug assertions takes the same side, and code under
  `cfg(debug_assertions)` drops out the same way. LTO and codegen units change
  only how much the optimiser inlines across crates and codegen units.
- **The allocation gates.** No optimisation adds an allocation. The same
  gates pass in the debug build, which doesn't optimise, and the code that
  only a release build compiles allocates nothing. So no gate depends on the
  optimiser removing an allocation, and LTO can't change what a gate finds.
- **Floating point.** Rust doesn't let the optimiser reorder or fuse
  floating-point operations, so inlining leaves each result as it was. It
  could change one only by folding a call to the C runtime's `sinf`, `cosf` or
  `tanf` whose argument became a constant. The example EQ already calls
  `powf` through `black_box`, so the compiler never folds that one. The
  golden-file test, which compares the EQ's output exactly and runs on Windows
  alone, passes in debug, which folds nothing, with the release profile and
  with this one.
- **Nothing else depends on the profile.** No test reads the LTO setting, the
  number of codegen units, a binary's size or its symbol names. The `linux`
  job's check of the VST3 module's entry points reads the dynamic symbols of a
  debug build.
- **The loom models.** They build the same way, which about breaks even.
  Measured locally with four jobs, the loom tests of the lane's four crates
  built in 21 seconds instead of 38. The slowest model ran 4 % longer alone
  (264 seconds instead of 254), and the host's nine models 10 % longer
  together (268 seconds instead of 243).
- **Debug info.** No job of `ci.yml` reads more than a file and a line.
  Coverage comes from the compiler's coverage mapping, not from debug info,
  and valgrind's reports in the `linux` job need only line tables. The loom
  models, the plugin validators and the benchmarks build optimised, so the
  setting doesn't reach them.
- **What keeps the release profile.** The plugin validators build each
  bundle through `cargo hapto validate`, as an author's is built. The
  benchmarks build with the `bench` profile, which inherits the release
  profile, and their instruction counts depend on it. `cargo hapto init`'s job
  builds its crates as an author would, in debug, and is left as it was, and
  so are the nightly, weekly and JUCE adapter workflows. The other jobs build
  no optimised code.
- **The doc examples.** An example that expands an export macro or installs
  the allocation gate builds as a crate of its own, so that the others merge
  into one test binary ([Doc examples](testing.md#doc-examples)).
- **The build that ships.** With this change no lane of `ci.yml` tests code
  built with the release profile as it ships, so `nightly.yml`'s
  `release-tests` lane does, before a release. It runs on Windows, macOS and
  Linux, because codegen differs by target and plugins ship for all three.
  Windows and macOS run the `rust` job's Test (release), and Linux runs the
  `linux` job's Test with `--release`, which leaves out the ALSA sequencer's
  tests, because they need a VM. Two composite actions hold the setup that
  those tests need, `.github/actions/macos-audio-output` for the app's test on
  macOS and `.github/actions/linux-lane` for the Linux packages and the
  cargo arguments of the `linux` job. Both workflows use them, so the lanes
  stay in step. The workflow's `lane` input runs this lane alone.
- **One step fewer.** The `rust` job's Test (release) step runs every crate's
  `tests/alloc_gate.rs` with the profile and features that the job's
  Allocation gates (release) step used, so that step is gone.

To confirm, the choices made beyond the owners':

- the profile set through the jobs' environment, not a named profile in
  `Cargo.toml`
- no LTO across crates and 16 codegen units, not thin LTO
- the `rust`, `linux` and `loom` jobs built that way, and every other job left
  with the release profile
- the `loom` job among them, so that every job that runs tests builds them the
  same way, though its quicker build and slower models about cancel out
- only line tables in every debug build of `ci.yml`, the coverage job's
  included
- the doc examples that expand an export macro or install the allocation gate
  marked `standalone_crate`, and the example coverage check counting such an
  example
- the `rust` job's Allocation gates (release) step removed, because Test
  (release) runs the same gates
- a five-minute limit on each step that runs apt-get, in `nightly.yml` too, and
  the benchmarks' install of the iai-callgrind runner in a step of its own, so
  that the limit covers apt-get alone
- the nightly workflow's `release-tests` lane on all three systems, with
  4,096 property-test cases and 60 minutes
- the setup shared through two composite actions, the `linux` job's package
  list and cargo arguments among it, not through a reusable workflow or copied
  steps
- the lane on Linux running the `linux` job's Test, without the ALSA
  sequencer's tests in their VM
- a `lane` input on `nightly.yml` that runs one lane or all of them

**Alternatives.** A named profile, `[profile.ci-release]` with `inherits =
"release"`, would show in `Cargo.toml`, and a developer could name it. But
every optimised command in `ci.yml`, `docs/testing.md` and
`scripts/run-loom.py` would change from `--release` to `--profile ci-release`,
and the binaries would move from `target/release` to `target/ci-release`. The
environment keeps each command as a developer runs it, and the `bench` profile
keeps the release profile because the benchmark job doesn't set it. Thin LTO
would still run LTO over the whole crate graph for each test binary, so it
saves less. The full run could keep fat LTO and split each `rust` leg into
jobs that run at the same time, which a later change can still do. A
reusable workflow holds whole jobs, but the `rust` job's release tests are one
step among others that share its build, so sharing them that way would split
the job. Copying the setup steps into `nightly.yml` would let them drift from
`ci.yml`'s. Running the
tests on optimised code on one system alone, fewer property-test cases, or a
bound on the loom models would also save time, but each checks less, so the
owners would choose it.

[History](decision-history.md#d159-cis-test-builds)

### D160. Factory presets and the host's program list

**Question and C++ Seam.** How does a plugin ship factory presets, offer them in
a host's preset menu, and let its page list, load and save the user's own?
(D58, D80, D84, D103, D122, D128) The C++ Seam left presets to JUCE, which gives
`getNumPrograms` and `setCurrentProgram` but no preset manager, so each plugin
built its own.

**Rust.** A preset is a saved block, and Hapto loads one as it loads a host's
block, so a plugin's migration upgrades an old one.

- **What a preset carries.** The whole saved block that a host's save writes
  (H1, D84): every parameter, the parameters made at run time and the
  session's sections, so a value that is no parameter, such as the path of a
  loaded sample, is part of the sound. A preset loads through
  `SavedState::load`'s path. The block is parsed and migrated (D80), every
  declared parameter is assigned, and the sections are restored and applied
  at a later tick (D13). A preset load is one load, so undo clears as it does
  for any other. A load or a save first captures what changed since the last
  tick, as the tick would: a participant that its own code held, a saved
  value that moved, and the learned mappings of the parameters made at run
  time. So a value, a section or a mapping set just before a load is kept,
  and one set just before a save is in the file. A host's save writes the
  current preset as it is now, not as the session captured it last.
- **What a preset keeps.** A preset doesn't change three kinds of state. The
  load takes them from the instance's own block, as a save would write it
  now, and puts them into the preset's block after its migration:
  - the bypass parameter, because a preset that bypassed the plugin would
    sound like a fault
  - MIDI learn, its `midiLearn` section and the learned mapping of each
    parameter made at run time, whether the preset lists its path or not,
    because a user's controller setup belongs to the user and not to a sound
  - each parameter key, run-time path and section key that the plugin names
    with `Presets::with_kept`, such as a window size or a tuning table

  An `extra` or a `runTime` that isn't an object counts as an empty one, so
  the kept state is kept all the same. A block without `parameters` is
  refused, as a host's load refuses it.
- **The declaration.** `Plugin::PRESETS` is a `Presets`, `Presets::NONE` by
  default, as `COMMANDS` and `VALUES` are. A plugin lists its factory presets
  with `Presets::new`, each a `Preset::new(name, block)`, whose block is
  usually `include_str!` of a file in the crate's `presets` folder. A preset
  may name a category and an author. `Presets::with_kept` names the kept keys,
  and `Presets::with_program_change` turns on MIDI Program Change. An exported
  plugin's presets are checked at compile time, as its `PluginInfo` is (D133):
  an empty name, two presets with one name or one MIDI program, and Program
  Change turned on without MIDI input fail the build. The check looks each
  name and program up in a table of 8,192 slots, so it takes few steps, which
  the compiler limits in a constant, and it checks repeats in a list of up to
  4,096 presets.
- **The check.** `check_presets::<P>()` checks what the compile-time check
  checks, then builds one instance of the plugin and loads each factory
  preset into it in turn, through the plugin's migration, ticking after each.
  It returns the first problem: a preset that doesn't load, with its name and
  the `LoadError` as the error's source, a parameter key that the plugin
  doesn't declare after its migration, a plugin state version newer than the
  plugin's, a section whose participant's apply fails or panics, and a key
  that `with_kept` names that no declared parameter has, nor the block of a
  new instance after its first tick, nor any factory preset. A plugin's own
  test calls it, as the example synth's does. A block that reaches a host
  broken fails to load, so the state stays as it was, and the instance's
  first refused load writes the reason, as a host's does (D66).
- **The current preset.** Hapto keeps which preset is loaded, whether it was
  changed since, and the place in the host's program list of the factory
  preset loaded last, in a section of its own, `haptoPreset`, so a project
  saved after a preset loaded shows that preset again when it opens. A preset
  load writes that section into the block that it loads, so every path that
  loads a preset, the page, a host's program list and MIDI, ends in the same
  state. The section is absent while no preset is loaded and the place is the
  first, so a plugin that loads none saves what it saved before. Fields that
  a newer build adds to the section are saved back.
- **Modified.** The preset counts as modified once a listed parameter that it
  doesn't keep holds another value than the preset gave it, or a section that
  it doesn't keep reports a change, as D108 counts one. Hapto checks at each
  tick, from the tick that applied the preset's load. The preset stays
  modified until a preset loads or the user saves one, even when the value
  goes back, because Hapto doesn't compare the sections' content. A host's
  load on another thread that lands inside a tick isn't counted, because the
  baseline records how many blocks had loaded and a mark is set only when
  none loaded since. A registration that ends keeps its count of changes in
  the session, as its section stays saved. Open: an edit to a parameter made
  at run time doesn't count.
- **Program numbers.** Each factory preset has a MIDI program: a bank of 14
  bits and a program from 0 to 127. By default the preset at place `i` of the
  list has program `i % 128` in bank `i / 128`, and `Preset::with_program`
  sets another. With Program Change on, a plugin with a MIDI-CI identity
  lists each preset in MIDI-CI's ProgramList by default, with its name as
  `title`, its bank's two halves and its program as `bankPC`, and its
  category as `category`, and ChannelList names the current one (D157).
- **Program Change.** MIDI Program Change loads a factory preset only in a
  plugin that turns it on with `Presets::with_program_change`, as MIDI-CI is
  opt-in. In the formats whose host passes MIDI, the engine reads each block's
  Program Change messages on the audio thread and keeps the last, without
  allocating. A message that names a bank selects it for its group and
  channel. One that names none, a MIDI 1.0 Program Change without bank
  select or a MIDI 2.0 one whose bank-valid bit is clear, stays in the bank
  that its channel selected last, or bank 0, as the UMP specification says.
  The next tick finds the program among the plugin's programs and selects it
  through `Plugin::select_program`, whose default loads the factory preset
  of that number (D157), and the processor still gets the message. The
  current program's preset isn't loaded again while it is in effect, as in
  VST3's program list, so what the player changed in it stays when a DAW
  sends a track's Program Change at each start of playback. A host's load,
  or its choice of a factory preset, that comes before that tick is newer, so
  the Program Change then selects nothing.

  An offline render runs ahead of the ticks, so in VST3 and Audio Units its
  block with a Program Change returns once the preset has loaded, and the next
  block plays it (the owner's choice, 2026-12-25). A render on a thread of its
  own waits for the tick, up to a second. Past that no later block waits until
  a tick comes, since the host's main thread may be waiting for the render. A
  render on the main thread, where no tick can come until the block returns,
  runs the plugin's part of a tick itself and leaves telling the host to the
  next one, because the host may hold a lock around the block. A block in real
  time never waits.

  VST3 has no Program Change event of its own, but a legacy controller
  event (`kCtrlProgramChange`) carries one, which hosts built on JUCE send and
  which reaches the engine like any MIDI. A VST3 host may also route Program
  Change to the program parameter below.
- **VST3.** The component implements `IUnitInfo` with one unit, the root, and
  for a plugin with two or more factory presets one program list, "Factory
  Presets", whose id is the program parameter's. A plugin with one has nothing
  to choose, so it has neither, as a step count of 0 would read as a
  continuous parameter. The program parameter, "Program", has
  `kIsProgramChange` and `kIsList`, a step for each preset, and the root unit.
  It can't be automated, as the SDK's example and the parameter page of
  Steinberg's documentation say, and it isn't hidden. Its id, `0x7FFF_FFFF`,
  is the last of the reserved range (D22), so no parameter's hash takes it.
  The parameter shows the factory preset in effect, which is the current
  preset, modified or not, when that is a factory preset, found by its name,
  so a newer list that inserts presets shows it at its new place. While none
  is in effect, before any preset loads and while a user's preset is current,
  it shows the place of the factory preset loaded last, as the saved block
  records it. A host's `setParamNormalized` of it loads the factory preset at
  that place, on the UI thread, unless it is the one in effect, as JUCE
  guards, so while none is in effect any choice loads. The first program that
  a host sets after its `setState` loads nothing, as clap-wrapper adopts it,
  because a host may send back the value that it stored with the project,
  which would replace the state that it just restored. One owner chose on
  2026-12-25 that this ends after 60 ticks with blocks playing, about a
  second. With no end, the user's first choice after a project opens loaded
  nothing, however late it came, in a host that sends no value back, as JUCE's
  hosting sends none. Ticks with no block playing don't count, because a host
  may take long to open the rest of a project: Ardour sends a MIDI track's
  program with the first block after the whole session has loaded. A choice
  within that second still loads nothing, and a host that sends its value back
  later replaces the state. Where the plugin doesn't tick, the first choice
  still loads nothing, however late it comes: in a host that renders with no
  message loop, and on Linux in one that passes its run loop only with a window.
  The alternatives were no end, as clap-wrapper has none, and adopting only a
  value equal to the place that the block recorded, which a host that stored the
  value that it set rather than the one that it read gets wrong, as Qtractor
  does. A preset that doesn't load answers `kResultFalse`. The processor ignores
  its queue in `process`, as JUCE's, iPlug2's and DPF's wrappers do, so nothing
  runs on the audio thread for it. A choice taken as sent back that isn't the
  program that the plugin shows asks the host to read the values again, because
  its list then shows a program that isn't playing. After a preset load, the
  next tick calls
  `restartComponent(kParamValuesChanged)`, so the host reads the parameters
  and the program again, and after one that the host didn't choose, from the
  page or the plugin's code, or a save or rename of the current user's
  preset, `setDirty`, so the host counts its project as changed.
  `getUnitByBus` returns the root unit for every event input, which Cubase
  needs before it routes Program Change to the program parameter, only for a
  plugin that turned Program Change on and whose factory presets each have
  the program of their place in bank 0. A host that routes Program Change
  then sets the parameter to the place, which loads the preset that the
  engine's own Program Change would, and a plugin whose programs differ gets
  Program Change on its event inputs alone. `getProgramInfo`,
  `hasProgramPitchNames` and `setUnitProgramData` return `kResultFalse`.
  Hapto writes and reads no `.vstpreset` file itself, because a host makes
  one from the component's state and loads it through `setState`, which works
  already.
- **Audio Units.** The component lists the factory presets in
  `kAudioUnitProperty_FactoryPresets`, as `AUPreset`s numbered by their place.
  The presets are made once for each plugin in the process and never freed,
  so an array that a host keeps after it closes the instance still points at
  live presets. Each read returns a new array, which holds pointers to them
  and retains nothing, with a reference that the host releases, as
  AudioUnitProperties.h asks. A host's set of
  `kAudioUnitProperty_PresentPreset` with a number from 0 loads that preset,
  on the thread that sets it, which may be any but the audio thread, as a
  load. The present preset is the one that the host set last, or that the
  class info that it restored last named, as Apple's base classes keep it.
  After a preset that loads from the page or MIDI, or a save or rename of the
  current user's preset, the current preset is the present one instead, a
  factory preset by its number and name and one of the user's by its name and
  -1, and the next tick notifies the present preset's listeners. After one
  that the host didn't choose, the tick also notifies the class info's, so
  the host counts its project as changed. A component without factory
  presets has no such property. A host saves and loads `.aupreset` files
  itself through the class info, which works already.
- **The C interface and the standalone app.** The C interface gets nothing yet.
  The JUCE adapter could later map `getNumPrograms`, `getProgramName` and
  `setCurrentProgram` onto new calls. The standalone app shows the page, so
  the page's hook works there as in a host, and the app adds no preset menu of
  its own.
- **User presets.** The user's own presets live in a folder named `presets`
  in the plugin's data folder (D103), one file each, `<name>.json`, which holds
  the saved block without Hapto's own section. `PresetLibrary`, which the
  plugin's parts and the editor's parts give, lists them after the factory
  presets, sorted by name without regard to case. It loads, saves, renames and
  deletes them. A save writes a temporary file of a name of its own in the
  folder, flushes it to the disk and renames it over the old one, so a crash
  never leaves half a preset, and two instances that save one name at once
  each write a whole file. A save over a name that a preset has already,
  whatever its case, replaces that preset, the one of exactly that name first,
  and takes the new spelling. A request takes the preset of exactly its name
  first, and else one in another case, as a folder where case matters may
  hold both. A rename onto another preset's name is refused as taken, and so
  is one onto a file that the list doesn't show, such as `<name>.JSON`, or
  that the file system holds the same as the new name though `to_lowercase`
  doesn't, as NTFS does with final sigma and APFS with another normal form. A
  name is refused when it can't be a file name on every system: empty,
  longer than 100 characters or 200 bytes of UTF-8, holding
  `\ / : * ? " < > |` or a control character, starting or ending with a space
  or a dot, or a device name that Windows reserves, such as `CON`, `COM0`,
  `LPT¹` or `CONIN$`. A file holds each parameter's value as the shortest
  number that loads as the same `f32`, for a person to read. A user preset
  from an older schema loads through the migration, as a factory one does.
  `PresetLibrary::set_folder` keeps them elsewhere, as a test does, or a
  plugin that keeps its presets in the user's documents. The library reads
  the folder when a page asks for the list, after each change that it makes,
  and after a request for a preset that isn't there, so a preset that another
  instance saves shows at the page's next start, and one that it deleted
  goes at the next request for it.
- **The page's hook.** `usePresets()` returns the presets, the current one,
  whether it is modified, and `load`, `saveAs`, `rename` and `remove`, each of
  which returns a promise. The snapshot carries the presets' state for a
  plugin that has presets, and `NativeMessage::Presets` carries it again after
  each change. `PageMessage::LoadPreset`, `SavePreset`, `RenamePreset` and
  `DeletePreset` carry a call number, as `invoke` does, and the native side
  answers each with a `Reply` at its next tick, after the new state. A request
  runs at once, inside the page's message, because a load runs none of the
  plugin's code but its migration. A refusal's reply carries a reason
  (`notFound`, `badName`, `taken` and the rest) beside its message, which
  holds the whole chain of causes, and the page's promise rejects with a
  `CallError` whose `reason` says it. The dispatcher reaches the plugin's
  presets through `PresetAccess`, which `hapto-webview` gives it from the
  editor's parts. The bridge generates their TypeScript types, the protocol's
  version is 9, and the bindings export `usePresets` for a plugin with
  presets.
- **CLAP.** When the CLAP exporter is built, a preset discovery factory's
  provider declares one location of kind `PLUGIN` for the factory presets,
  flagged as factory content, with each preset's name as its load key, and
  one location of kind `FILE` for the user's folder, flagged as user content,
  with a `json` file type. A category becomes a feature and an author a
  creator. The `preset-load` extension's `from_location` loads through the
  same path, and the plugin then calls the host's `loaded`.

What the wider community does, which this design follows or departs from:

- JUCE's VST3 wrapper offers an `IUnitInfo` program list named "Factory
  Presets" whenever a plugin has a program, and adds a program parameter with
  `kIsProgramChange` when it has more than one. That parameter is
  `kCanAutomate` too. Since 6.0.8 it calls `setCurrentProgram` from the
  controller's `setParamNormalized`, no longer from `process`, and only when
  the value names another program than the current one. Its AU wrapper lists
  the programs as factory presets. JUCE has no user presets and no preset
  files of its own.
- Surge, built on JUCE, met the same menu that names a preset that choosing
  then can't load (its pull request 8640, November 2026), and added a program
  slot that a host can't send, which the menu shows while no factory preset
  is in effect.
- clap-wrapper guards the program parameter as JUCE does, and adopts the
  first value that a host sets after `setState` as the program in effect
  without loading it, so a host's stored value can't replace a restored
  project.
- iPlug2 keeps factory presets as parameter values or chunks, lists them in an
  AU's factory presets, and offers a VST3 program list only when a plugin
  defines `VST3_PRESET_LIST`. Its processor ignores the program parameter.
- DPF's programs carry state as well as parameters. Its VST3 program parameter
  is hidden and loads the program on the UI thread, and it publishes no
  `IUnitInfo`.
- nih-plug has no program list and no presets, and leaves preset management to
  the plugin.
- CLAP's preset discovery describes presets compiled into the plugin and files
  in folders, with factory and user flags, creators and features.
- Hosts write `.vstpreset` and `.aupreset` files themselves from the plugin's
  state, so a plugin with a correct state needs nothing more for them.

To confirm, the choices made beyond the owners':

- a preset is the whole saved block, its sections included. The alternative
  was the parameters alone, as iPlug2's simplest presets are, which leaves out
  a loaded sample's path.
- the bypass and MIDI learn kept by every preset load, and other kept state
  named by key. The alternatives were keeping nothing, as JUCE's programs do
  unless the plugin writes it, or a flag on each parameter's declaration and
  each section's registration, which would change the core crates.
- `Plugin::PRESETS` as a `Presets` value that holds the list and its options,
  as `COMMANDS` and `VALUES` are. The alternatives were a slice of `Preset`s
  with the options in other constants, as the card's sketch had it, a method
  that returns the list, or a macro that reads the `presets` folder while
  compiling.
- the category and the author as one string each. The alternative was a list
  of categories, as MIDI-CI's ProgramList and CLAP's features take.
- `check_presets` as a function that a test calls. The alternatives were a
  check when each instance is made, which parses every preset in every host's
  scan, a check in debug builds alone, and a macro that parses the files
  while compiling and can't run the migration.
- the current preset, modified and the program kept in a section of Hapto's
  own, `haptoPreset`. The alternatives were a top-level key of the block,
  which would change the frame (D84), and nothing saved, so a project would
  open with no preset named.
- modified counted from a listed parameter's value and a section's reported
  change, and kept until the next preset load or save. The alternatives were
  counting every write, as most JUCE plugins' listeners do, comparing whole
  saved blocks, which is slow for a large state, and clearing modified when
  every value goes back, which a section's change can't follow.
- each preset's program by its place in the list unless it sets one, with
  14-bit banks. The alternative was only the place, which leaves a preset no
  stable number when the list changes.
- MIDI Program Change off until a plugin turns it on, and the processor still
  given the message. The alternatives were on for every plugin with presets,
  and the message taken out of the block once it loads a preset.
- a Program Change of the current program loading nothing while its factory
  preset is in effect, though the player changed it. The alternative was loading
  it again, which brings the untouched preset back but undoes the player's
  changes at each start of playback, and a preset load clears undo.
- an offline render that waits for a Program Change's preset. The alternatives
  were naming the limit in the docs, under which a bounce played whole notes on
  the old preset that the same track played right in real time, and loading the
  preset on the audio thread, which allocates and runs the plugin's own code
  there. Open: the C interface has no way to say that its host renders offline.
- Program Change read on every channel and group of the plugin. The
  alternative was the first channel alone, or a channel per program list, as
  a multitimbral plugin needs.
- VST3's program parameter loaded from `setParamNormalized` alone, and its
  queue in `process` ignored. The alternative was a request from `process` to
  the next tick, which would load a stale value that a host sends with every
  block, as clap-wrapper's source says that Cubase does.
- the program parameter showing the factory preset in effect by its name,
  modified or not, and while none is, the place of the factory preset loaded
  last, with any choice loading then and a choice of the preset in effect
  loading nothing. The alternatives were Surge's extra slot that a host can't
  send, which shows "no preset" honestly but adds an entry to every host's
  menu, JUCE's guard against the place shown, which leaves a fresh instance
  and a user's preset with a menu entry that loads nothing, iPlug2's and
  DPF's load at every set, which a host that sends the value back replaces a
  project with, and a modified factory preset that the same choice reloads.
- the host told that its project changed (`setDirty` in VST3, the class
  info's listeners in Audio Units) after a preset that the page or the
  plugin's code loaded, and after a save or rename of the current user's
  preset, but not after one that the host chose through its menu, its present
  preset or MIDI Program Change. The alternatives were JUCE's
  `performEdit` of the program parameter, which some hosts record as
  automation, and telling after MIDI Program Change too, which marks a
  project changed at every playback of a track that sends it.
- the program parameter not hidden and not automatable, with id `0x7FFF_FFFF`.
  The alternatives were a hidden one, as DPF's is, and JUCE's id, `'prst'`,
  which a parameter's hash could take.
- `getUnitByBus` answered for every event input, only for a plugin with
  Program Change on whose presets each have the program of their place in
  bank 0, so that a host's routed Program Change and the engine's load the
  same preset. The alternatives were answering for every plugin with Program
  Change on, where `with_program` and banks then disagree with what Cubase
  loads, and never answering, which leaves Program Change to the event path
  in every host. Open: whether Cubase routes a Program Change to the program
  parameter through `setParamNormalized` or only through the process queue,
  which Hapto ignores; docs/testing.md's hand check decides it.
- `IUnitInfo` offered by every plugin, with no program list for one without
  presets, as JUCE does. The alternative was offering it only to a plugin
  with presets, which the bindings' fixed list of interfaces doesn't allow.
- no `.vstpreset` or `.aupreset` written or read by Hapto. The alternative was
  writing them for the factory presets, as Cubase's browser shows installed
  files, which `cargo hapto` could do when it installs a bundle.
- a plugin with one factory preset given no program list and no program
  parameter in VST3, as JUCE gives none a program parameter
- Audio Units' factory presets made once for each plugin in the process and
  never freed, numbered by their place. The alternative was storage that each
  instance frees, which an array that a host kept after closing the instance
  would point into, as JUCE's and DPF's do.
- the present preset as the host set it or the class info named it last,
  unless a preset loaded since from the page or MIDI, as Apple's base classes
  keep it and JUCE updates it. The alternative was the instance's current
  preset whenever it is a factory one, which would report the factory preset
  after the host named a preset of its own.
- a page's request about a preset run at once inside the page's message. The
  alternative was waiting for the plugin's tick, as a command does.
- the user's presets in `presets` in the plugin's data folder, as JSON files
  named after the presets. The alternative was the user's documents folder,
  as FabFilter, u-he on Windows, Surge and Vital keep theirs, which a user
  finds and backs up more easily.
- a user preset's file without Hapto's own section, and with the kept state,
  which a load replaces
- a save over a preset of the same name, in any case, replacing it, and a
  rename onto another's name refused
- a name refused when it can't be a file name on every system, rather than
  escaped
- the folder read when a page asks for the list and after the library's own
  changes, not watched
- one message for each of the page's four requests, answered through `Reply`,
  and the state in the snapshot and in a message of its own. The alternative
  was commands that Hapto adds to the plugin's own, which would put Hapto's
  names among the plugin's.
- the C interface and the standalone app given no preset menu of their own yet
- a preset load clearing undo, as any load does. The alternative was a load
  as one step that undo takes back, which D108's history would need to record
  a whole block for.
- VST3's `getProgramInfo` returning no attributes, so a VST3 host sees no
  preset's category. The alternative was the category as
  `PresetAttributes::kInstrument` or a style attribute, which hosts read
  differently.
- a factory preset that doesn't load reported once for each instance, as a
  host's refused block is (D66). The alternative was a line for each refusal.
- a load or a save capturing what changed since the last tick first. The
  alternative was running the page's requests at the next tick, as a command
  runs, which reads the state after the tick's captures but answers a tick
  later.
- the compile-time check of names and programs, with its table of 8,192
  slots, for lists of up to 4,096 presets. The alternative was a pairwise
  check of every list, which takes more steps than the compiler allows a
  constant for a list of a few hundred presets.
- `check_presets` refusing a kept key that names nothing that a new instance
  saves and nothing in a factory preset. A section that a plugin registers
  only later, and that no factory preset holds, fails it.
- each refusal of a preset request carrying a reason in `CallResult::Err`.
  The alternative was a reply message of the presets' own.
- a user's preset's numbers written as the shortest number that loads as the
  same `f32`. The alternative was the exact double that a host's save writes.
- a file that the list doesn't show, such as `<name>.JSON`, left unlisted, and
  a rename onto it refused. The alternative was listing `.json` files in any
  case, which on Linux names a file that the library's own path doesn't
  reach.
- temporary files that a crash leaves kept in the folder, which the list
  skips. The alternative was removing old ones at each list, which could
  remove another instance's file that it is still writing.

Open, recorded rather than built:

- factory presets made at run time. JUCE, iPlug2 and DPF build their lists at
  run time. Hapto's list is a constant, so the compile-time check, the
  VST3 and Audio Units lists and a host's scan read it without making an
  instance. A method that returns the list would need an instance, or a
  cache filled by the first one.
- a second, read-only folder of presets that an installer fills, beside the
  user's own.
- importing a preset from a path or from bytes, which would keep the bypass
  and learn as a load does.
- categories for the user's presets, which only factory presets have.
- `with_author`, which nothing shows yet: CLAP's preset discovery would.
- many presets meaning many `include_str!` lines. A macro that reads the
  `presets` folder while compiling would list them.
- VST3 needs two or more factory presets for a program list, so
  `with_program_change` with one preset reaches a VST3 host only through the
  event path. The `Presets::with_program_change` docs say so.
- one kept key keeps a parameter, a run-time path and a section of that name
  together, which a plugin can't tell apart.
- a preset's load writes the instance's block as text and parses it again to
  take the kept state from it, which a large block makes slow.

**Alternatives.** Leaving presets to each plugin, as JUCE and nih-plug do, keeps
the framework small, but every synth then builds the same list, the same
program parameter and the same folder of files, and gets the hosts' rules
wrong in its own way. Parameters alone would be simpler to diff and merge, but a
preset of a sampler or a synth with a wavetable needs its files' paths. Writing
`.vstpreset` and `.aupreset` files would show factory presets in Cubase's and
Logic's own browsers, but each host reads them from a folder that an installer
fills, so it belongs with `cargo hapto`'s install, later.

[History](decision-history.md#d160-factory-presets-and-the-hosts-program-list)

### D161. A plugin's own files

**Question and C++ Seam.** How does a plugin find the files that ship with it,
such as samples or an impulse response? (D105, D109, D123) In a host,
`std::env::current_exe` returns the host's program, so a plugin that looks
beside it finds the host's files. JUCE's `File::getSpecialLocation` returns
the plugin's module as `currentExecutableFile`, and a plugin walks to its
bundle from there.

**Rust.** Two functions of `hapto-host`, `module_file` and `resources_folder`.

`module_file` returns the path of the file that holds the plugin's code. Hapto
finds it from the address of one of its own functions, as it finds the module
that it keeps loaded (D105): with `GetModuleHandleExW` and
`GetModuleFileNameW` on Windows, in `/proc/self/maps` on Linux, and with
`dladdr` elsewhere, because dyld on macOS and Android's linker name every
module in full. In a host the file is the plugin's module. In an app and in a
test it is the program. A build for the C interface is linked into the
adapter's module, so the path is that module's.

- **On Linux.** `dladdr` returns the loader's own name for a module, and
  glibc and musl name a library by the path that it was loaded with. A host
  may give that path relative to its working directory, as the VST3 SDK's
  hosting code does. A library that the loader found through an empty entry
  of its search path has a name with no folder, and so has a program that a
  shell found on the `PATH`, so the name alone can't say which of the two it
  is. `/proc/self/maps` is the kernel's list of the process's mappings, with
  the full path of the file behind each one and every link in it followed.
  Hapto returns the path of the mapping that holds its own code. A file that
  was removed or replaced after the module was loaded keeps the path that it
  was loaded from. A process with no `/proc` gets an error.
- **No loader.** A build with no exporter that a host loads is always part of
  a program, and miri runs no loader. Both return `std::env::current_exe`.

`resources_folder` returns the folder for the files that ship with the plugin:

- **In a bundle.** The bundle's `Contents/Resources`. A module is in a bundle
  when it is two folders below a folder named `Contents`, in any case of the
  name. `cargo hapto build` lays out a VST3 bundle that way on every system
  (D109) and an Audio Units component on macOS (D123), and a macOS app keeps
  its program that way.
- **Anywhere else.** The folder that the module is in. That is the program's
  folder for an app outside a bundle, which is the app that `cargo hapto dev`
  runs and the one that `cargo hapto build` lays out on Windows and Linux
  (D162), and for a test. For a VST3 plugin installed as a single file it is
  the folder that every such plugin shares.

Neither function checks that a file or a folder is there. A plugin that finds
no file there falls back as its author chooses, such as to its data folder.

The files get there through the manifest. `[package.metadata.hapto]` takes
`resources`, a list of files and folders, each a path from the crate's folder.
`cargo hapto build` copies each into `Contents/Resources` of the VST3 bundle
and of the Audio Units component under its own last name, a file as that file
and a folder with all that it holds. It copies them before it signs a macOS
bundle, so the signature covers them. A path that is not there fails the
command before it builds anything, and so do two paths that would take one
name and a path that ends in no name, as the crate's own folder and the one
above it do. A listed folder that holds the folder it is copied into, as one
above the crate can, fails the copy, and so does a link inside a listed folder
that leads to a folder. The command lays the bundle out afresh, and
`--install` makes the installed bundle match the built one, so a file that is
no longer listed is gone from both, and so is a file put there by hand. A copy
keeps its file's permissions, a script's executable bit among them, and its
owner can always write it, so the next install can copy over a file that was
read-only. `manifest_info!` checks that the key is an array of paths and reads
nothing from it.

`cargo hapto dev` copies the same files beside the app that it runs. That app
is a copy of the build in the session's own folder below `target/hapto`, and
not Cargo's `target/debug`, so no resource lands on a folder of Cargo's. The
files are copied once, as the command starts, and what an earlier session left
there is cleared first.

The VST3 SDK gives two names in a bundle's `Contents/Resources` a meaning of
its own. A host reads `moduleinfo.json` there in place of loading the module
to list its classes, and `Snapshots` holds the plugin's pictures. The command
refuses neither name.

Every exporter that a host loads now depends on `libc` on macOS too, for
`dladdr`, where before only the VST3 exporter and the C interface did, and
only on Linux.

To confirm, each chosen in the implementation:

- Two functions, and no value that stands for the bundle.
- `module_file` is public, though only `resources_folder` has a caller today.
  It is what a plugin needs for a layout that the rule doesn't cover.
- A module in no bundle, a test's among them, gets the folder that it is in,
  and no error.
- A VST3 plugin installed as a single file gets the folder that it shares.
- On Linux the path comes from `/proc/self/maps` and not from the loader,
  and a process with no `/proc` gets an error.
- A folder named `Contents` is matched in any case.
- `resources` lists files and folders and takes no pattern, and no feature
  chooses among them.
- Each resource goes in under its own last name, whatever folder it is
  listed from, so the bundle's layout doesn't follow the repository's. Chosen
  by one owner on 2026-12-17, over a place that keeps the listed path.
- Each build copies the files, and links none.
- The app that `cargo hapto dev` runs gets the files themselves beside it,
  in no folder of their own, and a change to one, or to the list, shows when
  the command starts again.

Open: no test calls either function inside a module that a host loaded, on
any system, because no test in the repository loads a built module. By hand
on Windows and on Linux, a module that another program loaded named its own
file and, from a bundle's layout, the bundle's `Contents/Resources`. Nothing
has run in a loaded module on macOS or Android.

Open: on Linux, a path that holds a line break comes back with `\012` in its
place, as the kernel writes it.

Open: a module two folders below any folder named `Contents` is taken as a
bundle's. An app that a user puts at `Contents/<name>/`, as the app's folder
on Windows and Linux can be (D162), looks for its resources in
`Contents/Resources`.

Open: a test and a program that `cargo run` starts find no resource, because
nothing copies one beside them. A test reads the file from the crate, through
`env!("CARGO_MANIFEST_DIR")`.

Open: whether a large sample pack belongs in the bundle or in a folder that an
installer fills. Each build copies every listed file into each bundle, and
`--install` copies them again.

Open: no build has signed a macOS bundle that holds resources.

**Alternatives.** One function could return a `Bundle` value with a path and a
`resources` method. But a module in no bundle has no bundle's path, so the
value would hold an `Option` for a path that no plugin has asked for, and the
folder would cost every caller a second call. An error for a module in no
bundle would give an app on Windows, a test and a doc example a case to
handle, and each would handle it as it handles a missing file, which the
folder beside the program already gives it. The system could name the bundle,
as `CFBundle` does on macOS, but only there, so the rule on the path would
stay for Windows and Linux, and one rule for every system is tested on every
system. A single-file VST3 plugin could get an error, because its folder is
shared. But `cargo hapto` installs only bundles, and a single file that looks
in the shared folder may find another plugin's file of the same name, which is
the cost of this choice. On Linux `dladdr` could name the module, as it does
on macOS. But its answer needs a rule for a relative name and a rule for a
name with no folder, and each rule that was tried gave some module the host's
program, or a path that depends on a working directory that may have changed.
Each resource could keep its listed path in the bundle, with each `..` as a
folder named `_up_`, and a function could find it by the same path. That is
the rule of Tauri's list of resources and of cargo-bundle, which Tauri's
bundler began as a fork of. It refuses no list, and the manifest and the code
then hold one string. But a file's place in the bundle then follows how deep
its crate sits in the repository, so two plugins ship one shared file at two
places and a crate that both use has no one path for it. The command and
`hapto-host` would each hold the rule, and a command installed once lays out
plugins built on any version of `hapto-host`, so the rule could change only in
both at once.
No tool for audio plugins that was read keeps a listed path: the VST3 SDK's
own helper keeps a file's name, and JUCE and clap-wrapper copy a folder whole.
The files could be linked into the bundle while a plugin is developed, to save
the copy, but a link in an installed bundle points back into the checkout.

Open: two files of one name can't both be listed, though listing the folder
above them ships both. A table that gives an entry a place of its own in the
bundle would lift that, as Tauri's and cargo-packager's second forms do, and
it can join the list without changing a manifest that works today. No plugin
has asked for it, or for patterns such as `impulses/*.wav`.

Open: a second `cargo hapto dev` of one plugin clears the resources that the
first session's app is still reading.

[History](decision-history.md#d161-a-plugins-own-files)

### D162. The app that ships

**Question and C++ Seam.** What does one `cargo hapto build` make, and how does
a plugin's standalone app reach a customer? (D109, D123, D161) The command laid
out the plugin's bundles alone. The app was the bare program in Cargo's target
folder, with no resources beside it and no app bundle on macOS. A JUCE project
lists its formats in CMake, `Standalone` among them. Each is a target of its
own, and a build makes all of them or the one that it names.

**Rust.** The manifest declares what the crate ships, and the command line
narrows one run.

- **The plugin's formats.** The crate's default features declare them, as
  before: `vst3` and `au` in a new crate. They decide what the module exports.
  The command lays out the VST3 bundle for every crate, and on macOS the
  component when the module records one (D109, D123).
- **The app.** `standalone = true` in `[package.metadata.hapto]` declares that
  the app ships. The crate's standalone binary can't say so, because every
  crate has one for `cargo hapto dev`. A new crate leaves the key out.
  `manifest_info!` checks that the key is `true` or `false` and reads nothing
  from it.
- **A plain build.** `cargo hapto build` lays out everything that the crate
  declares, for the system that it runs on.
- **A narrowed build.** `--format` names the outputs that one run lays out:
  `vst3`, `au` and `standalone`, each given on its own or in a list with
  commas. A run narrowed to the app lays out no bundle and runs no module build
  of its own, and a run narrowed to the bundles builds no app. `--install`
  copies the bundles that the run laid out.

`cargo hapto validate` builds the plugin's bundles and no app, because the
validators take the bundles.

The app is the crate's standalone binary, built with the crate's default
features and `standalone`, in release or with `--debug` in debug. `cargo hapto
dev` adds a feature for its keyboard's window, and the app that ships has none
of it. It is a second build beside the module's, and Cargo builds the plugin's
own crate again for each of the two, because they differ in the crate's
features. On the Gain example on Windows, a build took 4 seconds for the module
and 24 more for the app, after a change of one line, and the same again with no
change at all. Every plain build of a crate that ships its app costs that,
which is why a run can be narrowed. The app takes the plugin's name, as the
bundles do, and not the binary's.

- **On Windows and Linux.** The app is the folder `target/bundle/<name>/`,
  which holds the program, `<name>.exe` or `<name>`, with the plugin's
  resources beside it. That is where `resources_folder` looks from a program in
  no bundle (D161). On Linux the page's helper goes beside the program too, as
  it goes beside a module (D109). A resource that would take the program's name
  or the helper's fails the command before it builds anything.
- **On macOS.** The app is `target/bundle/<name>.app`. Its program is one
  universal file in `Contents/MacOS`, joined from a build for each kind of Mac
  as the module is, and its resources are in `Contents/Resources`. Its
  `Info.plist` has the keys of the plugin's bundles, with the package type of
  an application and `NSHighResolutionCapable`. The bundle's identifier is the
  plugin's id, which the VST3 bundle and the component have too. The command
  signs the app ad hoc after the resources are in, so the signature covers
  them.

The app is put together aside and moved into `target/bundle/` once it is whole,
as a bundle is, so a failed step leaves the earlier app there. The earlier one
is renamed out of `target/bundle/` before the new one moves in, and removed
after. Windows removes no program that is running, and a removal that stopped
at the program would leave half an app, but it renames the folder that holds
one. So on Windows a build replaces an app that is running, and a later build
removes what the program ran from, once the program has ended. Windows refuses
the rename while a program has the app's folder as its working folder or holds
one of its files open. The build then fails, after it has built everything,
says what to quit, and leaves the earlier app as it was. A bundle moves in the
same way, and an app that the manifest no longer ships is removed the same way.
No install copies the app, and an install with a run narrowed to the app alone
fails before anything is built.

Chosen by one owner on 2026-12-17: the manifest declares and the command line
narrows, the key is `standalone = true`, a plain build makes everything
declared, and a format that the crate doesn't declare is an error. To confirm,
each chosen in the implementation:

- `--format` takes a list, and names the app `standalone`, as the crate's
  feature and the manifest's key do.
- The app's layout on Windows and Linux is Hapto's own: a folder named for the
  plugin. No bundler that was read lays out a plain folder there.
- The app's identifier on macOS is the plugin's id, with no suffix, and its
  oldest macOS is the bundles'.
- The app's `Info.plist` has no `NSMicrophoneUsageDescription`, because the app
  opens no audio input.
- The app is universal and signed ad hoc, as the bundles are.
- `--format au` on a crate that exports no Audio Unit fails after the build,
  and not before it.
- A plain build removes an app that the manifest no longer ships.
- `cargo hapto validate` builds no app.
- An install with a run narrowed to the app alone is an error, and not a run
  that installs nothing.
- `--format` refuses `standalone` for a crate whose manifest ships no app, and
  `au` off macOS, and never `vst3`, because the command lays out a VST3 bundle
  for every crate.

Open: the command lays out a VST3 bundle whether or not the module exports
VST3. A crate without the `vst3` feature gets a bundle that no host loads.

Open: on Windows the app is a console program, so a console window opens with
it.

Open: the app has no icon, no installer and no disk image, and its signature on
macOS is ad hoc, which is enough for the Mac that built it and not for a
download. The bundles' signature is the same.

Open: an app that opens an audio input needs the usage text that macOS shows
when it asks for the microphone. The app opens none today.

Open: an AUv3 is an extension that ships inside an app bundle, so it would go
into this one. None is built.

Open: no Mac has run `cargo hapto build` for an app by hand. The tests of the
macOS code run in CI alone. One lays out an app bundle with resources, has
`codesign` accept it and refuse it once a resource has changed, and starts its
program. A test of the full run builds a new crate's app on Windows, Linux and
macOS and starts its program from where it is laid out.

Open: no test covers four steps that only a whole build runs: that a plain
build removes an app that the manifest no longer ships, that a run narrowed to
the bundles builds no app, that a run narrowed to the app runs no module build
of its own, and that `validate` hands its list of outputs to the build. The
first two were run by hand on Windows and Linux.

Open: a program that still runs after its app was replaced may find the wrong
resources. On Windows it looks in the new app, because Windows still gives it
the path that it started from. On Linux it looks in the folder that its app was
moved to, which the build has removed.

Open: no test builds the app of a crate with a page on Linux, where the helper
goes beside the program. By hand it did.

Open: a resource of `cargo hapto dev`'s app can take the helper's name on
Linux, which `dev` doesn't refuse.

**Alternatives.** A flag could build the app, so that a plain build stays the
bundles alone. But then each release's command line would say what ships, and a
script that left the flag out would ship no app. Every build could make the app
whenever the crate has the binary, as nih-plug's bundler does for a package
with a binary. But every Hapto crate has it, so every build would pay for the
second build. The manifest could list the formats, `vst3` and `au` among them.
But the crate's features already say which formats its module exports, and a
list beside them could disagree with them. The app could be a default feature.
But `standalone` links the app's crate, which the module never links. The app
could build into a target folder of its own, so that neither build makes Cargo
build the plugin's crate again. But that folder would hold a second build of
every dependency. On Windows and Linux the program could stay in Cargo's
`target/release` with the resources copied beside it, where Tauri's build
script puts them. But that folder holds Cargo's own folders, `deps` and `build`
among them, and a resource of the same name would land on one. An install could
copy the app to the system's folder for applications. But an app that ships
goes out through an installer or a disk image, and the command's install serves
a host's scan.

### D163. Where the engine keeps a processor

**Question and C++ Seam.** Where does the engine keep a plugin's processor while
the plugin is active, so that a large processor doesn't overflow the stack of
the thread that activates it? (D58, D59, D73) The C++ Seam's processor was
JUCE's `AudioProcessor`, which the plugin's factory makes with `new`, so it
lived on the heap, and a JUCE author expects a large one to work.

**Rust.** The engine keeps the processor in a `Box` from the plugin's `activate`
until its `deactivate`. The trait is unchanged, so `Plugin::activate` still
returns the processor by value, and `Plugin::deactivate` still takes it by
value.

- **Into the box.** A function of its own calls the plugin's `activate` and
  moves the processor into a new box. The processor is on the stack there once,
  because `activate` returns it by value.
- **The activation.** The activation's state for the audio thread holds the box.
  So installing that state in the audio slot, taking back the state that it
  replaces, and taking it out of the slot at a deactivation each move a pointer,
  whatever the processor's size.
- **Back to the plugin.** Another function of its own moves the processor out of
  its box into `deactivate`, and then frees the box, on the main thread. The
  processor is on the stack there once, because `deactivate` takes it by value.
  A release that leaks the plugin drops the processor in its box without handing
  it back, as it dropped the processor before (D59). A panic in the plugin's
  `deactivate` frees the box as it unwinds, and the processor drops once. At a
  deactivation, the exporter's guard counts it as a fault and answers the host
  as for any panic. At an activation while active, the engine counts it itself,
  and the activation goes on to build the new processor (D73).
- **`#[inline(never)]`.** Both functions are marked `#[inline(never)]`, so a
  copy of the processor in either is in a frame of its own, which is freed when
  the function returns, however the code around them changes. Neither mark is
  needed with today's code. LLVM doesn't inline `Active::new` into
  `Engine::activate`, and an activation while active hands the old processor
  back inside the engine's guard, whose closure has a frame of its own. Without
  both that guard and the hand-back's mark, the hand-back is inlined into
  `Engine::activate`, whose frame then holds room for a copy throughout the
  activation, under the copy that the box's function makes, and the test
  overflows in an optimised build.
- **The audio thread.** A block follows one more pointer to reach the processor.
  Nothing on the audio thread allocates or frees the box, and the audio slot's
  hand-off is unchanged.
- **The plugin's own struct.** The engine keeps it in a box too, for the
  engine's whole life. A function of its own, marked `#[inline(never)]`, calls
  `Plugin::new` and moves the plugin into the box, and the engine is then built
  around the pointer. So a plugin's struct is on the stack there once in an
  optimised build, as when plain Rust makes a `Box` of it. The engine used to
  hold the struct itself, and each part that it was built into copied it once
  more.

`Plugin::activate` tells authors to keep a large array in a `Box` or a `Vec`,
because the plugin's own code may still copy the processor on the stack as it
builds and returns it.

A test activates a plugin whose processor is 1 MiB through VST3, the C
interface, the standalone app and, on macOS, Audio Units, on a thread whose
stack is two and a half processors in a debug build and one and a half in an
optimised one. An activation needs about two processors' worth of stack in a
debug build and one in an optimised build, so one more copy of the processor at
once overflows it. The Linux lane's release step runs it on every pull request,
because a debug build inlines nothing and so can't show a lost
`#[inline(never)]`. The test has a binary of its own, because a stack overflow
ends the process. A second test, run the same way, makes a plugin whose own
struct is 1 MiB, on a stack of three and a half of it in a debug build and one
and a half in an optimised one.

To confirm, chosen by one owner:

- the processor kept in a box on every path that builds, moves or hands it back,
  with the trait unchanged
- a plugin's own struct, a list's element and a handoff's value that need no
  more stack in an optimised build than plain Rust does

To confirm, each chosen in the implementation:

- the processor alone in a box, and not the activation's whole state, which
  stays in the audio slot
- the box made with `Box::new` once the plugin's `activate` returns, which keeps
  one copy of the processor on the stack there
- the two functions marked `#[inline(never)]`
- the plugin's `RefCell` inside its box, so the code that borrows the plugin is
  unchanged
- the two functions in a module of their own, `engine/process/boxed.rs`, because
  `process.rs` was already past 500 lines of code
- the test's sizes, a processor of 1 MiB on a stack of two and a half processors
  in a debug build and one and a half in an optimised one, and its run in the
  Linux lane's release step (changed by the audit, from 256 KiB on a stack of 1
  MiB, which one more copy didn't overflow)
- the advice on `Plugin::activate` to keep a large array in a `Box` or a `Vec`
- a panic in the plugin's `deactivate`, as an activation while active hands back
  the processor that it replaces, counted as a fault by the engine itself, so
  the activation succeeds and reads the latency again. Before, the exporter's
  guard caught it and answered the host as refused, though the new processor was
  installed and played, which is older than the box (added by the audit, which
  found an activation answered as refused while the new processor played)

Open: a plugin's own `activate` may still hold several copies of a large
processor in its frame. Only the plugin can avoid that, by keeping its large
arrays on the heap.

**Alternatives.** The activation's whole state could be boxed in the audio slot.
But that state is built with the processor inside it, so the copies in the
function that builds it would stay, unless it were built in place with more
`unsafe` code. Boxing both the state and the processor would make a block follow
two pointers. The trait could hand the processor over boxed, with `activate`
returning `Box<Self::Processor>` or writing into memory that the engine gives
it. But that breaks every plugin, and a plugin's own code could still build the
processor on the stack. The box could be allocated before the call, with the
processor written through the box's pointer with `unsafe`, so that an optimised
build could pass the box's memory to `activate` as the place for its result. But
LLVM did that only with the release profile's fat LTO and an `activate` that
can't unwind, and a real plugin's `activate` can, so the copy stays.
`Box::write` would do the same without `unsafe`, but it copies the processor
twice more in a debug build. `Engine::activate` could be rewritten to copy an
unboxed processor fewer times. But the copies depend on how LLVM inlines, which
two unrelated changes moved, so the frames would still grow with the processor.
The activation could run on a thread with a larger stack. But `Plugin` need not
be `Send`, and its `activate` runs on the main thread, inside the host's call.

[History](decision-history.md#d163-where-the-engine-keeps-a-processor)

### D164. Where a live value is kept

**Question and C++ Seam.** Where does Hapto keep a live value, so that a large
one doesn't overflow the stack of the thread that makes, writes, ticks or reads
it? (D139, D140, D163) Not checked against the C++ Seam. JUCE 8.0.12's WebView
example keeps its spectrum in a `std::vector` and hands it on by reference, so a
JUCE author expects a large value to work.

**Rust.** On the heap, under one rule.

- **The rule.** Hapto's own code never holds a live value's `T` inline in a
  struct that it moves, and takes or returns it by value only at the calls that
  a limit bounds. A call that takes a `T` by value copies it to the heap in its
  first statement. From there the value is copied from one allocation to
  another with one `memcpy`, or lent by reference. A move in Rust is a copy
  unless the optimiser removes it, and a build without optimisation removes
  none. So a value held inline is copied once for each struct that wraps it and
  each call that passes it on, and the stack that a path needs is the value's
  size times a number that Hapto's own code sets.
- **The copies.** A live value (D140) with a writer keeps seven copies of its
  value, each of the value's full size, in an allocation of its own that the
  main thread makes. They are the value that the page reads, the resting value,
  the three buffers of the `triple_buffer`, and the writer's resting value and
  last value written. It keeps five before its first writer, and five more for
  each writer that an activation replaced and that hasn't dropped yet. The
  `triple_buffer` carries three pointers, and its swap moves none of them. The
  value that the page reads, the resting value and the tick's end of the buffer
  share one lock, with a change count beside it, in place of a `Value<T>`, whose
  write keeps many locals of the value's size.
- **By reference.** `LiveValue::from_ref` copies the resting value from a
  reference to the heap. A resting value is usually a constant, and a reference
  to a constant is a reference to static memory, so the value is never built on
  the stack. A call builds its result on the stack first, a `const fn`'s
  too. `LiveValue::with` calls a closure with the value that the last tick
  took, where it is kept, under the live value's lock. `LiveWriter::write_with`
  changes the last value written in place (D140). The page's side reads a bound
  live value with `with`.
- **By value.** `LiveValue::new` and `get`, and `LiveWriter::write`, `merge`
  and `write_max`, still take or return the value itself, which is the short
  form for a level or a few keys. Each compiles only for a value of 16 KiB or
  less. For a larger one the build fails with Hapto's own message, and the
  compiler's note names the plugin's line. The message names the three calls
  by reference, except for `merge` and `write_max`, whose message says that no
  call merges such a value yet. In a debug build the caller of each holds one
  copy of the value on the stack. `merge`'s own frame holds four more before
  its closure runs, and each of the others adds a few hundred bytes. So the
  caller and Hapto's own code put at most about 80 KiB of a value on the stack.
- **The copy to the heap.** One private function, `Heap::from_ref`, allocates a
  box for the value and copies the value's bytes into it, with `unsafe`. It is
  sound because the type is `Copy`, so its bytes are a valid value, and because
  the box is a new allocation, which the reference can't overlap. The standard
  library has no safe call that does this. `Box::new(*value)` builds the copy
  on the stack first. The calls that clone from a reference into a new box copy
  the bytes directly only for a type whose `Clone` is derived, through a marker
  that isn't public, and they cost a type with a hand-written `Clone` five
  copies on the stack in a debug build. Every later copy is a slice copy into
  an allocation that already holds a value, which is safe code and one `memcpy`
  for any `Copy` type. `hapto-params` allows `unsafe` on that one function, and
  Miri runs its tests.
- **The tick.** It reads the newest value where the buffer keeps it, or the
  resting value, compares it with the value that the page reads, and copies it
  over that one if it differs. All of that is under the live value's lock, so
  the type's `PartialEq` runs under it, and a read waits until the value's tick
  ends.
- **The derive.** `ValueFields::new` makes a live value with
  `from_ref(&T::default())`, so it also makes one that is too large for `new`.
  The default is on the stack there about twice in a debug build, once in the
  derive's frame and once inside the type's own `default`. A plugin with a
  value of megabytes makes that field itself, from a constant.
- **The audio thread.** A write loads two more pointers than with the value held
  inline, those of the writer's last value and of the buffer, and `write_max` a
  third, the resting value's. Nothing on the audio thread allocates or frees,
  and the hand-off is the same swap of one atomic.
- **Guardrails.** The style guide states the rule for code. Each crate whose
  code takes a live value has a guard test, which runs each path with a large
  value, most of them one of 1 MiB on a stack of 256 KiB, and a new public
  method of these types isn't done until the guard test calls it. `cargo xtask
  frames` builds those tests without optimisation and reads the size of each
  function's stack frame. A function whose name holds one of the tests' values
  may have room for the copies that it holds by design, times the value's size,
  and 4 KiB for its own locals. That is any function instantiated for the
  value, Hapto's or another crate's, apart from the test's own functions that
  aren't generic, which build a value on purpose. `merge` holds four copies,
  the derive one and every other function none. A function of Hapto's whose
  name holds none of the values may take 4 KiB, so a helper that is generic
  over an array's length can't hold a copy unseen. The compiler writes the
  frames only with the nightly flag `-Z emit-stack-sizes` and only into ELF
  objects, so the check builds each test for x86_64 Linux on any system and
  reads the object before it is linked. It gives every crate of the build a
  debug build's flags, with no inlining, whatever the profile or `RUSTFLAGS`
  say. The `stack frames` lane runs it on pull requests, on Linux, with the
  pinned nightly. The example scope keeps a live value of 32 KiB, made with
  `from_ref` from a static and written with `write_with`, so CI builds a large
  value into a plugin on each system and tests it through the VST3 exporter and
  the C interface, and the dev host shows one. `cargo hapto init` turns on
  Clippy's `large_stack_frames` and `large_stack_arrays` in a new crate, at 80
  KiB and 16 KiB, for the plugin's own concrete code, and the template lane
  runs Clippy on each new crate. The scope turns them on too, at the same
  limits.

Tests run each call by reference with a value of 1 MiB on a thread whose stack
is 256 KiB, in a debug build and an optimised one. They make the value and its
writers, write in place, tick while blocks run and at rest, read, and drop
each. Another does the same through the page's side, for its snapshot, its tick
and its answer to a write. A copy of the value on the stack overflows it in a
debug build. An optimised build leaves some copies out, so there the tests
catch a copy in a read, in the tick's comparison and on the page's side, and
only the debug run guards the copy to the heap, the writer's copy into its
buffer and its drop.

A test on the same stack runs each call by value with a value of 16 KiB. It
fails once a call puts the value on the stack about 15 times, as `write_max`
did through `merge` with 17. The frame check pins the frames of those calls
instead: `merge`'s may hold four copies, and the others' none. Doc tests show
that each of those calls fails to build for one element more than the limit and
builds at 16 KiB.

Two tests run a writer, a tick and readers on threads of their own. One checks
that no read is torn or older than the read before it, and Miri runs it with
100 writes. The other checks that a value read after the change count is at
least as new as the count, which fails if the tick moves the count before it
stores the value.

The stack tests are in binaries of their own, away from the other tests,
because a stack overflow ends the process.

The frame check's own tests read objects built by hand, whose entries name their
functions through their sections, with each function's offset as the addend, and
through their own symbols, in one `.stack_sizes` section and in several. They
check that a second symbol at a function's place doesn't rename it, and that the
reader refuses an object that isn't ELF, one that was linked, one without stack
sizes, one whose relocations keep their addends in the section, one cut short
and headers that point past its end, without a panic. Others check the budgets,
the exceptions, which functions are checked, the limit for Hapto's other
functions, the count of frames over budget, an exception that matched nothing, a
value that no function of Hapto's is instantiated for, which crate owns a
function, from real symbols, the build's flags, the tool's exit codes, and that
each guard test in the table exists. The scope's tests read its trace after
blocks of each length and play its audio through the VST3 exporter and the C
interface, and its allocation gate writes the trace through VST3. A test of the
template checks that a new crate's manifest turns on the two lints and that its
`clippy.toml` sets their limits.

Decided by both owners:

- the rule, for live values
- the `unsafe` copy in one private function, with a Miri test, as a working
  solution that is looked at again before the first tag
- a build error above 16 KiB for the live calls that take or return a value by
  value
- the names `from_ref` and `with`
- the guardrails, as part of the same design and as a working solution ahead
  of the clean-up before the first tag: the rule in the style guide, a guard
  test that each new method calls, a check of the stack frames in CI, an
  example with a large live value, and Clippy's stack lints in the template

To confirm, chosen by one owner:

- the rule for live values alone, so that where a plain value is kept is a
  decision of its own ([D165](#d165-where-a-plain-value-is-kept))

To confirm, each chosen in the implementation:

- `write_max` for several channels counted as a call by value, with the same
  limit
- the value that the page reads kept by the live value itself, with a change
  count of its own and under one lock with the tick's end of the buffer
- `with` running its closure under that lock, so a tick waits for it, in place
  of a second copy that a closure could read with no lock held
- the limit checked through an associated constant that each call names, so
  that the compiler's note names the plugin's call, with a message of its own
  for `merge` and `write_max`
- the derive making a live value with `from_ref(&T::default())`
- the heap type and the limit's doc tests in modules of their own,
  `live/heap.rs` and `live/refusals.rs`
- the tests' sizes
- the frame check as `cargo xtask frames`, reading the ELF objects of the guard
  tests built for x86_64 Linux with the pinned nightly and not linked, in
  place of the study's reading of `__chkstk` in a Windows program
- the check in a lane of its own, `stack frames`, which runs on pull requests
- the check counting every function whose name holds a test's value, apart
  from the test's own functions that aren't generic, which it tells by their
  symbols
- a limit of 4 KiB for the frame of each function of Hapto's whose name holds
  none of the tests' values and that no exception names
- the budgets, the 4 KiB for a frame's own locals and the exceptions' copies,
  in a table in `xtask/src/frames.rs`
- `rustc-demangle` as a dependency of xtask, which names the functions
- a debug build's flags for every crate of the check's builds, with full debug
  info and no inlining, in place of the profile's, `RUSTFLAGS` and Cargo's
  configuration, so that a frame is the same in CI and on a developer's
  machine and an inlined copy stays in its own function's frame
- a check that `NIGHTLY` names a nightly before the check builds anything
- the example as a scope with no parameters, a trace of 8,192 samples and a
  page that gets 512 points, in place of a spectrum analyser, which needs an
  FFT
- the template's limits, 80 KiB for a frame and 16 KiB for an array, in a
  `clippy.toml` of its own, and Clippy in the template lane
- the scope held to the same lints at the same limits, through an attribute in
  its code and the limits in the workspace's `clippy.toml`, and its resting
  value, and those of `from_ref`'s examples, as a `static`

Open:

- `cargo check` doesn't report a value over the limit, because the compiler
  finds it only as it builds the call for the value's type. `cargo build` and
  `cargo test` do.
- A plugin's own code may still pass a large value by value. In a debug build a
  function keeps a slot for every large temporary that it names, all at once.
  Only the plugin can avoid that, with the calls by reference. A crate that
  `cargo hapto init` writes warns of it in concrete code, but Clippy's lints
  don't see generic code before it is instantiated.
- No call merges a value of more than 16 KiB yet. `merge`, and `write_max`
  for more than 4,096 channels, take their values by value, and `write_with`
  can't tell whether a tick has taken the last value, so it can't stand in for
  them. `write_max` is already written in place, so a
  `write_max_from(&[f32; N])` would be the cheap way out for a spectrum's
  peaks. `merge` needs a form in place.
- `merge` passes its closure two values and takes one back, all by value, so
  what the closure does with them adds to the stack. A closure that took the
  larger of each of two arrays of 16 KiB, with `zip` over the second by value,
  brought `merge` to about 225 KiB in a debug build. A form of `merge` in
  place would end that too.
- The compiler names the plugin's line for the first call over the limit with
  a given type only. Each later build names the next.
- The plugin's struct and a handoff's value still cross Hapto's API by value
  (`Plugin::new`, `Handoff::send`). Each goes into a box at once, and a test
  makes both with 1 MiB on a small stack ([where the engine keeps a
  processor](#d163-where-the-engine-keeps-a-processor)).
- The frame check reads only a debug build for x86_64 Linux, so the guard
  tests' optimised run, on every system, stands in for the rest. It checks
  each frame alone, so a chain of calls whose frames each hold an allowed
  copy passes it, and only the guard tests' stack bounds the chain.
- The frame check knows a function's value by its name. A function of another
  crate that copies an array whose type no test watches, such as the standard
  library's `array::from_fn` called by a helper of Hapto's with a length,
  isn't checked. The helper's own frame is, and it holds the array that
  `from_fn` returns.

**Alternatives.** Each path could have been fixed on its own, as `write_with`
fixed the write. But each wrapper and each new call can add a copy, and nothing
fails until a plugin's value is large enough. The value could have crossed the
threads as bytes that the processor encodes. But JSON costs too much to write
on the audio thread for a view of every key, a binary form needs a decoder and
a schema on the page, and a meter needs its typed value for `write_max`. A
stream of every value written is not the newest value, and its items would have
to cross the same way. A size limit alone would have refused a large live
value, which must be `Copy` and so can't hold a `Box` as a plain value can. A
debug profile that optimises, or a larger stack, is the plugin's or the host's
to set, and an optimised build still copied the value eight times as it made a
live value. The copy to the heap could have stayed safe, with the value held as
a boxed array of one that the standard library clones from a slice. But that
depends on how the author wrote `Clone`, and on a marker that isn't public.
`bytemuck`'s `zeroed_box` needs every value's type to be `Zeroable`, which an
`Option<u8>` isn't. `from_ref` could have taken a `Box<T>`, which leaves the
author to fill the box. `with` could have returned a guard, as a `Mutex` does,
but a guard that is still held at the next tick would deadlock it. The limit
could have been a sentence in the docs, which nothing checks. The frame check
could have read the calls to `__chkstk` in a Windows program, as the study did,
but no pull request runs on Windows, and naming each function needs the
debugger. It could have linked the tests on Linux alone, but an object read
before the link lets a developer run the check on any system. It could have
checked only the functions whose names hold a Hapto crate's path, as its first
build did, but a copy in a standard library function that is instantiated with
the value alone, such as `Clone::clone_from`, then went unseen. Its limit for
Hapto's other functions could have been 16 KiB beside their locals, but a
helper that is generic over an array's length and holds one array of 16 KiB has
a frame of 16,408 bytes, which that limit passes. Its flags could have gone to
the test alone, but a generic function of Hapto's is compiled from code that
its own crate prepared at the profile's level. The example could have been a
spectrum analyser, which needs an FFT, where the scope needs none.

[History](decision-history.md#d164-where-a-live-value-is-kept)

### D165. Where a plain value is kept

**Question and C++ Seam.** Where does Hapto keep a plain value, so that a large
one doesn't overflow the stack of the thread that writes it or undoes it? (D139,
D164) Not checked against the C++ Seam.

**Rust.** Inline, under a limit of 8 KiB.

- **The value.** `Value<T>` keeps its `T` in the state behind its lock. A write
  moves the new value in and the old one out, and clones neither.
- **Undo's record.** A commit keeps the value that its first write replaced
  (U5). The value that it ends on is the one that the next commit starts from,
  or the one held, so the tick clones at most one value for each step. A value
  that undo doesn't track queues no commit but an open gesture's, so a gesture
  that is open when undo enrolls the value records from the value before the
  drag (D2).
- **The limit.** `Value::new` doesn't compile for a `T` of more than 8,192
  bytes. The build error says to keep its longest array in a `Vec`, which serde
  fills one element at a time. So structs four levels deep that keep their
  tracks in a `Vec` take 33 KiB of the stack in a build without optimisation,
  for 16 KiB of data and for 256 KiB. The compiler finds the error as it builds
  `Value::new` for the type, so `cargo build` and `cargo test` report it and
  `cargo check` doesn't. The `ValueFields` derive writes a constant that names
  the same check for each field, so for a field `cargo check` reports it too,
  at the field.
- **The stack.** The main thread of a Windows program usually has 1 MiB.
  Measured on Windows, no call on a value at the limit takes more than 316 KiB
  of it in a build without optimisation, which is about 40 times the value's
  size, and 97 KiB in an optimised one. The page's write takes more, because
  serde reads the value first, and each struct that holds the whole value and
  derives `Deserialize` adds about 130 KiB. In a build without optimisation it
  takes 169 KiB for an array, 686 KiB inside four structs and 815 KiB inside
  five. Six take 944 KiB, which leaves no room for a host, and seven overflow.
  A project load takes up to about 50 KiB more. In an optimised build seven
  structs take 166 KiB, and at `opt-level = 1` they leave more than half of the
  1 MiB. A limit of 16 KiB would take up to 1,380 KiB inside four.
- **A new crate.** `cargo hapto init` sets `opt-level = 1` in the crate's dev
  profile, so its debug build holds a value at the limit inside seven structs.
  Clippy's limit for a frame there is 80 KiB, because a derived `Deserialize`
  takes about nine times its struct's size. At 64 KiB it warned from about 7
  KiB, inside the limit. At 80 KiB it warns from about 9 KiB, so it also finds a
  large struct that a `Vec` or a `Box` hides from the limit.
- **A `Box`.** It compiles at any size, and the build error doesn't name it.
  serde builds the data on the stack before it moves it into the box, so a
  boxed value of 8 KiB takes 493 KiB for structs four levels deep and one of
  16 KiB 958.
- **serde's `rc` feature.** On, so a `Value<Arc<T>>` binds to the page and
  saves with the project. `get` of one copies a pointer and not the data, which
  suits data that is read often. serde builds a sized `T` on the stack first, as
  it does for a `Box`, and an `Arc<[T]>` from a `Vec`. It writes the data and
  not the sharing, so two values that hold one `Arc` load as two copies. Cargo
  joins the features that a build's crates ask for, so each plugin's serde has
  it.

Tests show that no write clones the value, that a gesture outside undo keeps one
commit over any number of restores, and that a second one allocates nothing.
Another runs a value of 8 KiB, enrolled in undo, through its writes, a gesture
with a restore in it, `set_if_changed`, a read, undo, redo and a whole restore
on a thread of 512 KiB, in a binary of its own, because a stack overflow ends
the process. In a third, a page writes a value of 8 KiB inside four structs on a
thread of 1 MiB, and one of 40 KiB in a `Vec` and in an `Arc<[T]>` on a thread
of 256 KiB, and undo and redo take each back and forth. In a fourth, a project
that holds such a value of 8 KiB loads on a thread of 1 MiB. A test of the
template does that in a new crate for a value inside seven structs, with
Clippy's warnings denied. Doc tests show that `Value::new` fails to build for
one byte more than the limit and builds at the limit, and that a struct that
derives `ValueFields` fails to build with a field over the limit and builds with
the same data in a `Vec`.

To confirm, chosen by one owner:

- the `T` kept inline, and commits that hold the `T` by value, with no `Arc`
- the limit of 8 KiB, checked as the build makes `Value::new`
- D2 kept for a plain value as for a parameter
- serde's `rc` feature turned on

To confirm, each chosen in the implementation:

- a commit that keeps the value that its first write replaced, in place of a
  clone of each value written
- a value keeping the room for its commits, after an undo and outside undo too,
  so that only the first one allocates
- the limit checked through an associated constant that `new` names, in the form
  of the live value's, with its doc tests in a module of their own,
  `value/refusals.rs`
- that constant public and hidden from the docs, so that the derive can name it
- `opt-level = 1` in a new crate's dev profile
- the tests' sizes

Open:

- A plain value whose type is a `Box<T>`, an `Arc<T>` or a `Vec<T>` passes the
  limit whatever the `T`'s size, and nothing refuses one that can overflow the
  stack. A `Vec` of elements of 40 KiB does in a build without optimisation.
  Clippy warns of such an element, but only in a crate with the two lints.
- A plugin in a workspace of its author's gets no dev profile from
  `cargo hapto init`, because Cargo reads one only from the workspace's
  manifest. The template and the guide say to set it there.
- A list's commits also hold its elements by value, and a list has no limit of
  its own.

**Alternatives.** Every value could have been kept in an `Arc`, with undo's
commits holding `Arc`s. That takes less stack and a value of any size, but every
write of every plain value would pay an allocation, a `u32`'s included. Only a
value of more than 2 KiB could have been kept in one, which the compiler can
decide from its size. That makes an edit of 8 KiB with its undo step about 1
microsecond faster and halves the memory of the step. But the page's write takes
the same stack, so the limit stays the same, for 180 lines of code more. A
derive could have built a value of any size in place on the heap. That took
about 550 lines, `unsafe` code in the plugin's crate and calls of its own for a
large value, and waits for a plugin that needs more than 8 KiB in a fixed shape.
Undo's record could have moved into a box that the enrolment makes, but every
tracked write would still clone the value and would reach the record through the
box. Undo could have gone on keeping a copy of each value, which changes the
least code. But that copy had to follow every write that undo doesn't record,
and it missed a host's write during a gesture (D46). With no limit, a gesture on
a value of 42,520 bytes took 1,582 KiB of stack in a debug build. A trait that
lets a type give undo a form of its own, such as a key into a store in place of
a copy, waits for a type that needs it.

[History](decision-history.md#d165-where-a-plain-value-is-kept)

## How to read this

Each rule has an id, the **invariant**, **why** it exists, and its **Rust**
form. Where a test in the C++ suite pins a rule, it is named after "Pinned by",
so the behaviour can be checked against the old code. File references are to
`seam-cpp` at `149005a`; those to a JUCE file (`juce_*`, `NormalisableRange.h`)
are to JUCE 9.0.0 (`f8f8864`), the version `seam-cpp` builds against by default.

These are the rules. A rule whose Rust form changed links its history. The
decisions D1 onward are in the Overview and in the section 'The decisions in
full', and use another shape.

Terms:

- **Store**: a parameter's one value cell, in real (not 0..1) units.
- **Origin**: who wrote a value: the host, a restore, a learned controller, a
  user, the plugin's own code, or an undo replay.
- **Surface**: one presentation of a value (a control on the page, a native
  widget).
- **Gesture**: a user's touch on a value, from pointer down to pointer up.

---

## 1. Parameters (hapto-params)

### P1. One store per parameter

**Invariant.** Each parameter has exactly one value cell, in real units, written
and read atomically without locks. The audio thread, the UI, the host's read and
the save path all read that cell, so none of them sees a value older than
another. Concurrent writers are last-write-wins; reads are consistent per
parameter, never across parameters.

**Why.** A separate audio-thread mirror once lagged a UI edit by a message tick
(commit `e3980d1`); making the atomic the only store removed the whole class of
desync (`3533b6a`).

**Rust.** One `AtomicU64` per parameter, `Relaxed`, holding the value's f32 bits
with the origin of the write that stored them (D38); ordering lives on the
change counter (P7). One store writes both and one load reads both, so a UI
write racing a host write never leaves one's value beside the other's origin; a
target without 64-bit atomics does not compile. The host's 0..1 value is
computed from the cell, never cached.

### P2. Every write snaps, per kind

**Invariant.** All public values are real units; 0..1 exists only at the host
boundary. Every write from every origin passes the kind's constraint:

- **Continuous**: the legal values are the lattice points `start + k * interval`
  up to `end`, plus `end` itself. A write goes to the nearest legal value, a tie
  to the higher one. Skew affects only the 0..1 mapping, never snapping. Example
  `{0, 10, step 3}`: 7.4 → 6, 8 → 9, 10 → 10, 11 → 10.
- **Bool**: `>= 0.5` is 1, else 0.
- **Choice**: round to the nearest index, a tie to the even one (as C++ did),
  clamp to `0..=n-1`. The 0..1 span is floored at 1 so a degenerate choice
  cannot divide by zero. At least two choices.

**Why.** An off-lattice value must never reach the DSP from anywhere, the host
included. C++ snapped to the lattice and then clamped, which is not the rule
above (`seam_RangedReactive.h:45` into JUCE's `NormalisableRange.h:193-196`).
When the end sits less than half an interval past the last lattice point,
writing the end, a host 1.0 or a reload lands on that lattice point: in `{0, 10,
3}`, 10 snapped to 9, a host write of 1.0 landed on 9, and a saved 10 reloaded
as 9. An end half an interval or more past it stayed reachable. Found in this
transfer; no C++ test wrote the end itself. A choice rounded with
`juce::roundToInt`, which keeps the low 32 bits: a write between 2^31 and 2^32
wrapped negative and clamped to the first choice, and a larger one could land on
any index (`seam_ChoiceParameter.h:99`, `juce_MathsFunctions.h:597-609`).

**Rust.** Pure `fn(f32) -> Option<f32>` per kind, `None` meaning refused
(non-finite), so each origin applies its own fallback (P3). Snapping is
idempotent (property 1 in section 7 checks it). The lattice is laid out from the
decimals the range was written with, in whole numbers of its finest place (D57).
Fewer than two choices is a builder error in every build (C++ only asserted in
debug).

Pinned by: `parameter_test` "writes snap to the stepped lattice and the clamped
endpoint stays reachable"; `host_parameter_test` "an off-lattice host setValue
snaps before reaching the DSP atomic"; `choice_parameter_test` "the choice-count
span floor keeps a degenerate range NaN-safe".

### P3. A non-finite value never reaches the store

**Invariant.** Each origin has a fixed fallback for NaN or infinity:

| Origin | Fallback |
| --- | --- |
| Host (0..1) | 0, which is the range start; +inf lands at the start too |
| User or program | refused: no store, no notification |
| Restore from a saved block | the parameter's default |
| Learned write | ±inf lands on the range's ends, since its 0..1 value is clamped before conversion; NaN keeps the current value |
| Declaration | the range start, for the value and the default |

**Why.** A stored NaN defeats the equality short-circuit (NaN != NaN), so it
re-announces forever, and it poisons the DSP. The fallbacks differ because each
is what that origin's caller can observe and expects. C++'s learned write
converted with JUCE's `convertFrom0to1`, which clamps first
(`seam_MidiParameterTargets.h:120`, `NormalisableRange.h:162`), so only NaN
reached the refusal. Its user and program refusal held absent a concurrent
writer: it substituted the current value and `set` re-read it, so a write
landing between the two reads made the refused write store the older value
(`seam_RangedReactive.h:43`, `seam_ReactiveBase.h:164`). Rust's refusal is a
`None` and stores nothing.

Pinned by: `anythread_set_test` "set(NaN/inf) is a no-op on every constrained
kind"; `host_parameter_test` "setValue with non-finite input leaves a finite
realtime mirror".

### P4. Defaults are legal values

**Invariant.** A default is snapped like any write (non-finite falls back to the
range start), and the store starts there. The host's default is its 0..1
projection.

**Why.** An unsnapped default reached the host and the double-click reset.

### P5. "Changed" means the snapped value differs from the store

**Invariant.** A write is a change if its snapped value is not equal to the
stored one. A no-op write does nothing: no store, no counter bump, no host
event. The check a control makes before opening a gesture is the same function,
so a click that changes nothing opens no gesture and leaves no undo step.

**Why.** Empty host gestures and empty undo steps on clicks that changed nothing
(commit `230ed9a`).

**Rust.** Expose the predicate the write itself uses. Compare a gesture's user
writes against the value the gesture shows, the last UI-side write in it, edits
and replays included, not the shared store: in C++, during a drag, a user write
equal to a host write not yet shown was a no-op, and undo's after-value missed
it.

### P6. Write origins decide every side effect

**Invariant.**

| | Host-shaped: host automation, restore, learned controller | User edit | Plugin's own code |
| --- | --- | --- | --- |
| Thread | any, the audio thread included | UI | UI for an edit, audio for the processor's `AudioParams::edit` and `sync`, any but audio for a sync (D28, D144) |
| Snaps | yes | yes | yes |
| Host told | never, except a learned write through the relay while learn's `Config::tell_host` is on (D144) | begin, value, end | see D1 |
| Gesture | never | yes, counted (P11) | an edit joins the count (D28); a sync never |
| Undo | never | one step per gesture | never for a parameter |
| Surfaces see it | on their next poll, held back while a gesture is open (P12) | at once | an edit at once; a sync on the next poll, held back while a gesture is open (P12, D34) |
| Must never | block, allocate, make a system call, echo to the host but for a learned write through the relay (D144), open a gesture | run on the audio thread, open a gesture for a click that changes nothing (P5, D32) | record a parameter step |

An undo or redo replay is a user edit to the host (one complete gesture) and is
never recorded (U9). A restore and a learned write use the real-units write
(P8); host automation uses the 0..1 write (P7).

**Why.** Host automation must never become undo history nor bounce back to the
host. A write from a worker thread must not reach a host call that is
main-thread-only, nor pass for a user edit (commit `81978b0`). A restore must be
silent and leave undo clean. A learned controller must reach the DSP in the
block it arrived in without touching undo.

**Rust.** The origin is part of the type: the audio thread holds a handle whose
writes are host-shaped, apart from the processor's own `edit` and `sync`, which
the host hears at the next tick (D144); the UI handle's user write needs a
gesture token or a one-shot call; a program write states its intent (D1). C++'s
"only on the UI thread" gate on host notification was a VST3 artefact. In Rust
an edit runs on the UI thread, and a sync's re-read request is a flag each
exporter reads on its own main thread (D28), so the gate goes and the intent
replaces it. The types that lock (a plain value, a list, the session, a load)
are `Send` and `Sync`, so the compiler cannot keep them off the audio thread; a
debug build checks it with the audio-thread mark the exporters hold around the
block (D67).

Pinned by: `undo_host_param_test` "host automation on an enrolled parameter
records NOTHING"; `host_parameter_test` "a UI edit notifies the host; a host
change does not bounce back", "an off-thread app set() stores and notifies
synchronously but never notifies the host"; `state_persistence_test` "a full
restore changing every value fires zero host notifications, before and after a
pump"; `midi_membrane_test` "midi: a mapped controller reaches the DSP in the
block it arrived in".

### P7. The host write: sanitise, clamp, convert, snap, store, publish

**Invariant.** A host write replaces a non-finite 0..1 value with 0, clamps to
0..1, converts to real units, snaps (P2), stores, then publishes the change. It
is constant-time and never blocks, allocates, makes a system call, tells the
host or tells a surface. It does no equality check: every host write stores and
publishes; surfaces deduplicate.

Orderings: the value store is relaxed and sequenced before the publish, which is
a release. A reader acquires the publish, then loads the value relaxed, so it
reads the value that preceded the publish or a newer one. No update is lost: a
write published after a reader's acquire is seen by its next poll.

**Why.** The write may run on the audio thread. An earlier version posted a
message per write, a lock and a system call per automation point (removed in
`88fae7d`).

**Rust.** Publish is a per-parameter `AtomicU64` change counter,
`fetch_add(Release)` after the value store. C++ used a boolean that the UI poll
consumed with an exchange. A consume-on-read flag starves every reader but the
first, which is why C++ needed one shared poller per value; that poller's one
drain then announced to every subscriber (`seam_HostParameter.h:313-323`). A
counter lets every surface keep its own position. A `loom` model checks the
count-then-value read, and fails when either ordering is weakened to relaxed.

Pinned by: `host_parameter_test` "the DSP atomic survives concurrent host writes
and lands the final value"; `plugin_processor_test` "an audio-rate host burst
does not fan out onChanged; the drain reconciles it once".

[History](decision-history.md#p7-the-host-write-sanitise-clamp-convert-snap-store-publish)

### P8. The restore and learned write: real units, silent

**Invariant.** A restore writes real units directly, with no 0..1 round trip:
snap, store, publish. A learned controller converts its 0..1 value to real units
once and writes the same way. Both have every guarantee of P7. A learned write
stays silent unless learn's `Config::tell_host` is on, and then the relay tells
the host (H4).

**Why.** Real to 0..1 to real is not the identity in float on a skewed range,
which would break "a saved block round-trips exactly".

Pinned by: `state_persistence_test` "save -> restore -> save is byte-identical
on a linear, a skewed, and a stepped range".

### P9. One loud write path

**Invariant.** User and program writes go through one place, in this order:
snap; if unchanged, stop; store; queue the host event (user and program edits; a
sync raises the re-read flag instead, D28); publish to surfaces. Store comes
before anything can observe the change. Host-shaped writes never pass through
it, which is structurally why automation cannot echo back to the host. The host
event carries the snapped value.

**Why.** Store-before-notify: no reader ever sees a notification older than the
value (`e3980d1`). One path means one place to get the order right. For user and
program writes C++ had exactly one announcing method, `set`, and the type system
kept every other path silent; the projection of a host write announced through a
second one, `notifyChanged` (`seam_ReactiveBase.h:297`).

**Rust.** The C++ rules about announcing last, from a stack copy, so a listener
could destroy the value mid-announcement, are moot: nothing is announced
synchronously. A host callback failure never unwinds into the core: exporters
catch panics at the boundary. Every write, a sync's and a host-shaped one's
included, stores and publishes through one `ParamSet` method that takes the step
between the two (telling the host, or asking it to re-read) as a closure, so the
order is written once. A `loom` model races a user write and a sync against a
reader of the count and of the re-read request, and fails when that method
publishes or takes its step before it stores.

### P10. Identity and order

**Invariant.**

- A parameter's identity is a stable key: never the display name, not empty, no
  `/`, unique across the plugin, at most 31 characters (AAX truncates longer
  ones and would merge two that share a prefix).
- Group names and parameter keys share one namespace. Groups are presentation
  only; lookup is by key, so moving a parameter between groups keeps sessions.
- The order is depth-first, a group's own parameters before its subgroups, each
  in declaration order. In C++ it was the host's permanent automation index
  wherever a format keyed parameters by index: inserting a parameter earlier
  shifted every later index. In Rust it is only the order hosts list parameters
  in; the host's id is a hash of the key (D31), so inserting, reordering or
  regrouping parameters keeps automation.
- Declaring validates everything before anything changes; a refused declaration
  leaves the set as it was. Declaration closes once.
- At most one parameter is the bypass, and it is saved like any other.

**Why.** A rename must not orphan sessions. A duplicate key once destroyed the
live original, a use-after-free in release builds. A marked bypass used to reset
on reload.

**Rust.** A builder that freezes into the set; duplicates and bad keys are `Err`
in every build; the 31-character check is an error, not a debug warning, and
counts bytes. The bypass must be a bool, since VST3 and CLAP drive it as a
toggle. The host id is `host_id(key)` (D56), and a key whose id is reserved or
already taken is `Err` too. A continuous range is checked when it is made, so
the builder never sees a bad one (D69).

Pinned by: `parameter_set_test` "ParameterSet refuses corrupting registrations
in every build", "ParameterSet entries precede subgroups in each group";
`parameter_state_test` "ParameterState flags ids colliding after AAX truncation
in both modes".

### P11. Gestures are counted, and collapse

**Invariant.** A gesture is a per-parameter count on the UI thread. The host
hears one begin when the count goes 0 → 1 and one end when it returns to 0,
however many controls, surfaces, nested brackets or undo replays overlap. Begin
comes before the gesture's first value and end after its last. Each opener holds
a single-use token; dropping it closes it, moving it transfers it, and a token
that outlives its parameter closes as a no-op. A lone edit is a complete
one-shot gesture. Only explicit gestures open one; host, restore and learned
writes never do. A missing end holds the parameter touched until the token
drops; there is no timeout.

**Why.** Hosts need balanced, non-duplicated touch brackets for their automation
write modes. One drag is one undo step. Tokens rather than begin/end calls mean
an error cannot strand the count (`dd575dd`, which introduced them).

**Rust.** A `#[must_use]`, `!Send` token; `Drop` closes it and must not panic,
since it runs during unwinding. `#[must_use]` because a discarded token closes
at once and leaves the write gesture-less, so undo never records it (`90489e5`).
Decide "projected to a host" once, at the edge that opens the gesture, and
remember it for the close: C++ checked it separately at begin and at end, which
could pair them wrongly. Consider a diagnostic for a token held implausibly
long. A panic in the exporter's call to the host leaves what it had not yet told
for the next drain, so the host still hears balanced brackets (D76).

Pinned by: `gesture_test` "nested gestures collapse to one (ref-counted depth)",
"a token outliving its parameter is a safe no-op"; `host_parameter_test` "a
gesture on an attached HostParameter brackets host begin/end exactly 1:1".

### P12. An open gesture holds back host-shaped writes from surfaces

**Invariant.** While any gesture is open on a parameter, the store and the DSP
take host, restore and learned writes, and the plugin's syncs (D34), at once,
but surfaces do not show them and do not mark them seen. Every surface, not only
the one being dragged, shows the user's values as they arrive. The first poll
after the gesture closes shows the store.

**Why.** Automation must not yank a live drag nor leak into its undo step
(`409e9b8`). Consuming the pending write without showing it would lose it for
good; a test pins that the deferral does not (`24845ed`). Other surfaces follow
the drag because a user edit is announced at once whatever the gesture state;
only host-shaped writes and syncs wait. One C++ edge: a surface built while a
gesture was open seeded from the store (`seam_Binding.h:103`), so it showed a
host write the other surfaces were holding back.

**Rust.** The parameter's gesture state keeps the value surfaces show, per
parameter rather than per token, since tokens nest: the store's at the open,
then each user, program or replay write's. While the gesture count is above zero
a watch's poll shows that value and leaves the store's counter unacknowledged; a
watch made then seeds from it and acknowledges nothing. The first poll after the
close reads the store.

Pinned by: `reconcile_test` "a host write deferred by an open gesture projects
through the pump after the close"; `midi_membrane_test` "midi: a write arriving
mid-drag moves the DSP but waits for the widget".

### P13. How a change reaches a surface

**Invariant.** In C++, a change was announced synchronously, in subscription
order, to the subscribers live when the announcement began; one that joined
mid-announcement waited for the next, one that left was never called again, and
after an unsubscribe returned the callback never ran again. In Rust the same
guarantees hold by polling: a surface reads the change counter, and if it moved,
reads the value and shows it if it differs from what it shows. A surface sees
every change made after it started watching, latest value wins, one update per
poll however many writes landed, never a value older than one it already showed.

**Why.** No per-sample fan-out to the UI from audio-rate automation. A surface
that missed a change stayed wrong until the next one.

**Rust.** Host, restore and learned writes are visible to every poller, editor
open or not; C++ made them invisible to observers until some widget was bound.
Where a Rust crate keeps an internal callback list, the C++ rules apply to it:
take the list out before running callbacks (`mem::take`), drop old handles only
after the container is consistent again (commit `d76ff17`, "release old
connections last"), and give a callback a way to remove itself instead of
capturing its own handle.

### P14. Subscribe, then seed

**Invariant.** A new surface starts watching before it reads the current value,
so every write is either in its first read or arrives after it. The first read
never cancels a change already on its way to the surface, and never feeds
deduplication state another surface relies on.

**Why.** A read taken before subscribing dropped a worker write that landed in
between (`7de5df4`). A seed that was queued like a change overwrote a newer
queued change and fed the shared dedup tracker, which then suppressed a pending
host write on a sibling widget (`2298dd5`, `0074684`).

**Rust.** Load the counter (`Acquire`) before the value and record it as
last-seen. A write landing between the two bumps the counter past last-seen, so
the next poll re-reads. No staging, no re-read loop. On the page the same rule
is `ready` after the listener is installed (B1).

Pinned by: `binding_marshal_test` "a write racing any SliderBinding constructor
read still reaches the slider"; `reconcile_test` "a binding built on a hosted
widget leaves a pending host write for its sibling".

### P15. Every surface keeps its own position

**Invariant.** Each surface tracks what it has seen independently. Destroying,
moving or adding one surface never changes what another surface is shown. If any
registry of "someone is watching this parameter" exists, it counts registrations
per parameter: added on 0 → 1, removed on 1 → 0, never a set.

**Why.** The C++ reconcile pump registered a value once and removed it by
address. With two widgets on one parameter under one UI root, destroying either
deregistered both, and the survivor stopped following host automation, restores
and learned controllers until it was rebuilt (`seam_ReconcilePump.h:52`, `:71`;
no test destroys one of two bindings). The web side escaped for two reasons: a
second bind of one parameter got the first attachment back rather than a new
one, and attachments had no detach, living until the host was destroyed.

**Rust.** A per-surface last-seen counter makes the bug impossible: there is no
shared registration and no shared dedup tracker. A test binds two surfaces to
one parameter, drops one, and checks the other still follows host writes.

### P16. A surface shows the store, not the announcement

**Invariant.** After any change, a surface ends on the value the store holds.

**Why.** C++ widget bindings, the page attachments and the coalesced and
debounced observers kept the value that was announced. When an earlier listener
corrected the value inside the announcement (a clamp), or two writers raced, a
widget ended on a value the store no longer held until the next change. Undo's
plain-value policy (`f88b359`) and the web persistence mirror (`27e0311`) had
been fixed to re-read the store; parameter enrollment kept the announced value
by design (`seam_UndoRecorder.h:778`, `:1207-1211`), and the bindings never
changed. Found in this transfer; traced, untested.

**Rust.** Polling reads the store, so this holds by construction. Keep a test
anyway: two writers racing, then a poll, shows the stored value.

### P17. Host-facing metadata

**Invariant.**

- **Steps**: the number of reachable values, an off-lattice end included,
  saturating rather than overflowing; 0 means continuous. Bool has 2; a choice
  has its count.
- **Discrete**: bool and choice are; a stepped continuous parameter is not, so
  every host sees it as continuous (D12). Only bool is boolean.
- **Text**: formatted in real units. A continuous value shows 2 decimals when
  continuous, and otherwise as many as its start or its step needs, the larger:
  each needs the places it was written with, as the lattice reads them (D57), at
  most 6; trailing zeros are trimmed. On a step of 0.125, 0.125 shows as itself,
  where counting from the step's first significant digit would show it as
  "0.12". The lattice counts in the finer of the two (D57), so a whole step from
  0.5 shows its halves, where the step's decimals alone would show 1.5 as "2",
  which reads back as 2.5. An off-lattice end shows the shortest text that reads
  back as itself, so the end stays reachable from a value box (P2). Parsing
  reads a raw number and does not snap (the write snaps). Bool shows On/Off and
  parses on, true or 1 as on, off, false or 0 as off, and nothing else (D125).
  A choice shows its label; an unknown label parses to the
  current index, so a renamed label never jumps to the first choice. A label
  reads in any case, so a declaration whose labels are empty or differ only in
  case is refused: parsing would pick the first of two, and no text reads as an
  empty one. Parsing trims the typed text, so a label with whitespace at its
  start or end is refused too, since no text reads as it either. A continuous
  parameter's declaration may replace both the text and the parsing with a
  format and a parse of its own (D145).
- A text request with a maximum length of 0 or less means unlimited.

**Why.** Hosts build automation grids from the step count; value boxes must
round-trip without drift; AU passes a maximum length of 0 (`5c9141f`).

What each host got from C++, through JUCE 9.0.0: VST3 a step count and AU an
integer range only for a discrete parameter
(`juce_audio_plugin_client_VST3.cpp:942-951`,
`juce_audio_plugin_client_AU_1.mm:1046`), so a stepped continuous range reached
both as continuous; AAX got every parameter's count, capped at 2048, with a
continuous type for a stepped range (`juce_audio_plugin_client_AAX.cpp:1720`,
`:1777-1785`). For a whole-number step, C++ passed 0 decimals to JUCE's number
formatting, which then applies no fixed precision: the stream's default of six
significant digits, scientific from 1e6, so an off-lattice end like 10.5 showed
as "10.5" (`seam_Parameter.h:53`, `:103`; `juce_String.cpp:486-489`).

**Rust.** Each exporter maps steps to its format for bool and choice only (VST3
`stepCount = steps - 1`, CLAP's stepped flag); a stepped continuous range is
continuous to every host (D12), and the JUCE adapter is to report it as not
discrete with its real count, as C++ did. That half is not built: the C
interface passes no count for a continuous range, so the adapter reports JUCE's
default. Use distinct names for real-unit and 0..1 parsing: C++ fused two
hierarchies with identical method signatures, so a hosted parameter answered the
wrong step count through its base type.

[History](decision-history.md#p17-host-facing-metadata)

### P18. Coalesced and debounced observation

**Invariant.** A coalesced observer hears at most once per UI tick, with the
latest value, not on subscribe, and stops when dropped. A debounced observer
hears once, with the latest value, after a full quiet window measured from when
the UI thread saw the last change: trailing edge only, no maximum wait,
cancelled on drop.

**Why.** Expensive reactions (a redraw, a save) to a value that streams.

**Rust.** Coalescing is what polling does. A debouncer is a small poll-side
helper; build it when a consumer needs one.

---

## 2. Undo (hapto-undo)

The promise: host automation never pollutes undo, and one user action is one
step.

### U1. Enrollment by kind

**Invariant.** A value enters undo only by explicit enrollment, under a policy
fixed by its kind and never overridden. A parameter records only gestures. A
plain value records every committed change. An owned list records its own verbs.
Enrolling a value twice is refused in every build. Enrollment never changes the
value's own behaviour (D11). C++ had one exception: on an enrolled parameter
whose store a restore or host write had moved during a drag, recording the step
wrote the drag's value back (U11).

**Why.** A parameter enrolled under the plain policy would record the host's
writes: C++ first guarded this in debug (`2e465f4`), then refused it in every
build (`f88b359`). Double enrollment was refused in every build for lists but
only in debug for scalars and passive collections (`seam_UndoRecorder.h:1709`,
`:1327-1329`, lists at `:1357`), so release recorded two steps per edit.

**Rust.** Separate handle types per kind, so a parameter cannot reach the plain
policy; `HistoryError::AlreadyEnrolled` for a second enrollment. There is one
`History` per `UiParams` (D40), so no parameter is enrolled in two.

### U2. Enrollment records nothing

**Invariant.** Enrolling records no step, and the first step after it starts
from the value that its first write replaces. Nothing written before enrollment,
or while not enrolled, is ever recorded, except within a gesture already open at
enrollment (U3). That exception is D2's design: C++ recorded only what changed
after the enrollment.

**Why.** A before-state the value never held makes undo write a value the user
never chose. C++ took the baseline from the live value from its first recorder
commit (`a16220c`).

### U3. Enrolling during an open gesture

**Invariant.** If a gesture is already open when a value is enrolled, the
enrollment treats it as open: writes until the close are tracked, not each
recorded, and the close records at most one step. A close with no open, seen or
seeded at enrollment, records nothing. The before-state is the value at
enrollment in C++ (tests pin "not the pre-drag value"); in Rust it is the value
at the gesture's open (D2).

**Why.** The open is announced only on the 0 → 1 edge, so a mid-drag enrollment
saw only the close and recorded a before-state of zero; undo then wrote a value
never held, through a full host gesture (`26f07ce`).

**Rust.** With D2, the gesture record carries its open value and the question
disappears.

Pinned by: `undo_recorder_test` "record() mid-gesture seeds the before-state
from the live value", "record() mid-gesture on a parameter seeds the
before-state from the live value" (its "not the pre-drag 2.0f"), "record()
mid-gesture with no further movement records nothing at the close".

### U4. A gesture is one step

**Invariant.** All writes inside one gesture produce at most one step: from the
value at open to the last value the user wrote before the close, recorded at the
close only if they differ. The after-value is never read from a cell the host
also writes.

**Why.** A drag is one undo step. Reading the after-value from the shared store
let a host write during the drag become the step (`4d83b5b`).

**Rust.** The parameter's gesture state records the user's last value (P12); the
outermost close emits a `GestureRecord` with both, unless a replay opened the
gesture (U9).

Pinned by: `undo_host_param_test` "host automation DURING a gesture cannot taint
the recorded step"; `undo_recorder_test` "a gesture that does not move the value
records nothing".

### U5. Writes outside a gesture

**Invariant.** Outside any gesture, a plain value records each committed change
as its own step, with the value it settled on (after any correction), and a
parameter records nothing. Either way the next step starts from the newest
value.

**Why.** Plain values have no host to protect. Recording the announced value
instead of the settled one made one corrected write into two steps, so the first
undo was a visible no-op (`f88b359`). The C++ fix and its test cover a
correcting listener connected before the enrollment
(`seam_UndoRecorder.h:770-778`; `undo_recorder_test` "one user set() that an
earlier clamp listener corrects is one undo step back to the start").

**Rust.** Constraints live in the write path, not in listeners, so the settled
value is simply what the write stored. Undo polls once per UI tick, so a
committed change is what one tick sees: a plain value's writes between two ticks
coalesce into one step, latest value wins, whichever thread made them (U14).
Undo, redo and jump tick first, so they undo a change made since the last tick.
Commits queue until a tick takes them, so the plugin ticks the history on every
UI tick, editor open or not. A commit keeps the value that its first write
replaced, so a write clones nothing for undo, and the history holds no value but
its steps'. Within one tick, steps record in the order their changes happened
(D36).

### U6. Transactions

**Invariant.** While a transaction is open, every recorded step joins one
history entry named by the outermost transaction; nested transactions join it;
an empty one leaves no entry; one that ends in an error keeps what it recorded
as one entry. Undo or redo inside an open transaction ends it, and later steps
form a new entry, which keeps the name of the transaction still open.

**Why.** One user operation that touches several values ("drop a sample") is one
step (`839facb`). In C++ the new entry had no name: JUCE's undo and redo begin
an unnamed transaction, and a step inside an open scope did not name it
(`seam_UndoRecorder.h:1553-1555`). The name of the operation the user is still
inside is the useful one.

**Rust.** The open-transaction depth lives on the history, not per recorder: C++
kept it per recorder and the grouping per shared history, so a second recorder
split another's transaction. A guard closes the scope on drop.

### U7. No-op writes record nothing, by a reflexive equality

**Invariant.** A write that leaves the value equal records nothing and keeps the
redo stack. Equality for this decision is reflexive: a value equals a copy of
itself, NaN payloads included.

**Why.** A no-op command after an undo must not destroy the redo. A NaN inside a
collection under `==` made it re-record and re-replay itself forever on the UI
thread (`be2d94d`).

**Rust.** An `UndoEq` trait, required by enrollment, so every enrolled type
states its equality. The standard numbers, strings, tuples, options, arrays and
collections implement it, and two macros write it for a plugin's own type with
its `UndoSize` (D8): `undo_by_eq!` from the type's `==`, and `undo_by_fields!`
field by field. The compiler checks that a type states one, not that it is
reflexive: `undo_by_eq!` takes the type's word that its `==` is. `undo_by_eq!`
also requires `Copy`, since it books a value at its size and a `Copy` type owns
nothing on the heap. For floats it keeps C++'s rule: equal when bit-identical or
`==`, so a NaN equals itself and −0 equals +0, and a write that only flips a
zero's sign keeps the redo. C++ guaranteed this only for trivially copyable
payloads (`seam_UndoRecorder.h:62-73`); `UndoEq` makes every enrolled type state
it.

### U8. The first change after a replay

**Invariant.** After an undo or redo, the next real change records the value the
replay left as its before-state.

**Why.** Edit, undo, edit recorded a stale before-state; undoing the second edit
landed on a state that never existed (`4d83b5b`).

### U9. A replay never records itself

**Invariant.** Applying a step never records a step for the value it drives.
History size and cursor move only by the undo or redo itself.

**Why.** A re-recorded replay inserts a phantom step whose push destroys the
redo (`9242759`).

**Rust.** The replay writes with `Origin::Replay`, which bumps change counters
but never records. A gesture a replay opens emits no `GestureRecord` at its
close, since nothing else would stop it recording a phantom step that destroys
the redo. In C++ the enrollment ignored its own replay's gesture
(`seam_UndoRecorder.h:814`), but during an undo or redo a second guard already
refused to record (`:880-881`, since `822d806`). Line 814 mattered for the
write-back at record time (U11), whose gesture would otherwise have recorded a
step inside the one being recorded. C++ needed a per-value flag that relied on
synchronous delivery, plus a first-in-first-out list of exact targets for
collections whose writes were deferred; both are moot.

Pinned by: `undo_recorder_test` "replay drives observers through set() without
re-recording"; `undo_host_param_test` "parameter replay brackets a complete host
gesture".

### U10. Writes caused by a replay

**Invariant.** A write caused by a replay (a derived value updated from the
replayed one) lands but records nothing, and the next step starts from the value
that it wrote.

**Why.** Effects re-run on undo, but they are not new user actions. Recording
them mid-replay broke every debug undo over the derived-value pattern
(`822d806`).

**Rust.** Each change carries the origin of its last writer beside its change
counter, for parameters, plain values and lists alike (D38). A derivation reads
the origin of the change it derives from and passes it on, through
`Value::set_from` or `List::derived`, and never records, whatever that origin is
(D43): its source's step covers it, and a replay of the source derives it again.
C++ never fixed the deferred case: `9242759` stopped a collection re-recording
its own deferred replay, but a write cascaded to another value from that
deferred drain still recorded a new step and wiped the redo
(`undo_reentrancy_test` "a cross-value write cascaded from a deferred replay
drain records as a new step"; `seam_UndoList.h:50-60`). C++ dropped a list verb
issued during a replay entirely while letting a scalar write land; Rust uses the
one rule above for every kind. A list verb that records nothing still lands, and
makes the list's earlier steps replay as nothing, since they index into contents
it changed.

### U11. What a replay does

**Invariant.** Undo and redo apply values through the normal write path, so
every surface follows and effects attached to the value re-run. A parameter
replay that changes the value is exactly one complete host gesture. A replay
that would change nothing does nothing. Recording a step writes nothing (D11).

**Why.** Strict hosts need a complete touch. Applying at record time fired an
empty host begin and end at every drag end and disrupted live slider drags
(`11ff831`).

In C++, recording did apply the step whenever the store had moved from its
after-value: JUCE's undo manager performs an action as it records it, and the
step's perform skipped only an equal value (`seam_UndoRecorder.h:146-149`,
`:172`). That happened on an enrolled parameter whose drag outlived a restore or
a host write, and wrote the drag's last value over it as one extra host gesture.
Rust does not carry it over (D11). The C++ form is pinned by
`state_persistence_test` "a mid-gesture restore: the drag wins, and its close
may fire one host gesture (enrolled) or none (not enrolled)" and
`web_parameter_attachment_test` "web bridge: a host write mid web-drag is
deferred until the drag ends".

### U12. Replays are atomic (new in Rust)

**Invariant.** While a replay is applying, undo, redo, jump, clear and record
requests are refused. A replay either completes and moves the cursor, or fails
and leaves a defined state.

**Why.** C++ left it undefined. A nested undo re-undid the same entry and moved
the cursor twice, marking an entry undone that was never replayed; an error
mid-replay left values and history disagreeing.

**Rust.** A history state machine (`Idle`, `Replaying`) returning
`HistoryError::Replaying`. Take the steps out, apply them with nothing of the
history borrowed, then commit. The only lock a replay takes of its own is D39's
load hold, around a parameter write. A panic during the apply leaves the machine
recoverable.

### U13. Stale steps replay as no-ops

**Invariant.** A step whose value was forgotten, dropped or reset stays in the
history but replays as a no-op. Values, lists and the history can be dropped in
any order, which is new in Rust: C++ required a parameter, value or collection
to outlive the recorder or be forgotten (`seam_UndoRecorder.h:1213`, `:1236`,
`:1311`), and only a list forgot itself (`seam_UndoList.h:86-90`). Each element
a step holds is freed exactly once.

**Why.** History outlives enrollments; a replay against a dead value is a
use-after-free (`a16220c`, `4adccfb`).

**Rust.** Steps hold `Weak` handles or generation-checked ids, and the history
holds enrolled values and lists weakly, forgetting one at the tick after its
last handle drops (D37). Consider showing stale entries greyed out rather than
as silent no-ops.

### U14. One history thread

**Invariant.** The history changes on the UI thread only. A burst of writes to a
plain value from another thread becomes one step per poll that sees it, latest
value wins.

**Why.** The history is a UI-thread object. C++'s undo manager was
message-thread-only, so the recorder marshalled writes from other threads onto
that thread, latest value wins (`a16220c`).

Pinned by: `undo_recorder_test` "an off-thread set() burst coalesces to one
recorded step".

### U15. Host exclusion

**Invariant.** Host automation, host restores and gesture-less parameter writes
never create, change or extend a step. A host write during a user's gesture
never becomes that step's before- or after-value, beyond being the value at the
open, and the gesture's close leaves it standing (D11). The host path has no way
to open a gesture.

**Why.** It is the product promise. In C++ it was structural: automation had no
path to the gesture signal. An enrolled parameter's close did write the drag's
value over a host write that landed during the drag (U11); an unenrolled one
left the host's value standing (`web_parameter_attachment_test` "web bridge:
without undo enrollment the deferred host write lands at drag end").

**Rust.** The top test priority: a property test interleaving random host
writes, program writes and gestures (property 6 in section 7).

### U16. Restores are not edits

**Invariant.** Writes made while restoring (a full restore, or a late
participant's apply) record nothing, and the next step starts from the restored
value. A plain value whose gesture is open across a restore records from the
restored value. A parameter's open gesture keeps its pre-drag before-state and
records the drag's last value, but its close writes nothing, so the restored
value stands (D11); undoing that step writes the pre-drag value, which predates
the restore. C++ called this "the drag wins": on an enrolled parameter the close
wrote the drag's value back over the restore (U11). History recorded before a
restore is cleared once the restore has applied; a late participant's apply
clears nothing; a restore that lands during a replay cannot clear mid-walk.

**Why.** Pre-restore steps replay over unrelated state: by index for lists, as
host gestures for parameters (`f88b359`, `6b9db53`).

**Rust.** Parameter restores write with `Origin::Restore`. For participants, the
session takes the applying mark for the plugin's `RestoreClock` (D19) on the UI
thread around each `apply`, and a plain value or list reads that thread's mark
when it records: no participant threads an origin through its setters, there is
no broadcast window to miss, and a worker thread's write during the apply
records as the worker's. A participant writes parameters through a sync, which
records nothing and tells the host no gesture (D49). The history reads the
clock's two counts on every operation (record, undo, redo, jump, listing) and
clears when either has moved (D7, D20). Under D13 the apply runs on a later tick
than the store, so the stored count is what keeps an undo pressed between the
two from replaying pre-restore steps; the completed count then drops any step
recorded in that window, which the pending restore outranks (S8). A load on
another thread cannot land between a replay step's check of the stored count and
its write (D39). No option keeps history across a restore (D7): list steps would
replay by index over new contents, and parameter steps over the restored values.

Pinned by: `undo_session_test` "a recorder watching the session records nothing
a restore writes", "a late registration's apply records nothing and clears
nothing", "clearHistory keeps an old list step from replaying by index over the
restored list".

### U17. Lists

**Invariant.** Each list verb (insert, remove, move, clear) is one step, or
joins the open transaction. Undo and redo restore elements by identity, not by
copy. Every element has exactly one owner at a time: the list while present, the
step while removed. An invalid or no-op verb (a move onto its own slot, clearing
an empty list) records nothing. A wholesale reset (loading) records nothing and
makes every earlier step inert; steps recorded after it replay as usual. A stale
index-based step replays as a detectable no-op.

**Why.** Move-only elements cannot round-trip through copies (`d78c6dc`,
`4adccfb`). Replays indexing past the end of a list shrunk out of band were
undefined behaviour (`7d1a44e`). The C++ list verbs restored by identity, but
`UndoList::update`, an arbitrary edit, recorded and restored whole-vector copies
(`seam_UndoList.h:280-299`).

**Rust.** `Option<Box<T>>` take and put inside the step gives single ownership.
A removed element is boxed as it leaves the list, so a verb waiting for undo and
a step are small whatever the element's size. Each used to have room for a whole
element inside it, even for an insert. A remove allocates once for the box,
whether undo tracks the list or not. Lists are the only collection kind; the C++
passive whole-collection snapshot existed to retrofit containers whose type
could not change. Give the clear step the same staleness guard as the others
(C++ did not). A verb made while a restore applies, or any verb through
`List::derived` (D43), goes stale like a reset. The list hands each batch of
verbs to undo with the generation they were made at, checked under the list's
lock at each replay. A step that finds the list holding a verb the history has
not taken yet, one another thread made after the tick began (D42's cut leaves
those waiting), drops that verb and goes stale with every earlier step of the
list (D41). A replay of a plain value drops its waiting commits the same way, so
another thread's write the replay wrote over never records on top of it.

### U18. The history listing

**Invariant.** The history reads as named entries: applied ones oldest first,
then undone ones in redo order. The applied entries are always a prefix and the
cursor is their count. An entry's name is its outermost transaction's; a step
outside any transaction takes the enrolled value's name; the entry steps join
after an undo or redo inside an open transaction takes that transaction's name
(U6). The listing's counter moves only when the listing visibly changes. Jumping
to index k leaves exactly k entries applied, through ordinary undo and redo
hops, seen by pollers as one change; out of range changes nothing.

**Why.** A history panel in two calls (`d2ddb1b`). C++ also named a natively
performed action by the name it was given, and left an entry opened without a
name empty, as after an undo inside a transaction (`undo_history_test` "history
names: nested transact is one entry, performed and enrolled steps keep their
names" expects `{Outer, Native, "", A}`).

### U19. A bounded history

**Invariant.** History is bounded: when the booked size of the steps passes a
soft cap, the oldest applied entries are dropped whole, never below a floor.
Each step books its size once, when recorded.

**Why.** Bounded memory. A size that changed after recording made the ledger
drift (`4da51a9`).

C++ booked a step as its action's size plus its two payloads, which the action's
size already holds, so each payload counted twice; heap a payload owned was not
counted (`seam_UndoRecorder.h:163`). The floor counted transactions, which are
Rust's entries, not steps (`juce_UndoManager.cpp:204-206`). The recorder's
comment called its defaults JUCE's own, "unbounded history, no transaction
floor", and said 0 meant no limit; JUCE's defaults are 30,000 and 30, and it
raises 0 to 1 (`seam_UndoRecorder.h:1154-1158`, `juce_UndoManager.cpp:102`).

**Rust.** D8: 30,000 units, a step booked at the bytes its stored values keep
alive (`UndoSize`, so a vector's heap counts) plus 32, and a floor of 30
entries, documented as what they are. Pruning drops whole entries, never single
steps out of one. A test records real edits and checks the entries kept against
the documented numbers, so a booking that drifts fails it.

[History](decision-history.md#u19-a-bounded-history)

---

## 3. Session (hapto-session)

### S1. One section per owner

**Invariant.** Each owner of saved state other than parameters saves one section
of the `extra` object under a stable, unique, non-empty key. Nothing to save
leaves the key out, and an empty `extra` is left out of the block.

### S2. The session does not own participants

**Invariant.** A registration is a handle; the session and the handle may end in
either order. A participant that leaves during a pass is skipped. An apply whose
session is gone does nothing.

### S3. Threads

**Invariant.** Save and restore run on any thread but the audio thread.
Participant code runs on the UI thread only. No lock is held while participant
code runs, a restore never waits for the UI thread, and the audio thread never
touches the session.

**Why.** Hosts save and restore from their own threads; participants are UI
objects.

### S4. Save reads snapshots

**Invariant.** A save never runs participant code. It writes each participant's
last capture (taken at registration, on change, or after an apply), in
registration order, then the sections nobody holds.

**Why.** A save that read live UI state from a host thread raced it: a data race
on UI state, which the C++ header warned "fails silently rather than loudly"
(`git show f88b359^:modules/seam_plugin/seam_PluginProcessor.h`, lines 164-168).

**Rust.** `Session::save` inserts the sections in key order, as learn's section
and the saved block's kept keys do, so the bytes are the same whatever order
participants registered in and whether or not some crate in the build turns on
`serde_json`'s `preserve_order`. A capture nested deeper than 125 levels, or
one that would grow the block past 64 MiB, is refused as it is taken and the
previous one stays saved, so a save never writes a block the same build cannot
load (D77).

### S5. Store now, apply later

**Invariant.** A restore stores every section at once, atomically across
sections, so a save straight afterwards returns exactly what was restored,
before any participant has applied. Participants apply on a later UI tick,
whatever thread the restore came from (D13). Restores that arrive before that
apply collapse into one apply of the newest.

**Why.** A host that saves right after loading must get the loaded state. In C++
that described an off-thread restore only: a restore on the message thread with
no pass running applied inline, before `restore` returned
(`seam_SessionRegistry.h:755-756`), so a save straight afterwards already held
each participant's re-capture.

**Rust.** An owed flag the UI tick drains replaces the C++ message hop. Since
every apply now waits for a tick, an undo between the store and the pass must
not replay pre-restore steps: the restore bumps the clock's stored count as it
stores (U16, D20).

Pinned by: `session_registry_test` "an off-thread restore stores the raw
sections at once and applies them on the message thread", "restores before the
hop coalesce: the newest section applies once, the hook runs once". The C++
inline case, which D13 drops: "a restore on the message thread applies inline,
before it returns".

### S6. The apply pass

**Invariant.** A pass applies each pending section in registration order (over
the participants registered when it began), re-capturing each participant after
its apply, then marks the restore completed once. It runs even with no
participants, so a plugin with only parameters can still clear its undo history.
Passes never nest: a restore that arrives during a pass gets its own later pass.

**Why.** A nested pass would apply an older section after a newer one.

**Rust.** "Completed" is the `RestoreClock`'s completed count (D7, D19), not a
callback.

### S7. Complete assignment, contained failures

**Invariant.** A restore assigns every registered participant: a missing key, a
missing or non-object `extra`, or a JSON `null` section means "reset to
defaults". A participant whose apply fails, for any reason, keeps its state, the
pass continues, and its raw section is kept unchanged for the next save (D14).
Nothing reaches the host.

**Why.** A restore must not depend on prior state (the parameters' rule too).
One bad section must not stop its siblings, cross the host boundary, or be
overwritten on the next save by pre-restore state; a newer build may have
written it.

C++ kept the raw section only when the apply, or the capture after it, threw
(`seam_SessionRegistry.h:449-459`, `:472`, `:481`). Its contract (`:114-115`)
and its shipped persistence participant (`seam_PersistenceRegistry.h:497-498`)
reset to defaults on data that did not decode, and the next save wrote the
defaults over it (`state_persistence_test` "an undecodable persisted entry
defaults that entry; setStateInformation does not throw"). Keeping the raw
section on any failure is the change (D14).

A JSON `null` section under a key no participant held was kept, claimed by the
next participant to register that key, and applied as "no section", which reset
it; an absent key left that participant alone (`seam_SessionRegistry.h:200-202`,
`:222`, `:237-247`; traced, untested). With `null` meaning absent, both cases
take D6's answer.

**Rust.** A panicking apply is contained as a failed one is, and the participant
is held: its raw section stays saved and its captures are ignored until a later
apply succeeds, since a panic can stop an apply halfway (D55).

### S8. A pending restore outranks live edits

**Invariant.** Between a restore being stored and its apply committing, a
participant's saved section is the restored one. A change notification from that
participant does nothing, and a capture in progress when the restore landed is
discarded.

**Why.** Otherwise an edit between an off-thread restore and its deferred apply
overwrote the restored section in saves, and a reload lost the restore.

**Rust.** One session-wide restore counter, the stamp (S9), read when an apply
or a capture starts. C++ guarded the capture with a boolean, which a restore
stored and applied during the capture slipped past. That needs the capture
itself to pump the message loop or call `restore` on the message thread, since
an apply runs only there and never nests (`seam_SessionRegistry.h:181-191`,
`:331-345`, `:755`).

### S9. The stale-apply stamp

**Invariant.** Every restore takes the next number from a counter that only
grows and stamps every section it stores. An apply reads the section and its
stamp, runs the participant without any lock, then commits (clear pending; saved
section becomes the re-capture, or the raw section if the apply failed) only if
the section still carries the same stamp. Otherwise a newer restore was stored
while the participant ran: its section stays pending and a later pass applies
it.

**Why.** Without it, an older apply's commit cleared the newer restore's pending
mark and saved its re-capture of the older state, so the newer restore never
applied. The newer restore can come from a host thread or from inside the apply,
and the older apply may itself be a late one (S10). A late registration never
stamps another participant's section: it stamps only the section it claims, with
the newest restore's number (`seam_SessionRegistry.h:232-254`), and a section
nobody holds carries no stamp until then (`:245`). Coalescing (S5) handles older
deferred applies; S8 handles user edits.

**Rust.** The stamp is the session's restore counter, read when an apply or a
capture starts; the commit, under the session's lock, does nothing if it moved
or a newer section is pending.

Pinned by: `session_registry_test` "a restore landing during an apply keeps its
own section and applies after" (removing the stamp check fails it), "off-thread
restores race releases, claims and late applies without losing or regressing the
section".

### S10. Late participants

**Invariant.** A section waiting under a key (restored before any participant
had it, or kept from a registration that ended) is claimed when a participant
registers that exact key, atomically with the registration, and applied before
registration returns, then re-captured. A late apply is restore-neutral for undo
(S12) but is not a restore: it marks no restore completed and clears no history.
A failed late apply keeps the raw section and the registration still succeeds. A
pass from the same restore never applies it a second time. With nothing waiting,
nothing is applied (D6 changes this to "reset to defaults" when the latest
restore lacked the key).

**Why.** Before `6b9db53`, a section for an absent participant was dropped, so
an editor opened after the host's restore lost its state. Completion stays off a
late apply because a registration can come minutes after the restore, and
clearing then would wipe the user's undo history.

**Rust.** The C++ rule "register last, in the most-derived constructor" is moot:
the participant is fully built before it registers.

Pinned by: `session_registry_test` "a participant registering after a restore
applies its restored section, then captures it"; `plugin_processor_test` "an
editor's session state is restored when it opens after the host restore, and
saved after it closes".

### S11. Kept sections

**Invariant.** When a registration ends, its last section stays in the session
unless it is null, "nothing to save" (an empty object stays: C++ tested for
void, not for empty, `seam_SessionRegistry.h:268`), is written by every save,
and is applied to the next participant that registers the key, over whatever
that object holds. A restore while the key is unheld replaces or drops it.
Sections no participant ever claims (from a newer build) are saved back
verbatim. A key is held or kept, never both, and hand-over is atomic: a
concurrent save sees a section exactly once. To forget a section: capture
nothing, mark changed, then end the registration, once no restore is pending for
it; while a restored section waits, the change does nothing (S8) and ending the
registration keeps the restored section (`seam_SessionRegistry.h:626-629`).

**Why.** An editor's layout must survive the editor closing before the host
saves. A session saved by a richer build must not lose data in a poorer one.

### S12. What a restore does to undo

**Invariant.** Writes made while applying restored state, in a pass or a late
apply, never become undo steps, and the next step starts from the values that
they leave. History from before a restore (not a late apply) is cleared once it
has applied.

**Why.** In C++ this was opt-in: a recorder kept restores out only after
`ignoreRestores` (`undo_session_test` "without ignoreRestores the same restore
records its writes"). In Rust every history does.

**Rust.** The applying thread's mark for the shared `RestoreClock`, and the
clock's stored and completed counts (D7, D19, D20, U16). The C++ window signal's
side effects disappear with it: an unrelated open drag on a plain value rebased
at the window's close (parameters were exempt, `seam_UndoRecorder.h:800`,
enrolled at `:1218`), and a recorder connected, in signal order, after an open
listener that registers a participant recorded that participant's apply.

### S13. Parameters first

**Invariant.** On load, parameters are assigned first and synchronously; the
session then receives `extra`, so a participant's apply sees restored parameter
values. A block that is not recognised writes nothing at all, parameters or
session.

**Why.** Participant state may derive from parameters. The C++ design spec
weighed applying parameters later on the UI thread and rejected it: the audio
thread would render pre-restore values and an immediate save would capture old
state (`docs/superpowers/specs/2026-07-30-json-state-persistence.md:576-580` in
seam-cpp).

Pinned by: `plugin_processor_test` "setStateInformation applies the parameters
before any session participant". That an unrecognised block leaves the session
alone is untested in C++; Rust pins it (`crates/host/tests/state.rs`).

---

## 4. MIDI learn (hapto-learn)

A user arms a target, moves a controller, and from then on that controller
drives the target. The C++ learn engine had no MIDI 2.0, pitch bend, aftertouch,
RPN, relative-encoder or pickup support; those are design questions (D10, D21,
D22), not contracts.

### L1. Registering a target is not mapping it

**Invariant.** Registering a target creates no mapping, except that a restored
entry held for its id lands then (L9; `seam_MidiLearnEngine.h:154-158`,
`:954-968`). Only mapped targets reach the audio thread's lookup, so its cost
follows the number of mappings, not of targets. A target has at most one source;
a new learn, set or restore replaces it. One source may drive any number of
targets, unless the user taught it to a remap (D143).

Pinned by: `midi_engine_test` "midi: an enrolled but unlearned target
contributes zero dispatch slots", "midi: one source may drive several targets".

### L2. What can be learned

**Invariant.** In C++: 7-bit control changes, and 14-bit NRPNs assembled from
controllers 99, 98, 6 and 38. Those four controllers never act as plain
controllers. Everything else is ignored. Reserved controllers block capture
only; reserved NRPNs block capture and dispatch; the four NRPN controllers block
both. The reservation policy is per instance. Controllers 101 and 100, the RPN
address, were plain learnable controllers and never reset the NRPN address
(`seam_MidiLearnConfig.h:81-84`; engine `:504-507`, `:698-713`).

**Rust.** The input is Universal MIDI Packets (D10 settles the scaling and
native MIDI 2.0 controllers; D21 the group and channel). An NRPN source is
either MIDI 1.0's four-controller NRPN or a MIDI 2.0 assignable controller,
numbered bank × 128 + index, so both bind the same way. MIDI 2.0's control
changes 98 to 101 mean nothing and are dropped, as JUCE's translator never
emits them; 96 and 97, which it passes through, are dropped too, since a MIDI
2.0 stream selects no number for them to step. Control changes 6 and 38 come
from MIDI 1.0 only while no number is selected on their channel, as a fader box
sends them, and bind as any controller (D114). A reserved NRPN is blocked
by refusing any mapping whose group and channel could hear it, so an any-channel
mapping of a number reserved on one channel is refused (D35). MIDI 1.0
arrives upgraded (D114): the upgrade keeps each group and channel's address and
data entry as D70 states, and learn keeps no MIDI 1.0 state of its own. Data
increment and decrement (96, 97) are never bound, unlike C++, and drive
nothing, since their value is a step for the selected number rather than a
position, so a binding would jump its target and follow every RPN's
increments; learn does not apply the step, which needs the value the receiver
holds. Reserved controllers block capture only, as in C++: `Config`'s
`reserved_ccs`, and the channel mode messages 120 to 127 unless
`reserve_channel_mode` is turned off, so a panic button pressed while armed is
not learned; a mapping made by hand still dispatches. VST3 delivers controllers
only as parameter changes; the VST3 exporter routes them to learn through hidden
proxy parameters (D22). 101 and 100, the RPN address, are never bound either.
Fix while porting: RPN data entry was dispatched as the last NRPN's value; an
NRPN sent with only its high byte topped out at 0.9922, never 1.0 (D30 settles
it); the NRPN parser stopped running while nothing was mapped or armed, so its
address went stale. The Rust crate also learns notes to parameters
(`Source::Note`), for instruments that map keys to parameters, though the C++
Seam never learned notes (D17). A note-on writes its velocity and a note-off
writes nothing; an arm states whether it takes a note.

Pinned by: `midi_source_test` "midi: a reserved CC range blocks capture only, on
the configured channel", "midi: a reserved NRPN range blocks capture AND
dispatch", "midi: the four parser-owned CCs are blocked in both directions";
`midi_engine_test` "midi: an MSB-only NRPN resolves as msb shifted, and a
partial sequence is dropped".

### L3. The learn flow

**Invariant.** Arming names one target; the last arm wins. The audio thread
stages the newest learnable message without locks. The UI thread's next poll
commits it as the mapping and disarms. A message from a blocked source is
refused and the target stays armed. Cancelling leaves the mappings alone.

**Rust.** Fix while porting: a staged capture carried no arm identity, so a
message staged for one arm could commit to the next. A re-arm leaves the armed
flag raised, and a block that read it before the re-arm still stages afterwards
(`seam_MidiLearnEngine.h:349-352`, `:487`, `:771-781`, `:795-818`); give each
arm a generation the audio thread stages with the message. An edit of the armed
target's mapping did not cancel the arm, so the next message overwrote the
user's edit; a blocked message later in a tick hid an earlier legal one, because
only the newest was kept. An NRPN captured from a high byte alone stays staged,
uncommitted, until a learn poll finds it unchanged since an earlier poll, once a
whole audio block after it has ended (D47), or a new high byte arrives without
one; a low byte for it upgrades the capture to 14-bit (D30). Over DIN, CC 6 and
CC 38 often straddle a block, and a poll between them would learn a 14-bit
sender as 7-bit for good. Rust refuses a blocked message on the audio thread,
before it reaches the staged slot, so it never hides an earlier legal one; a
waiting high byte stages as unsettled, so the poll does not commit an older
message it supersedes either. A MIDI 1.0 controller 32 to 63 that comes right
after the controller 32 below it, on the same group and channel, stages as that
one, the pair's high byte, so a 14-bit knob learns the half that does not wrap
as it turns; one with no high byte just before it stages as waiting, so a high
byte that follows wins (D70). A commit maps the message's own group and channel
through the identity curve, as C++ mapped its channel, and a mapping the ceiling
refuses ends the arm.

Pinned by: `midi_capture_test` "midi: arming captures the next message and
commits it on the poll", "midi: several captures before a poll commit only the
last", "midi: cancelling an arm leaves the table untouched".

### L4. The dispatch snapshot

**Invariant.** The audio thread reads mappings from an immutable snapshot,
sorted for lookup, built on the UI thread from the one authoritative table.
Anyone watching the mappings hears of a change only after its snapshot is
published. The audio thread reads without locks, allocation or reference
counting, and never frees. A replaced snapshot is freed on the UI thread once no
read can still hold it; the UI thread never waits for the audio thread.

The protocol, with C++'s orderings:

| Step | Thread | Operation | C++ ordering | Needed (access form; the fence form below is equivalent) |
| --- | --- | --- | --- | --- |
| Publish | UI | build the new table; retire the old one to a list; store the new pointer | release | **SeqCst** |
| Reclaim | UI | if any table is retired, load the reader count; free every retired table if it is 0 | acquire | **SeqCst** |
| Lease | audio | increment the reader count | acquire | **SeqCst** |
| | audio | load the pointer, then read the table | acquire | **SeqCst** |
| Release | audio | decrement the reader count | release | release |

**Why SeqCst.** The design's argument is "either the reclaim sees the reader's
increment, or the reader sees the new pointer". That is the store-buffering
shape, and acquire and release do not give it: they order only when a load reads
the other side's write, and here both loads can read old values. So the reclaim
can read zero readers while the reader loads the old pointer, and the UI thread
frees a table the audio thread is reading, including a call through a freed
sink. x86 can reorder the publisher's store and load; ARMv8 can reorder the
reader's increment and load (an acquire-only atomic add). Only a single total
order over the four operations, from SeqCst on each or a SeqCst fence between
each pair, forbids it. The release on the decrement and the acquire on the
reclaim's load stay: they make the reader's last access happen before the free.

Verified in `seam_MidiDispatchTable.h:112`, `:125`, `:159`, `:160`. No test or
thread sanitizer can see it, since it needs the reordering to actually happen; a
model checker sees it at once. Practically unreachable on today's hardware,
which is not the bar.

A reclaim can run in the same UI tick as the publish that retired the table (a
learn commit, or an edit from a listener the poll ran), not a tick later.

**Rust.** D9: a `triple_buffer` holds the published table, which meets this
invariant with no `unsafe` in Hapto: the audio thread takes the newest table
without waiting, and a replaced table drops on the UI thread at a later publish.
Both hold in `triple_buffer` 9.0.0's source: the reader's `read` is a relaxed
load and, when a table is waiting, one `swap(AcqRel)`, and the writer's `write`
drops the stale table its own buffer held. The writer's publish is a
`swap(AcqRel)` on the same atomic, so the store-buffering shape above cannot
arise. The buffers free when both ends have dropped, so the audio side's end is
dropped off the audio thread. The hand-written form below stays as the fallback,
unused, so neither it nor its models exist in the code.

The fence form, were the fallback needed: publisher `store(new, Release);
fence(SeqCst); readers.load(Acquire)`; reader `readers.fetch_add(1, Relaxed);
fence(SeqCst); published.load(Acquire)`. It would cost one fence per block. It
would be written this way because the `loom` model can check it: loom models a
SeqCst fence strongly enough for this shape but treats SeqCst accesses as
acquire/release, so the access form would fail the model while being correct.
The model would come with the table's first commit: one publish against one
lease, with a `loom::cell::UnsafeCell` payload that the free writes and the
reader reads, so loom flags an unsynchronised free directly; it must fail
without the fences and pass with them. A second model would cover two publishes
before one reclaim, and the loom limitation would be confirmed against the
version pinned then.

Pinned by: `midi_thread_test` "midi: a retired snapshot is not freed while a
reader holds one" (the reader count, not the ordering, which no C++ test can
reach).

[History](decision-history.md#l4-the-dispatch-snapshot)

### L5. The audio entry

**Invariant.** Learn runs once per block over the block's MIDI in order, applies
values at block granularity, and does not filter the MIDI the plugin itself
receives, unless the plugin makes learn exclusive (D142) or has remaps (D143).
It allocates nothing, and it never runs concurrently with itself: the parser and
the capture staging have one writer (`seam_MidiLearnEngine.h:56-58`). In Rust,
`&mut self` on the audio entry gives that.

Pinned by: `midi_engine_test` "midi: events apply in buffer order, so the block
ends on the last one"; `perf_alloc_gate_test` "midi: warm processMidi dispatch
is zero-alloc".

**Rust.** A test also pins that every packet reaches the processor untouched and
in order, SysEx7 included, since MIDI-CI rides on it (D24). An exclusive learn
removes only what D142 lists, so SysEx7 still arrives.

### L6. From controller value to target value

**Invariant.** A controller's value becomes 0 to 1 (in C++ `v/127` for a control
change and `v/16383` for an NRPN; Rust scales by D10), then passes the mapping's
curve (clamp, invert, skew, window; the identity curve changes nothing), then
the target's range, where the target's write snaps it (P2). Absolute jump only:
no pickup or takeover.

**Rust.** MIDI 1.0 values normalise centre-anchored and MIDI 2.0 values linearly
(D10), so 0, the centre and the maximum land on 0, 0.5 and 1 at every width.
Validate curves when they are made. C++ never did: a skew of 0 flattened the
curve to a constant, a negative skew gave values above 1 and infinity at 0, and
a window outside 0..1 gave out-of-range values (`seam_MidiSource.h:136-137`).

Pinned by: `midi_source_test` "midi: curve window, skew and invert transform as
documented".

### L7. Which origin a learned write uses

**Invariant.** A host-projected parameter is written on the audio thread in the
block the message arrived in, as a learned write (P8): no gesture, no undo, no
host notification (unless the relay is on, H4); surfaces follow on their next
poll. Any other target is written on the UI thread inside one gesture per burst,
so a sweep is one undo step. A burst opens once and closes once: after an idle
period (15 poll ticks), an unmap, a detach or the engine's end
(`seam_MidiLearnEngine.h:138-145`); a close that arrives inside the open lands
after it. Which tier a target uses is decided once, at registration.

**Why.** Learned control must reach the DSP without a UI round trip. It must add
no undo step on the audio-thread tier, and at most one per sweep on the UI tier
(`midi_membrane_test` "midi: a marshaled target follows one message tick later,
as one undo step").

Pinned by: `midi_membrane_test` "midi: a controller sweep over enrolled
parameters records NOTHING in undo"; `midi_engine_test` "midi: tiers are
resolved once, at enrollment".

**Rust.** Fix while porting: a UI-tier target had no "the user owns it" rule, so
MIDI wrote through a drag, merged into its undo step, and a steady stream held
the gesture open indefinitely. MIDI waits while the user's gesture is open, as
host writes do (P12).

A mapping drives a `TargetId`. A parameter is host-projected, so it takes the
audio tier. Any other state is a `Target` the plugin registers with
`Learn::register` under a key, the identity its saved mappings use, which no
parameter or other target may share. A burst is `begin`, the newest value each
poll tick that has one through `apply`, then `end`. While `Target::held` says
the user holds it, learn closes its own burst and leaves the value waiting,
checking before it takes the value, so it never takes one it cannot apply.

### L8. Mapping changes take effect at once

**Invariant.** A mapping edit, including one made from code the poll itself
runs, takes effect on the UI poll at once: a dropped target closes its burst
once and the poll never drives it again; the others still drain. The audio
thread sees the edit at its next lease, so a block already in flight can write a
target once more after the edit returns, and the snapshot must own every target
it can reach. A value staged before a mapping was cleared never lands, except
one staged by a block already in flight on the old snapshot, a one-block window
(`seam_MidiLearnEngine.h:1132-1141`); a newly mapped target starts empty; a
deferred retry applies the newest value. In C++ the retry re-raised its pending
flag with a read-modify-write, since a plain store there loses an update. Rust
has no retry (below); loom model 3 checks the staging slot instead.

**Why.** C++ held a caller-owned target by raw pointer and documented that it
must outlive the engine (`seam_MidiLearnEngine.h:159-162`, `:290-293`). Its test
of a call after detach is marked as failing (`midi_thread_test` "midi: a
caller-owned sink is never called once detach() has returned", `[!shouldfail]`),
and an engine-owned target took exactly one call after detach
(`midi_thread_test` "midi: an engine-owned sink outlives a block in flight and
goes at reclaim").

Pinned by: `midi_engine_test` "midi: a target dropped mid-poll is closed once
and never driven again", "midi: a value deferred by an undone open does not
outlive a later clear".

**Rust.** Learn calls a target only while it holds itself mutably, inside `poll`
or an edit, so a target that reaches its learn, through the session's
`Rc<RefCell<Learn>>` say, cannot edit the mappings from inside the call: the
borrow refuses. So C++'s re-entrant edits, and the retry that one of them
needed, do not exist. The table owns each UI-tier target's staging slot through
an `Arc`; every mapping, a re-point included, gets a fresh slot, so a value
staged under an earlier mapping never lands, with no one-block window. The slot
is a value and a pending flag; loom model 3 checks that a take seeing the flag
reads at least that value, so the newest value is the last one applied. The flag
is raised with a read-modify-write; a store would be correct under the memory
model, but loom 0.7.2 can lose a plain store racing a swap and report an outcome
the model forbids.

### L9. Saved mappings

**Invariant.** Mappings save as the `midiLearn` session section: schema 1, a
list sorted by target id, channel -1 meaning any, the identity curve left out. A
restore replaces every mapping in one publish, drops a bad entry on its own
without failing the rest, and restores routing, never values. An entry for an id
not registered yet is held, saved back unchanged, and applied when that id
registers, under the same checks a restore makes (`458b983`). A mapping ceiling
refuses only new mappings; re-pointing one is free and held entries take no
slot.

**Why.** A session opened before the editor or a dynamic target exists must not
lose its mappings.

**Rust.** Each entry also stores the UMP group, −1 meaning any (D21), and for an
NRPN whether its capture saw a low byte (D30), from schema 1: `{"schema": 1,
"mappings": [{"target", "kind" (cc, nrpn or note), "group", "channel", "number",
"coarse"?, "curve"?}]}`, sorted by the target's key: a parameter's key, the key
a `Target` registered with, or `remap/` and a remap's key (D143). A held entry
is kept as saved, unknown fields included. A section of another schema clears
every mapping and held entry and is then refused, so no earlier project's
mapping routes MIDI and the session keeps the section for a build that reads it
(D14, D71); C++ cleared the table. `Learn::attach` registers learn as the
session's `midiLearn` participant; an edit made inside learn's own methods
reaches the session at its next tick (D44). A restore ends any arm, since it
edits every mapping (L3). Detaching a target holds its mapping as a held entry
under its key (D54); `unmap` removes one. Ids and slots are 32-bit at least: C++
used 16-bit slot indices, which wrapped past 65,535 and made curve 65,535
collide with "no curve". Reaching that took a mapping ceiling above 65,535,
which nothing checked (default 4,096, `seam_MidiLearnConfig.h:64`; read only at
`seam_MidiLearnEngine.h:1041`).

Pinned by: `midi_persistence_test` "midi: a save before the target enrols writes
the restored entry back unchanged", "midi: a held entry takes no ceiling slot,
so an edit before it lands can take the slot".

### L10. Learn in the menu and the poll

**Invariant.** Learn contributes menu items (learn, cancel, clear, set
controller) only for registered targets, by namespaced id; an invoke resolves
the target by id and must check the target is the one the menu was built for
(C++ matched by id alone). The learn poll runs only while a target is armed, a
mapped UI-tier or relayed target exists, or a snapshot awaits reclaim, and a
steady tick allocates nothing.

**Rust.** With `triple_buffer` (D9) no snapshot awaits reclaim: a replaced table
drops at a later publish. `Learn::poll` runs whenever the plugin calls it, once
per UI tick; idle, it is one check per mapped UI-tier target and allocates
nothing, which meets the rule. The menu half is D134's. A parameter's menu
has Learn and Forget while learn can drive the parameter, each bound to the
parameter whose menu it is in, and learn's item that sets a controller by
hand isn't offered.

Pinned by: `midi_menu_test` "The engine contributes nothing for a target it
never enrolled"; `perf_alloc_gate_test` "midi: an idle poll tick with mapped
targets is zero-alloc".

[History](decision-history.md#l10-learn-in-the-menu-and-the-poll)

### L11. A learning plugin declares MIDI input

**Invariant.** A plugin that uses learn takes MIDI input. Otherwise arming never
learns, and nothing says why.

**Why.** In C++ nothing checked: the engine never asks whether the plugin takes
MIDI, and `acceptsMidi` has followed the build's MIDI-input flag only since
`f88b359` (it was always false before). Pinned by `plugin_processor_test`
"acceptsMidi follows the target's NEEDS_MIDI_INPUT; outside juce_add_plugin it
is false" and `accepts_midi_input_test`.

**Rust.** `hapto-host` will refuse a plugin that enables learn with `midi_input:
false`, which is new in Rust. The exporters do not check it yet.

[History](decision-history.md#l11-a-learning-plugin-declares-midi-input)

---

## 5. The saved block and the host boundary (hapto-host)

### H1. The saved block

**Invariant.** The plugin's saved state is UTF-8 JSON with no byte-order mark or
framing: one object with `haptoStateVersion` (an integer, currently 1),
`parameters` (a flat object from key to value in real units) and `extra` (the
session, left out when empty), in that order. In Rust a second version,
`pluginStateVersion`, follows the first (D84). Bool parameters write
`true`/`false`, a discrete parameter with an integral value writes an integer,
everything else a double that round-trips the f32 exactly. Only host-projected
parameters are written, in P10 order (`seam_StateJson.h:148-166`). A save may
run on any thread but the audio thread and reads only the stores and the
session's snapshots. That a choice is written as an integer is untested in C++:
the round-trip test checks the values, not the JSON types.

**Why.** Real units keep meaning across range edits; flat keys survive group
moves.

**Rust.** Byte-identical output to the C++ writer is not needed unless something
compares bytes; any reader of the same JSON gets the same values. Blocks saved
by the C++ Seam, and the JUCE wrappers around them in each format, need not load
(D5). The writer fixes the key order itself, since `serde_json`'s default map
sorts keys, and the unknown ids a load kept follow the declared parameters (D4)
and the unknown top-level keys follow `extra` (D80).
`hapto_host::SavedState` holds the parameter set, whose clock its load marks
(D52), and the session, and saves and loads from any thread but audio. The
discrete parameters are bool and choice (P17), so a choice writes its index as
an integer and a stepped continuous range writes a double, 2.0 say.
`haptoStateVersion` is Hapto's frame, at 1, and `pluginStateVersion` the
plugin's own schema, 0 unless the plugin raises it with a migration, which
upgrades a block of an older plugin version before it loads (D80, D84).
`serde_json`'s `float_roundtrip` reads every double back to the bits it was
written from, so save, load, save writes the same bytes for any double in a
section or a kept key; without it about one value in ten drifted
by a bit on every load.

[History](decision-history.md#h1-the-saved-block)

### H2. Loading tolerates anything

**Invariant.** A block that is not recognised (empty, binary, longer than 64 MiB
or one that would save back longer, not JSON, not an object, followed by any
byte but JSON whitespace and NUL padding, a version that is missing, not a whole
number or below 1, in Rust a plugin version that is there but not a whole number
from 0, `parameters` not an object) writes nothing and raises nothing in the
plugin, and the host is told the load failed where its format can hear it (D66,
D72). A recognised block assigns every parameter: a missing value, a mistyped
one (a string, array, object or null), a non-finite one, or one outside f32's
range takes that parameter's default; anything else goes through the restore
write (P8), which snaps and clamps it to the parameter's range. A number past
f64's range, anywhere in the block, reads as null, so only that value is refused
and the rest loads. A whole-number version written as a float (1.0) loads, and
one past u64's range reads as the largest. A newer version of either loads
best-effort, never refused; an older plugin version is first upgraded by the
plugin's migration, when it has one (D80, D84). The same block always produces
the same state, learn's routing included (D71), whatever the instance held
before.

**Why.** Reproducible preset and session recall. This deliberately differs from
keeping the current value for a missing key: a load must not depend on prior
state. C++ accepted a bool, an integer or a double for a parameter of any kind
(`seam_StateJson.h:117-135`), and read a block with a byte-order mark, in
UTF-16, or with bytes after the closing brace (`juce_String.cpp:1997-2012`,
`juce_JSON.cpp:82-93`).

**Rust.** D4: keep unknown keys and save them back. A load replaces the kept
set, so the state never depends on an earlier load. JSON whitespace around the
object is part of the JSON text, which `serde_json` reads, so it loads; only NUL
padding is trimmed apart from it.

Pinned by: `state_persistence_test` "a block that omits an id restores that
parameter to its default, not its previous value", "corrupt and empty blocks are
tolerated: zero writes, no crash, no assert", "a newer format version and
unknown root keys still restore every known parameter".

### H3. Restore ordering

**Invariant.** Load: recognise the block or stop; assign every parameter
silently; hand `extra` to the session (store now, apply later); surfaces catch
up on their next poll. A restored value that lands during a drag stands until
the drag writes again, and the drag's close writes nothing (D11). In C++, on an
undo-enrolled parameter whose drag changed the value, the close wrote the drag's
last value back over the restored one as one extra host gesture
(`seam_UndoRecorder.h:834`, `:172`); unenrolled, the restored value stood.

**Rust.** The load bumps the `RestoreClock`'s stored count before its first
parameter write and again with each one (D39), so an undo between the parameter
writes and the session's store replays nothing from before the load (D20). The
session's store bumps it again; one load moving it many times is harmless, since
undo clears on any move.

Pinned by: `state_persistence_test` "a mid-gesture restore: the drag wins, and
its close may fire one host gesture (enrolled) or none (not enrolled)" (the C++
form); `plugin_processor_test` "setStateInformation applies the parameters
before any session participant".

### H4. The learn host relay

**Invariant.** Telling the host about learned writes is off by default. When on,
it brackets each burst as one host gesture (begin, the latest value per tick,
end on idle), skips a burst that starts while the user holds a gesture, stands
down at the tick when a drag has begun mid-burst, and always sends begin before
end.

**Why.** Most hosts do their own MIDI mapping and do not want a competing edit
stream. C++ checked for a drag only on a tick that carried a value
(`seam_MidiParameterTargets.h:151-161`, `seam_MidiLearnEngine.h:872-905`).

Pinned by: `midi_membrane_test` "midi: the host-notify relay is off by default",
"midi: the opt-in relay brackets a burst in exactly one host gesture", "midi:
the relay stays out of the way while the user owns the value".

**Rust.** Learn's `Config::tell_host` turns the relay on, and the processor's
own `AudioParams::edit` shares it (D144). The relay only notifies; it never
stores again. The C++ relay re-entered the host write from the UI thread, which
could overwrite a newer value the audio thread had stored, and sent the
unsnapped value for stepped parameters. The Rust relay tells the host the
snapped value that the store holds, and nothing of a write that a later one
replaced. A burst ends about a second after its last value, and stops telling
the host at the tick when a gesture opens, whether or not that tick carries a
value. In CLAP the relay would be output events from `process`.

### H5. Smaller boundary rules

**Invariant.** The bypass parameter is the one the host drives as bypass. A
plugin declares a single program and program calls do nothing. Whether it takes
MIDI input comes from one declaration. A parameter's host name and unit come
from the same declaration the page uses. A parameter's host index is its
declaration-order position (P10), and its host id a hash of its key (D31), both
available before any editor exists.

**Not determined here.** How JUCE wraps the block in each format's state
container. It does not matter, since Rust does not load C++ blocks (D5).

---

## 6. The page (hapto-bridge, page)

### B1. The page seeds after subscribing

**Invariant.** The page installs its listener, then announces itself with
`ready`, again every second until it is answered (D79); the native side answers
with every parameter's state and every value the plugin binds for its page
(D106). Changes after that arrive one by one. A page built against another
protocol version stops: it drops writes and rejects calls rather than
misreading messages. The native side answers a `ready` of a version it
cannot serve with a `reject` carrying its own version, which is what stops the
page, and a `ready` decodes whatever a newer page adds to it, so the reject
always reaches it (D78). The native side is `Dispatcher` in `hapto-bridge`; the
page's half is `page/`.

**Why.** P14, at the page boundary. The single seed of every parameter and the
version stop are new in Rust. In C++ each page control subscribed to its own
parameter's event, then asked for that parameter's state
(`seam-web-client.js:94-115`); `page.ready` was only a command an example
registered to hide its splash (`seam_WebUIHost.h:436-447`); and no message
carried a protocol version.

Pinned by (the C++ form): `useSeamParam.test.ts` "requests a fresh reflect on
mount"; `web_parameter_attachment_test` "web bridge: a write racing the
page-load seed's read still reaches the page".

### B2. A drag owns the control

**Invariant.** The native side answers every `set`, `gestureEnd`, `step`,
`reset` and `enter` with the
parameter's state, changed or not (D15). While a control's drag is open, a
reflected change never overwrites the value the user is dragging. When the drag
ends, the control shows what arrived during the drag, then the answer to its
end, which is the store. A one-shot set shows the user's value until its answer
arrives. A control unmounted mid-drag sends the end before it goes. Each control
sends its own begin and end; the native side collapses them (P11), which is new
in Rust. A one-shot set outside a drag gets its gesture on the native side.

**Why.** An echo of a value the drag is about to pass fought the user. A drag
left open by an unmount kept the host in automation-write mode for that
parameter indefinitely. Host writes and restores that landed during a C++ drag
were already held back on the native side and reached the page after the release
(`web_parameter_attachment_test` "web bridge: a host write mid web-drag is
deferred until the drag ends", "web bridge: without undo enrollment the deferred
host write lands at drag end"). What the C++ page lost was the snapped value of
its own edits, whose echo the native side suppressed
(`seam_WebParameterAttachment.h:159-177`, `seam_ReflectCoalescer.h:98-104`), and
any other change that arrived during the drag, which the page hook dropped
(`useSeamParam.ts:100-102`).

C++ bound one native attachment per id, with a single drag flag
(`seam_WebParameterAttachment.h:137-144`, `:182-187`); a second bind got the
first attachment back (`seam_WebUIHost.h:849-858`). Two page controls on one id
therefore did not collapse: the second control's begin did nothing, and the
first control's end closed the gesture for both. Neither saw the other's drag
values, since they shared the suppressed echo.

**Rust.** The bridge answers each `set` and `gestureEnd` from its watch on the
id, polled and then read (P12), never from the store directly: while another
surface's gesture is open on that id, the store may hold a host write every
surface is holding back. So the answer to an end is the store only when that end
closed the last gesture open on the id.

### B3. The page is typed from the declarations

**Invariant.** Every id a page passes (parameter, event, command) is checked
against the generated types, with the id as the hook's only type parameter, so a
typo is a compile error.
A parameter's hook is typed by its kind (D125), and a command's by its method's
arguments and result (D126).

**Why.** Before v0.6 the hooks defaulted the map, so a bare call accepted any
id: TypeScript inferred a map containing whatever id was typed
(`types.test-d.ts:325` keeps that case for the raw hooks). v0.6 bound the map
once, in a factory (`ad03e49`). v0.7 still exported untyped `invoke`,
`bindParam` and `bindEvent` (`index.ts:46-57`), which Rust must not.

### B4. Decoding never guesses

**Invariant.** A message whose field has the wrong type or range is rejected,
never truncated or wrapped: 3.7 is not a valid integer, and neither is a
negative or oversized one. Absent and null are the same on both sides, and the
generated types say so.

**Why.** The C++ codec cast any double into an integer field (3.7 became 3, wide
values wrapped, out-of-range was undefined behaviour), and encoded an absent
optional as JSON `null` under a TypeScript type that said `undefined`, so a page
checking for `undefined` missed every absent value.

**Rust.** serde rejects the mistyped number; ts-rs types an `Option` as `T |
null`. A `set` whose position lies outside 0 to 1 is refused too, and the page
limits a position to that range before sending it. Tested in
`crates/bridge/src/protocol.rs`.

### B5. A `ready` starts a new page session

**Invariant.** Each `ready` starts a page session, which holds every gesture the
page opens. A new `ready` from the same WebView (a reload, in development or
after a crash) or the WebView going away (the editor closing) ends the old
session first: every gesture it left open closes, once, before the new `ready`
gets its snapshot.

**Why.** A page that reloads mid-drag never sends the drag's end. C++ closed a
page drag only at that control's next begin or end, or when the attachment was
destroyed with the editor (`seam_WebParameterAttachment.h:123-125`, `:137-143`,
`:182-185`). Nothing reacted to a reload, and the attachment survived it, so the
host stayed in that gesture until the editor closed, and the reloaded page's
one-shot sets on that parameter joined the stale drag (`:170-174`). Traced from
code; no C++ test covers a reload.

**Rust.** The session owns the page's gesture tokens (P11), so dropping it
closes them. Hot reload in development (D26) reloads the page often, so it
depends on this rule. A page sends `ready` again until it is answered (D79), and
holds every write until then, so no write comes before a repeat: each `ready`
may start a new session without the native side telling a repeat from a
reload.

### M1 to M3. Menus

**Invariant.**

- **M1.** A menu is flat, renderer-neutral data: items with namespaced string
  ids and parent-id nesting, in contribution order, invoked by id, never by
  position. One target identity is shared by every surface.
- **M2.** Contributors are asked in registration order and append items only for
  targets they recognise. Ids and prefixes are unique: a collision is an error
  (C++ asserted prefixes in debug only, `seam_MenuRegistry.h:270`, so in release
  a second contributor's items could not be invoked; it never checked item ids).
  An invoke routes by the id's prefix to one contributor, which re-checks its
  target, so a stale invoke is safe; "handled, nothing to do" differs from "not
  handled".
- **M3.** Reset to default is a user edit inside one gesture (one host begin and
  end, one undo step), offered disabled when the value is already at its
  default. MIDI learn contributes items only for enrolled targets; its actions
  change mappings, never the target's value, and are saved through the session.

**Why.** A right-click menu that works the same on the page and natively, and
that a stale click cannot misroute.

**Rust.** Menus cross the bridge as data, and a choice comes back by its id, as
D134 says. The page's items have ids that no other item of the page has, but
a host's items are named by their place in the host's menu. The protocol
carries a menu as a tree, where M1 has a flat list, because the host's menu
and the system's are trees. Hapto's own items are Learn and Forget, and a
Reset is the page's own item, so M3's Reset, offered disabled at the default,
is left to the page.

---

## 7. Properties the Rust tests check

Property tests generate the inputs; each property held in C++ as examples only.
Two are exceptions in Rust: property 7 is pinned by examples, and property 10 by
a seeded loop of threads, which `PROPTEST_CASES` does not reach.

1. Snapping is idempotent: a value snapped twice equals the value snapped once,
   for every kind.
2. One gesture: any writes inside one gesture give at most one step; it exists
   if and only if the final value differs from the value at open; undo gives the
   open value. For parameters and plain values (D29) alike.
3. Transactions: one entry per outermost transaction that recorded anything;
   undoing it restores every touched value.
4. Replay is pure: any sequence of undo, redo and jumps leaves the entry count
   unchanged, and the state after k applied steps is the same however k was
   reached.
5. Edit after undo: the new step's before-value is the value after the undo.
6. Host exclusion: with random host writes, program writes and gestures
   interleaved, the step count is the number of gestures with a net user change,
   and no host-written value is ever an after-value.
7. No-op writes keep redo, NaN payloads included.
8. Host gesture balance: any interleaving of begins and ends on several controls
   reaches the host as balanced, non-overlapping begin and end pairs per
   parameter.
9. Two surfaces, one dropped: the survivor follows every later host write (P15).
10. Session: random restores, registrations and releases racing saves never lose
    a section, never save an older section after a newer one, and the last
    restore wins.

---

## 8. What does not carry over

| C++ mechanism | Why Rust drops it |
| --- | --- |
| Synchronous signals: membership snapshots, a lock held across delivery, destroy-during-delivery rules, re-entrant writes from a listener | Nothing is announced synchronously; surfaces poll. |
| The reconcile pump, its timer, adaptive rate and NaN-seeded shared tracker; "inert until bound" | A change counter per parameter and a last-seen counter per surface. |
| The thread-hop marshal and its staging | The UI reads on its own thread when it polls. |
| The per-value replay flag and the replay target queue | Writes carry `Origin::Replay`. |
| The undo cascade guard and its deferred-drain window | Derivations inside a replay write with `Origin::Replay`. |
| The restore window as a broadcast signal, and its listener-order side effects | `Origin::Restore` and a shared `RestoreClock` (D19). |
| Passive whole-collection snapshots for containers that could not change type | Lists are the only collection kind. |
| Name collisions from fusing two class hierarchies (step count, text parsing) | Distinct names, and 0..1 conversions only in exporters. |
| "Register last in the most-derived constructor"; handle members declared last | A participant is fully built before it registers; `Drop` order is explicit. |
| Keeping refused objects alive so returned references stay valid | Errors, and owned values. |
| Exception swallowing in gesture close and listener calls | `Drop` must not panic; exporters catch panics at the boundary. |
| A JUCE value adapter (two-way binding to a foreign value type) | No foreign value type to adapt. |

---

## 9. Bugs found in the C++ Seam

None of these were fixed in `seam-cpp`; each is a rule above, so the Rust design
cannot reproduce it. "Traced" means derived from reading the code; nothing was
run for this transfer.

| Where | Bug | Status | Rule |
| --- | --- | --- | --- |
| Reconcile pump | No per-target registration count: two views on one parameter, one destroyed, the survivor stops following host writes | confirmed in code, untested | P15 |
| Snapping | Snap then clamp: when the end sits less than half an interval past the last lattice point, writing the end, a host 1.0 or a reload lands on that lattice point | confirmed by arithmetic; no test writes the end | P2 |
| UI bindings | Views keep the announced value, not the stored one | traced, untested | P16 |
| Learn dispatch table | Publish and lease can reorder; the reclaimer can free a snapshot the audio thread is reading | confirmed by the memory model | L4 |
| Learn | RPN data entry read as an NRPN; high-byte-only NRPN tops out at 0.9922; parser skipped while idle | confirmed | L2 |
| Learn | Arm read once per block; edits do not cancel an arm; a blocked capture hides a legal one | confirmed | L3 |
| Learn | Curves never validated (a skew of 0 flattens the curve, a negative one exceeds 1); 16-bit slot indices wrap once the unchecked mapping ceiling passes 65,535; menu resolves by id alone; MIDI writes through a user's drag on a UI-tier target | confirmed | L6, L7, L9, L10 |
| Learn | A caller-owned target is held by raw pointer: a block in flight can call it after `detach` returns | confirmed; a `[!shouldfail]` test pins it | L8 |
| Undo | Undo during a replay moves the cursor twice; redo during a replay moves it +1 then −1, so the undone entry lists as applied and the redone one as undone | traced, untested | U12 |
| Undo | A write cascaded to another value from a deferred replay drain records a new step and wipes the redo | confirmed; a test pins it as the C++ behaviour | U10 |
| Undo | A list verb from the list's own listener during a restore is a use-after-free | traced, untested | U17 |
| Undo | Watching restores from inside an open restore window records the rest of it | traced, untested | D7 |
| Undo | Double enrollment of a scalar records two steps per edit in release | confirmed | U1 |
| Undo | Transaction depth per recorder, grouping per shared history | confirmed | U6 |
| Undo | A list clear's undo has no staleness guard | confirmed | U17 |
| Session | A restore stored and applied during a capture is overwritten by that capture (the capture must pump the message loop or call `restore` on the message thread) | traced, untested | S8 |
| Learn relay | Re-stores from the UI thread and can overwrite a newer value; sends unsnapped values | confirmed | H4 |
| Parameters | Gesture begin and end checked against host attachment separately | theoretical | P11 |
| Parameters | During a drag, a user write equal to a host write not yet shown is dropped from undo | confirmed | P5 |
| Parameters | A hosted parameter reports the host's step sentinel through its base type | latent | P17 |
| Parameters, menus | A one-entry choice, and a menu prefix collision, only checked in debug builds; menu item ids never checked | confirmed | P2, M2 |
| Page codec | Any double cast into an integer field; absent encoded as `null` under an `undefined` type | confirmed | B4 |
| Page attachment | Two page controls on one id share one drag flag: the second control's begin is ignored and the first control's end closes the gesture for both | confirmed in code, untested | B2, P11 |
| Page attachment | A page control never sees another page control's drag values on the same id: both share the attachment whose echo is suppressed | confirmed in code, untested | B2 |
