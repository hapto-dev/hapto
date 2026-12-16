// A fake of a plugin's window, for a test of a page's components. A component
// imports its hooks from the page's bindings, whose client posts to
// `window.ipc`, so a test installs a fake `ipc` in place of the plugin,
// renders the component and checks what it shows and sends. Imported as
// `@hapto/page/mocks`, so a page's own build never includes it.

import type {
  CallResult,
  LearnState,
  MenuItem,
  NativeMessage,
  PageMessage,
  ParamState,
  PresetEntry,
  PresetReason,
  PresetsState,
  RemapState,
} from "./generated/protocol";
import { PROTOCOL_VERSION } from "./generated/protocol";
import { HAND_BACK } from "./keys";
import { flags } from "./menu";
import { memoryTransport, type NativeEnd } from "./transport";
import { closeWindowClient, type WindowGlobals } from "./window";

/** The test's window, where the bindings' hooks make their client. */
const scope = globalThis as WindowGlobals;

/** A parameter's state as a test gives it, beside the parameter's id. Unless
    it gives a `learn`, its learn is "learned" where it names a `controller`,
    and "off" where it doesn't. */
export type MockParam = Omit<ParamState, "param" | "learn"> & { learn?: LearnState };

/** A remap's state as a test gives it, beside the remap's key. Its learn is
    "off" and it isn't reversed unless the test says otherwise. */
export type MockRemap = Partial<Omit<RemapState, "remap">>;

/** What the fake replies to the page. */
export interface MockOptions {
  /** Each parameter's state, by its id, in the snapshot that the fake sends
      in reply to the page's `ready`. A parameter left out has no state, so
      its hook shows the position 0 and no text. */
  params?: Record<string, MockParam>;
  /** Each value, by its key, in the snapshot. A value left out, or given as
      `undefined`, is `undefined` on the page, as for a key that the plugin
      doesn't bind. */
  values?: Record<string, unknown>;
  /** Each remap's state, by its key, in the snapshot. A remap left out has
      no state, so its hook shows no controller. */
  remaps?: Record<string, MockRemap>;
  /** Returns the result of each command that the page calls, as the callback
      of Tauri's `mockIPC` does. Its return value, or what its promise
      resolves to, is the command's result, and `undefined` is `null`. What it
      throws, or what its promise rejects with, is the command's error, and so
      is a result that JSON can't carry. With no `invoke`, every command
      fails. */
  invoke?: (command: string, args: unknown) => unknown;
  /** Chooses in each menu that the page opens, given the parameter and the
      page's own items, as the protocol names them. It returns the `text`
      of the page's item that the user chooses, or `undefined` for
      none. A disabled item can't be chosen. The fake adds no Learn or
      Forget, so it can't choose them. With no `menu`, the user chooses
      none. */
  menu?: (param: string, items: readonly MenuItem[]) => string | undefined;
  /** Returns the items of a parameter's menu besides the page's own, as the
      protocol names them, which the fake gives a page that draws its own
      menu. An item is enabled and not checked unless it says otherwise.
      With no `listMenu`, it gives none. */
  listMenu?: (param: string) => MenuItem[];
  /** The plugin's presets in the snapshot. The fake keeps them, and does
      what a plugin does with each request about a preset: it loads one of
      the list, saves, renames and deletes the user's own, sends the new
      state, and replies. As the plugin's library does, it keeps the user's
      presets sorted by name without regard to case, takes a name of exactly
      the request's first and else one in another case, replaces one of the
      same name in another case at a save, and refuses a name that can't be
      a file's, a rename onto another preset's name, and a preset that the
      list lacks, each with its reason. It refuses every request when
      `presets` is left out, for a plugin without presets. */
  presets?: PresetsState;
}

/** The fake's end, which a test drives in place of the plugin. It is the
    native side's end with a method for each state that a plugin sends its
    page, so a test names a parameter or a value and writes no message of the
    protocol. */
