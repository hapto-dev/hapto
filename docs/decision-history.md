# Decision history

How the decisions and rules of [the decision record](decisions.md)
were reached, and how they changed. The record states what holds now; this file
keeps the path there: who decided, what an earlier form did, and which review
or audit moved it. Each entry was its record section's paragraph headed
**Status and history.**, joined by the history clauses its other paragraphs
carried. Each links back to its section, and the record's summary table keeps
each decision's status. A decision or rule with no entry here has no history
beyond its section.

This file is closed. It runs to the first commit on `main`, and the audits,
reviews and stages it names left no other trace in this repository. A decision
or rule changed since then has its history in the commits that touched its
section of the record, which `git log` on the record shows.

The entries use these words:

- **The first form**: the code as first built, before a later change. "The form
  before" and "the form between" name later forms that were changed too.
- **Decided by the owner**: the owner chose or confirmed it. **The
  implementer's choice**: chosen while building it, and not yet confirmed.
- **The audits**: two audits of the repository on 2026-11-05, "the first audit"
  and "the second audit". An id such as HB-1 or ST-5 names one of their
  findings.
- **The review**: the review of the work that built the code in question. "The
  step 1 review" and "the step 4 review" closed those steps of the third stage.
- **Stage 2** built the core crates; **stage 3** builds the exporters, the JUCE
  adapter and the comparison against plain JUCE.

## Decisions

### D6. A participant that registers after a restore

