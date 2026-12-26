# @hapto/page

The page side of a Hapto plugin UI: a client for the native protocol and React
hooks (`useParam`, `useRemap`, `useValue`, `useEvent`, `useCommand`,
`usePresets`) typed against the page's own parameter, remap, value, event and
command maps. Rust owns the parameters and the values; the page only mirrors
and edits them.

## The Transport seam

The package talks to the native side through `Transport` (`send` a
`PageMessage`, `listen` for `NativeMessage`s), which keeps the order of messages
both ways, and imports nothing else. `memoryTransport()` is for tests of a
client and its hooks, and `@hapto/page/mocks` fakes a plugin's window for
tests of a page's components ([Testing a page](#testing-a-page)).
`webviewTransport()` is for a page in
a plugin's window, whose native side is the `hapto-webview` crate: it posts
through `window.ipc` and installs `window.__hapto` for the native side to
deliver through. A transport for a standalone app is planned. The native side
is `Dispatcher`, in the `hapto-bridge` crate. The message types in
`src/generated/protocol.ts` are generated from Rust; do not edit them.

## Recipe

A plugin's page imports its hooks from its bindings, `src/generated/hapto.ts`,
which `cargo hapto` writes from the plugin's code. They hold the parameter map,
the `Commands` and `Values` types, and `useParam`, `useValue` and `useCommand`,
which `webviewHooks` makes. For a plugin with remaps they hold `useRemap` too,
and for a plugin with presets `usePresets`.
Their client on `webviewTransport()` is made the first time a hook runs, so
importing the bindings does nothing. A window has one client, so such a page
calls neither `webviewHooks` nor `webviewTransport` itself. A plugin sends no
events yet, so the bindings have no `useEvent`.

For another host, implement a `Transport`, or for a test use
`memoryTransport()`. Create the client from it, then call
`createHooks<Params, Events, Commands, Values, Remaps>(client, PARAMS)` once at
module scope and export the hooks it returns. A page with no events, commands,
values or remaps calls `createHooks(client, PARAMS)`.