export interface MockWebView extends NativeEnd {
  /** Sends the page the state of the parameter `id`, as the plugin does when
      the parameter changes. */
  param(id: string, state: MockParam): void;
  /** Sends the page `value` for `key`, as the plugin does when the value
      changes. */
  value(key: string, value: unknown): void;
  /** Sends the page the state of the remap `key`, as the plugin does when the
      remap changes. */
  remap(key: string, state: MockRemap): void;
  /** Sends the page the presets' `state`, as the plugin does when a preset
      loads from the host or the list changes, and keeps it for the fake's
      next replies. */
  presets(state: PresetsState): void;
}

/**
 * Fakes the plugin behind the test's window and returns the fake's end, which
 * sends the page states and records what the page sends. It first does what
 * {@link clearMocks} does, so the next hook that renders makes a new client.
 *
 * The fake sends a snapshot of `options.params`, `options.values` and
 * `options.remaps` in reply to each `ready`, so a component shows them before
 * its first paint and a test reads them as soon as `render` returns. It
 * replies to each command with what `options.invoke` returns, to each menu
 * with the item that `options.menu` chooses, and to each list of a menu's
 * items with `options.listMenu`. It replies to no write, and a learn is a
 * write, so a test that checks how a control shows the plugin's reply to a
 * write sends the state itself, with the end's `param`, `value` or `remap`,
 * inside React's `act`. Messages cross as JSON, as they do in a WebView.
 * Render after this call, because a hook that renders with no fake installed
 * makes a client whose messages reach nothing.
 *
 * ```tsx
 * afterEach(() => {
 *   cleanup();
 *   clearMocks();
 * });
 *
 * test("the page shows the gain", () => {
 *   mockWebView({ params: { gain: { normalized: 0.5, text: "-24.0 dB" } } });
 *   render(<GainKnob />);
 *   expect(screen.getByText("-24.0 dB")).toBeTruthy();
 * });
 *
 * test("the page shows the gain that the plugin reports", () => {
 *   const plugin = mockWebView();
 *   render(<GainKnob />);
 *   act(() => plugin.param("gain", { normalized: 1, text: "0.0 dB" }));
 *   expect(screen.getByText("0.0 dB")).toBeTruthy();
 * });
 * ```
 */
export function mockWebView(options: MockOptions = {}): MockWebView {
  clearMocks();
  const { page, native } = memoryTransport();
  const ipc = {
    postMessage(text: string) {
      // The native side reads the keyboard's hand-back by its text.
      if (text !== HAND_BACK) page.send(JSON.parse(text) as PageMessage);
    },
  };
  // The fake delivers only while it is the window's `ipc`, so a reply that it
  // sends after `clearMocks`, or after another fake took its place, reaches no
  // client.
  page.listen((message) => {
    if (scope.ipc === ipc) scope.__hapto?.receive(JSON.stringify(message));
  });
  // The presets as the fake keeps them.
  let presets = options.presets;
  const sendPresets = (state: PresetsState) => {
    presets = state;
    native.send({ type: "presets", state });
  };
  native.listen((message) => {
    if (message.type === "ready") native.send(snapshot(options, presets));
    if (presetRequest(message)) answerPreset(native, message, presets, sendPresets);
    if (message.type === "invoke") reply(native, message, options.invoke);
    if (message.type === "menu") choose(native, message, options.menu);
    if (message.type === "listMenu") {
      const items = filled(options.listMenu?.(message.param) ?? []);
      native.send({ type: "menuItems", param: message.param, items });
    }
  });
  scope.ipc = ipc;
  return {
    ...native,
    param: (id, state) => native.send({ type: "param", state: paramState(id, state) }),
    value: (key, value) => native.send({ type: "value", state: { key, value } }),
    remap: (key, state) => native.send({ type: "remap", state: remapState(key, state) }),
    presets: sendPresets,
  };
}

/** A request about a preset. */
type PresetRequest = Extract<PageMessage, { type: "loadPreset" | "savePreset" | "renamePreset" | "deletePreset" }>;

/** Whether `message` is a request about a preset. */
function presetRequest(message: PageMessage): message is PresetRequest {
  return ["loadPreset", "savePreset", "renamePreset", "deletePreset"].includes(message.type);
}