[The decision](decisions.md#d6-a-participant-that-registers-after-a-restore)

Worded after the 2026-11-05 audits, which found the second participant's case
(ST-7); the code is as decided.

### D8. The history bound

[The decision](decisions.md#d8-the-history-bound)

The first form booked `size_of` alone, so 800 edits of a 64 KiB value kept 46
MiB under the default bound (the first audit's finding 5). Decided on
2026-11-03; amended after the 2026-11-05 audits; confirmed by the owner on
2026-11-07.

The byte cap that overrides the floor was a reviewer's suggestion in the second
audit.

### D9. Sequential consistency of the learn dispatch table

[The decision](decisions.md#d9-sequential-consistency-of-the-learn-dispatch-table)

Confirmed in `triple_buffer` 9.0.0's source when learn's table landed
(`seam_learn`'s snapshot module says where).

### D10. Learn over MIDI 2.0

[The decision](decisions.md#d10-learn-over-midi-20)

Stage 2 left pitch bend unlearnable.

### D12. Host step metadata for a stepped range

[The decision](decisions.md#d12-host-step-metadata-for-a-stepped-range)

The 2026-11-05 audits found that the C interface passes no step count for a
continuous range (RD-4).

### D16. Where the WebView pieces live

[The decision](decisions.md#d16-where-the-webview-pieces-live)

`seam-webview` was planned for stage 3.

### D18. Earlier in-house code

[The decision](decisions.md#d18-earlier-in-house-code)

When this was decided, the example plugin was the plan's first bar.

### D19. The restore counter and the applying mark

[The decision](decisions.md#d19-the-restore-counter-and-the-applying-mark)

The first form kept the mark on the clock, so a worker's `Value::set` during a
UI apply recorded nothing and took the restore's origin (ST-5). Decided on
2026-11-03; amended after the 2026-11-05 audits; confirmed by the owner on
2026-11-07.

Storing the applying thread's id in the clock was ST-5's suggestion.

### D22. Controllers reaching learn in VST3

[The decision](decisions.md#d22-controllers-reaching-learn-in-vst3)

Decided by the owner, the MIDI 2.0 pool included. The check in Cubase, first
planned for the exporter's MIDI work, ran early as a probe plugin on
2026-11-06 and passed. It found that Cubase asks only `IMidiMapping2` when a
plugin has it, so the grid, first listed through `IMidiMapping` alone, is
listed through both. Recorded 2026-11-12.

On 2026-12-12 the MIDI 2.0 list gained the registered controllers that a
plugin ties to its parameters, before the pool's proxies (D150).

### D24. Answering MIDI-CI

[The decision](decisions.md#d24-answering-midi-ci)

The standalone app's part was built on 2026-12-12, once the MIDI device layer
could name each packet's input (D115). The implementer chose these while
building it, and the owners have not confirmed them:

- The engine carries each message's port, its first packet's, through the
  take and the inbox, and each reply's destination through the replies'
  queue. The app could have routed each reply by the initiator's MUID with no
  change to the engine, but that sends a reply to the wrong port when one
  initiator sends inquiries on two ports.
- A report of a change that the plugin made itself goes to every output that
  pairs with an open input, as a hardware device sends it on its one output.
  Sending it only to the outputs whose inputs sent MIDI-CI was the other
  choice.
- The app opens the paired output of each open input as the input opens, so
  the first reply never waits for its output to open. Opening it once the
  input sends MIDI-CI would hold fewer ports from other apps.
- MIDI-CI from an input that pairs with no open output is taken out of the
  block and its replies go nowhere, so a plugin that replies to MIDI-CI, one
  that names an identity and takes MIDI, never receives MIDI-CI in the app,
  whatever its devices.

On main at the time, the dev host's C interface sent the plugin's replies to
every open output, because its test host sets `HAPTO_MIDI_CI`. The dev
host's MIDI-CI tab, then under review, keeps them off the devices until the
dev host routes them as the app does.

An audit of the change on 2026-12-12, by three reviewers for the engine and
its concurrency, for the systems' MIDI APIs and MIDI-CI's rules, and for
docs, tests and style, found:

- A message to the broadcast MUID went to the port of the message that the
  responder replied to, so a pending report of the plugin's own change that
  the responder sends ahead of a reply, the reports that follow a Set
  Profile, and the Invalidate MUID of a collision reached no other
  initiator. MIDI-CI means such a message for several devices, and requires
  the broadcast MUID on a Profile Enabled Report. Each now goes to every
  paired output, chosen in the audit and to confirm.
- The app opens paired outputs whatever the outputs' filter says, which on
  WinMM holds them from other apps, and the app's docs still said that it
  opens no output without a filter. The docs now say so, and the
  alternatives, a way for the author to refuse a pair and opening a pair once
  its input sends MIDI-CI, are on the list to confirm for the owners.
- The app closed and opened outputs before it stored new routes, so a device
  that opened in a closed one's slot got what the old routes sent there. The
  app now stores routes that leave the closing outputs out first.
- The responder still acts on a message from an input with no paired output,
  such as a Set Profile On, though its reply goes nowhere. MIDI-CI requires
  each such input to be paired. Recorded with that choice, to confirm.
- A processor could send past the room that its activation gave it, beside
  the replies' room. The engine holds a processor to its own room in every
  host (D148), which covers the app too.
- A reply can end a SysEx of the plugin's own that spans two blocks, and an
  Invalidate MUID renews the plugin's MUID without telling other ports. Both
  are recorded as Open.
- The pairing rules' gaps on CoreMIDI, for a loopback bus and for WinMM's
  port order are recorded as Open, and pairing by CoreMIDI's entity is on the
  list to confirm.
- The tests left gaps, which new tests close: the runs of note-offs that a
  full block owed or a loss ended, the slot that a device opens in, a port
  whose two directions have different names, messages in a block of no
  frames, an unmarked block after one with replies, a report that reaches
  each paired output, a reply behind another input's notes, a plugin that
  replies and sends no MIDI, and which plugins get the app's MIDI for MIDI-CI.
- The names `pair_in` and `read_from` became `pair_among` and
  `read_with_slots`, and the docs lost claims that the code didn't keep and
  sentences that personified it.

Later on 2026-12-12 one owner confirmed each choice on the To confirm list,
those chosen in the implementation and in the audit included, and the other
has not confirmed them. The same owner chose that an author can refuse a
paired output through a filter of its own, which passes every pair by
default, in place of opening every pair whatever the outputs' filter says. An
input whose pair the filter refuses is treated as one with no open paired
output.

Two choices about that filter were made in the implementation, and are to
confirm. Its name is `App::with_midi_ci_outputs`, and it takes the output
alone. An output that it refuses gets no replies even while the outputs'
filter opens it for the plugin's own MIDI. A filter that only kept refused
pairs closed would have sent them replies, because the routes sent replies to
any open paired output. So the filter decides where the replies go, as the
outputs' filter decides where the plugin's own MIDI goes. An author can then
keep MIDI-CI off an output that gets the plugin's notes, and a refused pair
is treated the same whether or not its output is open.

On 2026-12-12 one owner chose in-band replies through Hapto's Audio Units
exporter, on by default, once it sends MIDI out, and the other has not
confirmed it. Building it the same day settled when the exporter replies, which
was chosen in the implementation and is to confirm. It replies while its host
has set a MIDI output callback, which the replies go out through, and it leaves
MIDI-CI in the block while the host has set none, as the C interface does in a
block without `HAPTO_MIDI_CI`. The Open that no Audio Units host has been
checked to send a reply to the port that the MIDI came from now covers Hapto's
exporter too.

The audit of the change, the same day, found that the exporter has no switch to
turn its replies off. One owner's direction was to record that as a choice to
confirm, with a switch that is off by default as its alternative, and the other
owner has not confirmed it.

Later on 2026-12-12 one owner confirmed each choice that this change added to
the To confirm list, and the other has not confirmed them.

A host check on the Mac, later the same day, found that AudioToolbox drops a
component's MIDI past a fixed amount in each render when it loads the
component out of process (D122). That cut a burst of replies, and any reply
longer than about 128 packets. So a shell may now set a budget of reply
packets for each block, and the Audio Units exporter sets 96. A reply that
doesn't fit what is left of a block's budget waits whole for the next block,
and one longer than the budget goes out over several. The block's MIDI out
keeps room for the budget alone. These were chosen in the implementation and
are to confirm. A budget that cuts the replies wherever it falls was the
simpler way, but the plugin's own MIDI on the first group could then land
inside a reply that it cut, which would end the reply at a receiver.

On 2026-12-14 Property Exchange (D157) sent the first messages that aren't
replies to one MUID, a notify at a tick, which went to every port, so the
engine began to keep the port that each initiator's last message came in on.
An audit of that change found that the responder also sends a notify while it
replies to another initiator's Get, which then went to the asker's port, so
every message of the responder's to one MUID now goes to the port that the
MUID's last message came in on, a reply's included, and one to a MUID not
heard from goes to every port. For a reply this is the port of the message
that it replies to, as before, since the engine hears the message first. The
To confirm item that a reply is carried with its destination "rather than
routed by the initiator's MUID" no longer holds, and the routing by the
destination's last port was chosen in the implementation and is to confirm.

On 2026-12-13 the MIDI Message Report (D156) went out as a reply does, to
the port that asked, its channel messages included. The implementer chose
that, in place of sending the channel messages with the plugin's own MIDI,
because they describe the plugin's state rather than ask another device to
do anything. It is on D156's list to confirm.

The audit of 2026-12-14 found that the JUCE adapter's Audio Units and AUv3
builds, which set `HAPTO_MIDI_CI`, already sent reports. The same day one
owner chose to keep reports off there until an Audio Units host is shown to
send a plugin's MIDI to the port that asked (D156), and the Open says so.

On 2026-12-17 one owner chose that the plugin send a Discovery from its new MUID
after an Invalidate MUID for its own, as MIDI-CI's section 5.9 asks with
"should", and the other has not confirmed it. Until then the responder took the
new MUID and sent nothing, as an Open said, so an initiator on another port kept
the old MUID, and the MIDI Association's MIDI 2.0 Workbench, whose checklist
items CI4.2 and CI1.2 wait for that Discovery, never finished them against a
Hapto plugin. The same day both items passed against an instrument built with
the change, as it was before the audit below, through a loopback pair of Windows
MIDI Services. The engine sends the Discovery wherever it sends a message to the
broadcast MUID, so no exporter changed. The implementer chose the Discovery's
group and its output path, its use of the new MUID, dropping its echo, and
ignoring the Replies to Discovery, and these are to confirm. The Open that the
responder sends no message about a new MUID gave way to one about the cases
where it still sends no Discovery.

The same day three reviewers audited the change, one for the Rust, one
against MIDI-CI and the Workbench, and one for the docs. They found that the
responder ignored an Invalidate MUID from the broadcast MUID, which the
Workbench sends when it resets its MUID and when it quits, so it kept that
initiator's subscriptions. They found that a port that echoed a Discovery
after a second Invalidate MUID made the responder answer its own echo from
its newer MUID. The responder now acts on an Invalidate MUID whatever its
source, which was chosen in the audit and is to confirm, and keeps the last
four MUIDs that it sent a Discovery from, to tell their echoes. Mutants
showed that most of the suite's matching of the device's Discovery, and two
conditions of the echo, had no test, and new tests and faults cover them.
The record now names the Replies to Discovery that section 5.9.2 would have
the responder check, the output path's part in that, the initiator's missing
Reply to Discovery, the Discovery after power on, and the "shall" of section
3.3.2.

On 2026-12-18 one owner chose that the plugin send a Discovery from its MUID
when it starts, as MIDI-CI's section 5.5 asks with "should", and the other
has not confirmed it. Until then a plugin sent none, as an Open said, though
the MIDI 2.0 Workbench's checklist item ci2.1, which the Workbench marks as
required, asks for one. The Workbench has no test of its own for that item.
A person ticks it after the device's Discovery shows in the Workbench, which
needs the Workbench to listen on the port before the plugin starts. The
implementer chose when a plugin starts, at the first tick at which the last
block's host passed MIDI-CI, and the other choices on D24's list of choices
made in the implementation. The same change closed one case of the Open
about the Discoveries that the responder didn't send, because it now sends
one after it resolves a collision with an Invalidate MUID of its own. JUCE
8.0.12's device sends one then too. The case of `Responder::invalidate`
stays Open, and a new Open names the devices that the app pairs after the
plugin started.

The same day three reviewers audited the change, one against MIDI-CI, the
Workbench and JUCE 8.0.12's source, one for the Rust and its real-time
paths, and one for the docs and the tests. A harness against JUCE 8.0.12's
`juce_midi_ci` showed that a JUCE initiator whose Discovery the plugin's
first block brought invalidated the plugin's MUID, because the plugin's
Discovery reached it ahead of the Reply to Discovery. So the Discovery at
start now goes out after the first block's replies, and a new Open names the
race that no order avoids. The reviewers found four more faults, and each is
fixed:

- Two responders that announced differently but took the same random bits
  sent each other Discoveries without end after a collision. The seed of
  later MUIDs now mixes in what the responder announces.
- The first block that carried MIDI-CI could sleep before the tick had made
  the Discovery. Such a block now returns `Status::Continue` until then.
- The responder dropped an Invalidate MUID for its MUID from that MUID,
  which JUCE's device sends. It now acts on it.
- Calling `Responder::announce` again and again pushed older MUIDs out of
  the echo history. It now keeps each MUID once.

The fixes were chosen in the audit and are to confirm. New tests cover the
group of the Discovery after option B and the order of the first block's
messages, which no test outside Audio Units had checked. The record gained
the hosts that may record the Discovery, the units of one model that never
notice a shared MUID, and output path 0 and section 5.9.2 for every
Discovery that the plugin sends.

### D30. An NRPN data entry with only its high byte

[The decision](decisions.md#d30-an-nrpn-data-entry-with-only-its-high-byte)

Decided on 2026-11-03; amended after the 2026-11-05 audits, which found a low
byte sent first dropped (MD-5); confirmed by the owner on 2026-11-07.

Until 2026-11-24 a binding that is not coarse read a high byte sent alone with
its low byte at 0, so a 14-bit knob whose pair a block cut dipped to
`msb << 7` for a block; a review of the MIDI branches found it that day. Since
then such a binding skips a high byte sent alone, which the owner kept when the
upgrade came to send one at once (D114). The review of that change found that
it reads a sender of each low byte before its high byte one high byte behind,
and the owner accepted that the same day.

### D33. Undo during a user gesture

[The decision](decisions.md#d33-undo-during-a-user-gesture)

In Rust's first form the replay shared the drag's bracket, and the drag's step
kept its before-value from before the replay.

On 2026-12-22 one owner extended the refusal to a gesture on a plain value that
undo doesn't track. Before, each undo locked every value that undo tracks to ask
whether a gesture was open on it. One count of the open gestures on plain values
replaced that, and counting only the tracked ones would have taken more code
than the rule is worth.

### D34. A sync while a gesture is open

[The decision](decisions.md#d34-a-sync-while-a-gesture-is-open)

Taken as the review recommended; confirmed by the owner.

### D35. A reserved NRPN block

[The decision](decisions.md#d35-a-reserved-nrpn-block)

Taken as the review recommended; confirmed by the owner.

### D36. The order one undo tick records

[The decision](decisions.md#d36-the-order-one-undo-tick-records)

The first Rust form recorded parameters first, then values and lists in
enrollment order.

### D37. Whether the history keeps enrolled values alive

[The decision](decisions.md#d37-whether-the-history-keeps-enrolled-values-alive)

The first Rust form held strong handles, so an editor that enrolled its own
values and closed without forgetting them left an enrollment and a poll per
value for the life of the instance.

### D38. The origin of a newest write

[The decision](decisions.md#d38-the-origin-of-a-newest-write)

Keeping the origin in one atomic word with the value was added on 2026-11-06,
after a review showed the two stored apart could split; confirmed by the owner
on 2026-11-07. Reading both through one `ParamSet::read` was added the same day;
confirmed by the owner on 2026-11-07.

### D39. A load between a replay's check and its write

[The decision](decisions.md#d39-a-load-between-a-replays-check-and-its-write)

The first form held it for every step, so a list step took the list's lock
inside it while a thread loading inside `List::with` took them the other way
round, a deadlock a review found.

The form before moved the stored count only as a load began, so a step
recorded after that and before one of the load's writes kept a stamp the walk
still matched, and an undo wrote its pre-load value over the loaded one (a
probe: a load began over 5, a user's write of 8 recorded, the load wrote 2,
and an undo answered true and left 5). Since 2026-11-07 each load write moves
the count under the hold a replay step checks it under. The implementer's
choice; confirmed by the owner on 2026-11-07.

### D40. One undo history per UiParams

[The decision](decisions.md#d40-one-undo-history-per-uiparams)

Decided on 2026-11-03; amended after the 2026-11-05 audits; confirmed by the
owner on 2026-11-07.

The first form answered `None` to a second history.

### D41. A list step replaying against a waiting verb

[The decision](decisions.md#d41-a-list-step-replaying-against-a-waiting-verb)

Taken as the review recommended; confirmed by the owner. The first form treated
the step as stale only until the verb was taken; a redo stale for that moment
still moved the cursor, and a later step then took the wrong element.

### D42. Order across ticks

[The decision](decisions.md#d42-order-across-ticks)

Taken as the review recommended; confirmed by the owner. Without it, a worker's
push then select could record as select, then push a tick later, so one undo
left the selection past the end.

On 2026-12-21 the tick began to compare the sequence with where the last one
left it. Before, each tick locked every value and list that undo tracks. With
one number in undo, a tick with nothing to record took 32 ns before and 3 after,
on Windows in an optimised build, and it no longer grows with the number of
values.

### D43. A derived change records nothing

[The decision](decisions.md#d43-a-derived-change-records-nothing)

Taken as the review recommended; confirmed by the owner. D38's first form
recorded a change derived from a user's or the plugin's own change, so a value
derived from a dragged parameter recorded a step per tick of the drag, and one
derived from a sync wiped the redo.

### D44. A participant that changes while its owner holds it

[The decision](decisions.md#d44-a-participant-that-changes-while-its-owner-holds-it)

Taken as the review recommended; confirmed by the owner. The first form did
nothing, so a mapping learned through `Learn::map` would have been lost from
every save.

The form before kept one flag for every held-up participant, which the outer
tick cleared before it captured them, so a tick made inside a held-up capture
ran its pass without capturing the others still held up, and a pass that ended
one of their registrations lost its change. Since 2026-11-07 a tick reads which
are held up from their entries. The implementer's choice; confirmed by the owner
on 2026-11-07.

### D45. Registrations when a SessionUi drops

[The decision](decisions.md#d45-registrations-when-a-sessionui-drops)

Taken as the review recommended; confirmed by the owner. The first form left
them orphaned: no later handle's tick reached them, so a restored section waited
forever and the key stayed taken.

### D46. A derived write and a plain value's open gesture

[The decision](decisions.md#d46-a-derived-write-and-a-plain-values-open-gesture)

Taken as the review recommended; confirmed by the owner. The first form rebased
the gesture for every derived write, so an echo lost the whole drag and a
mirrored host write became its before-value.

### D47. When a lone NRPN high byte settles as coarse

[The decision](decisions.md#d47-when-a-lone-nrpn-high-byte-settles-as-coarse)

Taken as the review recommended; confirmed by the owner. The first form settled
it at the end of the next audio block, so at buffers of 64 frames or fewer a low
byte two blocks late, from DIN or USB, came after a poll had learned a 14-bit
sender as coarse for good.

Amended on 2026-11-06, after a review's probe. The second form counted polls
alone: a poll that found the capture unchanged since the poll before settled
it. At blocks longer than a UI tick (1,024 frames at 44.1 kHz is 23 ms, a 60 Hz
tick 16.7 ms), two polls ran with no block between and learned a 14-bit sender
as coarse before the block that held its low byte. A lone controller 32 to 63
settled as itself the same way, before its high byte could arrive (D70). The
review suggested a count of blocks begun; the implementer counts both ends of
a block, since a poll can land after the next block began but before it offered
the low byte. Confirmed by the owner on 2026-11-07.

### D48. A plain Value as a learn Target

[The decision](decisions.md#d48-a-plain-value-as-a-learn-target)

The recommendation is the review's: tag each gesture on a `Value` as the
user's or learn's. The owner decided on 2026-11-10, choosing the shape of the
plugin boundary, that a learned controller move is never an undo step, for a
plain value as for a parameter. A plain value's target therefore opens no
gesture, which removes what the recommendation answered, and it was not
built. Recorded as decided on 2026-11-12.

### D49. A participant writing a parameter during apply

[The decision](decisions.md#d49-a-participant-writing-a-parameter-during-apply)

Taken as the review recommended; confirmed by the owner. Through `UiParams` the
write recorded an undo step in a late apply and reached the host as a user
gesture, so a host in Touch or Latch mode wrote automation during a restore.

### D50. Learn's audio side per activation

[The decision](decisions.md#d50-learns-audio-side-per-activation)

Taken as the review recommended; confirmed by the owner.

### D51. Whether a plugin must be Send

[The decision](decisions.md#d51-whether-a-plugin-must-be-send)

Decided by the owner; amended after the 2026-11-05 audits, and on 2026-11-06 for
the owner's rule that a `Send` plugin is never bound (D62); confirmed by the
owner on 2026-11-07.

### D52. Who makes the RestoreClock

[The decision](decisions.md#d52-who-makes-the-restoreclock)

Decided by the owner. The consolidated review wired a history on one clock and a
session and saved block on another: a load wrote a value and an undo wrote the
old one over it, breaking D20 and D39, and nothing failed.

### D53. What ticks a plugin with no editor open

[The decision](decisions.md#d53-what-ticks-a-plugin-with-no-editor-open)

Decided by the owner; amended after the 2026-11-05 audits, which found that off
Windows the VST3 exporter never ticked, so a host's load never reached a session
participant (the first audit's finding 3, HB-3); confirmed by the owner on
2026-11-07.

### D54. Detaching a learn target

[The decision](decisions.md#d54-detaching-a-learn-target)

Decided by the owner.

### D55. A participant whose apply panics

[The decision](decisions.md#d55-a-participant-whose-apply-panics)

Decided by the owner.

### D56. The hash that names a parameter

[The decision](decisions.md#d56-the-hash-that-names-a-parameter)

The implementer's choice, confirmed by the owner on 2026-11-07.

### D57. The lattice of a stepped range

[The decision](decisions.md#d57-the-lattice-of-a-stepped-range)

Found by the example EQ, which stored a 0 dB default as 8.94e-7; the first fix
still put 0 off zero in about a quarter of decimal ranges, -0.3 to 0.3 in steps
of 0.1 storing 5.55e-17. Decided by the owner on 2026-11-04.

### D58. What the plugin trait tells every host

[The decision](decisions.md#d58-what-the-plugin-trait-tells-every-host)

Taken from the step 1 review's list; confirmed by the owner.

### D59. The shape of the VST3 exporter

[The decision](decisions.md#d59-the-shape-of-the-vst3-exporter)

The implementer's choice, confirmed by the owner; amended after the 2026-11-05
audits, which found every call refused when a host creates the instance on one
thread and initialises it on another (the first audit's finding 2, HB-1), no
tick off Windows (finding 3), and the two exporters' engines drifting apart
(finding 4, HB-11); confirmed by the owner on 2026-11-07.

The owner decided on 2026-11-05 that one core lands before CLAP.

A release on another thread leaks, and drops its processor inside the panic
guard, since HB-7. The rule for a release from a host callback inside a tick was
added after the step 4 review. The first form's main thread was the thread that
creates the instance.

### D60. A panic inside a host's call

[The decision](decisions.md#d60-a-panic-inside-a-hosts-call)

The implementer's choice, confirmed by the owner; amended after the 2026-11-05
audits; confirmed by the owner on 2026-11-07. The first form counted per thread,
which nothing outside a test read (HB-5), and the shared core's first form kept
the mark on the instance, so a block that panicked while an activation replaced
its processor marked the new one, which then played silence until the next
activation (found by the real-time review of the audit fixes).

### D61. Who flushes denormals

[The decision](decisions.md#d61-who-flushes-denormals)

The step 1 review's recommendation; confirmed by the owner.

### D62. The C interface for the JUCE adapter

[The decision](decisions.md#d62-the-c-interface-for-the-juce-adapter)

The implementer's choice, amended after the step 4 review and again after the
2026-11-05 audits, which found an instance created on one thread and called on
another refused throughout (the first audit's finding 2, HB-1), and then that
the form after it, which trusted the header's promise that main-thread calls
never overlap, let JUCE's first tick run inside an activation on another thread,
two threads holding the plugin at once.

That a `Send` plugin is never bound is the owner's decision of 2026-11-06: under
the form before it, the first `idle` bound its thread for good, so the same host
pattern, a `prepareToPlay` off the message thread, was taken before the first
tick and refused after it.

That an overlapping tick skips without a fault and any other overlapping call
waits up to its bound is the owner's decision of the same day: under the form
between, every overlapping call was refused and counted, so a host's ordinary
prepareToPlay meeting the adapter's tick reported a fault, and failed when it
came second. The rest was confirmed by the owner on 2026-11-07.

Until 2026-11-06 a `destroy` waited for the loan as the other calls do, so one
that met another thread's tick took the plugin as the tick let go and freed the
instance while that thread was still returning through it.

Of the main-thread alternatives, the creating thread for every plugin was the
first form, the first main-thread call of any kind was the second audit's
suggestion, and the thread of the first `idle` was the form before the owner's
rule.

### D63. Keeping the C header true

[The decision](decisions.md#d63-keeping-the-c-header-true)

The implementer's choice, amended after the step 4 review and again after the
2026-11-05 audits; confirmed by the owner on 2026-11-07.

CI compiles the header as C and as C++ for x86_64 and AArch64 since HB-12, and
`CChar` answers the first audit's finding 15.

### D64. How the JUCE adapter builds a plugin

[The decision](decisions.md#d64-how-the-juce-adapter-builds-a-plugin)

The implementer's choice, amended after the step 4 review and again after the
2026-11-05 audits; confirmed by the owner on 2026-11-07.

The build once per architecture answers HB-4.

Changed on 2026-12-06, when the plugin's standalone app came to write the
page's parameter map (D109), which a test in the plugin crate had written. The
settings' test is now the only one of its kind, and moving the settings to the
app is open.

### D65. What a host sees through JUCE

[The decision](decisions.md#d65-what-a-host-sees-through-juce)

The implementer's choice, amended after the step 4 review and again after the
2026-11-05 audits; confirmed by the owner on 2026-11-07.

The bypass delay answers HB-13. An earlier form of the adapter's constructor
asserted that it ran on JUCE's message thread.

The program had no name until 2026-11-07, so the Steinberg validator failed the
adapter's VST3 build ("Programlist000-Program000: has no name", 39 of 40). It
has the plugin's name since, which leaves VST3's saved state as it was and
gives AU's preset name metadata the name, for display only. Since the same day
`getValueForText` hands the parser the text's UTF-8 in place; the first form
copied it into a `std::string` first, the same bytes. The adapter has cleared
each block's MIDI buffer since then too: without it, a plugin that declares
MIDI input and output sent its input back out. `juce_settings` has refused a
key whose id lands in JUCE's MIDI-controller range since then as well. The
implementer's choices; confirmed by the owner on 2026-11-07.

### D66. Bytes after the block, and a failed load

[The decision](decisions.md#d66-bytes-after-the-block-and-a-failed-load)

The first form refused any trailing byte and answered VST3 with success all the
same (HB-8). Decided by the owner on 2026-11-05.

That JSON whitespace around the object loads is the implementer's reading,
confirmed by the owner on 2026-11-07.

### D67. Checking the audio-thread locking rule

[The decision](decisions.md#d67-checking-the-audio-thread-locking-rule)

Decided by the owner on 2026-11-05.

The mark answers the first audit's finding 8. The typed audio-side handle was
the second audit's way to 9 for architecture; the first form kept the rules by
comment.

### D68. Audit items that wait for their code

[The decision](decisions.md#d68-audit-items-that-wait-for-their-code)

Decided by the owner on 2026-11-05.

On 2026-12-14 smoothing was built, as `hapto_audio::Smoother`. Until then the
guide's gain stepped at each block's start, and the guide said that Hapto had no
smoothing. One owner chose a helper that the processor opts into over a smoother
that a parameter's declaration carries. The implementer's choices, to confirm:
the call for one frame is `step`, because a method named `next` reads as an
iterator's, the smoother has no call that reads its value without a step, and
the example gain takes a step each frame and never asks whether the move is
done.

### D69. Where a continuous range is checked

[The decision](decisions.md#d69-where-a-continuous-range-is-checked)

The first form had public fields checked only by the builder, so a range never
built into a set could panic in `Kind::steps` (the first audit's finding 17).
The implementer's choice; confirmed by the owner on 2026-11-07.

### D70. Learn's reading of MIDI 1.0 pairs

[The decision](decisions.md#d70-learns-reading-of-midi-10-pairs)

The implementer's choice; confirmed by the owner on 2026-11-07. Amended on
2026-11-06: the first form left 96 and 97 plain controllers, as C++ did; it let
only a 99 start an address, so an address sent 98 first, as JUCE sends every
NRPN, selected nothing and its data entry was dropped; and it paired a low byte
with a high byte captured any time earlier in the arm, so an independent knob 32
above learned the other one, while an arm that landed between a pair's halves
learned the low byte at once.

The owner decided on 2026-11-06 that 14-bit controller playback stays open, to
be built when an exporter delivers MIDI, and that capture waits a poll for a
pair's high byte; the pairing window is the implementer's, confirmed by the
owner on 2026-11-07.

The null number answers the first audit's finding 18, the low byte that waits
for its high byte MD-5, and the pair's high byte learned as a 7-bit controller
the first audit's finding 1. That controllers 32 to 63 also serve as plain
controllers, so capture does not guess, was found on 2026-11-06. A Reset All
Controllers that only deselects, keeping the bytes, was the first form.

A lone controller 32 to 63 first waited one poll, and two polls with no block
between learned it as itself before its high byte's block ran; it now waits as
a lone NRPN high byte does, under D47's amended rule.

Until 2026-11-23 any address byte dropped the data entry held, so a sender that
names the address before every data byte played at 7 bits and its low byte
never went out; an audit of the MIDI branches found it. The specification's
Default Translation holds the latest high byte across addresses. The owner
decided on 2026-11-23 to follow it for a number sent again and to keep the two
departures that keep one parameter's high byte off another.

From 2026-11-23 to 2026-11-24 a low byte sent before its high byte waited
across any number of blocks and addresses, so it could join a high byte sent
long after under the same number, a value its sender never set. A review of
the MIDI branches found it; the owner took its audit's recommendations on
2026-11-24, and an address byte drops it again, as before 2026-11-23.

Until 2026-11-24 a 99 or 101 with nothing to pair with forgot the low byte
held, so a sender that sends only the address byte that changed lost its next
data entry, uncounted. The rule came from learn's own parser and guarded
against a stale low byte, which needs a data entry between an address's two
bytes. The same review found it a third departure from the Default
Translation, whose appendix D.3.3 holds the latest of 98 to 101, and the owner
followed the specification that day.

### D71. Learn after an unreadable midiLearn section

[The decision](decisions.md#d71-learn-after-an-unreadable-midilearn-section)

The first form failed before clearing, so the previous project's mappings went
on routing MIDI (ST-6). The implementer's choice; confirmed by the owner on
2026-11-07.

Until 2026-11-07 learn closed the open bursts before it published the empty
table (D82).

### D72. How much a host may ask

[The decision](decisions.md#d72-how-much-a-host-may-ask)

The first form had none of the others: an endless stream or a block size near
2^31 allocated until the host aborted (the first audit's finding 14), and a host
that claimed 16 million queues, or millions of points it could not read, was
walked on the audio thread. The implementer's choice; confirmed by the owner on
2026-11-07.

Until 2026-11-06 the walk was bounded by queue index, the unknown queues
counting against the parameters, so such a host left the plugin's own unread;
and the bound on unknown queues was 1,024 for a while after, below the grid.
Until the same day a second queue for a parameter was read too and its value
replaced the first's, so the value a block took depended on where the host
listed the repeat. A setup past the frame limit was refused in both exporters,
although a longer block already played in pieces, until a reviewer recommended
building for the limit instead.

A reviewer suggested 256 MiB for the state.

### D73. What an activation makes of an open setup

[The decision](decisions.md#d73-what-an-activation-makes-of-an-open-setup)

The first forms differed: the VST3 exporter did nothing at an activation while
active, so a processor that panicked stayed silent, where the C interface
rebuilt (the first audit's finding 4, HB-11), and VST3 refused a setup with no
block size and then activated at 44.1 kHz whatever the host's rate, mistuning
every filter (HB-9). The implementer's choice; confirmed by the owner on
2026-11-07.

### D74. What export_vst3! refuses to build

[The decision](decisions.md#d74-what-export_vst3-refuses-to-build)

The first form accepted every layout, offered six channels as 5.1 and then
refused the host's 5.1 (the first audit's finding 13), and built for macOS and
Linux with no tick (finding 3). The implementer's choice; confirmed by the owner
on 2026-11-07.

The refusals of a plugin that declares no layout and of a crate built with
`panic = "abort"` came before the 2026-11-05 audits.

### D75. Making a caught fault visible

[The decision](decisions.md#d75-making-a-caught-fault-visible)

The first form counted per thread, which nothing outside a test read, so a
refused call in a real host looked exactly like a working mute (HB-5). The
implementer's choice; confirmed by the owner on 2026-11-07.

A wait that ran out has a kind of its own since 2026-11-06; it was counted as a
call on the wrong thread before, which named a thread the instance does not
have.

The throttled line per instance and kind was the second audit's suggestion.

On 2026-11-20, from the standalone app's review (D110): with `hapto-host`'s
`standalone` feature the line goes to stderr on Windows too, since a panicking
processor in the app played silence with no line where its author looks.

### D76. A panic while edits are told to the host

[The decision](decisions.md#d76-a-panic-while-edits-are-told-to-the-host)

The first form cleared the flags before emitting, so a panic lost the
parameter's events and stranded the later ones, though its doc said they waited
(RT-3). The implementer's choice; confirmed by the owner on 2026-11-07.

### D77. How deep a session section may nest

[The decision](decisions.md#d77-how-deep-a-session-section-may-nest)

The first form saved any depth, and the load then refused the whole block, so
the instance came back at its defaults (ST-1). The implementer's choice;
confirmed by the owner on 2026-11-07.

The first form checked depth alone, so a participant's large capture made the
plugin save a block its own load refused (a reviewer's probe: a 64 MiB string
saved a block of 67,108,934 bytes, then `Err(TooLarge)`). Size is checked at
capture since 2026-11-06, against a budget the saved state sets; the
implementer's choice, confirmed by the owner on 2026-11-07.

That form never refused a restore, so a block within the limit could save past
it, and the same build then refused it whole (a reviewer's probes: a block of
67,108,864 bytes with no parameters, loaded into a set of 40, saved 67,109,343;
one of 20 MiB of `1e15` under an unknown top-level key saved 79,691,833). Its
budget was also unbounded until the saved state set it, so a capture registered
first skipped it (a probe: a capture of `MAX_STATE_BYTES` bytes before
`SavedState::new` saved 67,108,930 bytes, then `TooLarge`). Since 2026-11-07 a
load is refused when its block would save back past the limit, and the budget
starts at the limit and judges the held sections when it is lowered; the
implementer's choice, confirmed by the owner on 2026-11-07.

That judge dropped a section waiting for its apply but kept its restore, so the
apply saved it back (a reviewer's probe: a section restored before the saved
state was made, dropped, then 67,109,298 bytes after a tick). The load also
stored its sections and set its budget under two locks, so a tick between them
judged an apply's capture against the old budget, and the judge then dropped
another participant's restored section instead. Since 2026-11-07 the judge drops
the waiting restore too and takes unheld sections in key order, and a load
stores its sections and budget under one lock.

### D78. Protocol versions

[The decision](decisions.md#d78-protocol-versions)

The first form answered with a snapshot of the native side's version and no
parameters, which a newer page never got, since its `ready` failed to decode
(the first audit's finding 6), and the version moved by hand alone (finding 11).
The implementer's choice; confirmed by the owner on 2026-11-07.

### D79. The page client before the native side answers

[The decision](decisions.md#d79-the-page-client-before-the-native-side-answers)

The first form sent `ready` once, so a page whose `ready` came before the native
side listened waited forever (TL-13), and kept the old command's result, typed
as the new one's (TL-4). The implementer's choice; confirmed by the owner on
2026-11-07.

The form before kept whether the client was answered as a flag of its own, set
beside `ready` and the failure. Since 2026-11-07 it is read from those two,
with the same effect.

### D80. Upgrading an older saved block

[The decision](decisions.md#d80-upgrading-an-older-saved-block)

The implementer's choice, but for the version a save writes, which the owner
decided on 2026-11-06: the first form stamped the build's own version on every
save, so a version 2 block that version 1 loaded and saved reached version 2
again as a version 1 block, and its migration overwrote the kept key (a
reviewer's probe: a gain of 6 saved by version 2 came back 0); confirmed by the
owner on 2026-11-07.

The form the owner decided kept unknown parameter keys but dropped unknown
top-level keys, so a newer build's top-level content was lost under the version
that promised it (a reviewer's probe: `"future"` gone after one load and save).
Unknown top-level keys are kept since 2026-11-06, the implementer's choice;
confirmed by the owner on 2026-11-07.

The kept keys were not measured at load, so a block whose kept numbers grow as
they are written again saved past the load limit (a reviewer's probe: 20 MiB of
`1e15` saved 79,691,833 bytes). Since 2026-11-07 such a load is refused whole
(D77).

A version and a hook per session section was the first audit's plan.

Amended on 2026-11-07 by two of the owner's decisions: the version a migration
keys on is the plugin's own, `pluginStateVersion`, apart from Seam's frame
(D84), and a migration returns a `Result` with its reason (D85). The form before
keyed on `seamStateVersion` and answered a `bool`.

### D81. A registration made while a panic unwinds

[The decision](decisions.md#d81-a-registration-made-while-a-panic-unwinds)

The first form owed a pass whenever a pass or a late apply ended while its
thread was unwinding, so a registration made from a destructor during an
unrelated panic owed one, and the next tick cleared every undo history. Since
2026-11-07 only a panic that began inside the pass or the late apply owes it.
The implementer's choice; confirmed by the owner on 2026-11-07.

### D82. When learn runs a target's own code

[The decision](decisions.md#d82-when-learn-runs-a-targets-own-code)

The first form closed each target's burst before it cleared the table, so a
target whose `end` panicked inside a restore left the previous project's
mappings in place. The form between cleared first but closed before it
published, so after such a panic learn listed no mapping while the audio side
still routed the old table (a probe: the gain mapped to controller 7 and a
panicking target to 8, a burst open on 8, `restore(None)` caught unwinding,
then controller 7 at 127 still set the gain to 1). Since 2026-11-07 every
target's code runs after the table is published and the session told, in an
unmap too. The implementer's choice; confirmed by the owner on 2026-11-07.

### D83. A control's drag and one-shot set

[The decision](decisions.md#d83-a-controls-drag-and-one-shot-set)

The first form had two functions with the same body. They are one since
2026-11-07, the implementer's choice; confirmed by the owner on 2026-11-07.

### D84. The saved block's two versions

[The decision](decisions.md#d84-the-saved-blocks-two-versions)

Decided by the owner on 2026-11-07. The form before carried one number,
`seamStateVersion`, for Seam's frame and the plugin's schema both. A plugin
raised it through `with_migration`, which refused a version below Seam's 1, so
Seam could never reshape its own frame, and a block could not say whose number
it carried. That a save writes the plugin's version at 0 too, rather than
leaving it out, is the implementer's choice within the decision, as the owner
leaned to blocks that describe themselves. So is refusing a block whose plugin
version is there but not a whole number, with a `LoadError` of its own, rather
than reading it as 0. Confirmed by the owner on 2026-11-07.

### D85. A migration that cannot upgrade a block

[The decision](decisions.md#d85-a-migration-that-cannot-upgrade-a-block)

Decided by the owner on 2026-11-07. The form before returned `bool`, and its
false became `LoadError::MigrationFailed` with no reason. That the error is one
boxed type, not a type the closure chooses, is the implementer's choice within
the decision: a generic one could not be inferred from `Ok(())` or `?`.
Confirmed by the owner on 2026-11-07.

### D86. The AU codes

[The decision](decisions.md#d86-the-au-codes)

Decided by the owner on 2026-11-07. The form before was the pair
`([u8; 4], [u8; 4])`, subtype first, which a plugin could swap silently. One
struct as one field, rather than two fields, is the implementer's choice within
the decision. Confirmed by the owner on 2026-11-07.

### D87. The main bus in `ProcessSetup`

[The decision](decisions.md#d87-the-main-bus-in-processsetup)

Decided by the owner on 2026-11-07. The form before had `inputs` and `outputs`
fields.

On 2026-11-23 `ProcessSetup` became non-exhaustive, made with `new`, where a
caller outside the crate had built it from its fields, so that the extra buses
can join it before the first release fixes its shape.

### D88. A call a test host was refused

[The decision](decisions.md#d88-a-call-a-test-host-was-refused)

Decided by the owner on 2026-11-07. The form before answered `bool`, true for
`kResultOk` and the C interface's true. A `Refused` per host, rather than one
for both, is the implementer's choice within the decision, confirmed by the
owner on 2026-11-07. `save` followed the same day, answering a `Result` too.

### D89. How plugin code names a parameter

[The decision](decisions.md#d89-how-plugin-code-names-a-parameter)

Decided by the owner on 2026-11-10. A first build that day made a handle an
index into its set: a `Copy` id that knew its type, read against the set as
`audio.value(handle)` through a `Handle` trait, with a `Changes<N>` that held
its members' ids. Before it merged, the owner chose a parameter that carries
its store and is read with `get`, one type whether a host is shown it or not,
and the build was reworked to that on its branch.

### D90. How a plugin declares its parameters

[The decision](decisions.md#d90-how-a-plugin-declares-its-parameters)

Decided by the owner on 2026-11-10, when he was shown one small EQ declared
four ways and chose the fourth: parameters declared in a function that
returns them, typed declarations, and mistakes refused while compiling where
they can be. A proposal of typed constants gathered in a list and bound by
key was set aside the same day: it compiled only with an untyped choice
default and still wrote each parameter four times. Refusing a default outside
its range, writing a float's range as a range, and fixing ids when the set is
frozen were choices made while planning, told to the owner that day.

### D91. Who builds a plugin's parts

[The decision](decisions.md#d91-who-builds-a-plugins-parts)

The owner decided on 2026-11-10 that `Plugin::new` takes the parts Seam built
and `Plugin::saved` goes, and, with D90, that a plugin declares its parameters
in a function, so `Plugin::PARAMS` went too. That the plugin owns its parts and
ticks them, rather than the engine, was a choice made while planning, told to
the owner that day. Built on 2026-11-11, with three choices made while building
it that wait for the owner: the fault for a plugin that keeps its parts and
does not tick them, the line a refused declaration writes, and learn's refusal
of a plugin that declares no MIDI input.

Amended the same day, 2026-11-11: the owner agreed that Seam, not the plugin,
ticks the parts, through a link the engine holds weakly, and took the
amendments of a review of that plan, among them that the tick's return goes
and that the handle the engine and tests tick through is `Driver`, made by
`Driver::of`. `Parts::tick` and the fault for a forgotten tick went, so the
first of the three choices above no longer stands. Built the same day. The
other two still wait for the owner.

On 2026-11-11 the owner decided D95, which settles learn's refusal of a
plugin with no MIDI input as a panic, and adds one for learn turned on twice.
Built on 2026-11-12. The line a refused declaration writes still waits.

On 2026-11-11 the owner also agreed that Seam, not the plugin's processor,
runs learn's audio side, and took a review's amendments to that plan the same
day: it runs once per block before the first piece, not once per piece; the
link it comes through stays `Driver::of`, off `Parts`; and a borrow of learn
at the take panics rather than activating without learn. Built on 2026-11-12:
the engine takes it through `Driver::learn_audio` at each activation, and
`Parts::learn_audio` went. D50's question now names the activation, not its
processor.

The owner confirmed the decision on 2026-11-12 as built, the line a refused
declaration writes included.

On 2026-12-09, after the audit of the page's learn menu (D134) found that the
example gain kept its parts in a field that it never read, the owner chose to
have the engine keep the parts alive, in place of the weak link agreed on
2026-11-11. A plugin that dropped its parts, or kept them in no field, had lost
learn, undo and its saved values with no error. Built the same day. The driver
now holds what the tick needs, and the engine keeps its driver for the
instance's life, so that state lives as long as the instance. In a test it
lives as long as the test's driver.

Three reviewers audited the change the same day, one each for the Rust code's
correctness, design and docs, and tests. They found that a `Send` plugin that
dropped its parts was still not ticked through the C interface, because its
engine is bound to no thread and holds no driver, while the docs now said that
every plugin's parts are ticked. They found copies of the old rule in the docs,
a wrong reason for the weak `Maker`, test plugins that kept their parts only
for the old rule, and tests that missed the engine's ticks of dropped parts, a
leak at the instance's end and a cycle through learn's targets. All were
fixed, and the owner chose these:

- The C interface refuses a `Send` plugin whose dropped parts have work for a
  tick, with a line that tells the author to keep the parts, in place of
  binding its engine to the creating thread or only documenting the loss.
- The test plugins that kept their parts only for the old rule drop them, in
  place of a later change.

Before the change reached `main`, the learn menu's pull request (#123) merged
with a stopgap from its other reviewer: until the engine kept the parts alive,
a plugin that dropped parts with undo, learn or a saved value in them was a
fault of its instance, `Fault::LostParts`, and a `Send` plugin under the C
interface counted it as the instance was made. On 2026-12-10 the owner kept the
C interface's refusal and dropped the fault, because no other plugin can lose
its parts once the engine keeps them, and a mistake in a plugin's source fails
the first time it runs.

The pull request's review, the same day, found that a plugin's own tests never
met the refusal, because `cabi::TestHost::new` binds every plugin to its
thread. A `Send` plugin that only turned learn on passed its tests, and the
JUCE adapter then got no instance and showed a plugin with no parameters that
played silence. `cabi_test_host!` and the instance that the `juce_settings`
test makes were added for it.

On 2026-12-13 `cargo hapto init` began to write the same instance into a new
crate's plugin test. A synth that turned learn on had no `juce_settings` test
yet, so no test of its own could say whether dropping its parts would be
refused.

### D92. When a saved plain value is captured

[The decision](decisions.md#d92-when-a-saved-plain-value-is-captured)

The owner decided on 2026-11-10 that a value saved through `Parts::save` is
captured at the tick, not at the write. Skipping a restore's write, so that a
load is captured once, was a choice made while planning, told to the owner
that day. Built on 2026-11-11, with one choice made while building it: a
value serde cannot write as JSON fails a debug assertion, and saves nothing in
a release build. The owner confirmed the decision on 2026-11-11, both choices
included. The same day the skip narrowed from any write a restore made to the
value's own apply's: a value another participant's apply wrote after its own
apply was never captured, so a save held the value from before the load.

Amended 2026-11-11: the owner decided, from a review of a plan to cut what a
plugin writes, that one call makes the value and saves it,
`Parts::saved_value(key, default)`, and that `Parts::save` goes. The rule for
when a value is captured did not change. Built on 2026-11-12.

### D93. A derive that writes `declare`

[The decision](decisions.md#d93-a-derive-that-writes-declare)

The owner decided on 2026-11-10 that a derive writes `declare`, with this
notation and the kind taken from the field's type, landing after the
hand-written form, and that a mistake in a declaration is a compile error
where it can be. Built on 2026-11-11, with two choices made while building it:
the derive checks option and flag names against a list a test keeps equal to
the declarations' methods, and it refuses a generic struct rather than write
code that cannot compile. The owner confirmed both on 2026-11-11.

### D94. A derive that writes `Choices`

[The decision](decisions.md#d94-a-derive-that-writes-choices)

The owner decided on 2026-11-11, from a review of the plan, that a derive
writes `Choices`, that a variant's label is its name unless a mark gives one,
and that a written discriminant must equal the variant's position. The same
review moved the label check onto the enum and refused an enum of one variant
there. Built on 2026-11-11, with two choices made while building it: a
`#[choice]` mark on the enum itself is refused, where the compiler would
otherwise accept it and ignore it; and each label is checked on itself rather
than once on the enum, so the error names the label at fault, after the owner
asked the same day to take what was worth taking from a general enum-naming
derive. The owner confirmed both on 2026-11-12.

### D95. Mistakes panic, failures return a `Result`

[The decision](decisions.md#d95-mistakes-panic-failures-return-a-result)

The owner decided on 2026-11-11, from a review of a plan to cut what a plugin
writes, that a mistake fixed in the plugin's source panics and a failure that
can depend on data returns a `Result`, and that `Parts::undo` and
`Parts::midi_learn` follow it. Built on 2026-11-12, with no choice made while
building it beyond the wording of the two panics. The owner confirmed it on
2026-11-12.

### D96. Parameters made at run time

[The decision](decisions.md#d96-parameters-made-at-run-time)

The owner decided on 2026-11-10 that a plugin makes parameters while it runs:
the same types, from the same declarations, owned by whatever holds them, with
no pool and no flag. On 2026-11-12, from a working build, the owner decided
that each is saved by its path, that `id()` stays and panics for one made at
run time, that a cell shares nothing, that two live parameters with one path
are a fault, and the run-time names. The same day, from a review of the
design, the owner decided that a load writes none of them on the host's
thread, and that `Gesture::id` returns an `Option`. A typed write for a
gesture and a `TargetId` made from a typed parameter were approved and left
until something calls them, and so were `watch` and `sync` taking one. Built
on 2026-11-12; the choices the record lists as to confirm wait for the owner.
The same day, from a review of the build, the owner decided that a load's
mappings for them are made in one step when its pass finishes, learn's restore
clearing them with the rest, and that a count of loads the saved state keeps,
not the restore clock, decides which were declared before a load.

### D97. A plugin's identity in its manifest

[The decision](decisions.md#d97-a-plugins-identity-in-its-manifest)

Proposed on 2026-11-14 from a fork, so that a plugin's identity sits with its
package's and its version is written once, and built the same day. The
choices made while building it wait for the owner: the description is the
package's, with no key to give the plugin another; the layouts and the MIDI
flags stay in Rust; the class id is written as a UUID; and a version with a
pre-release part is refused.

### D98. A page write naming an unknown key

[The decision](decisions.md#d98-a-page-write-naming-an-unknown-key)

Left open in `seam-bridge`'s crate docs until the native side was built, on
2026-11-13, when it was settled the simplest safe way: refused and counted. To
confirm.

### D99. A call across page sessions

[The decision](decisions.md#d99-a-call-across-page-sessions)

Left open in `seam-bridge`'s crate docs until the native side was built, on
2026-11-13. Commands were built to answer inside the call, which leaves no
call to drop. To confirm.

Changed on 2026-12-07, when commands became the plugin's methods (D126). A call
came to wait for the plugin's tick, so it can outlive the page session that made
it, and its answer came to carry its session, so that the dispatcher drops an
answer for a session that has ended.

### D100. A plugin's editor and its tick

[The decision](decisions.md#d100-a-plugins-editor-and-its-tick)

Built on 2026-11-13 for the first page in a plugin window, from a planned
shape that was left to the implementer. To confirm.

Changed on 2026-11-14 after its review: a panic in an editor's tick had
stopped every editor after it from ticking, on every tick, so each tick is
now caught and the editor that panicked is closed. The record had said the
editor is told its size and scale before each `open`; it is told only what
changed since it was last told, as it always was, and the record now says
so.

Changed on 2026-12-06, when `Plugin::editor` began to take the editor's
parts. It had taken no argument, so a plugin with a page kept its `Parts` and a
`ui()` method only so that its editor could reach the handle it writes through.
The owner chose parts that hold the plugin's info and that handle alone, with
learn left for when the page needs it, and a `page!(parts)` macro beside
`Page::new(parts, files)`.

An audit before the change merged found that the editor's parts were made with
the plugin's type named a second time, which let them pair one plugin's info
with another's parameters, so `EditorParts::of` now takes the parts alone. It
also found that the engine's clone of the UI handle keeps the set's one handle
taken for the instance's life, which the record now says, and that learn can
join the parts only through a weak link, because the parts are made before
`Plugin::new` turns learn on.

Changed on 2026-12-07, when commands became the plugin's methods (D126). The
editor's parts came to carry the calls that wait for the plugin's tick, so a
page calls the plugin's methods through them.

On 2026-12-09 the record's Open item on learn in the editor's parts closed,
because D134 put learn there.

### D101. The VST3 editor view

[The decision](decisions.md#d101-the-vst3-editor-view)

Built on 2026-11-13 with D100. A resize the editor asks for itself was planned
and not built, since nothing asks for one; the view asks the frame only for a
new scale. To confirm.

Changed on 2026-11-14 after its review. Off Windows `createView` had handed
out a view that could never attach, which a host may take for an editor and
show as an empty window; it now answers null there. A panic in an editor's
drop aborted the host, since the view's last reference to the editor dropped
outside the guard, inside the release; the editor now drops inside it. An
attach that follows a removal while the editor is still in its `open` was
refused silently; it is now a failed open with a line, and keeping its
window for a later open waits until a host is seen to do it.

Changed again the same day, after a review of those changes. The refused
attach was counted only where the removal before it had arrived inside the
editor's `open`, or the attach inside its `close`. One that followed a
removal inside the editor's tick, or inside a size or scale call, was still
refused silently, and is now a failed open with a line too. And an editor
whose `close` panicked at the view's release still dropped outside the
guard, since that panic unwound past the step that takes the editor from the
view, so a second panic, in its drop, aborted the host; the release now
catches the first on its own and drops the editor inside the guard.

On 2026-11-19: Miri run on Windows found that a view the host released from
inside one of its calls was freed as the call ended, while the call still
borrowed it, which both aliasing models refuse. The view's tests build on
Windows alone, and the nightly lane runs Miri on Linux, so they had never
run under it. The view now lets what it holds go then, and leaks its own few
bytes.

### D102. A page's files and a build without them

[The decision](decisions.md#d102-a-pages-files-and-a-build-without-them)

Built on 2026-11-13 with the first page in a plugin window, the example
gain's. To confirm.

Changed on 2026-11-14 after its review. With no page built, the gain's build
script watched three files that did not exist, which reran it and rebuilt the
gain on every command; it now watches the page folder until the page is
built. A debug build given a dev server now makes the editor with no files
built in, as the guide already said it did. The page lane now checks that
the three files are there by name.

Changed on 2026-12-05, so that a page's files can have any names. Each plugin
had carried a build script and a `src/page.rs` that named the page's three
files, and a Vite config that kept those names. `hapto-build` now lists whatever
`page/dist` holds, and `include_page!()` includes the list, so the cfg and
`src/page.rs` are gone, the page keeps Vite's names, and the page lane no longer
checks names. A file added to `page/dist` on its own is now embedded too,
because the script watches the folder and not three files. The gain's debug
build no longer warns while its page isn't built, as the template's never did.

An audit before the change merged found three more problems, which it fixed.
A name with a space or a letter outside ASCII was listed but answered 404, so
the scheme now decodes a request's escapes. On Windows, Cargo missed a file
deleted in a folder below `page/dist`, and the next build failed, so each
folder is now watched by its own path. A built page with no `index.html` gave
an editor that showed only "not found", so such a page is now left out, and
every build warns.

### D103. The WebView's data folder

[The decision](decisions.md#d103-the-webviews-data-folder)

Built on 2026-11-13. Sixteen editors of one plugin were opened in one process
that day, in windows never shown. To confirm.

Changed on 2026-12-13, after a helper test failed in CI's Linux job with
"Directory not empty". A helper checked another helper's temporary folder
with the call that locks its own folder, which makes the lock file when it is
missing. A check made while the folder's owner was removing it, after the
owner had deleted the folder's lock file, made a new lock file there, so the
owner's removal of the folder failed. The checking helper then removed the
folder itself. The check now opens the lock file without making it. A folder
without a lock file is still removed, as it was when the check locked the file
that it made. The implementer chose that over skipping such a folder, and it
is to confirm.

An audit of the change, also on 2026-12-13, found it correct, and found two
older problems in the same check, which it fixed:

- With `$XDG_RUNTIME_DIR` unset, the check ran in the shared temporary
  folder, where another user could make a folder with a temporary folder's
  name and a FIFO as its lock file. Opening the FIFO blocked the helper, and
  the editor gave up on the page after its timeout. A symlink there was
  followed too. The check now counts only a folder that this user owns,
  opens its lock file without following a symlink or waiting, and takes only
  a regular file as a lock.
- With the user's data folder unknown, a plugin's data folder is in the
  runtime folder, named after its id. So the folder of a plugin whose id
  starts with `hapto-webview-` was removed while its helper ran. The check now
  counts only an entry with a temporary folder's whole name.

Both fixes were chosen in the audit and are to confirm. The audit also found
that no test raced a real removal against the check, so the earlier tests
passed with the old check, and that no test covered a lock file that can't be
opened. It added a test of each.

A review on 2026-12-14 found that the check opened the lock file for reading,
where its helper opens it for writing. On NFS, Linux locks a file for one
process alone only when that process has it open for writing, so there a
killed helper's folder would never have been removed. The check now opens the
file for writing.

### D104. The WebView's messages and what it takes

[The decision](decisions.md#d104-the-webviews-messages-and-what-it-takes)

Built on 2026-11-13. Whether the host keeps its shortcuts while the page has
the keyboard waits for a run in a host. To confirm.

Changed on 2026-11-14 after its review. Nothing kept the WebView on the
page: a file dragged onto the plugin window replaced it, and any document in
it could reach the dispatcher. A navigation elsewhere is now cancelled, a
message from another document dropped, and a dropped file taken to nothing.
A failed start left wry's window visible and blank in the host's; the
WebView is now shown once it started. A message held while a command ran
could be overtaken by a later one, and a close inside a command left the
page's drag open for the host; held messages now go first, and the session
ends as the call returns. The scheme's handler now catches a panic, as the
record already said.

Changed on 2026-12-07, when commands became the plugin's methods (D126). A
command had run inside the page's call, so a dialog's message loop inside it
could deliver the page's next messages while the dispatcher was busy, and the
editor held them until the call returned. A call came to wait for the plugin's
tick instead, so no message runs the plugin's code, and the editor hands each
one over as it arrives.

### D105. The module stays loaded once an editor has opened

[The decision](decisions.md#d105-the-module-stays-loaded-once-an-editor-has-opened)

Built on 2026-11-14, after a host unloaded a module whose editor had opened
and loaded it again at another address: a window class the editor's toolkit
had registered with the host still named the first load's code, and the next
editor to open called it. To confirm.

Reworded on 2026-11-14 after its review: the pin comes before the editor is
told its size or opened, not before any of its code runs, since the plugin
makes the editor, and its size is read, at `createView`, with the module not
pinned. `Editor` now asks an editor to register nothing with the system
before then.

### D106. Page-bound values

[The decision](decisions.md#d106-page-bound-values)

Chosen by the owner on 2026-11-15, after a preset loaded in a host left the
example gain's label field showing the old label: its page read and wrote the
label through two commands and heard of no change made elsewhere. He was
shown four ways, as built, the field off the page, an event the plugin posts
by hand, and a value bound for the page, and took the last, for plain values
only, as the first of the many fields a plugin keeps that are not parameters.
He approved its plan the same day, with its choices: the names, no
revision number, a write from the page undone with no gesture, no check of
a write but its type, the page's map written by hand, `useValue` undefined
until the snapshot, and the gain keeping one command beside the value. Built
the same day. The plan called each write one undo step; a review the same day
found that, as for any plain value, the writes between two ticks are one
step, the latest winning, and the record says so. The implementer's choices
wait for the owner: both ways of binding take the value by reference, a
write with no value decodes as null, as a call's absent arguments do, and
`useValue` shows a value set until the native side's answer, as `useParam`
does. To confirm.

On 2026-12-18 both owners approved writing each value's JSON once, as text,
and carrying that text to the message that the page receives, knowing that it
changes the text of every `f32` that the page receives. Until then a value
crossed as a `serde_json::Value`, which the message then wrote as text. A
measurement of a frame of about 61 KB, without warming the heap up, took
405 µs and 147,874 bytes through the tree and 76 µs and 61,132 bytes written
once. The tree also widened every `f32` to an `f64`, so `-23.4` reached the
page as `-23.399999618530273`, and it sorted an object's keys.

Built the same day. In a release build, a tick that sends a frame of about
61 KB of meters and spectrum bands went from about 250 µs to about 167 µs.
The gain is smaller than the measurement above suggests, mostly because that
measurement ran without warming the heap up. Warm, the tree takes about
228 µs and the text about 77 µs, so at 30 frames a second a tick took about
7.5 ms of the main thread in each second before and takes about 5.0 ms after.
A tick also copies the value and the message, and `serde_json` checks the
text that it has written, which takes about 38 µs of the 167.

These choices of the implementer's wait for the owners, and the record lists
them too:

- `ValueState` holds the text as `serde_json`'s `RawValue`, not as a type of
  Hapto's own, and the record weighs that against a newtype.
- Two states are equal when their keys are equal and their values are the
  same JSON, as before.
- Decoding a message parses the value and writes its text again.
- The check of the text stays, in place of the `unsafe`
  `RawValue::from_string_unchecked`.
- A command's result, a channel's message and an event stay on the tree.
- A map's keys come in the order that it iterates them, so a `HashMap`'s
  order can change whenever the map is rebuilt, where the tree sorted them.
- A `u128` or `i128` past 64 bits is written whole. Through the tree, a debug
  build panicked on one and a release build sent null.

To confirm.

Later on 2026-12-18 the owners asked that every number reach the page the
same way, whichever path it takes, which closed the record's Open about a
command's result, a channel's message and an event. Until then the same `f32`
reached the page as `-23.4` from a bound value and as `-23.399999618530273`
from a command, so `===` between the two was false in the page. Built the same
day, on the change above. `hapto-host` writes a command's result and a
channel's message once, as text, where their types are known, and the text
reaches the message as a `Box<RawValue>`. `Dispatcher::event` writes its
payload itself. No message changed shape, so the protocol keeps version 9.

These choices of the implementer's wait for the owners, and the record lists
them too:

- The text travels as a `Box<RawValue>` through `Reply`, `Answer::send` and
  `Channels::message`, whose types change, rather than as a value that the
  bridge writes.
- `Dispatcher::event` takes any `Serialize`, so a caller that passes `json!`
  still compiles.
- A command's result or a channel's message that serde can't write fails
  with an error, as before, where an event's payload follows a bound value.
- `Driver::call` and `Driver::messages` return a `serde_json::Value` read
  back from the text.
- Two `NativeMessage`s are equal when they encode to the same JSON, and two
  `CallResult`s when their values are the same JSON.

To confirm.

The same day two reviewers audited the change, one for the Rust and one for
the protocol, the tests and the docs. Whether serde can write a value can
depend on the data, so `Dispatcher::event` now returns an `EncodeError`, as
`Channel::send` returns `SendError::Encode`, where it had panicked in a debug
build and sent `null` in a release build, as a bound value does. A bound
value keeps those, because the tick that writes it has no caller. A reply
and its `CallResult` disagreed at 126 and 127 levels of nesting, because the
reply's own levels took the whole message past the depth that `serde_json`
reads, so a message now compares each text that it carries on its own. Two
different whole numbers past 64 bits compare as equal, and the record now
says so. Broken versions showed that no test caught a re-parse of the text
between the host and the page, a channel that checked for a gone page
before it wrote its message, or a `Driver` that returned `null` where it
should panic, and new tests catch each. The docs now give the depth limit
as 128 levels or more, a number outside an `f64`'s range as the other cause
of `Driver`'s panic, the raw text that the page reads as `Infinity`, the
order of a struct's fields and a `HashMap`'s keys on every path,
`serde_json`'s two features that change the decode and the equality, and
four changes of behaviour that the change had not listed. The audit's own
choices are on the record's list to confirm.

### D107. The keyboard goes back to the host

[The decision](decisions.md#d107-the-keyboard-goes-back-to-the-host)

Found on 2026-11-14, in the owner's first Cubase run of a page in the plugin's
window: once the page was clicked, the space bar no longer reached Cubase's
transport. A plan weighed three ways, handing the focus back, forwarding the
keys and WebView2's own option, and an audit the next day moved the decision
to the task after the event, since a click on the gain's "Label" focuses the
field after the release, and cut the watcher to three triggers. The owner
took its five decisions on 2026-11-17. A proof build with the shell's half
and a stand-in on the gain's page ran in Cubase 16 on 2026-11-18: the space
bar played after a click on the page's background and after a drag, a field
kept its keys, and a click on a field's label kept them. A click on Cubase's
project window with the field focused left the keyboard in the field; a
native plug-in's field did the same, so the check had expected more than a
native editor gives. A drag of the plug-in window by its title gives a native
field's keys up and not the page's; the owner judged it too rare to build
for. The full build passed his checklist in Cubase 16 the same day, and a
bundle with a select added for the run showed how a select's arrow keys and
open list behave, which the record now says. To confirm.

Changed on 2026-12-07, when commands became the plugin's methods (D126). A
command came to run at the plugin's tick, so the editor came to ask its parts
whether one runs (`EditorParts::in_command`), in place of whether its dispatcher
was in a call.

### D108. The host is told of state it does not list

[The decision](decisions.md#d108-the-host-is-told-of-state-it-does-not-list)

Planned on 2026-11-10, when the owner decided that a saved value is captured
at the tick and that Hapto tells the host after it has captured. The plan
waited for parameters made at run time and for the page, and was built on
2026-11-18. It named two flags, one on the parameter set and one where the
session keeps a capture, and left comparing a capture with the one before it
out, since a capture was taken only when something moved. That no longer
held: a load assigns the learned mappings of parameters made at run time
when its pass finishes, learn reports each to the session, and the capture
the next tick takes saves the section it already had. So the build compares
a capture with the section it replaces, gives those mappings a mark of their
own beside the saved state, and has a load drop the marks from before it. The
plan also put the telling on the restart request; it is a call of its own,
since each call to the host reads the link again. The implementer's choices
wait for the owner: the comparison, the load dropping what was not told,
`HAPTO_ABI_VERSION` at 2, and the state flag in a restart call of its own.
To confirm.

A review the same day found the mark taken before the restart call and told
after it, so a load the host made inside that call was told as an edit, and
a handler unlinked there lost the change. The mark is now taken as it is
told. The owner took the review's recommendations: the version at 2, the
state flag alone in a call of its own with the header promising it, and an
edit between a load and its assignment left as an open line rather than
code, since the fix offered would lose a real edit in the same place.

### D109. The plugin author's command

[The decision](decisions.md#d109-the-plugin-authors-command)

The implementer's choice, on 2026-11-18, from the owner's ask for a command
like Tauri's (`cargo hapto init`, `dev`, `build`) in place of the xtask, tried
on a branch first. xtask's `bundle` moved into it as `build`, and works on any
workspace. `dev` came with the standalone app (D110), and `init` last, with
its template a smaller plugin than the gain.

On 2026-11-19, from the branch's audit, at the owner's call: `dev --host
<exe>`, which installed the debug bundle and started a real host with the
dev server set, ended the server as the host's process ended, so a host
started through a launcher, which exits at once, lost its page. It is gone,
and `serve` runs the dev server alone until Ctrl+C; the debug bundle comes
from `build --debug --install`, and the author starts the host. `--host` now
means the dev host alone.

On 2026-11-19, at the owner's call: the command line is clap's in place of a
parser of the command's own, whose help was written by hand beside each
command's flags. A flag given twice, which that parser took, is refused, as
Cargo refuses its own.

On 2026-11-19, from the pull request's review: the app asks to be started
again with exit code 75, not 3, which the C runtime's `abort` can exit with;
the lockfile left the watched files, since the first build of a new crate
writes it and so built twice; and a rewrite of a generated file leaves one
that already holds the text, since the map written before each build moved
its time and rebuilt a crate whose build script watches `page`.

On 2026-11-20, from the pull request's second review, with the owner's
decisions of that day: `dev` refuses any system but Windows at once, as
`build` does, where it installed the page's packages, built, and started an
app that ended at once, after every build. The map's test shows Cargo's
progress, since a new crate's first `dev` printed nothing while hundreds of
crates compiled. The owner accepted that a crate with a page map restarts the
app after a save that changed nothing, since the map's test builds the
library with other features; giving the test its own target folder would
double a new crate's first build, and the app writing the map itself is
left for later. The template's build script warns of a release build with no
page, as its comment said it did; `init` quotes a folder with a space in its
next step; and the template's test runs in the full CI run.

On 2026-12-02, when the app was built for macOS, `dev` began to run there, and
`dev --host` refuses macOS until the dev host is built for it (D120). The
template's test runs on macOS in the full CI run too.

When the bundle was built for macOS, also on 2026-12-02, `build` and `validate`
came to run on macOS (D120), and `--pluginval` came to take pluginval's macOS
app. A refused `--install-system` came to print the same commands on Linux and
macOS, which remove the installed bundle and copy the new one, because macOS's
`cp` has no `--remove-destination`. Removing the bundle also drops the files
that the new one lacks, as an install does. An audit of that work found that the
commands, old and new, put the bundle's contents into the folder itself when the
folder didn't exist yet, and that a `$` or `!` in a plugin's name changed what
they did. They now make the folder first, copy to the bundle's whole path, and
put each path in single quotes.

When the dev host was built for macOS, also on 2026-12-02, `dev --host` came
to run there too (D120).

Changed on 2026-12-06, when the page's Vite settings moved into a Vite plugin.
The template's config had set a relative base, React's dedupe, the automatic
JSX runtime and a build target for Chromium alone. Vite 8 already defaults to
the automatic runtime, so `@hapto/page/vite` sets the base, the dedupe and a
target that WebView2 and both WebKits run, and a page's config holds that one
plugin. `dev` also stopped Vite from clearing the terminal, which shows
Cargo's errors.

An audit before the change merged found that the plugin's type, taken from
Vite's, failed a page's type check whenever the page's Vite and the checkout's
were different versions, so its type now names none of Vite's. It also found
that the build target that Vite's default gave would rise with Vite's next
major release, so the plugin sets its own.

Changed on 2026-12-06, when the plugin's standalone app came to write the
page's parameter map. Each plugin crate with a page had carried a
`page_params` test, which `dev` and `build` ran to write the map, and which
built the plugin's library with other features than the app's. The owner chose
the app, run with `--param-map <file>`, over a helper crate under `target/`
that would link the plugin and find its type by parsing its source. The owner
also chose a new command, `cargo hapto check`, over `cargo hapto build` run in
CI, which would build the whole release bundle to check one file.

An audit before the change merged found five problems, which were fixed. The
full CI run's template lane would fail on Linux, because the new crate's app
links ALSA there. Another command's build could replace the binary that `dev`
started the app from, so `dev` keeps a copy of each build. A map that the app
failed to write marked a build that had succeeded as failed. The map's
temporary file had a name that anyone could guess, in a folder that every user
shares. The map's header named the CLI's commands from a library that each
plugin's lockfile pins, so the CLI now writes the header.

Changed on 2026-12-06 again, when `init` began to take the plugin's kind and
its page as two separate choices. `--instrument` had written an instrument
with no page, so an
instrument with a page meant copying the effect's page in by hand. The owner
chose flags alone, `--kind` and `--no-page`, over questions asked in a
terminal, and asked that the template be ready for more kinds, such as a MIDI
insert, so each kind became a folder of its own.

An audit before the change merged found that each kind's values, first read
from a `kind.toml` when `init` ran, made an error in Hapto's own source a
run-time one, so they became Rust data. It found that a name that only
another kind's code used was refused, that a new crate's tests weren't as
rustfmt writes them, and that nothing checked a new crate for warnings, a
web view in a crate without its page, or `init`'s flags. The page's slider
now takes its label from the parameter map, so a renamed parameter's label
follows it.

Changed on 2026-12-07, when commands became the plugin's methods (D126). The app
came to write the commands' types beside the parameter map, so
`--param-map <file>` became `--page-types <folder>`, and each file came to have
a header of its own.

Changed on 2026-12-10, when `info` came, which checks a machine as `tauri info`
does. The owner chose that it fails when something that Hapto needs is
missing or too old, where `tauri info` always succeeds, and that pluginval and
the libraries of `hapto-standalone`'s `pipewire` feature are optional. The
plan had it list the MIDI inputs, but the owner left them out, because the
command can't link the device layer, which links ALSA on Linux. Four reviewers
audited it the same day, one each for Windows and macOS, Linux, design and
docs, and tests by mutation. They found that a Mac with one Rust target, a
Visual Studio without a Windows SDK, a stale Xcode folder and a GNU toolchain
on Windows all read as ok, and that Rust's hint was wrong for a pinned
toolchain. They found that the install line gave Ubuntu 24.04 an npm whose
Node is older than Vite's, and left out the libraries that went unchecked
without pkg-config, and that libclang was looked for more strictly than
clang-sys does. They also found floors written twice, and that most of the
code that read the machine was untested. All were fixed, and the machine is
now read through a trait that the tests answer for.

Changed on 2026-12-24, when Rust 1.101 stabilised Cargo's `trim-paths`. On
Windows, the release build of the example gain held the path of the user's home
folder 71 times without the setting and never with it, at the same size. On
macOS a bundle's module still held the path that it was built to, once for each
processor, as the library's name, so `cargo hapto build` names it anew. One
owner chose to raise the minimum Rust version from 1.99 for it, and the other
owner has not confirmed it.

### D110. The standalone exporter and app

[The decision](decisions.md#d110-the-standalone-exporter-and-app)

The implementer's choice, on 2026-11-18, from the owner's ask that `cargo
hapto dev` launch a standalone version of the plugin. It replaces the
standalone app the JUCE adapter was to bring, which ARCHITECTURE.md listed as
decided and not built, with one of Hapto's own. To confirm.

On 2026-11-19, from the branch's audit, at the owner's call: a teardown
leaked the instance when only an editor outlived the app, and leaked it
silently. It now counts the editors, so only an audio side left alive leaks
it, and that leak is a fault. The owner kept `audio()` over a `take_audio()`
that would hand out one side alone: a second side's block finds the
processor held and plays silence. `Standalone::load` answered a bool, so the
app could not say why a block did not load; it now returns the reason, or a
panic, and an activation that panicked no longer reads as a busy plugin. The
owner kept an output's part past the block as it was, for now.

The branch's second audit found the editor's drop, the plugin's own drop and
the editor's catching up after its open running outside any guard, which the
VST3 exporter guards each of; they are guarded now, so a panic in any of them
is a fault and the app goes on.

On 2026-11-19, from the pull request's review, each seen in a run on
Windows: the app took any error cpal reported for the device's end and
dropped a stream that still played, as after a change of the system's default
output, and made the error's text beside the blocks; and the tick stopped for
as long as a title bar was held or the window's menu was open. A device now
counts as stopped only once no block follows the error for a second, and a
thread wakes the loop for each tick.

On 2026-11-20, from the pull request's second review and the owner's run:
cpal never moves a stream to a new default output on Windows. It reports
the change and goes on playing to the old device, so the second's watch said
the app played on while nothing was heard, and an unplugged default stopped
the audio though another device was there. An error is now judged by its
kind, and each kind but a glitch, a refused priority and a route the device
followed opens the default output again, at most once a second. At the
owner's call the audio thread takes real-time priority, through cpal's
`realtime` feature. A fault's line reaches the terminal, where only a
debugger saw it before, which D75 now says too, and the window's title counts
the faults; a held block's line says where it is; and a plugin with inputs
says at start that they hear silence.

Later on 2026-11-20, from the owner's run: two switches of the default
output within a second stopped the audio for the run; an unplugged default
did too, its reopen refused with "Cannot change thread mode after it is
set"; and after either nothing brought the audio back, a switch back and a
replug included. With cpal 0.18.2, once any audio device left during the
run, cpal's own default device could not be opened again. The app now opens
the default by its id and looks once a second at which device is the
default, so an error drops the stream, the next look opens the default
again, and no device error stops the audio for the run. At the owner's
call, an unplug is followed at the next look rather than at once, and a
device that went away is said in plain words rather than in cpal's text.
The window's title now clears once the audio plays again.

A review the same day changed two small things. The second between two
looks is counted from a look's end, where it was counted from its start, so
a default whose open takes over a second to fail is not tried again at
once. And the record says that with cpal 0.18.2 each look leaks the
default's id string, measured at about 140 bytes, which cpal fixed after
0.18.2 and had not released.

On 2026-12-02, when the app was built for macOS, the app began to keep its
saved block when winit's event loop ends, instead of after `run_app` returns,
because on macOS the app menu's Quit ends the process before `run_app` returns
(D120).

On 2026-12-14 the keyboard came, so that an instrument sounds on a computer with
no MIDI device. One owner chose a window of its own that is a page, under `cargo
hapto dev` alone, over a strip docked in the plugin's window. The implementer's
choices, to confirm: one mechanism in the app's player serves the app and the
dev host. The keyboard lights keys from note-ons and note-offs, with no pedal
rules. A close is a mark in the dev session that the command removes at each
run. The command turns the feature on for every plugin. A plugin that takes MIDI
for learn alone, as the example gain does, gets the keyboard too.

### D111. The dev host

[The decision](decisions.md#d111-the-dev-host)

The implementer's choice, on 2026-11-18, from the owner's ask for a host of
Hapto's own that `cargo hapto dev` launches with the plugin loaded, cycling
between the formats in the dev window. It runs the plugin in process
through the test hosts, rather than loading a bundle, and switches format by
starting again. To confirm.

Later on 2026-11-18 the inspector became the settings window the owner
designed: a tab each for the audio, MIDI, the parameters, the Activity log,
the saved block, the faults and MIDI-CI, the log laid out as Windows MIDI
Services' `midi endpoint monitor` at the owner's ask. Building it showed that
a saved block the plugin refused was saved over with the plugin's defaults at
the next keep, so the block is now kept for the next run.

On 2026-11-19, from the branch's audit: the settings window drew each plan's
picture from a copy of the player's cutting, which had drifted from it, and
held its own copy of the log's length. Both now come from Rust, the pictures
cut by the player's own code.

On 2026-11-20, from the pull request's second review: the dev host follows a
new default output as the app does (D110); it stops and deactivates the
plugin at the close, which no host leaves undone; the plugin saves at most
once a second, for the session and the settings window together, where a
save it faulted on counted ten faults a second while the window showed; and
the settings page no longer says the dev host speaks MIDI-CI, or that it was
built without a virtual MIDI endpoint.

Later on 2026-11-20, from the owner's run, where the dev host's Start failed
the same way as the app's reopen for the rest of the run: the dev host
follows the default output by looking once a second, as the app does
(D110). At the owner's call, a plugin a change of device stopped waits and
is started again at every look, whatever refused the start, until it
processes or the author stops, starts or reactivates it; and a move to a new
device shows in the Activity log and the Audio tab, no longer in the box for
refusals. After Stop a look takes a new default and starts nothing, and
settings a look changed are kept in the session.

The review of that the same day found no test that a wait ends. Three now
pin that Stop, Start or Reactivate ends it, that a plugin playing again
waits no more, and that a move clears the note of an earlier refusal.

On 2026-12-01, for the dev host on Linux: the bar and the settings window
became pages that `hapto-webview` shows, as it shows a plugin's page. Until
then each was a wry WebView of the dev host's own, which on Linux would have
loaded GTK into the app's process beside the page's helper. The owner chose
the page's engine over a second path for the dev host alone. On Linux the
exporter's timer runs on the test host's run loop, which nothing ran, so the
dev host now runs it at each of its ticks. The branch's audit found that a
page whose helper exits stayed blank for the rest of the run, which took the
format switch and the settings window with the bar. At the owner's call, a
lost page now ends the run with the reason.

When the dev host was built for macOS, on 2026-12-02, its teardown moved into
winit's `exiting`, as the app's had (D110), because on macOS the app menu's Quit
ends the process before `run_app` returns. A run of the app's test that quit the
dev host from that menu failed before the move.

### D112. The block's audio and the layout as a type

[The decision](decisions.md#d112-the-blocks-audio-and-the-layout-as-a-type)

The owner's decision, on 2026-11-21, from the MIDI design's exploration. The
sketches drafted the block `hapto-midi` would write into, and the owner chose
to change the audio API first, in a pull request of its own. The owner took
each recommendation: `AnyLayout`, with its widths in `manifest_info!`'s
`layouts`, for a plugin that offers several; the old struct renamed `Width`;
and the channel slices held inline, up to 16, under one lifetime. `Audio` was
named after the field that holds it, rather than JUCE's `AudioBuffer`, since
the standard library names an owner `Buf`, and `AudioBuf` is the one that
owns.

Later on 2026-11-21, at the owner's ask for the API developers would love
most, after asking how a gain would reach the third of four channels: the
three typed layouts became one, `Bus<IN, OUT>`, with their names kept as
aliases, so any fixed width is typed. A `Bus`'s channels became an array, as
its frames are, so a channel is reached by its place and one it does not
have fails to compile, where `channel_mut` returned an `Option` even in a
layout whose count was known. `AnyLayout` kept its iterators.

The review on 2026-11-22 read the benchmark lane's counts for 512 stereo
frames: a gain walked by frame took 23,758 instructions against 1,285 by
channel, since one iterator had served every layout, over 16 slots and a
count read at run time. A `Bus` now splits its frames off its own channels
alone, and the same gain takes 1,481.

### D113. The audio types' crate

[The decision](decisions.md#d113-the-audio-types-crate)

The owner's decision, on 2026-11-21, with D112: `hapto-midi` is to sit in the
core, below `hapto-host`, and its voices take `Audio`, so the audio types sit
below both.

### D114. MIDI 2.0 inside

[The decision](decisions.md#d114-midi-20-inside)

An audit of the MIDI branches on 2026-11-23, checked against the UMP and MIDI
2.0 Protocol specification v1.1.2, found that increment and decrement went out
before a high byte held, so a receiver of the downgrade stepped the value
before it, and that a bank select LSB sent alone was lost, where appendix D.3.4
carries the bank select values current. Both were fixed that day, and the
record named the upgrade's departures from the Default Translation, the
owner's decision.

Until 2026-11-23 learn read a low byte of 0 as no low byte, since the upgrade
sent a high byte alone as if its low byte were 0. A 14-bit sender whose high
byte's block ended before its low byte of 0 came learned as coarse, which the
same audit found; the owner chose to mark the high byte sent alone by its
origin.

A last review before the pull request, on 2026-11-23, found that the downgrade
passed a MIDI 2.0 packet of a reserved status on to a MIDI 1.0 destination,
uncounted, though section 3.2.1.2 of the specification keeps message type 4
from a MIDI 1.0 device. It is dropped and counted since.

Until 2026-11-24 the upgrade held a high byte sent alone until its low byte,
another parameter-number message or the end of the block. A review of the MIDI
branches that day found that the channel's later notes and bends overtook it,
an MPE zone's configuration among them, and that the host's block size moved
it. Its audit recommended sending the high byte at once, the alternative the
record had turned down, and the owner took it; the record holds it "to
confirm".

Until 2026-11-24 the upgrade held MIDI 1.0's controllers 0 and 32 for the
next program change alone, as the Default Translation does, so a binding on
them could be made and never fired, and a fader on controller 0 could not be
learned. The review recommended refusing such bindings; its audit recommended
passing the two on as well, since common controllers send a fader or a button
on them, and the owner took the audit's. The implementer first had the
downgrade send a program change upgraded from MIDI 1.0 without its bank,
which kept the round trip exact; the owner turned that down the same day,
since a processor that drops controllers 0 and 32 would then lose the bank,
and a receiver sent the bank select twice ends on the same bank.

When the exporters came to send MIDI out, the downgrade came to pass only what
MIDI 1.0's bytes carry, which drops utility, flex data, stream and 8-bit SysEx
packets too: each place it serves writes MIDI 1.0 as bytes or as a host's MIDI
1.0 events, and each had filtered what came out by a rule of its own.

### D115. The computer's MIDI devices

[The decision](decisions.md#d115-the-computers-midi-devices)

Three things were built on 2026-12-12 for MIDI-CI's replies in the app (D24).
The reader names the slot of each packet's input, the writer can send to the
output in one slot, and `Device::pair_among` finds the other direction of a
device's port. The implementer chose these while building them, and the
owners have not confirmed them:

- The slots live in the reader and writer that every backend shares, so no
  backend changed. A tag in each backend's packets was the other choice.
- An input pairs with the same port in the other direction first, then with
  a device of the same name, then by WinMM's numbered names. A USB
  keyboard's input and output share one interface path on WinMM, as seen on
  Windows 10, so the first rule pairs them.
- An output that the app opens for MIDI-CI's replies alone gets none of the
  plugin's own MIDI.

The audit of the change on 2026-12-12 (D24) renamed `pair_in` and `read_from`
to `pair_among` and `read_with_slots`, and recorded the pairing rules' gaps:
CoreMIDI keys each of a device's endpoints by its own id, a loopback bus
pairs with itself, and WinMM's ports of one interface pair by their order.
Pairing by CoreMIDI's entity is on the list to confirm.

Later on 2026-12-12 one owner confirmed each choice on the To confirm list,
those chosen in the implementation and in the audit included, and the other
has not confirmed them. The same owner chose that an author can refuse a
paired output through a filter of its own, which passes every pair by default
(D24), so the reply-only output on the list is now one that this filter
passes and the outputs' filter doesn't. The filter's name, and that an output
that it refuses gets no replies while the outputs' filter opens it for the
plugin's own MIDI, were chosen in the implementation, and are on D24's list
to confirm.

When that owner confirmed the three rules on 2026-12-12, they queued pairing
by CoreMIDI's entity as a follow-up, and it was built on 2026-12-13. On macOS
a source now pairs with the destination at its index in the same entity, before
the three rules, and a virtual endpoint, which has no entity, keeps them. The
implementer chose these while building it, and they are on the list to
confirm:

- An entity's extra port pairs with its last port of the other direction.
- A port whose entity has a port of the other direction pairs within the
  entity or with nothing, never by name.
- Each `Device` keeps its entity's unique id and its index there, which the
  CoreMIDI backend reads with each list (D121).

On the Mac mini, a program renamed an IAC bus's source and destination "Keys
In" and "Keys Out", and then added two IAC entities of one name, the first
with two sources and one destination. Each source paired within its own
entity, where the rules on `main` paired the renamed source with nothing and
the first entity's second source with the second entity's destination. The
program then put the IAC Driver back as it was.

The audit of the change on 2026-12-13 found that a port whose partner was
missing from the list, above the entity's other ports of that direction,
paired with another port's partner, because the rule took the highest listed
port as the entity's last. Each `Device` now also keeps the entity's count of
endpoints of the other direction, so such a port pairs with nothing. The audit
also found that a device that the list doesn't hold, such as an open input
that had left, took the first output of its name, on `main` too. The rule by
name now pairs it with nothing, a choice that is on the list to confirm. The
race in the CoreMIDI backend's list read that it found is in D121's history.

A second audit on 2026-12-13 found the count rule correct over 201,684
generated lists. It found that the choice for a device that the list doesn't
hold applies on every system, and to an open device that was renamed, so it
is on a list of its own. A test now checks that WinMM's numbered names still
pair a device that the list doesn't hold. The by-hand test checked a source
only if its entity had a listed destination, so a source whose entity's
destinations were all missing went unchecked. It now checks every source whose
entity has destinations.

### D117. An instrument's voices

[The decision](decisions.md#d117-an-instruments-voices)

D117 was entered as decided when `Poly` merged on 2026-12-04, with nothing to
record the owner's word on it, and the record holds it "to confirm" since
2026-12-05. These rules changed after it was entered, all on 2026-12-05:

- A key's next note starts with no pressure of its own, and a pitch that its
  note-on carries beats the one its key was left at. The first form gave a new
  note all of what its key's last note was left at.
- An MPE note keeps its channel's bend, pressure and timbre from its note-off.
  A zone change releases the notes on the zones it changes and returns each
  channel that joins or leaves a zone to rest, and a bend range sent on one
  member sets its whole zone.
- `Poly::reset` came, for a processor's reset. A key that the sostenuto holds
  rings on when struck again. A host's id names its newest note, and a
  note-off matches its key as well as its id.
- `Poly::play` takes a block's audio and its MIDI, where the first form took
  the whole block through `ToPlay`.
- A voice is placed at constant power, where the first form placed it by the
  balanced law.
- `Expression::modulated`, `Sound::difference` and `VoiceFrame::into_frame`
  went, and `Tuning` became `hapto-midi`'s own.
- The instrument template declares a bypass, during which its voices go on
  reading MIDI.

### D119. The app, the dev host and the VST3 editor on Linux

[The decision](decisions.md#d119-the-app-the-dev-host-and-the-vst3-editor-on-linux)

On 2026-11-24 the owner chose X11 windows through XWayland, ALSA first with JACK
and PipeWire still possible later, and real-time priority through RTKit. On
2026-12-01 the owner left RTKit out, because cpal raises a thread only for a raw
device, which a desktop's default isn't.

Later on 2026-12-01, building JACK and PipeWire as cpal's hosts showed that
cpal 0.18.2 names a JACK client `cpal_client_<pid>_out`, its ports `out_0`
and `out_1`, and a PipeWire node `cpal-playback-<pid>`, and that it raises
its PipeWire thread only with D-Bus. The owner asked whether PipeWire alone
would leave a gap, and chose a PipeWire client of Hapto's own, behind a
feature, with JACK to come later.

An audit of the client, also on 2026-12-01, found that each stream's teardown
wrote to freed memory, that any error from PipeWire reopened the node, that a
leftover socket stopped the app at start, and that a PipeWire that hangs froze
the window for about 10 seconds at each look. The owner chose the fixes and
four additions:

- `App::with_audio`, so that an author can choose the audio system in code.
- `cargo hapto dev --audio pipewire`, which turns the feature on.
- A stub module for builds without PipeWire.
- A limit of 2 seconds on each wait for PipeWire.

After the fixes, the node's data thread was checked to run at real-time
priority in a desktop login on the VM. The owner kept the app opening its node
again once a second when the session manager removes it. That happens only
when the node has a target that doesn't exist and `node.dont-fallback`, and
the app plays again by itself once the target exists.

A second audit, also on 2026-12-01, found two gaps. The app looked for
PipeWire's socket in fewer places than libpipewire does, so with no runtime
folder set, the app could stop for the rest of the run. Nothing checked the
version of the system's libpipewire, so an app built for 0.3.49 could read a
field of the buffer that an older library doesn't have. The owner chose the
fixes and two changes. Each audio system now implements one interface in the
device module, with cpal's code in a module of its own, and the automatic
choice skips a PipeWire whose graph has no audio output.

### D120. The app, the dev host and the VST3 editor on macOS

[The decision](decisions.md#d120-the-app-the-dev-host-and-the-vst3-editor-on-macos)

On 2026-12-02 the owner asked whether VST3 is needed on macOS, and kept it,
because Cubase, Nuendo, Dorico and Bitwig load no Audio Units, and because the
VST3 exporter already builds there.

The same day the owner chose macOS 14 as the oldest supported release, over
macOS 12, which the plan recommended because Audio Units take MIDI 2.0 from
12, and macOS 11, the first release for Apple silicon. A check on a Mac mini
with macOS 26.3 had shown that each plugin's page could be kept apart on 12
and 13 too, in the host's default store through an origin made from the
plugin's id. With 14, one code path serves every supported Mac.

The same check found that WebKit keeps every store inside the app that shows
it, so a page's storage isn't shared between hosts on macOS, and that dyld
never unloads a library that has thread-local variables, so a Hapto module
stays loaded there without a pin.

When the page was built, also on 2026-12-02, each page's store came to be
named by the path of its data folder instead of by the plugin's id, so the dev
host's own pages, which have no plugin id, get stores of their own too. The
UUID became a version 8 UUID of 128-bit FNV-1a, so a plugin needs no SHA-1
crate for it. The same work checked two plugins' pages in one process, which
the record had left open, and found that the second module reuses the first
module's classes.

An audit of that work found that wry can't build a page in a host's view that
is in no window, and panicked there. The owner chose to refuse such an open
with its reason, and to check real hosts later. The audit also found that the
view applied a scale that a Mac host might give, which now it refuses, and that
nothing reported a page whose WebKit process had ended.

When the app was built for macOS, also on 2026-12-02, a check found that the
app menu's Quit lost every change since the app started, because AppKit ends
the process before `run_app` returns. The app now keeps the block as winit's
event loop ends, however it ends (D110). The same work found that Cargo doesn't
build a crate again when `MACOSX_DEPLOYMENT_TARGET` changes. So `cargo hapto
dev` sets no deployment target, and only the bundle's builds, whose target
folders `cargo hapto` alone writes, are to set it.

When the bundle was built, also on 2026-12-02, it took the plugin's id as its
identifier, as the plan said. A debug bundle became universal too, because on
the Mac mini each build for a second processor took about ten seconds from
cold. Its audit moved the bundle's name in the `Info.plist` to its file name,
so a control character in a plugin's name can't make the file invalid.

When the dev host was built for macOS, also on 2026-12-02, its layout of the
plugin's view moved from the screen's pixels to the child window's own units,
which are points on macOS, because a VST3 view on macOS gives its size in
points. The app's build script and `cargo hapto dev` went back to one list of
systems, because the dev host runs wherever the app does.

### D121. The computer's MIDI devices on macOS

[The decision](decisions.md#d121-the-computers-midi-devices-on-macos)

On 2026-12-13, while pairing by entity was built (D115), a test that made and
disposed of a virtual source and destination made another test's open fail as
gone in 3 runs of 10. The list was read by index, with each endpoint's
properties read between the reads, so an endpoint disposed of during a read
moved the later ones down a place and one was missed. The audit of that change
found that reads also listed endpoints with no name, whose properties were
already gone, on `main` as on the branch. The backend now reads the whole list
first, and again until two reads agree, and leaves out an endpoint whose name
it can't read.

A second audit on 2026-12-13 found that no test failed with the old read, and
that the list left out a live endpoint whose app had removed its name, though
its unique id still read, while every endpoint that had gone had no unique id
either. The list now leaves out an endpoint whose unique id it can't read, and
lists a live one with no name with an empty name. The churn test counted every
endpoint with no name, so another app's endpoint named "" failed it, and it
now counts those whose unique id is gone too. Two tests now read the list
while twenty earlier endpoints are disposed of. With the old read, the one
that reads the whole list missed the endpoints that stay in every run. During
churn in one process, the audit measured a single read of CoreMIDI's endpoints
missing an endpoint that stayed 9 times in 7,512 reads, and the double read in
none, with at most six reads and always agreeing before eight. On the Mac
mini, the test that reads the endpoints alone made a single read miss 6 to 12
times in each of 10 runs, and the double read in none. While two of the tests
disposed of endpoints at once, eight reads sometimes all differed, so the
bound is now 32 reads, and agreement then took at most 12 in 15 runs. The name
is now read before the unique id, so an endpoint that goes between the two
reads is left out rather than listed with no name.

The churn test's runs had sometimes failed to make the next process's client.
The audit found that this is CoreMIDI's server stopping after its last client
leaves, not the churn, and D121 lists it as Open.

### D122. The Audio Units exporter

[The decision](decisions.md#d122-the-audio-units-exporter)

On 2026-12-03 the owner chose Audio Units version 2 first, over AUv3, because
every host on the Mac that loads AUv3 loads AUv2 too, and AUv2 needs no app to
contain it.

While the exporter was built, also on 2026-12-03, the plan to build a `Send`
plugin's engine unbound, as the C interface does, gave way to binding every
plugin to the thread that opens it, as VST3 does. An unbound engine needs a
timer that the instance owns, so that way is left open until a host shows that
it needs it. `auval` first ran over SSH and found no component in the user's
folder, because only the system's registrar runs there, and it reads the
system's folder alone. It passed once it ran in the user's desktop session,
after that session's registrar was restarted to read the new bundle.

An audit on the same day found that every render allocated, that a `Close`
from inside another call freed the instance under that call, and that the
engine dropped outside a panic guard. It also found that MIDI waited through a
bypass, that the host's maximum frames had no limit, and that the plugin's
token was a generic function's address, which can differ between compilation
units. The owner chose to fix every finding and to leave Logic's `Initialize`
on a worker thread open. The same work moved the CoreFoundation code onto
`objc2-core-foundation`, announced state through the present preset for
Logic, and read the JUCE adapter's state.

A second audit on the same day found that a render checked its frames against
the maximum that the host had set, not against the buffers that `Initialize` had
made, so a host that set the maximum on another thread during `Initialize` could
have the plugin read and write past them. It also found that the MIDI selectors
didn't count themselves as in progress for `Close`, that a failed input pull
dropped the MIDI that waited, and that a listener removed during a notification
was still called. Asking whether the plugin has an editor made one, and was
refused off the main thread, so the editor is now made once, at `Open`. The
owner chose to fix every finding, to refuse an effect without an input bus at
compile time, and to share the SysEx length rule and the feature sets of the
engine's `cfg` attributes, which `build.rs` now names.

An audit of the bundle step, also on 2026-12-03, found that `auval -oop`, which
loads a component in a process of macOS's own, failed every example's
`Initialize`. A probe showed that the hosting process opens the component on its
main thread and calls `Initialize` from another thread, which the bound engine
refused. Reports say that GarageBand, and Logic for some plugins, host Audio
Units that way. The owner chose to run such a call on the main thread, through
the main dispatch queue with a time limit, over lending a `Send` plugin to any
thread, which would leave a plugin that isn't `Send` failing and a lent one
without its parts. All three examples then passed `auval -oop -strict`.

On 2026-12-12 one owner chose three things for MIDI, and the other has not
confirmed them:

- MIDI 2.0 reported only to a host that sets MIDI 2.0 as its own protocol, so
  that a MIDI 1.0 host's MIDI still goes through D114's upgrade, as D121 chose
  for CoreMIDI, over MIDI 2.0 reported to every host.
- MIDI out through both of Apple's output callbacks, in the host's protocol
  through the event list's and in MIDI 1.0 bytes through the packet list's,
  each called in the render from lists made at `Initialize`.
- MIDI-CI's replies in-band through the MIDI out, as D24 planned. D24's
  history has the rest.

Building it the same day settled the rest, which was chosen in the
implementation and is to confirm:

- The event list's block alone is called when a host sets both callbacks, as
  JUCE's wrapper calls it.
- A callback that a host sets after `Initialize` takes effect at the next
  render.
- A full list is passed on and another begun in the same render, so nothing is
  dropped for room.
- One output serves every group, and it and its callbacks are offered only by
  a plugin that sends MIDI or replies to MIDI-CI.
- The packets go in time order, those at one frame in the order sent, and a
  packet list holds each SysEx whole.
- A host protocol other than MIDI 1.0 and MIDI 2.0 was refused, and so was a
  change while initialized, and the listeners of the component's protocol were
  notified when the host's changed. The audit below replaced these.

The tests on the Mac mini, with macOS 26.3, found that AudioToolbox stands
between the host and the component's MIDI. AudioToolbox converts what a host
sends to the component's protocol, sets both of the component's output
callbacks to its own whichever one a host sets, and passes on what the
component sends in the form that the host's callback takes. It refuses a host's
clearing of either callback. The component's next MIDI out then crashes in
AudioToolbox's code, so the tests clear callbacks in the component itself. The
MIDI probe and the example synth, built under names and codes of their own so
as not to replace the components that the Mac already had, passed `auval
-strict` in and out of process, the probe's MIDI test included.

An audit by three reviewers on 2026-12-12, one against Apple's headers with
probes on the Mac, one for Rust correctness and real-time safety with 71
deliberately broken versions of the code, and one for docs, tests and style,
confirmed each finding about AudioToolbox, and found that Apple's headers
document the conversions. It found these, which one owner directed the fixes
of, and the other has not confirmed:

- AudioToolbox returns no error to a host for a protocol that the component
  refused, and keeps the host's value, so the protocol that the component
  reported could differ from the host's. The component now takes every value,
  counts one other than MIDI 1.0 and MIDI 2.0 as none, latches the value at
  `Initialize`, and notifies the listeners of its own protocol when it
  changes.
- A plugin's MIDI 1.0 channel voice messages went into a MIDI 2.0 list as they
  were sent, which the UMP and MIDI 2.0 Protocol specification forbids. They
  are now upgraded, with each group's state kept from block to block. The
  specification allows the utility, system, SysEx, flex data and stream
  messages in both protocols, and CoreMIDI's `MIDIEventListAdd` takes every
  type in either, so these now go into a MIDI 1.0 list too.
- Nothing counted what the MIDI out lost. The exporter now counts it, as the
  VST3 exporter counts its own.
- The component refused `kAudioUnitProperty_MIDIOutputBufferSizeHint`, which
  `AUComponent.h` documents. It now returns a hint.
- A render read the callbacks once, before the block, so a callback that a
  host cleared during a render was called after the clear returned. A set now
  waits for a render under way. The direction was to hold the render's
  buffers, as `Uninitialize` does, but that would make a render that starts
  meanwhile fail, so a count of renders, chosen in the audit and to confirm,
  stands in for it.
- One join served every group in a packet list, so a SysEx inside another
  group's was lost. Each group now has its own, and a reset forgets them.

The audit also found claims about AudioToolbox that the probes contradicted,
tests whose assertions couldn't fail, and prose that personified the code or
joined clauses with colons. Twelve of the deliberately broken versions passed
every test, and the tests that the reviewer wrote for them are now among the
exporter's own. `properties.rs` and `midi_out.rs` were split along their
ideas.

Later on 2026-12-12 one owner confirmed each choice on the To confirm list,
those chosen in the implementation and in the audit included, and the other has
not confirmed them.

A host check on an M4 Mac with macOS 26.3, later on 2026-12-12, loaded the MIDI
probe through `AUAudioUnit` from a host program in Swift, in process and out of
process. Everything matched this record except one limit of AudioToolbox out of
process, which the record now states. It also answered the Open about the
buffer size hint. A host reads the hint out of process too, but a hint of 64
or of 1,000,000 doesn't change the limit. Out of process, 30 Discoveries in one
block got 128 SysEx7 packets in the next render, which held 21 whole Replies
to Discovery and one cut short, and 8 replies were lost. Through the packet
list's function, 56 of 100 replies arrived.

The exporter now sends at most 96 packets of MIDI-CI's replies in a render
(D24), a number chosen in the implementation and to confirm. With it, the same
check got all 30 replies out of process, 16 whole in one render and 14 in the
next, and all 100 through the packet list's function. A probe built for the
check with a Profile Details reply of 1,021 bytes got it whole over two
renders out of process, where before the change AudioToolbox cut it at 128
packets. `auval -strict` passed the probe in and out of process.

On 2026-12-17 the first load in Logic Pro 12.2, on an M4 with macOS 26.3, played
an instrument built on Hapto but showed an empty window with a spinner. Logic
ran the component out of process, in macOS's hosting service, which logged that
the view factory returned no view. The view had opened the editor inside the
factory's call, before any host puts the view in a window, and the page's
WebView refuses a view in no window, so every host got no view, in process too.
The tests missed it, because their editor opened in any view and their host
found the factory class by name, not through the bundle. The editor now opens
when the view first moves into a window, and the tests' editor refuses a view in
no window, as the WebView does. Naming the component's own bundle in `CocoaUI`
was tried and failed, because `NSBundle`'s `classNamed:` finds a class made at
run time only in the main bundle. A probe that asks for the view through
`AUAudioUnit` got no view in process and an empty one out of process before the
change, and the page in both after it.

An audit by three reviewers the same day, one for memory safety with
deliberately broken versions of the code, one against Apple's headers with
probes on the Mac, and one for docs, tests and style, found these, and the fixes
followed:

- The WebView keeps a strong reference to the view that it opens in, so a view
  whose editor had opened was never freed when the host let it go, and its page
  ran on until the instance closed. The editor now opens in a child view that
  fills the view, and the tests' editor holds its view as the WebView does.
- A size that came while the view was in no window never reached the page,
  because the WebView doesn't place itself then. A view that moves into a window
  tells an open editor its size again.
- A host that closed the instance from inside the editor's open freed the engine
  while the view still used it to count the open's fault. A probe with Guard
  Malloc crashed there. The view now opens the slot itself and counts a fault
  only while the slot isn't released.
- A `Close` on another thread leaks the engine without marking the slots, so a
  view put in a window afterwards opened its editor on a dead engine. The view
  now checks the engine's own record of its release too, and a release that
  misses a slot leaks the engine.

On 2026-12-22 a bounce from Logic Pro 12.2, on an M4 with macOS 26.3 and with
Logic's MIDI 2.0 setting on, played notes at velocities of 64.00, 64.34 and
64.72 as three identical notes, on an instrument built on Hapto. A build that
logged the component's calls showed that Logic set MIDI 2.0 as its own protocol
before `Initialize`, and that the component reported MIDI 2.0 from then on, but
that the three velocities arrived at 64 each in MIDI 2.0 messages. The component
had reported MIDI 1.0 when it was opened.

Two more builds were tried in Logic. One always reported MIDI 2.0, and one
reported it until `Initialize`. Both got the three velocities unrounded. One
owner chose to report MIDI 2.0 until `Initialize`.

An audit by three reviewers the same day, one for correctness with 57
deliberately broken versions of the code, one against Apple's headers with
probes on the Mac, and one for docs, tests and style, found these, and the fixes
followed:

- The record blamed Logic for the rounding. A program that opened the component
  out of process through the version 2 API, set MIDI 2.0 and then initialized it
  got the same three velocities at 64, so AudioToolbox rounds them.
- A MIDI 1.0 host's MIDI can now go to MIDI 2.0 and back, which the first form's
  checks had missed. The record states what that changes. Reporting MIDI 2.0
  only inside macOS's hosting service would avoid part of it, and is left to the
  owners.
- A render under way at `Uninitialize` read the protocol again after the
  instance was marked as uninitialized, so it could send a MIDI 2.0 list to a
  host that set no protocol. A render now reads the protocol that `Initialize`
  latched.
- The change at `Uninitialize` was notified before the processor was taken back,
  so a listener that initialized the instance again left it with no processor
  and every render refused. It is now notified last.
- The change at `Initialize` was notified on the main thread while the calling
  thread waited, so a listener that needed a lock of the calling thread's would
  have waited forever. Both changes are now notified on the calling thread.
- A host's set on one thread during an `Initialize` or an `Uninitialize` on
  another could leave a listener with the wrong protocol. Each change and its
  comparison now hold the instance's lock.
- A plugin that sends MIDI and takes none notified a change of the protocol that
  it doesn't have.

On 2026-12-28 the other owner accepted what this costs some MIDI 1.0 hosts, and
confirmed the decision.

### D123. The Audio Units bundle

[The decision](decisions.md#d123-the-audio-units-bundle)

On 2026-12-03 the owner chose to take the `AudioComponents` entry from a record
that `export_au!` puts in the module, over a new manifest key and a generated
file, because the manifest gives every part of the entry except the type, which
follows the plugin's MIDI input, and that is written in Rust. The owner also
chose to have `export_au!` export nothing off macOS, in place of D122's refusal,
so that the examples and the template write one line for every system.

The audit of the same day found that a refused `--install-system` stopped at the
VST3 bundle and never tried the component, and that a version too large for
Audio Units failed only after the VST3 bundle was laid out, leaving a half-built
component. It also found that a crate which stopped exporting an Audio Unit kept
its old component, and that the SSH hint followed every failure of `auval`. The
owner chose to fix all of them, to run `auval` out of process too, and to bind
the two crates' copies of the record's format with a golden record.

### D124. The computer's MIDI devices through Windows MIDI Services

[The decision](decisions.md#d124-the-computers-midi-devices-through-windows-midi-services)

On 2026-12-04 the owner asked for MIDI 2.0 on Windows. That day, Microsoft's
In-box Preview 15 fixed the `Windows.Devices.Midi2` API for shipping in
Windows, whose surface Preview 11 had locked. A survey of a Windows 11 26H2
guest found that neither the Tools nor the Transports package of Previews 14
and 15 registers the API for other programs. It also found that
`windows-bindgen` 0.65 and 0.66 write bindings for the API that don't compile,
which windows-rs fixed in 0.101. A Rust program built on Windows 10 listed the
guest's endpoints with the package's DLL beside it and panicked without it.

The owner chose to pick the backend at run time, with WinMM wherever Windows
MIDI Services can't be used, and to let an author force WinMM in code. The
plan's eleven decisions were set out on a page with a recommendation each, and
the owner picked every recommendation. Three of them had changed in the
discussion:

- The DLL. The owner first chose to ship it with every app. Microsoft's terms
  bind whoever ships it, so it became an author's choice that Hapto's examples
  make.
- The bindings. Generating WinMM's too was first recommended, until the
  lockfile showed that cpal, wry and webview2-com share WinMM's `windows`
  crate.
- MIDI in. The COM extensions were first recommended, until Microsoft's client
  code showed that both paths deliver the service's buffer with one timestamp,
  so they differ only in cost on the service's thread.

An audit of the first pull request by three reviewers, the same day, found
that a PC with the API would list no devices, that dropping the last list
waited for a service that was still starting, and that a disabled service
passed the checks. The owner chose these changes:

- `Devices::new` stays on WinMM until the backend lists devices.
- The backend thread runs for the whole process and is never joined, in place
  of one that the last list joined.
- Hybrid mode uses Windows MIDI Services, as Microsoft's detection sample
  does, in place of WinMM, which the plan's sixth decision had said.
- `Devices::through` and `MidiApi::WinMm` became `Devices::with_api` and
  `MidiApi::Winmm`, for Rust's naming guidelines.

The audit also added the sample's check of the service's configuration,
`ApiError` in place of `None`, the calls into the API as methods of the value
that the detection makes, and all six of Microsoft's go-live terms in the
record.

The second pull request, the same day, made the backend list the endpoints. An
audit by three reviewers found four problems:

- A list of devices that can't open yet would be worse than WinMM's.
- A backend that failed after the checks stayed chosen, with an empty list.
- Frequent updates could keep a list from being read.
- A MIDI 2.0 endpoint's directions came and went as its function blocks
  arrived.

The owner chose these changes:

- `Devices::new` stays on WinMM until the backend opens devices, in place of
  switching once the backend lists them.
- A new list uses WinMM in Hybrid mode, in place of the first audit's choice,
  because a class-compliant MIDI 1.0 keyboard on Windows' own class driver
  reaches only WinMM there.
- A device is keyed by the service's id for its endpoint, in place of the
  plan's USB vendor, product and serial, because the service already keeps a
  serial-numbered device's id in any socket, as the Xkey25's did on the guest.
- A MIDI 1.0 cable takes the name of its MIDI 1.0 port, which follows the PC's
  naming setting as WinMM's names do, in place of its block's new-style name.

The audit also moved the session to the pull request that opens devices, as
Microsoft's porting guide asks. A reader is refused once the backend has
failed, the lists are marked only when what they read changes, only an added
endpoint or port enters the list, and a handler drops a panic in itself.

The third pull request, the same day, opened inputs. The owner chose one name
for what every backend makes in the system's MIDI service, set once for the
process by `set_app_name`, in place of a name for Windows MIDI Services'
session alone. `hapto-standalone` sets the plugin's name, and
`App::with_midi_name` sets another. The test of a virtual MIDI 2.0 device
moved to this pull request from the second, because a virtual device lasts
only while a connection to it is open.

An audit of the third pull request by three reviewers, the same day, found
these problems, each checked on the test guest or in Microsoft's code:

- After the MIDI service restarted, every open failed, because the service had
  forgotten the session.
- WinMM gave the General MIDI Synth the same id as the new backend, so a WinMM
  device could open through the wrong API.
- Messages that came as a connection opened were lost.
- An input stayed open after its device left the list while its endpoint
  stayed.
- The reader cut a SysEx short at a utility or stream message, which the UMP
  specification lets come inside one. That was older than this pull request,
  which made Windows the third backend to deliver such messages.

The owner chose these changes:

- The backend's keys start with `wms:`, in place of each `Device` carrying
  the API that listed it.
- A refused open returns `Gone`, `InUse` or the new `Refused`, in place of
  `Gone` for every refusal.
- The reader keeps utility and stream messages inside a SysEx, in this pull
  request.
- The app's priority class, which Microsoft's thread raises, is recorded and
  left as it is.

The audit also brought a new session when the service has forgotten the old
one, the first input on a connection before it opens, an input that closes
when its device leaves or its endpoint comes back, `MessageType::has_group`
in place of five copies of the check, and `set_app_name` returning a `Result`.

The fourth pull request, the same day, opened outputs, and moved
`Devices::new` to the backend outside Hybrid mode. D115's table of held notes
merged every group onto one set of channels and ended notes on group 1, which
would have missed a MIDI 2.0 endpoint's notes on other groups, and which
already did for MIDI 2.0 inputs on ALSA, CoreMIDI and Windows MIDI Services.
The owner chose these changes:

- The table counts each group apart, for inputs and outputs alike, in place
  of a fix for outputs alone.
- An output follows the protocol that its endpoint negotiated, in place of the
  plan's MIDI 2.0 to every UMP endpoint.
- D115's feed hands every backend packets, and the backends that send bytes
  read them from the packets, in place of a second feed for packets.

Its audit found that the first list on the backend was empty when
`Devices::new` returned, so code that read a new list once found no device,
and that `Devices::is_ready`, which the pull request added to say when a list
was full, turned true half a second before the list was. The owner chose one
way to make a list, whose list is full when it returns, in place of a list
that fills later or a second constructor that doesn't wait. So the first list
waits for the service to list its devices, at most three seconds, and reads
through WinMM if it doesn't, and `Devices::is_ready` went. The audit also
brought these changes:

- A connection is kept by its endpoint's arrival, because an output whose
  thread a close left behind held the connection of an endpoint that had
  gone, and the endpoint that came back was opened on it.
- An output's share of a connection is a guard that its thread drops, and
  the output holds a second mark on its ring, as a WinMM output does.
- A SysEx stops between sends at a close, and a send that finds the queue
  full is made once more.
- An endpoint that hasn't negotiated takes the protocol that its group
  terminal blocks declare.
- An output's thread reads the endpoint's protocol only after the list
  changes, without taking the list's lock on every wake.
- CoreMIDI's output takes the feed's packets as they are, in place of reading
  them into bytes and back.

The fifth pull request was to have `cargo hapto` put the DLL beside an app that
opts in, as the plan's first decision said. The owner dropped it, so Hapto
ships no copy of the DLL. An app on JUCE's backend for the service ships none
either, and reads through the service only where Windows has the API, which
Hapto does already with no change. That leaves one way, keeps Hapto's examples
clear of Microsoft's preview terms, and leaves the copy beside an app to an
author who wants the service before Windows has it.

### D125. Typed parameters and the control hook

[The decision](decisions.md#d125-typed-parameters-and-the-control-hook)

On 2026-12-06 the owner asked what `useControl` would solve that `useParam`
doesn't. The answer split the plan for the page's controls into two layers: the
calls that only Rust can answer, a step by the parameter's own step, a reset and
an entry in its units, which belong on `useParam`'s result for any control, and
the input of a drawn control, which `useControl` maps onto those calls. The
owner had the plan written that way.

The owner then chose the template's own controls as the examples, over a package
of controls or the hooks alone; a drag, the keys, the wheel and a double-click
for `useControl`, over the same without the wheel; and no generated module that
binds the hooks until commands are generated. The choice was for a slider and a
knob in the template. Each kind has one parameter besides its bypass, so the
implementer drew a knob on that parameter and a switch on the bypass, and the
slider in the example gain.

`useParam` needs each parameter's name and kind, and a choice's labels, while
the page runs, to fill in `choice` and `setChoice`, so `createHooks` came to
take the generated `PARAMS` beside its type, with the event, command and value
maps given defaults. A step, reset or entry held before the snapshot became a
barrier, as a call is, because the native side works out its value from the
value before it, so it can't be merged with a set as another set can.

An audit by three reviewers, the same day, found that a step inside a drag
started from the store, which automation had moved, rather than the value the
drag showed. It found that `useControl` left a gesture open when its control
unmounted or its parameter changed mid-drag, and kept the host's keyboard after
a click on a control focused from the keyboard. It also found that a step could
stick at the start of a skewed range or in a lattice finer than an `f32`, that a
step of 0 didn't always return its value, which made a property test fail on
some runs, and that the default for a page's unused maps let any name compile.
The owner chose these changes:

- The wheel, the arrow keys and Page Up and Page Down keep moving by the
  parameter's own step, in place of a share of the travel that is at least one
  step.
- A bool's text other than the words for on and off reads as nothing, for a
  page's entry and a host's text entry alike, in place of reading as off.
- `useControl` stays one hook that picks by kind, in place of `useSlider` and
  `useSwitch`, and takes the page's own ref and sets `touch-action` itself.
- The template keeps its knob and bypass switch.

The audit also brought `id` and `setChoice` to the results, `Empty` with no
keys in place of `None`, a choice's label rounded as Rust rounds it, a key that
the map lacks read as a continuous parameter, the keys ignored during a drag,
and `Dispatcher::write` and `ComputedWrite` in place of names that the glossary
gives another sense.

On 2026-12-07 a review found that a held arrow key or a swipe on a trackpad
made one undo step for each event, because `useControl` sent each step alone
and a step outside a gesture is a gesture of its own. Thirty steps sent to the
dispatcher in a run by hand made thirty undo steps, and one inside one gesture.
The owner had the steps of a held key and of a run of wheel events put inside
one gesture, in the page alone. A key's gesture ends at its release, so a tap
is still one step. A wheel has no event for its end, so its gesture ends after
300 ms without one. `useParam` held every native state during a drag, which
would have kept the control still under a held key, so it came to show the
answer to a step, a reset or an entry inside a drag.

An audit of the change, the same day, found that a held key was kept by its
name, which can change before its release, that a press of another button did
not end the gesture, and that the record gave the wrong rule for undo during a
gesture. All three were fixed. It also found two things that a page must do,
which the docs now say: call the returned `onKeyUp` and `onBlur` from handlers
of its own, and give two controls of one parameter a `useParam` each.

The owner confirmed on 2026-12-07, as built, the choices made beyond the
owner's: `PARAMS` passed to `createHooks` at run time, a step, reset or entry
held as a barrier that shares the calls' cap, a hundredth of 0..1 for a range
with no interval, a choice's label read from its position, and `options.ref`
for the page's own ref. The owner confirmed four more for the gesture of steps
the same day: 300 ms of quiet for the wheel, a pointer's press ending it, no
timer for a key's release that never arrives, and `useParam` showing the answer
to a step, a reset or an entry inside a drag.

### D126. Commands are the plugin's methods

[The decision](decisions.md#d126-commands-are-the-plugins-methods)

Planned on 2026-12-01 as P10 of the comparison of Hapto's first plugin with
Tauri's first app, and queued on 2026-12-05. A page's commands were closures
made with the editor, so they couldn't borrow the plugin, and the gain example
set a flag that its idle read to arm learn. Their TypeScript was written by
hand, so a renamed command still compiled.

On 2026-12-07, before the build, the owner asked how Tauri handles each open
question, and chose with those answers in hand. Tauri runs a command without
`async` on the main thread as its message arrives, with the app's state behind a
lock, runs an `async` command on its async runtime with a channel for progress,
has each marked command listed again in a handler, and rejects a failed call
with its error serialized. The owner asked whether a call that waits for the
plugin's tick would delay what the page's controls change in the plugin. It
doesn't, because a parameter's or a value's write is no command and doesn't
wait. The owner then chose:

- A call waits for the plugin's next tick and runs there with `&mut self`, in
  place of running as its message arrives when the plugin is free.
- A way for a plugin never to block the page while long work runs. A plugin has
  no async runtime and its state has no lock, so the work's result has to come
  back to the main thread, and `Task` does that, its work on a worker thread and
  its steps at a tick, in place of an `async` command.
- An impl block marked with an attribute and named once in `impl Plugin`, in
  place of each command listed again, as Tauri lists them. The owner asked
  whether a function outside an impl block could be a command. It can't, except
  through a method that calls it, or as an associated function of the block,
  which takes no `self`.
- An error's text for a failed call, with an outcome that the page acts on in
  the `Ok` type, in place of the error serialized as data.

Built the same day, with a `Task` for long work: work on a worker thread, or on
the main thread with the plugin free, then steps with the plugin. Before it was
audited, the owner asked for a critical review of the choices, for the
developers and the agents who write Hapto code. The review found that a block
whose `impl Plugin` didn't name it compiled and failed only at the page's type
check, that `pub` as the mark of a command exposed to the page any public method
put in the block, that a command returning a `Task` couldn't be tested without a
host, and that a step can't start more work, so a pick, decode and keep flow
can't be written as a `Task`. The owner asked whether a plugin's state must be
single-threaded. It needn't be by Rust's rules, but every format calls the
controller side on one thread, Hapto's per-tick guarantees rest on one writer,
and a lock shared with workers could block the host's main thread, so it stays.

The owner then chose to keep long work out of this change, for `async` commands
and a mailbox to the plugin's next tick in a change of their own, and a
generated module for the page's values and hooks in another. In this change
every function of the block became a command, the macro came to check that the
plugin names its block, `Commands::call` came to run a command as the page does
for a test, the attribute on a free function came to say where it goes, and
`Task` was taken out.

An audit by three reviewers, the same day, found that a doc comment that held
`*/` ended its JSDoc early, so the generated file failed the page's type check,
and that one refused command made the macro drop its whole block, so the
compiler then reported false errors at the block's callers and at `COMMANDS`. It
found that a `#[cfg]` on a command broke the build where the `cfg` was off, that
a type named `Commands` clashed with the interface, and that a few names that
the macro wrote could clash with an item of the plugin's. It found that a page
that reloads within a tick could take the earlier page's answer, that the docs
promised an `Option` argument could be left out while the TypeScript required
it, and that the template's page still told its author to write the commands'
types by hand. Errors about a parameter's or a result's type pointed at the
attribute, and several behaviours had no test, the keyboard's hand-back during a
command among them. All were fixed.

The owner chose these:

- A command compiled only on some systems is refused, in place of keeping its
  `cfg`, so the page's types are the same on every system.
- An `Option` parameter's key is optional in the TypeScript, in place of
  dropping the promise from the docs.
- A plugin depends on ts-rs 12 itself, as the docs say, in place of a re-export
  from `hapto-host`.
- The template's page passes the generated `Commands` to `createHooks` now, in
  place of waiting for a generated module of hooks.

After the audit the owner asked whether the refusal stops a plugin from running
different code on each system, and asked that Hapto not solve again what Tauri
has solved. Tauri's core takes a `cfg` on each entry of `generate_handler!`, and
a call of a command that another system left out fails with "command not found",
because Tauri writes no TypeScript. tauri-specta, which writes it, lists
commands by path alone, so a typed command exists on every system, and an app
gives it a version for each system. Hapto's refusal matches, so it stays, and
the macro's docs and its refusal now show that pattern.

A review of the pull request, the same day, found that the macro refused every
`cfg_attr` on a command, also one that adds an attribute such as
`tracing::instrument` and so hides nothing. It found that `hapto-host` took
ts-rs with `no-serde-warnings`, which Cargo then turned on for a plugin's own
derives, so ts-rs no longer warned a plugin of a serde attribute that it
couldn't read. Both were fixed. The feature is now on the bridge's dependency
alone, which a plugin's build leaves out. The review also found that a write
that the page sends after a call and before the plugin's next tick takes effect
before the command runs, where a closure had run inside the page's call. The
owner accepted that, because the tick tells the page what the command changed,
so a control ends on what the plugin holds, and the docs now say that a page
awaits a call when a write must follow it.

### D127. Long work as async commands

[The decision](decisions.md#d127-long-work-as-async-commands)

Queued on 2026-12-07 as P12, when the owner chose to ship P10 with plain
commands only, after a `Task` of work then steps was built and dropped. The
queue's plan was a main-thread executor of Hapto's own, polled at the plugin's
tick, with a context named `Cx`.

On 2026-12-07, before the build, the owner asked that Hapto not solve again what
Tauri has solved, and chose with Tauri's answers in hand. Tauri runs a plain
command on the main thread and spawns an async one on its tokio runtime, which
an app may replace, reaches the main thread with
`AppHandle::run_on_main_thread`, and streams progress through `ipc::Channel`,
which the page makes and passes as an argument. The owner chose these:

- An async command's future runs on a tokio runtime, as Tauri's does, in place
  of the planned main-thread executor.
- Progress streams through a `Channel<T>`, as Tauri's does, in this change, in
  place of a later one or of bound values alone.
- The handle is `PluginHandle<Self>`, after Tauri's `AppHandle`, in place of
  `Cx<Self>`.

The owner then asked how often a plugin's author would type `PluginHandle`, and
whether `Cx` would be cleaner. It is typed once in each async command's
signature and once where a thread keeps one, and the code that uses it reads the
variable's own name, as a Tauri command's `app: AppHandle` does, so the name
stayed. The macro knows the handle and a channel by their types rather than by
their written names, as Tauri knows `AppHandle` and `State` through a trait, so
an alias of either works.

On 2026-12-07 three reviewers audited the change before its pull request, one
each for correctness, design and docs, and code quality and tests. They found
that a plain command's channel messages reached the page after its result, that
the editor's parts said no command ran while a handle's closure did, and that a
channel went on queuing messages for an editor that the host had closed while
its sends never failed. They found that a release from inside a tick never
closed the mailbox, that `Commands::call` gave a command a handle that ended
with the call and never ran a kept handle's closures, that `JoinError` dropped
the panic's message, and that one test could fail on a slow machine. All were
fixed, and the mailbox and the queue of what returns to the main thread became
one closable list each in one mailbox for each instance. The owner chose these:

- Tests call a command through `Driver::call`, on the instance's own mailbox, in
  place of `Commands::call`, as Tauri tests through a mock app that holds the
  real state.
- The channel is `hapto_host::ipc::Channel`, as Tauri's is
  `tauri::ipc::Channel`, in place of a channel at the top level beside the MIDI
  channel.
- The runtime takes two worker threads, in place of one for each core, because a
  host runs many plugins in one process.
- The end of an instance aborts its async commands, in place of letting them run
  to their end.

On 2026-12-07 a second round of three reviewers audited the change after those
fixes. All three found that an engine bound to no thread, which the C interface
makes for a `Send` plugin, never ran the closures that the plugin's handles
sent. They also found that a test's channel kept its messages where nothing read
them, that a call of `Driver::call` made inside another cleared the outer call's
waker, that the tick still ran the closures that it had taken after a release
from inside one of them, and that a send's error on a closed page threw away a
load whose `?` met it. They found that two of the first round's fixes had no
test that failed without them, that one test passed for the wrong reason, and
several smaller things. All were fixed, and CI now runs the host's unit tests
built with the C interface alone. The owner chose these:

- A send succeeds and drops the message once the page is gone, as Tauri's does,
  and `is_closed` says so for a stream, in place of a send that fails.
- A test takes a channel's messages with `Driver::messages`, in place of a call
  that drops them.

A review of the pull request, on 2026-12-09, found that a build for the C
interface never pinned its module, so a host that unloaded it once the runtime
had started would crash as the runtime's threads went on. It found that
`spawn_blocking` could start up to 512 threads in the host's process, and that a
panic in the drop of a value that a waiting closure captured skipped the rest of
a release, so the plugin went on ticking and never dropped. It found that
nothing checked that a handle's or a channel's sends stayed off the audio
thread, that `Driver::call` waited without a bound, and that the runtime's doc
stated that macOS unloads no module while the module's doc kept it open. All
were fixed. Starting the runtime now pins a build for the C interface on Windows
and Linux. On Windows a probe checked it: a DLL that linked the static library
stayed loaded after `FreeLibrary`. Whether it stays loaded on Linux is not
checked. Blocking work runs on at most eight threads, and the release closes the
mailbox in a guard of its own. A debug build panics at a send under the
audio-thread mark, and `Driver::call` fails a command that hasn't ended within
ten seconds. The module's doc now says that macOS never unloads one, as a check
on macOS 26.3 found (D120).

An audit of those fixes, on 2026-12-09, found that a drop that panicked while
another waiting closure's panic unwound still aborted the host's process. It
found that `Driver::call`'s doc said a slow machine never fails a test, though
its ten seconds count the command's own work, and that four docs stated as fact
that a build for the C interface stays loaded on Linux, which the record kept
unchecked. It found that the doc of the blocking threads' ceiling didn't say
that blocking work which waits for other blocking work stalls behind it, and
smaller things in the docs of the audio-thread check and in the changelog.
Those were fixed. The close now hands back the waiting closures, and the
release drops each in a guard of its own.

The same day, the pin was checked on Linux, on Debian 12 with glibc 2.36. With
the pin, a shared library that linked the static library stayed mapped after
`dlclose` once the runtime had started. Without it, the library stayed mapped
too, because glibc keeps a library loaded while a live thread has a
`thread_local!` value's destructor in it, as the runtime's threads do. So the
crash that the review of the pull request found is a Windows one, and on glibc
2.36 the pin makes explicit what the C library already does.

A second audit of those fixes, the same day, found that the close had left its
own guard when the waiting closures began to drop one at a time. So a close
that panicked, as a debug build's does on the audio thread, ended the whole
release, and the timer went on ticking a plugin that never dropped. It found
that the docs said glibc keeps a library loaded for any thread-local destructor
in it, though the run behind that had left both of std's kinds. It found that no
run showed the runtime's threads keeping the library loaded on their own, and
smaller things in the docs of `block_in_place`, of `Driver::call`'s ten seconds
and of the calls that lock. Those were fixed, and the close runs in a guard
again.

The audit's own runs, on the same system, left std's two kinds of destructor
apart. A `thread_local!` value's kept the library loaded. The one behind std's
handle to a thread let `dlclose` unmap it, and the process then crashed as the
thread ended, as D105 says. A call that started the runtime on a thread that
ended before the `dlclose` showed that the runtime's threads alone keep the
library loaded, with the pin and without it.

A third audit, the same day, found that the guarded close still left the
mailbox open in that debug build. The release went on, but the closures that
waited dropped later, with the mailbox's last reference and outside any guard.
The close now makes no check for the audio thread, so a release closes the
mailbox on whatever thread the host runs it.

### D128. Generated values and one bindings file

[The decision](decisions.md#d128-generated-values-and-one-bindings-file)

Queued on 2026-12-07, after D126 and D127, with a values file and a module that
binds the hooks beside the parameter map and the commands' types. Before the
build, the owner chose with Tauri's and tauri-specta's answers in hand. Tauri
has no state that it keeps in step with the page, but tauri-specta declares its
typed events with a derive and a list, writes one `bindings.ts`, and binds its
commands to Tauri's global `invoke`. The owner chose these:

- A struct of the plugin's `Value<T>` fields derives `ValueFields`, and the
  plugin names it in `Plugin::VALUES`, in place of keys bound in the editor
  that the app would learn by running the editor's bindings.
- One generated `hapto.ts` holds the parameter map, the commands' and values'
  types and the bound hooks, as tauri-specta's one file does, in place of four
  files.
- The module binds the hooks at import to a client on the WebView, in place of
  a `bindHooks(client)` that each page calls.
- `Page::value` is removed, so the struct is the one way, in place of keeping
  it for a value made at run time.

On 2026-12-07 three reviewers audited the change before its pull request, one
each for correctness, design and docs, and code quality and tests. They found
that the derive's refusal of a field with `#[cfg]` held only where the field
was on, because Rust removes a field whose `#[cfg]` is off before a derive
runs, and that the derive's code failed to build for a struct that another
macro passed in. They found that importing the module made a client that sent
`ready` every second, that `page_module` and `Commands::typescript` were two
public writers of the page's TypeScript, and that the module's imports took
the names `Channel` and `Empty` from the plugin's types. They also found that
an editor that bound no values went unnoticed, that two public types were
named `Values`, and that some text still described two generated files. All
were fixed, and the owner chose these:

- The module's client is made the first time a hook runs, through
  `webviewHooks`, in place of at import.
- `page_module` is hidden plumbing for the app, and `Commands::typescript` is
  gone, in place of two public writers.
- The values stay a derive, and its refusal of a field with `#[cfg]` goes, in
  place of an attribute that refuses one on every system.
- The bridge's `Values` is `BoundValues`, in place of two types named `Values`.

On 2026-12-07 a second round of three reviewers audited the change after those
fixes. They found that `useCommand` made its client only when the page first
ran a command, so a page of commands alone gave the keyboard back to the host
only after its first click, and that the reserved names left out the module's
imports and consts. They found that "module" now meant both the plugin's
binary and the generated file, at times in one sentence, that `into_editor`
and `Values::bind` disagreed about a struct with no fields, and that no test
declared a type that only a value names. They also found that the derive
reported a field that isn't a `Value<T>` twice, and that some docs were stale
or unclear. All were fixed, and the owner chose these:

- The generated file is the page's bindings, after tauri-specta, and
  `page_bindings`, `--page-bindings` and `page_bindings.rs` are named to match,
  in place of a module whose name the plugin's binary already has.
- A helper that fakes the WebView for a component's test, as Tauri's `mockIPC`
  does, is queued as a change of its own, in place of building it here or only
  describing the pattern.

### D129. A fake WebView for a page's tests

[The decision](decisions.md#d129-a-fake-webview-for-a-pages-tests)

Queued on 2026-12-07, when the owner chose, after D128's second audit, to build
a fake of the WebView for a component's tests as a change of its own. On
2026-12-08, before the build, the owner chose with Tauri's answers in hand.
Tauri's `@tauri-apps/api/mocks` replaces the functions on
`window.__TAURI_INTERNALS__`, and its `clearMocks` deletes them, because Tauri's
`invoke` reads them at each call and keeps no state. A page's client keeps its
snapshot and its held writes, and its transport keeps a keyboard watcher, so the
fake had to reach them. The owner chose these:

- The window holds its one client, which `clearMocks` closes, in place of a
  registry in the package or a reset of the test's modules.
- The fake answers `ready` with a snapshot of the test's parameters and values,
  in place of a snapshot that the test sends.
- One handler answers every command, as `mockIPC`'s callback does, in place of
  a map of functions typed by the bindings or replies sent through the native
  end.
- The example gain's page has the component tests, in place of the template's
  page too or the docs alone.

On 2026-12-08 three reviewers audited the change before its pull request, one
each for correctness, design and docs, and code quality and tests. They found
that a mounted hook kept a closed client, because the hooks didn't list their
client among their effects' dependencies, and that `clearMocks` rejected the
commands in flight, which failed a test whose page runs a command without
catching its error. They found that a value of `undefined`, or a result that
JSON can't carry, failed the client, and that the fake told the hand-back apart
more loosely than the native side does. They found that no test checked that
closing stopped the client, and that the gain's tests left most of its label
field untested. They also found a line over the docs' width, the claim that the
snapshot shows at a component's first render, and prose that says the code
answers or asks. All were fixed, and the owner chose this:

- `clearMocks` leaves the commands in flight unsettled, as Tauri's mocks and a
  closed window do, in place of rejecting them as `Client.dispose` does.

On 2026-12-10 a review before the merge found that a page's tests sent the
protocol's own messages through the returned end, so a new field in a
parameter's state would break each of them. The owner chose this:

- The returned end has `param` and `value`, which send a state by the names
  that the test gives, in place of recording that a change to the protocol
  breaks a page's tests.

### D134. A parameter's menu and MIDI learn

[The decision](decisions.md#d134-a-parameters-menu-and-midi-learn)

Queued on 2026-12-05, when the example gain spent about 90 lines on one Learn
button. On 2026-12-09, before the build, the owner chose these:

- A right-click opens a native menu, which is the host's own where a VST3 host
  offers one, with Learn and Forget added, and the system's elsewhere, in place
  of a menu that the page draws or the host's alone.
- A page that draws its own menu gets the same items, the host's among them.
- The system's menus are drawn by hand on each system, in place of muda.
- `useControl` takes the page's own items.
- The C interface would get the system's menu at once, and the JUCE adapter's
  host menu later. The adapter shows no editor yet, so neither was built, and
  D134 says that the C interface has no menu.
- A parameter's declaration keeps learn off it, in place of a field of learn's
  `Config` or a method of `Learn`. It was planned as part of this change, and
  the owner chose it once the rest was built.

On 2026-12-09 four reviewers audited the change before its pull request, one
each for the Rust code's correctness, the page's correctness, design and docs,
and code quality and tests. They found that the VST3 menu released a target
that the host only lent, and gave an item the tag 0 that a separator shares,
so a JUCE host could run nothing. They found that two menus asked for in one
tick both popped up and that a choice from the older one ran the newer one's
item, on Linux too, and that a list dropped before the snapshot or asked for
a parameter that the plugin doesn't list was never answered. They found that
a control inside another opened two menus, that a Ctrl+click on macOS also
started a drag, and that a Win32 label lost its `&`. They found tests that
missed a dispatcher borrowed across a menu, the host's menu inside the
webview, a scale, flags and a separator in the host's menu, and a submenu read
back on the page. They also found docs that said what the code doesn't do,
duplicated code, and names that broke the style rules. All were fixed, and
the owner chose these:

- The gain's Reset stays always enabled, and D134 says that M3's rule is for
  a Reset of Hapto's own, in place of the default's position in the protocol
  or no Reset in the example.
- Having the engine keep a plugin's parts alive, so that a plugin needs no field
  it never reads, is a change of its own, in place of making it here or leaving
  it.
- `docs/style.md` lets a `with_*` method that takes a closure run it with a
  borrow, as std's `with_borrow_mut` does, in place of renaming
  `EditorParts::with_learn` and `Driver::with_learn`.

While it was built, the system's Win32 menu moved from the webview to
`hapto-host`, because the webview has no unsafe code. The menus moved to the
editor's tick, because a tick inside a menu's own message loop would have
borrowed the dispatcher a second time.

On 2026-12-09 four reviewers audited the change a second time, with the same
four parts. They found that an Audio Units view and its editor kept each other
alive through the system's menu, which held the view, so the editor never
closed. They found that a page's message panicked while a command held learn
across a dialog, that a choice of a host's item by a place past the menu's
end reached the host, and that Hapto's tags could match the host's own. They
found that a page couldn't tell learn that is off from learn that can't drive
a parameter, that the word `learnable` meant two things, that the texts of
Learn and Forget had no hook, that the host's menu and the system's had two
shapes and two item types, and that a press with Ctrl held did nothing on
Windows and Linux. They found that a release build's page cancels every
right-click, so a control read every menu as opened inside another, and that
each GTK menu stayed in the helper. They found tests that missed armed over
learned, a parameter made at run time without learn, a learn state changed
elsewhere, an empty host menu, a group that the host left open, and two
bindings of one parameter. They also found that the host's window, which owns
the Win32 menu, gets the menu's notifications, and that no test runs the
AppKit menu or the GTK menu. All were fixed but three, which D134's Open list
holds. The helper still keeps a GTK menu, but one for each page in place of
one for each menu. The host's window still owns the Win32 menu, and no test
runs the AppKit menu or the GTK menu yet. The owner chose these:

- A fourth learn state, `unavailable`, in place of `off` for both.
- `Page::with_learn_texts` sets the texts, in place of the page's `menu`
  message carrying them.
- The trait of the things that name a target is renamed `IntoTarget`, in place
  of renaming the declaration's `learnable` or giving the error a variant
  alone.
- The host's menu and the system's share one type, `ContextMenu`, and
  `hapto-host` uses the bridge's `MenuItem`, in place of joining two shapes in
  the webview.

On 2026-12-10 a review before the merge found that the trait's name read as a
conversion that takes its value, where `to_target` borrows it, and that
`hapto-host` depended on the bridge for the menu's item, so a change to the
protocol would have changed a public type of the host's. It found that a
plugin whose page arms learn has no reason of its own to keep its parts, and
that one that drops them loses learn, undo and its saved values with no word.
The owner chose these:

- The trait is `ToTarget`, as std's `ToString` and `ToOwned` name a call that
  borrows, in place of `IntoTarget`.
- `hapto-host` has a `MenuItem` of its own, which the webview turns into the
  protocol's and back, in place of the bridge's item under the host's name,
  shown or hidden.
- Parts dropped with undo, learn or a saved value in them are a fault of the
  instance, reported once, in place of waiting for the engine to keep the
  parts alive. Three of the four examples drop parts that hold none of the
  three, so dropping those stays no fault.

An audit of those changes the same day found that an instance bound to no
thread, as the C interface builds for every `Send` plugin, never read the
dropped parts, and that the to-confirm list still held the trait's name.
Both were fixed. It also
found that a participant registered through `Parts::session` stops with the
parts and isn't counted, which D134's Open list now holds.

### D130. The per-note controllers a plugin reads

[The decision](decisions.md#d130-the-per-note-controllers-a-plugin-reads)

Planned on 2026-12-08, once Hapto's own VST3 bindings had brought in SDK 3.8.1
(#111). Its note expression types include MIDI 2.0's per-note controllers, and
until then a host could send a note only VST3's six note expressions. Before
the build, the owner chose:

- Only the per-note controllers that a plugin declares are listed, in place of
  all 512 of VST3's types, or every controller that MIDI 2.0 defines and the
  six don't stand for with all 256 assignable ones.
- The declaration is a field of `PluginInfo`, beside `midi_input`, in place of
  a const of `Plugin` with a default, so what a plugin takes is declared in one
  place, though a `PluginInfo` written out field by field must add it.
- The six keep the registered controllers that they stand for, so none is
  listed twice.

Built the same day. The names of the registered controllers come from the UMP
specification's table and, for playing position (12), from the orchestral
articulation profile, which VST3 3.8.1 names too. They went into `hapto-midi`
as `controller::per_note_name`, and a note's controller now shows that name in
its line, since MIDI 1.0's controller 12 is effect control 1. A reserved
number, an empty title, a controller declared twice and a declaration without
MIDI input fail the build, as a layout that no exporter takes does. The MIDI
probe declares the modulation and turns it into vibrato, so a check by hand
can hear it.

An audit by three reviewers, the same day, found that the piano profile
defines registered per-note controllers 13 to 15, the key, hammer and damper
positions, which the build refused as reserved. It found that the rests sat
in `hapto-host`, apart from the names, and that their rule left sound
controllers 71 to 78 at 0, where General MIDI 2 reads the centre as the sound
unchanged and Hapto's brightness already rests. Both were fixed:
`per_note_default` in `hapto-midi` holds each rest beside its name, and
`NoteController::with_default`, after Hapto's other options, replaced a flag
for the centre that couldn't say that a controller rests at full. The audit
also found that nothing compiled a refusal through an exporter's macro, so
doc tests now do, and that the out path's comments still said that VST3 has
no type for an assignable controller. A declared controller that the plugin
sends is still lost on the way out, which the record leaves open, as it does
VST 3.8's note expression with a 64-bit value.

The build found that `Poly` keeps no assignable per-note controller, nor
playing position or the piano profile's positions, so a voice can't read them,
which the record leaves open.

On 2026-12-09 the owner chose that beside the six, only the per-note
controllers that a plugin declares go back out as note expressions, in place
of every assignable controller and every registered one that MIDI 2.0
defines. Every type that a host receives is then one that the component
lists, with a title and a default value, and a plugin that passes a
controller on already declares it to receive it. Built the same day, the out
path finds each controller among the types that the component lists, so the
six and the declared ones go out the same way.

On 2026-12-12, D154 moved this, so playing position and the piano's positions
list only where the profile that claims them is on, once the plugin offers
it, while the audio thread still takes and sends them on every channel.

### D131. A note's attribute through VST3

[The decision](decisions.md#d131-a-notes-attribute-through-vst3)

Planned on 2026-12-08, after SDK 3.8.1 brought note expression types for a
note's attributes. The plan was to probe Cubase first, because Steinberg
documents neither the event that carries an attribute nor how its 16 bits are
encoded. On 2026-12-09 the owner pointed instead to a VST3 plugin that isn't
public, which reads what Cubase 16 sends. It reads a note-on's attribute from
an integer note expression of type 203000 plus the attribute type, with the
data in the value's low 16 bits, and finds a block's attributes first, because
one may come after its note-on. Steinberg's Host Checker sample, in SDK 3.8.1,
branches on the same types inside its case for that event. Before the build,
the owner chose:

- A tuned note-on with the host's attribute takes the attribute, and its tuning
  comes as the note's per-note pitch, in place of the tuning keeping the slot or
  being dropped.
- `NoteOnOrchestralArticulation::IInfo` becomes a change of its own, because
  Cubase sends attributes without it, and a sampler's articulations follow what
  it has loaded, which a fixed list may not fit.
- A note-off's attribute goes both ways too, under 204000 plus the attribute
  type, though the private plugin carries a note-on's alone.

Built the same day. A probe build that writes every raw VST3 event to a file
was made for Cubase and not run, so the hand checks in Cubase stay open.

An audit by three reviewers, the same day, found that a note-off's pitch
attribute goes out, though the docs said that no pitch does, and that attribute
type 0 doesn't clear an earlier attribute, as in the private plugin. The docs
now say both. It found that a host's pitch attribute left a note's tuning
expressions moving it from its key, so they now move it from that pitch, and
that a note-on at velocity 0 dropped its attributes, so it now takes the host's
note-off attribute. A note-off's attribute now goes out before it, while its
note still sounds, and the record says that the encoding comes from the private
plugin, not from a check in Cubase. The audit also found that a plugin that
reads only a note-on's pitch, or sends the note-on on alone, loses a tuning
that the host's attribute moved to the note's own pitch, which the record now
states.

On 2026-12-12, D154 moved this, so a note-on's attribute that comes as a
note expression's value from 0 to 1 reaches the note as the data of the
nearest of 65,535 steps, beside the integer note expression.

### D132. The articulations a plugin plays

[The decision](decisions.md#d132-the-articulations-a-plugin-plays)

Split on 2026-12-09 from the change that carries a note's attributes (D131),
because a fixed list may not fit a sampler. Starting it the same day, the
owner said that a plugin's articulations can change with every patch that it
loads, as in a sampler whose patches each play their own, so a plugin must be
able to declare them and change them at run time. The owner then chose, all as
recommended:

- A method that Hapto reads at each tick, `Plugin::articulations`, as it reads
  the latency, in place of a handle that the plugin sets as a patch loads.
- Both `kNoteExpressionChanged` and `kKeyswitchChanged` on a change, because
  nobody has checked which of them Cubase 16 listens to before it reads `IInfo`
  again.
- An address of group and channel, in place of the channel alone, so an
  exporter that asks another group needs no new signature.
- A parameter in the MIDI probe that picks one of two sets, so a check by hand
  in Cubase can watch a change reach the host.

The research found that the profile's details reply (M2-123, section 10)
carries the same table as VST3's `IInfo`, the number of variations of each
subclass in each classification, so one type serves both. It was built the
same day.

An audit by three reviewers, the same day, found that the engine read the
articulations for every shell, so the C interface called its host's restart
with no flags, and that a panic in `articulations` could lose a latency
restart. The engine now reads them only for a shell whose host reads them,
`HostLink::READS_ARTICULATIONS`, and reads the plugin's answers before it
takes or keeps anything at a tick. It keeps a change only while a host is
linked, and `getVariationsInfo` returns `kResultFalse` or `kNotInitialized`
where it had returned an empty table. The audit also found that the examples
named the wrong subclasses, so the probe's sets and the docs now follow
M2-123's tables, with core subclass 0x0 in every set, and that a table built
from data had no path without a panic, which `checked_with` now is.

On 2026-12-12, D154 moved this, so `IInfo` returns a plugin's articulations
only where its Orchestral Articulation Profile is on, once it offers one,
and a change of articulations that no list shows restarts nothing. The MIDI
probe offers the profile on channel 1, so a VST3 host reads its
articulations there alone.

### D133. A plugin's groups as VST3 event buses

[The decision](decisions.md#d133-a-plugins-groups-as-vst3-event-buses)

Planned on 2026-12-08, with a design to come first. Started on 2026-12-09. The
research found that Cubase routes a VST3 plugin's later event buses, as HALion
7's four MIDI inputs and Vienna Ensemble Pro's 48 show, and that Reaper maps
its MIDI buses to them, while Bitwig and Live route only the first. VST3
carries MIDI 1.0 controllers only through parameters, so each group adds 2,080
hidden proxies. The owner chose, all as recommended:

- One event bus for each group, in place of keeping one bus.
- One count in `PluginInfo`, the same in and out, in place of separate counts
  or named ports.
- Proxies on every declared group, in place of the first group alone.
- Buses named Group 1 onward, in place of MIDI In 1 onward.

The pool of MIDI 2.0 assignable controllers stayed on the first group then,
because binding learn's mappings on later groups was a change of its own. The
event buses were built the same day.

Three reviewers audited it the same day. They found that the automation walk's
bound of 4,096 queues no longer covered the proxies of two or more groups, so a
host that moved every proxy could keep the plugin's own automation from
landing. They found that one SysEx join dropped two groups' interleaved SysEx,
and that the C interface and Audio Units passed every group whatever the count.
The owner chose, as recommended, to drop a packet on a group past the plugin's
in every format, in place of saying that only VST3 does. The walk now passes
over the hidden proxies beyond its bound, each group joins its own SysEx, and
the component keeps which event buses the host has active, as JUCE's wrapper
does.

The pool on every group was built on 2026-12-09. Its slots carry a
group, and the pool binds the controllers of learn's mappings on each of the
plugin's groups. A mapping on one channel of any group had bound on the first
group alone. The owner chose, as recommended, to bind it on each of the
plugin's groups at load, in place of binding each group where the host first
reports its controller, as a mapping on any channel does.

Three reviewers audited it the same day. They found that a full pool bound a
slot let go before the host had read the list, which #114 had built and the
rule in D22 forbids, so a stale movement of the old controller could reach the
new one. A mapping on any group made a full pool easier to reach. A controller
now waits for such a slot, is bound at the tick after the host's read and isn't
counted as a fault. They also found that each report built the pool's sources
before it checked whether the pool already carried the controller.

### D135. MIDI in the dev host

[The decision](decisions.md#d135-midi-in-the-dev-host)

On 2026-12-10 the owner saw the dev host's MIDI tab say that the dev host hands
the plugin no MIDI yet, and asked for a pull request that adds it. The owner
chose these, each as recommended:

- Each device has a switch, which starts from the plugin's own filters, and the
  session keeps the author's switches. The alternatives were one switch for
  every device, or the plugin's filters alone.
- A switch from MIDI 1.0 to MIDI 2.0 for the C interface alone, which started
  off.

While the change was built, the allocation gate found that the VST3 test
host's event lists held 64 events, so a block of 80 messages from 16 inputs
grew one. Its queues held 64 points each, which a fast controller sweep
exceeds. The test host now holds as many events as the engine takes in a
block, and its queues share one pool of points.

On the same day four reviewers audited the pull request, and the owner took
two decisions on what they found:

- The switch from MIDI 1.0 to MIDI 2.0 was dropped. The device layer upgrades
  each input already, and the engine upgrades MIDI 1.0 as it arrives, so the
  switch changed nothing that a plugin reads.
- The dev host's own VST3 translation was replaced by the exporter's
  conversions, which the VST3 test host now uses. The dev host's copy had
  dropped every RPN and NRPN from a device, the tuning of the plugin's notes
  and the system messages that the plugin sent, and its SysEx room was half
  the engine's.

The audit also moved the log's hand-off from a standard library channel to a
wait-free ring, as the testing rules ask of the audio thread, and stamped each
message with its block's start on the devices' clock.

The exporter's per-note controllers (D130), note attributes (D131) and event
bus for each group (D133) landed the same day, and the pull request was
rebased onto them. The test host's translation now takes the per-note
controllers that the plugin declares. It sends a note's attribute in the
exporter's order, and counts one for a note with no host id. It reads back
every event bus that the plugin sends on. It still sends on the first bus
alone, which carries group 1, where a MIDI 1.0 device's input lands.

On 2026-12-12 the test host began to send a MIDI 2.0 registered controller
that the plugin declares to its parameter, as a host that reads
`IMidiMapping2` is expected to, so the dev host does too in VST3 (D150).

### D138. The controller that drives a parameter

[The decision](decisions.md#d138-the-controller-that-drives-a-parameter)

Queued on 2026-12-10, because a plugin whose page named the controller beside
each control listed learn's mappings at every tick to do so. Before the build,
it was settled that Rust makes the name, as it makes a parameter's `text`, in
place of the source's numbers for the page to put into words.

### D139. Values that skip equal writes

[The decision](decisions.md#d139-values-that-skip-equal-writes)

A plugin that refreshed its page's values at each tick read each one back,
compared it and set it, and made each value by hand. Built on 2026-12-10.

### D140. Values that the processor writes

[The decision](decisions.md#d140-values-that-the-processor-writes)

A plugin whose page showed the keys and the pedals that its processor plays
packed them into atomics at the end of each block, and unpacked and compared
them at each tick. The first design sent the page the newest value alone, so a
meter had to keep its own maximum. Before the build, on 2026-12-10, a level
meter became what the design was for first.

On 2026-12-14 `KeySet` came. A synth that lit a keyboard on its page wrote the
type itself, with serde and ts-rs among its dependencies. The implementer's
choices, to confirm: it lives in `hapto-host`, where the page's types are made,
because `hapto-midi` has neither serde nor ts-rs. So the note tracker has no
call that returns one, and a processor collects it from the notes that the
tracker holds. `insert` and `remove` answer whether the set changed.

On 2026-12-18 `write_with` came, approved by one of the owners that day. An
instrument built on Hapto wrote a view of every key, 42,520 bytes, about 30
times a second, and its processor reserved about 43 KB of the audio thread's
stack for it, because `write` takes its value by value. The implementer chose
the name, a closure that gets `&mut T`, and a closure that changes the writer's
own copy, which is then copied into the buffer once. `write` goes through the
same copy in place of `Input::write`. An assignment into the buffer still went
through a temporary on the stack in a debug build, so the copy is a slice copy.
`merge` has no form in place yet. An audit the same day moved the writer's two
copies of the value into a box, because the instrument had boxed its writer to
keep its processor small. All of these are to confirm.

Later that day the value moved to the heap (D164). `LiveValue::from_ref` and
`with` came. The writer's box went, because the writer now holds pointers to
its two copies. The tick reads the value where it is kept, and no longer stores
it through `Value::set_if_changed`. `new`, `get`, `write`, `merge` and
`write_max` stopped compiling for a value of more than 16 KiB. `write_max` for
several channels was rewritten in place, because a test of the calls by value
at 16 KiB found that it copied its array 17 times in a debug build.

### D141. Values that the plugin hands its processor

[The decision](decisions.md#d141-values-that-the-plugin-hands-its-processor)

A plugin that loaded its sounds on a worker thread wrote two rings of its own,
one to its processor and one back, and freed at its idle what came back. Built
on 2026-12-10.

### D136. MIDI from a plugin to its own processor

[The decision](decisions.md#d136-midi-from-a-plugin-to-its-own-processor)

A plugin with a keyboard on its page had to write a ring and a message type of
its own for the keys. On 2026-12-10, before the build, it was decided that
learn doesn't read what the plugin sends, so that playing the page's keys while
learn is armed teaches a parameter nothing.

While it was built, the sender's queue became the one that the Audio Units
exporter already had, in place of a new ring. D133 merged meanwhile, so the
sender drops a message on a group past the plugin's, as the engine does with a
host's.

On 2026-12-10 an audit before the pull request found that a message was dropped
once it had waited half a second, unless it ended a sound. So a program change
or a fader moved while a host ran no block was dropped with no count, and the
page and the processor disagreed from then on. Now only note-ons are, and the
block is timed in place of each message. The audit found that a drain could stop
inside a SysEx that was pushed while it ran, and that nothing let a plugin with
its own controller mapping tell its page's controllers from the host's, so the
packets took an origin of their own. It also found that a test's drain in a host
could stop the queue for good, and that the docs didn't say that a note could
start and end at frame 0.

### D142. A learned controller and the plugin's MIDI

[The decision](decisions.md#d142-a-learned-controller-and-the-plugins-midi)

A plugin that kept a learned controller from playing it too copied learn's
mappings to its processor at every tick. Its check read control changes alone
and ignored the mapping's channel. On 2026-12-10, before the build, it was
decided that a plugin may opt out of the rule that learn never filters the MIDI
that a plugin reads (L5), and that this is off by default.

While it was built, two orders changed, because a block that ran in between let
the controller through. The poll had disarmed before it published the new
mapping, and a block had read the mappings before the arm.

A review on 2026-12-11 changed which messages always stay. The build kept the
release of the sustain, sostenuto and soft pedals. A portamento, legato or hold
2 footswitch could stick on in the same way, so the rule now covers controllers
64 to 69. And a panic button that the user had taught no longer ended a hanging
note, so the channel mode messages stay as well.

### D143. A remap

[The decision](decisions.md#d143-a-remap)

An instrument whose user chooses the controller of each pedal had to write a
learn system of its own for them, with commands, a saved value, a menu, and
atomics between its main thread and its processor. Before the build, it was
settled that a remap is one of learn's own targets and not a second system,
that the newer mapping wins, and that a page types the remaps' names.

A review on 2026-12-11 asked that the rule for a pedal's release cover every
remap's own controller, whatever its number. That was built and taken out the
same day. An audit found that a remap of an expression pedal then read the 0
that its pedal passed through as it taught something else, and nothing after
it, which left the instrument silent. The rule stays with the footswitches'
controllers, and a remap outside them is an Open item.

On 2026-12-13, D155 let a plugin share controllers with learn. On the channels
that a plugin shares, a controller that the user taught to a remap also reaches
the processor as itself, and two swapped pedals each play both remaps. One
owner chose that, and the other has not confirmed it.

### D137. Notes tracked apart from voices

[The decision](decisions.md#d137-notes-tracked-apart-from-voices)

An instrument whose undamped strings ring with no note couldn't use `Poly`, and
wrote the rules for keys and pedals again. On 2026-12-10 it was decided to
build a tracker, so that a plugin that plays its notes another way doesn't
write those rules itself. These were decided with it:

- It serves plugin developers in general, with a mono synth, an arpeggiator and
  an engine with voices of its own beside a piano.
- It follows notes, in place of a piano's keys, which the first sketch
  followed.
- `Poly`'s API and behaviour stay as they were.

The first sketch had a `legato` flag on a start and an event for each
key's damper. The first build gave every event the newest note still held, and
a plugin read the dampers of one channel at a time.

Reviewers audited it the same day. Thirty million random messages to `Poly` and
to main's gave no difference. One reviewer wrote five programs against the
tracker, and found that an engine that kept its voices by id left two sounding,
because it overlooked that a start named the note whose place it took. They
found that the note held in each event served only last-note priority, that the
piano's example read the dampers of channel 1 alone, and that a released note
could keep a key's damper off its string after a zone change. They also found
that no event told a plugin that a key came up under a pedal, and that many of
`Poly`'s rules could break with no test failing. These changed:

- A note that loses its place is a `Cut`, before the new note's start.
- The events give no note held, so a mono synth asks for it after each message.
- `dampers` covers every channel and skips released notes.
- `KeyUp` came.

On 2026-12-13 `Poly::tracker` came. A synth built on `Poly` lit its page's
keys from `Poly::notes`, as that method's doc then suggested, and each key
stayed lit through its note's release. `Poly` kept its tracker private, so the
synth's voices each kept a flag of their own for it.

### D144. The audio thread's writes and the host

[The decision](decisions.md#d144-the-audio-threads-writes-and-the-host)

On 2026-12-10 the owners decided that H4's relay is off by default and that a
plugin can turn it on. The build also settled whether a processor's own writes
take the same relay, because the host of an instrument that wrote its settings'
parameters on the audio thread never heard them.

### D145. A parameter's own text

[The decision](decisions.md#d145-a-parameters-own-text)

The first sketch had a format and a parse as plain functions on a float's
declaration, which `format_real` and `parse_real` call, so a declaration stays
a `const`, and the derive's options for them. It left the unit, the common
functions, bool and choice, a parse that fails, and parameters made at run
time open. Each was settled while it was built, on 2026-12-11, as the record
says.

The first sketch also had a choice of 129 key labels as a stepped float with a
key's name as its format. A review of the build kept it a choice, because a
stepped float is continuous to every host, so hosts would lose its menu of
keys. The same review asked for the refusal of a unit written twice, the unit
removed only after a character that isn't a letter, and Audio Units' value from
string made legal.

A second review found that the refusal of a unit written twice read the unit as
typed text does, so it missed "Hz" after the "k" of "1.00 kHz", and a range from
1 kHz up passed with `unit = "Hz"`. The refusal now sees the unit with one
letter right before it as well. A unit inside a longer word, as "2 bars" ends
in "s", is still accepted.

### D146. The MIDI-CI crate

[The decision](decisions.md#d146-the-midi-ci-crate)

Planned on 2026-12-11, with full support for the piano, drum and orchestral
profiles in view. The aim is an implementation complete enough to serve as a
reference, because DAW makers building MIDI-CI support have few plugins to
test against. A survey of JUCE 8.0.12's `juce_midi_ci` was part of the plan.
One owner chose these, and the other has not confirmed them:

- `serde_json` and `miniz_oxide` behind a `pe` feature, in place of a JSON
  parser and zlib written in the crate.
- Each profile's wire formats in `hapto-ci`, with the receiver's logic left in
  the plugin, in place of a crate for profiles now.

The rest of the shape came with the plan of the same day. Reading the
specifications found errors in them. Among them, M2-125 gives three lengths
for its details reply, and M2-117 declares `requireId`, which M2-103 doesn't
define.

The message layer was built the same day. An audit by three reviewers, the
same day, found that the version byte's reserved bits are bits 6 to 4, because
MIDI-CI numbers a byte's bits from 1, so a version of `0x12` had read as valid.
It found that writing refused a reserved version, which a conformance test
needs to send, while nothing checked the address and the destination that
each message allows. Writing now refuses only what the wire can't carry, and
`Message::check_rules` reports the rest. The audit also found that a reply
naming function block `0x7F` read back as naming none, that a new message type
could be written as a header alone without the compiler noticing, that
`Extend<u8>` suits no buffer of fixed size, and that nine deliberately broken
versions of the code still passed the tests. A function block of `0x7F` is now
refused, the writer matches every message exhaustively, `write_to` writes into
a slice, and tests pin each of the nine.

The responder, the initiator and the conformance suite were built the same
day, for management and Profile Configuration. Building them settled what the
plan had left open:

- A Set Profile On for a profile that is already on gets its Profile Enabled
  Report again, because the report is the reply that the initiator waits for.
  M2-102 doesn't say.
- A single-channel profile's reports carry a channel count of 1, which M2-102
  leaves open.
- A report that no initiator requested, such as one for a profile that the
  device turned on itself, goes out only after the responder has replied to a
  Profile Inquiry. M2-102 asks that of the Added and Removed Reports, and
  applying it to the Enabled and Disabled Reports too kept a plugin that no
  initiator had sent a message to from sending SysEx into a DAW's tracks. The
  audit below reversed this for the Enabled and Disabled Reports.
- The responder sends no NAK to a message for every device, because every
  device would send one.
- A reply larger than the initiator's largest SysEx goes out as a NAK, where
  the plan had cut it, because only Property Exchange can split a reply.
- D24 had an instance tell an echo of its own messages from a collision by its
  product instance id. A responder sends no Discovery, so a Discovery from its
  own MUID is always a collision, and any other message from it is an echo.
- Time comes in with Property Exchange, the first part of MIDI-CI with a
  request that can time out, so the responder takes no clock yet.
- The responder, the initiator and the suite need lists, so an `alloc`
  feature, on by default, gates them, and the message layer still builds
  without an allocator.

Ten deliberately broken versions of the responder, twelve of the initiator
and the suite, and one of `ProfileId::same_profile` each failed a test. One
that reported a profile turned on before another turned off had passed at
first, and a test of a swap that the device makes itself now catches it.

An audit by three reviewers on 2026-12-12, one against MIDI-CI's text, one
for Rust correctness and one for docs, style and tests, found:

- M2-102 section 2.6 says that a device "shall send" a Profile Enabled
  Report when a local action enables a profile, and its Table 6 makes the
  Enabled and Disabled Reports mandatory. They now always go out, and only
  the Added and Removed Reports wait for a Profile Inquiry.
- M2-101 section 5.2.1 sends the replies to a message at the function block
  on that message's group, so a function block's report that replies to Set
  Profile On or Off goes there, and only one that no request caused goes on
  the first group.
- M2-101's Appendix F asks for 512 bytes from a device that supports Profile
  Configuration, where section 5.5.3 asks it only of an initiator. The
  responder now requires 512 when it announces Profile Configuration, which
  `Config::profiles` can turn off, as section 7.13 asks of a device without
  profiles. A configuration that the wire can't carry, such as a family past
  14 bits, made every Discovery get a NAK, and `ConfigError` now refuses it.
- The conformance suite sent every message on its own group, so a profile on
  another group never received its Set Profile On. It blamed its own echo and
  other devices on the port on the device, and it left a profile that
  another one replaced off, and a profile on several channels on one. It now
  sends each message on its group, reads only the device's messages, and
  restores what changed.
- The initiator missed a collision between two units of one model, because
  they share an identity. A second reply on one group to one Discovery is now
  a collision too.
- The responder acted on a Set Profile On for every device, sent a NAK for
  every device when a report couldn't be written, kept the first initiator
  rather than the latest when it forgot one, and trusted a largest SysEx
  under 128. Option B's Invalidate MUID now goes out from the new MUID, so
  that an initiator that drops its own echoes reads it. A host can send an
  Invalidate MUID for the responder's own MUID when it shuts down, and the
  generator of later MUIDs takes the product instance id as Appendix A
  suggests.
- A details inquiry for target `0x00` at a group or the function block
  counted no channels even with the profile on. It now counts 16 for each
  group, a choice that M2-102 leaves open, because it aims the target at
  profiles on several channels.
- Docs claimed more than the code did, such as a NAK to no message for every
  device and a collision always found, and many personified the code.

After the fixes, 56 of 57 deliberately broken versions of the code fail a
test. The 57th showed that the suite's filter of its own echo did nothing that
its other filters didn't, so the filter is gone.

The same day, the responder and the suite ran against JUCE 8.0.12's
`juce_midi_ci`, through a console program around its `ci::Device` that passes
SysEx on stdin and stdout. JUCE's device found the responder, read its
profiles, turned them on and off, read their details and the product instance
id, and heard a change that the device made itself, each as the responder's
own tests expect. Hapto's initiator found JUCE's device, and the suite passed
it on every check but one. Its Reply to Profile Inquiry lists each enabled
profile in the disabled list too, because `ChannelProfileStates::getInactive`
returns every supported profile, and JUCE's development branch still does. The
suite had reported that as a wrong channel count, so it now checks the two
lists against MIDI-CI section 7.3 and keeps a profile that a reply lists twice
once, as enabled.

A review the same day found that a Profile Disabled Report carried the
offer's channel count from after the change, so a device that lists no
channels for a profile that is off reported 0 channels turned off. The report
now carries the count from before the change, as MIDI-CI section 7.11 asks.
The choices that building the responder settled are listed under D146's To
confirm.

The profile modules were built on 2026-12-12, one for each of the nine
published profiles, from the specifications' own tables. Building them found
these errors in the specifications:

- The Default Drum Note Map's details reply has three lengths: 20 in its
  length field, 11 in the row below it, and 10 in the table of its bytes. A
  reply is written with the 10 bytes that the table defines, and read from 10
  bytes or more.
- The Orchestral Articulation, Default Drum Note Map, MPE and Drawbar Organ
  profiles put their own details at target 0x01. MIDI-CI section 7.6.1 keeps
  0x00 to 0x3F for registered data, of which "All Profiles shall have the
  same format", and the common rules' section 3.3 asks a profile to define a
  profile-specific target for its optional features. The modules follow the
  profiles.
- The Piano Profile's Figure 12 labels the first byte of a velocity curve's
  point with bits 7 to 0 and the second with bits 13 to 8, but draws seven
  bits in each, as MIDI-CI lays out its other values. The module reads and
  writes seven, seven and two bits, lowest first.

The sketch of the API that the work started from named a `Level` type and a
`ProfileId::from_bytes` that the crate doesn't have. The levels are `u8`
constants in `level`, as `ProfileId::standard` takes them. The orchestral
details hold each classification's row of variations as the wire has it,
which `hapto_midi::Articulations::subclasses` already returns. `hapto-ci` is a
layer below `hapto-midi`, so it can't use `Articulations`, and moving the type
into `hapto-ci` would make `hapto-midi` depend on `hapto-ci` for one type. The
responder and the conformance suite now write and read details target 0x00
through `Channels`, and the responder sends a NAK for a count past 14 bits,
which it had written wrapped. Each choice that building the modules made is
on D146's To confirm list, chosen in the implementation and not yet
confirmed by an owner.

An audit by four reviewers the same day, two against the specifications,
one for Rust correctness and one for docs, style and tests, found no wrong
byte, bit, ID or table value, and measured Figure 12 to confirm the seven,
seven and two bits. The spec reviewers found more errors in the
specifications:

- The Piano Profile's paragraph on the number of adjustment points says "See
  Table 17" where it means Table 20, and its paragraph on the points says "as
  show in Figure 10" where it means Figure 12. Its page 42 calls Table 19
  "The content of the Inquiry Target field", though the table is the Profile
  Specific Data.
- The Piano and Orchestral Articulation profiles reserve level 0x7F, which
  the common rules' Table 13 uses in Set Profile On for the highest level
  that a device supports. The modules' docs read such a request as one for
  level 0x01.
- The Drawbar Organ's Table 11 lists "Profile Specific Data / Discover
  Optional Features", which means the details inquiry, because the profile
  defines no Profile Specific Data.
- The Default Control Change Mapping's Appendix A prints its hex numbers
  without "0x" from controller 71, and lists the sound controllers, the
  general purpose controllers 5 to 8 and the portamento control as "LSB",
  though each is a controller of seven bits.

The audit found, and these changes followed:

- A Get whose number of points the profile reserves was refused, though a
  Get carries no points and a reply may have any number. It now reads and
  writes back, as `piano::Prefer`, chosen in the audit. Only the piano's
  command and the number of points of a set or a declaration, which
  determine the layout of what follows, refuse a reserved value.
- The Default Control Change Mapping's section 2.3 says that a device "shall
  assign" its controllers as Appendix A shows, and section 2.4 that Reset All
  Controllers "should set" the values that the appendix gives. Nothing in
  Hapto held those values, and `hapto-midi`'s reset follows RP-015, which
  resets fewer controllers. `cc_map::RESET`, chosen in the audit, holds the
  value of each of the 128 controllers, checked against the rendered pages,
  and the engine's use of it comes later.
- Names misled. `mpe::Support::DEFAULT` was 0x01 though the derived `Default`
  is `NONE`, and is now `DEFAULT_MESSAGE`. `drawbar_organ::EXTENDED` sat
  beside the targets, and is now `LEVEL_EXTENDED`. `Count::x` is now
  `received`, and the curve's `lowest` and `highest` are now `lowest_note`
  and `highest_note`. `Count` is non-exhaustive, `mpe::Response` has
  `from_byte` and `to_byte`, and `Points::iter` borrows only the data, so a
  function can return it from a borrowed curve.
- The docs credited the range of registered targets to the common rules,
  which define only target 0x00, and so did this history's account of a
  review of D147. MIDI-CI section 7.6.1 gives the range. The docs also said
  that reading ignores the bytes after a format, though one there with its
  top bit set still fails, and that a reply longer than `LEN` was invalid,
  though the orchestral reply may grow. The reviewers also listed many
  sentences that broke the style rules, and examples that built a message and
  never used it.
- 20 of 68 deliberately broken versions of the code passed the tests. Tests
  now catch 18 of them. A bitmap's check for bits past its bytes, which no
  type could reach, is gone, and a hash that ignores the velocities still
  passes, because no test can require two unequal sets of points to hash
  apart.
- A test of `hapto-host`'s engine named the drum map with the Rotary
  Speaker's ID, and the MIDI probe built the orchestral ID by hand. Both use
  the modules' IDs now.

Later on 2026-12-12 one owner confirmed each choice on the To confirm list,
those that the profile modules added and those chosen in their audit included,
and the other has not confirmed them.

On 2026-12-17 the responder began to send a Discovery after an Invalidate
MUID for its own MUID (D24). So a Discovery from its own MUID is no longer
always a collision, because the echo of its own Discovery is dropped, which
changes an item on the To confirm list. The conformance suite gained a check
of that Discovery, which warns when none comes, because MIDI-CI states the
rule with "should", and the initiator's docs say what it does with a
device's Discovery. The implementer chose both, and they are to confirm.
The audit of the same day (D24) added the Open that the initiator sends no
Reply to Discovery, which MIDI-CI's section 5.6 makes mandatory.

On 2026-12-18 the responder gained `Responder::announce`, which sends a
Discovery from its MUID, for a device that starts (D24), and began to send a
Discovery after it resolves a collision with an Invalidate MUID of its own.
The conformance suite gained no check of the Discovery at start, because the
suite runs after the device has started. The implementer chose the
collision's Discovery and the suite's lack of a check, and both are to
confirm. The audit of the same day (D24) mixed what the responder announces
into the seed of its later MUIDs, and made it act on an Invalidate MUID for
its MUID from that MUID.

On 2026-12-23 the initiator began to reply to a device's Discovery, which
closed the Open that the audit of 2026-12-17 had added. Unlike the responder,
the initiator keeps neither the largest SysEx that the Discovery announces nor
a history of the MUIDs that it sent a Discovery from. The implementer chose
both, and they are to confirm. JUCE 8.0.12's device, run without a MIDI port,
listed the initiator from its reply. When the two Discoveries crossed, it
invalidated the initiator's MUID, as it does a plugin's (D24), which is a new
Open. Another new Open is the collision that the initiator doesn't resolve,
because it ignores every Discovery from its own MUID as an echo.

Property Exchange was built on 2026-12-14 (D157). The `pe` feature needs an
allocator but not `std`, `miniz_oxide` 0.9 is under licences that `deny.toml`
allows, and the time reaches the responder and the initiator through
`set_time`, which replaces the To confirm item that kept a clock out of the
responder until Property Exchange needed one. Each was chosen in the
implementation and is to confirm.

Process Inquiry's parts of the responder and the suite were built on
2026-12-13 with D156. The implementer chose these, and the owners have not
confirmed them:

- The responder hands a report of data to `Device::report`, and the device
  sends it, because a plugin's state lives on its audio thread, and MIDI-CI
  asks for the report's SysEx and its channel messages in one stream. A
  responder that wrote the report itself would need a second output for
  channel messages, which a device's firmware joins to its SysEx as it can.
  The responder answers a report of no data itself.
- `Config::report` names the kinds, and an empty set keeps the NAK 0x01 for
  both inquiries. `Config::channels` names the channels in use, the same on
  every group, where a method of `Device` would let them differ by group.
- NAK 0x00 refuses a reserved Message Data Control, because MIDI-CI names no
  status for it, and NAK 0x03, a channel not in use, refuses a report at a
  channel that the device doesn't use, as section 9.5 asks.
- The capabilities reply comes from the function block even to an inquiry at
  a channel, and system kinds asked for away from the function block are left
  out of the reply, because the responder replies to what it can read.
- The suite skips its two checks of Process Inquiry for a device that doesn't
  announce it, as it skips Profile Configuration's, and checks the framing of
  a report of no data only, because a `Port` carries SysEx alone.

The audit of 2026-12-14 (D156) changed three of these, each still to
confirm. The responder hands every report to `Device::report`, one of no
data too, because its own answer to a report of no data went out with the
tick's replies, ahead of a report of data asked for before it, and an
initiator that matches them by order read the wrong one. `Loopback` then
writes a report of no data itself, so the suite still runs against a device
in the same process. The suite's framing check had asked for every kind, so
it couldn't catch a reply that announces a kind not asked for, which its
rule says it checks. It now asks for every kind but one of each bitmap, and
fails a reserved feature in the capabilities reply and a reserved byte that
isn't 0. `ReportRequest` became non-exhaustive, with `new` for a test, and
its `full` flag became the Message Data Control itself, with `is_full` and
`is_empty`.

### D147. The profiles a plugin offers

[The decision](decisions.md#d147-the-profiles-a-plugin-offers)

Planned on 2026-12-11 with D146. `Processor::profile`, called before
`process`, was chosen in place of a message of Hapto's in `block.midi` or a
change that each plugin forwards itself, and the rest came with the plan of
the same day. One owner chose them, and the other has not confirmed them. The
research found that the Piano Profile's details reply (M2-126, target 0x40)
depends on the instrument that a plugin has loaded, and that the drum map's
(M2-125) changes with a program, so the engine reads details at each tick, as
it reads the offer.

Built for the C interface on 2026-12-12. One owner chose these, all as
recommended, and the other has not confirmed them:

- A plugin without the `midi-ci` key takes no part in MIDI-CI, which answers
  D25's open question.
- The engine takes the MIDI-CI that it replies to out of the block (D24), so
  a processor that sends back what it hears sends no initiator's message
  back out.
- `set_profile` returns nothing, and the profiles that the plugin lists next
  show what it did, as `hapto_ci::Device` does. D147 had it refuse a change
  and return the channels granted, which could disagree with the list.
- The standalone app's pairing of each input with its output became a change
  of its own, because it needs the MIDI device layer to name each packet's
  input.

Building it found that a new field of `PluginInfo` would break every plugin
and test that writes the struct out in full, so the identity became
`Plugin::MIDI_CI`, which `midi_ci!` writes from the same table as
`manifest_info!`. The threads share three of the engine's lock-free `Queue`s,
a type that loom already models, one for MIDI-CI's packets in, one for the
replies and one for the profiles' changes. The responder replies on one group
with no function block, because a plugin is no UMP endpoint. The MIDI probe
offers the Orchestral Articulation Profile, and passes every check of the
conformance suite through the C interface.

An audit of the change on 2026-12-12, by three reviewers for MIDI-CI's text,
Rust correctness, and docs and tests, found that the JUCE adapter, which
builds VST3 and a standalone app from the C interface too, replied in-band
in every format. One owner chose, all as recommended, and the other has not
confirmed:

- The C interface's caller allows in-band replies for each block with a new
  `HAPTO_MIDI_CI` flag, and the JUCE adapter sets it as Audio Units alone
  (D24).
- `hapto-ci`'s responder reports a profile that stays on with another number
  of channels with a Profile Enabled Report, because no other message tells
  a peer the number (D146).
- A pre-release's number goes in the revision's fourth byte (D25).
- The Reply to Discovery always announces Profile Configuration, because a
  plugin may list profiles later.

The audit also fixed a MIDI-CI message whose first packet holds fewer than
three bytes, which the processor had received, the reports that an
activation dropped, a block that returned `Status::Sleep` before its replies
went out, changes lost to a full queue, two offers at one place, a reply past
the queue's room, and a panic in a profile method that skipped the rest of
the tick.

A review on 2026-12-12 changed no code. It narrowed D24 to hosts that also
send the replies to the port that asked, and recorded there that no Audio
Units host has been checked to do so. It listed among D147's choices to
confirm that the processor is passed a profile's new state alone. It
corrected the targets of a details inquiry in the docs: MIDI-CI keeps `0x00` to
`0x3F` for registered data, alike for every profile, and leaves `0x40` to
`0x7F` to each profile. The review had credited the range to the common rules
for profiles, which define only target `0x00`, and the audit of D146's profile
modules on 2026-12-12 corrected the credit.

The same audit said in D147's record which details a profile sends as
notifications, such as the drum map's reply when a program change changes its
sounds, and that they come with the engine's rules for the profiles in a later
change.

On 2026-12-12, D154 built VST3's own signal to its host, the items that a
profile lists through VST3's interfaces and a restart when they move.

On 2026-12-14 the engine began to serve Property Exchange's three resources
for every plugin with an identity, with no method of the plugin's own (D157).
That ProgramList, the controller lists and a plugin's own resources come
later through methods of `Plugin` was chosen in the implementation, and is to
confirm.

`Processor::report` was built on 2026-12-13, and its shape is D156's.

On 2026-12-13, an audit of a plugin that offers the Piano Profile at level
0x01 found what waiting for the tick cost. A setting sent right after a Set
Profile On played before the reset that the processor took a tick later, so
the reset wiped it. Where the reset sets parameters, a parameter that a host
moved, or a project that it loaded, in that tick went back to its default.
One owner chose to queue the change in hapto. On 2026-12-16 a block began to
pass each Set Profile On or Off that it takes, for a profile that the plugin
offers, to `Processor::profile` at its frame. An audit before the change
merged found that the tick, which read each request again to undo a refusal,
missed one in five cases: a tick inside a block, a MUID that the tick renewed,
a tick while the host passed no MIDI-CI, a panic in the plugin and a full
queue. So the block now numbers each request that it passes and hands it to
the main thread, and the tick sends the offer at that place as it stands. The
choices made in the implementation are to confirm.

### D148. The dev host as a MIDI-CI initiator

[The decision](decisions.md#d148-the-dev-host-as-a-midi-ci-initiator)

Planned on 2026-12-11 with D146. In-band answering stays out of VST3 plugins,
with a switch in the dev host for experiments, in place of a switch that each
plugin may turn on. One owner chose that, and the other has not confirmed it.
The settings window's MIDI-CI tab, marked planned since 2026-11-18, becomes
the initiator.

Built for the C interface on 2026-12-12. One owner chose these, all as
recommended, and the other has not confirmed them:

- The tab sends its messages to the plugin that the dev host plays, through
  a queue into its blocks, in place of a second instance that the tab would
  drive itself and that would not share the plugin's state.
- The conformance suite runs against that plugin from a thread of its own,
  in place of a fresh instance that it could call directly, without waiting
  for blocks.
- In VST3 the tab shows what it can't do yet, and playing the DAW and the
  switch for in-band answering wait for the plugin's declarations through
  VST3's interfaces.
- The plugin's replies to a device went to every output that is switched on
  until the app pairs each input with its output. The audit below changed
  this.

Building it found that the dev host's C interface gave the plugin's MIDI out
the room of `HAPTO_MAX_EVENTS` alone, so the replies took the plugin's own
room. It now gives `HAPTO_MIDI_CI_EVENTS` more, a constant that the C header
gains, and so does the JUCE adapter. An exchange first ended after a fixed
wait, but its message stayed queued and reached the plugin later, so the
plugin replied twice to a second Discovery, and the tab's initiator took the
two replies for a MUID collision. An exchange now waits as long as blocks
take.

An audit of the change on 2026-12-12, by three reviewers for MIDI-CI's text,
Rust correctness, and docs, tests and the page, found that the dev host broke
D24's condition, which the other owner had just added, that a host sends a
reply to the port that asked. It set `HAPTO_MIDI_CI` on every block and sent
every reply, the tab's and the suite's included, to every device output. One
owner chose, as recommended, to send none of the plugin's MIDI-CI to the
devices until the app pairs each input with its output, so an outside
initiator gets no reply until then. The other owner has not confirmed it.

The audit also fixed these: after the suite, the tab kept the MUID that the
suite had invalidated; a second Discover before the first reply made the tab
invalidate the plugin's MUID; Turn on asked a multi-channel profile for one
channel; a busy MIDI log ended an exchange before its replies were read; a
full Profile Inquiry left the rows of a place that no longer replied; a stopped
or timed-out suite could hand its replies to a later exchange; the tab's
packets could land inside a device's SysEx; the C interface's list of packets
out could grow on the audio thread; and a processor could send past its own
room beside the replies' room.

Later on 2026-12-12 one owner confirmed each choice on the To confirm list,
those that one owner chose for the tab included, and the other has not confirmed
them.

On 2026-12-17 the plugin began to send a Discovery after an Invalidate MUID
for its MUID (D24), which reaches the tab after the suite's Invalidate MUID
and after another initiator's. The tab logs it and leaves it alone, and the
suite's new check of it passes the plugin through the tab. Leaving it alone
was chosen in the implementation and is to confirm.

On 2026-12-18 the plugin began to send a Discovery when it starts (D24),
which reaches the tab after the plugin's first block. The tab logs it and
leaves it alone, as it does the Discovery after an Invalidate MUID. Leaving
this one alone was chosen in the implementation and is to confirm.

On 2026-12-23 the tab began to reply to both, because its initiator replies to
every device's Discovery (D146). It still lists nothing from them.

### D150. The registered controllers a plugin ties to its parameters

[The decision](decisions.md#d150-the-registered-controllers-a-plugin-ties-to-its-parameters)

Planned on 2026-12-12. Until then a registered controller, such as one of the
Piano Profile's, reached a plugin only as an RPN through the grid, at 14
bits, because `IMidiMapping2` listed only the grid and learn's pool. A host
sends a MIDI 2.0 registered controller only to a parameter that the list
names, and a host was expected to take a list that holds every controller of
a profile as a sign that the plugin is on that profile. The plan was a
declaration beside `PluginInfo::note_controllers` that ties each controller to
a parameter, which Property Exchange's controller lists and the MIDI Message
Report could read later.

Built the same day. The choices on the record's list to confirm were made in
the implementation and in the audit below, and are for the owners to confirm.
Parameters turned out to be declared only as an instance is built, so the
engine checks the keys then, in every format, as it checks a refused
declaration. The VST3 test host's audio side had sent every MIDI 2.0 channel
controller as MIDI 1.0, so it now sends a declared registered controller to
its parameter, which lets a plugin's own test send one as a host that reads
the list is expected to.

An audit by three reviewers, the same day, checked the change against the
VST3 SDK and the MIDI 2.0 specifications, for Rust correctness with 44
deliberate bugs, and for docs, tests and style. In the audit:

- The doc example tied the coarse tuning to a parameter, but its value holds
  a number of semitones in its top bits, and spread over a range 63 of its
  128 values landed on another. The example ties the fine tuning instead,
  and the docs say that a controller whose value is a number or an entry of a
  list suits a parameter only when the parameter's range matches it. The
  record leaves open that a choice rounds where the SDK truncates.
- MPE's bipolar pressure and third dimension, and the null function, are now
  refused.
- MIDI 2.0's centre lands just past the middle, not at it, and the record no
  longer says that a host sends a change one way, because a host may also
  turn a MIDI 1.0 device's RPN into the registered controller.
- The test host's audio side had read the list from the plugin, and that read
  freed the pool's slots, so it now takes the declared controllers from the
  plugin's info. It finds one by a binary search, and a gate shows that it
  allocates nothing.
- The engine's line now names every untied key, with each controller's bank
  and index in hex.
- The standalone exporter now checks the info while compiling, as the other
  exporters' macros do, because an app's crate may use none of them.
- The doc tests of each mistake no longer claim that a stable compiler checks
  their error code, here and in the other refusal files.

On 2026-12-12, D154 moved this, so a declared controller that a profile
claims lists only where the profile is on, once the plugin offers it, and a
change of the profiles that moves one restarts the component with
`kMidiCCAssignmentChanged`.

Later on 2026-12-12 one owner confirmed each choice on the To confirm list, and
the other has not confirmed them.

On 2026-12-17 the engine gained a route of its own. MIDI-CI's controller
lists (D157) had named each declared controller, though only VST3, which
serves no list, moved its parameter, and the lists' audit left them out until
every format did. Now wherever a declared controller reaches the plugin's
MIDI, the engine moves its parameter in the block, as a sync that the host
re-reads and records no automation for, and the message still reached the
processor. A stepped parameter takes M2-115's bins, and a controller that a
profile claims moves its parameter only where the profile is on. One owner
chose each of these, and the lists name the controllers again.

The same day three reviewers audited the route: one for real hosts, plugin
authors and the cost, one against the MIDI specifications and VST3's model,
and one for Rust correctness and real time, with planted bugs. They found
that a sweep had the host re-read every value at every tick, about 257,000
reads a second in a VST3 host that lists the controller proxies, and that
the JUCE adapter told its host each moved value, which its VST3 wrapper wrote
back stale. They found that a synth written from the docs' example of the
fine tuning tuned twice, because `Poly` read the message too, that a Program
Change before a tied controller in one block let the preset overwrite it at
the next tick, and that learn's write won in a block whatever the order,
where this record said the later message won. Against the specifications
they found the step cap of 8,192 too high for a MIDI 1.0 sender that centres
its steps in 14 bits, and the upgrade scaling an RPN of index 0 to 31 by
Min-Center-Max, where M2-115 requires zero extension. The test fixtures tied
the Piano Profile's lid as three positions and its pedal noise as a switch,
VST3's lists read only an offer's first channel, and a large stepped range's
listed default could name the next step. The owner chose to throttle the
re-reads with an echo guard in the adapter, to take the message out of the
block, and to write a tied controller again after a Program Change's load.
The rest were fixed as the record now says, and the planted bugs that
survived each gained a test.

### D154. What a plugin's profiles bring to VST3

[The decision](decisions.md#d154-what-a-plugins-profiles-bring-to-vst3)

Planned on 2026-12-12. D24 had planned that the VST3 exporter projects the
plugin's declarations onto VST3's interfaces, and D147 had left a format's own
signal to its host unbuilt, so a plugin's offer reached its processor in every
format while VST3 listed nothing from it. One owner chose these the same day,
and the other has not confirmed them:

- A profile that the plugin offers and has on lists its VST3 items on its own
  bus and channel, built from the plugin's articulations, note controllers
  and registered controllers, and an item that no offered profile claims
  lists as before. The alternatives were to keep the interfaces apart and
  only check that an offer agrees with the declarations, or to keep them
  apart with no check.
- A profile with no counterpart in VST3 lists nothing, and the docs say that
  a VST3 host can't find it among the plugin's lists, in place of a note
  while the plugin builds.
- A profile's state is the plugin's own, because VST3 gives a host no call to
  turn a plugin's profile on or off. Only a profile that is on lists its
  items, and a change restarts the component with the flags of what it
  moved, as a change of articulations does, in place of listing every
  offered profile whatever its state.

Built the same day, and D24's projection onto VST3's interfaces with it.
Checking each profile against its specification and the VST3 SDK found two
items that the plan didn't name. The Rotary Speaker Profile defines
registered controllers in bank 0x60, though the plan had it among the
profiles with no counterpart, and the Orchestral Articulation Profile
defines the mute's type and amount as registered controllers in bank 0x20,
beside MPE's. Both became items, to confirm. The check also found that the
SDK defines a note-off attribute type for orchestral articulations and that
the Piano Profile defines a note-on attribute type for the key's velocity,
which nothing declares, so the record leaves them open. The other choices on
the record's list to confirm were made in the implementation and are for the
owners to confirm. The profile IDs are constants of the exporter's own,
because `hapto-ci`'s profile modules weren't merged yet.

An audit by three reviewers, the same day, checked the change against the
VST3 SDK and the profiles' specifications, for Rust correctness and threads
with 44 deliberate bugs, and for docs, tests and style. The spec reviewer
found every profile ID, bank, index, per-note controller and attribute type
right. In the audit:

- MPE has a counterpart in VST3, the physical UI mapping
  (`INoteExpressionPhysicalUIMapping`), which the SDK's documentation names
  for MPE. One owner chose to leave it for later, and the record keeps it
  open, with the offer's count of channels that it would need.
- The attribute types were continuous, and the component read them from
  integer note expressions alone, so a host that sent one as a note
  expression's value lost the articulation without a sign. One owner chose
  65,535 steps, and the value read as the data of the nearest step, to
  confirm.
- A change of articulations restarted the component even where a profile
  kept them off every channel, so the restart now comes from what the
  host's lists show.
- For a plugin with an identity, the lists read the engine's main-thread
  state, so off the main thread or before `initialize` they differed from
  what the plugin listed before, and the list of controllers returned
  `kResultTrue` without the registered controllers. The lists now come from
  the declarations alone while no offer that the host read claims an item,
  and the list of controllers is refused whole once one does.
- The lists compared with the offers that the processor was last sent, so a
  change that didn't fit its queue while the plugin was inactive waited for
  the activation. They now compare with the offers that the plugin listed.
- The four mapped profiles are single-channel ones, so the docs say to offer
  them at a channel, and an offer at a group or the function block is read
  leniently, to confirm.
- A host has no defined signal to read `IInfo` again, which the record now
  says, and the custom classifications' titles now carry the profile's
  numbers, 11 to 16, and are Hapto's own.
- The docs reviewer's mutants showed tests that couldn't fail, which now
  can, and tests that the record and its docs lacked, among them one of the
  MIDI probe's articulations through the VST3 test host's new readers.

Later on 2026-12-12 one owner confirmed each choice on the To confirm list that
it hadn't chosen, those chosen in the implementation and in the audit included,
and the other has not confirmed them.

### D155. Controllers that learn shares

[The decision](decisions.md#d155-controllers-that-learn-shares)

One owner chose on 2026-12-13 that while the Piano Profile is on, a piano's
mappings share the profile's controllers on channel 1 instead of taking them,
so a remapped pedal plays from both controllers, and a learned slider moves
while the message still reaches the profile. They chose that a plugin names the
controllers, that the list is empty by default, and that a plugin that names
none writes and pays nothing for it. The other owner has not confirmed it.

Built on 2026-12-13. The shape of the API, the copy of a shared controller that
plays a remap, and the rest of the decision's "To confirm" list were chosen in
the implementation, and are to confirm.

An audit of the change on 2026-12-13, by three reviewers for the docs and
tests, the design and the API, and Rust and real-time correctness, found two
bugs:

- In a block short of room, learn kept the earliest copies and dropped the
  last. So a pedal's press could get its copy while its release lost one, and
  the remap stayed down. Learn now keeps the last copies that fit.
- A message of a remap's own controller that the plugin shares was removed
  while learn captured it. So a pedal reversed on its own shared controller went
  missing from the profile while a slider learned. It now stays, as the remap
  plays it.

Both fixes were chosen in the implementation, and are to confirm. The audit
also found that the copy makes a shared controller that the user teaches to a
remap do both, which the record didn't say. The expression pedal taught to the
sustain pedal also moves the expression, a reversed pedal on 64 taught to the
soft pedal lifts the dampers while it's up, and two swapped pedals each play
both remaps. On 2026-12-13 one owner chose to keep the copy, with those cases
in view, because the profile's controllers always reach the processor and a
user's mapping adds a second way in. They also chose that a plugin should warn
when the user teaches one of its shared controllers, which stays open. The
other owner has not confirmed either. The audit also corrected the docs, added
a property test and an allocation gate for blocks short of room, and tested
what the docs say of `Driver::read_shared_controllers`, of a panic at creation
and of a project loaded while a list is shared.

On 2026-12-14 the tab began to browse the plugin's Property Exchange
resources (D157). The tab's Get, its subscription that gets the resource again
at each notify, and an exchange that lasts for its chunks were chosen in the
implementation, and are to confirm. A Set, a request's encoding and
pagination wait for a resource that needs them.

The audit of D157 found that the exchange waited 64 blocks from a reply's
first chunk, while the plugin sends one chunk a tick, so with 48 blocks a tick
the exchange ended after three of five chunks and the suite failed a plugin
that follows the rules. An exchange now waits for each next chunk for four
ticks in which blocks played. It also found that a second Discover forgot the
tab's subscriptions while the plugin kept them, so a new press started a
second one, and now a second Discover of the same MUID keeps them.

### D157. Property Exchange

[The decision](decisions.md#d157-property-exchange)

Built on 2026-12-14, from D146's plan of a `pe` feature. The protocol and the
three resources that come from what Hapto knows are built. ProgramList waits
for a plugin's programs, and the controller lists for the registered
controllers that a plugin declares, which a change not yet merged adds. Each
choice on the To confirm list was chosen in the implementation, and neither
owner has confirmed it.

Reading the specifications found three things that they leave unclear, which
the record keeps open or settles as it says: M2-103 describes a full update of
a list in sections 11.1 and 11.3 two ways, so the responder sends a notify;
the ChannelList schema that M2-105's own ResourceList example names refuses
its version 1.1 clusters; and M2-117 names `requireId` where M2-103 names
`requireResId`. The schemas on schema.midi.org were read on 2026-12-14, and
the suite's checks follow `M2-103-S_v1-1_ResourceList.json`,
`M2-105-S_v1-0_DeviceInfo.json` and `M2-105-S_v1-1_ChannelList.json`.
M2-108 holds ChannelMode, BasicChannelRx and BasicChannelTx, and ChannelList is
M2-105's.

Building it found that a reply's chunks can pass a block's room of 1,024
packets, which the engine had dropped as a reply that couldn't fit, so the
chunks that don't fit now wait on the main thread. A notify sent at a tick
went to every port, as the reports do, so the engine keeps the port that each
initiator's last message came in on. The conformance suite sent a Set larger
than the device's largest SysEx, which the dev host's queue dropped, so it now
cuts its requests too. The dev host's exchange ended two blocks after the tick
that read it, before the last chunks of a long reply, so it now lasts until
the last chunk. A JUCE 8.0.12 harness in the same process read the three
resources, a Get of a missing one and a notify from Hapto's responder, and
Hapto's initiator and suite read JUCE's resources and followed its notify.

An audit on 2026-12-14, by four reviewers for the specifications, the Rust,
the engine and the docs, found these, each fixed with a test that fails
without its fix:

- The responder matched an ACK, a NAK, a Reply to Subscription and a Notify to
  a Set or to its own notify by request id alone, so a reply to a notify
  ended an initiator's Set with the same id. Each now names its list by the
  message and its original Sub-ID#2.
- ChannelList put a multi-channel profile's Manager Channel inside its
  cluster, which M2-105 section 4.4 forbids, so the cluster now starts at the
  channel after it. An offer at a channel past 15 on a group past the first
  made the list panic.
- A notify that went unanswered was dropped silently, and 32 subscribers that
  stopped answering kept every later initiator out for good. A notify that is
  refused or not replied to now ends its subscription, with an end of the
  responder's own.
- The engine routed only a message sent at a tick by its destination, so a
  notify sent while the responder replied to another initiator's Get went to
  the asker's port (D24). The engine's tick also linked MIDI-CI into every
  plugin: the gain example's VST3 grew from 2,301,440 bytes on main to
  2,434,048, and with the tick's guard it is 2,245,632.
- The conformance suite kept any size of reply, so a device could make it
  inflate 64 MiB for each Get. It re-discovered from its own MUID at 512
  bytes, which a device need not hear, refused a link's action properties and
  `MCoded7`, subscribed to a resource that needs a resId, and called a reply
  that ends early out of order.
- The initiator answered any Subscription message with 200, kept any number
  of them and any number of events, capped data by its encoded size, took a
  request id again at once after a timeout, and sent part of a Set of 8-bit
  data as ASCII while returning an id.
- The responder capped Sets per initiator only and kept their headers, kept
  every initiator's requests at once, waited for a Set with flow control
  until it timed out, and took a largest SysEx under 512 bytes with Property
  Exchange on.
- The dev host's exchange ended before the last chunks when many blocks play
  between ticks, and a second Discover forgot the tab's subscriptions (D148).
- A test shared a static between parallel tests, which failed CI on Linux,
  the fuzz crate's lockfile was stale, and the status codes' example needed
  `pe`.

The audit renamed `Request` and `Failure` to `PropertyRequest` and
`PropertyFailure`, and made `Encoding`, `Command` and `PropertyReply`
`non_exhaustive`, which the To confirm list notes. A slice API for Mcoded7
stays open.

On 2026-12-16 one owner chose how ProgramList and the ChannelList entry that
links to it are built, in the first of two changes, before the controller
lists of M2-117 in the second. The programs come through new default methods
of `hapto_ci::Device`, which the engine fills from new methods of `Plugin`
that default to the factory presets that Program Change loads, and that a
plugin overrides to list what it finds at run time. ChannelList gains one
Omni On entry for a device in Mode 1, with the current program and a link to
ProgramList, while the device has a program. That owner asked for a choice
when a profile's entry is also at channel 1, and an Open item for a profile's
entry at another channel. The record's "chosen by one owner on 2026-12-16"
list holds these, and the other owner hasn't confirmed them. Pagination, the
one collection and its `resId`, the subscriptions that know their resource,
the current program, the lists that keep their strings, the names and the
suite's checks were the implementer's, and the record's list of choices made
in the implementation holds them.

Reading the specifications found that M2-107 cites the common rules' section
6.6 of version 1.1 for pagination, which version 1.2 numbers 8.6.2, that
M2-105's own example of a device in Mode 1 names `clusterMode` where its
table names `clusterMidiMode`, and that M2-103 names no status for a request
without the `resId` that a resource requires. The published
`M2-107-S_v1-0_ProgramList.json`, read on 2026-12-16, closes each entry but
for `x-` keys, requires `title` and `bankPC`, and puts the `minItems` of
`category` and `tags` inside their items, where it limits nothing.

Building it found that the conformance suite's `Loopback` passed the device on
through a wrapper of its own that forwarded only the methods that it knew, so
a device's programs didn't reach the responder through it. The wrapper now
forwards the new methods too. The allocation gates of both crates, with a
subscriber of each list, failed when a deliberate bug made the tick read the
programs into a new list, and the tests of the notifies failed when one made
a change mark every subscriber.

On 2026-12-16, before the pull request, four reviewers audited ProgramList:
one against the specifications, one for Rust and the main thread's cost with
53 deliberate bugs, one who wrote a synth and a sampler against the API, and
one for the docs and tests. The same owner chose four changes from what they
found, which the record's owner list now holds:

- ChannelList's Omni On entry stood beside every profile's entry, so a
  plugin with the Piano Profile on had two entries for channel 1, though
  M2-105 section 4.4 asks a device in Mode 1 for a single entry. The Mode 1
  entry now comes only when no profile is on at a channel. Otherwise the
  program and the link go on the profile's entry at channel 1, or on a plain
  entry there.
- A plugin that lists its own programs had no hook for a DAW's choice of
  one, so the sampler read bank select and Program Change in its processor,
  about 35 lines. `Plugin::select_program` now takes the place of the
  program that they chose, for every plugin that lists programs, and its
  default loads the factory preset there.
- `programs` and `current_program` had to agree, and a plugin that changed
  one alone named the wrong program with no error. The current program is now
  marked inside `Programs`, by the one method that lists them.
- `push` took categories as `&[&str]`, which a plugin's `Vec<String>` isn't,
  and left no room for tags, `ci::Program` shared its name with
  `midi::Program`, and the examples' `unwrap_or_default` gave a program past
  the last bank the first program's number. `push` now returns a builder
  with `category` and `tag`, the entry is `ProgramEntry`, `push` takes
  anything that converts into a `BankPc`, `MidiProgram` among them, and
  `BankPc::from_place` numbers a list's places.

The rest were fixed in the implementation. A second Discover in the dev host
kept a ProgramList subscription but forgot the `resId` that its notify's Get
needed, which then got status 400. The tick swapped its two lists after a
change, so the next quiet tick read into the shorter strings and allocated.
An empty title or category was served, which M2-103 section 8.3 and the
published schema refuse, and a list that emptied sent its subscribers a
notify whose Get got 404, where the responder now ends their subscriptions.
In the suite, a refused page past the end failed though no "shall" covers
it, the subscription check read ProgramList's `requireResId` as false, as
before this change, ChannelList data that failed its schema hid the links,
and nothing flagged an entry that turned off ProgramList's defaults. The
docs said "three resources", "some microseconds" for a cost of about 0.2 ms
for 10,000 programs, and that the current program was read with every Get
of the programs. Of the 53 deliberate bugs, 15 got past the tests, and the
tests now catch those that change what a device or an initiator sees. One
more case of the old design is gone: a Program Change that names no listed
program now replaces an earlier one before the same tick, where before only
one that named a factory preset counted.

On 2026-12-17 the same owner chose how the controller lists of M2-117 are
built, in the second change. A plugin names the controllers that it reads
from its MIDI in a new `Plugin::CONTROLLERS`, whatever the message, rather
than control changes alone, because the piano reads its profile's settings
as registered controllers that no parameter declares. ChCtrlList and
AllCtrlList are both served, AllCtrlList on every channel that the plugin
plays. `Plugin::controllers` gets the list filled with what the plugin
declares, to change, and both lists take subscriptions, which M2-117 leaves
closed by default. The record's owner list holds these, and its list of
choices in the implementation holds the rest.

Reading M2-117 and its published schemas on 2026-12-17 found that the schemas
cap a channel at 16 and a `ctrlIndex` at 127, where the specification's own
table takes channels 1 to 256 and a per-note controller's index runs to 255, and
that the published schema of ResourceList refuses M2-117's `requireId`. M2-115
section 5.1 gives the value of each step of a stepped controller, which the
labels of CtrlMapList use. A choice parameter rounds its normalized value, and
the middle of each of M2-115's steps rounds to that step's label, so a label's
value selects it either way.

The same day four reviewers audited the controller lists: one against M2-117,
M2-103 and M2-115, one for Rust correctness with a mutation run, one for the
docs and tests against the project's rules, and one for what the lists cost a
plugin that doesn't use MIDI-CI and how they read to one that does. Against the
first commit, a plugin without MIDI-CI paid 448 bytes of binary and no work at
run time. The audit found that the lists named each registered controller that a
plugin ties to a parameter, though only VST3, which serves no list, moves the
parameter with it, and the owner chose to leave them out until a later change
moves them in every format. It found that the declaration's type shared its name
with `hapto_host::midi::Controller`, which the owner renamed `ListedController`,
and that a controller claimed by a profile was listed on every channel where
VST3 lists it only where the profile is on, which the owner chose to follow. In
the implementation it found a device's own list able to break two of M2-117's
"shall" rules, a choice's default off its label's value, a large AllCtrlList
dropped with no reply, 14-bit pairs that shared a control change, a suite too
loose on `ctrlIndex` and too strict on an empty `paramPath`, and four public
types without an example. Of the reviewers' 40 deliberate bugs, 33 had got past
the tests. The new tests catch each of the 51 planted in the responder, 84 of
the 85 planted in the suite, and each of the 35 planted in the engine's list and
the profile claims, after four more tests and the removal of a comparison that
the 14-bit pairs never needed. The survivor judges a `ctrlIndex` on a type that
takes none, which M2-117 doesn't forbid, so the suite ignores it.

On 2026-12-17 the MIDI Association's MIDI 2.0 Workbench, run against an
instrument built on Hapto through a loopback pair of Windows MIDI Services,
reported `requireResId` in its ResourceList's entries for ProgramList,
ChCtrlList and CtrlMapList as errors, and `canPaginate` in ProgramList's as a
warning, because each resource's own specification sets them. The Workbench's
rule is that an entry for a resource that the MIDI Association defines doesn't
restate what its definition fixes. The common rules for Property Exchange allow
both forms. Section 14.3 (12.3 in version 1.1) says that a property at its
default is not required in the entry, and shows an example that states every
default. One owner chose to follow the Workbench, so the responder leaves those
defaults out, and the suite warns when an entry states a schema or a default.
The audit found that the suite's first version took an override for a restated
default, so the suite now compares each property with the resource's default
from a table of the defined resources, and says which of the two it found. The
other owner has not confirmed these choices.

### D158. The app as a MIDI 2.0 endpoint

[The decision](decisions.md#d158-the-app-as-a-midi-20-endpoint)

Built on 2026-12-14 for the draft pull request that offers the app as a
virtual MIDI 2.0 endpoint. Every choice on the record's list to confirm was
the implementer's, and no owner has confirmed one.

Probes on the test guest, Windows 11 26H2 with Microsoft's API at the version
that `scripts/run-midi-services-tests.sh` pins, settled what Windows MIDI
Services does for a virtual device:

- Microsoft's API replies to an Endpoint Discovery with the endpoint's info,
  its identity, its name, its product instance id and a Stream Configuration
  Notification, and to a Function Block Discovery for a block that the device
  has with its info and name. It keeps both from the device side's handler,
  and the service sends both itself when the device side opens. A
  Stream Configuration Request, a discovery of a missing block, notes and
  MIDI-CI pass to the handler, and nothing replies to the request unless the
  app does.
- The device side hears the Stream Configuration Notification that it sends.
- Every app on the client side hears every reply, the service's included.
- The service refuses a product instance id with a dot or a space, and a
  second device with an id that one has. After such a refusal, every virtual
  device that the process makes fails, and a later one is made but its device
  side doesn't open. A new process makes devices again. A refusal right after
  a restart of the service, by contrast, leaves the process able to make the
  next one.
- The client side's id holds the product instance id after `midiu_apppub_`,
  and WinMM keys the MIDI 1.0 ports that the service makes for it by the same
  id.

Building it found that the endpoint couldn't say that the service had removed
it until the app had seen it listed, so a new endpoint waits up to two seconds
for the list to hold its client side.

CI's first full run on macOS 15 had CoreMIDI refuse the endpoint in each of
its five unit tests, and the error didn't say which step refused it. The
error now names the step and carries CoreMIDI's reason, a choice to confirm,
and a test binary without libtest's harness makes the endpoint on the main
thread, as Apple asks, to tell whether libtest's threads are the cause.

On a Mac with macOS 26.3 every test passed, on libtest's threads too, and
releasing an endpoint that was on removed it from other apps' lists without
the call that turns it off, which the app still makes. CI's next run on macOS
15 gave the reason: CoreMIDI refused to register the function blocks on a
test's thread and gave no error with it. So on macOS the endpoint is made on
the main thread alone, as Apple asks, and a call on another thread returns a
refusal that says so. Every test that makes an endpoint on CoreMIDI moved into
the test binary, which runs them on the main thread, and the library's tests
of the endpoint make none.

The run after that showed that macOS 15 makes the endpoint on the main thread
with no block but still fails to register two blocks there, with no error, so
the thread wasn't the cause. The test binary now tries variants of the blocks
and of their registration before any test, and prints how each went.

On macOS 15 every static variant was registered although the call said it
failed without an error: the endpoint held exactly its blocks, and CoreMIDI's
manager listed them once the endpoint was on, each with direction 0. So a
registration that fails without an error now counts as done when the
endpoint holds exactly the registered blocks, a choice to confirm, and the
manager test accepts direction 0 on macOS 15 alone. The variants moved into
an ignored test.

With that, macOS 15 made the endpoint and passed every test but the two that
wait for it to go after it drops: it stayed in other apps' lists and in the
manager. The check of the held blocks, which only macOS 15 runs, had read a
block's `UMPEndpoint` with no autorelease pool on the main thread. So the
endpoint is now made, checked, turned off and released inside pools, and
those two tests say what is left of it if it stays.

The pools didn't change it. Turning the endpoint off returned no error, and
its source and destination stayed CoreMIDI's objects, listed by name, and in
the manager. So the app now also disposes them when the endpoint drops, and
on macOS 15 alone the two tests accept an endpoint that stays, with a line
that says what is left. It stays at most until the app quits, and on macOS
the app never makes its endpoint again.

The dispose removed the source and destination on macOS 15, and only the
manager's list kept the endpoint. In the same run, CoreMIDI refused to
register the blocks of the next test's endpoint with `kMIDINotPermitted`,
just after the one before had dropped. So the registration and the call that
turns the endpoint on are now tried again after that refusal alone, for 2 s
at most.

An audit of the pull request by four reviewers, on the specifications,
Windows, macOS, and the app and its docs, found these, each fixed unless it
says otherwise:

- The specifications. A name with a NUL put a zero in a Start packet, an
  empty block name gave different replies on the two systems, and a MIDI-CI
  version with reserved bits passed the check. An endpoint name of 92 to 98
  bytes left the app's default block's name too long, so no endpoint was
  made. The output on the endpoint passed the plugin's MIDI 1.0, JR
  Timestamps and UMP Stream messages as they came, against what the
  endpoint declares. A block's hint copied its direction, so a receiver that
  replies to MIDI-CI showed as both. An author's block could declare MIDI-CI
  where no responder replies, and an identity of the author's differed from
  the one that MIDI-CI's Reply to Discovery declares. Windows declared no
  block count, so a discovery of every block before any endpoint discovery
  got none. The record said that the blocks on macOS declare no MIDI-CI
  version, where only the manager's do. Two findings are Open: no Function
  Block notification follows a new MUID, and an Inquiry: Endpoint
  Information gets a NAK (D24).
- Windows, on the test guest. The service keeps the first 32 characters of a
  product instance id, in lower case, where the backend matched the whole id,
  so an id over 32 characters left the endpoint in the app's own lists and
  never gone after a restart. Copies' ids collided after the cut, so the
  service refused one and the process made no more devices. A gone
  endpoint's id hid another app's later endpoint with that id. A device
  whose device side never opened kept its id while the app tried it again,
  and its replies held the connection. A refused device side said that it
  wasn't there.
- macOS, on the Mac. A device was found by numbering CoreMIDI's whole list,
  where the app's list leaves its own sides out, so a second copy's port
  named as the endpoint opened as the endpoint's own side. What the endpoint
  sent carried a timestamp of 0. A refused endpoint left its sides, the
  replies waited for the endpoint to be on, a refusal for now could cost 4 s
  in one `new`, an endpoint with no block wasn't static in CoreMIDI, and
  objc2's private error domain told a failure without an error. Two findings
  are Open: CoreMIDI's translation of MIDI 1.0, and the manager's block ids
  from 1, which the manager's test now checks.
- The app. Two copies read each other's endpoints, so notes looped between
  them. A renamed device's name never reached the filters until a device
  came or went. Every refusal was tried for ever, freezing the window at
  each try of one that lasted. An author's mistakes printed a line where the
  style guide asks for a panic. The offer's waits, lines and stops had no
  test that a change to them failed.

The first fix for two copies on macOS read CoreMIDI's manager of UMP
endpoints, which passed in one process. On the Mac a second copy still took
the first's id and opened its endpoint, because the manager listed the other
process's endpoint about a quarter of a second late. So the endpoint tags
its sides with its id, in a property of hapto's own that another process
reads at once, and a test runs the test binary again as that other process.

On 15 Dec Microsoft said on the pull request that its fix for the refusal of a
second device with a taken id (microsoft/MIDI#1292) refuses that device alone
and leaves the process able to make more. It reaches Windows 11 25H2 and later
through Windows Update in the first quarter of 2027, and can take up to 45
days after the update to be turned on.

On 2026-12-13 the tab gained Report with the MIDI Message Report (D156). The
implementer chose a full report of every kind at the function block, the
widest that an initiator can ask for, and kept the report's channel messages
off the devices, as the tab keeps the plugin's MIDI-CI. Both are to confirm.

The audit of 2026-12-14 found that a processor's own SysEx that begins like
a Reply to MIDI Message Report, with no end after it, kept every later
block's MIDI off the devices. The dev host now ends the report's window at
the end of each block, because the engine sends a report whole in one.

### D156. The MIDI Message Report

[The decision](decisions.md#d156-the-midi-message-report)

Built on 2026-12-13 from the queue's card, which sketched
`Processor::report(&self, request, out: &mut MidiOut)` and the threads: the
main thread queues the request, and the next block writes the reply, calls
`report` and writes the end, so the three stay in order in one stream. The
implementer kept that shape and chose the rest, and the owners have not
confirmed it. Each choice is on D156's To confirm list, with these reasons:

- The processor writes into a `MidiReport`, which takes messages in any
  order, and the engine sorts them, because MIDI-CI's order across groups,
  channels and kinds is easy to get wrong in each plugin. The card's
  `MidiOut` took a frame that a report doesn't have.
- A report goes out whole in one block. A report that spans blocks would let
  the plugin's own MIDI land between its beginning and its end, where an
  initiator reads it as state, or would need room to hold that MIDI back.
  The replies' room of 1,024 packets holds a typical synth's controllers and
  notes, and a report of what changed holds less.
- A report that doesn't fit beside the block's other replies gets NAK 0x40,
  in place of waiting for the next block, which would need a list on the
  audio thread of the reports that wait.
- The engine counts each message as a MIDI 1.0 downgrade makes it, because
  the JUCE adapter's room for MIDI 1.0 out is four times its own room plus
  the replies' room, so a report counted in MIDI 2.0 packets alone could
  take the room of the plugin's own MIDI.
- A note-off follows each channel's messages, not each note-on, so a
  receiver that plays the report hears each note's pressure while it
  sounds. MIDI-CI's example in section 9.7.1 puts each note's on and off
  before its poly pressure, so a receiver that plays it gets the pressure
  after the note has ended.

Questions that the card left open were settled the same way: MIDI 1.0's null
RPN and NRPN are recorded as Open, Audio Units gets reports with its in-band
replies, the dev host gained a Report button, and the conformance suite
checks a report of no data (D146).

Four reviewers audited the report on 2026-12-14, for the specification, the
engine, the API and the docs. The audit changed these, each still to
confirm:

- A report that doesn't fit beside the block's other replies waits for the
  next block, in place of NAK 0x40, and so does a NAK that doesn't fit,
  which was lost before, though the inquiry had been counted as answered.
  The queue keeps a report until a block answers it, so the audio thread
  needs no list of its own for the reports that wait.
- A report that waits when a later message retires the plugin's MUID or
  invalidates the initiator's is dropped, as MIDI-CI section 5.9 asks.
  Before, it went out from the old MUID, or to the invalidated initiator.
- `MidiReport` drops what the request doesn't cover as the processor sends
  it. Before, all that the processor sent counted toward the list's 1,024
  packets, so the MIDI probe, which sends every control change that it read,
  was refused even a report of one channel.
- Control changes 0 to 63 keep the order sent, because section 9.7.2 gives
  them a pair order and a number order. The record had said that Hapto's
  upgrade reads each control change on its own, but `hapto-learn` reads 32
  to 63 as low bytes.
- The engine drops bank select, data entry and the parameter numbers from a
  report, because a report carries them in the program change and in the
  registered and assignable controllers, and the MIDI probe keeps only the
  current mode of the mode messages.
- Through the C interface, the block's `HAPTO_MIDI_OUT_1` now reaches the
  engine, so a report counts the host's protocol, and to a host that takes
  MIDI 1.0 it leaves out the per-note kinds and sends the null parameter
  number, which had been Open.
- The record had read section 9.5.1 as a note-on and a note-off for every
  key, and rejected that because a receiver would sound 128 notes. The
  section asks for a note-on for each held note and a note-off for each idle
  key, which sounds nothing. The engine still sends the notes held alone,
  because the idle keys' note-offs take 2,048 packets on 16 channels.
- Every report goes through the queue, one of no data too, because the
  responder's own answer to one overtook a report of data asked for before
  it (D146).
- The record named only Hapto's own Audio Units exporter, which isn't built,
  but the JUCE adapter's Audio Units and AUv3 builds set `HAPTO_MIDI_CI`, so
  they sent reports already (D24).

After the audit, one owner chose on 2026-12-14 to keep reports off in the
JUCE adapter's Audio Units and AUv3 builds until an Audio Units host is
shown to send a plugin's MIDI to the port that asked, because a report's
notes and controllers could otherwise play into a track. The implementer
chose how, and the owners have not confirmed it: a flag in a new `flags`
field of `HaptoHost`, which `create` reads, so the setting is known before
the first reply and holds for the instance's life. That moved
`HAPTO_ABI_VERSION` to 4.

On 2026-12-16 one owner asked for every open pull request to be merged, so
this change was rebased onto the Audio Units exporter's MIDI out and its
budget of reply packets (D24), and onto Property Exchange's outbox (D157). The
rebase chose these, and the owners have not confirmed them: Hapto's Audio Units
exporter keeps reports off, for the reason that keeps the JUCE adapter's off as
Audio Units; a report shares a shell's budget, with NAK 0x20 for one larger
than it; and a report waits while any reply waits, so it never overtakes one
nor starts inside a reply that the budget sends over several blocks.

### D159. CI's test builds

[The decision](decisions.md#d159-cis-test-builds)

Chosen in the implementation on 2026-12-15, and to confirm. An analysis of 21
full runs and 17 pull request runs from 13 to 15 December found that the
`rust` job's Windows and macOS legs set the full run's time, and that two
thirds of each leg built and ran the tests on optimised code. One Windows leg
reached the job's 45-minute limit. `hapto-host`'s doc examples didn't merge
into one test binary, so each of its 162 examples built as a program of its
own, which took about five minutes of each leg with fat LTO. One `linux` job
waited 23 minutes on apt-get. Every choice on the decision's To confirm list
is the implementer's choice.

Two full runs on 2026-12-15 passed every job, and the second, with its cache,
took 13.1 minutes. The owner then asked for a lane that tests the build that
ships, because with this change no lane did. The nightly workflow's
`release-tests` lane, its `lane` input and the two composite actions that
share the setup are the implementer's choices, and to confirm.

### D160. Factory presets and the host's program list

[The decision](decisions.md#d160-factory-presets-and-the-hosts-program-list)

Chosen in the implementation on 2026-12-15, and to confirm. The queue's card
asked for factory presets in a host's preset menu and the plugin's own page,
and for the user's own presets in the data folder. The design followed what
JUCE 9.0.7, iPlug2, DPF, nih-plug, CLAP 1.2.11, clap-wrapper, the VST3 SDK and
its developer documentation, and Apple's AudioUnitSDK do, read from their
public sources. Every choice on the decision's To confirm list is the
implementer's choice.

While it was built, the section's apply first set the current preset from the
section again, which lost a user's preset saved right after a load and before
the tick that applied it. Every load sets the current preset itself, so the
apply now only asks for a new baseline. The Audio Units exporter first planned
to make the factory presets when each instance opens, and to report the
current factory preset as the present one. Both changed, as the record says,
because a host may keep the array after closing the instance, and may name a
preset of its own after a factory one loaded. The allocation gate found that
the tick which compares the state with the current preset allocated, and it
no longer does. Deliberate bugs in the new code found seven that no test
caught, and the tests now catch all but one, a save over a name in another
case that keeps the old file, which only a file system that tells case apart
shows, as Linux's does in CI.

The owners' audit of the pull request, by four reviewers, found two problems
that more than one of them confirmed. A load or a save read the state that
the last tick captured, so a value set just before it was lost, and the
host's preset menu could name a preset that choosing then didn't load: on a
fresh instance, after a user's preset, and after an update that reordered
the list. The program parameter then showed a saved place, and the guard
compared a choice with that place. A load or a save now captures what
changed since the last tick first. The parameter shows the factory preset in
effect by its name, any choice loads while none is in effect, and the first
program after a host's `setState` is adopted without a load, as
clap-wrapper does. The alternatives, Surge's extra slot, JUCE's guard, and
iPlug2's and DPF's load at every set, are on the To confirm list. The audit
also found
a mapping dropped for a run-time path that a preset lacks, a host's load
marked modified when it landed inside a tick, a bank that a MIDI 2.0 Program
Change without one reset, a rename that replaced a file that the list didn't
show, names that Windows reserves, and temporary files that two instances
shared. `check_presets` passed presets that fail in a host, the page couldn't
tell why a request failed, and the fake WebView didn't do what the library
does. Each is fixed, and the record says so. What it recorded rather than
built is the record's Open list. The record had said that `check_presets`
loads each preset into a fresh instance, but it uses one, and that VST3 has
no Program Change event, but a legacy controller event carries one. Both are
corrected.

### D161. A plugin's own files

[The decision](decisions.md#d161-a-plugins-own-files)

Chosen in the implementation on 2026-12-16, and to confirm. The queue's card
asked for it because an instrument's VST3 looked for its sample pack beside
the program, which in a host is the host. The card sketched one function
that returns a bundle with a `resources` method, and an error in a test. The
two functions, the folder in place of that error, and the folder for a
single-file VST3 plugin are the implementer's choices. The card left open
whether a large sample pack belongs in a bundle or in the data folder that an
installer fills, and this decision doesn't answer that.

On 2026-12-16 a module built with the VST3 exporter was loaded by another
program on Windows, by hand, twice. From a VST3 bundle's layout it named its
own file and the bundle's `Contents/Resources`, by a full path and by a
relative one. As a single file it named the folder that it was in, and a path
of 366 characters came back whole. The Unix code was compiled for macOS and
for Linux on ARM and has not run in a loaded module.

The Unix code first took a relative name as the program's and returned
`std::env::current_exe`. A review the same day read glibc's, musl's and
dyld's sources and the VST3 SDK's hosting code for Linux, which passes a
plugin's path to `dlopen` as it was given. So a host that loads a plugin by a
relative path would have got its own program's path, and the rule changed to
the working directory. A second pass found that this broke an app that a
shell starts by its name alone, which glibc names by that name, so a name
with no folder went back to `std::env::current_exe`.

On 2026-12-17 a script had Python load a built module on Windows and on Linux,
by a full path, by a relative path, through a link and by its name through
`LD_LIBRARY_PATH`, and started a program on the same code by a full path, by a
relative path, by its name and through a link. Windows passed the five cases
that it runs. On Linux (Ubuntu 24.04, glibc 2.39) a module found through an
empty entry of `LD_LIBRARY_PATH` got the host's program, because glibc gives
it a name with no folder, and a program started through a link got the link's
folder. The same day the Linux code stopped asking the loader and read
`/proc/self/maps`, which passed every case, with one more for a module whose
file is removed while it is loaded. macOS and Android keep `dladdr`, without
the rules for a relative name, on a read of dyld's and of Android's linker's
source, and neither has run the script.

On 2026-12-17 the queue's second card, for the resource files themselves, was
built into this decision. Its three open questions were answered in the
implementation, and each is to confirm: the files are copied and not linked,
an app gets the files themselves beside it and no folder of their own, and a
build can't choose resources by feature, which no plugin has asked for. The
card had `cargo hapto build` put the files beside the standalone app too.
That command lays out no app, so that part is open. `cargo hapto dev` copies
them beside the app that it runs, once as it starts. The build of a Tauri app
goes further: it copies them on each build to where `cargo run` finds them. On
Windows the Gain example was built with a file, a folder and a file from
outside its crate listed, and each was in its bundle's `Contents/Resources`.
Nothing was built on macOS.

The first build of it took a resource's name from the path joined to the
crate's folder, so `.` named the crate itself and copied the whole crate into
the bundle, and it copied with `fs::copy`, so a read-only file stayed
read-only and the second `--install` on Windows failed on it. A review found
both. The first fix wrote each copy as a new file, which lost a script's
executable bit, and a second review found that.

The same day one owner asked how Tauri ships an app's resources, and a build
of this placed each file by Tauri's rule: the listed path kept, `..` as a
folder named `_up_`, and a function, `resource`, that found a file by its
listed path. A reviewer of that direction asked for it to be reversed, and a
survey of about thirty tools, read that day, bore the reviewer out. The rule
is in cargo-bundle, in Tauri's bundler, which its README calls a fork of
cargo-bundle, and in no tool for audio plugins that was read. Tauri's guide
gives no reason for it. The owner chose the file's own name again, because
Hapto is a plugin framework first, with a table of places as the form to add
when a plugin needs one. `resource` was removed before any push.

### D162. The app that ships

[The decision](decisions.md#d162-the-app-that-ships)

Chosen on 2026-12-17, and to confirm. The queue's card asked for it after the
decision on a plugin's own files left an app that ships with its program and
its resources put together by hand (D161). The card proposed the layout on each
system and left open whether every build makes the app.

The first proposal was a flag that adds the app to a build, because the app is
a second build. One owner asked for the shape of a C++ build, which makes every
target or the one that it names, and then for the manifest to say what the
crate ships. The crate's features already said so for the plugin's formats, so
the manifest gained one key, for the app, and the command line one flag,
`--format`. The owner chose that shape the same day, with a plain build making
everything declared and an error for a format that the crate doesn't declare.
The rest of the decision's list is the implementer's.

Read the same day, for the app's layout: Tauri's bundler and cargo-packager
write an app bundle on macOS with `NSHighResolutionCapable` and no microphone
text, and neither lays out a plain folder on Windows or Linux. nih-plug's
bundler makes an app bundle on macOS, signed ad hoc, for a package with a
binary, and leaves a bare program elsewhere. JUCE's CMake gives its
`Standalone` format the bundle id of the other formats.

By hand on Windows on 2026-12-17, with the synth example's manifest changed to
ship its app and to list a file and a folder: the command laid out the folder
with the program and both resources beside it, the program started from there
and wrote its bindings, a resource named as the program in another case was
refused, `--format standalone` without the key and `--format au` were each
refused before any build, a run narrowed to `vst3` left the app where it was,
and a plain build with the key gone removed it.

On Linux the same day, in Ubuntu 24.04, the same runs gave the same results,
and the copy of a script among the resources kept its executable bit and ran. A
resource named as the page's helper was refused. The Gain example's app, built
in debug, got the page's helper beside its program, and the program started
from there. On both systems the full run's test built a new effect's app and
started it. Nothing has run on macOS.

A review the same day found two defects, and both are fixed. The full run's
lane that builds new crates had no Rust target for Intel Macs, so its new test
would have failed on macOS before it built anything. On Windows a build removed
the earlier app file by file and stopped at a program that was running, which
left half an app. The earlier app now goes aside whole first. The review read
`lipo`'s source, which gives the universal file the mode of its last input, so
the app's program keeps its executable bit. The record had said that the app is
built with its `standalone` feature alone, and that `--format` refuses any
format that the crate doesn't declare. Both are corrected: the build keeps the
crate's default features, and `--format vst3` is never refused.

The review changed the code to see which tests fail. Tests since catch what
none did in four places: each of the three refusals left out of the command,
and a component with an application's package type. A plan that names the wrong
outputs, and a list of `validate`'s outputs with the app in it, are caught too,
though not a mistake where the build uses them. A plain build that never
removes the app, or removes it every time, fails no test. The record lists
those steps as open.

The first fix for the running app gave what went aside one name, so the build
after the one that replaced a running app failed, after it had built
everything, and said to quit the program. A second pass of the review proposed
a name of its own for each, so that a build waits on no program that only runs
from the app. That is what the code does now, and a removed app goes aside the
same way. The second pass also checked on Windows that a folder with a loaded
module in it can be renamed, and that a program whose folder was renamed still
gets its first path.

A third pass ran three cases on Windows: a folder is renamed while a program
runs from it, and not while a program has it as its working folder or holds one
of its files open. The build says what to quit then. The same pass read `/proc`
on Ubuntu 24.04 for a program whose folder was renamed, and found the new path
there, so on Linux such a program looks for its resources where the build has
removed them. The record lists both.

The tests were repeated on Windows and on Linux after each round of fixes, and
the runs by hand above after the last, with the same results.

### D163. Where the engine keeps a processor

[The decision](decisions.md#d163-where-the-engine-keeps-a-processor)

Chosen on 2026-12-18, and to confirm. That day an instrument built on Hapto
crashed at startup on Windows with a stack overflow (0xC00000FD) in
`__chkstk`, on the main thread, whose stack is 1 MB. Its processor was 90,864
bytes. A dump read with cdb gave the frame that each function on the stack
reserved in the instrument's release build:

- `Engine::activate`, for the standalone app's host: 0x59770, 366 KB
- `Active::new`: 0x591B8, 365 KB
- the plugin's `activate`: 0x40038, 262 KB
- a function inside the constructor of the plugin's processor: 85 KB, which
  overflowed

`Engine::activate` and `Active::new` each held about four copies of the
processor. `Active::new` took what the plugin's `activate` returned, moved it
into the activation's state, and returned that state by value.
`Engine::activate` held the state and the one that it replaced, moved them
through the audio slot's install, and moved the old processor into
`deactivate`. Two unrelated changes elsewhere moved LLVM's inlining and added
one more copy to `Engine::activate`'s frame, which grew from 0x43488, 275 KB,
to 0x59770. That tipped the stack over. One owner chose to keep the processor
in a box on every path, with the trait unchanged. The instrument shrinks its
own processor separately.

The frames below were measured on Windows the same day, with a test plugin whose
processor is 256 KiB and whose `activate` and `deactivate` are never inlined,
built with the release profile and debug info. Each frame is the size that the
function's prologue reserves. `Engine::activate` is inlined into each exporter's
call, so its frame is that call's.

| Function | Before | After |
| --- | --- | --- |
| `Active::new` | 0x80628 | 0x598 |
| the C interface's `activate` | 0x100BF0 | 0xBF0 |
| VST3's `setActive` | 0x100C08 | 0xBF8 |
| the standalone app's activation | 0x100C40 | 0xC50 |
| `Engine::deactivate`, in each exporter | 0x1007D0 | 0x7C0 |
| the function that fills the box | none | 0x40030 |
| the function that hands the processor back | none | 0x40028 |

How deep the test's stack went, in KiB, on Windows, which rounds a thread's
stack up to 64 KiB, so the depth says more than the smallest stack that passes:

| Build | Before | After |
| --- | --- | --- |
| debug | about 2,326 | about 526 |
| optimised, with CI's settings | about 1,548 | about 266 |
| the release profile | 1,548 through the C interface, 2,060 through VST3, 2,576 through the standalone app | about 270 |

After the change, an optimised build needs about one copy of the processor,
where it goes into its box or back to `deactivate`, and a debug build needs
about two, the plugin's own and the engine's.

Three ways to fill the box were measured. `Box::new` holds one copy in its
function's frame, 0x40030 in a release build, because the box is allocated once
the plugin's `activate` has returned. A box allocated first, with the processor
written through its pointer with `unsafe`, let LLVM pass the box's memory to
`activate`, so the frame of the function that fills the box was 0x20. But that
happened only with the release profile's fat LTO and an `activate` that can't
unwind. With CI's optimised settings, on Windows and on an M4 Mac, and for an
`activate` that may panic, the copy stayed, so a real plugin would gain nothing.
`Box::write`, which needs no `unsafe`, needed about twice the stack of the other
two in a debug build, because it passes the processor by value through more
functions. The change uses `Box::new`.

On the M4 Mac the same day, the test overflowed its stack with the engine's
earlier code and passed with the change, in a debug build and an optimised one,
the Audio Units case included. The smallest stack that a debug build passed on
there, in steps of 16 KiB, was 512 KiB.

The same day three reviewers audited the change, one for memory safety and real
time, one for the Rust, with deliberately broken versions of the code, and one
for the docs. Miri passed the engine's process tests under stacked and tree
borrows, and the loom models passed. The test, a processor of 256 KiB on a stack
of 1 MiB, overflowed only at two or three extra copies, so a hand-back that lost
its `#[inline(never)]`, which costs one more copy in an optimised build, passed
every test, and no pull request ran the test optimised. The test now has a
processor of 1 MiB on a stack of two and a half processors in a debug build and
one and a half in an optimised one, and the Linux lane's release step runs it.
Each broken version that adds a copy now fails it in an optimised build. The
audit also found that an activation while active answered its host as refused
when the plugin's `deactivate` panicked on the processor that it replaced,
though the new processor was installed and played, as it did before the box. The
engine now counts that panic as a fault itself, so the activation succeeds. A
test through every exporter checks a panic in `deactivate` at a deactivation and
at a reactivation, and a test that reactivates while another thread plays blocks
lets Miri check the box across the two threads. With the hand-back inside the
engine's guard, whose closure has a frame of its own, the `#[inline(never)]`
marks are no longer needed with today's code, and a hand-back without its mark
passes the test. They stay, so the copies keep frames of their own however the
code changes, and without both the guard and the mark the test overflows in an
optimised build.

### D164. Where a live value is kept

[The decision](decisions.md#d164-where-a-live-value-is-kept)

Chosen on 2026-12-18. Both owners approved it that day as a working solution,
ahead of a clean-up before the first tag. They approved the rule with live
values first, the `unsafe` copy, the build error above 16 KiB for the live
calls that take or return a value by value, and the names `from_ref` and
`with`. The rest is the implementer's choice, to confirm.

That day the instrument that led to D163 overflowed its main thread's stack a
second time, in its debug build, at the first tick. Its page shows a view of
every key, a `Copy` value of 42,520 bytes that its processor writes about 30
times a second. Boxing the processor (D163) had fixed the first crash,
`write_with` (D140) had taken the write off the audio thread's stack, and a fix
for the tick alone had been written. The owners then asked for the cause to be
removed, in place of one more path fixed.

A study the same day measured how deep each path went into the stack for that
value, on Windows with Rust 1.99.1. It painted the stack below the caller and
found the lowest byte that the path changed. Before the change, with
`write_with` and the tick's fix, in bytes:

| Path | Debug | Release |
| --- | --- | --- |
| `LiveValue::new` | 895,711 | 342,551 |
| `LiveValue::writer` | 640,639 | 257,559 |
| `LiveWriter::merge` | 256,111 | 42,679 |
| `LiveValue::get` | 43,327 | 42,679 |
| dropping a writer | 43,679 | 1,287 |

So making a live value copied it 21 times in a debug build and 8 times in a
release build, and making its writer 15 and 6 times. Without the tick's fix,
the tick took about 1.75 MiB in the instrument's debug build. A debug profile
at `opt-level = 1` still copied the value 11 times to make it. A plain value's
write took 1,744,447 bytes in a debug build, closing a gesture 854,399, and
undo's read of its changes 597,071. So the rule was written to cover plain
values too, though they weren't changed.

After the change, for the same value:

| Path | Debug | Release |
| --- | --- | --- |
| `LiveValue::from_ref`, from a constant | 4,815 | 2,671 |
| `LiveValue::from_ref(&T::default())`, as the derive calls it | 85,311 | 45,167 |
| `LiveValue::writer` | 4,815 | 2,543 |
| `LiveWriter::write_with` | 943 | 287 |
| the tick | 1,967 | 511 |
| `LiveValue::with` | 751 | 224 |
| dropping a writer | 1,871 | 1,535 |

Two ways to copy the value to the heap were measured. The safe one held the
value as a boxed array of one, made with `Box::<[T]>::from` on a slice of one.
It took no stack for a type whose `Clone` is derived. For a type with a
hand-written `Clone` it took 216,815 bytes in a debug build, five copies, as
the value was made and again as its writer was made. The standard library
copies the bytes directly only for a type that its private `TrivialClone`
marks. The prototype's `unsafe` copy took 4,783 bytes for both, and that form
is the one built.

A value of 16 KiB passed by value took about 17,000 bytes in each of `write`
and `get` in a debug build, and 21,215 in `new`. `merge` took 82,879 with a
closure that returns one of its two values, and 230,191 with one that takes
the larger of each of 4,096 levels through `zip` over the second array by
value. `write_max` for an array called `merge` with such a closure. It took
279,567, which is 17 copies, and overflowed the test's stack of 256 KiB. It is
now written in place and takes 17,711.

The instrument's debug app, built against the change, has 9 functions with a
frame of 16 KiB or more, where it had 30 with `write_with` and the tick's fix.
The 9 are five in `miniz_oxide`, one in `rustfft`, `Engine::build`, the
derive's `make` for the view and the view's own `default`. The app ran for 40
seconds on Windows, and the instrument's own 86 tests pass in a debug build.
The instrument now writes its view with `write_with` and reads it with `with`,
because `write` and `get` no longer compile for it.

The same day two reviewers audited the change, one for correctness, the
`unsafe` and real time, with Miri, cdb and broken versions of the code, and one
for the API, the docs, the tests and the record. Neither found a bug in the
code. What changed:

- The change is marked as breaking, because a plugin that passed a value of
  more than 16 KiB by value no longer builds.
- `merge` and `write_max` got a message of their own, because the first one
  pointed them at `write_with`, which can't merge. That no call merges such a
  value became an Open item.
- `with`'s docs name every call that its closure must not make. A probe that
  made a live value inside a closure while another thread ticked hung both
  threads.
- `from_ref`'s docs said that any constant expression is static memory. A
  call isn't, a `const fn`'s included, and a probe with one overflowed.
- A broken tick that moved the change count before it stored the value passed
  every test, so a test with three readers now catches it, in 25 runs of 25 in
  each build.
- Miri ran no write and tick at once through the heap buffers, because the one
  concurrent test is too long for it. A test with 100 writes on three threads
  now runs there.
- An optimised build passed the stack tests with a copy in `with`, in the
  tick's comparison or on the page's side, because the tests read a byte or
  two. They now read through `black_box`, and catch all three.
- The docs said that no path's stack grows with the value, which holds for the
  calls by reference alone, and the derive's default was left out of the
  changelog.

On 2026-12-18 both owners also chose the guardrails that keep the class from
coming back, as part of the same design and as a working solution ahead of the
clean-up before the first tag. They chose the rule in the style guide, a guard
test that each new public method calls, a check of the stack frames in CI that
fails before a plugin meets a new copy, an example with a large live value in
Hapto's own tree, and Clippy's stack lints in the template that `cargo hapto
init` writes. The rest is the implementer's, to confirm.

The study had listed the large frames of the instrument's Windows program
from its calls to `__chkstk`, and named each function through the debugger.
No pull request runs on Windows, so the check reads the `.stack_sizes`
sections that the pinned nightly writes with `-Z emit-stack-sizes`, which
exist only in ELF objects. It builds each guard test for x86_64 Linux and
reads the object before the link, so it runs on Windows and macOS too. It
read the same 799 frames as LLVM's `llvm-readobj --stack-sizes` from the
parameters' guard test, and the same for the page's and the host's. CI's
debug builds keep line tables alone, which gave frames up to 1,264 bytes
smaller, so the check builds with full debug info.

On the change, in a debug build for x86_64 Linux, the largest frame of
Hapto's functions for each value of the guard tests, in bytes:

| Test | Value | Functions | Largest frame |
| --- | --- | ---: | ---: |
| `large_values` | a live value of 1 MiB | 101 | 1,144, `triple_buffer`'s shared state |
| `large_values` | a plain value of 1 MiB | 115 | 1,896, the commits' `VecDeque` |
| `large_values` | a live value of 16 KiB by value | 94 | 65,592, `merge` |
| `large_values` | a plain value of 16 KiB by value | 76 | 16,616, `set_if_changed` |
| undo's `large_value` | a plain value of 1 MiB | 151 | 1,896, the commits' `VecDeque` |
| the page's `large_value` | a view of 1 MiB | 161 | 3,145,832, the decode |
| the page's `large_value` | a panel of 64 KiB | 64 | 196,712, the decode |
| the host's `values` | a key view and a table of 32 KiB | 90 and 54 | 32,792, the derive |
| `large_saved_value` | a table of 1 MiB | 97 | 3,145,832, the load's decode |

Each broken version was made in the code and restored:

| Broken version | Frame check | Guard tests |
| --- | --- | --- |
| A live value's tick copies the value out | fails, in four tests | overflow |
| `LiveValue::with` copies the value out | fails | overflow |
| `Value::set_arc` clones the value into a new `Arc` | fails, in six frames | overflow |
| `LiveValue::new` passes the value through a function by value | fails, 32,792 where 4,096 may | pass |
| `LiveWriter::write` passes it through one | fails, 32,792 where 4,096 may | pass |
| `merge` passes the last value through one | fails, 81,976 where 69,632 may | pass |
| `Value::set` keeps a clone while it writes | fails, 49,192 where 20,480 may | pass |
| `Value::set` clones the value into its `Arc` | passes | pass |

The last puts no more of the value on the stack, because the frame holds the
clone in place of the copy that the move made, and the test of a `Clone` that
panics catches it.

The template's lints warned of a function that built two views of 42 KiB,
whose locals Clippy counted as 129,416 bytes, and of the array, and not of a
function with an array of 15 KiB. Clippy found nothing in a new effect
without a page and a new instrument with one. The example is a scope, because
a spectrum analyser needs an FFT, and its page gets 512 points of its 8,192
samples, so a tick sends a few kilobytes of JSON.

Two reviewers then audited that build independently, one the frame check and
one the example, the template, CI and the docs. Three of their broken versions
passed the check. In the first, `LiveWriter::write_with` was marked
`#[inline(always)]` and filled a copy of the value, which moved into the frame
of the test's closure, and the check didn't read that frame. In the second,
`Heap::copy_from` called `clone_from`, as Clippy's `assigning_clones`
suggests. The standard library's `clone_from` then held a copy of 1,048,616
bytes for a value of 1 MiB and of 32,808 for a key view, under names that hold
no Hapto crate's path, and nothing caught the key view's. In the third,
`write_max` called a helper of Hapto's that is generic over the array's length,
whose frame of 16,408 bytes held one array under a name that holds no watched
type. With `CARGO_PROFILE_DEV_OPT_LEVEL=1` the check read other frames, and
`merge`'s exception matched nothing. The reader panicked on three malformed
headers, and the check's tests passed seven broken versions of the check
itself, one of which printed a frame over its budget and exited 0.

So the check now gives every crate of the build a debug build's flags, with full
debug info and no inlining, through `CARGO_ENCODED_RUSTFLAGS`. The flags on the
test alone weren't enough, because a generic function of Hapto's is compiled
from code that its own crate prepared at the profile's level. With them on the
test alone, the dev profile at `opt-level = 1` changed the frames of 147 of the
functions that the check reads, in size or in number. With them on every crate,
each of the 5,952 frames of the five tests was the same with that profile, with
`RUSTFLAGS="-Copt-level=1"`, and with line tables alone and no debug assertions.
The check counts every function whose name holds a value, apart from the test's
own functions that aren't generic, which it tells by their v0 symbols, and
allows `Arc::new` and the serde code that a decode calls one copy each. Each
function of Hapto's whose name holds none of the values may take 4 KiB, and the
largest on the change takes 2,872 bytes. The reviewer had proposed 16 KiB beside
the locals, which passes the helper's 16,408. The reader matched
`llvm-readobj --stack-sizes` on all five objects of the new build, 5,952
entries.

Each broken version was then made again and restored. Every one of the
seventeen broken versions of Hapto's code failed the check, but `Value::set`
cloning into its `Arc`, which adds no copy and which the test of a `Clone`
that panics catches. The inlined copy failed it with the same five frames as
the copy without the attribute. Each of twenty broken versions of the check
failed one of its tests.

The scope's resting value had been a constant. A crate that turns on Clippy's
`large_stack_arrays` was warned of it, and two calls of `from_ref` with it in
one function made `large_stack_frames` count 65,640 bytes, though no build
puts the constant on the stack. So the scope and `from_ref`'s examples use a
static, and the scope turns both lints on at the template's limits. A static
passed both lints in a new crate from `cargo hapto init`, with two calls in one
function too.

On 2026-12-21 one owner kept the rule to live values, to confirm. A plain
value's type can hold a `Box` or a `Vec`, which a live value's can't, so where a
plain value is kept is decided on its own. The same day that owner accepted the
cost to a small value's write. The benchmark of a meter's `write_max` counts 60
instructions, against 57 with every copy held inline as before `write_with`, and
the three more load the pointers to the writer's two copies and to the buffer.
The cheapest layout found without more `unsafe`, with the writer's two copies in
one allocation, counts 59.

The guardrails were built on the pull request that kept a plain value in an
`Arc` (D165), so their check covered that kind too. On 2026-12-22 they moved to
live values alone. The guard tests of undo and of a saved value left the
check's table with the values that they ran, and so did the page's write. Six
of its eight exceptions went too, which leaves `merge`'s and the derive's.
After the move, in a debug build for x86_64 Linux, the largest frame that the
check reads for each value, in bytes:

| Test | Value | Functions | Largest frame |
| --- | --- | ---: | ---: |
| `large_values` | a live value of 1 MiB | 108 | 1,144, `triple_buffer`'s shared state |
| `large_values` | a live value of 16 KiB by value | 104 | 65,592, `merge` |
| the page's `large_value` | a view of 1 MiB | 108 | 1,144, `triple_buffer`'s shared state |
| the host's `values` | a key view of 32 KiB | 106 | 32,792, the derive |

Eight of the broken versions of a live value were made again after the move,
the five in the table above and the reviewers' three, and the check failed
each.

### D165. Where a plain value is kept

[The decision](decisions.md#d165-where-a-plain-value-is-kept)

Chosen on 2026-12-21 by one owner, to confirm by the other. A pull request that
kept every plain value in an `Arc`, with undo's commits holding `Arc`s, came
first. The owner chose instead to keep the value inline under a limit, because
the `Arc` costs every write an allocation, a `u32`'s included. The owner kept D2
and gestures for plain values, and left serde's `rc` feature off.

Two forms of that were built. The first moved undo's record into a box that the
enrolment makes, and cloned the value at every tracked write. The second, the
one kept, has a commit keep the value that its first write replaced. Before the
change, every write cloned the value once, and every value kept room for three
copies of it.

On Windows with Rust 1.99.1, for a value of 2 KiB, in KiB of the thread's stack:

| Call | Debug, before | Debug, after | Release, before | Release, after |
| --- | --- | --- | --- | --- |
| Make the value | 34.4 | 14.1 | 9.4 | 5.1 |
| Write, outside undo | 83.3 | 31.5 | 2.4 | 6.4 |
| Write, in undo | 88.2 | 61.7 | 3.6 | 7.4 |
| Write if changed, in undo | 85.8 | 61.8 | 3.3 | 7.4 |
| Gesture, in undo | 87.4 | 80.0 | 5.3 | 7.4 |
| Restore during a gesture | 89.9 | 80.0 | 3.4 | 7.4 |
| Tick that records the change | 67.9 | 69.4 | 18.4 | 20.0 |
| Undo | 89.8 | 65.2 | 17.3 | 4.8 |
| Redo | 89.6 | 65.0 | 18.0 | 4.8 |

Such a value held 6,232 bytes of the heap before and 2,136 after. A write of a
string that nothing tracks allocated once before and never after.

An audit on 2026-12-22 compared 240,000 random sequences of calls before and
after. 423 differ, and each has a host's or learned write inside a gesture,
which is the fault that the change fixes (D46). The audit also found that every
gesture outside undo allocated, where before none had, and now only the first
does. It found that the property test couldn't reach D46's rule, and the test
now writes with every origin.

The build error first named only a `Vec`, because nobody had measured what a
`Box` costs. Measured later that day, one edit that reads the value, changes one
element and writes it back, in nanoseconds in a release build on Windows, with
undo's tick included where undo tracks the value:

| Size | Inline | In a `Box` | Inline, in undo | In a `Box`, in undo |
| --- | ---: | ---: | ---: | ---: |
| 4 bytes | 18 | 42 | 133 | 175 |
| 256 bytes | 31 | 44 | 173 | 183 |
| 1 KiB | 42 | 47 | 227 | 194 |
| 2 KiB | 61 | 50 | 318 | 203 |

So a small value is faster inline, and a `Box` is faster by the time a value
reaches the limit.

serde's `rc` feature was first left off, because the page's write of a
`Value<Arc<T>>` still builds the `T` on the stack. A `Box`'s does the same, and
the build error had come to name a `Box`, so on 2026-12-23 the owner turned the
feature on. For a grid of 4 KiB in a release build on Windows, a read took 14 ns
in an `Arc` and 43 in a `Box`, and an edit of one element 74 ns in an `Arc` and
56 in a `Box`. In a debug build the page's write took the same stack for both to
within 1 KiB, at 4 KiB and at 16 KiB.

The build error and the guide first named a `Box` up to about 16 KiB, from a
measurement of arrays alone. A review the same day found that structs take
several times as much. The page's write in a debug build on Windows, in KiB of
the thread's stack, for tracks of steps under so many levels of struct:

| Data | Array | 2 levels | 3 levels | 4 levels |
| --- | ---: | ---: | ---: | ---: |
| 2 KiB, inline | 45 | 82 | 115 | 148 |
| 4 KiB, in a `Box` | 50 | 124 | 189 | 254 |
| 8 KiB, in a `Box` | | 235 | 364 | 493 |
| 16 KiB, in a `Box` | 209 | 443 | 700 | 958 |

So the size named became 4 KiB. The review also found that the derive's check,
then a constant of its own for each field, refused a field type that names
`Self`, so the checks moved into one constant of the impl.

The limit was 2 KiB until later on 2026-12-23, and the build error named a `Box`
for up to about 4 KiB. The owner didn't want a grid of a few KiB to need a `Box`
or a `Vec`. Two larger changes were built and measured first. One built a value
of any size in place on the heap, through a derive that wrote `unsafe` code. A
review showed that an attribute macro under the derive could make it read memory
that nothing had written, and that a field that serde skips loaded differently
above 2 KiB. The other kept a value of more than 2 KiB in an `Arc`. Raising the
limit does nearly as much as that one. On Windows with Rust 1.99.1, for 8 KiB of
data, structs four levels deep in the stack's rows:

| | Inline | In an `Arc` |
| --- | ---: | ---: |
| The page's write, debug, KiB of the stack | 708 | 708 |
| The page's write, release | 136 | 136 |
| Every other call, debug | 292 | 72 |
| Every other call, release | 80 | 32 |
| One edit, release, ns | 325 | 124 |
| One edit with its undo step, release, ns | 1,265 | 276 |
| Memory of one undo step, KiB | 16 | 8 |

The page's write at the new limit, in KiB of the stack, for tracks of steps as
in the table before:

| Build | Array | 2 levels | 3 levels | 4 levels | 5 levels | 6 levels | 7 levels |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Debug | 169 | 273 | 402 | 531 | 660 | 790 | 919 |
| Release | 52 | 64 | 80 | 97 | 113 | 129 | 146 |

The lowest level there is a track of 512 bytes, so one struct fewer than the
column says holds all 8 KiB. A review found the guide's advice too generous for
that reason. For an array inside so many structs that each hold all of it:

| Build | 1 struct | 2 | 3 | 4 | 5 | 6 | 7 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Debug | 298 | 427 | 556 | 686 | 815 | 944 | 1,073 |
| Release | 69 | 84 | 101 | 117 | 134 | 150 | 166 |

A new crate from `cargo hapto init` with the value inside seven structs
overflowed 1 MiB in its own test, and Clippy warned of each of the seven. So its
dev profile was set to `opt-level = 1`, and Clippy's limit for a frame went from
64 KiB to 80 KiB. At 72 KiB it still warned of some structs of 8 KiB. An edit
then took 1 to 2 seconds to build in place of about 1.

## Rules

### P7. The host write: sanitise, clamp, convert, snap, store, publish

[The rule](decisions.md#p7-the-host-write-sanitise-clamp-convert-snap-store-publish)

Before the 2026-11-05 audits nothing failed on x86 when either ordering was
weakened (RT-1).

### P17. Host-facing metadata

[The rule](decisions.md#p17-host-facing-metadata)

The first form counted a value's places from the step's first significant digit,
so on a step of 0.125 it showed 0.125 as "0.12". A later form counted the step's
decimals alone, so a whole step from 0.5 showed 1.5 as "2", which read back as
2.5.

### U19. A bounded history

[The rule](decisions.md#u19-a-bounded-history)

The test that checks the booking against the documented numbers answers ST-8.

### L4. The dispatch snapshot

[The rule](decisions.md#l4-the-dispatch-snapshot)

The second audit found this paragraph read as if the fallback and its models
existed in the code.

### L10. Learn in the menu and the poll

[The rule](decisions.md#l10-learn-in-the-menu-and-the-poll)

The first page that needs a context menu was planned for stage 3.

### L11. A learning plugin declares MIDI input

[The rule](decisions.md#l11-a-learning-plugin-declares-midi-input)

The check was planned for stage 3, with the exporters.

### H1. The saved block

[The rule](decisions.md#h1-the-saved-block)

Writing a choice as an integer answers ST-14, and `float_roundtrip` ST-2.

Since 2026-11-07 the block carries `pluginStateVersion` after
`seamStateVersion`, the owner's decision (D84).