`PARAMS` is the plugin's generated parameter map, from which `useParam` reads
each parameter's name, kind and labels, and `Params` is its type. `Events` is an
interface keyed by id, whose values are payload types. `Commands` is the
plugin's generated `Commands`, from `src/generated/hapto.ts`, which maps the
name of each of the plugin's commands to `{ args, returns }`. A command's `args`
is an object keyed by its method's parameter names, or `void` when it takes
none, and `returns: null` is for a command with no result, which resolves
`null` because the native side always sends a value. An `Option` parameter's
key may be left out. A command that fails rejects with an `Error` whose message
is the plugin's error text. `Values` is the plugin's generated `Values`, which
maps the key of each field of the struct that the plugin names in
`Plugin::VALUES` (`Page::values` in `hapto-webview` binds it) to the type that
serde writes for it, `readonly` for a [live value](#live-values). A value that
an editor binds by key with the bridge's `BoundValues::value` has no generated
type. `Remaps` is the plugin's generated union of the keys in
`Plugin::REMAPS`. Components call `useParam("gain")`, `useValue("label")` and
`useCommand("version")`, and on a page made with `createHooks`,
`useEvent("clipWarning", handler)`. An id that is not in its map is a compile
error, so a renamed method fails the page's type check.

`useCommand(name)` returns `run`, `pending`, `data` and `error`. `run(args)`
calls the command and returns a promise of what it returns. `pending` is true
while a call is in flight. `data` is what the last successful call returned,
and `error` is the last call's error, which a later success clears.

A command that takes a `Channel<T>` streams messages to the page, as Tauri's
channels do. Pass it `new Channel<T>(onmessage)` from this package, as in
`run({ progress: new Channel<number>((done) => setDone(done)) })`. Each message
reaches `onmessage` in the order the command sent it, and before the call
resolves when the command sent it first. The channel stays open until the plugin
no longer holds it, so a command may go on sending after it returns. Each call
takes a channel of its own, because the end of the first call's channel closes
it. The generated `hapto.ts` imports `Channel`'s type from this package as
`HAPTO_CHANNEL`, so a type of the plugin's own may be named `Channel`.

The client sends `ready` after it starts listening, and again every second until
a snapshot or a `reject` arrives. It holds its writes and calls until the
snapshot arrives and then sends them in order, bounded as `src/held.ts` states
(`HELD_PER_PARAM`, `HELD_BARRIERS`); a reject drops them and rejects the calls.
It limits every position to 0 to 1, which is all the native side accepts. It
fails visibly (`client.failure()`, `useParam().failure`) when the native side
rejects its protocol version. The native side answers a `ready` of another
version with a `reject` carrying its own version, and every other `ready` with a
snapshot. It answers every `set`, `gestureEnd`, `step`, `reset` and `enter` with
the parameter's state, so
a control ends on the store, and every `setValue` with the value the plugin
holds, stored or not. `useValue` gives `undefined` until the snapshot arrives,
and after a `set` shows the value set until that answer.

## Parameters and controls

`useParam(id)` returns the parameter's key and name, its position from 0 to 1
and its text, and the calls that write it, typed by its kind. Every kind has
`step(n)`, `reset()` and `enter(text)`, which the native side answers by the
parameter's own step, default and units, so a page needs none of them. A bool
adds `on` and `setOn`, and a choice adds `choice`, `choices` and `setChoice`,
typed by its labels. Every kind has its MIDI learn and its menu too, which
[Menus and MIDI learn](#menus-and-midi-learn) covers.

`useControl(param, options)` turns a drawn element into a control of that
parameter. Spread what it returns on the element, and pass a ref of your own as
`options.ref`:

```tsx
const gain = useParam("gain");
const control = useControl(gain);
return <div className="knob" {...control}>{/* the drawing */}</div>;
```

A bool is a switch, which a click, Enter or Space turns over. Any other kind is
a slider:

- A drag moves it, vertically by default, and ten times finer with Shift.
- The arrow keys move it by one step, Page Up and Page Down by ten, and Home and
  End to its ends.
- The wheel moves it by one step for each event.
- A double-click resets it.

A right-click on either kind opens the parameter's menu.

The steps of a held key and of a run of wheel events are one gesture, so one
undo step. It ends when the keys are released and the wheel has been quiet for
a moment. The keys and the wheel do nothing during a drag. A slider gets the CSS
`touch-action: none`, so that a touch drag doesn't scroll the page, and its drag
selects none of the page's text, with no CSS for that on the page. The browser's
own drag, of a picture or of selected text, would take the pointer from a
control, so `useControl` stops it, and text in a control can't be selected. It
also adds the ARIA role, state and name, and keeps the keyboard only while the
control has the focus from the keyboard and no pointer has pressed it. A text
field stays an `<input>` that calls `enter`.

## Menus and MIDI learn

A parameter's state carries its MIDI learn, which `useParam` gives as
`learn`: `"armed"` while learn waits for a controller to drive the parameter,
`"learned"` while one drives it, `"unavailable"` for a plugin that doesn't
turn learn on and for a parameter declared with `learnable = false`, and
`"off"` otherwise. `learnController()` arms learn on the parameter.
`cancelLearning()` stops learn waiting and keeps the parameter's controller, as
when the user presses Escape. It stops only learn that waits on this parameter,
so a component may call it as it unmounts. `forgetController()` forgets the
controller, and stops learn waiting for one. The plugin writes no code for any
of them.

`controller` is the name of the controller that drives the parameter, such as
`"CC 20 on channel 2"`, and is undefined while none does. While learn waits
for another controller, it names the one that still drives the parameter:

```tsx
const level = useParam("level");
return <span>{level.learn === "armed" ? "Move a controller" : level.controller}</span>;
```

The name is always in English, because Hapto makes it and not the plugin.

A right-click on a control made with `useControl`, or the keyboard's menu key,
opens the parameter's menu at the point that the browser gives, as
`openMenu(x, y, items)` does. It is the host's own menu, with the host's items
first, where the host offers one through VST3, and the system's menu
elsewhere. Learn and Forget come next where learn can drive the parameter,
with the labels that the plugin's `Page::with_learn_texts` sets, then the
page's own items, which `options.menu` gives. Learn is checked while it waits,
and choosing it then stops the wait. Where the plugin sets no labels, Forget
names the controller, as in "Forget CC 20 on channel 2". An item's `action` runs
when the user chooses it:

```tsx
const control = useControl(gain, {
  menu: [
    { text: "Reset", action: gain.reset },
    { separator: true },
    { text: "Curve", items: [{ text: "Linear", action: setLinear, checked: true }] },
  ],
});
```

A page that draws its own menu passes its own `onContextMenu` after the
spread, and reads the rest of the menu from `listMenu()`. It resolves with
the native side's items in the same shape, Learn and Forget after the host's
own, and calling an item's `action` runs that item, so the page draws all the
items alike, with a separator only between two groups that have items:

```tsx
const native = await gain.listMenu();
const items = native.length > 0 ? [...native, { separator: true }, ...pageItems] : pageItems;
```

## Live values

A plugin's processor shows the page what it is doing, such as a level, the keys
held down or a spectrum, as a `LiveValue`. The page reads it with `useValue`, as
it reads any value, and can't set it, so the bindings declare it `readonly` and
`useValue`'s result has no `set`. A level meter:

```tsx
function LevelMeter() {
  const level = useValue("level");
  const decibels = useFalling(Math.max(-60, 20 * Math.log10(level.value ?? 0)), 24);
  return <meter min={-60} max={0} value={decibels} />;
}
```

The plugin sends a value at its tick, about 60 times a second, if it changed.
Each new value renders the components that read it, so give a meter a component
of its own.

An unchanged value sends no message, so a meter that falls a step as each value
arrives would stop falling. `useFalling(level, rate)` draws the fall itself. It
shows a higher level at once, and falls to a lower one by `rate` a second, which
is 24 dB in the example.

While the plugin isn't active, or its host runs no blocks, the value is the one
that the plugin gives it to rest at, such as silence. JSON has no infinity, so
the plugin sends a level as it is, where silence is 0, and the page turns it
into decibels.

The [guide](../docs/first-plugin.md#a-level-meter) shows the plugin's side.

## Remaps

A remap is a controller that the plugin reads, such as 64 for its sustain pedal,
and that the user may replace with another one. The plugin names each one in
`Plugin::REMAPS`, and `useRemap(key)` shows it and teaches it another:

```tsx
const sustain = useRemap("sustain");
return (
  <button onClick={sustain.learnController}>
    {sustain.learn === "armed" ? "Press the pedal" : (sustain.controller ?? "No controller")}
  </button>
);
```

- `learn` is `"armed"` while learn waits for a controller, `"learned"` while a
  controller other than the remap's own plays it, `"unavailable"` in a plugin
  that doesn't turn learn on, and `"off"` otherwise.
- `controller` names the controller that plays the remap now, its own one
  included, such as `"CC 64"`. It's undefined while none does, because another
  remap or a parameter has the remap's own controller.
- `learnController()` arms learn on the remap. The next controller that arrives
  plays it from then on, and does nothing else.
- `cancelLearning()` stops learn waiting on the remap, which keeps the
  controller that it has.
- `forgetController()` gives the remap its own controller back, not reversed,
  and takes that controller from whatever keeps it from the remap. It also stops
  learn waiting.
- `reversed` says whether the controller's values are reversed, for a pedal that
  sends its highest value while it's up, and `setReversed(reversed)` sets it.
  The remap stays reversed when it's taught another controller. It can't be set
  while `controller` is undefined, so a page disables its switch then. The
  plugin reads the change when the controller next moves, so a pedal that reads
  as down when it's reversed stays down until the user presses it once. A page
  can ask for that press.

A remap has no native menu, so a page that wants one draws it.

## Presets

A plugin that declares presets in `Plugin::PRESETS` has factory presets and the
user's own, which Hapto keeps as files in the plugin's data folder.
`usePresets()` lists them and does what a preset browser does:

```tsx
const { presets, current, modified, load, saveAs } = usePresets();
const [problem, setProblem] = useState("");
// Each request's promise rejects with a CallError, whose reason says why.
const report = (error: CallError) =>
  setProblem(error.reason === "taken" ? "That name is taken." : error.message);
return (
  <>
    <select
      value={current ? `${current.kind}:${current.name}` : ""}
      onChange={(event) => {
        const [kind, ...name] = event.target.value.split(":");
        load({ kind: kind as PresetKind, name: name.join(":") }).catch(report);
      }}
    >
      {/* Shown while no preset is current, so choosing the first one loads it. */}
      {!current && <option value="">No preset</option>}
      {presets.map((preset) => (
        <option key={`${preset.kind}:${preset.name}`} value={`${preset.kind}:${preset.name}`}>
          {preset.name}
        </option>
      ))}
    </select>
    {modified && <span>*</span>}
    <button onClick={() => saveAs("My sound").catch(report)}>Save</button>
    {problem && <p role="alert">{problem}</p>}
  </>
);
```

Here `CallError` and `PresetKind` come from `@hapto/page`.

- `presets` lists the factory presets in the plugin's order, then the user's,
  sorted by name without regard to case. A factory preset may name its
  `category`.
- `current` is the preset loaded last, by its `kind` and `name`, whether the
  page, the host's preset menu or MIDI Program Change loaded it, and `modified`
  says whether its state changed since. It is undefined before any preset
  loads, so a list shows that no preset is current.
- `load(preset)`, `saveAs(name)`, `rename(name, to)` and `remove(name)` each
  return a promise. It resolves once the hook shows the new state, and rejects
  with a `CallError`. Its `reason` is one of `"noPresets"`, `"notFound"`,
  `"badName"` (a name that can't be a file's name on every system),
  `"taken"`, `"noFolder"`, `"io"` and `"load"`, and its message says what
  went wrong, with every cause, for a developer.

In a test, `mockWebView({ presets })` keeps the presets that it is given and
does with each request what the plugin's library does, refusals and their
reasons included.

## The Vite plugin

A page's `vite.config.ts` holds one Vite plugin, which `@hapto/page/vite`
exports:

```ts
import { defineConfig } from "vite";
import { hapto } from "@hapto/page/vite";

export default defineConfig({
  plugins: [hapto()],
});
```

It sets a relative `base`, a build target that every system's web view runs,
and React's dedupe, as its type's documentation says. A `base` or a target
that the page sets wins, and the page's own dedupe list adds to React's.

## The keyboard

In a plugin's window the page takes the keyboard when it is clicked, as
WebView2 does, and the host sees no key until it has it back.
`webviewTransport()` gives it back whenever nothing in the page needs keys:
after a pointer's release, a focus that left, or a key pressed while nothing
holds the keyboard, it decides in the next task and posts one fixed text
through `ipc`, outside the protocol, and the native side focuses the host's
window. The next click takes the keyboard again.

What keeps it is the focused element (`needsKeys` in `src/keys.ts`): an
`input` that takes typing and is not read-only, a `textarea` that is not
read-only, editable content, a `select` until a pick, and anything inside an
element marked `data-hapto-keys`. A slider, a button, a link and the page's
background do not, so a focused slider's arrow keys are the host's. A
control on `useControl` keeps them only while it has the focus from the keyboard
and no pointer has pressed it, so a click leaves them with the host too. A
`select`'s pick is its `change`, and an arrow key on a closed one is a pick,
so the keyboard goes back after one step; mark a `select` stepped with the
arrow keys. Mark a control of your own that takes keys, or `body` for a page
that wants every key while it has the focus:

```tsx
<canvas tabIndex={0} data-hapto-keys />
```

In a field every key is the page's, Ctrl+Z and Ctrl+S included. Escape is the
control's to handle. A control that reads a modifier while dragged takes it
from the pointer's event (`event.shiftKey`): a key let go after the keyboard
went back never reaches the page. A key pressed while nothing holds the
keyboard still reaches the page's own listeners, its default prevented, and
the keys after it are the host's: a page with a shortcut of its own on the
window marks `body`. Only the WebView transport does any of this; the memory
transport, and a scope with no `ipc` or no document, watch nothing. Each
WebView transport adds a watcher until its `close` removes it, so a page that
makes its own transport makes it once, at module scope.

## Testing a page

A component that imports its hooks from the page's bindings uses the window's
client, which posts to `window.ipc`. `mockWebView` from `@hapto/page/mocks`
fakes that window for a test, as Tauri's `mockIPC` fakes Tauri's IPC, and
returns the fake's end, a `MockWebView`. Its `param(id, state)`,
`value(key, value)` and `remap(key, state)` send the page a parameter's state, a
value and a remap's state. Its `received` holds what the page sent, as the
protocol's messages. A parameter's state that names a `controller` is learned
unless its `learn` says otherwise. A remap's learn is `"off"` unless its state
gives another. Messages cross as JSON, as in a WebView. The fake sends a
snapshot of `params`, `values` and `remaps` in reply to the page's `ready`, so a
component shows them before its first paint and a test reads them as soon as
`render` returns. It replies to each command with what `invoke` returns, one
handler for every command. What the handler returns, or what its promise
resolves to, is the result, and what it throws or rejects with is the error. In
each menu that the page opens, it chooses the item of the page's whose text
`menu` returns, and it lists a menu's items with what `listMenu` returns. The
fake replies to no write, a learn among them, so a test that checks how a
control shows the plugin's reply sends the state itself, with `param`, `value`
or `remap`, inside React's `act`:

```tsx
import { act, cleanup, render, screen } from "@testing-library/react";
import { clearMocks, mockWebView } from "@hapto/page/mocks";
import { afterEach, expect, test } from "vitest";

import { LearnButton } from "./LearnButton";

afterEach(() => {
  cleanup();
  clearMocks();
});

test("Learn shows the state that the plugin reports", () => {
  const plugin = mockWebView({ params: { gain: { normalized: 0.5, text: "-24 dB" } } });
  render(<LearnButton />);
  act(() => plugin.param("gain", { normalized: 0.5, text: "-24 dB", learn: "armed" }));
  expect(screen.getByText("Move a controller on your MIDI device")).toBeTruthy();
});
```

The window holds the page's one client. `clearMocks` closes it, with its
keyboard watcher, and removes the fake, so the next hook that renders makes a
new client. A command still in flight never settles, as when a window closes.
Call `clearMocks` after each test, and render after `mockWebView`, because a
hook that renders with no fake makes a client whose messages reach nothing.
The example gain's page has such tests, in
`examples/gain/page/src/Gain.test.tsx`.

## Not built yet

Each needs a protocol message the Rust side does not have today.

- `useObservable` (revisioned containers): an observable snapshot, an update
  message carrying `{ rev, op, value }`, and a page `setObservable` message for
  writable ones.
- `useStream` (streamed batches): a `stream` native message with a sequence
  number and a batch of values, and a subscribe/unsubscribe page message. It is
  for a page that draws every value the processor writes, as an oscilloscope
  does. A level meter doesn't need it, because [a live value](#live-values)
  gives it the peak since the last tick.