/** The names that Windows keeps for devices, as the plugin's library
    refuses them. */
const DEVICES = new Set([
  "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$",
  ..."0123456789\u00b9\u00b2\u00b3".split("").flatMap((digit) => [`COM${digit}`, `LPT${digit}`]),
]);

/** Whether `name` can be a user's preset's name, by the plugin's library's
    rules: a file's name on every system. */
function goodName(name: string): boolean {
  const stem = (name.split(".")[0] ?? name).trimEnd();
  return (
    name.length > 0 &&
    [...name].length <= 100 &&
    new TextEncoder().encode(name).length <= 200 &&
    !/[\p{Cc}\\/:*?"<>|]/u.test(name) &&
    !/^[ .]|[ .]$/.test(name) &&
    !DEVICES.has(stem.toUpperCase())
  );
}

/** Returns `entries` with the user's presets sorted by name without regard
    to case, after the factory presets, as the plugin's library lists them. */
function listed(entries: readonly PresetEntry[]): PresetEntry[] {
  const key = (name: string): [string, string] => [name.toLowerCase(), name];
  const compare = (a: string, b: string): number => {
    const [one, two] = [key(a), key(b)];
    return one[0] < two[0] ? -1 : one[0] > two[0] ? 1 : one[1] < two[1] ? -1 : one[1] > two[1] ? 1 : 0;
  };
  const user = entries.filter((entry) => entry.kind === "user").sort((a, b) => compare(a.name, b.name));
  return [...entries.filter((entry) => entry.kind === "factory"), ...user];
}

/** Does what a plugin does with `request` to `presets`: sends the new state
    through `send`, then replies, or replies with why it refused. */
function answerPreset(
  native: NativeEnd,
  request: PresetRequest,
  presets: PresetsState | undefined,
  send: (state: PresetsState) => void,
): void {
  const refuse = (reason: PresetReason, message: string) =>
    native.send({ type: "reply", call: request.call, result: { status: "err", message, reason } });
  if (!presets) {
    refuse("noPresets", "the plugin has no presets");
    return;
  }
  const users = presets.presets.filter((entry) => entry.kind === "user").map((entry) => entry.name);
  // The one of exactly `name` first, else one in another case.
  const found = (name: string) =>
    users.find((user) => user === name) ?? users.find((user) => user.toLowerCase() === name.toLowerCase());
  const missing = (name: string) => refuse("notFound", `no preset is named ${JSON.stringify(name)}`);
  const bad = (name: string) => refuse("badName", `${JSON.stringify(name)} can't be a preset's name`);
  const withUser = (names: readonly string[]): PresetEntry[] =>
    listed([
      ...presets.presets.filter((entry) => entry.kind === "factory"),
      ...names.map((name) => ({ kind: "user" as const, name })),
    ]);
  let next: PresetsState;
  switch (request.type) {
    case "loadPreset": {
      const { kind, name } = request.preset;
      const loaded =
        kind === "user" ? found(name) : presets.presets.find((entry) => entry.kind === kind && entry.name === name)?.name;
      if (loaded === undefined) return missing(name);
      next = { ...presets, current: { kind, name: loaded }, modified: false };
      break;
    }
    case "savePreset": {
      const { name } = request;
      if (!goodName(name)) return bad(name);
      const old = found(name);
      const names = [...users.filter((user) => user !== old), name];
      next = { presets: withUser(names), current: { kind: "user", name }, modified: false };
      break;
    }
    case "renamePreset": {
      const { to } = request;
      if (!goodName(to)) return bad(to);
      const from = found(request.name);
      if (from === undefined) return missing(request.name);
      if (users.some((user) => user !== from && user.toLowerCase() === to.toLowerCase())) {
        return refuse("taken", `a preset is named ${JSON.stringify(to)} already`);
      }
      next = { ...presets, presets: withUser(users.map((user) => (user === from ? to : user))) };
      if (presets.current?.kind === "user" && presets.current.name === from) {
        next.current = { kind: "user", name: to };
      }
      break;
    }
    case "deletePreset": {
      const gone = found(request.name);
      if (gone === undefined) return missing(request.name);
      next = { ...presets, presets: withUser(users.filter((user) => user !== gone)) };
      break;
    }
  }
  send(next);
  native.send({ type: "reply", call: request.call, result: { status: "ok", value: null } });
}

/**
 * Removes what {@link mockWebView} installed in the test's window. It closes
 * the client that the page's hooks made there, with its keyboard watcher, and
 * removes the fake `ipc`, so the next hook that renders makes a new client.
 * A command still in flight never settles, as when a window closes. Call it
 * after each test.
 */
export function clearMocks(): void {
  closeWindowClient(scope);
  delete scope.ipc;
}

/** The snapshot of `options`' parameters, values and remaps, and of
    `presets`. */
function snapshot(options: MockOptions, presets: PresetsState | undefined): NativeMessage {
  return {
    type: "snapshot",
    protocol: PROTOCOL_VERSION,
    params: Object.entries(options.params ?? {}).map(([param, state]) => paramState(param, state)),
    values: Object.entries(options.values ?? {})
      .filter(([, value]) => value !== undefined)
      .map(([key, value]) => ({ key, value })),
    remaps: Object.entries(options.remaps ?? {}).map(([key, state]) => remapState(key, state)),
    ...(presets ? { presets } : {}),
  };
}

/** The protocol's state of the parameter `param`, from a test's `state`. */
function paramState(param: string, state: MockParam): ParamState {
  return { param, ...state, learn: state.learn ?? (state.controller === undefined ? "off" : "learned") };
}

/** The protocol's state of the remap `remap`, from a test's `state`. */
function remapState(remap: string, state: MockRemap): RemapState {
  return { remap, learn: "off", reversed: false, ...state };
}

/** Replies to `call` with what `invoke` returns or throws, after the page's
    send, as a native side's reply comes after it. */
function reply(native: NativeEnd, call: Extract<PageMessage, { type: "invoke" }>, invoke: MockOptions["invoke"]): void {
  new Promise<unknown>((resolve) => {
    if (!invoke) throw new Error(`mockWebView has no invoke for ${call.command}`);
    resolve(invoke(call.command, call.args));
  })
    .then((value): CallResult => ({ status: "ok", value: json(value ?? null, call.command) }))
    .catch((error: unknown): CallResult => ({
      status: "err",
      message: error instanceof Error ? error.message : String(error),
    }))
    .then((result) => native.send({ type: "reply", call: call.call, result }));
}

/** Sends the page the item of `menu`'s own that `chooser` chooses, if it
    chooses one. */
function choose(native: NativeEnd, menu: Extract<PageMessage, { type: "menu" }>, chooser: MockOptions["menu"]): void {
  const text = chooser?.(menu.param, menu.items);
  const item = text === undefined ? undefined : find(menu.items, text);
  if (item !== undefined) native.send({ type: "menuChosen", param: menu.param, item });
}

/** Returns `items` with each item's `enabled` and `checked` written out, as
    the native side writes them. */
function filled(items: readonly MenuItem[]): MenuItem[] {
  return items.map((item): MenuItem => {
    if (item.kind === "item") return { ...item, ...flags(item) };
    if (item.kind === "submenu") return { ...item, items: filled(item.items) };
    return item;
  });
}

/** Returns the `id` of the first enabled item of `items` whose text is
    `text`, looking into each submenu in its place. */
function find(items: readonly MenuItem[], text: string): string | undefined {
  for (const item of items) {
    if (item.kind === "item" && item.text === text && item.enabled !== false) return item.id;
    if (item.kind === "submenu") {
      const found = find(item.items, text);
      if (found !== undefined) return found;
    }
  }
  return undefined;
}

/** Returns `value`, the result of `command`, and throws when JSON can't carry
    it, such as a function or a `bigint`. */
function json(value: unknown, command: string): unknown {
  if (JSON.stringify(value) === undefined) throw new Error(`the result of ${command} isn't JSON`);
  return value;
}
